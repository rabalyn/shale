//! Importing things into the vault as tagged notes: e-mails (with their attachments and,
//! optionally, the original message), calendar events, any other files, and dropped text.
//! Each e-mail / event becomes one note named "<date> <subject>", in a chosen folder, with
//! the tags in the note's properties so the tag list finds it.

use crate::calendar::ics::{self, Event};
use crate::calendar::store::Occ;
use crate::mail::{self, Mail};
use crate::media;
use crate::thread;
use crate::time as t;
use crate::vault::{rel_to_string, Vault};
use std::path::{Path, PathBuf};

pub mod addon;
#[cfg(test)]
mod addon_tests;
#[cfg(test)]
mod dataflow_tests;
mod diagrams;
pub mod dialog;
pub mod docx;
pub(crate) mod docx_look;
#[cfg(test)]
mod docx_look_tests;
#[cfg(test)]
pub(crate) mod docx_tests;
/// What another program hands over in a drop (a whole message, calendar data, links, text,
/// Thunderbird lookups): only Wayland delivers those kinds (IMP-011); `wl_drop.rs` is their one source.
#[cfg(target_os = "linux")]
mod from_programs;
pub mod mail_segments;
#[cfg(test)]
mod mail_segments_tests;
pub mod mail_text;
#[cfg(test)]
mod mail_text_tests;
pub mod own_text;
#[cfg(test)]
mod own_text_tests;
pub mod people;
pub mod reuse;
pub mod save_again;
#[cfg(test)]
mod signature_tests;
pub mod summary;
pub mod tagwords;
#[cfg(all(test, target_os = "linux"))]
mod tb_fixture_tests;
// Thunderbird's own mail folders, looked up for dropped messages (Wayland, IMP-008)
#[cfg(target_os = "linux")]
pub mod tb_store;
#[cfg(target_os = "linux")]
pub mod wl_drop;
pub use diagrams::diagram_items;
#[cfg(target_os = "linux")]
pub use from_programs::{file_uri, items_from_parts};
#[cfg(all(target_os = "linux", test))]
pub use from_programs::{items_from_drop, text_of};

#[derive(Clone, Debug)]
pub enum Source {
    /// `original`: file name and bytes of the message (kept when asked to)
    Email {
        mail: Mail,
        original: (String, Vec<u8>),
    },
    Event {
        event: Box<Event>,
        calendar: String,
        original: Option<(String, Vec<u8>)>,
    },
    Files(Vec<PathBuf>),
    /// an image, PDF or audio file, saved as a file in the media folder, no note (IMP-031);
    /// `name`: its file name as it came; `how`: for a file from outside the vault, a copy in the
    /// media folder or a link to the file where it is (MEDIA-019)
    Media {
        what: What,
        name: String,
        data: MediaData,
        how: media::intake::Choice,
    },
    /// a Markdown file, imported as a note with its text as it is (IMP-033); `lift`: its headings
    /// move up so the highest is `#` (IMP-034), only when it has none and the box is ticked
    Markdown {
        name: String,
        text: String,
        lift: bool,
    },
    /// a Word file, imported as a note by pandoc (IMP-035). Without `pandoc` it is saved as an
    /// attachment (IMP-035). `lift`: the headings move up when the note has no `#` (IMP-034).
    /// `ready`: the result of the run when the dialog has made it ahead of time in a job (else
    /// `import` runs pandoc itself)
    Docx {
        name: String,
        path: PathBuf,
        pandoc: Option<PathBuf>,
        lift: bool,
        ready: Option<Result<std::sync::Arc<docx::Prepared>, String>>,
    },
    /// text dropped from another program (Wayland, IMP-011)
    #[cfg(target_os = "linux")]
    Text(String),
    /// a Mastodon / Bluesky post (or thread) with its pictures; `network` is "Mastodon" / "Bluesky"
    Social {
        saved: crate::social::note::SavedPost,
        network: &'static str,
        replies: bool,
    },
    /// a web page saved by the browser extension (CLIP-073): `file` is its spool file, deleted after the note is
    /// written or when the person cancels
    Clip {
        clip: Box<crate::clip::Clip>,
        file: PathBuf,
        /// where its note and pictures go below the addons folder (ADDON-017, ADDON-018)
        place: crate::clip::import::Place,
    },
}

/// Where the bytes of a media item come from.
#[derive(Clone, Debug)]
pub enum MediaData {
    /// a file on this computer
    Path(PathBuf),
    /// bytes a program handed over or that were downloaded
    #[cfg(any(target_os = "linux", test))]
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug)]
pub struct Item {
    pub source: Source,
    pub include: bool,
    /// the new note's name
    pub title: String,
    /// e-mail: which attachments to bring along
    pub att_on: Vec<bool>,
    /// imported before, as this note
    pub already: Option<PathBuf>,
    /// the people of an e-mail or event (linked to their contact notes)
    pub people: Vec<crate::import::people::Person>,
    /// e-mail, post: the notes of the vault it continues, as a suggestion (IMP-068, SOC-071)
    pub continues: Option<Continues>,
}

/// An e-mail or post that continues notes of the vault: found by the reply headers, offered in the Import
/// dialog as "Continues [[note]]" (IMP-068, ADR-0032), or an earlier item of the same import.
#[derive(Clone, Debug)]
pub struct Continues {
    /// the notes it may continue, the nearest first
    pub candidates: Vec<thread::Candidate>,
    /// where the mail goes in the chain of each candidate's thread (same order)
    pub plans: Vec<thread::Plan>,
    /// the earlier items of the same import it continues, the nearest first (IMP-074); shown as
    /// text, not a choice: the chain of the batch does not depend on it
    pub batch: Vec<usize>,
    /// the candidate that is chosen
    pub chosen: usize,
    /// the tick box: link the new note into the chain
    pub on: bool,
    /// the answer to "Keep the thread in date order?" when the mail is older than a note of the
    /// thread: true = Update, false = Leave the chain (IMP-071). Asked once per thread of the
    /// batch (IMP-074): the answer of the first item that asks counts for the whole thread.
    pub update: bool,
    /// the thread of the batch the item belongs to: the smallest item number of it (IMP-074)
    pub group: usize,
}

impl Continues {
    /// The note the mail continues.
    pub fn anchor(&self) -> Option<&Path> {
        self.candidates.get(self.chosen).map(|c| c.rel.as_path())
    }

    /// Where the mail goes in the chain of the chosen note's thread.
    pub fn plan(&self) -> Option<&thread::Plan> {
        self.plans.get(self.chosen)
    }
}

/// What the thread data of a mail is: its ids as the thread properties write them (IMP-067).
fn angle(id: &str) -> String {
    let bare = thread::bare_id(id);
    if bare.is_empty() {
        String::new()
    } else {
        format!("<{bare}>")
    }
}

/// The ids of a mail for the matching and the chain (ADR-0032).
pub fn mail_ident(mail: &Mail) -> thread::Ident {
    let stamp = mail.date.map(|d| local_stamp(d, false)).unwrap_or_else(|| mail.date_raw.clone());
    thread::Ident { id: thread::bare_id(&mail.message_id), in_reply_to: thread::bare_id(&mail.in_reply_to), references: thread::bare_ids(&mail.references), network: String::new(), date_key: thread::date_key(&stamp) }
}

/// The ids of an item that can continue a thread: an e-mail or a post; `None` for other items.
fn thread_ident(source: &Source) -> Option<thread::Ident> {
    match source {
        Source::Email { mail, .. } => Some(mail_ident(mail)),
        Source::Social { saved, .. } => Some(crate::social::note::post_ident(saved)),
        _ => None,
    }
}

/// For each thread of the batch that has to change the chain in the middle (a new note comes before
/// a note of the vault, IMP-071): the first ticked item that asks "Keep the thread in date order?"
/// and how many notes of the vault the thread changes. The question is asked once per thread, and
/// the answer of that item counts for the whole thread (IMP-074). Keyed by `Continues::group`.
pub fn older_questions(items: &[Item]) -> std::collections::HashMap<usize, (usize, usize)> {
    let mut asks: std::collections::HashMap<usize, (Option<usize>, std::collections::HashSet<&Path>)> = Default::default();
    for (i, c) in items.iter().enumerate().filter(|(_, it)| it.include).filter_map(|(i, it)| it.continues.as_ref().filter(|c| c.on).map(|c| (i, c))) {
        let Some(plan) = c.plan() else { continue };
        let e = asks.entry(c.group).or_default();
        e.0 = e.0.or(plan.is_older().then_some(i));
        e.1.extend(plan.previous.iter().chain(&plan.next).map(PathBuf::as_path));
    }
    asks.into_iter().filter_map(|(g, (first, notes))| first.map(|i| (g, (i, notes.len())))).collect()
}

/// The chain of a batch, planned before anything is written (IMP-070, IMP-071, IMP-074, SOC-072):
/// the whole batch and the notes of its threads in the vault, in date order. A thread that would change
/// the chain in the middle only when the person said Update; "Leave the chain" writes no link of
/// that thread and touches nothing.
#[derive(Default)]
struct BatchChain {
    /// the note of the vault right before / after the item
    before: std::collections::HashMap<usize, PathBuf>,
    after: std::collections::HashMap<usize, PathBuf>,
    /// items that are neighbours: (earlier, later); linked once both are written
    between: Vec<(usize, usize)>,
}

impl BatchChain {
    fn plan(vault: &Vault, items: &[Item]) -> BatchChain {
        let entries: Vec<thread::Entry> = items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.include)
            .filter_map(|(i, it)| {
                let ident = thread_ident(&it.source)?;
                let anchor = match it.continues.as_ref() {
                    Some(c) if !c.on => return None,
                    Some(c) => c.anchor().filter(|a| vault.notes.contains_key(*a)).map(Path::to_path_buf),
                    None => None,
                };
                Some(thread::Entry { item: i, ident, anchor })
            })
            .collect();
        if entries.len() < 2 && !entries.iter().any(|e| e.anchor.is_some()) {
            return BatchChain::default();
        }
        let questions = older_questions(items);
        let mut out = BatchChain::default();
        for g in thread::Index::build(vault).plan_batch(&entries) {
            let asker = g.items.iter().find_map(|i| items[*i].continues.as_ref().and_then(|c| questions.get(&c.group)).map(|(a, _)| *a));
            if g.older && asker.is_some_and(|a| items[a].continues.as_ref().is_some_and(|c| !c.update)) {
                continue;
            }
            for (a, b) in g.links {
                match (a, b) {
                    (thread::Node::Item(x), thread::Node::Item(y)) => out.between.push((x, y)),
                    (thread::Node::Item(x), thread::Node::Note(p)) => {
                        out.after.insert(x, p);
                    }
                    (thread::Node::Note(p), thread::Node::Item(y)) => {
                        out.before.insert(y, p);
                    }
                    (thread::Node::Note(_), thread::Node::Note(_)) => {}
                }
            }
        }
        out
    }

    /// The links the note of item `i` gets to notes of the vault, and the neighbours that get a link
    /// to it (the property to set).
    fn of(&self, vault: &Vault, i: usize) -> (Chain, Vec<(PathBuf, &'static str)>) {
        let (previous, next) = (self.before.get(&i), self.after.get(&i));
        let chain = Chain { previous: previous.map(|p| people::link_to(vault, p)), next: next.map(|p| people::link_to(vault, p)) };
        let neighbours = [(previous, "next"), (next, "previous")].into_iter().filter_map(|(p, k)| p.map(|p| (p.clone(), k))).collect();
        (chain, neighbours)
    }
}

/// Search the vault for the notes each e-mail and post of `items` continues, by its reply ids only
/// (IMP-068, SOC-071), and put the suggestion in `Item::continues` (ticked; the older-mail question starts
/// with Update). Items that have a suggestion already keep it.
pub fn find_continues(vault: &Vault, items: &mut [Item]) {
    if !items.iter().any(|i| i.continues.is_none() && matches!(i.source, Source::Email { .. } | Source::Social { .. })) {
        return;
    }
    let index = thread::Index::build(vault);
    // the other items of the batch count as notes too (IMP-074): an item continues an earlier one
    let idents: Vec<(usize, thread::Ident)> = items.iter().enumerate().filter(|(_, i)| i.include).filter_map(|(k, i)| thread_ident(&i.source).map(|id| (k, id))).collect();
    let with_items = index.with_items(&idents);
    let groups = thread::components(&idents);
    for ((k, ident), group) in idents.iter().zip(groups) {
        if items[*k].continues.is_some() {
            continue;
        }
        let (mut candidates, mut batch) = (Vec::new(), Vec::new());
        for c in with_items.matches(ident) {
            match thread::item_of(&c.rel) {
                None => candidates.push(c),
                Some(j) => {
                    let earlier = idents.iter().find(|(x, _)| *x == j).is_some_and(|(_, o)| j != *k && (c.date_key.as_str(), o.id.as_str()) < (ident.date_key.as_str(), ident.id.as_str()));
                    if earlier {
                        batch.push(j);
                    }
                }
            }
        }
        if candidates.is_empty() && batch.is_empty() {
            continue;
        }
        let plans = candidates.iter().map(|c| index.plan(ident, &c.rel)).collect();
        items[*k].continues = Some(Continues { candidates, plans, batch, chosen: 0, on: true, update: true, group });
    }
}

/// The folder the first ticked continuation of a note of the vault points to: where the Import
/// dialog presets its folder (IMP-069). A continuation of another item of the import has no folder
/// of its own: the items of a thread follow the note of the vault they continue, or, with none, the
/// folder together (IMP-074).
pub fn continued_folder(items: &[Item]) -> Option<String> {
    items.iter().filter(|i| i.include).filter_map(|i| i.continues.as_ref().filter(|c| c.on)).find_map(|c| c.anchor()).map(|a| rel_to_string(a.parent().unwrap_or(Path::new(""))))
}

impl Item {
    /// Whether it is a picture, PDF, sound or video file from outside the vault `root`: what can
    /// be linked where it is instead of copied (MEDIA-019).
    pub fn outside_media(&self, root: &Path) -> bool {
        matches!(&self.source, Source::Media { data: MediaData::Path(p), .. } if media::intake::asks(root, std::slice::from_ref(p)))
    }

