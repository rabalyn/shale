//! One timeline item as it is drawn: a day divider, a compact state line, or a message with its
//! sender, quoted reply, text, picture or file, reactions and thread summary (CHAT-106). Nothing
//! here changes the state: what a click asks for is collected in [`Out`] and done after the frame.

use super::media::{MediaCache, MediaState};
use super::*;
use crate::fonts::BoldText;
use crate::people::colour::{paint, views, Surface};
use crate::theme;
use crate::time as t;
use crate::ui_text::{open_web, rich_text, rich_text_cell};
use eframe::egui::{self, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Ui, Vec2};

/// The widest a picture is drawn, and the highest.
const PIC_W: f32 = 360.0;
const PIC_H: f32 = 260.0;
/// A file this large is called "large": downloading it is the person's decision, with its size said.
pub const LARGE_FILE: u64 = 25_000_000;

/// What the drawing found out that needs the state.
#[derive(Default)]
pub struct Out {
    /// media seen for the first time (thumbnails, avatars): ask the source
    pub fetch: Vec<MediaKey>,
    /// a click on Download or Retry
    pub download: Vec<MediaKey>,
    /// a click on "Save to…": the attachment and its file in the cache
    pub save: Vec<(Attachment, std::sync::Arc<Vec<u8>>)>,
    /// a click on a thread summary: the root's event id
    pub thread: Option<String>,
    /// a click on the button of an undecryptable message (CHAT-311)
    pub help: Option<UtdHelp>,
    /// what the menu of a message or a click with Shift asked for (CHAT-414)
    pub archive: Vec<super::archive::ui::Act>,
    /// a click on Cancel or Discard of a message that has not been sent: the item's id (CHAT-510)
    pub cancel: Vec<String>,
    /// a click on Retry of a message that failed (CHAT-510)
    pub retry: Vec<String>,
    /// a click on Retry or Discard of an edit or a deletion that the send queue gave up on: the timeline, the message, which change and
    /// whether it is discarded (#863)
    pub change: Vec<(TimelineId, String, ChangeKind, bool)>,
    /// a click on Edit in the menu of an own message (CHAT-533)
    pub edit: Option<(super::TimelineId, super::composer::edit::EditOf)>,
    /// a click on Delete in the menu of an own message: its event id (CHAT-534)
    pub delete: Option<String>,
    /// a click on Reply or Reply in thread in the menu of a message (CHAT-535, CHAT-536)
    pub asked: super::composer::reply::Asked,
    /// a click on a reaction chip, on the quick row or in the picker: the timeline, the message and the key (CHAT-537)
    pub react: Vec<(TimelineId, String, String)>,
    /// a click on Withdraw verification or Pin the new identity: the person, and what was asked (CHAT-516)
    pub identity: Option<(String, IdentityAction)>,
    /// controls drawn, by name (for the UI tests)
    pub rects: Vec<(String, Rect)>,
}

pub struct Cx<'a> {
    pub account: &'a str,
    /// what this device lacks, which decides what helps with an undecryptable message
    pub trust: TrustState,
    pub media: &'a MediaCache,
    /// the timeline that is drawn: the room's, or a thread's
    pub timeline: &'a TimelineId,
    /// the emoji picker, for the entry React… of the menu and the hover bar (CHAT-537)
    pub picker: &'a mut super::composer::emoji::Picker,
    /// drawn in a thread's panel: no thread summary to open
    pub in_thread: bool,
    /// the events of the selection, which are drawn on a background
    pub selected: &'a std::collections::HashSet<String>,
    /// the message the selection starts at
    pub start: Option<&'a str>,
    /// the links of the messages that are archived, by event id (CHAT-437)
    pub links: &'a std::collections::HashMap<String, String>,
    /// the messages whose deletion was asked for and has not come back (CHAT-534)
    pub deleting: &'a std::collections::HashMap<String, f64>,
    pub out: &'a mut Out,
}

impl Cx<'_> {
    /// Where a media file is; the first time it is not here, the source is asked (after the frame).
    fn media(&mut self, key: &MediaKey) -> MediaState {
        let (state, ask) = self.media.lookup(self.account, key);
        if ask {
            self.out.fetch.push(key.clone());
        }
        state
    }
}

/// "Today", "Yesterday" or the date of a day (unix seconds of any moment of it).
pub fn day_label(ts: i64) -> String {
    let day = t::utc_to_local(ts).0;
    match t::today() - day {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => t::long_date(day),
    }
}

/// "12 Nov", and "12 Nov 2025" in another year than this one.
fn short_date(day: i64) -> String {
    let (y, m, d) = t::civil_from_days(day);
    let name = &t::MONTHS[m as usize - 1][..3];
    if y == t::civil_from_days(t::today()).0 {
        format!("{d} {name}")
    } else {
        format!("{d} {name} {y}")
    }
}

/// The time at a message (CHAT-163): the clock of today's messages, the day and the clock of the others
/// ("12 Nov, 14:05"), so that a message says its day even when its divider has scrolled away.
pub fn stamp(ts: i64) -> String {
    let (day, secs) = t::utc_to_local(ts);
    if day == t::today() {
        t::hhmm(secs)
    } else {
        format!("{}, {}", short_date(day), t::hhmm(secs))
    }
}

/// "Thu, 12 Nov 2026, 14:05": the full date and time, shown on hover (CHAT-163).
pub fn full_time(ts: i64) -> String {
    let (day, secs) = t::utc_to_local(ts);
    format!("{}, {}", t::long_date(day), t::hhmm(secs))
}

