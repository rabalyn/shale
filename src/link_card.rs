//! The card of a web link that an add-on knows (#1584, EXT-437 to EXT-440, ADR-0085): which addresses have one ([`source_for`]), the cards kept
//! in memory ([`Cards`]) and how one is drawn ([`Cards::show`]). It is shown in the frame of the link preview. Nothing here asks an add-on, reads
//! the clock for the cache (the caller gives the time), writes to disk or logs; every text of an add-on is drawn as plain text, cleaned.

use crate::fonts::BoldText;
use crate::http_curl::Origin;
use crate::i18n::{tr, tr_args};
use crate::link_picture::{self, At, Pictures, Shown};
use crate::remote_text::plain_name;
use crate::{theme, time};
use eframe::egui::{self, RichText, Ui};
use shale_source_protocol::{AccountRecord, LinkCard, LinkCardAnswer, LinkNoCard};
use std::collections::{HashMap, HashSet};

/// The most cards that are kept (EXT-440); the one looked at longest ago goes first.
pub const MAX_CARDS: usize = 200;
/// How long a card is shown without being asked again, in seconds (EXT-440).
pub const FRESH_SECS: i64 = 300;
/// The most room of the card's picture, in points.
const CARD_PICTURE: egui::Vec2 = egui::vec2(240.0, 180.0);

/// One account of an add-on that has a link source, as the settings and its manifest say (EXT-448).
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub addon: String,
    /// The source's name (`[link_source] name`).
    pub name: String,
    pub account: String,
    /// The account's settings, never a secret; its `url` is the address the cards are below.
    pub record: AccountRecord,
    /// The forms of address below the account's that have a card, such as `/dcim/devices/{id}/`.
    pub card_paths: Vec<String>,
    /// The add-on is switched on.
    pub on: bool,
}

/// A card: of which add-on and account, for which address.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub addon: String,
    pub account: String,
    /// The address as the note has it.
    pub url: String,
}

/// Why there is no card, or why the one shown is an old one (EXT-439).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// The add-on's own reason.
    Reason(LinkNoCard),
    /// The add-on did not answer: it is not running, or the request failed.
    Failed,
    /// The answer was not one that Shale accepts.
    Refused,
    /// The add-on is switched off.
    Off,
}

/// What there is to show of one address.
#[derive(Debug, Default)]
pub struct View<'a> {
    pub card: Option<&'a LinkCard>,
    /// When the card was read (Unix seconds), when that has to be said: it is old, or it could not be read again.
    pub as_of: Option<i64>,
    pub asking: bool,
    pub why: Option<&'a Why>,
}

// ---------------------------------------------------------------------------------------------
// Which addresses have a card

/// A dot segment, or an encoded `/`, `\` or NUL: a server may read such an address as another one than it looks.
fn unsafe_segment(segment: &str) -> bool {
    let s = segment.to_ascii_lowercase();
    matches!(s.replace("%2e", ".").as_str(), "." | "..") || ["%2f", "%5c", "%00"].iter().any(|bad| s.contains(bad))
}

/// The segments of a path, one trailing `/` left out; none for an empty segment or an unsafe one.
fn segments(path: &str) -> Option<Vec<&str>> {
    let path = path.strip_prefix('/').unwrap_or(path);
    let path = path.strip_suffix('/').unwrap_or(path);
    if path.is_empty() {
        return Some(Vec::new());
    }
    path.split('/').map(|s| (!s.is_empty() && !unsafe_segment(s)).then_some(s)).collect()
}

/// The server and the path segments of an http(s) address, without its query and fragment. None for one with a user name,
/// a space, a control character or a `\`.
fn parts(url: &str) -> Option<(Origin, Vec<&str>)> {
    if url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    let origin = Origin::parse(url).ok()?;
    let (_, rest) = url.split_once("://")?;
    let start = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let path = rest[start..].split(['?', '#']).next().unwrap_or("");
    Some((origin, segments(path)?))
}

/// Whether `url` is an http(s) address on the server of the account at `account`: the same scheme, host and port, below the account's path
/// (EXT-431, EXT-437).
pub fn on_server(url: &str, account: &str) -> bool {
    match (parts(url), parts(account)) {
        (Some((origin, path)), Some((server, base))) => origin == server && path.starts_with(&base),
        _ => false,
    }
}

/// Whether `rest` (the segments below the account's address) has the form `form`; `{id}` is one segment.
fn has_form(rest: &[&str], form: &str) -> bool {
    segments(form).is_some_and(|form| form.len() == rest.len() && form.iter().zip(rest).all(|(f, s)| *f == "{id}" || f == s))
}

