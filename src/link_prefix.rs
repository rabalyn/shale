//! The `[[x ` completions of add-ons (EXT-024, FRG-204, #1336): a registry of prefixes. An add-on that declares `link_assist` in its manifest has a source that lists
//! rows for what is typed after `[[x ` out of what the host keeps for it (its index): no network, nothing asked of the add-on. The editor's `[[` list ([`crate::link_assist`])
//! asks [`context`] for the typed query and draws the rows of the source it finds; a pick replaces `[[query` and the `]]` the editor put after it with the link
//! the row says, and nothing else in the note.
//!
//! * **One registry of link sources** (EXT-434, EXT-448). [`entries`] lists them with name, icon and the prefix in force: the add-ons' ([`register`]) and the ones whose
//!   list the host draws itself ([`register_own`]: Paperless while the vault has a server). A list of an entry can also be opened at a place in a text, without its
//!   prefix ([`found`], `crate::editor::NoteEditor::open_link_list`, EXT-444).
//! * **The prefixes.** `p` (people) and `d` (documents) are taken by Shale. Two add-ons that declare the same prefix: the first keeps it, the second still installs and is
//!   inactive until the person chooses another prefix for it in Settings (`over` of [`register`]); [`clashes`] lists them so the window can say so.
//! * **The rows** are made when the typed text or what the source reads changes ([`Open::update`]), never in every frame.
//! * **The link** of a row is made by [`markdown_link`]: the label and the address are text from a forge and are made so that they can neither end the link nor begin
//!   another construct of a note.
//! * **Link or download** (EXT-447, EXT-450). A row that says what a download needs ([`Row::download`]) can be turned into one in a box that can save files
//!   ([`Open::downloads`]): [`Open::pick`] says what a pick of a row does.

use crate::i18n::{tr, tr_args};
use crate::link_file::{self, Download, Request};
use crate::link_pages::{self, Rest, Scroll};
use crate::link_picture::{self, Shown as Picture};
use crate::media::remake::Choice;
use crate::theme;
use eframe::egui::{self, text::LayoutJob, RichText, TextFormat, Ui};
#[cfg(not(test))]
use std::sync::OnceLock;
use std::sync::{Arc, Mutex, MutexGuard};

/// The prefixes Shale itself uses after `[[`: people and documents.
pub const TAKEN: [&str; 2] = ["p", "d"];
/// The most rows of a list.
pub const MAX_ROWS: usize = 8;
/// The longest label of a link, in characters.
const MAX_LABEL: usize = 200;
/// The place of the small picture before the words of a row, in points.
const ROW_PICTURE: egui::Vec2 = egui::vec2(40.0, 30.0);
/// The width of a list that scrolls, in points.
pub(crate) const LONG_WIDTH: f32 = 420.0;

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Row {
    /// what the list shows, one plain line
    pub label: String,
    /// a muted line after it (may be empty)
    pub detail: String,
    /// what a pick writes in place of `[[query` and the `]]` after it: a complete link, made by [`markdown_link`]
    pub link: String,
    /// what a download needs, for a row whose file can be downloaded (EXT-447)
    pub download: Option<Download>,
}

/// What a source lists for the typed text.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Listing {
    /// the heading of the list ("Forges")
    pub header: String,
    pub rows: Vec<Row>,
    /// one muted line, drawn when there are no rows or under them: what to do when the list is empty
    pub hint: Option<String>,
}

/// What an add-on gives the `[[x ` completion. It reads what the host holds, on the thread that draws, so it must be quick: it is asked once per typed text.
pub trait Source: Send + Sync {
    /// The rows for `typed` (what follows the prefix and its blank, as typed), at most [`MAX_ROWS`] for a source whose [`Source::rest`] is
    /// [`Rest::Unknown`].
    fn list(&self, typed: &str) -> Listing;

    /// A number that moves when what [`Source::list`] reads changes: a list that is open is made again then.
    fn revision(&self) -> u64;

    /// What there is after the rows, for a source that lists a server's hits page by page (EXT-461). A change of it moves the revision.
    fn rest(&self) -> Rest {
        Rest::Unknown
    }

    /// The person moved near the end of the rows: the next page is wanted.
    fn more(&self) {}

    /// Whether the listed rows have small pictures at all: a long list gives its rows the height of one then, before any is drawn.
    fn pictured(&self) -> bool {
        false
    }