/// The last activity of a room in the list (CHAT-163): the clock today, the weekday within the last six days,
/// else the date; nothing for a room without a message (0).
pub fn activity(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let (day, secs) = t::utc_to_local(ts);
    match t::today() - day {
        0 => t::hhmm(secs),
        1..=6 => t::WEEKDAYS[t::weekday(day) as usize].to_string(),
        _ => short_date(day),
    }
}

pub fn show(ui: &mut Ui, item: &TimelineItem, cx: &mut Cx) {
    let pal = theme::palette();
    match item {
        TimelineItem::DayDivider(ts) => {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 120.0).max(0.0) / 2.0;
                let line = |ui: &mut Ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 8.0), Sense::hover());
                    ui.painter().line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, pal.border));
                };
                line(ui);
                ui.label(RichText::new(day_label(*ts)).color(pal.muted));
                line(ui);
            });
        }
        TimelineItem::Event(e) => match &e.content {
            Content::State(text) => {
                ui.label(RichText::new(text).color(pal.faint));
            }
            _ => message(ui, e, cx),
        },
    }
}

/// The colour of a sender's name and avatar: the same for the same user.
fn hue(user: &str) -> Color32 {
    let h = crate::digest::fnv(user) % 360;
    egui::ecolor::Hsva::new(h as f32 / 360.0, 0.45, 0.62, 1.0).into()
}

/// The colour of a sender's name (PPL-016): the colour of the person the Matrix id (else the name) belongs to, else the hue of the user.
pub(crate) fn name_colour(s: &Sender) -> Color32 {
    views::text(&views::of_sender(&s.user_id, &s.name)).unwrap_or_else(|| hue(&s.user_id))
}

/// The circle of a sender's avatar when there is no picture (PPL-016): the surface colour of the person (a split for two colours), else
/// the hue of the user.
pub(crate) fn circle_colour(s: &Sender) -> Surface {
    views::surface(&views::of_sender(&s.user_id, &s.name)).unwrap_or_else(|| Surface::One(hue(&s.user_id)))
}

fn avatar(ui: &mut Ui, cx: &mut Cx, s: &Sender) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
    let tex = s.avatar.as_ref().and_then(|k| match cx.media(k) {
        MediaState::Ready => cx.media.texture(ui.ctx(), cx.account, k),
        _ => None,
    });
    match tex {
        Some(t) => egui::Image::from_texture(egui::load::SizedTexture::from_handle(&t)).fit_to_exact_size(rect.size()).corner_radius(CornerRadius::same(15)).paint_at(ui, rect),
        None => {
            paint::dot(ui.painter(), rect.center(), 15.0, circle_colour(s));
            let initial = s.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, initial, crate::fonts::font(14.0), Color32::WHITE);
        }
    }
}