/// The account that the address `url` belongs to and has a card for (EXT-437): the one whose server and path it begins with,
/// the longest such address first (of two equal ones, the one that is on), when the rest has one of its forms.
pub fn source_for<'a>(url: &str, sources: &'a [Source]) -> Option<&'a Source> {
    let (origin, path) = parts(url)?;
    let owners = sources.iter().filter_map(|s| {
        let (server, base) = parts(&s.record.url)?;
        (server == origin && path.starts_with(&base)).then_some((s, base.len()))
    });
    let (owner, base) = owners.max_by_key(|(s, len)| (*len, s.on))?;
    owner.card_paths.iter().any(|form| has_form(&path[base..], form)).then_some(owner)
}

// ---------------------------------------------------------------------------------------------
// The cards in memory

#[derive(Default)]
struct Entry {
    card: Option<(LinkCard, i64)>,
    why: Option<Why>,
    /// A request is on its way.
    out: bool,
    used: u64,
}

/// The accounts that have cards, and the cards read from them. In memory only (EXT-440).
#[derive(Default)]
pub struct Cards {
    sources: Vec<Source>,
    entries: HashMap<Key, Entry>,
    looks: u64,
}

impl Cards {
    /// Takes the accounts there are now. The cards of an account that is gone, changed or switched on or off are
    /// forgotten; those accounts are returned, as (add-on, account).
    pub fn set_sources(&mut self, sources: Vec<Source>) -> HashSet<(String, String)> {
        let changed: HashSet<(String, String)> = self.sources.iter().filter(|old| !sources.contains(old)).map(|s| (s.addon.clone(), s.account.clone())).collect();
        self.entries.retain(|k, _| !changed.contains(&(k.addon.clone(), k.account.clone())));
        self.sources = sources;
        changed
    }

    /// The card that the address `url` has, if any.
    pub fn key_for(&self, url: &str) -> Option<Key> {
        source_for(url, &self.sources).map(|s| Key { addon: s.addon.clone(), account: s.account.clone(), url: url.to_string() })
    }

    pub fn source(&self, key: &Key) -> Option<&Source> {
        self.sources.iter().find(|s| s.addon == key.addon && s.account == key.account)
    }

    /// Whether no card is kept.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn make_room(&mut self, key: &Key) {
        if self.entries.len() < MAX_CARDS || self.entries.contains_key(key) {
            return;
        }
        if let Some(oldest) = self.entries.iter().min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone()) {
            self.entries.remove(&oldest);
        }
    }

    /// A preview of `key` opens at `now` (Unix seconds). True when the add-on has to be asked: there is no fresh card and
    /// no request is on its way. The add-on of a switched off account is not asked.
    pub fn open(&mut self, key: &Key, now: i64) -> bool {
        let on = self.source(key).map(|s| s.on);
        let Some(on) = on else { return false };
        self.make_room(key);
        self.looks += 1;
        let entry = self.entries.entry(key.clone()).or_default();
        entry.used = self.looks;
        if !on {
            entry.why = Some(Why::Off);
            return false;
        }
        let fresh = entry.why.is_none() && entry.card.as_ref().is_some_and(|(_, at)| now - at < FRESH_SECS);
        if entry.out || fresh {
            return false;
        }
        entry.out = true;
        entry.why = None;
        true
    }

    /// The answer to the request for `key`; one that nothing waits for is dropped. A card stays when the server cannot be
    /// reached or the add-on fails, and goes when the thing is gone or may not be read (EXT-439).
    pub fn answered(&mut self, key: &Key, answer: Result<LinkCardAnswer, Why>, now: i64) {
        let Some(entry) = self.entries.get_mut(key).filter(|e| e.out) else { return };
        entry.out = false;
        let why = match answer {
            Ok(LinkCardAnswer::Card(card)) => {
                entry.card = Some((card, now));
                None
            }
            Ok(LinkCardAnswer::Reason(why)) => Some(Why::Reason(why)),
            Err(why) => Some(why),
        };
        if matches!(&why, Some(Why::Reason(r)) if *r != LinkNoCard::Offline) {
            entry.card = None;
        }
        entry.why = why;
    }

    pub fn view(&self, key: &Key, now: i64) -> View<'_> {
        let Some(entry) = self.entries.get(key) else { return View::default() };
        let old = |at: i64| entry.why.is_some() || now - at >= FRESH_SECS;
        View { card: entry.card.as_ref().map(|(c, _)| c), as_of: entry.card.as_ref().map(|(_, at)| *at).filter(|at| old(*at)), asking: entry.out, why: entry.why.as_ref() }
    }

    /// The small picture of `card`, the card of `key`: only of a source that is on and only an address on the account's own server
    /// (EXT-458).
    fn picture(&self, ctx: &egui::Context, key: &Key, card: &LinkCard, now: i64, pictures: &Pictures) -> Shown {
        match (&card.picture, self.source(key)) {
            (Some(url), Some(source)) if source.on && on_server(url, &source.record.url) => pictures.want(ctx, &Key { url: url.clone(), ..key.clone() }, At::Card, now),
            _ => Shown::Nothing,
        }
    }

    /// Draws what there is of `key` at `now`: the card, or that it is asked, or why there is none.
    pub fn show(&self, ui: &mut Ui, key: &Key, now: i64, base: f32, pictures: &Pictures) {
        let name = plain_name(self.source(key).map_or(key.addon.as_str(), |s| s.name.as_str()));
        let view = self.view(key, now);
        if let Some(why) = view.why {
            muted_or_warning(ui, &sentence(why, &name), view.card.is_none());
        }
        if let Some(at) = view.as_of {
            ui.label(RichText::new(tr_args("link-card-as-of", &[("time", &time::full_date(at))])).small().color(theme::palette().muted));
        }
        if view.asking {
            ui.horizontal(|ui| {
                ui.add(crate::spinner::Spinner::new());
                ui.label(RichText::new(tr_args("link-card-asking", &[("name", &name)])).color(theme::palette().muted));
            });
        }
        if let Some(card) = view.card {
            let picture = self.picture(ui.ctx(), key, card, now, pictures);
            draw(ui, card, &picture, base);
        }
        ui.label(RichText::new(plain_name(&key.url)).small().color(theme::palette().link));
    }
}

