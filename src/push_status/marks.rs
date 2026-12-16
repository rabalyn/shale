//! The marks of the file list (XWIKI-095 to XWIKI-099): what a note, a folder and a ghost row show of the push state. The status file says what
//! the source knows; the host adds the current hash of each note (so M stays right between pushes, with no run) and the choice by its own
//! rules (so grey needs no source). Pure: no vault, no file, no clock beyond the text of the time.

use super::model::{State, Status, MAX_ORPHANS};
use shale_source_protocol::shown_url;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// What a note or folder shows. The order is the order of strength of a folder's roll-up (XWIKI-096): `!`, D, M, N; grey is no strength
/// (it stands for "nothing to say", dimmed) and is the lowest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mark {
    /// not chosen by the rules: dimmed, no letter
    Grey,
    /// the note has the sink's property but lies outside every home folder, so it is never sent: dimmed, the letter - (XWIKI-158); no strength in a folder
    Outside,
    /// only here, never sent: green, N
    New,
    /// changed since the last push: yellow, M
    Changed,
    /// at the other end and the note is gone: red, D
    Gone,
    /// changed at the other end by somebody else, not sent: red, !
    Refused,
}

impl Mark {
    /// The letter that stands beside the colour, so the colour is not the only sign (XWIKI-094); grey has none.
    pub fn letter(self) -> &'static str {
        match self {
            Mark::Grey => "",
            Mark::Outside => "-",
            Mark::New => "N",
            Mark::Changed => "M",
            Mark::Gone => "D",
            Mark::Refused => "!",
        }
    }

    /// What the mark says, for the hover and the screen reader.
    /// One short line of what the mark says (XWIKI-138). `source` is what the source is called to a person ("XWiki"); empty, it is
    /// "the wiki".
    pub fn words(self, source: &str) -> String {
        let wiki = if source.is_empty() { "the wiki".to_string() } else { format!("the {source}") };
        match self {
            Mark::Grey => "Not chosen by the publishing rules".to_string(),
            Mark::Outside => "Outside the home folder, not published".to_string(),
            Mark::New => "Only here, never pushed".to_string(),
            Mark::Changed => "Changed since the last push".to_string(),
            Mark::Gone => format!("Gone here, still in {wiki}"),
            Mark::Refused => format!("Changed in {wiki} by someone else since your last push, so it is not pushed"),
        }
    }

    /// Whether the state comes from the last dry run or push, not from this vault: its hover names the time of that status (XWIKI-138).
    pub fn is_remote(self) -> bool {
        matches!(self, Mark::Gone | Mark::Refused)
    }
}

/// The mark of one note, with the source's own words for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub mark: Mark,
    pub text: String,
    /// the address of the note's page at the source, when the status has one that may be shown (EXT-137: https, or this computer)
    pub url: Option<String>,
}

/// A row of a note that is gone from the vault but not from the other end (XWIKI-099): only drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ghost {
    /// the former vault path
    pub rel: PathBuf,
    pub text: String,
}

/// Everything the file list needs of the push state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub notes: HashMap<PathBuf, Note>,
    /// the strongest mark of the notes below a folder (XWIKI-096), by the folder's path; the vault's top has none
    pub folders: HashMap<PathBuf, Mark>,
    /// in the order of the paths, at most [`MAX_ORPHANS`]
    pub ghosts: Vec<Ghost>,
    /// orphan entries that are not drawn because of the limit
    pub more_ghosts: usize,
    /// entries of the status file that were not used: no vault path, or two of one key (XWIKI-099)
    pub unused: usize,
    /// when the source last ran
    pub at: Option<i64>,
    /// what the source is called to a person ("XWiki")
    pub source: String,
    /// bumps when the marks are replaced, so the rows of the list are made again
    pub epoch: u64,
}

