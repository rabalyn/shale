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

use crate::theme;
use eframe::egui::{self, text::LayoutJob, RichText, TextFormat, Ui};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The prefixes Shale itself uses after `[[`: people and documents.
pub const TAKEN: [&str; 2] = ["p", "d"];
/// The most rows of a list.
pub const MAX_ROWS: usize = 8;
/// The longest label of a link, in characters.
const MAX_LABEL: usize = 200;

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Row {
    /// what the list shows, one plain line
    pub label: String,
    /// a muted line after it (may be empty)
    pub detail: String,
    /// what a pick writes in place of `[[query` and the `]]` after it: a complete link, made by [`markdown_link`]
    pub link: String,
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
    /// The rows for `typed` (what follows the prefix and its blank, as typed), at most [`MAX_ROWS`].
    fn list(&self, typed: &str) -> Listing;

    /// A number that moves when what [`Source::list`] reads changes: a list that is open is made again then.
    fn revision(&self) -> u64;

    /// Whether the rows come from a server while the person types (EXT-435): notes are then listed below them (EXT-436).
    fn asks_server(&self) -> bool {
        false
    }

    /// The list that asked is gone.
    fn closed(&self) {}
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
}

#[derive(Default)]
struct Registry {
    entries: Vec<Registered>,
    /// counts the registrations
    count: u64,
}

fn registry() -> MutexGuard<'static, Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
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
    let new = Registered { owner: owner.to_string(), name: shown.name.to_string(), icon: shown.icon.to_string(), declared: declared.to_string(), chosen, source, generation: reg.count };
    match reg.entries.iter_mut().find(|e| e.owner == owner) {
        Some(e) => *e = new,
        None => reg.entries.push(new),
    }
}

/// Every link source, in the order they were registered: what menus and the palette are made from.
pub fn entries() -> Vec<Entry> {
    let reg = registry();
    let eff = effective(&reg.entries);
    reg.entries.iter().zip(eff).map(|(r, prefix)| Entry { owner: r.owner.clone(), name: r.name.clone(), icon: r.icon.clone(), prefix }).collect()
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
/// construct replaced by their look-alikes (`[` and `]` by parentheses, a backslash by a slash, `|` by a broken bar, a backtick by an apostrophe, `<` and `>` by
/// single angle quotes, `$` by the full-width one: it could begin a formula that swallows the end of the link). A backslash escape is no help here: Shale reads `x\](a)` as the label `x\` and the address `a`.
pub fn label_text(label: &str) -> String {
    let mapped: String = label
        .chars()
        .filter(|c| !crate::opener::is_invisible(*c))
        .map(|c| match c {
            '[' => '(',
            ']' => ')',
            '\\' => '/',
            '|' => '¦',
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
        Some(at) if link.starts_with('[') => format!("[{}{}", label_text(label), &link[at..]),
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
    /// the notes below the hits of a source that asks a server (EXT-436), set off by a line; they are picked like rows
    pub notes: Vec<Row>,
    /// the source of the open list, told when it closes
    source: Option<Arc<dyn Source>>,
    /// the byte where the query of the list starts (after its `[[`)
    pub start: Option<usize>,
    /// what the rows were made for: the owner, the typed text and the numbers of the registry and the source
    made: Option<(String, String, u64, u64)>,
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
        listing.rows.truncate(MAX_ROWS);
        self.listing = listing;
        self.notes = notes();
        self.source = Some(Arc::clone(&found.source));
        self.sel = on.and_then(|link| self.rows().position(|r| r.link == link)).unwrap_or(0);
        self.made = Some(key);
        true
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
        self.notes.clear();
        if let Some(source) = self.source.take() {
            source.closed();
        }
    }

    /// Draws the list at `pos`, with a search field for one that was opened at a place: the heading, the rows, the muted line and the keys. Only text is drawn: what a
    /// forge said never renders as markup. Gives the row clicked and where the list is.
    pub fn popup(&self, ui: &Ui, id: egui::Id, pos: egui::Pos2, search: Option<&mut String>) -> (Option<usize>, egui::Rect) {
        let mut clicked = None;
        let p = theme::palette();
        let area = egui::Area::new(id).order(egui::Order::Foreground).fixed_pos(pos).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(260.0);
                if let Some(query) = search {
                    search_field(ui, id, query);
                }
                if !self.listing.header.is_empty() {
                    ui.label(RichText::new(&self.listing.header).small().color(p.muted));
                }
                for (i, row) in self.listing.rows.iter().enumerate() {
                    if draw_row(ui, row, i == self.sel) {
                        clicked = Some(i);
                    }
                }
                if let Some(hint) = &self.listing.hint {
                    ui.label(RichText::new(hint).small().color(p.muted));
                }
                if !self.notes.is_empty() {
                    ui.separator();
                }
                for (i, row) in self.notes.iter().enumerate() {
                    let i = self.listing.rows.len() + i;
                    if draw_row(ui, row, i == self.sel) {
                        clicked = Some(i);
                    }
                }
                ui.label(RichText::new(crate::i18n::tr("link-prefix-keys")).small().color(p.faint));
            });
        });
        (clicked, area.response.rect)
    }
}

/// One row, drawn; true when it was clicked.
fn draw_row(ui: &mut Ui, row: &Row, selected: bool) -> bool {
    let p = theme::palette();
    let mut job = LayoutJob::default();
    let font = egui::TextStyle::Body.resolve(ui.style());
    job.append(&row.label, 0.0, TextFormat { font_id: font.clone(), color: p.text, ..Default::default() });
    if !row.detail.is_empty() {
        job.append(&format!("  {}", row.detail), 0.0, TextFormat { font_id: egui::FontId::new(font.size * 0.85, font.family.clone()), color: p.muted, ..Default::default() });
    }
    let r = ui.selectable_label(selected, job);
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