    /// Whether the rows come from a server while the person types (EXT-435): notes are then listed below them (EXT-436).
    fn asks_server(&self) -> bool {
        false
    }

    /// The list that asked is gone.
    fn closed(&self) {}

    /// What to draw for the small picture of `row` (EXT-458); `ctx` makes its texture.
    fn picture(&self, _ctx: &egui::Context, _row: &Row) -> Picture {
        Picture::Nothing
    }

    /// The size and location that a download from this source starts with (EXT-449).
    fn start_choice(&self) -> Choice {
        Choice::default()
    }
}

/// How a source is named where it is offered: a menu, the palette.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub name: &'a str,
    /// a name of the host's icon set
    pub icon: &'a str,
}

/// One link source as the registry lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub owner: String,
    pub name: String,
    pub icon: String,
    /// what is typed after `[[` for it now; none: it clashes, and can still be opened at a place (EXT-444)
    pub prefix: Option<String>,
    /// it is offered as something to insert as well, with Download chosen (EXT-445)
    pub insert: Option<Insert>,
}

/// How a source is offered as something to insert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Insert {
    pub label: String,
    /// a name of the host's icon set
    pub icon: String,
}

struct Registered {
    owner: String,
    name: String,
    icon: String,
    declared: String,
    chosen: Option<String>,
    /// none: the host draws the list itself, under the `declared` prefix
    source: Option<Arc<dyn Source>>,
    /// the number of the registration: a list made for an older one is made again
    generation: u64,
    insert: Option<Insert>,
}

#[derive(Default)]
struct Registry {
    entries: Vec<Registered>,
    /// counts the registrations
    count: u64,
}

#[cfg(not(test))]
fn registry() -> MutexGuard<'static, Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// `cargo test` runs the tests as threads of one process: each has a registry of its own, so that no menu shows the sources of another test.
#[cfg(test)]
fn registry() -> MutexGuard<'static, Registry> {
    thread_local! {
        static REGISTRY: &'static Mutex<Registry> = Box::leak(Box::default());
    }
    REGISTRY.with(|r| *r).lock().unwrap_or_else(|e| e.into_inner())
}

/// A prefix as it is compared: letters and digits only, lower case, at most 8 of them; none for anything else.
fn clean(prefix: &str) -> Option<String> {
    let p = prefix.trim().to_lowercase();
    (!p.is_empty() && p.chars().count() <= 8 && p.chars().all(char::is_alphanumeric)).then_some(p)
}

/// Whether `text` can be a prefix at all: one to eight letters or digits (what the person typed in Settings is checked with it, at once).
pub fn is_prefix(text: &str) -> bool {
    clean(text).is_some()
}

/// The prefix each entry has now, in the order they were registered: none for an entry whose prefix is Shale's, is not a prefix or is an earlier entry's.
/// The host's own entries have their prefix first: it is theirs whatever an add-on declares.
fn effective(entries: &[Registered]) -> Vec<Option<String>> {
    let own = entries.iter().filter(|e| e.source.is_none()).map(|e| e.declared.to_lowercase());
    let mut have: Vec<String> = TAKEN.iter().map(|t| t.to_string()).chain(own).collect();
    entries
        .iter()
        .map(|e| {
            if e.source.is_none() {
                return Some(e.declared.clone());
            }
            let wanted = e.chosen.as_deref().and_then(clean).or_else(|| clean(&e.declared))?;
            if have.contains(&wanted) {
                return None;
            }
            have.push(wanted.clone());
            Some(wanted)
        })
        .collect()
}

/// Registers the source of add-on `owner` under the prefix its manifest declares; `chosen` is the prefix the person chose in Settings instead (empty or none: the
/// declared one). An add-on that is registered again keeps its place. Whether the prefix is free is [`clashes`]'s to say.
pub fn register(owner: &str, shown: Shown, declared: &str, chosen: Option<&str>, source: Arc<dyn Source>) {
    let chosen = chosen.map(str::trim).filter(|c| !c.is_empty()).map(str::to_string);
    put(owner, shown, declared, chosen, Some(source));
}

/// Registers a source whose list the host draws itself, under the `prefix` it has (EXT-434).
pub fn register_own(owner: &str, shown: Shown, prefix: &str) {
    put(owner, shown, prefix, None, None);
}