/// What [`compute`] works from. The closures are the host's own: it knows its notes and its rules, the status file does not.
pub struct Inputs<'a> {
    pub status: &'a Status,
    /// the notes the marks are about, vault-relative (for the XWiki: the notes of the home folder)
    pub notes: &'a [PathBuf],
    /// whether a path belongs to what the marks are about
    pub scope: &'a dyn Fn(&Path) -> bool,
    /// the hash of the note as it would be sent now; none when it cannot be worked out (yet)
    pub current: &'a dyn Fn(&Path) -> Option<String>,
    /// whether the host's rules choose the note
    pub chosen: &'a dyn Fn(&Path) -> bool,
    /// whether the path is a file of the vault now
    pub exists: &'a dyn Fn(&Path) -> bool,
    /// whether the folder exists and is shown in the file list (the vault's top always is)
    pub folder_shown: &'a dyn Fn(&Path) -> bool,
}

/// The mark of one note (XWIKI-095, XWIKI-097): not chosen is grey; `refused` is `!`; no entry, or an entry with no `sent`, is N; a `sent` that is
/// not the current hash is M; the same is in sync. An entry of state `orphan` is about a page whose note is gone, not about this note. With no
/// current hash (not worked out yet) nothing is said of M.
pub fn derive(entry: Option<&super::model::Entry>, current: Option<&str>, chosen: bool) -> Option<Mark> {
    if !chosen {
        return Some(Mark::Grey);
    }
    let entry = entry.filter(|e| e.state != State::Orphan);
    if entry.is_some_and(|e| e.state == State::Refused) {
        return Some(Mark::Refused);
    }
    match entry.and_then(|e| e.sent.as_deref()) {
        None => Some(Mark::New),
        Some(sent) => current.filter(|c| *c != sent).map(|_| Mark::Changed),
    }
}

/// What the notes below a folder add up to.
#[derive(Default)]
struct Roll {
    strongest: Option<Mark>,
    notes: usize,
    grey: usize,
}

impl Roll {
    fn add(&mut self, mark: Option<Mark>) {
        self.notes += 1;
        match mark {
            Some(Mark::Grey) => self.grey += 1,
            Some(m) => self.strongest = self.strongest.max(Some(m)),
            None => {}
        }
    }

    /// XWIKI-096: the strongest mark; grey only when every note of the folder is grey.
    fn mark(&self) -> Option<Mark> {
        self.strongest.or((self.notes > 0 && self.grey == self.notes).then_some(Mark::Grey))
    }
}

/// The marks of every note, folder and ghost row.
pub fn compute(i: &Inputs, source: &str) -> Marks {
    let mut out = Marks { at: (i.status.at > 0).then_some(i.status.at), source: source.to_string(), ..Marks::default() };
    let mut rolls: HashMap<PathBuf, Roll> = HashMap::new();
    let by_key: HashMap<&str, &super::model::Entry> = i.status.entries.iter().map(|e| (e.entry.as_str(), e)).collect();
    let mut roll_up = |rel: &Path, mark: Option<Mark>| {
        for folder in rel.ancestors().skip(1).filter(|f| !f.as_os_str().is_empty()) {
            rolls.entry(folder.to_path_buf()).or_default().add(mark);
        }
    };
    for rel in i.notes.iter().filter(|r| (i.scope)(r)) {
        let entry = by_key.get(crate::vault::rel_to_string(rel).as_str()).copied();
        let mark = derive(entry, (i.current)(rel).as_deref(), (i.chosen)(rel));
        roll_up(rel, mark);
        if let Some(mark) = mark {
            out.notes.insert(rel.clone(), Note { mark, text: entry.map(|e| e.text.clone()).unwrap_or_default(), url: entry.and_then(|e| e.url.clone()).filter(|u| shown_url(u)) });
        }
    }
    // XWIKI-099: a ghost row only where the folder is, the note is not there, and the path is of the scope; nothing is opened or made
    let mut ghosts: Vec<Ghost> = i
        .status
        .entries
        .iter()
        .filter(|e| e.state == State::Orphan)
        .map(|e| Ghost { rel: e.path(), text: e.text.clone() })
        .filter(|g| (i.scope)(&g.rel) && !(i.exists)(&g.rel) && g.rel.parent().is_some_and(|p| p.as_os_str().is_empty() || (i.folder_shown)(p)))
        .collect();
    ghosts.sort_by(|a, b| a.rel.cmp(&b.rel));
    out.more_ghosts = ghosts.len().saturating_sub(MAX_ORPHANS);
    ghosts.truncate(MAX_ORPHANS);
    for g in &ghosts {
        roll_up(&g.rel, Some(Mark::Gone));
    }
    out.ghosts = ghosts;
    out.folders = rolls.into_iter().filter_map(|(f, r)| r.mark().map(|m| (f, m))).collect();
    out
}