    pub fn kind(&self) -> std::borrow::Cow<'static, str> {
        match &self.source {
            Source::Email { .. } => "E-mail".into(),
            Source::Event { .. } => "Event".into(),
            Source::Files(_) => "Files".into(),
            Source::Markdown { .. } => "Markdown note".into(),
            Source::Docx { pandoc: Some(_), .. } => "Word document".into(),
            Source::Docx { pandoc: None, .. } => "Files".into(),
            Source::Media { what: What::Media(kind), .. } => kind.label().into(),
            Source::Media { what: What::Diagram(_), .. } => "Diagram".into(),
            #[cfg(target_os = "linux")]
            Source::Text(_) => "Text".into(),
            Source::Clip { .. } => "Web page".into(),
            Source::Social { saved, .. } if saved.thread.len() > 1 => format!("Thread ({} posts)", saved.thread.len()).into(),
            Source::Social { .. } => "Post".into(),
        }
    }

    /// The text to look for tags in: subject, message, attachment names; event title, place,
    /// notes; file names; the text.
    pub fn tag_text(&self) -> String {
        match &self.source {
            Source::Email { mail, .. } => format!("{}\n{}\n{}", mail.subject, mail.text, mail.attachments.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(" ")),
            Source::Event { event, .. } => format!("{}\n{}\n{}", event.summary, event.location, event.description),
            Source::Files(p) => p.iter().map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()).collect::<Vec<_>>().join(" "),
            Source::Media { name, .. } => name.clone(),
            Source::Markdown { text, .. } => text.clone(),
            Source::Clip { clip, .. } => format!("{}\n{}", clip.title, clip.url),
            Source::Docx { path, .. } => path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            #[cfg(target_os = "linux")]
            Source::Text(t) => t.clone(),
            Source::Social { saved, .. } => {
                saved.thread.iter().map(|p| format!("{}\n{}", crate::html_markdown::plain_text(&p.text_markdown), p.media.iter().map(|m| m.alt.as_str()).collect::<Vec<_>>().join(" "))).collect::<Vec<_>>().join("\n")
            }
        }
    }

    /// One line describing it (sender, date, attachments…).
    pub fn detail(&self) -> String {
        match &self.source {
            Source::Email { mail, .. } => {
                let n = mail.attachments.len();
                let when = mail.date.map(|d| local_stamp(d, false)).unwrap_or_else(|| mail.date_raw.clone());
                format!("from {} · {when}{}", mail::display_name(&mail.from), if n > 0 { format!(" · {n} attachment{}", if n == 1 { "" } else { "s" }) } else { String::new() })
            }
            Source::Event { event, calendar, .. } => {
                format!("{} · {calendar}", crate::calendar::ui::when_text(&occ_of(event)))
            }
            Source::Files(p) => p.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).collect::<Vec<_>>().join(", "),
            Source::Media { name, data, .. } => match data {
                MediaData::Path(p) => format!("{name} · from {}", p.parent().map(|d| d.display().to_string()).unwrap_or_default()),
                #[cfg(any(target_os = "linux", test))]
                MediaData::Bytes(b) => format!("{name} · {}", dialog::size_text(b.len())),
            },
            Source::Markdown { name, text, .. } => format!("{name} · {} characters", text.chars().count()),
            Source::Clip { clip, .. } => format!("{} · {} picture{}", clip.url, clip.images.len(), if clip.images.len() == 1 { "" } else { "s" }),
            Source::Docx { name, path, .. } => format!("{name} · from {}", path.parent().map(|d| d.display().to_string()).unwrap_or_default()),
            #[cfg(target_os = "linux")]
            Source::Text(s) => format!("{} characters of text", s.chars().count()),
            Source::Social { saved, network, .. } => {
                let first = &saved.thread[0];
                let n = saved.media.len();
                let when = if first.created_at == 0 { String::new() } else { format!(" · {}", local_stamp(first.created_at, false)) };
                format!("{} (@{}) on {network}{when}{}", first.author.name(), first.author.handle, if n > 0 { format!(" · {n} file{}", if n == 1 { "" } else { "s" }) } else { String::new() })
            }
        }
    }

    /// Something that went wrong while the post was fetched (pictures, the thread), if anything.
    pub fn warning(&self) -> Option<String> {
        if let Source::Docx { pandoc: None, .. } = &self.source {
            return Some(format!("{}. The file is saved as an attachment.", docx::MISSING));
        }
        let Source::Social { saved, .. } = &self.source else { return None };
        let mut parts = vec![];
        if let Some(e) = &saved.thread_error {
            parts.push(format!("The rest of the thread could not be fetched ({e}); only this post is saved."));
        }
        if !saved.failed_media.is_empty() {
            let n = saved.failed_media.len();
            parts.push(format!("{n} picture{} or video{} could not be downloaded; the note links to {} instead.", if n == 1 { "" } else { "s" }, if n == 1 { "" } else { "s" }, if n == 1 { "it" } else { "them" }));
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" "))
        }
    }

    /// The line that marks a note as made from this item (to spot a second import).
    fn marker(&self) -> Option<String> {
        match &self.source {
            Source::Email { mail, .. } if !mail.message_id.is_empty() => Some(format!("message-id: {}", yaml(&mail.message_id))),
            Source::Event { event, .. } if !event.uid.is_empty() => Some(format!("event-uid: {}", yaml(&event_key(event)))),
            _ => None,
        }
    }
}

/// Which event (and, for a repeating one, which date) a note was made from.
fn event_key(e: &Event) -> String {
    // the same one-line form as in the note (`inert_event`), so the marker finds it again
    let uid = crate::remote_text::neutralise(&crate::remote_text::plain_name(&e.uid));
    match e.recurrence_id {
        Some(r) => format!("{uid}#{r}"),
        None => uid,
    }
}

fn occ_of(e: &Event) -> Occ {
    Occ { source: 0, event: 0, start: e.start, end: e.end, all_day: e.all_day }
}

fn today_ymd() -> (i32, u32, u32) {
    media::local_date()
}

fn ymd_text((y, m, d): (i32, u32, u32)) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

/// Local date of a UTC time.
fn local_ymd(utc: i64) -> (i32, u32, u32) {
    t::civil_from_days(t::utc_to_local(utc).0)
}

/// "2026-11-13 10:22" (local time), or just the date.
pub(crate) fn local_stamp(utc: i64, date_only: bool) -> String {
    let (day, secs) = t::utc_to_local(utc);
    let d = ymd_text(t::civil_from_days(day));
    if date_only {
        d
    } else {
        format!("{d} {}", t::hhmm(secs))
    }
}

pub(crate) fn event_ymd(e: &Event) -> (i32, u32, u32) {
    if e.all_day {
        t::civil_from_days(e.start.div_euclid(86_400))
    } else {
        local_ymd(e.start)
    }
}

pub(crate) fn safe_title(s: &str) -> String {
    let s: String = s.chars().map(|c| if c == '/' || c == '\n' || c == '\r' || c == '\t' { ' ' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s: String = s.chars().take(90).collect();
    crate::markdown::link_safe_name(s.trim())
}

pub fn email_item(mail: Mail, original: (String, Vec<u8>)) -> Item {
    let date = mail.date.map(local_ymd).unwrap_or_else(today_ymd);
    let subject = if mail.subject.trim().is_empty() { "(no subject)".to_string() } else { mail.subject.clone() };
    let title = safe_title(&format!("{} {subject}", ymd_text(date)));
    let att_on = mail.attachments.iter().map(|a| attachment_starts_on(a, true)).collect();
    Item { source: Source::Email { mail, original }, include: true, title, att_on, already: None, people: vec![], continues: None }
}

/// Whether an attachment of a message starts ticked in the dialog. Small pictures inside the text
/// are mostly logos in signatures and start unticked; so do signature parts (crypto signatures,
/// signature pictures, IMP-059) while `skip_signatures` is on (IMP-060).
fn attachment_starts_on(a: &mail::Attachment, skip_signatures: bool) -> bool {
    if a.kind != mail::AttKind::Content && skip_signatures {
        return false;
    }
    a.kind == mail::AttKind::CryptoSignature || !(a.inline && a.data.len() < 30_000)
}

/// The Import dialog's "Skip signatures" box (IMP-061): the signature parts of the e-mail items go
/// back to their start state for the new value; the other attachments keep the user's ticks.
pub fn apply_skip_signatures(items: &mut [Item], skip: bool) {
    for it in items {
        if let Source::Email { mail, .. } = &it.source {
            for (a, on) in mail.attachments.iter().zip(it.att_on.iter_mut()) {
                if a.kind != mail::AttKind::Content {
                    *on = attachment_starts_on(a, skip);
                }
            }
        }
    }
}

/// An item for a stored message, like a dropped `.eml` file: the original is kept under
/// `file_name` (default: the subject).
pub fn eml_item(raw: Vec<u8>, file_name: Option<&str>) -> Item {
    let m = mail::parse(&raw);
    let name = file_name.map(String::from).unwrap_or_else(|| format!("{}.eml", if m.subject.trim().is_empty() { "message".to_string() } else { safe_title(&m.subject) }));
    email_item(m, (name, raw))
}

/// An item for a saved post or thread (see `social::note::fetch_saved`). All its files are ticked.
/// `replies`: include the replies of other people (the dialog's tick box; off by default).
pub fn social_item(saved: crate::social::note::SavedPost, network: &'static str, replies: bool) -> Item {
    let title = crate::social::note::post_title(&saved.thread[0]);
    let att_on = vec![true; saved.media.len()];
    Item { source: Source::Social { replies: replies && !saved.replies.is_empty(), saved, network }, include: true, title, att_on, already: None, people: vec![], continues: None }
}

pub fn event_item(event: Event, calendar: String, original: Option<(String, Vec<u8>)>) -> Item {
    let title = safe_title(&format!("{} {}", ymd_text(event_ymd(&event)), if event.summary.trim().is_empty() { "Event" } else { event.summary.trim() }));
    Item { source: Source::Event { event: Box::new(event), calendar, original }, include: true, title, att_on: vec![], already: None, people: vec![], continues: None }
}

fn files_item(paths: Vec<PathBuf>) -> Item {
    let title = if paths.len() == 1 { paths[0].file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "File".into()) } else { format!("{} Files", ymd_text(today_ymd())) };
    Item { source: Source::Files(paths), include: true, title: safe_title(&title), att_on: vec![], already: None, people: vec![], continues: None }
}

/// What the Import does with Word files (IMP-035, IMP-036).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Word {
    /// the setting is off: a `.docx` is an attachment like any other file (IMP-031)
    #[default]
    Off,
    /// the setting is on; the pandoc that was found, if any
    On(Option<PathBuf>),
}

/// Make Word items of the `.docx` files that `items_from_paths` left in its "Files" items, when the
/// Word import is on (IMP-035); the other files stay where they are.
pub fn word_items(items: &mut Vec<Item>, word: &Word) {
    let Word::On(pandoc) = word else { return };
    let is_docx = |p: &PathBuf| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"));
    let mut out: Vec<Item> = Vec::new();
    for it in items.drain(..) {
        match it.source {
            Source::Files(paths) if paths.iter().any(is_docx) => {
                let (words, rest): (Vec<PathBuf>, Vec<PathBuf>) = paths.into_iter().partition(is_docx);
                out.extend(words.into_iter().map(|p| docx::docx_item(p, pandoc.clone())));
                if !rest.is_empty() {
                    out.push(files_item(rest));
                }
            }
            source => out.push(Item { source, ..it }),
        }
    }
    *items = out;
}

/// What a [`Source::Media`] item is.
#[derive(Clone, Debug)]
pub enum What {
    Media(media::Kind),
    /// a file a diagram format claims, with the suffix it is claimed by (EXT-519)
    Diagram(String),
}

/// An item for a Markdown file (IMP-033): a note named like the file, its text unchanged unless
/// the headings are lifted (IMP-034), which is ticked when the text has headings but no `#`.
pub fn markdown_item(name: String, text: String) -> Item {
    let title = safe_title(&Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| name.clone()));
    let lift = crate::markdown::lift_headings(&text).is_some();
    Item { source: Source::Markdown { name, text, lift }, include: true, title, att_on: vec![], already: None, people: vec![], continues: None }
}

/// An item for a web page of the spool (CLIP-073): its name is the one the importer would give the note.
pub fn clip_item(file: PathBuf, clip: crate::clip::Clip, place: crate::clip::import::Place) -> Item {
    let title = crate::clip::import::stem(&clip, crate::time::now());
    Item { source: Source::Clip { clip: Box::new(clip), file, place }, include: true, title, att_on: vec![], already: None, people: vec![], continues: None }
}

/// An item for a picture, PDF or audio file; its title is the file name the file is saved under.
pub fn media_item(kind: media::Kind, name: String, data: MediaData) -> Item {
    Item { source: Source::Media { what: What::Media(kind), name: name.clone(), data, how: Default::default() }, include: true, title: name, att_on: vec![], already: None, people: vec![], continues: None }
}

fn calendar_items(ics: &[u8], calendar: &str, file_name: &str) -> Vec<Item> {
    let text = String::from_utf8_lossy(ics);
    let events = ics::parse_ics(&text);
    let single = events.iter().filter(|e| e.recurrence_id.is_none()).count() <= 1;
    events
        .into_iter()
        .filter(|e| e.recurrence_id.is_none())
        .map(|e| {
            // the calendar file is kept with the note only when it holds just this event
            let original = if single { Some((file_name.to_string(), ics.to_vec())) } else { Some((format!("{}.ics", safe_title(&e.summary)), ics::to_ics("", std::slice::from_ref(&e)).into_bytes())) };
            event_item(e, calendar.to_string(), original)
        })
        .collect()
}

/// The kinds of file the Import dialog's picker narrows to (IMP-075): all files first (they are all
/// importable), then each kind the import reads: mails, events, notes, pictures, PDFs, sounds and
/// videos, Word files.
pub fn pick_filters() -> Vec<crate::file_picker::Filter> {
    use crate::file_picker::Filter;
    let sounds_and_videos: Vec<&str> = media::media_extensions().collect();
    vec![
        Filter::new("All files", &[]),
        Filter::new("Mail (.eml)", &["eml"]),
        Filter::new("Events (.ics)", &["ics"]),
        Filter::new("Notes (.md)", &["md", "markdown"]),
        Filter::new("Pictures", &media::IMAGE_EXTS),
        Filter::new("PDF files", &["pdf"]),
        Filter::new("Sounds and videos", &sounds_and_videos),
        Filter::new("Word files (.docx)", &["docx"]),
    ]
}