fn message(ui: &mut Ui, e: &EventItem, cx: &mut Cx) {
    let pal = theme::palette();
    let top = ui.cursor().min.y;
    let selected = cx.selected.contains(&e.event_id) || cx.start == Some(e.event_id.as_str());
    let text_region = egui::Id::unique(("chat-message", &e.event_id, cx.in_thread));
    // anywhere on the message, also on its text and its buttons: a Shift-click selects, a right click opens its menu
    let row = ui.scope(|ui| {
        egui::Frame::new().fill(if selected { pal.highlight_bg } else { Color32::TRANSPARENT }).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::symmetric(2, 1)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_top(|ui| {
                avatar(ui, cx, &e.sender);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.horizontal(|ui| {
                        crate::text_select::label(ui, egui::Label::new(RichText::new(&e.sender.name).bold().color(if e.own { pal.accent } else { name_colour(&e.sender) })));
                        crate::text_select::label(ui, egui::Label::new(RichText::new(stamp(e.ts)).color(pal.faint))).on_hover_text(full_time(e.ts));
                        // a message that cannot be vouched for says so (SEC-052)
                        if let (Some(badge), Some(why)) = (e.shield.badge(), e.shield.words()) {
                            let r = egui::Frame::new().fill(pal.warn_bg).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(5, 0)).show(ui, |ui| ui.label(RichText::new(format!("⚠ {badge}")).small().color(pal.warn)));
                            cx.out.rects.push((format!("shield:{}", e.event_id), r.response.rect));
                            r.response.on_hover_text(why);
                        }
                    });
                    // the message's own text, with what it quotes, is what Select all covers (TXT-003, TXT-009)
                    crate::text_select::scope(ui, text_region, |ui| {
                        if let Some(r) = &e.in_reply_to {
                            reply_quote(ui, r);
                        }
                        body(ui, e, cx);
                    });
                    if cx.deleting.contains_key(&e.event_id) && !matches!(e.content, Content::Redacted) {
                        let l = ui.label(RichText::new("Deleting…").color(pal.faint));
                        cx.out.rects.push((format!("deleting:{}", e.event_id), l.rect));
                    }
                    if let Some(state) = &e.send {
                        send_line(ui, e, state, cx);
                    }
                    if let Some(change) = &e.change {
                        change_line(ui, e, change, cx);
                    }
                    if !e.reactions.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for r in &e.reactions {
                                let text = RichText::new(format!("{} {}", r.key, r.senders.len()));
                                let chip = egui::Frame::new().fill(if r.own { pal.highlight_bg } else { pal.faint_bg }).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| ui.label(text));
                                // a click toggles the account's own reaction, with the chip's own key (CHAT-537)
                                let chip = ui.interact(chip.response.rect, ui.make_persistent_id(("reaction", &e.event_id, &r.key)), Sense::click());
                                let chip = crate::clickable::ringed(ui, chip).on_hover_text(r.senders.join(", "));
                                cx.out.rects.push((format!("reaction:{}:{}", e.event_id, r.key), chip.rect));
                                if chip.clicked() && e.send.is_none() {
                                    cx.out.react.push((cx.timeline.clone(), e.event_id.clone(), r.key.clone()));
                                }
                            }
                        });
                    }
                    if let (Some(th), false) = (&e.thread, cx.in_thread) {
                        let n = th.reply_count;
                        let label = format!("{n} {} · {}: {}", if n == 1 { "reply" } else { "replies" }, th.latest_sender, th.latest_preview);
                        let r = ui.add(egui::Button::new(RichText::new(label).color(pal.link)).frame(false));
                        let r = crate::clickable::pointer(r);
                        cx.out.rects.push((format!("thread:{}", e.event_id), r.rect));
                        if r.clicked() {
                            cx.out.thread = Some(e.event_id.clone());
                        }
                    }
                });
            });
        });
    });
    let resp = row.response;
    // (a local echo is no event of the server yet: it can neither be selected nor saved to a note, CHAT-511)
    if resp.container_clicked() && ui.input(|i| i.modifiers.shift) && !cx.in_thread && e.send.is_none() {
        cx.out.archive.push(super::archive::ui::Act::Extend(e.event_id.clone()));
    }
    // the message takes the keyboard (Tab, the arrows), so that the menu key opens what a right click opens (UX-003)
    let keys = ui.interact(resp.rect, text_region.with("keys"), Sense::focusable_noninteractive());
    if keys.has_focus() {
        crate::text_select::has_keyboard(ui.ctx(), text_region);
    }
    if keys.gained_focus() {
        keys.scroll_to_me(None);
    }
    crate::clickable::focus_ring(ui, &keys);
    let (start, in_thread, selected) = (cx.start, cx.in_thread, cx.selected);
    // the quick row and the picker of a message the pointer is on (CHAT-537)
    if reactable(e) {
        hover_bar(ui, e, resp.rect, cx);
    }
    crate::clickable::menu_key::container_context_menu(&resp, &keys, |ui| {
        // Copy and Select all for the text of the message (TXT-003, TXT-009)
        if crate::text_select::entries(ui, text_region) {
            ui.close();
        }
        if e.send.is_some() {
            return;
        }
        ui.separator();
        // Reply, Reply in thread and React… (CHAT-535, CHAT-536, CHAT-537)
        if super::composer::reply::menu(ui, e, cx.timeline, &mut cx.out.asked, &mut cx.out.rects) {
            if reactable(e) {
                react_menu(ui, e, cx);
            }
            ui.separator();
        }
        super::archive::ui::message_menu(ui, e, in_thread, &super::archive::ui::MenuCx { start, selected, links: cx.links }, &mut cx.out.archive, &mut cx.out.rects);
        // Edit and Delete of an own message (CHAT-533, CHAT-534)
        super::composer::edit::menu(ui, e, cx.timeline, &mut cx.out.edit, &mut cx.out.delete, &mut cx.out.rects);
    });
    cx.out.rects.push((format!("item:{}", e.event_id), Rect::from_min_max(egui::pos2(ui.min_rect().left(), top), egui::pos2(ui.min_rect().right(), ui.cursor().min.y))));
}

/// Whether a message takes a reaction (CHAT-537): a message the server has, that can be read: not a deleted or an
/// undecryptable one, not a room change.
pub fn reactable(e: &EventItem) -> bool {
    e.send.is_none() && matches!(e.content, Content::Message(_))
}

/// The memory ids of the hover bar of a message: whether its picker is open, and whether the menu asked for it to open.
fn bar_ids(cx: &Cx, e: &EventItem) -> (egui::Id, egui::Id) {
    let open = egui::Id::unique(("react-picker-open", cx.account, &cx.timeline.room, &cx.timeline.thread, &e.event_id));
    (open, open.with("asked"))
}

/// The entry **React…** of a message's menu (CHAT-537): it closes the menu and opens the picker of CHAT-519 under the hover
/// bar of the message (a picker with a search field cannot live in a menu, which closes on a click).
fn react_menu(ui: &mut Ui, e: &EventItem, cx: &mut Cx) {
    let r = crate::clickable::pointer(ui.button("React…"));
    cx.out.rects.push((format!("menu-react:{}", e.event_id), r.rect));
    if r.clicked() {
        let (_, asked) = bar_ids(cx, e);
        ui.ctx().data_mut(|d| d.insert_temp(asked, true));
        ui.close();
    }
}