impl Marks {
    /// XWIKI-158: the notes `notes` have the sink's property but lie outside every home folder: each gets the mark [`Mark::Outside`], so the property is
    /// not read as "published". They are not rolled up into a folder, and a note that has a mark already keeps it.
    pub fn add_outside(&mut self, notes: impl IntoIterator<Item = PathBuf>) {
        for rel in notes {
            self.notes.entry(rel).or_insert(Note { mark: Mark::Outside, text: String::new(), url: None });
        }
    }

    /// Nothing to draw.
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty() && self.folders.is_empty() && self.ghosts.is_empty()
    }

    /// The ghost rows of one folder (the vault's top is the empty path).
    pub fn ghosts_in<'a>(&'a self, folder: &'a Path) -> impl Iterator<Item = &'a Ghost> {
        self.ghosts.iter().filter(move |g| g.rel.parent() == Some(folder))
    }

    /// The hover text of a mark (XWIKI-138): its line, the source's own words when it gave some, and for a state that comes from the last
    /// dry run or push (`!` and D) the time of that status. `folder` puts "the strongest state of its notes" before it.
    pub fn hint(&self, mark: Mark, text: &str, folder: bool) -> String {
        let mut out = mark.words(&self.source);
        if !text.is_empty() {
            out = format!("{out}: {text}");
        }
        if let Some(at) = self.at_text().filter(|_| mark.is_remote()) {
            out = format!("{out} (as of {at})");
        }
        if folder {
            out = format!("The strongest state of its notes: {out}");
        }
        out
    }

    /// The hover text of a note's row; none for a note with no mark, so such a row gets no tooltip.
    pub fn note_hint(&self, rel: &Path) -> Option<String> {
        self.notes.get(rel).map(|n| self.hint(n.mark, &n.text, false))
    }

    /// The hover text of a folder's row.
    pub fn folder_hint(&self, rel: &Path) -> Option<String> {
        self.folders.get(rel).map(|m| self.hint(*m, "", true))
    }

    /// The hover text of a ghost row (a note that is gone).
    pub fn ghost_hint(&self, text: &str) -> String {
        self.hint(Mark::Gone, text, false)
    }

    /// "Status of the XWiki as of 14:32": how fresh the remote states are (XWIKI-098); none before the first run.
    pub fn as_of(&self) -> Option<String> {
        Some(format!("Status of the {} as of {}", self.source, self.at_text()?))
    }

    /// "14:32", "yesterday 14:32", "3 days ago, 14:32": when the source last ran; none before the first run.
    pub fn at_text(&self) -> Option<String> {
        let at = self.at?;
        let ((day, secs), today) = (crate::time::utc_to_local(at), crate::time::today());
        let time = crate::time::hhmm(secs);
        Some(match today - day {
            0 => time,
            1 => format!("yesterday {time}"),
            n if n > 1 => format!("{n} days ago, {time}"),
            _ => time,
        })
    }

    /// The line that counts the entries of the status file that were not used.
    pub fn unused_line(&self) -> Option<String> {
        (self.unused > 0).then(|| format!("{} entries of the status file are no path of a note and are not used", self.unused))
    }

    /// The line that counts the ghost rows that are not drawn (XWIKI-099).
    pub fn more_line(&self) -> Option<String> {
        (self.more_ghosts > 0).then(|| format!("{} more pages of notes that are gone are not shown", self.more_ghosts))
    }
}