/// Items for dropped / chosen files. Returns the items and messages about what was skipped.
pub fn items_from_paths(paths: &[PathBuf]) -> (Vec<Item>, Vec<String>) {
    let mut items = Vec::new();
    let mut notes = Vec::new();
    let mut plain = Vec::new();
    for p in paths {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if p.is_dir() {
            notes.push(format!("“{name}” is a folder; drop the files inside it instead."));
            continue;
        }
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        match ext.as_str() {
            "eml" => match crate::limits::read_capped(p, crate::limits::MAX_DECODED_BYTES as u64) {
                Ok(raw) => items.push(email_item(mail::parse(&raw), (name, raw))),
                Err(e) => notes.push(format!("Could not read “{name}”: {e}")),
            },
            "ics" => match crate::limits::read_capped(p, crate::limits::MAX_DECODED_BYTES as u64) {
                Ok(raw) => {
                    let found = calendar_items(&raw, &name, &name);
                    if found.is_empty() {
                        notes.push(format!("“{name}” holds no events."));
                    }
                    items.extend(found);
                }
                Err(e) => notes.push(format!("Could not read “{name}”: {e}")),
            },
            "md" | "markdown" => match crate::fsutil::read_to_string(p) {
                Ok(mut text) => {
                    // it becomes a new note: its properties would be put above a byte order mark (#1479)
                    crate::vault::strip_mark(&mut text);
                    // UTF-16 without a mark is no text of a note: refused with the reason of the vault, not read with a replacement after every letter
                    if let Some(why) = crate::vault::utf16_reason(text.as_bytes()) {
                        notes.push(format!("Could not read “{name}”: {why}"));
                        continue;
                    }
                    // a NUL becomes U+FFFD (nothing is lost, #1487), and the person is told
                    let fixed = match crate::remote_text::replace_nul(&text) {
                        std::borrow::Cow::Owned(fixed) => Some(fixed),
                        std::borrow::Cow::Borrowed(_) => None,
                    };
                    if let Some(fixed) = fixed {
                        notes.push(format!("A NUL character in “{name}” was replaced by \u{fffd}."));
                        text = fixed;
                    }
                    items.push(markdown_item(name, text));
                }
                Err(e) => notes.push(format!("Could not read “{name}”: {e}")),
            },
            _ if p.is_file() => match media::media_kind(p) {
                Some(kind) => items.push(media_item(kind, name, MediaData::Path(p.clone()))),
                None => plain.push(p.clone()),
            },
            _ => notes.push(format!("“{name}” was not found.")),
        }
    }
    if !plain.is_empty() {
        items.push(files_item(plain));
    }
    (items, notes)
}

/// Find the people of e-mails and events and their contact notes in the address books `dirs` (PPL-001).
pub fn find_people(vault: &Vault, dirs: &[String], items: &mut [Item]) {
    let contacts = crate::import::people::Contacts::index(vault, dirs);
    for it in items.iter_mut() {
        if !it.people.is_empty() {
            continue;
        }
        it.people = match &it.source {
            Source::Email { mail, .. } => crate::import::people::of_mail(mail, &contacts),
            Source::Event { event, .. } => crate::import::people::of_event(event, &contacts),
            _ => vec![],
        };
    }
}

/// Mark items that were imported before (same message / event) and leave them out by default.
pub fn mark_duplicates(vault: &Vault, items: &mut [Item]) {
    for it in items.iter_mut() {
        // the same note every time (first path in order), whatever order the index has
        if let Some(p) = own_text::found(vault, it) {
            it.already = Some(p);
            it.include = false;
        }
    }
}

/// "building-b, Beamer #status" → ["building-b", "Beamer", "status"] (as tags can be written).
pub fn parse_tags(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in s.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        let tag: String = raw.trim().trim_start_matches('#').chars().filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '/')).collect();
        let tag = tag.trim_matches('/').to_string();
        if !tag.is_empty() && !tag.chars().all(|c| c.is_ascii_digit()) && !out.iter().any(|o| o.eq_ignore_ascii_case(&tag)) {
            out.push(tag);
        }
    }
    out
}

/// A folder typed in the dialog → a safe vault-relative folder.
pub fn clean_folder(s: &str) -> Result<PathBuf, String> {
    // the one check for typed vault paths (VAULT-018)
    crate::vault_path::VaultPath::parse(s).map(|p| p.into_path_buf()).map_err(|e| e.to_string())
}

pub(crate) fn yaml(s: &str) -> String {
    // a NUL becomes U+FFFD: a note that holds one is not read (#1487)
    let one_line: String = s
        .chars()
        .map(|c| match c {
            '\n' | '\r' => ' ',
            '\0' => '\u{fffd}',
            c => c,
        })
        .collect();
    format!("\"{}\"", one_line.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A property that is a list, written as a block (`key:` and one `  - "item"` line each), so that
/// an item may hold commas. Empty list → an empty value (the property is left out by `front`).
pub(crate) fn list(items: &[String]) -> String {
    items.iter().map(|i| format!("\n  - {}", yaml(i))).collect()
}

/// One line of the header list of IMP-052 (`- **From:** value`), the same for e-mails, events and
/// posts.
pub(crate) fn header_item(key: &str, value: &str) -> String {
    format!("- **{key}:** {value}\n")
}

pub(crate) fn front(lines: &[(&str, String)], tags: &[String]) -> String {
    let mut s = String::from("---\n");
    for (k, v) in lines {
        if v.starts_with('\n') {
            // a block list: the value brings its own lines (`list`)
            s.push_str(&format!("{k}:{v}\n"));
        } else if !v.is_empty() {
            s.push_str(&format!("{k}: {v}\n"));
        }
    }
    if !tags.is_empty() {
        s.push_str(&format!("tags: [{}]\n", tags.join(", ")));
    }
    s.push_str("---\n");
    s
}

#[derive(Default)]
pub struct Options {
    /// vault-relative folder for the person's own notes (files, Markdown, Word, text). A mail, an
    /// event or a saved post does not go here but below its source folder (`addons`, ADDON-009)
    pub folder: PathBuf,
    /// the vault's addons folder setting (ADDON-001): the base of the source folders of mails, events and posts
    pub addons_folder: String,
    /// the free subfolder below the mail source folder (`addons/Mail/<free>/<YYYY>/<MM>`, IMP-006, ADDON-013)
    pub mail_free: String,
    /// the free subfolder below the social source folder
    pub social_free: String,
    pub tags: Vec<String>,
    /// keep the original .eml / .ics next to the attachments
    pub keep_original: bool,
    /// keep the original .docx in the import folder (IMP-038)
    pub keep_docx: bool,
    /// where new contact notes are made (the first own address book, PPL-003)
    pub people_dir: String,
    /// the folders of the other address books: a person is looked for there too (PPL-001)
    pub other_books: Vec<String>,
    /// also write the properties of an e-mail / event / post as a list in the note's text (IMP-052)
    pub header_list: bool,
    /// what is cut out of the text of an e-mail: signatures, quoted mails (IMP-065, IMP-066)
    pub cut: mail_segments::TextCut,
    /// how a file whose bytes the vault holds already is looked for (IMP-101, IMP-102): never by default, so that
    /// a caller on the window's thread reads no candidate; the Import dialog sets what its job proved
    /// (`Reuse::Held`), the command line `Reuse::Read`
    pub reuse: media::dedup::Reuse,
}

fn link_line(rel: &Path) -> String {
    format!("- {}", media::link_for(rel))
}

/// The line for a file that was stored (IMP-102): a new file is linked by its path, an existing one with the
/// source's own name `name` as the text of the link (IMP-103).
fn stored_line(root: &Path, stored: &media::dedup::Stored, name: &str) -> String {
    match stored {
        media::dedup::Stored::New(rel) => link_line(rel),
        media::dedup::Stored::Reused(rel) => format!("- {}", media::dedup::LinkStyle::of(root).link(rel, name, media::is_image(rel) || media::is_media(rel), None)),
    }
}

/// One attachment line: a picture is embedded small (IMP-054), anything else is a link. A file the vault held
/// already (`alias`: the attachment's own name) is linked with that name as the text (IMP-103).
fn attachment_line(rel: &Path, alias: Option<&str>, style: media::dedup::LinkStyle) -> String {
    if let Some(name) = alias {
        let picture = media::is_image(rel);
        return format!("- {}", style.link(rel, name, picture || media::is_media(rel), picture.then_some(PICTURE_WIDTH)));
    }
    if media::is_image(rel) {
        format!("- ![[{}|{PICTURE_WIDTH}]]", rel_to_string(rel))
    } else {
        link_line(rel)
    }
}

/// The width of a picture among the attachments of an e-mail (IMP-054), in the size syntax of the
/// embeds (`![[file|200]]`, `embed_size.rs`).
pub const PICTURE_WIDTH: u32 = 200;

/// What else shapes the note of an e-mail: the header list (IMP-052), what is cut out of the text
/// (IMP-065, IMP-066) and the links of its thread (IMP-070).
#[derive(Clone, Debug, Default)]
pub struct EmailExtras {
    /// attachments the vault held already, linked from where they are: the file and the attachment's own name (IMP-103)
    pub aliases: Vec<(PathBuf, String)>,
    pub style: media::dedup::LinkStyle,
    pub header_list: bool,
    pub cut: mail_segments::TextCut,
    pub chain: Chain,
}

/// The `previous` and `next` links of a new mail note, as wikilink texts (IMP-070).
#[derive(Clone, Debug, Default)]
pub struct Chain {
    pub previous: Option<String>,
    pub next: Option<String>,
}

/// The root of a mail's thread as the `thread-id` property writes it (IMP-067, ADR-0032): the first
/// of `References`, else `In-Reply-To`, else the mail's own id; `None` when it has no id at all.
fn mail_thread_id(mail: &Mail) -> Option<String> {
    Some(angle(&mail_ident(mail).thread_id())).filter(|t| !t.is_empty())
}

/// The note for an e-mail (attachment links already made). The properties are the one record of
/// the header (IMP-050, IMP-051); `header_list` also writes them as a list below the title (IMP-052);
/// `cut` takes signatures and quoted mails out of the text (IMP-065, IMP-066).
pub fn email_note(mail: &Mail, tags: &[String], attachments: &[PathBuf], original: Option<&Path>, people: &[String], extra: &EmailExtras) -> String {
    let EmailExtras { aliases, style, header_list, cut, chain } = extra;
    let (header_list, cut) = (*header_list, *cut);
    // text of a stranger: link and embed syntax and `file:` addresses are made inert (SEC-041)
    use crate::remote_text::{neutralise, plain_name};
    let subject_text = neutralise(&plain_name(&mail.subject));
    let subject = if subject_text.is_empty() { "(no subject)" } else { subject_text.as_str() };
    let (from, to, cc, date_raw) = (neutralise(&plain_name(&mail.from)), neutralise(&plain_name(&mail.to)), neutralise(&plain_name(&mail.cc)), neutralise(&plain_name(&mail.date_raw)));
    let date = mail.date.map(|d| local_stamp(d, false)).unwrap_or_default();
    let mut s = front(
        &[
            ("type", "email".into()),
            ("source", "email".into()),
            ("subject", yaml(subject)),
            ("from", yaml(&from)),
            ("to", if to.is_empty() { String::new() } else { yaml(&to) }),
            ("cc", if cc.is_empty() { String::new() } else { yaml(&cc) }),
            ("date", if date.is_empty() && !date_raw.is_empty() { yaml(&date_raw) } else { date.clone() }),
            ("message-id", if mail.message_id.is_empty() { String::new() } else { yaml(&mail.message_id) }),
            ("in-reply-to", if mail.in_reply_to.is_empty() { String::new() } else { yaml(&angle(&mail.in_reply_to)) }),
            ("references", list(&thread::bare_ids(&mail.references).iter().map(|r| angle(r)).collect::<Vec<_>>())),
            ("thread-id", mail_thread_id(mail).map(|t| yaml(&t)).unwrap_or_default()),
            ("previous", chain.previous.as_deref().map(yaml).unwrap_or_default()),
            ("next", chain.next.as_deref().map(yaml).unwrap_or_default()),
            ("people", list(people)),
            ("original", original.map(|o| yaml(&format!("[[{}]]", rel_to_string(o)))).unwrap_or_default()),
            (crate::source_folders::IMPORTED_KEY, ymd_text(today_ymd())),
        ],
        tags,
    );
    s.push_str(&format!("\n# {}\n\n", safe_title(subject)));
    if header_list {
        s.push_str(&header_item("From", &from));
        for (k, v) in [("To", &to), ("Cc", &cc)] {
            if !v.is_empty() {
                s.push_str(&header_item(k, v));
            }
        }
        s.push_str(&header_item("Date", if date.is_empty() { &date_raw } else { &date }));
        if !people.is_empty() {
            s.push_str(&header_item("People", &people.join(", ")));
        }
    }
    let original_line = original.filter(|_| header_list);
    if !attachments.is_empty() || original_line.is_some() {
        if header_list {
            s.push('\n');
        }
        s.push_str("## Attachments\n\n");
        for a in attachments {
            let alias = aliases.iter().find(|(p, _)| p == a).map(|(_, n)| n.as_str());
            s.push_str(&attachment_line(a, alias, *style));
            s.push('\n');
        }
        if let Some(o) = original_line {
            s.push_str(&format!("- Original message: [[{}]]\n", rel_to_string(o)));
        }
        s.push('\n');
    }
    s.push_str("## Message\n\n");
    s.push_str(&neutralise(&mail_text::tidy(&mail_segments::cut(&mail.text, cut))));
    s.push('\n');
    s
}

/// A copy of an event whose texts from other people are inert (SEC-057, SEC-041, SEC-042): names,
/// places, ids and addresses on one line without invisible or direction characters, `[[` escaped and
/// `file:` addresses broken everywhere; the description keeps its lines.
fn inert_event(e: &Event) -> Event {
    use crate::remote_text::{neutralise, plain_name};
    let one = |s: &str| neutralise(&plain_name(s));
    Event {
        uid: one(&e.uid),
        summary: one(&e.summary),
        location: one(&e.location),
        url: one(&e.url),
        organizer: one(&e.organizer),
        attendees: e.attendees.iter().map(|a| one(a)).collect(),
        status: one(&e.status),
        description: neutralise(&e.description),
        ..e.clone()
    }
}

pub fn event_note(e: &Event, calendar: &str, tags: &[String], original: Option<&Path>, people: &[String], header_list: bool) -> String {
    // the text of a stranger: an event of a file or a server is made inert before anything is written (SEC-057)
    let e = &inert_event(e);
    let calendar = &crate::remote_text::neutralise(&crate::remote_text::plain_name(calendar));
    let stamp = |v: i64| if e.all_day { ymd_text(t::civil_from_days(v.div_euclid(86_400))) } else { local_stamp(v, false) };
    let end = if e.all_day { e.end - 86_400 } else { e.end };
    let mut s = front(
        &[
            ("type", "event".into()),
            ("title", yaml(&e.summary)),
            ("start", stamp(e.start)),
            ("end", stamp(end.max(e.start))),
            ("all-day", if e.all_day { "true".into() } else { String::new() }),
            ("location", if e.location.is_empty() { String::new() } else { yaml(&e.location) }),
            ("calendar", yaml(calendar)),
            ("event-uid", if e.uid.is_empty() { String::new() } else { yaml(&event_key(e)) }),
            ("repeats", e.rrule.as_ref().map(|r| yaml(&crate::calendar::ui::rrule_text(r))).unwrap_or_default()),
            ("organizer", if e.organizer.is_empty() { String::new() } else { yaml(&e.organizer) }),
            ("attendees", list(&e.attendees)),
            ("status", if e.status.is_empty() { String::new() } else { yaml(&e.status.to_lowercase()) }),
            ("url", if e.url.is_empty() { String::new() } else { yaml(&e.url) }),
            ("people", list(people)),
            ("original", original.map(|o| yaml(&format!("[[{}]]", rel_to_string(o)))).unwrap_or_default()),
            (crate::source_folders::IMPORTED_KEY, ymd_text(today_ymd())),
        ],
        tags,
    );
    s.push_str(&format!("\n# {}\n\n", safe_title(if e.summary.is_empty() { "Event" } else { &e.summary })));
    if header_list {
        s.push_str(&header_item("When", &crate::calendar::ui::when_text(&occ_of(e))));
        if !people.is_empty() {
            s.push_str(&header_item("People", &people.join(", ")));
        }
        if let Some(r) = &e.rrule {
            s.push_str(&header_item("Repeats", &crate::calendar::ui::rrule_text(r)));
        }
        for (k, v) in [("Where", &e.location), ("Calendar", &calendar.to_string()), ("Organizer", &e.organizer), ("Status", &e.status.to_lowercase())] {
            if !v.is_empty() {
                s.push_str(&header_item(k, v));
            }
        }
        if !e.attendees.is_empty() {
            s.push_str(&header_item("Attendees", &e.attendees.join(", ")));
        }
        if !e.url.is_empty() {
            s.push_str(&header_item("Link", &e.url));
        }
        if let Some(o) = original {
            s.push_str(&format!("- Calendar file: [[{}]]\n", rel_to_string(o)));
        }
    }
    if !e.description.trim().is_empty() {
        if header_list {
            s.push_str("\n## Notes\n\n");
        }
        s.push_str(&mail_text::tidy(&e.description));
        s.push('\n');
    }
    s
}

/// A file that stays where it is: the link to it and the file (MEDIA-019).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Linked {
    pub link: String,
    pub path: PathBuf,
}

/// Every media file of `items` that comes from a file on this computer gets `how` (the start of
/// the Copy / Link choice of the Import dialog, MEDIA-019).
pub fn preset_how(items: &mut [Item], how: media::intake::Choice) {
    for it in items {
        if let Source::Media { data: MediaData::Path(_), how: h, .. } = &mut it.source {
            *h = how;
        }
    }
}

/// The first bytes of a file (empty when it cannot be read).
fn file_head(path: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut buf = vec![0u8; 512];
    let n = crate::fsutil::open_read(path).and_then(|mut f| f.read(&mut buf)).unwrap_or(0);
    buf.truncate(n);
    buf
}

/// A file typed by its bytes and not only by its name (SEC-058): a program or script that is called
/// `report.pdf` or `photo.png` is saved as `report.pdf.bin`, a name that says no document, and the
/// message names the mismatch. `None` when the bytes do not say program or the name already does.
fn disguised(name: &str, head: &[u8]) -> Option<(String, String)> {
    let what = crate::opener::disguised_program(name, head)?;
    let shown = crate::remote_text::plain_name(name);
    Some((format!("{name}.bin"), format!("“{shown}” is {what}, whatever its name says: it was saved as “{shown}.bin”")))
}

/// A file the vault held already (IMP-102): nothing was written, `link` links the existing file `path` with the
/// source's own file name as its text (IMP-103).
#[derive(Debug)]
pub struct Reused {
    pub link: String,
    /// the file that was held already, when it is a diagram: the import opens it (EXT-519)
    pub open: Option<PathBuf>,
}

/// What an import made.
#[derive(Debug, Default)]
pub struct Imported {
    /// the new notes
    pub notes: Vec<PathBuf>,
    /// the files that were saved as they are in the media folder (IMP-031)
    pub files: Vec<PathBuf>,
    /// the media files that stay where they are, linked (MEDIA-019)
    pub linked: Vec<Linked>,
    /// the files that the vault held already, linked instead of saved again (IMP-102, IMP-104)
    pub reused: Vec<Reused>,
    /// messages about anything that failed, or that was saved under another name than the file's
    /// (a program called like a document, SEC-058)
    pub errors: Vec<String>,
    /// the notes that were not new but got a `previous` / `next` line (IMP-070)
    pub touched: Vec<PathBuf>,
    /// the spool files of the ticked web pages that became no note (`errors` says why): the only copy of such a page, so they must stay (CLIP-073)
    pub waiting_clips: Vec<PathBuf>,
}

/// The file name a media item is saved under: the title, with the extension of the original name, for a diagram its whole claimed suffix (EXT-519).
fn media_file_name(title: &str, name: &str, what: &What) -> String {
    let title = title.trim();
    if title.is_empty() {
        return name.to_string();
    }
    if let What::Diagram(suffix) = what {
        return if title.to_ascii_lowercase().ends_with(suffix.as_str()) { title.to_string() } else { format!("{title}{suffix}") };
    }
    let ext = Path::new(name).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let has = Path::new(title).extension().is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(&ext));
    if ext.is_empty() || has {
        title.to_string()
    } else {
        format!("{title}.{ext}")
    }
}