/// The hover bar of a message (CHAT-537): the quick row of six emoji beside the button of the full picker. It shows while
/// the pointer is on the message, and while the picker that it opened is. A click on an emoji toggles the account's own
/// reaction (the key of a chip that is there, so a variation selector makes no second chip).
fn hover_bar(ui: &mut Ui, e: &EventItem, row: Rect, cx: &mut Cx) {
    let ctx = ui.ctx().clone();
    let (open_id, asked_id) = bar_ids(cx, e);
    let asked = ctx.data(|d| d.get_temp::<bool>(asked_id)).unwrap_or(false);
    let picking = ctx.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false) && egui::Popup::is_any_open(&ctx);
    let over = ctx.pointer_hover_pos().is_some_and(|p| row.contains(p) && ui.clip_rect().contains(p)) && !egui::Popup::is_any_open(&ctx);
    if !(over || picking || asked) {
        ctx.data_mut(|d| d.remove_temp::<bool>(open_id));
        return;
    }
    let pal = theme::palette();
    let mut toggled = None;
    let mut picked = None;
    egui::Area::new(open_id.with("bar")).order(egui::Order::Foreground).pivot(egui::Align2::RIGHT_TOP).fixed_pos(egui::pos2(row.right() - 6.0, row.top() + 2.0)).show(&ctx, |ui| {
        egui::Frame::new().fill(pal.bg_secondary).stroke(Stroke::new(1.0, pal.border)).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(4, 2)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for key in super::composer::emoji::QUICK {
                    let r = crate::clickable::pointer(ui.add(egui::Button::new(RichText::new(key).size(16.0)).frame(false))).on_hover_text("React");
                    cx.out.rects.push((format!("react-quick:{}:{key}", e.event_id), r.rect));
                    if r.clicked() {
                        toggled = Some(key.to_string());
                    }
                }
                let more = crate::clickable::pointer(ui.add(egui::Button::new(RichText::new("😀").size(16.0)).frame(false))).on_hover_text("More emoji");
                cx.out.rects.push((format!("react-picker:{}", e.event_id), more.rect));
                if more.clicked() || asked {
                    ctx.data_mut(|d| {
                        d.insert_temp(open_id, true);
                        d.remove_temp::<bool>(asked_id);
                    });
                }
                if asked {
                    egui::Popup::open_id(&ctx, egui::Popup::default_response_id(&more));
                }
                let draws = super::composer::emoji::draws_in(&ctx);
                picked = cx.picker.show(&more, &draws, &mut cx.out.rects).map(|emoji| emoji.as_str().to_string());
            });
        });
    });
    if let Some(key) = toggled.or(picked.clone()) {
        cx.out.react.push((cx.timeline.clone(), e.event_id.clone(), super::composer::emoji::key_for(&e.reactions, &key)));
    }
    if picked.is_some() {
        egui::Popup::close_all(&ctx);
    }
}

/// The state of a message that the server does not have yet (CHAT-510): "Sending…" and "Waiting for the connection…" with
/// Cancel, "Not sent: <reason>" with Retry and Discard, and for a person whose device or identity stopped it, the two
/// ways on that they decide (CHAT-516; each asks first, naming the person). The id of the item is its `event_id`.
fn send_line(ui: &mut Ui, e: &EventItem, state: &SendState, cx: &mut Cx) {
    let pal = theme::palette();
    let id = &e.event_id;
    ui.horizontal_wrapped(|ui| {
        let button = |ui: &mut Ui, name: &str, label: &str, out: &mut Out| -> bool {
            let r = crate::clickable::pointer(ui.small_button(label));
            out.rects.push((format!("{name}:{id}"), r.rect));
            r.clicked()
        };
        match state {
            SendState::Sending | SendState::Waiting | SendState::Uploading { .. } => {
                // a file that goes up says how far it is (CHAT-528)
                let name = match &e.content {
                    Content::Message(m) => m.attachment.as_ref().map_or("", |a| a.name.as_str()),
                    _ => "",
                };
                let text = match state {
                    SendState::Uploading { percent } => format!("Uploading {name} {percent} %"),
                    SendState::Sending => "Sending…".to_string(),
                    _ => "Waiting for the connection…".to_string(),
                };
                let l = ui.label(RichText::new(text).color(pal.faint));
                cx.out.rects.push((format!("send-state:{id}"), l.rect));
                if button(ui, "cancel", "Cancel", cx.out) {
                    cx.out.cancel.push(id.clone());
                }
            }
            SendState::Failed { why, identities } => {
                let l = ui.label(RichText::new(format!("Not sent: {why}")).color(pal.link_missing));
                cx.out.rects.push((format!("send-state:{id}"), l.rect));
                if button(ui, "retry", "Retry", cx.out) {
                    cx.out.retry.push(id.clone());
                }
                if button(ui, "discard", "Discard", cx.out) {
                    cx.out.cancel.push(id.clone());
                }
                identity_buttons(ui, id, identities, cx.out);
            }
        }
    });
}

/// One button pair per person that a failure names, never the sender (#919); with several, each says whose.
fn identity_buttons(ui: &mut Ui, id: &str, identities: &[String], out: &mut Out) {
    let many = identities.len() > 1;
    for user in identities {
        let (withdraw, pin, whose) = if many { (format!("withdraw {user}"), format!("pin {user}"), format!(" of {user}")) } else { ("withdraw".into(), "pin".into(), String::new()) };
        for (name, label, action) in [(withdraw, format!("Withdraw verification{whose}…"), IdentityAction::Withdraw), (pin, format!("Pin the new identity{whose}…"), IdentityAction::Pin)] {
            let r = crate::clickable::pointer(ui.small_button(label));
            out.rects.push((format!("{name}:{id}"), r.rect));
            if r.clicked() {
                out.identity = Some((user.clone(), action));
            }
        }
    }
}