fn muted_or_warning(ui: &mut Ui, text: &str, warning: bool) {
    let palette = theme::palette();
    ui.label(RichText::new(text).color(if warning { palette.link_missing } else { palette.muted }));
}

/// The sentence for `why` (EXT-439); `name` is the source's, already cleaned.
pub fn sentence(why: &Why, name: &str) -> String {
    let args: &[(&str, &str)] = &[("name", name)];
    match why {
        Why::Reason(LinkNoCard::Gone) => tr("link-card-gone"),
        Why::Reason(LinkNoCard::Forbidden) => tr("link-card-forbidden"),
        Why::Reason(LinkNoCard::RefusedKey) => tr_args("link-card-refused-key", args),
        Why::Reason(LinkNoCard::Offline) => tr("link-card-offline"),
        Why::Reason(LinkNoCard::Other(_)) => tr_args("link-card-unknown", args),
        Why::Failed => tr_args("link-card-failed", args),
        Why::Refused => tr_args("link-card-refused", args),
        Why::Off => tr_args("link-card-off", args),
    }
}

/// The card itself. Every text of the add-on is plain text.
fn draw(ui: &mut Ui, card: &LinkCard, picture: &Shown, base: f32) {
    let palette = theme::palette();
    ui.label(RichText::new(plain_name(&card.title)).bold().size(base * 1.15).color(palette.heading));
    let kind: Vec<String> = [&card.kind, &card.state].into_iter().map(|t| plain_name(t)).filter(|t| !t.is_empty()).collect();
    ui.label(RichText::new(kind.join(" · ")).color(palette.muted));
    draw_picture(ui, picture, &card.title);
    for field in &card.fields {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("{}:", plain_name(&field.label))).color(palette.muted));
            ui.label(RichText::new(plain_name(&field.text)).color(palette.text));
        });
    }
    let tags: Vec<String> = card.tags.iter().map(|t| plain_name(t)).filter(|t| !t.is_empty()).collect();
    if !tags.is_empty() {
        ui.label(RichText::new(tr_args("link-card-tags", &[("tags", &tags.join(", "))])).color(palette.text));
    }
    // (the day of the RFC 3339 time, as the server wrote it)
    let day: String = plain_name(&card.changed).chars().take(10).collect();
    if !day.is_empty() {
        ui.label(RichText::new(tr_args("link-card-changed", &[("date", &day)])).small().color(palette.muted));
    }
    ui.add_space(ui.spacing().item_spacing.y);
}

/// The place of the card's picture, held while it is not here yet; its alt text is the card's title.
fn draw_picture(ui: &mut Ui, picture: &Shown, title: &str) {
    if matches!(picture, Shown::Nothing) {
        return;
    }
    let width = CARD_PICTURE.x.min(ui.available_width());
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, CARD_PICTURE.y), egui::Sense::hover());
    if let Shown::Here(texture) = picture {
        let size = link_picture::fitted(texture, rect.size());
        egui::Image::new(texture).paint_at(ui, egui::Rect::from_center_size(rect.center(), size));
        let name = plain_name(title);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, &name));
    }
}

#[cfg(test)]
#[path = "link_card_tests.rs"]
mod tests;