/// The note for files that are saved as attachments, with a link to each.
fn files_note(tree: &crate::git::TreeGuard, root: &Path, paths: &[PathBuf], title: &str, tags: &[String], notices: &mut Vec<String>, reuse: &media::dedup::Reuse) -> Result<String, String> {
    let date = today_ymd();
    let mut s = front(&[("type", "files".into()), ("date", ymd_text(date))], tags);
    s.push_str(&format!("\n# {title}\n\n"));
    for p in paths {
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // a file that is still an LFS pointer would be copied as a few lines of text named like the picture (SYNC-099)
        if let Some(words) = crate::git::lfs::not_downloaded_words(p) {
            return Err(format!("could not copy “{}”: {words}", p.display()));
        }
        let stored = match disguised(&name, &file_head(p)) {
            Some((safe, message)) => {
                notices.push(message);
                crate::limits::read_capped(p, crate::limits::MAX_PDF_FILE_BYTES).and_then(|b| media::save_bytes_deduped(tree, root, &safe, &b, date, reuse))
            }
            None => media::import_file_deduped(tree, root, p, date, reuse),
        }
        .map_err(|e| format!("could not copy “{}”: {e}", p.display()))?;
        s.push_str(&stored_line(root, &stored, &name));
        s.push('\n');
    }
    Ok(s)
}