/// The state of an edit or a deletion of an own message that the server has (#863, CHAT-533, CHAT-534): "Saving your edit…" or
/// "Deleting…" while the send queue is at it, "Waiting for the connection…" while it waits, and "Edit not saved: <reason>" or "Not
/// deleted: <reason>" with Retry and Discard when it gave up, as a new message that failed has them (CHAT-510). Discard of an edit shows the
/// earlier text again and puts the new text back in the box; Discard of a deletion keeps the message. The words never hold the text.
fn change_line(ui: &mut Ui, e: &EventItem, change: &Change, cx: &mut Cx) {
    let pal = theme::palette();
    let id = &e.event_id;
    let edit = change.kind == ChangeKind::Edit;
    ui.horizontal_wrapped(|ui| match &change.state {
        SendState::Failed { why, identities } => {
            let words = if edit { format!("Edit not saved: {why}") } else { format!("Not deleted: {why}") };
            let l = ui.label(RichText::new(words).color(pal.link_missing));
            cx.out.rects.push((format!("change-state:{id}"), l.rect));
            let retry = crate::clickable::pointer(ui.small_button("Retry"));
            cx.out.rects.push((format!("change-retry:{id}"), retry.rect));
            if retry.clicked() {
                cx.out.change.push((cx.timeline.clone(), id.clone(), change.kind, false));
            }
            let hint = if edit { "Shows the earlier text again and puts your new text back in the box" } else { "Keeps the message" };
            let discard = crate::clickable::pointer(ui.small_button("Discard")).on_hover_text(hint);
            cx.out.rects.push((format!("change-discard:{id}"), discard.rect));
            if discard.clicked() {
                cx.out.change.push((cx.timeline.clone(), id.clone(), change.kind, true));
            }
            identity_buttons(ui, id, identities, cx.out);
        }
        state => {
            let words = match (edit, state) {
                (true, SendState::Waiting) => "Waiting for the connection to save your edit…",
                (true, _) => "Saving your edit…",
                (false, SendState::Waiting) => "Waiting for the connection to delete…",
                (false, _) => "Deleting…",
            };
            let l = ui.label(RichText::new(words).color(pal.faint));
            cx.out.rects.push((format!("change-state:{id}"), l.rect));
        }
    });
}

fn reply_quote(ui: &mut Ui, r: &ReplyTo) {
    let pal = theme::palette();
    let text = match &r.preview {
        Some(p) => format!("{}: {}", r.sender, crate::ui_text::short(p, 120)),
        None => format!("{}: (message not available)", r.sender),
    };
    egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 0, top: 0, bottom: 0 }).show(ui, |ui| {
        let bar = ui.cursor().min;
        crate::text_select::label(ui, egui::Label::new(RichText::new(format!("↩ {text}")).color(pal.muted)).wrap());
        let h = ui.min_rect().max.y - bar.y;
        ui.painter().line_segment([egui::pos2(bar.x - 4.0, bar.y), egui::pos2(bar.x - 4.0, bar.y + h)], Stroke::new(2.0, pal.border));
    });
}

fn body(ui: &mut Ui, e: &EventItem, cx: &mut Cx) {
    let pal = theme::palette();
    match &e.content {
        Content::Redacted => {
            crate::text_select::label(ui, egui::Label::new(RichText::new("Message deleted").italics().color(pal.faint)));
        }
        Content::Undecryptable(reason) => {
            crate::text_select::label(ui, egui::Label::new(RichText::new(reason.text()).italics().color(pal.warn)).wrap());
            if let Some(help) = reason.help(cx.trust) {
                let label = match help {
                    UtdHelp::RecoveryKey => "Enter recovery key…",
                    UtdHelp::Verify => "Verify this device…",
                };
                let r = ui.small_button(label);
                cx.out.rects.push((format!("utd-help:{}", e.event_id), r.rect));
                if r.clicked() {
                    cx.out.help = Some(help);
                }
            }
        }
        Content::State(text) => {
            crate::text_select::label(ui, egui::Label::new(RichText::new(text).color(pal.faint)));
        }
        Content::Message(m) => {
            match (&m.attachment, m.kind) {
                (Some(a), MsgKind::Image) => {
                    picture(ui, cx, a);
                    if m.body != a.name && !m.body.is_empty() {
                        text(ui, m, pal.text);
                    }
                    file_controls(ui, cx, a, &e.event_id);
                }
                (Some(a), _) => {
                    crate::text_select::label(ui, egui::Label::new(RichText::new(format!("📄 {}", a.name)).color(pal.text_strong)));
                    file_controls(ui, cx, a, &e.event_id);
                }
                (None, MsgKind::Emote) => {
                    crate::text_select::label(ui, egui::Label::new(RichText::new(format!("* {} {}", e.sender.name, m.body)).italics().color(pal.text)).wrap());
                }
                (None, MsgKind::Notice) => text(ui, m, pal.muted),
                (None, _) => text(ui, m, pal.text),
            }
            if m.edited {
                crate::text_select::label(ui, egui::Label::new(RichText::new("(edited)").color(pal.faint)));
            }
        }
    }
}

/// The text of a message: its formatted HTML (the subset of the Matrix spec, drawn by [`html_view`]), else the plain text.
fn text(ui: &mut Ui, m: &Message, color: Color32) {
    let clicked = match &m.formatted {
        Some(html) => html_view(ui, html, 14.0, color),
        None => rich_text(ui, &m.body, 14.0, color),
    };
    if let Some(url) = clicked {
        open_web(&url);
    }
}