fn put(owner: &str, shown: Shown, declared: &str, chosen: Option<String>, source: Option<Arc<dyn Source>>) {
    let mut reg = registry();
    reg.count += 1;
    let new = Registered { owner: owner.to_string(), name: shown.name.to_string(), icon: shown.icon.to_string(), declared: declared.to_string(), chosen, source, generation: reg.count, insert: None };
    match reg.entries.iter_mut().find(|e| e.owner == owner) {
        Some(e) => *e = new,
        None => reg.entries.push(new),
    }
}

/// Says that the source of `owner` is something to insert as well, or no longer (after [`register`], which starts without).
pub fn offer_insert(owner: &str, insert: Option<Shown>) {
    if let Some(e) = registry().entries.iter_mut().find(|e| e.owner == owner) {
        e.insert = insert.map(|i| Insert { label: i.name.to_string(), icon: i.icon.to_string() });
    }
}

/// Every link source, in the order they were registered: what menus and the palette are made from.
pub fn entries() -> Vec<Entry> {
    let reg = registry();
    let eff = effective(&reg.entries);
    reg.entries.iter().zip(eff).map(|(r, prefix)| Entry { owner: r.owner.clone(), name: r.name.clone(), icon: r.icon.clone(), prefix, insert: r.insert.clone() }).collect()
}

/// Takes the source of `owner` back (the add-on is switched off or removed). Whether there was one.
pub fn unregister(owner: &str) -> bool {
    let mut reg = registry();
    let before = reg.entries.len();
    reg.entries.retain(|e| e.owner != owner);
    reg.entries.len() != before
}

/// The add-ons whose prefix is not theirs, with the prefix they wanted: for the words in Settings that ask the person for another one.
pub fn clashes() -> Vec<(String, String)> {
    let reg = registry();
    let eff = effective(&reg.entries);
    reg.entries.iter().zip(eff).filter(|(_, e)| e.is_none()).map(|(r, _)| (r.owner.clone(), r.chosen.clone().unwrap_or_else(|| r.declared.clone()))).collect()
}

/// The prefix `owner` completes after `[[` now; none when it has none (it is not registered or the prefix is not free).
pub fn prefix_of(owner: &str) -> Option<String> {
    let reg = registry();
    let at = reg.entries.iter().position(|e| e.owner == owner)?;
    effective(&reg.entries).into_iter().nth(at).flatten()
}

/// `help` of a setting of add-on `owner` with `{prefix}` filled in (EXT-446): the prefix in force, else (the add-on is not registered) the `chosen` one, else the
/// `declared` one.
pub fn in_help(help: &str, owner: &str, chosen: Option<&str>, declared: Option<&str>) -> String {
    let prefix = prefix_of(owner).or_else(|| chosen.and_then(clean)).or_else(|| declared.and_then(clean)).unwrap_or_default();
    help.replace("{prefix}", &prefix)
}

/// The source of `owner`, asked for `typed`: what a list that was opened at a place reads, whether or not the entry has a prefix (EXT-444). None for an entry whose
/// list the host draws itself.
pub fn found(owner: &str, typed: &str) -> Option<Found> {
    let reg = registry();
    let e = reg.entries.iter().find(|e| e.owner == owner)?;
    Some(Found { owner: e.owner.clone(), typed: typed.to_string(), source: Arc::clone(e.source.as_ref()?), revision: e.generation })
}

/// A source that owns the text typed after `[[`.
#[derive(Clone)]
pub struct Found {
    pub owner: String,
    /// what follows the prefix and its blank
    pub typed: String,
    pub source: Arc<dyn Source>,
    /// the number of the registration of the source when it was found: with the source's own, what a list is kept for (another add-on registering does not change it)
    pub revision: u64,
}

/// The source the text after `[[` is a query for: it starts with a registered prefix and a blank (`[[g shale` is a query, `[[gshale` is a note and `[[p ` is not ours).
/// None while nothing is registered, which is every note of a person who has no such add-on.
pub fn context(query: &str) -> Option<Found> {
    let reg = registry();
    if reg.entries.is_empty() {
        return None;
    }
    let eff = effective(&reg.entries);
    reg.entries.iter().zip(eff).find_map(|(e, prefix)| {
        let prefix = prefix?;
        let head = query.get(..prefix.len())?;
        let rest = query.get(prefix.len()..)?.strip_prefix(' ')?;
        let source = e.source.as_ref().filter(|_| head.eq_ignore_ascii_case(&prefix))?;
        Some(Found { owner: e.owner.clone(), typed: rest.to_string(), source: Arc::clone(source), revision: e.generation })
    })
}