/// Make the notes (and copy attachments / files into the media folder); pictures, PDFs and audio
/// files become files there and no note.
pub fn import(tree: &crate::git::TreeGuard, vault: &mut Vault, items: &[Item], o: &Options) -> Imported {
    let mut made = Vec::new();
    let mut files = Vec::new();
    let mut linked = Vec::new();
    let mut reused = Vec::new();
    let mut errors = Vec::new();
    let mut touched = Vec::new();
    let root = vault.root.clone();
    let batch = BatchChain::plan(vault, items);
    let mut new_paths: Vec<Option<PathBuf>> = vec![None; items.len()];
    for (item_no, it) in items.iter().enumerate().filter(|(_, i)| i.include) {
        if let Source::Media { what, name, data, how } = &it.source {
            let mut file = media_file_name(&it.title, name, what);
            let date = today_ymd();
            // typed by its bytes: a program called like a picture or document gets a harmless name (SEC-058); a linked file stays the person's own
            if *how != media::intake::Choice::Link {
                let head = match data {
                    MediaData::Path(p) => file_head(p),
                    #[cfg(any(target_os = "linux", test))]
                    MediaData::Bytes(b) => b[..b.len().min(512)].to_vec(),
                };
                if let Some((safe, message)) = disguised(&file, &head) {
                    file = safe;
                    errors.push(message);
                }
            }
            // a file that is still an LFS pointer would be copied as a few lines of text named like the picture (SYNC-099)
            if let (MediaData::Path(p), true) = (data, *how != media::intake::Choice::Link) {
                if let Some(words) = crate::git::lfs::not_downloaded_words(p) {
                    errors.push(format!("could not save “{file}”: {words}"));
                    continue;
                }
            }
            // bytes the vault holds already are linked, not saved again (IMP-104)
            let taken = |stored: media::dedup::Stored| match stored {
                media::dedup::Stored::New(rel) => media::intake::Taken::Copied(rel),
                media::dedup::Stored::Reused(rel) => media::intake::Taken::Reused { rel, name: file.clone() },
            };
            // a linked file keeps its name: the title does not rename it
            let saved = match data {
                MediaData::Path(p) if file == *name || *how == media::intake::Choice::Link => media::intake::bring_deduped(Some(tree), &root, vault.libraries(), p, *how, date, &o.reuse),
                MediaData::Path(p) => crate::limits::read_capped(p, crate::limits::MAX_PDF_FILE_BYTES).and_then(|b| media::save_bytes_deduped(tree, &root, &file, &b, date, &o.reuse)).map(taken),
                #[cfg(any(target_os = "linux", test))]
                MediaData::Bytes(b) => media::save_bytes_deduped(tree, &root, &file, b, date, &o.reuse).map(taken),
            };
            match saved {
                Ok(media::intake::Taken::Reused { rel, name }) => {
                    let link = media::dedup::LinkStyle::of(&root).link(&rel, &name, media::is_image(&rel) || media::is_media(&rel), None);
                    reused.push(Reused { link, open: matches!(what, What::Diagram(_)).then_some(rel) });
                }
                Ok(media::intake::Taken::Linked { link, path }) => linked.push(Linked { link, path }),
                Ok(media::intake::Taken::InVault(rel) | media::intake::Taken::Copied(rel)) => files.push(rel),
                Err(e) => errors.push(format!("could not save “{file}”: {e}")),
            }
            continue;
        }
        if let Source::Docx { pandoc: Some(_), .. } = &it.source {
            match docx::import_item(tree, vault, it, o) {
                Ok(rel) => made.push(rel),
                Err(e) => errors.push(e),
            }
            continue;
        }
        // the dataflow of an imported e-mail (DEV-030): no span for the other kinds of item
        let flow = matches!(it.source, Source::Email { .. }).then(|| tracing::info_span!("flow.import_mail_text", peer = "import").entered());
        let title = if safe_title(&it.title).is_empty() { "Imported".to_string() } else { safe_title(&it.title) };
        // a mail, an event or a post goes below its source folder, by its own date, its files to `data/` (ADDON-009 to ADDON-011);
        // the paths are checked now, each time they are used, and a refusal writes nothing (ADDON-006)
        let (target, existing) = match placed_below_source(vault, o, it, &title) {
            Ok(placed) => placed,
            Err(e) => {
                errors.push(e);
                continue;
            }
        };
        // only a mail, an event and a post save files this way, and each has a target
        let replacing = existing.as_ref().is_some_and(|p| target.as_ref().is_some_and(|t| t.note == *p));
        // the names this item used in this run: two files of one item with one name are numbered, the same way every run (ADDON-012)
        let used = std::cell::RefCell::new(Vec::<String>::new());
        let put = |name: &str, data: &[u8]| {
            let files = &target.as_ref().expect("a mail, event or post has a target").files;
            if replacing {
                save_again::save(tree, &root, files, name, data, &mut used.borrow_mut())
            } else {
                addon::save(tree, &root, files, name, data)
            }
        };
        // a note that must not be written (a line of a newer Shale, unreadable, a longer thread than the import) is refused before any file of the item is saved
        if let Some(t) = target.as_ref().filter(|_| replacing) {
            if let Some(why) = own_text::refuse(vault, &t.note, it) {
                errors.push(format!("“{title}”: {why}"));
                continue;
            }
        }
        // before anything of the item is replaced, a copy of the note and of every file that differs is kept in the trash; when one cannot be kept, nothing is replaced (#1376)
        if replacing {
            if let Some(t) = &target {
                if let Err(e) = addon::keep_before_replacing(tree, &root, &t.note, &t.files, &files_to_put(it, o)) {
                    errors.push(format!("“{title}”: {e}"));
                    continue;
                }
            }
        }
        // contact notes (made when needed) and links to them
        let people = people_links(tree, vault, o, it, &mut errors);
        // the notes next to a new mail in its thread: (note, property to set to the new note's link)
        let mut neighbours: Vec<(PathBuf, &'static str)> = Vec::new();
        let result: Result<String, String> = (|| {
            Ok(match &it.source {
                Source::Email { mail, original } => {
                    let mut atts = Vec::new();
                    let mut aliases: Vec<(PathBuf, String)> = Vec::new();
                    for (a, on) in mail.attachments.iter().zip(&it.att_on) {
                        if *on {
                            // typed by its bytes, not by the name the sender gave it (SEC-058)
                            let name = match disguised(&a.name, &a.data[..a.data.len().min(512)]) {
                                Some((safe, message)) => {
                                    errors.push(message);
                                    safe
                                }
                                None => a.name.clone(),
                            };
                            // the same bytes anywhere in the vault are linked, not saved again (IMP-102, ADDON-031)
                            let stored = tracing::info_span!("flow.import_mail_text.save_attachment", peer = "vault")
                                .in_scope(|| media::dedup::store(&root, &a.data, &o.reuse, || put(&name, &a.data)))
                                .map_err(|e| format!("could not save “{}”: {e}", a.name))?;
                            if let media::dedup::Stored::Reused(rel) = &stored {
                                aliases.push((rel.clone(), a.name.clone()));
                                // a file of the item's own folder that is reused keeps its name taken: no other file of the item may replace it (ADDON-012)
                                let own = target.as_ref().map(|t| t.files.as_path());
                                if own.is_some() && rel.parent() == own {
                                    used.borrow_mut().push(rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                                }
                            }
                            atts.push(stored.rel().to_path_buf());
                        }
                    }
                    let orig = if o.keep_original {
                        Some(tracing::info_span!("flow.import_mail_text.save_original", peer = "vault").in_scope(|| put(&original.0, &original.1)).map_err(|e| format!("could not save the message file: {e}"))?)
                    } else {
                        None
                    };
                    // the chain of the thread (IMP-070, IMP-071): a continued mail names its neighbours
                    let chain;
                    (chain, neighbours) = batch.of(vault, item_no);
                    email_note(mail, &o.tags, &atts, orig.as_deref(), &people, &EmailExtras { aliases, style: media::dedup::LinkStyle::of(&root), header_list: o.header_list, cut: o.cut, chain })
                }
                Source::Event { event, calendar, original } => {
                    let orig = match (o.keep_original, original) {
                        (true, Some((name, data))) => Some(put(name, data).map_err(|e| format!("could not save the calendar file: {e}"))?),
                        _ => None,
                    };
                    event_note(event, calendar, &o.tags, orig.as_deref(), &people, o.header_list)
                }
                Source::Files(paths) => files_note(tree, &root, paths, &title, &o.tags, &mut errors, &o.reuse)?,
                Source::Docx { path, .. } => files_note(tree, &root, std::slice::from_ref(path), &title, &o.tags, &mut errors, &o.reuse)?,
                Source::Markdown { text, lift, .. } => match crate::markdown::lift_headings(text).filter(|_| *lift) {
                    Some(lifted) => lifted,
                    None => text.clone(),
                },
                #[cfg(target_os = "linux")]
                Source::Text(text) => {
                    let mut s = front(&[("type", "text".into()), ("date", ymd_text(today_ymd()))], &o.tags);
                    s.push_str(&format!("\n# {title}\n\n{}\n", text.trim()));
                    s
                }
                Source::Media { .. } => unreachable!("media items are saved above"),
                // the pictures are written now, after the person confirmed; the file name and the tags are the dialog's (CLIP-073)
                // the pictures go to the note's own files folder below the clip folder (ADDON-018), checked again now (ADDON-006)
                Source::Clip { clip, place, .. } => {
                    let files = place.files_rel(&root, &format!("{title}.md")).map_err(|e| e.to_string())?;
                    crate::clip::import::prepare(tree, &root, clip, crate::time::now(), &o.tags, &files, &o.reuse).map_err(|e| e.to_string())?.0
                }
                Source::Social { saved, replies, .. } => {
                    // only the ticked files are saved; the others stay links to their web address
                    let chain;
                    (chain, neighbours) = batch.of(vault, item_no);
                    let mut chosen = crate::social::note::SavedPost { media: vec![], failed_media: vec![], thread_error: None, replies: if *replies { saved.replies.clone() } else { vec![] }, ..saved.clone() };
                    let mut paths = vec![];
                    for (m, on) in saved.media.iter().zip(&it.att_on) {
                        if *on {
                            paths.push(put(&m.file_name, &m.data).map_err(|e| format!("could not save “{}”: {e}", m.file_name))?);
                            chosen.media.push(m.clone());
                        }
                    }
                    crate::social::note::post_note(&chosen, &paths, &o.tags, &people, o.header_list, &chain)
                }
            })
        })();
        match result {
            Ok(text) => {
                let rel = match &target {
                    Some(t) => t.note.clone(),
                    None => vault.new_note_path_max(&o.folder, &title, crate::fsutil::MADE_NAME_MAX),
                };
                // the note of an item imported before is replaced through the vault's own write (ADDON-012);
                // the caller saved unsaved edits of an open buffer first and reloads it from `touched`
                // (a mail, an event and a post carry the check line of the rule of the person's own text, OWN-003)
                let owned = addon::of_source(&it.source).is_some();
                let write = |vault: &mut Vault| own_text::write(tree, vault, &rel, &text, replacing, owned);
                let written = match &flow {
                    Some(_) => tracing::info_span!("flow.import_mail_text.write_note", peer = "vault").in_scope(|| write(vault)),
                    None => write(vault),
                };
                if replacing && written.is_ok() {
                    touched.push(rel.clone());
                }
                match written {
                    Ok(r) => {
                        own_text::link_neighbours(tree, vault, &r, neighbours, &mut errors, &mut touched);
                        new_paths[item_no] = Some(r.clone());
                        made.push(r)
                    }
                    Err(e) => errors.push(format!("“{title}”: could not write the note: {e}")),
                }
            }
            Err(e) => errors.push(format!("“{title}”: {e}")),
        }
    }
    // the new notes of one thread link to each other once all of them exist (IMP-074)
    for (a, b) in &batch.between {
        let (Some(a), Some(b)) = (&new_paths[*a], &new_paths[*b]) else { continue };
        for (note, key, other) in [(a, "next", b), (b, "previous", a)] {
            let link = yaml(&people::link_to(vault, other));
            if let Err(e) = vault.edit_note(tree, note, |t| own_text::set_link(t, key, &link)) {
                errors.push(format!("“{}”: could not set its {key} link: {e}", rel_to_string(note)));
            }
        }
    }
    // the index is written once the import is done (IMP-100)
    let _ = media::dedup::flush(&root);
    Imported { notes: made, files, linked, reused, errors, touched, waiting_clips: waiting_clips(items, &new_paths) }
}

/// The spool files of the ticked web pages of `items` that have no note in `notes` (the note of each item, in the same order).
fn waiting_clips(items: &[Item], notes: &[Option<PathBuf>]) -> Vec<PathBuf> {
    let clip = |i: &Item| match &i.source {
        Source::Clip { file, .. } if i.include => Some(file.clone()),
        _ => None,
    };
    items.iter().zip(notes).filter(|(_, note)| note.is_none()).filter_map(|(i, _)| clip(i)).collect()
}

/// The contact notes of the people of an item that are ticked (made when needed) and the links to them, each once.
fn people_links(tree: &crate::git::TreeGuard, vault: &mut Vault, o: &Options, it: &Item, errors: &mut Vec<String>) -> Vec<String> {
    let mut people: Vec<String> = Vec::new();
    for p in it.people.iter().filter(|p| p.on) {
        match crate::import::people::ensure_note(tree, vault, &o.people_dir, &o.other_books, p) {
            Ok(rel) => {
                let link = crate::import::people::link_to(vault, &rel);
                if !people.contains(&link) {
                    people.push(link);
                }
            }
            Err(e) => errors.push(e),
        }
    }
    people
}

/// Where an item goes below its source folder, and the note it was made into before (ADDON-012): `(None, None)` for an item that is no mail, event or post. The paths are checked
/// now, each time they are used (ADDON-006); the note found again is the one that says it is the item, wherever the person moved it since the dialog.
fn placed_below_source(vault: &Vault, o: &Options, it: &Item, title: &str) -> Result<(Option<addon::Target>, Option<PathBuf>), String> {
    let Some(kind) = addon::of_source(&it.source) else { return Ok((None, None)) };
    let names: Vec<&str> = match &it.source {
        Source::Email { mail, original } => mail.attachments.iter().zip(&it.att_on).filter(|(_, on)| **on).map(|(a, _)| a.name.as_str()).chain(o.keep_original.then_some(original.0.as_str())).collect(),
        Source::Event { original, .. } => original.iter().filter(|_| o.keep_original).map(|(n, _)| n.as_str()).collect(),
        Source::Social { saved, .. } => saved.media.iter().zip(&it.att_on).filter(|(_, on)| **on).map(|(m, _)| m.file_name.as_str()).collect(),
        _ => vec![],
    };
    // imported before and ticked again: the same note is written again (ADDON-012)
    let existing = it.already.as_ref().filter(|p| vault.abs(p).is_file()).and_then(|_| own_text::found(vault, it));
    let placed = match &existing {
        Some(p) => addon::target_over(vault, o, kind, addon::month_of_item(&it.source), p),
        None => addon::target(vault, o, kind, addon::month_of_item(&it.source), title, addon::longest(names)),
    };
    placed.map(|t| (Some(t), existing)).map_err(|e| format!("“{title}”: {e}"))
}

/// The files an item saves with `put`, by the name `put` is given and with their bytes (a mail's ticked attachments and its original, an event's original, a post's ticked
/// files): what a re-import replaces of them is kept in the trash first (#1376).
fn files_to_put<'a>(it: &'a Item, o: &Options) -> Vec<(String, &'a [u8])> {
    match &it.source {
        Source::Email { mail, original } => {
            let mut v: Vec<(String, &[u8])> =
                mail.attachments.iter().zip(&it.att_on).filter(|(_, on)| **on).map(|(a, _)| (disguised(&a.name, &a.data[..a.data.len().min(512)]).map_or_else(|| a.name.clone(), |(safe, _)| safe), a.data.as_slice())).collect();
            if o.keep_original {
                v.push((original.0.clone(), original.1.as_slice()));
            }
            v
        }
        Source::Event { original, .. } => original.iter().filter(|_| o.keep_original).map(|(n, d)| (n.clone(), d.as_slice())).collect(),
        Source::Social { saved, .. } => saved.media.iter().zip(&it.att_on).filter(|(_, on)| **on).map(|(m, _)| (m.file_name.clone(), &m.data[..])).collect(),
        // no target below a source folder, so no re-import replaces anything (`addon::of_source` is None for each of them): the match names them all, so a new kind of
        // item cannot be forgotten here (#1376)
        Source::Files(_) | Source::Media { .. } | Source::Markdown { .. } | Source::Docx { .. } | Source::Clip { .. } => vec![],
        #[cfg(target_os = "linux")]
        Source::Text(_) => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_vault(tag: &str) -> (Vault, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("import-{tag}"));
        (Vault::open(&d).unwrap(), d)
    }

    // spec: EXT-519
    #[test]
    fn ext_519_a_renamed_diagram_keeps_the_whole_suffix_of_its_format() {
        let what = What::Diagram(".drawio.xml".into());
        for (title, file) in [("Other", "Other.drawio.xml"), ("Other.DrawIO.xml", "Other.DrawIO.xml"), ("Other.xml", "Other.xml.drawio.xml"), ("", "Plan.drawio.xml")] {
            assert_eq!(media_file_name(title, "Plan.drawio.xml", &what), file, "{title:?}");
        }
    }

    // spec: IMP-006, VAULT-018
    #[test]
    fn tags_and_folders() {
        assert_eq!(parse_tags("bau-b, #Beamer  status;Bau-B 2026 projekt/hörsaal"), vec!["bau-b", "Beamer", "status", "projekt/hörsaal"]);
        assert_eq!(clean_folder("/Projekte/ Neubau B /").unwrap(), PathBuf::from("Projekte/Neubau B"));
        assert!(clean_folder("../x").is_err());
        assert!(clean_folder("a/../../x").is_err(), "also in the middle");
        assert!(clean_folder("C:\\Users\\x").is_err(), "a drive is no folder of the vault");
        assert!(clean_folder("~/x").is_err(), "a home folder is no folder of the vault");
    }

    // spec: IMP-076
    #[test]
    fn only_notes_of_mails_and_events_carry_the_imported_mark() {
        let (mut v, _d) = temp_vault("mark");
        let src = test_dir::TestDir::new("import-mark-src");
        let (md, txt, docx) = (src.join("Note.md"), src.join("plain.txt"), src.join("Word.docx"));
        std::fs::write(&md, "# Mine\n").unwrap();
        std::fs::write(&txt, "plain").unwrap();
        std::fs::write(&docx, "not really a docx").unwrap();
        let (mut items, _) = items_from_paths(&[md, txt, docx]);
        items.push(email_item(mail::parse(&crate::mail::tests::sample_eml()), ("m.eml".into(), vec![])));
        items.push(event_item(Event { uid: "u".into(), summary: "Termin".into(), start: 0, end: 3600, ..Default::default() }, "Work".into(), None));
        let o = Options {
            folder: PathBuf::from("In"),
            tags: vec![],
            keep_original: false,
            keep_docx: false,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: false,
            cut: Default::default(),
            addons_folder: "addons".into(),
            ..Default::default()
        };
        let Imported { notes: made, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
        assert!(errors.is_empty(), "{errors:?}");
        let imported: Vec<bool> = made.iter().map(|m| crate::source_folders::is_imported(&std::fs::read_to_string(v.abs(m)).unwrap())).collect();
        assert_eq!(imported.len(), items.len(), "every item made a note: {made:?}");
        assert_eq!(imported.iter().filter(|i| **i).count(), 2, "the mail and the event only: {made:?} {imported:?}");
        assert!(imported[imported.len() - 2..].iter().all(|i| *i), "the last two items are the mail and the event");
    }

    // spec: IMP-003, IMP-004, IMP-005, TAG-001, IMP-011, IMP-050, IMP-051, IMP-076
    #[test]
    fn an_email_becomes_a_tagged_note_with_its_attachments() {
        let (mut v, _d) = temp_vault("mail");
        let raw = crate::mail::tests::sample_eml();
        let dir = test_dir::TestDir::new("import-src");
        let eml = dir.join("Neubau Hörsaal B.eml");
        std::fs::write(&eml, &raw).unwrap();
        let (mut items, notes) = items_from_paths(std::slice::from_ref(&eml));
        assert!(notes.is_empty());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "2026-11-13 Neubau Hörsaal B – Pläne Stand 3");
        assert_eq!(items[0].att_on, vec![false, true, true], "the tiny inline logo is left out");
        let o = Options {
            folder: PathBuf::new(),
            tags: parse_tags("neubau-b, plaene"),
            keep_original: true,
            keep_docx: true,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: false,
            cut: Default::default(),
            addons_folder: "addons".into(),
            mail_free: "Neubau B".into(),
            ..Default::default()
        };
        let Imported { notes: made, errors: errs, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(made, vec![PathBuf::from("addons/Mail/Neubau B/2026/11/2026-11-13 Neubau Hörsaal B – Pläne Stand 3.md")]);
        let text = std::fs::read_to_string(v.abs(&made[0])).unwrap();
        assert!(text.starts_with("---\ntype: email\nsource: email\nsubject: \"Neubau Hörsaal B – Pläne Stand 3\"\n"), "{text}");
        assert!(text.contains("message-id: \"<abc123@uni.example>\"\n"));
        assert!(text.contains("tags: [neubau-b, plaene]\n"));
        assert!(text.contains(&format!("imported: {}\n", ymd_text(today_ymd()))), "the mark of an imported mail (IMP-076): {text}");
        assert!(text.contains("- [[addons/Mail/data/2026/11/2026-11-13 Neubau Hörsaal B – Pläne Stand 3 files/Grundriß EG.pdf]]\n"), "{text}");
        assert!(text.contains("- [[addons/Mail/data/2026/11/2026-11-13 Neubau Hörsaal B – Pläne Stand 3 files/Alte Mail.eml]]\n"));
        // the header is written once, as properties (IMP-050, IMP-051)
        assert!(text.contains("original: \"[[addons/Mail/data/2026/11/2026-11-13 Neubau Hörsaal B – Pläne Stand 3 files/Neubau Hörsaal B.eml]]\"\n"), "{text}");
        assert!(!text.contains("**From:**") && !text.contains("**Date:**") && !text.contains("Original message:"), "{text}");
        assert!(text.contains("\n---\n\n# Neubau Hörsaal B – Pläne Stand 3\n\n## Attachments\n\n- [[addons/Mail"), "properties, title, attachments: {text}");
        assert!(!text.contains("inline-1.png"));
        assert!(text.contains("## Message\n\nHallo zusammen,"));
        assert!(v.root.join("addons/Mail/data/2026/11/2026-11-13 Neubau Hörsaal B – Pläne Stand 3 files/Grundriß EG.pdf").exists());
        // ADDON-011: the files are not in the media folder
        assert!(!v.root.join("z_media").exists(), "nothing goes to z_media/");
        assert!(!text.contains("**People:**"), "nobody ticked yet (people are found by find_people)");
        // with people: the sender gets a contact note and is linked
        let mut again = items.clone();
        again[0].title = "second".into();
        find_people(&v, &["Adressbuch".to_string()], &mut again);
        assert_eq!(again[0].people.iter().map(|p| (p.name.as_str(), p.on)).collect::<Vec<_>>(), vec![("Hans Müller", true), ("Medientechnik", false), ("Bauamt", false)]);
        let Imported { notes: made2, errors: errs, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &again, &o);
        assert!(errs.is_empty(), "{errs:?}");
        let text2 = std::fs::read_to_string(v.abs(&made2[0])).unwrap();
        assert!(text2.contains("people:\n  - \"[[Hans Müller]]\"\n"), "{text2}");
        assert!(!text2.contains("**People:**"), "{text2}");
        assert!(v.abs(std::path::Path::new("Adressbuch/Hans Müller.md")).exists());
        // the tags count in the vault (from the note's properties)
        v.rescan();
        let tags: Vec<String> = v.all_tags().into_iter().map(|t| t.0).collect();
        assert!(tags.contains(&"neubau-b".to_string()) && tags.contains(&"plaene".to_string()), "{tags:?}");
        // a second import of the same message is spotted
        mark_duplicates(&v, &mut items);
        assert_eq!(items[0].already.as_deref(), Some(made[0].as_path()));
        assert!(!items[0].include);
    }

    // spec: IMP-003, IMP-050
    #[test]
    fn events_and_files() {
        let (mut v, _d) = temp_vault("ev");
        let day = t::days_from_civil(2026, 12, 2);
        let e = Event {
            uid: "ev-1@x".into(),
            summary: "Baubesprechung".into(),
            location: "Raum 1.12".into(),
            description: "Agenda: Medientechnik".into(),
            start: t::local_to_utc(day, 10 * 3600),
            end: t::local_to_utc(day, 11 * 3600),
            attendees: vec!["A".into(), "B".into()],
            ..Default::default()
        };
        let mut items = vec![event_item(e.clone(), "Work".into(), Some(("x.ics".into(), ics::to_ics("", std::slice::from_ref(&e)).into_bytes())))];
        assert_eq!(items[0].title, "2026-12-02 Baubesprechung");
        // a file next to it
        let plan = test_dir::TestDir::new("import-plan");
        let src = plan.join("plan.pdf");
        std::fs::write(&src, b"%PDF-1.4").unwrap();
        let (pdf, _) = items_from_paths(std::slice::from_ref(&src));
        assert_eq!(pdf[0].kind(), "PDF", "a PDF is a file of its own (IMP-031), not part of a Files note");
        let txt = plan.join("plan.txt");
        std::fs::write(&txt, b"plan").unwrap();
        let (more, _) = items_from_paths(std::slice::from_ref(&txt));
        items.extend(more);
        let o = Options {
            folder: PathBuf::from("Projekte"),
            tags: vec!["status".into()],
            keep_original: true,
            keep_docx: true,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: false,
            cut: Default::default(),
            addons_folder: "addons".into(),
            ..Default::default()
        };
        let Imported { notes: made, errors: errs, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(made.len(), 2);
        let ev = std::fs::read_to_string(v.abs(&made[0])).unwrap();
        assert!(ev.contains("type: event\n") && ev.contains("start: 2026-12-02 10:00\n") && ev.contains("event-uid: \"ev-1@x\"\n"), "{ev}");
        assert!(ev.contains("location: \"Raum 1.12\"\n") && ev.contains("attendees:\n  - \"A\"\n  - \"B\"\n"), "{ev}");
        assert!(ev.contains("original: \"[[addons/Mail/data/2026/12/2026-12-02 Baubesprechung files/x.ics]]\"\n"), "{ev}");
        assert_eq!(made[0], PathBuf::from("addons/Mail/2026/12/2026-12-02 Baubesprechung.md"), "an event goes by its start (ADDON-010)");
        // (a mail, an event and a post carry the check line of the rule of the person's own text last, OWN-003: without it the note is the properties, the title and the notes)
        let (plain_ev, _) = (crate::own::line::take(&ev, &own_text::is_start).text, ());
        assert!(plain_ev.trim_end().ends_with("---\n\n# Baubesprechung\n\nAgenda: Medientechnik") && ev.trim_end().lines().last().is_some_and(|l| l.starts_with("<!-- shale: check 1 ")), "properties, title, notes, line: {ev}");
        assert!(!ev.contains("**Where:**") && !ev.contains("## Notes") && !ev.contains("Calendar file:"), "{ev}");
        let f = std::fs::read_to_string(v.abs(&made[1])).unwrap();
        assert!(f.contains("type: files") && f.contains(".txt]]"), "{f}");
        assert!(ev.contains(&format!("imported: {}\n", ymd_text(today_ymd()))) && !f.contains("imported:"), "an event is marked, a file note is not (IMP-076): {ev} {f}");
    }

    // spec: IMP-005
    #[test]
    fn an_event_imported_before_is_marked_by_its_uid_and_its_date() {
        let (mut v, _d) = temp_vault("ev-dup");
        let day = t::days_from_civil(2026, 12, 2);
        let mk = |rec: Option<i64>| Event { uid: "ev-9@x".into(), summary: "Jour fixe".into(), start: t::local_to_utc(day, 10 * 3600), end: t::local_to_utc(day, 11 * 3600), recurrence_id: rec, ..Default::default() };
        let first = event_item(mk(None), "Work".into(), None);
        let o = Options {
            folder: PathBuf::from("Projekte"),
            tags: vec![],
            keep_original: false,
            keep_docx: true,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: false,
            cut: Default::default(),
            addons_folder: "addons".into(),
            ..Default::default()
        };
        let Imported { notes: made, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, std::slice::from_ref(&first), &o);
        assert!(errors.is_empty(), "{errors:?}");
        v.rescan();
        let mut items = vec![event_item(mk(None), "Work".into(), None), event_item(mk(Some(day * 86400)), "Work".into(), None)];
        mark_duplicates(&v, &mut items);
        assert_eq!(items[0].already.as_deref(), Some(made[0].as_path()), "the same event is spotted");
        assert!(!items[0].include, "and unticked");
        assert!(items[1].already.is_none() && items[1].include, "another date of a repeating event is a new one");
    }

    fn full_event() -> Event {
        let day = t::days_from_civil(2026, 12, 2);
        Event {
            uid: "ev-2@x".into(),
            summary: "Jour fixe".into(),
            location: "Raum 1.12".into(),
            description: "Agenda\n\n\n\n\nPunkt 1  ".into(),
            url: "https://meet.example.org/j".into(),
            organizer: "Anna Beispiel".into(),
            attendees: vec!["Müller, Hans".into(), "B".into()],
            status: "CONFIRMED".into(),
            rrule: Some("FREQ=WEEKLY".into()),
            start: t::local_to_utc(day, 10 * 3600),
            end: t::local_to_utc(day, 11 * 3600),
            ..Default::default()
        }
    }

    // spec: IMP-050, IMP-051, IMP-052
    #[test]
    fn the_header_of_an_event_is_written_once_as_properties_and_as_a_list_only_on_request() {
        let e = full_event();
        let people = vec!["[[Anna Beispiel]]".to_string()];
        let orig = PathBuf::from("z_media/2026/12/261202_x.ics");
        let note = event_note(&e, "Work", &["t".into()], Some(&orig), &people, false);
        for line in [
            "repeats: \"weekly\"\n",
            "organizer: \"Anna Beispiel\"\n",
            "attendees:\n  - \"Müller, Hans\"\n  - \"B\"\n",
            "status: \"confirmed\"\n",
            "url: \"https://meet.example.org/j\"\n",
            "people:\n  - \"[[Anna Beispiel]]\"\n",
            "original: \"[[z_media/2026/12/261202_x.ics]]\"\n",
            "location: \"Raum 1.12\"\n",
            "tags: [t]\n---\n",
        ] {
            assert!(note.contains(line), "{line:?} missing in {note}");
        }
        assert!(note.ends_with("\n# Jour fixe\n\nAgenda\n\nPunkt 1\n"), "title, then the notes, tidied: {note}");
        assert!(!note.contains("**"), "no header list: {note}");
        // the list is read back by the properties parser, an item may hold a comma
        let values = crate::markdown::front_matter_values(&note);
        let attendees = values.iter().find(|(k, _)| k == "attendees").unwrap();
        assert_eq!(attendees.1, vec!["Müller, Hans", "B"]);
        // on request the list comes back as it was
        let listed = event_note(&e, "Work", &["t".into()], Some(&orig), &people, true);
        for line in [
            "- **When:** ",
            "- **People:** [[Anna Beispiel]]\n",
            "- **Repeats:** weekly\n",
            "- **Where:** Raum 1.12\n",
            "- **Organizer:** Anna Beispiel\n",
            "- **Status:** confirmed\n",
            "- **Attendees:** Müller, Hans, B\n",
            "- **Link:** https://meet.example.org/j\n",
            "- Calendar file: [[z_media/2026/12/261202_x.ics]]\n",
            "\n## Notes\n\nAgenda",
        ] {
            assert!(listed.contains(line), "{line:?} missing in {listed}");
        }
        assert!(listed.starts_with(&note[..note.find("\n# ").unwrap()]), "the properties are the same");
    }

    // spec: SEC-058
    #[test]
    fn sec_058_a_program_called_like_a_document_is_saved_under_a_harmless_name_and_the_mismatch_is_named() {
        let (mut v, _d) = temp_vault("disguised");
        let src = test_dir::TestDir::new("import-disguised-src");
        let elf = src.join("report.pdf");
        std::fs::write(&elf, b"\x7fELF\x02\x01\x01 not a pdf").unwrap();
        let exe = src.join("tool.dat");
        std::fs::write(&exe, b"MZ\x90\x00 a windows program").unwrap();
        let script = src.join("photo.png");
        std::fs::write(&script, b"#!/bin/sh\nrm -rf ~\n").unwrap();
        let honest = src.join("real.pdf");
        std::fs::write(&honest, b"%PDF-1.4 fine").unwrap();
        let (mut items, notes) = items_from_paths(&[elf, exe, script, honest]);
        assert!(notes.is_empty(), "{notes:?}");
        // a mail attachment too
        let mut mail = Mail::default();
        mail.attachments.push(crate::mail::Attachment { name: "invoice.pdf".into(), data: b"\x7fELFxx".to_vec(), ..Default::default() });
        items.push(email_item(mail, ("m.eml".into(), b"x".to_vec())));
        let o = Options {
            folder: PathBuf::from("In"),
            tags: vec![],
            keep_original: false,
            keep_docx: true,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: false,
            cut: Default::default(),
            addons_folder: "addons".into(),
            ..Default::default()
        };
        let done = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
        let all: Vec<String> = done.files.iter().map(|f| f.display().to_string()).chain(done.notes.iter().map(|n| std::fs::read_to_string(v.abs(n)).unwrap())).collect();
        let all = all.join("\n");
        for bad in ["report.pdf]]", "photo.png]]", "invoice.pdf]]"] {
            assert!(!all.contains(bad), "{bad} must not be a document name: {all}");
        }
        for good in ["report.pdf.bin", "photo.png.bin", "invoice.pdf.bin"] {
            assert!(all.contains(good), "{good} missing: {all}");
        }
        assert!(done.files.iter().any(|f| f.to_string_lossy().ends_with("real.pdf")), "an honest PDF keeps its name: {:?}", done.files);
        assert_eq!(done.errors.iter().filter(|e| e.contains("whatever its name says")).count(), 4, "each mismatch is named: {:?}", done.errors);
    }

    // spec: SEC-058
    #[test]
    fn sec_058_a_mail_or_event_file_that_is_too_large_is_not_read_and_the_person_is_told() {
        let src = test_dir::TestDir::new("import-oversized");
        let big = src.join("huge.eml");
        std::fs::File::create(&big).unwrap().set_len(crate::limits::MAX_DECODED_BYTES as u64 + 1).unwrap();
        let ics_big = src.join("huge.ics");
        std::fs::File::create(&ics_big).unwrap().set_len(crate::limits::MAX_DECODED_BYTES as u64 + 1).unwrap();
        let (items, notes) = items_from_paths(&[big, ics_big]);
        assert!(items.is_empty(), "nothing is made of them");
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes.iter().all(|n| n.contains("larger than 64 MB")), "{notes:?}");
        assert!(crate::limits::read_capped(&src.join("none"), 10).is_err());
        let small = src.join("small.bin");
        std::fs::write(&small, b"0123456789").unwrap();
        assert_eq!(crate::limits::read_capped(&small, 10).unwrap().len(), 10);
        assert!(crate::limits::read_capped(&small, 9).is_err());
    }

    // spec: SEC-057, SEC-041, SEC-042, SEC-062
    #[test]
    fn sec_057_an_event_from_a_file_or_a_server_makes_a_note_without_live_links_embeds_or_extra_properties() {
        let raw = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:u1\\nsource: mine\r\nSUMMARY:Plan ![[secret]]\r\nLOCATION:file:///etc/passwd\r\nORGANIZER;CN=\"Eve\\n[[Boss]]\":mailto:eve@x\r\nATTENDEE;CN=Mal\u{202E}lory:mailto:m@x\r\nDESCRIPTION:Look at ![[@Library/a.png]] and [[Private note]] and file:///home/me/x.png\\nstatus: done\r\nDTSTART:20261202T100000Z\r\nDTEND:20261202T110000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let events = ics::parse_ics(raw);
        assert_eq!(events.len(), 1);
        let people = vec!["[[Ada]]".to_string()];
        for header_list in [false, true] {
            let note = event_note(&events[0], "Work\nsource: x", &[], None, &people, header_list);
            let text = note.replace("\\[[", "").replace("\"[[Ada]]\"", "").replace("[[Ada]]", "");
            assert!(!text.contains("[["), "no wiki link or embed of stranger text: {note}");
            assert!(!note.to_ascii_lowercase().contains("file:/") && !note.contains('\u{202E}'), "{note}");
            let values = crate::markdown::front_matter_values(&note);
            assert_eq!(values.iter().filter(|(k, _)| k == "source" || k == "status").count(), 0, "text of a stranger makes no property of its own: {note}");
        }
    }

    // spec: EDIT-067
    #[test]
    fn a_header_with_quotes_and_backslashes_is_read_back_as_written() {
        for from in [r#""Nils Mundhenke" <nils@example.org>"#, r#"A \ B "C" <a@x>"#, "it's <a@x>"] {
            let mail = Mail { subject: "Plan".into(), from: from.into(), ..Default::default() };
            let note = email_note(&mail, &[], &[], None, &[], &EmailExtras::default());
            let got = crate::markdown::front_matter_values(&note);
            assert_eq!(got.iter().find(|(k, _)| k == "from").map(|(_, v)| v.clone()), Some(vec![from.to_string()]), "{note}");
        }
        let items = vec![r#"A "B" \ C"#.to_string(), "x, y".to_string()];
        let got = crate::markdown::front_matter_values(&format!("---\nattendees:{}\n---\n", list(&items)));
        assert_eq!(got[0].1, items);
    }

    // spec: IMP-050, IMP-052, IMP-054, IMP-051, IMP-055
    #[test]
    fn an_email_goes_from_its_properties_to_the_title_the_attachments_and_the_message() {
        let mail = Mail { subject: "Plan".into(), from: "A <a@x>".into(), to: "B <b@x>".into(), date_raw: "Thu, 13 Nov 2026 10:22:33 +0100".into(), text: "Hallo  \r\n\r\n\r\n\r\nWelt\n-- \nAnna\n".into(), ..Default::default() };
        let atts = [PathBuf::from("z_media/2026/11/261113_foto.jpg"), PathBuf::from("z_media/2026/11/261113_plan.pdf")];
        let orig = PathBuf::from("z_media/2026/11/261113_Plan.eml");
        let note = email_note(&mail, &[], &atts, Some(&orig), &[], &EmailExtras::default());
        assert!(note.contains("date: \"Thu, 13 Nov 2026 10:22:33 +0100\"\n"), "an unreadable date is kept as written: {note}");
        assert!(note.ends_with("\n---\n\n# Plan\n\n## Attachments\n\n- ![[z_media/2026/11/261113_foto.jpg|200]]\n- [[z_media/2026/11/261113_plan.pdf]]\n\n## Message\n\nHallo\n\nWelt\n\n-- \nAnna\n"), "{note}");
        assert!(!note.contains("**"), "{note}");
        let listed = email_note(&mail, &[], &atts, Some(&orig), &["[[A]]".into()], &EmailExtras { header_list: true, ..Default::default() });
        assert!(listed.contains("\n# Plan\n\n- **From:** A <a@x>\n- **To:** B <b@x>\n- **Date:** Thu, 13 Nov 2026 10:22:33 +0100\n- **People:** [[A]]\n\n## Attachments\n\n"), "{listed}");
        assert!(listed.contains("- Original message: [[z_media/2026/11/261113_Plan.eml]]\n\n## Message"), "{listed}");
        // without attachments there is no section
        let bare = email_note(&mail, &[], &[], None, &[], &EmailExtras::default());
        assert!(bare.contains("# Plan\n\n## Message\n\nHallo"), "{bare}");
    }

    // spec: SOC-020
    // spec: SOC-011, SOC-012, IMP-058
    #[test]
    fn a_saved_post_becomes_a_note_with_pictures_and_a_second_import_is_spotted() {
        use crate::social::demo;
        let (mut v, _d) = temp_vault("social");
        let posts = demo::posts();
        let mut items = vec![social_item(demo::saved(&posts[4]), "Mastodon", false), social_item(demo::saved(&posts[3]), "Mastodon", false)];
        assert_eq!((items[0].kind().as_ref(), items[1].kind().as_ref()), ("Thread (3 posts)", "Post"));
        assert_eq!((items[0].att_on.clone(), items[1].att_on.clone()), (vec![true], vec![true, true]));
        assert!(items[0].detail().contains("Grace Hopper") && items[0].detail().contains("Mastodon") && items[0].detail().contains("1 file"), "{}", items[0].detail());
        assert!(items[0].tag_text().contains("plain text files"));
        assert!(items[0].warning().is_none());
        items[1].att_on[1] = false;
        // a problem while fetching shows as a warning
        let mut broken = demo::saved(&posts[3]);
        broken.thread_error = Some("offline".into());
        broken.failed_media.push(crate::social::note::FailedMedia { url: "https://x.test/a.jpg".into(), error: "gone".into(), post: 0, item: 0 });
        let w = social_item(broken, "Mastodon", false).warning().unwrap();
        assert!(w.contains("offline") && w.contains("1 picture or video could not be downloaded"), "{w}");
        let o = Options {
            folder: PathBuf::from("Social"),
            tags: parse_tags("social, reading"),
            keep_original: false,
            keep_docx: true,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: false,
            cut: Default::default(),
            addons_folder: "addons".into(),
            ..Default::default()
        };
        let Imported { notes: made, errors: errs, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
        assert!(errs.is_empty(), "{errs:?}");
        assert_eq!(made.len(), 2);
        let thread = std::fs::read_to_string(v.abs(&made[0])).unwrap();
        assert!(thread.contains("type: social-post\n") && thread.contains("post-id: \"demo-thread-1\"\n") && thread.contains("thread-ids: [\"demo-thread-1\", \"demo-thread-2\", \"demo-thread-3\"]\n"), "{thread}");
        assert!(thread.contains("tags: [social, reading]\n") && thread.contains("thread: 3\n"), "{thread}");
        assert!(thread.contains("url: \"https://demo.social/@grace/demo-thread-1\"\n") && !thread.contains("- **"), "properties only: {thread}");
        assert!(thread.contains("**3/3**") && thread.contains("![[addons/Social/data/"), "{thread}");
        let single = std::fs::read_to_string(v.abs(&made[1])).unwrap();
        assert_eq!(single.matches("![[addons/Social/data/").count(), 1, "the unticked picture is not saved: {single}");
        assert!(single.contains("*The same hill a minute later, more purple*"), "its description stays: {single}");
        // the files are in the source's own data/ folder, below the year and month, in one folder per note (ADDON-011)
        let saved: Vec<_> = std::fs::read_dir(v.root.join("addons/Social/data"))
            .unwrap()
            .flatten()
            .flat_map(|y| std::fs::read_dir(y.path()).unwrap().flatten().flat_map(|m| std::fs::read_dir(m.path()).unwrap().flatten().flat_map(|n| std::fs::read_dir(n.path()).unwrap().flatten())))
            .collect();
        assert_eq!(saved.len(), 2, "one file for the thread, one for the post");
        assert!(!v.root.join("z_media").exists(), "nothing goes to z_media/");
        assert!(made[0].starts_with("addons/Social/") && made[0].components().count() == 5, "addons/Social/<YYYY>/<MM>/<note>: {made:?}");
        // replies of others: off by default, then on
        let mut with = social_item(demo::saved(&posts[4]), "Mastodon", false);
        assert!(matches!(with.source, Source::Social { replies: false, .. }), "off by default");
        assert!(!thread.contains("## Replies") && !thread.contains("replies:"));
        if let Source::Social { replies, .. } = &mut with.source {
            *replies = true;
        }
        with.title = "with replies".into();
        let Imported { notes: m3, errors: errs, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &[with], &o);
        assert!(errs.is_empty(), "{errs:?}");
        let t3 = std::fs::read_to_string(v.abs(&m3[0])).unwrap();
        assert!(t3.contains("replies: 3\n") && t3.contains("## Replies") && t3.contains("Plain files, yes") && t3.contains(">> **[Grace Hopper"), "{t3}");
        // the same thread again, and one post of it alone: both are marked, the other post is not
        v.rescan();
        let mut again = vec![social_item(demo::saved(&posts[4]), "Mastodon", false), social_item(demo::saved(&demo::thread()[1]), "Mastodon", false), social_item(demo::saved(&posts[0]), "Mastodon", false)];
        mark_duplicates(&v, &mut again);
        assert_eq!(again[0].already.as_deref(), Some(made[0].as_path()));
        assert_eq!(again[1].already.as_deref(), Some(made[0].as_path()), "a post that is part of a saved thread");
        assert!(!again[0].include && !again[1].include);
        assert!(again[2].already.is_none() && again[2].include);
        // spec: IMP-052 (the option writes the list into a post note too)
        let listed = Options {
            folder: PathBuf::from("Listed"),
            tags: vec![],
            keep_original: false,
            keep_docx: true,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: true,
            cut: Default::default(),
            addons_folder: "addons".into(),
            ..Default::default()
        };
        let Imported { notes: m_l, errors: errs, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &[social_item(demo::saved(&posts[4]), "Mastodon", false)], &listed);
        assert!(errs.is_empty(), "{errs:?}");
        let t_l = std::fs::read_to_string(v.abs(&m_l[0])).unwrap();
        assert!(t_l.contains("- **Thread:** 3 posts by @grace@fosstodon.org\n") && t_l.contains("- **Source:** [https://demo.social/@grace/demo-thread-1](https://demo.social/@grace/demo-thread-1)\n"), "{t_l}");
    }

    // spec: IMP-033, IMP-034
    #[test]
    fn markdown_files_become_notes_and_their_headings_are_lifted_when_the_box_is_ticked() {
        let (mut v, _d) = temp_vault("markdown");
        let src = test_dir::TestDir::new("import-mdsrc");
        let deep = "---\ntitle: x\n---\n### Intro\ntext\n```\n### code\n```\n#### Part\n";
        for (n, t) in [("Deep.md", deep), ("Top notes.markdown", "# Top\n## Sub\n"), ("Plain.MD", "no headings\n"), ("other.txt", "t")] {
            std::fs::write(src.join(n), t).unwrap();
        }
        let paths: Vec<PathBuf> = ["Deep.md", "Top notes.markdown", "Plain.MD", "other.txt"].iter().map(|n| src.join(n)).collect();
        let (mut items, notes) = items_from_paths(&paths);
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(items.iter().map(|i| i.kind().to_string()).collect::<Vec<_>>(), vec!["Markdown note", "Markdown note", "Markdown note", "Files"], "other files stay attachments");
        assert_eq!(items.iter().map(|i| i.title.as_str()).collect::<Vec<_>>(), vec!["Deep", "Top notes", "Plain", "other"]);
        assert!(items[0].detail().starts_with("Deep.md"), "{}", items[0].detail());
        assert!(items[0].tag_text().contains("Intro"));
        // the lift box is ticked for the one with headings but no #, and for it only
        let lifts: Vec<bool> = items.iter().take(3).map(|i| matches!(i.source, Source::Markdown { lift: true, .. })).collect();
        assert_eq!(lifts, vec![true, false, false]);
        let o = Options {
            folder: PathBuf::from("In"),
            tags: vec!["ignored".into()],
            keep_original: false,
            keep_docx: true,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: false,
            cut: Default::default(),
            addons_folder: "addons".into(),
            ..Default::default()
        };
        let Imported { notes: made, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items[..3], &o);
        assert!(errors.is_empty(), "{errors:?}");
        let read = |i: usize| std::fs::read_to_string(v.abs(&made[i])).unwrap();
        assert_eq!(made.iter().map(|m| rel_to_string(m)).collect::<Vec<_>>(), vec!["In/Deep.md", "In/Top notes.md", "In/Plain.md"], "named like the file, no date prefix");
        assert_eq!(crate::note_props::unstamped(&read(0)), "---\ntitle: x\n---\n# Intro\ntext\n```\n### code\n```\n## Part\n", "ticked: lifted, code and front matter untouched");
        assert_eq!((crate::note_props::unstamped(&read(1)).as_str(), crate::note_props::unstamped(&read(2)).as_str()), ("# Top\n## Sub\n", "no headings\n"), "the text as it is");
        // unticked: the text unchanged
        if let Source::Markdown { lift, .. } = &mut items[0].source {
            *lift = false;
        }
        items[0].title = "Deep again".into();
        let Imported { notes: made, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items[..1], &o);
        assert_eq!(crate::note_props::unstamped(&std::fs::read_to_string(v.abs(&made[0])).unwrap()), deep);
    }

    // spec: IMP-034, BOARD-002
    #[test]
    fn imp_034_board_002_an_imported_board_keeps_its_lanes() {
        let (mut v, _d) = temp_vault("markdown-board");
        let board = "---\ntype: board\n---\n## Doing\nquery: status:doing\n";
        let mut item = markdown_item("Sprint.md".into(), board.into());
        assert!(matches!(item.source, Source::Markdown { lift: false, .. }), "no box");
        // even a ticked box changes nothing
        if let Source::Markdown { lift, .. } = &mut item.source {
            *lift = true;
        }
        let o = Options { folder: PathBuf::from("In"), ..Default::default() };
        let Imported { notes: made, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &[item], &o);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(crate::note_props::unstamped(&std::fs::read_to_string(v.abs(&made[0])).unwrap()), board);
    }

    // spec: SYNC-099
    #[test]
    fn sync_099_a_file_that_is_an_lfs_pointer_is_not_copied_into_the_vault() {
        let (mut v, _d) = temp_vault("pointer");
        let src = test_dir::TestDir::new("import-pointer");
        std::fs::write(src.join("photo.png"), crate::git::lfs::test_pointer(3_000_000)).unwrap();
        std::fs::write(src.join("plan.pdf"), crate::git::lfs::test_pointer(1_000_000)).unwrap();
        std::fs::write(src.join("real.png"), b"png").unwrap();
        std::fs::write(src.join("more.dat"), crate::git::lfs::test_pointer(10)).unwrap();
        let paths: Vec<PathBuf> = ["photo.png", "plan.pdf", "real.png", "more.dat"].iter().map(|n| src.join(n)).collect();
        let (items, _) = items_from_paths(&paths);
        let o = Options {
            folder: PathBuf::from("In"),
            tags: vec![],
            keep_original: false,
            keep_docx: true,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: false,
            cut: Default::default(),
            addons_folder: "addons".into(),
            mail_free: String::new(),
            social_free: String::new(),
            ..Default::default()
        };
        let Imported { files, errors, notes, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
        assert_eq!(files.len(), 1, "only the real picture is copied: {files:?}");
        assert!(rel_to_string(&files[0]).ends_with("real.png") && notes.is_empty(), "{files:?} {notes:?}");
        for name in ["photo.png", "plan.pdf", "more.dat"] {
            assert!(errors.iter().any(|e| e.contains(name) && e.contains("is not downloaded")), "{name}: {errors:?}");
        }
    }

    // spec: IMP-031
    #[test]
    fn pictures_pdfs_and_audio_are_items_of_their_own_and_saved_as_files_without_a_note() {
        let (mut v, _d) = temp_vault("media");
        let src = test_dir::TestDir::new("import-mediasrc");
        for (n, d) in [("Cat.PNG", &b"png"[..]), ("anim.gif", b"gif"), ("plan.pdf", b"%PDF"), ("song.flac", b"fl"), ("clip.MKV", b"mk"), ("notes.txt", b"t1"), ("more.dat", b"t2")] {
            std::fs::write(src.join(n), d).unwrap();
        }
        let paths: Vec<PathBuf> = ["Cat.PNG", "anim.gif", "plan.pdf", "song.flac", "clip.MKV", "notes.txt", "more.dat"].iter().map(|n| src.join(n)).collect();
        let (mut items, notes) = items_from_paths(&paths);
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(items.iter().map(|i| i.kind().to_string()).collect::<Vec<_>>(), vec!["Image", "Image", "PDF", "Audio", "Video", "Files"], "the other files stay one note");
        assert_eq!(items[0].title, "Cat.PNG", "the file name is the title");
        assert_eq!(media::media_kind(Path::new("x.MP3")), Some(media::Kind::Audio));
        assert_eq!(media::media_kind(Path::new("x.txt")), None);
        // a renamed title keeps the extension; a file of the vault is linked where it is
        items[0].title = "A cat".into();
        items[1].title = "anim.gif".into();
        let o = Options {
            folder: PathBuf::from("Projekte"),
            tags: vec!["x".into()],
            keep_original: false,
            keep_docx: true,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: false,
            cut: Default::default(),
            addons_folder: "addons".into(),
            ..Default::default()
        };
        items.truncate(5);
        let Imported { notes, files, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
        assert!(errors.is_empty() && notes.is_empty(), "no note for media: {errors:?} {notes:?}");
        let names: Vec<String> = files.iter().map(|f| rel_to_string(f)).collect();
        let (y, m, d) = media::local_date();
        let stamp = format!("z_media/{y:04}/{m:02}/{:02}{m:02}{d:02}_", y.rem_euclid(100));
        assert_eq!(names, vec![format!("{stamp}A cat.PNG"), format!("{stamp}anim.gif"), format!("{stamp}plan.pdf"), format!("{stamp}song.flac"), format!("{stamp}clip.MKV")]);
        assert_eq!(std::fs::read(v.abs(&files[0])).unwrap(), b"png");
        assert!(!v.root.join("Projekte").exists(), "the notes folder is not made for files");
        // bytes (a download) are saved under their name; unticked items are left out
        let mut bytes = media_item(media::Kind::Image, "web.jpg".into(), MediaData::Bytes(b"jpg".to_vec()));
        let mut off = media_item(media::Kind::Audio, "off.mp3".into(), MediaData::Bytes(b"x".to_vec()));
        off.include = false;
        let Imported { files, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &[bytes.clone(), off], &o);
        assert_eq!(files.len(), 1);
        assert_eq!(std::fs::read(v.abs(&files[0])).unwrap(), b"jpg");
        assert_eq!(bytes.kind(), "Image");
        assert!(bytes.detail().contains("web.jpg") && bytes.detail().contains("KB"));
        // a name typed without the extension gets it
        bytes.title = "holiday".into();
        let Imported { files, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &[bytes], &o);
        assert!(rel_to_string(&files[0]).ends_with("_holiday.jpg"), "{files:?}");
        // media next to a note item: the note is made, the file saved
        let mixed = vec![event_item(Event { uid: "u".into(), summary: "Termin".into(), start: 0, end: 3600, ..Default::default() }, "Work".into(), None), media_item(media::Kind::Pdf, "a.pdf".into(), MediaData::Bytes(b"%PDF".to_vec()))];
        let r = import(crate::git::TreeGuard::shared_test(), &mut v, &mixed, &o);
        assert_eq!((r.notes.len(), r.files.len()), (1, 1));
    }

    // spec: VAULT-027
    #[test]
    fn imported_notes_and_files_get_portable_names_within_127_bytes() {
        let (mut v, _d) = temp_vault("portable");
        let day = t::days_from_civil(2026, 12, 2);
        let long_subject = format!("Re: Plan? {}", "wörter ".repeat(60));
        let e = |summary: &str| Event { uid: format!("ev-{}@x", summary.len()), summary: summary.into(), start: t::local_to_utc(day, 10 * 3600), end: t::local_to_utc(day, 11 * 3600), ..Default::default() };
        let mut mail = crate::mail::parse(&crate::mail::tests::sample_eml());
        mail.subject = long_subject;
        let src = test_dir::TestDir::new("import-portable-src");
        let file = src.join("Notes: 1?.txt");
        std::fs::write(&file, b"x").unwrap();
        let mut items = vec![
            email_item(mail, ("Mail: original?.eml".into(), b"raw".to_vec())),
            event_item(e("Meeting: Q4 *final*"), "Work".into(), Some(("Cal: x?.ics".into(), b"BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n".to_vec()))),
            markdown_item("Idea: A?.md".into(), "# Idea\n".into()),
            media_item(media::Kind::Pdf, "Plan: v2?.pdf".into(), MediaData::Bytes(b"%PDF".to_vec())),
        ];
        items.extend(items_from_paths(std::slice::from_ref(&file)).0);
        let o = Options {
            folder: PathBuf::from("In"),
            tags: vec![],
            keep_original: true,
            keep_docx: true,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: false,
            cut: Default::default(),
            addons_folder: "addons".into(),
            ..Default::default()
        };
        let Imported { notes, files, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(notes.len(), 4, "{notes:?}");
        for n in notes.iter().chain(&files) {
            let name = n.file_name().unwrap().to_string_lossy().into_owned();
            assert!(!name.contains([':', '?', '*', '<', '>']) && name.len() <= 127, "{name} ({} bytes)", name.len());
            assert!(v.root.join(n).exists(), "{n:?}");
        }
        let names: Vec<String> = notes.iter().map(|n| n.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert!(names.contains(&"2026-12-02 Meeting- Q4 -final-.md".to_string()), "{names:?}");
        assert!(names.contains(&"Idea- A-.md".to_string()), "{names:?}");
        assert!(files.iter().any(|f| f.to_string_lossy().ends_with("_Plan- v2-.pdf")), "{files:?}");
        // the links in the notes name the files as they really are
        let text = |n: &PathBuf| std::fs::read_to_string(v.abs(n)).unwrap();
        let ev = notes.iter().find(|n| n.to_string_lossy().contains("Meeting")).unwrap();
        assert!(text(ev).contains("/Cal- x-.ics]]"), "{}", text(ev));
        let em = notes.iter().find(|n| n.to_string_lossy().contains("Re- Plan")).unwrap();
        assert!(text(em).contains("/Mail- original-.eml]]"), "{}", text(em));
        let fl = notes.iter().find(|n| n.to_string_lossy().contains("Notes- 1-")).unwrap();
        assert!(text(fl).contains("_Notes- 1-.txt]]"), "{}", text(fl));
    }
    // spec: MEDIA-019, MEDIA-020, IMP-031
    #[test]
    fn a_media_file_from_outside_is_copied_or_stays_where_it_is_and_the_title_does_not_rename_a_linked_one() {
        use crate::media::intake::Choice;
        let (mut v, _d) = temp_vault("link-media");
        let src = test_dir::TestDir::new("import-linksrc");
        std::fs::create_dir_all(src.join("Lib")).unwrap();
        for n in ["cat.png", "Lib/song.mp3", "Plan.pdf"] {
            std::fs::write(src.join(n), n).unwrap();
        }
        std::fs::write(v.root.join("in.mp4"), b"v").unwrap();
        v.set_libraries(&[crate::media::outside::Library { name: "Lib".into(), path: src.join("Lib") }]);
        let abs = crate::fsutil::plain_path(src.canonicalize().unwrap());
        let o = Options {
            folder: PathBuf::new(),
            tags: vec![],
            keep_original: false,
            keep_docx: true,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: false,
            cut: Default::default(),
            addons_folder: "addons".into(),
            ..Default::default()
        };
        let item = |kind, name: &str, path: PathBuf, how| {
            let mut it = media_item(kind, name.into(), MediaData::Path(path));
            if let Source::Media { how: h, .. } = &mut it.source {
                *h = how;
            }
            it
        };
        let mut items = vec![
            item(media::Kind::Image, "cat.png", src.join("cat.png"), Choice::Link),
            item(media::Kind::Audio, "song.mp3", src.join("Lib/song.mp3"), Choice::Link),
            item(media::Kind::Pdf, "Plan.pdf", src.join("Plan.pdf"), Choice::Copy),
            item(media::Kind::Video, "in.mp4", v.root.join("in.mp4"), Choice::Link),
        ];
        items[0].title = "A cat".into();
        let before = std::fs::read_dir(v.root.join("z_media")).map(|d| d.count()).unwrap_or(0);
        let Imported { notes, files, linked, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
        assert!(notes.is_empty() && errors.is_empty(), "{notes:?} {errors:?}");
        // a linked file keeps its name (no "A cat"), a library link where there is a library
        assert_eq!(linked, vec![Linked { link: format!("![](<{}>)", media::intake::file_uri(&abs.join("cat.png"))), path: abs.join("cat.png") }, Linked { link: "![[@Lib/song.mp3]]".into(), path: abs.join("Lib/song.mp3") }]);
        // the copy is in the media folder, the file of the vault where it was
        let names: Vec<String> = files.iter().map(|f| rel_to_string(f)).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names[0].starts_with("z_media/") && names[0].ends_with("_Plan.pdf") && names[1] == "in.mp4", "{names:?}");
        assert_eq!(std::fs::read_dir(v.root.join("z_media")).unwrap().count(), before.max(1), "only the one copy is new");
        // a title renames a copy, as before
        let mut renamed = vec![item(media::Kind::Pdf, "Plan.pdf", src.join("Plan.pdf"), Choice::Copy)];
        renamed[0].title = "Quarter plan".into();
        let Imported { files, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &renamed, &o);
        assert!(rel_to_string(&files[0]).ends_with("_Quarter plan.pdf"), "{files:?}");
        // a file that is not there is an error, linked or not
        let gone = vec![item(media::Kind::Video, "gone.mp4", src.join("gone.mp4"), Choice::Link)];
        let Imported { linked, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &gone, &o);
        assert!(linked.is_empty() && errors.len() == 1 && errors[0].starts_with("could not save “gone.mp4”"), "{errors:?}");
        // the start of the dialog's choice
        let mut again = vec![item(media::Kind::Video, "x.mp4", src.join("cat.png"), Choice::Copy), media_item(media::Kind::Image, "b.png".into(), MediaData::Bytes(vec![1]))];
        preset_how(&mut again, Choice::Link);
        assert!(matches!(again[0].source, Source::Media { how: Choice::Link, .. }) && matches!(again[1].source, Source::Media { how: Choice::Copy, .. }), "downloads have no choice");
        assert!(again[0].outside_media(&v.root) && !again[1].outside_media(&v.root));
    }

    // spec: SEC-041, SEC-042
    #[test]
    fn a_mail_from_a_stranger_makes_a_note_without_live_links_embeds_or_extra_properties() {
        let (mut v, _d) = temp_vault("hostile-mail");
        let mut mail = crate::mail::parse(&crate::mail::tests::sample_eml());
        mail.subject = "Re: ![[private]] file:///etc/hostname".into();
        mail.from = format!("Eve [[Secret]] <eve@x.example>{}", "\ntype: injected");
        mail.text = "Hello ![[@Library/a.png]] and [[Private note]] and ![x](file:////host/share/a.png)\n".into();
        mail.attachments = vec![crate::mail::Attachment { name: "notes.md".into(), mime: "text/markdown".into(), data: b"# not a note".to_vec(), inline: false, cid: String::new(), kind: Default::default() }];
        let mut items = vec![email_item(mail, ("m.eml".into(), b"raw".to_vec()))];
        items[0].att_on = vec![true];
        find_people(&v, &["Adressbuch".to_string()], &mut items);
        let o = Options {
            folder: PathBuf::from("In"),
            tags: vec![],
            keep_original: false,
            keep_docx: false,
            people_dir: "Adressbuch".into(),
            other_books: vec![],
            header_list: true,
            cut: Default::default(),
            addons_folder: "addons".into(),
            ..Default::default()
        };
        let Imported { notes, errors, .. } = import(crate::git::TreeGuard::shared_test(), &mut v, &items, &o);
        assert!(errors.is_empty(), "{errors:?}");
        let text = std::fs::read_to_string(v.abs(&notes[0])).unwrap();
        assert!(text.contains("source: email\n"), "{text}");
        assert!(!text.contains("\ntype: injected"), "a header never starts a property: {text}");
        let body = text.split("## Message").nth(1).unwrap();
        assert!(!body.contains("![[") && !body.replace("\\[[", "").contains("[["), "{body}");
        assert!(!text.to_ascii_lowercase().contains("file:/"), "{text}");
        // the attachment is a file, not a note of the vault
        assert_eq!(notes.len(), 1);
        assert!(text.contains(".md.txt]]"), "{text}");
        v.rescan();
        assert!(v.files.iter().all(|f| !f.rel.to_string_lossy().contains("z_media") || f.kind == crate::vault::FileKind::Other), "no attachment is a note");
    }

    // spec: IMP-033, DATA-026
    #[test]
    fn data_026_a_markdown_file_with_a_byte_order_mark_is_imported_without_it() {
        let d = test_dir::TestDir::new("import-md-mark");
        let file = d.join("Idea.md");
        std::fs::write(&file, "\u{feff}---\ntitle: T\n---\n# Idea\n").unwrap();
        // the break: in `items_from_paths` take out the `strip_mark` of the text of a Markdown file (the only guard: `markdown_item` keeps the text as it is)
        let (items, notes) = items_from_paths(std::slice::from_ref(&file));
        assert!(notes.is_empty(), "{notes:?}");
        let Source::Markdown { text, .. } = &items[0].source else { panic!("a Markdown item") };
        assert_eq!(text, "---\ntitle: T\n---\n# Idea\n");
    }
}