/// The HTML of a message drawn (CHAT-506): the text of the room's timeline and the preview of the input box are drawn
/// by this one function, so a message looks the way it will look when it comes back from the server. Paragraphs,
/// breaks, emphasis, code, links, headings (a bold line), block quotes (`> `), bulleted, numbered and nested lists,
/// rules and code blocks go through the Markdown of the feeds (`html_to_markdown_blocks`); a table is a grid of its
/// own. A table inside a list or a quote is drawn as the text of its cells. Returns the address that was clicked.
pub(crate) fn html_view(ui: &mut Ui, html: &str, size: f32, color: Color32) -> Option<String> {
    let blocks = split_tables(html);
    let single = blocks.len() == 1;
    let mut clicked = None;
    for block in blocks {
        let hit = match block {
            Block::Html(h) => {
                let md = crate::html_markdown::html_to_markdown_blocks(h);
                if md.trim().is_empty() && !single {
                    continue;
                }
                rich_text(ui, &md, size, color)
            }
            Block::Table(rows) => table(ui, &rows, size, color),
        };
        clicked = clicked.or(hit);
    }
    clicked
}

/// A part of a message's HTML: text and blocks that the Markdown drawing shows, or a table.
#[derive(Debug, PartialEq, Eq)]
enum Block<'a> {
    Html(&'a str),
    Table(Vec<Vec<Cell<'a>>>),
}

/// One cell of a table: its HTML, and whether it is a header (`th`).
#[derive(Debug, PartialEq, Eq)]
struct Cell<'a> {
    header: bool,
    html: &'a str,
}

/// Where the next `<name` tag starts in `s` and where its text begins after the `>`; `name` is lowercase.
fn find_open(s: &str, name: &str) -> Option<(usize, usize)> {
    let lower = s.to_ascii_lowercase();
    let needle = format!("<{name}");
    let mut from = 0;
    while let Some(i) = lower[from..].find(&needle) {
        let at = from + i;
        let after = at + needle.len();
        if lower[after..].starts_with(['>', ' ', '\t', '\n', '/']) {
            let end = lower[after..].find('>').map_or(s.len(), |e| after + e + 1);
            return Some((at, end));
        }
        from = after;
    }
    None
}

/// The text up to the closing tag `</name>` (or the end), and what follows it.
fn until_close<'a>(s: &'a str, name: &str) -> (&'a str, &'a str) {
    let needle = format!("</{name}>");
    match s.to_ascii_lowercase().find(&needle) {
        Some(i) => (&s[..i], &s[i + needle.len()..]),
        None => (s, ""),
    }
}

/// The HTML cut into the parts around its tables.
fn split_tables(html: &str) -> Vec<Block<'_>> {
    let mut blocks = vec![];
    let mut rest = html;
    while let Some((start, body)) = find_open(rest, "table") {
        if start > 0 {
            blocks.push(Block::Html(&rest[..start]));
        }
        let (inner, after) = until_close(&rest[body..], "table");
        blocks.push(Block::Table(rows(inner)));
        rest = after;
    }
    if !rest.is_empty() || blocks.is_empty() {
        blocks.push(Block::Html(rest));
    }
    blocks
}

/// The rows of a table's HTML, each with its cells.
fn rows(table: &str) -> Vec<Vec<Cell<'_>>> {
    let mut rows = vec![];
    let mut rest = table;
    while let Some((_, body)) = find_open(rest, "tr") {
        let (row, after) = until_close(&rest[body..], "tr");
        let mut cells = vec![];
        let mut cur = row;
        // the cells in the order they come: `th` and `td` look for their next opening tag
        while let Some(((_, body), header)) = [("th", true), ("td", false)].into_iter().filter_map(|(n, h)| find_open(cur, n).map(|f| (f, h))).min_by_key(|(f, _)| f.0) {
            let (html, next) = until_close(&cur[body..], if header { "th" } else { "td" });
            cells.push(Cell { header, html });
            cur = next;
        }
        rows.push(cells);
        rest = after;
    }
    rows
}

/// A table as a grid: its header cells in bold, every cell as the text of its HTML.
fn table(ui: &mut Ui, rows: &[Vec<Cell>], size: f32, color: Color32) -> Option<String> {
    let mut clicked = None;
    egui::Grid::new(ui.next_auto_id()).striped(true).spacing([14.0, 4.0]).show(ui, |ui| {
        for row in rows {
            for (at, cell) in row.iter().enumerate() {
                let md = crate::html_markdown::html_to_markdown_blocks(cell.html);
                let md = if cell.header && !md.trim().is_empty() { format!("**{}**", md.trim()) } else { md };
                let hit = if at + 1 < row.len() { rich_text_cell(ui, &md, size, color) } else { rich_text(ui, &md, size, color) };
                clicked = clicked.take().or(hit);
            }
            ui.end_row();
        }
    });
    clicked
}