// ---------------------------------------------------------------- the link a pick writes

/// A label as it may stand in `[…]` of a link: control and invisible characters gone, blanks as one, and the characters that could end the label or begin another
/// construct replaced by their look-alikes (`[` and `]` by parentheses, a backslash by a slash, a backtick by an apostrophe, `<` and `>` by
/// single angle quotes, `$` by the full-width one: it could begin a formula that swallows the end of the link). A `|` stays: it means something only in a table row, where whoever writes the link escapes it (`markdown::fit_to_row`). A backslash escape is no help here: Shale reads `x\](a)` as the label `x\` and the address `a`.
pub fn label_text(label: &str) -> String {
    let mapped: String = label
        .chars()
        .filter(|c| !crate::opener::is_invisible(*c))
        .map(|c| match c {
            '[' => '(',
            ']' => ')',
            '\\' => '/',
            '`' => '\'',
            '<' => '‹',
            '>' => '›',
            '$' => '＄',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let line = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut: String = line.chars().take(MAX_LABEL).collect();
    if cut.is_empty() {
        "link".to_string()
    } else {
        cut
    }
}

/// An address as it may stand in `(…)` of a link: what could end it or make a title or another construct (`(`, `)`, blanks, `<`, `>`, `"`, a backslash, `[`, `]`, `|`,
/// a backtick and control characters) as `%XX`.
fn destination(url: &str) -> String {
    let mut out = String::with_capacity(url.len());
    for c in url.trim().chars() {
        if c.is_control() || c.is_whitespace() || crate::opener::is_invisible(c) || matches!(c, '(' | ')' | '<' | '>' | '"' | '\\' | '[' | ']' | '|' | '`' | '\'') {
            let mut buf = [0u8; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Words from outside (the title of an issue) as they may stand in the label of a link in a note: every character that Shale itself acts on in a line of a note becomes its
/// look-alike, so the title can make no tag (`#`), no comment that swallows the note (`%%`), no highlight, bold, underline or strike-through (`=`, `*`, `_`, `~`), no
/// template placeholder (`{{`), no block id (`^`), no mention or citation (`@`), no task date or done stamp (`📅`, `✅`, `due:`), no inline field (`::`) and no bare address
/// (`://`, `mailto:`) of its own. Only for the words, not for a tag such as `shale#1062`, whose `#` stands after a letter and is no tag; [`markdown_link`] then cleans what
/// is left (brackets, backslash, `|`, backticks, angle brackets, `$`, control characters).
pub fn inert_words(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '#' => '＃',
            '%' => '％',
            '=' => '＝',
            '*' => '∗',
            '_' => '＿',
            '~' => '∼',
            '{' => '｛',
            '}' => '｝',
            '^' => 'ˆ',
            '@' => '＠',
            ':' => '∶',
            // (the marks of the task plugin, Shale reads two of them: a date and a done stamp)
            '📅' | '✅' | '⏳' | '🛫' | '➕' | '❌' | '🔁' => ' ',
            c => c,
        })
        .collect()
}

/// The Markdown link `[label](address)` of a pick: the label and the address come from outside, and neither can end the link or begin another one (FRG-205).
pub fn markdown_link(label: &str, url: &str) -> String {
    format!("[{}]({})", label_text(label), destination(url))
}

/// `link` (made by [`markdown_link`]) with `label` in place of its words: the text that was selected where the list was opened, made safe the same way (EXT-444).
pub fn with_label(link: &str, label: &str) -> String {
    match link.find("](") {
        // (words selected in a table cell have their bar written `\|`)
        Some(at) if link.starts_with('[') => format!("[{}{}", label_text(&label.replace("\\|", "|")), &link[at..]),
        _ => link.to_string(),
    }
}

// ---------------------------------------------------------------- the list on screen

/// The search field of a list that was opened at a place (EXT-444): it keeps the keyboard while the list is open.
pub fn search_field(ui: &mut Ui, id: egui::Id, query: &mut String) {
    let field = ui.add(egui::TextEdit::singleline(query).id(id.with("search")).desired_width(240.0).lock_focus(true));
    if !field.has_focus() {
        field.request_focus();
    }
}

/// What a text box keeps of the open `[[x ` list.
#[derive(Default)]
pub struct Open {
    /// the list was drawn in the last frame
    pub open: bool,
    pub sel: usize,
    pub listing: Listing,
    /// the widest the open list has been: it does not get narrower while it is open (EXT-468); 0 before it is drawn
    width: f32,
    /// what there is after the source's rows
    pub rest: Rest,
    scroll: Scroll,
    /// the notes below the hits of a source that asks a server (EXT-436), set off by a line; they are picked like rows
    pub notes: Vec<Row>,
    /// the source of the open list, told when it closes
    source: Option<Arc<dyn Source>>,
    /// the byte where the query of the list starts (after its `[[`)
    pub start: Option<usize>,
    /// what the rows were made for: the owner, the typed text and the numbers of the registry and the source
    made: Option<(String, String, u64, u64)>,
    /// the box can save a file: only then has a row a download (EXT-447)
    pub downloads: bool,
    /// the list stands on Download
    download: bool,
    /// the size and location of this pick: from the source's settings, gone with the list
    choice: Choice,
    /// the line being written, set by whoever draws the list: the card beside it keeps off it (EXT-468)
    pub line: Option<egui::Rect>,
}

/// What a click in the drawn list asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clicked {
    pub row: usize,
    /// by the row's Download button
    pub download: bool,
}

/// What one frame of the drawn list gives back.
pub struct Drawn {
    pub clicked: Option<Clicked>,
    /// a control of the list was used: the text box wants the keyboard back
    pub used: bool,
    pub rect: egui::Rect,
}

/// What a pick of a row writes into the note, and the download that follows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub link: String,
    pub download: Option<Request>,
}

impl Open {
    /// Makes the rows again when the typed text, the registry or what the source reads changed; true when it did. `notes` gives the rows below
    /// the source's own.
    pub fn update(&mut self, found: &Found, notes: impl FnOnce() -> Vec<Row>) -> bool {
        let key = (found.owner.clone(), found.typed.clone(), found.revision, found.source.revision());
        if self.made.as_ref() == Some(&key) {
            return false;
        }
        // (for the same text and owner the row the person is on stays the one they are on, found by its link: a sync batch or another view moves the revision under their hands)
        let same_text = self.made.as_ref().is_some_and(|(owner, typed, ..)| *owner == key.0 && *typed == key.1);
        // (a note that was on top only for want of hits gives the top to the first hit)
        let on = if same_text && (self.sel > 0 || !self.listing.rows.is_empty()) { self.picked_link() } else { None };
        let mut listing = found.source.list(&found.typed);
        self.rest = found.source.rest();
        if self.rest == Rest::Unknown {
            listing.rows.truncate(MAX_ROWS);
        }
        if !same_text {
            self.scroll.top();
        }
        self.listing = listing;
        self.notes = notes();
        self.follow(found);
        self.sel = on.and_then(|link| self.rows().position(|r| r.link == link)).unwrap_or(0);
        self.made = Some(key);
        true
    }

    /// Takes the source of `found`: another one than before is told that the old list is gone, and a new list starts as a link with the source's own choice.
    fn follow(&mut self, found: &Found) {
        if self.source.as_ref().is_some_and(|old| Arc::ptr_eq(old, &found.source)) {
            return;
        }
        if let Some(old) = self.source.replace(Arc::clone(&found.source)) {
            old.closed();
        }
        self.download = false;
        self.choice = found.source.start_choice();
    }

    /// Asks the source for the next page, where that is something to ask for.
    fn more(&self) {
        if let Some(source) = self.source.as_ref().filter(|_| self.rest.can_ask()) {
            source.more();
        }
    }

    /// Whether a key has something to do in this list: a row to go to, or a page to ask for.
    pub fn takes_keys(&self) -> bool {
        self.rows().next().is_some() || self.rest.can_ask()
    }

    /// One row down or up, around the ends; not around the end of rows of which more are coming. A step near the end of the source's rows asks for the next
    /// page (EXT-461).
    pub fn step(&mut self, down: bool) {
        let n = self.rows().count();
        if n > 0 {
            let coming = matches!(self.rest, Rest::More | Rest::Loading) && self.notes.is_empty();
            self.sel = match down {
                true if coming && self.sel + 1 >= n => n - 1,
                true => (self.sel + 1) % n,
                false => (self.sel + n - 1) % n,
            };
            if self.sel < self.listing.rows.len() {
                self.scroll.reveal(self.sel);
            }
        }
        if link_pages::near_end(self.sel, self.listing.rows.len()) {
            self.more();
        }
    }

    /// Whether a row of the list can be downloaded here.
    pub fn downloadable(&self) -> bool {
        self.downloads && self.rows().any(|r| r.download.is_some())
    }

    /// Whether the list stands on Download.
    pub fn downloading(&self) -> bool {
        self.download && self.downloadable()
    }

    /// Stands on Download (`true`) or Link.
    pub fn set_download(&mut self, on: bool) {
        self.download = on;
    }

    /// The other one of Link and Download; nothing for a list without a file to download.
    pub fn flip(&mut self) {
        if self.downloadable() {
            self.download = !self.download;
        }
    }

    pub fn next_size(&mut self) {
        if self.downloading() {
            self.choice.size = link_file::next_size(self.choice.size);
        }
    }

    pub fn other_location(&mut self) {
        if self.downloading() {
            self.choice.location = link_file::other_location(self.choice.location);
        }
    }

    /// What a pick of row `i` does; `download`: by its Download button. None for a download that can't be made of this file with this choice:
    /// the list then stands on Download with the row chosen, which says why (EXT-452).
    pub fn pick(&mut self, i: usize, download: bool) -> Option<Picked> {
        let row = self.rows().nth(i)?.clone();
        let file = row.download.filter(|_| self.downloads && (download || self.download));
        let Some(file) = file else { return Some(Picked { link: row.link, download: None }) };
        if matches!(link_file::outlook(&file.title, self.choice), link_file::Outlook::Refused(_)) {
            (self.download, self.sel) = (true, i);
            return None;
        }
        let owner = self.made.as_ref().map(|(owner, ..)| owner.clone())?;
        let wanted = Request { owner, file, choice: self.choice, placeholder: row.link.clone() };
        Some(Picked { link: row.link, download: Some(wanted) })
    }

    /// Everything that can be picked, in the order it is drawn: the source's rows, then the notes.
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        self.listing.rows.iter().chain(&self.notes)
    }

    /// The link of the row the person is on: what Enter would write. Keys name the row by it, not by its place, because the rows can be made again between the key and
    /// the pick (FRG-204).
    pub fn picked_link(&self) -> Option<String> {
        self.rows().nth(self.sel).map(|r| r.link.clone())
    }

    /// The list is not wanted (the query is another one or the box lost it).
    pub fn close(&mut self) {
        self.open = false;
        self.start = None;
        self.made = None;
        self.listing = Listing::default();
        self.rest = Rest::Unknown;
        self.scroll.top();
        self.width = 0.0;
        self.notes.clear();
        self.download = false;
        if let Some(source) = self.source.take() {
            source.closed();
        }
    }

    /// Draws the list at `pos`, with a search field for one that was opened at a place: the heading, the rows, the muted line, the choice of a
    /// download and the keys. Only text is drawn: what a forge said never renders as markup. A control that changes the list is applied here.
    pub fn popup(&mut self, ui: &Ui, id: egui::Id, pos: egui::Pos2, search: Option<&mut String>) -> Drawn {
        let (mut clicked, mut used, mut over) = (None, false, None);
        let p = theme::palette();
        // (a window that became narrower than the kept width: the list begins with its own again)
        if self.width > ui.ctx().content_rect().width() - 40.0 {
            self.width = 0.0;
        }
        let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(self.width.max(260.0));
                if let Some(query) = search {
                    search_field(ui, id, query);
                }
                if !self.listing.header.is_empty() {
                    ui.label(RichText::new(&self.listing.header).small().color(p.muted));
                }
                clicked = self.draw_source_rows(ui, &mut over);
                if let Some(hint) = &self.listing.hint {
                    ui.label(RichText::new(hint).small().color(p.muted));
                }
                used |= self.draw_rest(ui);
                if !self.notes.is_empty() {
                    ui.separator();
                }
                for i in self.listing.rows.len()..self.listing.rows.len() + self.notes.len() {
                    clicked = self.draw_row(ui, i, None, None, &mut over).or(clicked);
                }
                used |= self.draw_choice(ui);
                ui.label(RichText::new(self.keys_line(ui.ctx())).small().color(p.faint));
                self.width = ui.min_rect().width();
            });
        });
        // (a short list has nothing to scroll: the wheel over it still says that the person looks for more)
        let long = self.scrolls();
        if !long && self.scroll.wheel(ui.ctx(), area.response.rect, self.listing.rows.len(), self.rest.can_ask()) {
            self.more();
        }
        self.pointer_and_card(ui.ctx(), over, area.response.rect);
        Drawn { clicked, used, rect: area.response.rect }
    }

    /// The row that the pointer moved over is the highlighted one (EXT-469; not one that rows slid under, and not while a button or a
    /// finger is down), and the window is told which row that is, for the card beside the list (EXT-466).
    fn pointer_and_card(&mut self, ctx: &egui::Context, over: Option<usize>, list: egui::Rect) {
        let moved = ctx.input(|i| i.pointer.delta() != egui::Vec2::ZERO && !i.pointer.any_down());
        if let Some(row) = over.filter(|row| moved && *row != self.sel) {
            self.sel = row;
            ctx.request_repaint();
        }
        if let Some(line) = self.line {
            let url = self.rows().nth(self.sel).and_then(|r| crate::link_beside::address(&r.link)).map(str::to_string);
            crate::link_beside::report(ctx, crate::link_beside::Report { url, list, line });
        }
    }

    /// Whether the source's rows are more than the list shows at once.
    fn scrolls(&self) -> bool {
        self.rest != Rest::Unknown && self.listing.rows.len() > MAX_ROWS
    }

    /// The source's rows: all of them, or for a long paged list the ones in sight, which are the only ones whose pictures are asked for.
    fn draw_source_rows(&mut self, ui: &mut Ui, over: &mut Option<usize>) -> Option<Clicked> {
        let rows = self.listing.rows.len();
        let mut clicked = None;
        if !self.scrolls() {
            let pictures = self.pictures(ui.ctx(), 0..rows);
            for i in 0..rows {
                clicked = self.draw_row(ui, i, pictures.get(i), None, over).or(clicked);
            }
            return clicked;
        }
        let width = LONG_WIDTH.min(ui.ctx().content_rect().width() - 40.0).max(200.0);
        ui.set_width(width);
        let pictured = self.source.as_ref().is_some_and(|s| s.pictured());
        let height = crate::link_pages::row_height(ui).max(if pictured { ROW_PICTURE.y } else { 0.0 });
        let mut scroll = std::mem::take(&mut self.scroll);
        let near = scroll.show(ui, (rows, MAX_ROWS, height, self.rest.can_ask()), |ui, range| {
            let pictures = self.pictures(ui.ctx(), range.clone());
            for (at, i) in range.enumerate() {
                clicked = self.draw_row(ui, i, pictures.get(at), Some(height), over).or(clicked);
            }
        });
        self.scroll = scroll;
        if near {
            self.more();
        }
        clicked
    }

    /// The line about what there is after the rows; the ones that can be asked for are a button. Whether it was used.
    fn draw_rest(&self, ui: &mut Ui) -> bool {
        let asked = self.rest.show(ui);
        if asked {
            self.more();
        }
        asked
    }

    /// What the source's rows in `range` have before their words: one place for each, or none when no row has a picture or waits for one.
    fn pictures(&self, ctx: &egui::Context, range: std::ops::Range<usize>) -> Vec<Picture> {
        let Some(source) = &self.source else { return Vec::new() };
        let pictures: Vec<Picture> = self.listing.rows[range].iter().map(|row| source.picture(ctx, row)).collect();
        if pictures.iter().all(|p| matches!(p, Picture::Nothing)) {
            return Vec::new();
        }
        pictures
    }

    /// One row, with its Download button when it has a file; the chosen row of a list on Download says what will be saved.
    /// `height`: a row of a long list, which has that height and one line. `over` becomes this row when the pointer is in it.
    fn draw_row(&self, ui: &mut Ui, i: usize, picture: Option<&Picture>, height: Option<f32>, over: &mut Option<usize>) -> Option<Clicked> {
        let row = self.rows().nth(i)?;
        let selected = i == self.sel;
        let file = row.download.as_ref().filter(|_| self.downloads);
        let mut shown = row.clone();
        if let Some(file) = file.filter(|_| selected && self.download) {
            let words = link_file::row_words(&file.title, self.choice);
            shown.detail = if shown.detail.is_empty() { words } else { format!("{} · {words}", shown.detail) };
        }
        let mut clicked = None;
        let size = egui::vec2(ui.available_width(), height.unwrap_or_default());
        let button = |ui: &mut Ui, clicked: &mut Option<Clicked>| {
            let button = ui.small_button(tr("link-download-button"));
            let name = tr_args("link-download-button-for", &[("name", &row.label)]);
            button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            if button.clicked() {
                *clicked = Some(Clicked { row: i, download: true });
            }
        };
        let words = |ui: &mut Ui, clicked: &mut Option<Clicked>| {
            let on_picture = picture.is_some_and(|p| picture_box(ui, p));
            if row_label(ui, &shown, selected, height.is_some()) || on_picture {
                *clicked = Some(Clicked { row: i, download: false });
            }
        };
        let drawn = match height {
            None => {
                let line = ui.horizontal(|ui| {
                    words(ui, &mut clicked);
                    if file.is_some() {
                        button(ui, &mut clicked);
                    }
                });
                line.response.rect
            }
            // (the button first, from the right, so that the words are cut to what is left)
            Some(_) => {
                let line = ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.set_min_size(size);
                    if file.is_some() {
                        button(ui, &mut clicked);
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| words(ui, &mut clicked));
                });
                line.response.rect
            }
        };
        if ui.rect_contains_pointer(drawn) {
            *over = Some(i);
        }
        clicked
    }

    /// The controls of the size and the location, while the list stands on Download. Whether one was used.
    fn draw_choice(&mut self, ui: &mut Ui) -> bool {
        if !self.downloading() {
            return false;
        }
        let (mut size, mut location) = (false, false);
        ui.horizontal_wrapped(|ui| {
            let words = tr_args("link-download-size", &[("size", &link_file::size_words(self.choice.size))]);
            size = ui.small_button(words).on_hover_text(tr("link-download-next-size")).clicked();
            let words = tr_args("link-download-location", &[("location", &link_file::location_words(self.choice.location))]);
            location = ui.small_button(words).on_hover_text(tr("link-download-toggle-location")).clicked();
        });
        if size {
            self.next_size();
        }
        if location {
            self.other_location();
        }
        size || location
    }

    /// The keys of the list, with the ones that are set now (EXT-447, EXT-450).
    fn keys_line(&self, ctx: &egui::Context) -> String {
        let mut line = tr("link-prefix-keys");
        let mut add = |key: Option<String>, what: String| {
            if let Some(key) = key {
                line.push_str(" · ");
                line.push_str(&format!("{key} {what}"));
            }
        };
        if self.downloadable() {
            add(crate::keys::link_switch(ctx).hint(), tr("link-download-switch"));
        }
        if self.downloading() {
            add(crate::keys::link_size(ctx).hint(), tr("link-download-next-size"));
            add(crate::keys::link_location(ctx).hint(), tr("link-download-toggle-location"));
        }
        line
    }
}