/// A picture: the thumbnail (or the picture itself) once it is here; a spinner while it comes; the reason when it did not.
fn picture(ui: &mut Ui, cx: &mut Cx, a: &Attachment) {
    let pal = theme::palette();
    let key = a.thumbnail.clone().unwrap_or_else(|| a.source.clone());
    let (w, h) = if a.width > 0 && a.height > 0 { (a.width as f32, a.height as f32) } else { (PIC_W, PIC_H * 0.6) };
    // (also no wider than the column it is in: a narrow window or a thread beside the room, CHAT-162)
    let scale = (PIC_W / w).min(PIC_H / h).min(ui.available_width().max(40.0) / w).min(1.0);
    let size = Vec2::new(w * scale, h * scale);
    match cx.media(&key) {
        MediaState::Ready => match cx.media.texture(ui.ctx(), cx.account, &key) {
            Some(tex) => {
                let r = ui.add(egui::Image::from_texture(egui::load::SizedTexture::from_handle(&tex)).fit_to_exact_size(size).corner_radius(CornerRadius::same(6)));
                cx.out.rects.push((format!("picture:{}", a.source.0), r.rect));
            }
            None => drop(placeholder(ui, Vec2::new(size.x, size.y.min(60.0)), |ui| drop(crate::text_select::label(ui, egui::Label::new(RichText::new(format!("{} is not a picture", a.name)).color(pal.muted)))))),
        },
        MediaState::Loading => {
            let r = placeholder(ui, size, |ui| drop(ui.add(crate::spinner::Spinner::new())));
            cx.out.rects.push((format!("picture-loading:{}", a.source.0), r));
        }
        MediaState::Failed(why) => {
            let r = placeholder(ui, Vec2::new(size.x, size.y.min(90.0)), |ui| {
                crate::text_select::label(ui, egui::Label::new(RichText::new(format!("Could not load {}: {why}", a.name)).color(pal.link_missing)).wrap());
                if crate::clickable::pointer(ui.button("Retry")).clicked() {
                    cx.out.download.push(key.clone());
                }
            });
            cx.out.rects.push((format!("picture-failed:{}", a.source.0), r));
        }
    }
}

fn placeholder(ui: &mut Ui, size: Vec2, inner: impl FnOnce(&mut Ui)) -> Rect {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(6), theme::palette().faint_bg);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(8.0)), |ui| ui.centered_and_justified(inner));
    rect
}