/// The place before the words of a row, with its picture when it is here; true when it was clicked, which picks the row. It is decoration:
/// it has no name of its own and takes no focus.
fn picture_box(ui: &mut Ui, picture: &Picture) -> bool {
    let (rect, response) = ui.allocate_exact_size(ROW_PICTURE, egui::Sense::CLICK);
    if let Picture::Here(texture) = picture {
        let size = link_picture::fitted(texture, ROW_PICTURE);
        egui::Image::new(texture).paint_at(ui, egui::Rect::from_center_size(rect.center(), size));
    }
    response.clicked()
}

/// The row's text, drawn; true when it was clicked.
fn row_label(ui: &mut Ui, row: &Row, selected: bool, one_line: bool) -> bool {
    let p = theme::palette();
    let mut job = LayoutJob::default();
    let font = egui::TextStyle::Body.resolve(ui.style());
    job.append(&row.label, 0.0, TextFormat { font_id: font.clone(), color: p.text, ..Default::default() });
    if !row.detail.is_empty() {
        job.append(&format!("  {}", row.detail), 0.0, TextFormat { font_id: egui::FontId::new(font.size * 0.85, font.family.clone()), color: p.muted, ..Default::default() });
    }
    let button = egui::Button::selectable(selected, job);
    let r = ui.add(if one_line { button.truncate().min_size(egui::vec2(0.0, crate::link_pages::row_height(ui))) } else { button });
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::MenuItem, true, selected, row_words(row)));
    r.clicked()
}

/// The words a screen reader reads for a row.
fn row_words(row: &Row) -> String {
    if row.detail.is_empty() {
        row.label.clone()
    } else {
        format!("{} · {}", row.label, row.detail)
    }
}