/// Size and the way to get the file: Download (the file is asked for only now), then "Save to…".
fn file_controls(ui: &mut Ui, cx: &mut Cx, a: &Attachment, event_id: &str) {
    let pal = theme::palette();
    let large = a.size >= LARGE_FILE;
    let size = crate::media::download::size_text(a.size);
    ui.horizontal(|ui| {
        crate::text_select::label(ui, egui::Label::new(RichText::new(if large { format!("Large file, {size}") } else { size }).color(if large { pal.warn } else { pal.muted })));
        match cx.media.peek(cx.account, &a.source) {
            Some(MediaState::Ready) => {
                let r = crate::clickable::pointer(ui.small_button("Save to…"));
                cx.out.rects.push((format!("save:{event_id}"), r.rect));
                if let (true, Some(bytes)) = (r.clicked(), cx.media.bytes(cx.account, &a.source)) {
                    cx.out.save.push((a.clone(), bytes));
                }
            }
            Some(MediaState::Loading) => {
                ui.add(crate::spinner::Spinner::new().size(12.0));
                crate::text_select::label(ui, egui::Label::new(RichText::new("Downloading…").color(pal.muted)));
            }
            Some(MediaState::Failed(why)) => {
                crate::text_select::label(ui, egui::Label::new(RichText::new(format!("Download failed: {why}")).color(pal.link_missing)));
                let r = crate::clickable::pointer(ui.small_button("Retry"));
                cx.out.rects.push((format!("download:{event_id}"), r.rect));
                if r.clicked() {
                    cx.out.download.push(a.source.clone());
                }
            }
            None => {
                let r = crate::clickable::pointer(ui.small_button("Download"));
                cx.out.rects.push((format!("download:{event_id}"), r.rect));
                if r.clicked() {
                    cx.out.download.push(a.source.clone());
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-106
    #[test]
    fn a_day_is_today_yesterday_or_a_date_and_the_time_is_the_local_clock() {
        let now = t::now();
        assert_eq!(day_label(now), "Today");
        assert_eq!(day_label(now - 86_400), "Yesterday");
        let old = day_label(now - 10 * 86_400);
        assert!(!old.is_empty() && old != "Today" && old != "Yesterday", "{old}");
        let c = stamp(now);
        assert_eq!((c.len(), c.as_bytes()[2]), (5, b':'), "{c}");
        assert_eq!(hue("@a:x"), hue("@a:x"));
        assert_ne!(hue("@a:x"), hue("@b:x"));
    }

    // spec: PPL-016
    #[test]
    fn ppl_016_a_sender_known_as_a_person_shows_the_colour_of_the_person_and_others_keep_the_hash_colour() {
        use crate::people::colour::views_tests::{vault, ANNA_MATRIX};
        use crate::people::colour::{Hue, Mode};
        let sender = |user_id: &str, name: &str| Sender { user_id: user_id.into(), name: name.into(), avatar: None };
        let (_v, _d) = vault("chat", Mode::Auto);
        let p = theme::palette();
        let blue = Hue::parse("blue").unwrap();
        // by the Matrix id, whatever the display name; else by the name
        for s in [sender(ANNA_MATRIX, "someone"), sender("@x:example.org", "Anna")] {
            assert_eq!(name_colour(&s), blue.text(&p), "{s:?}");
            assert_eq!(circle_colour(&s), Surface::One(blue.surface(&p)), "{s:?}");
        }
        // everyone else keeps today's colour of the user
        let other = sender("@frank:example.org", "Frank");
        assert_eq!(name_colour(&other), hue("@frank:example.org"));
        assert_eq!(circle_colour(&other), Surface::One(hue("@frank:example.org")));
        // with the colours off nobody has one
        let (_v, _d) = vault("chat-off", Mode::Off);
        assert_eq!(name_colour(&sender(ANNA_MATRIX, "Anna")), hue(ANNA_MATRIX));
    }

    /// The texts a drawing paints, one per label.
    fn painted(mut draw: impl FnMut(&mut Ui)) -> Vec<String> {
        fn collect(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 900.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default().show(ui, |ui| draw(ui));
        });
        out.textures_delta.clear();
        let mut texts = vec![];
        out.shapes.iter().for_each(|s| collect(&s.shape, &mut texts));
        texts
    }

    // spec: CHAT-506
    #[test]
    fn chat_506_the_html_of_the_converter_is_drawn_like_a_received_formatted_body() {
        let convert = |t: &str| crate::chat::composer::markdown::convert(t).unwrap().shown_html();
        // a table of the converter is cut into its rows and cells, the text around it stays
        let html = convert("intro\n\n| a | b |\n|---|---|\n| 1 | **2** |\n\nafter");
        let cell = |header, html| Cell { header, html };
        assert_eq!(split_tables(&html), [Block::Html("<p>intro</p>"), Block::Table(vec![vec![cell(true, "a"), cell(true, "b")], vec![cell(false, "1"), cell(false, "<strong>2</strong>")]]), Block::Html("<p>after</p>")]);
        // a received table (any case, attributes, no closing tags) is read the same
        assert_eq!(split_tables("<TABLE border=1><TR><TH>x<TD>y</TR></TABLE>"), [Block::Table(vec![vec![cell(true, "x<TD>y")]])], "an unclosed cell runs to the end of its row");
        assert_eq!(split_tables("<table><tr><td>1</td><td>2</td></tr><tr></tr></table>tail"), [Block::Table(vec![vec![cell(false, "1"), cell(false, "2")], vec![]]), Block::Html("tail")]);
        assert_eq!(split_tables("no table"), [Block::Html("no table")]);
        assert_eq!(split_tables("<tablet>not a table</tablet>"), [Block::Html("<tablet>not a table</tablet>")]);
        assert_eq!(split_tables(""), [Block::Html("")]);
        // what the converter writes is drawn: the table as a grid of cells, the lists, the quote and the heading as text
        let drawn = painted(|ui| drop(html_view(ui, &html, 14.0, Color32::WHITE)));
        for want in ["intro", "a", "b", "1", "2", "after"] {
            assert!(drawn.iter().any(|t| t == want), "{want} is drawn: {drawn:?}");
        }
        let rich = convert("# Title\n\n> quote\n\n1. one\n2. two\n   - nested\n\n---\n\n```rust\nlet x = 1;\n```");
        let drawn = painted(|ui| drop(html_view(ui, &rich, 14.0, Color32::WHITE)));
        let all = drawn.join("\n");
        for want in ["Title", "> quote", "1. one", "2. two", "  - nested", "---", "let x = 1;"] {
            assert!(all.contains(want), "{want} is drawn: {all:?}");
        }
        // the timeline's text is the same drawing: a received message with this HTML paints what the preview paints
        let received = Message { kind: MsgKind::Text, body: "x".into(), formatted: Some(rich.clone()), edited: false, attachment: None };
        assert_eq!(painted(|ui| text(ui, &received, Color32::WHITE)), painted(|ui| drop(html_view(ui, &rich, 14.0, Color32::WHITE))));
        let received = Message { formatted: Some(html.clone()), ..received };
        assert_eq!(painted(|ui| text(ui, &received, Color32::WHITE)), painted(|ui| drop(html_view(ui, &html, 14.0, Color32::WHITE))));
        // without formatting the plain text is drawn
        let plain = Message { formatted: None, body: "just text".into(), ..received };
        assert_eq!(painted(|ui| text(ui, &plain, Color32::WHITE)), ["just text"]);
    }

    // spec: CHAT-163
    #[test]
    fn chat_163_a_message_says_its_day_and_the_hover_and_the_room_list_say_the_date() {
        // a fixed moment: Thursday 12 Nov 2026, 14:05 local time
        let at = |days_ago: i64| t::local_to_utc(t::days_from_civil(2026, 11, 12) - days_ago, 14 * 3600 + 5 * 60);
        let _clock = t::pin_now(at(0) + 3600);
        assert_eq!(stamp(at(0)), "14:05", "today: the clock only");
        assert_eq!(stamp(at(1)), "11 Nov, 14:05");
        assert_eq!(stamp(at(400)), "8 Oct 2025, 14:05", "another year: with the year");
        assert_eq!(full_time(at(0)), "Thu, 12 Nov 2026, 14:05");
        assert_eq!(full_time(at(3)), "Mon, 9 Nov 2026, 14:05");
        assert_eq!((activity(at(0)), activity(at(1)), activity(at(6))), ("14:05".to_string(), "Wed".to_string(), "Fri".to_string()));
        assert_eq!((activity(at(7)), activity(at(20)), activity(at(400))), ("5 Nov".to_string(), "23 Oct".to_string(), "8 Oct 2025".to_string()));
        assert_eq!((activity(0), activity(at(-2))), (String::new(), "14 Nov".to_string()), "no message: nothing; a time ahead: the date");
    }
}
