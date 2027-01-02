//! Graph views (LINK-070 to LINK-047): several graphs, each with an id, a name, its own layout, filter and follow switch, saved in the
//! vault as `.shale/graphs/<id>.json` with a history of its last 20 versions.
//!
//! Three parts: the pure data and rules (ids, names, the file, the history, [`Autosave`]), the [`Store`] that reads and writes the files of a
//! vault (every file is untrusted input, LINK-046), and [`Graphs`], what the window holds: the graph tab `main`, the compact graph of the
//! side panel `side`, and every other view that is open.

use super::colours::Mode;
use super::search::Term;
use super::tags::{self, TagForce};
use super::{DateBy, GraphView, Layout};
use crate::git::TreeGuard;
use crate::vault_state::{GraphFilter, VaultSettings};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The id of the graph tab that opens from the ribbon, and of the graph of the side panel.
const MAIN: &str = "main";
const SIDE: &str = "side";
/// The longest name of a view, in characters (LINK-070).
pub const NAME_MAX: usize = 60;
/// How many earlier versions a file keeps (LINK-072).
pub const HISTORY_MAX: usize = 20;
/// The biggest file of a view that is read, in bytes (LINK-046).
pub const FILE_MAX: usize = 1_000_000;
/// How many saved views the Open menu lists, and how many files of the folder are looked at for them (LINK-045).
pub const LIST_MAX: usize = 200;
const SCAN_MAX: usize = 1000;
/// A change is written this long after the first change that is not written yet (LINK-072).
pub const SAVE_AFTER: Duration = Duration::from_secs(2);
/// The version of the file this Shale writes.
const VERSION: u64 = 1;

/// The id of a graph view: `main`, `side`, or `g` and eight lower-case hex digits. Nothing else is an id, so it is always safe as a
/// file name on every system (no reserved names such as `con`, no dots, no separators) and no name a person typed reaches a path.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct GraphId(String);

impl GraphId {
    pub fn main() -> GraphId {
        GraphId(MAIN.to_string())
    }

    pub fn side() -> GraphId {
        GraphId(SIDE.to_string())
    }

    /// The id a text stands for, when it is one.
    pub fn parse(text: &str) -> Option<GraphId> {
        let made = text.len() == 9 && text.starts_with('g') && text[1..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        (text == MAIN || text == SIDE || made).then(|| GraphId(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_main(&self) -> bool {
        self.0 == MAIN
    }

    /// A new id that `taken` does not know. The digits come from the random keys the standard library gives every hasher.
    pub fn fresh(taken: impl Fn(&GraphId) -> bool) -> GraphId {
        use std::hash::{BuildHasher, Hasher};
        loop {
            let n = std::collections::hash_map::RandomState::new().build_hasher().finish() as u32;
            let id = GraphId(format!("g{n:08x}"));
            if !taken(&id) {
                return id;
            }
        }
    }
}

/// The part of a filter a view owns (LINK-070): the years, months, undated notes and the focused month. The four numbers (`top`,
/// `limit_links`, `limit_over`, `limit_keep`) are vault-wide, in the vault's settings (Settings → Graph); here they are the defaults.
pub fn own_part(f: &GraphFilter) -> GraphFilter {
    let d = GraphFilter::default();
    GraphFilter { top: d.top, limit_links: d.limit_links, limit_over: d.limit_over, limit_keep: d.limit_keep, ..f.clone() }
}

/// `f` with the four vault-wide numbers of `from`.
pub fn with_numbers(mut f: GraphFilter, from: &GraphFilter) -> GraphFilter {
    f.top = from.top;
    f.limit_links = from.limit_links;
    f.limit_over = from.limit_over;
    f.limit_keep = from.limit_keep;
    f
}

/// A name as a view keeps it: no control characters, at most [`NAME_MAX`] characters (LINK-070, LINK-046).
pub fn clean_name(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).take(NAME_MAX).collect()
}

/// The name a tab and a menu show: “Graph” while there is none.
pub fn shown(name: &str) -> &str {
    if name.trim().is_empty() {
        "Graph"
    } else {
        name
    }
}

/// What a view looks like and what a pull or a push copies besides it (LINK-071): the layout by the name the settings use for it, the
/// filter, the follow switch and the date the year rings go by (LINK-056), and the colour mode, which a pull and a push do not copy. Not the zoom, the position or the switches of the tab.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Look {
    pub layout: String,
    pub filter: GraphFilter,
    pub follow: bool,
    /// how the notes are filled (LINK-051): the view's own look, saved in its file, but not copied by Pull and Push
    pub colours: String,
    /// the date the year rings go by, by its name (none in the file: created, LINK-056)
    #[serde(skip_serializing_if = "String::is_empty")]
    pub rings_by: String,
    /// the tags the force-directed layout pulls together, with their strengths (LINK-059): part of the layout, so Pull and Push copy it
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tag_forces: Vec<TagForce>,
    /// the search term with its kind and depth (LINK-077): saved with the view and its versions, not copied by Pull and Push
    #[serde(skip_serializing_if = "Term::is_default")]
    pub search: Term,
}

impl Look {
    pub fn new(layout: Layout, filter: GraphFilter, follow: bool) -> Look {
        Look { layout: layout.name().to_string(), filter, follow, colours: Mode::Off.name().to_string(), rings_by: String::new(), tag_forces: vec![], search: Term::default() }
    }

    /// The look with this search term (LINK-077).
    pub fn with_search(mut self, term: Term) -> Look {
        self.search = term;
        self
    }

    /// The look with these tag forces.
    pub fn with_tag_forces(mut self, forces: Vec<TagForce>) -> Look {
        self.tag_forces = forces;
        self
    }

    /// The look with this colour mode.
    pub fn with_colours(mut self, mode: Mode) -> Look {
        self.colours = mode.name().to_string();
        self
    }

    pub fn colours(&self) -> Mode {
        Mode::from_name(&self.colours)
    }

    /// The look with the year rings going by `by` (LINK-056).
    pub fn by(self, by: DateBy) -> Look {
        Look { rings_by: by.name().to_string(), ..self }
    }

    pub fn dates(&self) -> DateBy {
        DateBy::from_name(&self.rings_by)
    }

    pub fn layout(&self) -> Layout {
        Layout::from_name(&self.layout)
    }

    /// The look of a file that is read: a layout this version knows, a filter inside its ranges (LINK-046).
    fn checked(self) -> Look {
        let (layout, colours, rings_by) = (self.layout().name().to_string(), self.colours().name().to_string(), self.dates().name().to_string());
        Look { layout, filter: own_part(&self.filter.clamped()), follow: self.follow, colours, rings_by, tag_forces: tags::clean(self.tag_forces), search: self.search.clean() }
    }
}

/// One earlier state of a view, with the time (unix seconds) it was replaced (LINK-072).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Version {
    pub at: u64,
    pub name: String,
    pub look: Look,
}

/// The content of `.shale/graphs/<id>.json` (LINK-072).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct SavedView {
    pub version: u64,
    pub name: String,
    /// when it was saved, in unix seconds
    pub at: u64,
    pub look: Look,
    /// the earlier states, the newest first
    pub history: Vec<Version>,
}

impl Default for SavedView {
    fn default() -> Self {
        SavedView { version: VERSION, name: String::new(), at: 0, look: Look::default(), history: vec![] }
    }
}

impl SavedView {
    /// The file as it is trusted after it was read (LINK-046): the names cleaned, the layouts and filters inside their ranges, the history cut.
    fn checked(mut self) -> SavedView {
        self.name = clean_name(&self.name);
        self.look = std::mem::take(&mut self.look).checked();
        self.history.truncate(HISTORY_MAX);
        for v in &mut self.history {
            v.name = clean_name(&v.name);
            v.look = std::mem::take(&mut v.look).checked();
        }
        self
    }

    /// Written by a newer Shale: used as far as it is understood and never written over (LINK-046).
    fn newer(&self) -> bool {
        self.version > VERSION
    }
}

/// The file after a save of `name` and `look` at `unix`: the state it had goes to the front of the history, which keeps [`HISTORY_MAX`]
/// versions. None when nothing differs from `last` (LINK-072).
pub fn next_file(last: Option<&SavedView>, name: &str, look: &Look, unix: u64) -> Option<SavedView> {
    let mut file = match last {
        Some(l) if l.name == name && l.look == *look => return None,
        Some(l) => {
            let mut f = l.clone();
            f.history.insert(0, Version { at: l.at, name: l.name.clone(), look: l.look.clone() });
            f.history.truncate(HISTORY_MAX);
            f
        }
        None => SavedView::default(),
    };
    file.version = VERSION;
    file.name = name.to_string();
    file.look = look.clone();
    file.at = unix;
    Some(file)
}

/// What a save of a view did (LINK-072): whether a file was written, and the other versions of it that were kept beside it as a copy (full paths) because the file
/// held something this view had not read or written (#1433).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub wrote: bool,
    pub kept: Vec<PathBuf>,
}

/// When a view is written (LINK-072): a change marks it, the write comes [`SAVE_AFTER`] the first change that is not written yet. It
/// holds the file as it was last read or written, for the comparison and for the history the menus list, and the **bytes** of it
/// (`known`): the file is replaced only if it still holds them (LINK-046, #1433). A file that was skipped when it was read has none, so
/// what is there at the first write counts as another version. Nothing here works anything out while no change is marked.
#[derive(Debug, Default)]
pub struct Autosave {
    last: Option<SavedView>,
    /// the bytes of the file as they were read or written last; none when it was not read (not there, or skipped)
    known: Option<Vec<u8>>,
    dirty: Option<Instant>,
    /// the file is from a newer Shale: never written (LINK-046)
    locked: bool,
}

impl Autosave {
    /// A view that was read from its file, which held `bytes`.
    pub fn loaded(file: SavedView, bytes: Vec<u8>) -> Autosave {
        Autosave { locked: file.newer(), last: Some(file), known: Some(bytes), dirty: None }
    }

    /// The view changed at `now`.
    pub fn changed(&mut self, now: Instant) {
        if !self.locked {
            self.dirty.get_or_insert(now);
        }
    }

    /// Whether a change waits to be written.
    pub fn pending(&self) -> bool {
        self.dirty.is_some()
    }

    /// When the change that waits is written.
    pub fn due(&self) -> Option<Instant> {
        self.dirty.map(|d| d + SAVE_AFTER)
    }

    pub fn is_due(&self, now: Instant) -> bool {
        self.due().is_some_and(|t| now >= t)
    }

    /// The bytes the file would get if the change that waits were written now: none when nothing waits, the file is locked, or nothing differs. For the last net
    /// that puts a view into the recovery folder when the file cannot be written (SYNC-146).
    pub fn pending_bytes(&self, name: &str, look: &Look, unix: u64) -> Option<Vec<u8>> {
        if self.dirty.is_none() || self.locked {
            return None;
        }
        next_file(self.last.as_ref(), name, look, unix).map(|f| crate::vault_state::to_bytes(&f))
    }

    /// The earlier versions of the file, the newest first.
    pub fn history(&self) -> &[Version] {
        self.last.as_ref().map_or(&[], |l| &l.history)
    }

    /// Write the view when it differs from the file: what is marked as changed is written now, however early. A failed write is not tried
    /// again by itself; the next change marks it again. The file is replaced only if it still holds what was read or written last
    /// ([`Store::write`]): another version is kept beside it first and named in the answer; a file of a newer Shale is not written, the view is locked
    /// and the answer is an error.
    pub fn save(&mut self, tree: &TreeGuard, store: &Store, id: &GraphId, name: &str, look: &Look, unix: u64) -> std::io::Result<Saved> {
        self.dirty = None;
        if self.locked {
            return Ok(Saved::default());
        }
        let Some(next) = next_file(self.last.as_ref(), name, look, unix) else { return Ok(Saved::default()) };
        let Some(done) = store.write(tree, id, &next, self.known.as_deref())? else {
            self.locked = true;
            return Err(std::io::Error::other("the file was changed elsewhere by a newer version of Shale, so it is left as it is and this change is not saved"));
        };
        self.last = Some(next);
        self.known = Some(done.bytes);
        Ok(Saved { wrote: true, kept: done.kept })
    }
}

/// What [`Store::write`] did: the bytes that the file holds now, and the other versions of it that were kept beside it (full paths).
#[derive(Debug, PartialEq, Eq)]
pub struct Wrote {
    pub bytes: Vec<u8>,
    pub kept: Vec<PathBuf>,
}

/// The file at `abs` as bytes: none when it is not there; an error, said in words, for a link, a folder, a file that is too big or one that cannot be read.
fn look_at(abs: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let meta = match std::fs::symlink_metadata(abs) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if !meta.is_file() {
        return Err(std::io::Error::other(format!("{} is not a regular file (a link or a folder), so it is left as it is", abs.display())));
    }
    match crate::fsutil::read_small(abs, FILE_MAX) {
        Some(bytes) => Ok(Some(bytes)),
        None => Err(std::io::Error::other(format!("{} cannot be read or is {FILE_MAX} bytes or more, so it is left as it is", abs.display()))),
    }
}

/// Keep `bytes`, the version of the file `abs` that this view has not seen, beside it as `<name>.json.conflict-<date>` (never over a file); the path of the copy.
fn keep_copy(abs: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    loop {
        let copy = crate::vault_state::aside_name(abs, "conflict");
        match crate::fsutil::create_new(&copy, bytes) {
            Ok(()) => return Ok(copy),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(std::io::Error::new(e.kind(), format!("the other version of {} could not be kept ({e}), so nothing was written", abs.display()))),
        }
    }
}

/// A view in a list: the live views of the sync menu and the saved ones of the Open menu (`at`: when it was saved, unix seconds; 0 for a
/// live one).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: GraphId,
    pub name: String,
    pub at: u64,
}

/// The two lists the menus of a view show (LINK-071, LINK-045).
#[derive(Clone, Copy, Default)]
pub struct Roster<'a> {
    pub live: &'a [Entry],
    pub saved: &'a [Entry],
}

/// The files of the views of one vault, `.shale/graphs/<id>.json`. Reading is always allowed; writing only when `write` is on (the
/// window persists, not a screenshot or a test run).
#[derive(Clone, Debug)]
pub struct Store {
    pub root: PathBuf,
    pub write: bool,
}

impl Store {
    fn dir(&self) -> PathBuf {
        self.root.join(".shale").join("graphs")
    }

    pub fn path(&self, id: &GraphId) -> PathBuf {
        self.dir().join(format!("{}.json", id.as_str()))
    }

    /// Whether something (a file, a link, a folder) is there at the place of the file of `id`.
    pub fn exists(&self, id: &GraphId) -> bool {
        std::fs::symlink_metadata(self.path(id)).is_ok()
    }

    /// The file of `id`; none when it is not there, or when it is skipped with a log line: a link or a folder, too big, not valid (LINK-046).
    pub fn load(&self, id: &GraphId) -> Option<SavedView> {
        self.load_raw(id).map(|(file, _)| file)
    }

    /// [`load`](Self::load) with the bytes the file was read from, for [`Autosave::loaded`] (#1433).
    pub fn load_raw(&self, id: &GraphId) -> Option<(SavedView, Vec<u8>)> {
        let path = self.path(id);
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(e) => {
                tracing::warn!("the graph view {} could not be read: {e}", path.display());
                return None;
            }
        };
        if !meta.is_file() {
            tracing::warn!("the graph view {} is skipped: it is not a regular file", path.display());
            return None;
        }
        let Some(bytes) = crate::fsutil::read_small(&path, FILE_MAX) else {
            tracing::warn!("the graph view {} is skipped: it cannot be read or it is {FILE_MAX} bytes or more", path.display());
            return None;
        };
        match serde_json::from_slice::<SavedView>(&bytes) {
            Ok(file) => Some((file.checked(), bytes)),
            Err(e) => {
                tracing::warn!("the graph view {} is skipped: {e}", path.display());
                None
            }
        }
    }

    /// Write the file of `id` (#1433): never through a link and never out of the vault (SEC-056), and only over what the view has seen. `known` is the file as the view
    /// read or wrote it last (none: it was not read). The file is looked at, at most `NOTE_TRIES` times in all:
    /// - not there: it is made (also when it was there before: deleted, made anew);
    /// - it holds `known` (or already exactly what is to be written): it is replaced, only if it still holds them (`vault::write_file_bytes`);
    /// - another version of a newer Shale: nothing is written, the answer is `None`;
    /// - another version (a sync, another program, a file that was skipped when it was read): it is first kept beside as `<name>.json.conflict-<date>` (`create_new`), then
    ///   replaced only if it still holds exactly the copied bytes; when it changed again meanwhile the file is looked at again, and the earlier copy stays and is named too.
    ///
    /// No copy, no write. A link, a folder, a file that is too big or cannot be read is an error and nothing is written. Nothing is written while writing is off.
    pub fn write(&self, tree: &TreeGuard, id: &GraphId, file: &SavedView, known: Option<&[u8]>) -> std::io::Result<Option<Wrote>> {
        let bytes = crate::vault_state::to_bytes(file);
        if !self.write {
            return Ok(Some(Wrote { bytes, kept: vec![] }));
        }
        tree.covers(&self.root)?;
        let dir = self.dir();
        crate::fsutil::ensure_no_links(&self.root, &dir)?;
        crate::fsutil::make_dirs_in(&self.root, &dir)?;
        let (abs, rel) = (self.path(id), Path::new(".shale").join("graphs").join(format!("{}.json", id.as_str())));
        let mut kept: Vec<PathBuf> = Vec::new();
        for _ in 0..crate::vault::NOTE_TRIES {
            let now = look_at(&abs)?;
            let read = match &now {
                None => None,
                Some(b) if known == Some(b.as_slice()) || *b == bytes => Some(b.as_slice()),
                Some(b) if serde_json::from_slice::<SavedView>(b).is_ok_and(|f| f.newer()) => return Ok(None),
                Some(b) => {
                    kept.push(keep_copy(&abs, b)?);
                    Some(b.as_slice())
                }
            };
            if read == Some(bytes.as_slice()) {
                return Ok(Some(Wrote { bytes, kept }));
            }
            match crate::vault::write_file_bytes(tree, &self.root, &rel, read, &bytes) {
                Ok(crate::vault::BytesWrite::Written) => return Ok(Some(Wrote { bytes, kept })),
                Ok(crate::vault::BytesWrite::Changed { copy }) => kept.extend(copy.map(|c| self.root.join(c))),
                // deleted meanwhile: the next look finds none and makes it anew, as before
                Err(e) if read.is_some() && e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::other(format!("{} was changed by another program again and again, so this change is not saved", abs.display())))
    }

    /// Delete the file of `id`; whether there was one (LINK-045). A link is removed as a link, never followed.
    pub fn forget(&self, id: &GraphId) -> std::io::Result<bool> {
        if !self.write {
            return Ok(false);
        }
        let path = self.path(id);
        crate::fsutil::ensure_no_links(&self.root, &path)?;
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// The saved views, the newest save first, at most [`LIST_MAX`]; the files that are skipped (LINK-046) are not in it.
    pub fn list(&self) -> Vec<Entry> {
        let Ok(dir) = std::fs::read_dir(self.dir()) else { return vec![] };
        let mut out = vec![];
        for entry in dir.flatten().take(SCAN_MAX) {
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")).and_then(GraphId::parse) else { continue };
            if let Some(file) = self.load(&id) {
                out.push(Entry { name: shown(&file.name).to_string(), id, at: file.at });
            }
        }
        out.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.as_str().cmp(b.id.as_str())));
        out.truncate(LIST_MAX);
        out
    }
}

/// The old keys of the vault's settings as the look of the first view, and the keys reset (LINK-047). None when all were the default. The
/// four numbers of `graph_filter` stay in the settings (they are vault-wide); only its years, months, undated switch and focus move.
pub fn take_old(settings: &mut VaultSettings) -> Option<Look> {
    let own = own_part(&settings.graph_filter);
    if settings.graph_layout.is_empty() && own.is_default() && !settings.graph_follow {
        return None;
    }
    let layout = Layout::from_name(&std::mem::take(&mut settings.graph_layout));
    settings.graph_filter = with_numbers(GraphFilter::default(), &settings.graph_filter);
    Some(Look::new(layout, own.clamped(), std::mem::take(&mut settings.graph_follow)))
}

/// A view that is not in its file: its id, its title and the bytes the file would get.
pub type Unwritten = (GraphId, String, Vec<u8>);

/// The views of the window: the graph tab `main` and the graph of the side panel `side` are always there, every other view while a tab
/// shows it. Closing a tab drops the view from memory, never its file (LINK-070).
pub struct Graphs {
    pub global: GraphView,
    pub local: GraphView,
    /// the other views that are open
    pub more: Vec<GraphView>,
    /// the note that is open in the focused pane, whichever pane it is, the last one while a pane shows something else: what the
    /// graph tab follows (LINK-040)
    pub open: Option<PathBuf>,
    /// the views that are in memory, by name: what the sync menu lists (LINK-071)
    pub live: Vec<Entry>,
    /// the saved views of the vault: what the Open menu lists (LINK-045); read when the vault opens and when the menu does
    pub saved: Vec<Entry>,
    store: Option<Store>,
    /// The lock on the vault's files (SYNC-013), told by the window when the vault is opened: what writes a view holds it, tried once (SYNC-146). None: no lock is
    /// asked for (a test of the views on their own).
    tree: Option<crate::git::TreeLock>,
    /// The window found the lock busy when a write was due: the views stay due, but nothing asks for a frame at the due time (the lock wakes the window when
    /// it is let go, PERF-027), so there is no loop of repaints.
    waiting: bool,
}

impl Graphs {
    pub fn new() -> Self {
        let mut g = Self { global: GraphView::new(false), local: GraphView::new(true), more: vec![], open: None, live: vec![], saved: vec![], store: None, tree: None, waiting: false };
        g.refresh_live();
        g
    }

    /// The graphs of the vault at `root`: the files of `main` and `side` are read, and the old keys of the settings become the first view
    /// when it has no file (LINK-047). Returns whether the settings changed (they are to be saved) and what could not be written.
    pub fn open_vault(&mut self, root: &Path, write: bool, settings: &mut VaultSettings) -> (bool, Vec<String>) {
        let store = Store { root: root.to_path_buf(), write };
        let had_file = store.exists(&GraphId::main());
        // the first view is written from the old keys of the settings under the lock, tried once: while another job has it the look is worked out from a copy of the
        // settings and set in the view at once, marked as changed (the tick writes it when the lock is free), and the keys stay in the settings, taken at the next
        // opening, when the file is there (SYNC-146)
        let held = if had_file { None } else { Some(self.tree.clone().unwrap_or_else(|| crate::git::TreeLock::for_vault(&store.root)).try_hold()) };
        let busy = matches!(held, Some(None));
        let old = if busy { take_old(&mut settings.clone()) } else { take_old(settings) };
        for v in [&mut self.global, &mut self.local] {
            if let Some((file, bytes)) = store.load_raw(&v.id) {
                v.apply_file(file, bytes);
            }
        }
        let mut problems = vec![];
        if let Some(look) = old.as_ref().filter(|_| !had_file) {
            self.global.set_look(look);
            if let Some(tree) = held.as_ref().and_then(Option::as_ref) {
                match self.global.write(tree, &store, crate::scheduler::now(), crate::scheduler::unix_now(), true) {
                    Ok((_, said)) => problems.extend(said),
                    Err(e) => problems.push(e),
                }
            } else {
                self.global.save.changed(crate::scheduler::now());
            }
        }
        self.saved = store.list();
        self.store = Some(store);
        self.refresh_live();
        (old.is_some() && !busy, problems)
    }

    pub fn view(&self, id: &GraphId) -> Option<&GraphView> {
        if *id == self.global.id {
            Some(&self.global)
        } else if *id == self.local.id {
            Some(&self.local)
        } else {
            self.more.iter().find(|v| v.id == *id)
        }
    }

    pub fn view_mut(&mut self, id: &GraphId) -> Option<&mut GraphView> {
        if *id == self.global.id {
            Some(&mut self.global)
        } else if *id == self.local.id {
            Some(&mut self.local)
        } else {
            self.more.iter_mut().find(|v| v.id == *id)
        }
    }

    /// A view with the lists its menus show; one borrow, so the window can draw the view and read the lists at once.
    pub fn split(&mut self, id: &GraphId) -> Option<(&mut GraphView, Roster<'_>)> {
        let Graphs { global, local, more, live, saved, .. } = self;
        let view = if *id == global.id {
            global
        } else if *id == local.id {
            local
        } else {
            more.iter_mut().find(|v| v.id == *id)?
        };
        Some((view, Roster { live, saved }))
    }

    /// The view the pointer was over in the last frame it was drawn, which Back and Forward then belong to (LINK-055). Every mark is
    /// cleared, so a view that is not drawn any more is not found; the id is cloned only when `wanted`.
    pub fn take_hot(&mut self, wanted: bool) -> Option<GraphId> {
        let mut found = None;
        for v in [&mut self.global, &mut self.local].into_iter().chain(self.more.iter_mut()) {
            if std::mem::take(&mut v.hot) && wanted && found.is_none() {
                found = Some(v.id.clone());
            }
        }
        found
    }

    /// The graph of the side panel with the lists its menu shows.
    pub fn split_local(&mut self) -> (&mut GraphView, Roster<'_>) {
        let Graphs { local, live, saved, .. } = self;
        (local, Roster { live, saved })
    }

    /// Make sure the view `id` is in memory: read from its file, or new (LINK-070).
    pub fn ensure(&mut self, id: &GraphId) {
        if self.view(id).is_some() {
            return;
        }
        let mut view = GraphView::with_id(id.clone(), false);
        match self.store.as_ref().and_then(|s| s.load_raw(id)) {
            Some((file, bytes)) => view.apply_file(file, bytes),
            None => view.name = self.free_name(),
        }
        self.more.push(view);
        self.refresh_live();
    }

    /// A new view with a new id and a new name, saved at its first write (LINK-070).
    pub fn create(&mut self) -> GraphId {
        let id = GraphId::fresh(|c| self.view(c).is_some() || self.store.as_ref().is_some_and(|s| s.exists(c)));
        let mut view = GraphView::with_id(id.clone(), false);
        view.name = self.free_name();
        view.save.changed(crate::scheduler::now());
        self.more.push(view);
        self.refresh_live();
        id
    }

    /// “Graph 2”, “Graph 3” …: the first that no view in memory has.
    fn free_name(&self) -> String {
        (2..).map(|n| format!("Graph {n}")).find(|name| !self.live.iter().any(|e| e.name == *name)).unwrap_or_default()
    }

    /// The views in memory by name, made again (after a rename, a new or a closed view).
    pub fn refresh_live(&mut self) {
        self.live = [&self.global, &self.local].into_iter().chain(self.more.iter()).map(|v| Entry { id: v.id.clone(), name: shown(&v.name).to_string(), at: 0 }).collect();
    }

    /// The saved views read again from the vault (LINK-045).
    pub fn refresh_saved(&mut self) {
        if let Some(store) = &self.store {
            self.saved = store.list();
        }
    }

    /// The name of the view `id` was edited: it is cleaned, saved later, and the lists change (LINK-070).
    pub fn renamed(&mut self, id: &GraphId) {
        if let Some(v) = self.view_mut(id) {
            v.name = clean_name(&v.name);
            v.save.changed(crate::scheduler::now());
        }
        self.refresh_live();
    }

    /// The tab of the view `id` was the last one that shows it: it is written when it has a change that waits, and dropped from memory.
    /// Its file stays (LINK-070). `main` and `side` stay in memory. What could not be written, and the other versions that were kept as a copy (#1433).
    pub fn close(&mut self, id: &GraphId) -> Vec<String> {
        let Some(at) = self.more.iter().position(|v| v.id == *id) else { return vec![] };
        // a change that waits is written under the lock, tried once: while another job has it the view stays in memory and the tick of the window writes it later (SYNC-146)
        let held = if self.more[at].save.pending() { self.lock().map(|l| l.try_hold()) } else { None };
        if matches!(held, Some(None)) {
            return vec![];
        }
        let mut view = self.more.remove(at);
        let problems = held.flatten().and_then(|tree| self.store.as_ref().and_then(|s| view.flush(&tree, s))).into_iter().collect();
        self.refresh_live();
        problems
    }

    /// Pull: `into` takes the layout, the date of the rings and the filter of `from` (LINK-071, LINK-056); whether it changed.
    pub fn pull(&mut self, into: &GraphId, from: &GraphId) -> bool {
        if into == from {
            return false;
        }
        let Some(look) = self.view(from).map(GraphView::look) else { return false };
        let Some(view) = self.view_mut(into) else { return false };
        let layout = view.set_layout(look.layout());
        let dates = view.set_rings_by(look.dates());
        let filter = view.set_filter(look.filter);
        let forces = view.set_tag_forces(look.tag_forces);
        if filter {
            // the whole filter was replaced: the steps no longer lead anywhere (LINK-054)
            view.history.clear();
        }
        layout | dates | filter | forces
    }

    /// Push: `to` takes the layout and the filter of `from` (LINK-071); whether it changed.
    pub fn push(&mut self, from: &GraphId, to: &GraphId) -> bool {
        self.pull(to, from)
    }

    /// Put the version `index` of the history of the view `id` into it (LINK-045); whether it changed.
    pub fn restore(&mut self, id: &GraphId, index: usize) -> bool {
        let Some(view) = self.view_mut(id) else { return false };
        let Some(version) = view.save.history().get(index).cloned() else { return false };
        view.restore(&version)
    }

    /// Delete the saved file of `id` (LINK-045): a view that is open stays, and is saved again at its next change. What went wrong.
    pub fn forget(&mut self, id: &GraphId) -> Option<String> {
        // the file is removed under the lock, tried once: while another job has it the entry stays and the message says so (SYNC-146)
        let _held = match self.tree.as_ref().map(crate::git::TreeLock::try_hold) {
            Some(None) => return Some(crate::i18n::tr("graph-view-busy")),
            Some(held) => held,
            None => None,
        };
        let result = self.store.as_ref().map(|s| s.forget(id));
        self.saved.retain(|e| e.id != *id);
        if let Some(v) = self.view_mut(id) {
            v.save = Autosave::default();
        }
        match result {
            Some(Err(e)) => Some(crate::i18n::tr_args("graph-view-forget-failed", &[("why", &e.to_string())])),
            _ => None,
        }
    }

    /// Save the view `id` now, with its history (Ctrl+S, LINK-072); what is to be told: the problem when it could not be written, or that the other version of
    /// the file was kept as a copy (#1433; the view was saved then).
    pub fn save_now(&mut self, id: &GraphId) -> Option<String> {
        let store = self.store.clone()?;
        // under the lock, tried once: while another job has it nothing is written and the change stays marked (SYNC-146)
        let tree = match self.lock()?.try_hold() {
            Some(tree) => tree,
            None => return Some(crate::i18n::tr("graph-view-busy")),
        };
        let told = match self.view_mut(id)?.write(&tree, &store, crate::scheduler::now(), crate::scheduler::unix_now(), true) {
            Ok((_, said)) => said,
            Err(e) => Some(e),
        };
        self.refresh_saved();
        told
    }

    /// The step of a frame: the views whose time has come are written (LINK-072). Nothing is looked at but one comparison for each view
    /// while nothing was changed. The problems of the writes, and the other versions that were kept as a copy (#1433).
    pub fn tick(&mut self, tree: &TreeGuard, now: Instant, unix: u64) -> Vec<String> {
        let Graphs { global, local, more, store, .. } = self;
        let Some(store) = store.as_ref().filter(|s| s.write) else { return vec![] };
        let mut problems = vec![];
        let mut wrote = false;
        for v in [global, local].into_iter().chain(more.iter_mut()) {
            match v.write(tree, store, now, unix, false) {
                Ok((w, said)) => {
                    wrote |= w;
                    problems.extend(said);
                }
                Err(e) => problems.push(e),
            }
        }
        if wrote {
            self.refresh_saved();
        }
        problems
    }

    /// The lock the writes of the views take: the window's, else the one of the store's vault.
    fn lock(&self) -> Option<crate::git::TreeLock> {
        self.tree.clone().or_else(|| self.store.as_ref().map(|s| crate::git::TreeLock::for_vault(&s.root)))
    }

    /// The lock on the vault's files, which the writes of the views hold (SYNC-146).
    pub fn set_tree(&mut self, tree: crate::git::TreeLock) {
        self.tree = Some(tree);
    }

    /// Whether a write is due now, whatever the window found about the lock (what its frame asks before it takes the lock).
    pub fn is_due(&self, now: Instant) -> bool {
        self.store.as_ref().is_some_and(|s| s.write) && [&self.global, &self.local].into_iter().chain(self.more.iter()).any(|v| v.save.is_due(now))
    }

    /// The window tried the lock for a write that is due: `waiting` when it was busy. While it is, no frame is asked for at the due time.
    pub fn set_waiting(&mut self, waiting: bool) {
        self.waiting = waiting;
    }

    /// When the next write is due, for the scheduler (PERF-020); none while nothing waits or writing is off, and none while the lock was busy for a write that is
    /// due (the lock wakes the window).
    pub fn due(&self) -> Option<Instant> {
        self.store.as_ref().filter(|s| s.write)?;
        if self.waiting {
            return None;
        }
        [&self.global, &self.local].into_iter().chain(self.more.iter()).filter_map(|v| v.save.due()).min()
    }

    /// Whether a view has a change that waits and writing is on, whatever `waiting` says (the vault is not left while the lock is held by another job, and
    /// a change is never dropped without a word, SYNC-146).
    pub fn has_unsaved(&self) -> bool {
        self.store.as_ref().is_some_and(|s| s.write) && [&self.global, &self.local].into_iter().chain(self.more.iter()).any(|v| v.save.pending())
    }

    /// The views with a change that waits: the id, the title and the bytes of the file they would be written as.
    pub fn unsaved_files(&self, unix: u64) -> Vec<Unwritten> {
        if !self.store.as_ref().is_some_and(|s| s.write) {
            return vec![];
        }
        [&self.global, &self.local].into_iter().chain(self.more.iter()).filter_map(|v| v.save.pending_bytes(&v.name, &v.look(), unix).map(|b| (v.id.clone(), v.title().to_string(), b))).collect()
    }

    /// Write every view that has a change that waits (the vault closes or the program ends, LINK-072). First: the problems, and the other versions that were kept
    /// as a copy (#1433). Second: the views whose write failed, as [`Graphs::unsaved_files`] gives them; a failed write is not marked any more, so this is the
    /// last that knows of the change (#1550).
    pub fn flush_all(&mut self, tree: &TreeGuard) -> (Vec<String>, Vec<Unwritten>) {
        let (mut told, mut failed) = (vec![], vec![]);
        let Graphs { global, local, more, store, .. } = self;
        let Some(store) = store.as_ref() else { return (told, failed) };
        let unix = crate::scheduler::unix_now();
        for v in [global, local].into_iter().chain(more.iter_mut()) {
            if !v.save.pending() {
                continue;
            }
            let bytes = v.save.pending_bytes(&v.name, &v.look(), unix);
            match v.write(tree, store, Instant::now(), unix, true) {
                Ok((_, said)) => told.extend(said),
                Err(e) => {
                    told.push(e);
                    failed.extend(bytes.map(|b| (v.id.clone(), v.title().to_string(), b)));
                }
            }
        }
        (told, failed)
    }
}

impl Default for Graphs {
    fn default() -> Self {
        Graphs::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store(tag: &str) -> (Store, test_dir::TestDir) {
        let dir = test_dir::TestDir::new(&format!("graph-views-{tag}"));
        (Store { root: dir.to_path_buf(), write: true }, dir)
    }

    fn rings() -> Look {
        Look::new(Layout::Rings, GraphFilter { years_off: vec![2020], ..Default::default() }, true)
    }

    // spec: LINK-070
    #[test]
    fn link_070_ids_are_short_and_safe_as_file_names_and_never_taken_twice() {
        for ok in ["main", "side", "g0123abcd", "gffffffff"] {
            assert_eq!(GraphId::parse(ok).unwrap().as_str(), ok);
        }
        for bad in ["", "con", "nul", "G0123abcd", "g0123abc", "g0123abcde", "g0123abcg", "../main", "main.json", "main ", "a/b", "g0123ABCD"] {
            assert!(GraphId::parse(bad).is_none(), "{bad}");
        }
        let mut seen = vec![GraphId::main(), GraphId::side()];
        for _ in 0..50 {
            let id = GraphId::fresh(|c| seen.contains(c));
            assert!(GraphId::parse(id.as_str()).is_some(), "a made id is an id: {id:?}");
            assert!(!seen.contains(&id));
            seen.push(id);
        }
        let only = GraphId::parse("g00000001").unwrap();
        let next = GraphId::fresh(|c| *c == only);
        assert_ne!(next, only, "an id that is taken is not made again");
        assert!(GraphId::main().is_main() && !GraphId::side().is_main());
    }

    // spec: LINK-070
    #[test]
    fn link_070_a_name_is_cut_and_has_no_control_characters() {
        assert_eq!(clean_name("Year\u{0}\n rings\u{7f}"), "Year rings");
        assert_eq!(clean_name(&"é".repeat(100)).chars().count(), NAME_MAX);
        assert_eq!(shown("  "), "Graph");
        assert_eq!(shown(""), "Graph");
        assert_eq!(shown("Mine"), "Mine");
    }

    // spec: LINK-072
    #[test]
    fn link_072_a_change_is_written_two_seconds_after_the_first_one_and_not_before() {
        let t0 = Instant::now();
        let mut a = Autosave::default();
        assert!(!a.pending() && a.due().is_none() && !a.is_due(t0 + Duration::from_secs(99)), "nothing changed, nothing is due");
        a.changed(t0);
        a.changed(t0 + Duration::from_millis(1500));
        assert!(a.pending());
        assert_eq!(a.due(), Some(t0 + SAVE_AFTER), "the first change counts, a later one does not move it");
        assert!(!a.is_due(t0 + Duration::from_millis(1999)));
        assert!(a.is_due(t0 + SAVE_AFTER));
        let (s, _dir) = store("autosave");
        let id = GraphId::main();
        assert!(a.save(crate::git::TreeGuard::shared_test(), &s, &id, "Graph", &rings(), 100).unwrap().wrote);
        assert!(!a.pending(), "written: nothing waits");
        let mut locked = Autosave::loaded(SavedView { version: VERSION + 1, ..Default::default() }, Vec::new());
        locked.changed(t0);
        assert!(!locked.pending(), "a file of a newer Shale is not marked");
    }

    // spec: LINK-072
    #[test]
    fn link_072_the_history_keeps_the_last_twenty_versions_newest_first() {
        let mut last: Option<SavedView> = None;
        for n in 0..25u64 {
            let name = format!("v{n}");
            last = next_file(last.as_ref(), &name, &Look::default(), 1000 + n);
            assert!(last.is_some());
        }
        let file = last.unwrap();
        assert_eq!(file.name, "v24");
        assert_eq!(file.at, 1024);
        assert_eq!(file.history.len(), HISTORY_MAX);
        assert_eq!((file.history[0].name.as_str(), file.history[0].at), ("v23", 1023), "the newest first, with the time it was replaced");
        assert_eq!(file.history[HISTORY_MAX - 1].name, "v4", "the oldest ones are gone");
    }

    // spec: LINK-072
    #[test]
    fn link_072_a_save_of_the_same_state_writes_nothing() {
        let first = next_file(None, "Graph", &rings(), 5).unwrap();
        assert!(first.history.is_empty(), "the first file has no history");
        assert_eq!(next_file(Some(&first), "Graph", &rings(), 9), None);
        let other = next_file(Some(&first), "Graph", &Look::default(), 9).unwrap();
        assert_eq!(other.history, vec![Version { at: 5, name: "Graph".into(), look: rings() }]);
    }

    // spec: LINK-072
    #[test]
    fn link_072_the_file_is_named_by_the_id_and_comes_back_as_it_was_saved() {
        let (s, dir) = store("roundtrip");
        let id = GraphId::parse("g0123abcd").unwrap();
        let mut a = Autosave::default();
        a.changed(Instant::now());
        assert!(a.save(crate::git::TreeGuard::shared_test(), &s, &id, "Mine, with / and : and .. in it", &rings(), 77).unwrap().wrote);
        assert_eq!(s.path(&id), dir.join(".shale").join("graphs").join("g0123abcd.json"), "the id, never the name, is the file name");
        let (back, bytes) = s.load_raw(&id).unwrap();
        assert_eq!((back.name.as_str(), back.at, back.look.clone()), ("Mine, with / and : and .. in it", 77, rings()));
        let mut a = Autosave::loaded(back, bytes);
        a.changed(Instant::now());
        assert!(a.save(crate::git::TreeGuard::shared_test(), &s, &id, "Mine", &rings(), 99).unwrap().wrote);
        assert_eq!(s.load(&id).unwrap().history.len(), 1, "the history is in the file of the view");
        let off = Store { write: false, ..s.clone() };
        off.write(crate::git::TreeGuard::shared_test(), &GraphId::side(), &SavedView::default(), None).unwrap();
        assert!(!off.exists(&GraphId::side()), "nothing is written while writing is off");
    }

    // spec: LINK-045
    #[test]
    fn link_045_the_list_of_saved_views_is_by_the_newest_save_and_cut_at_two_hundred() {
        let (s, dir) = store("list");
        for (id, name, at) in [("g00000001", "Old", 10), ("g00000002", "New", 30), ("main", "", 20)] {
            s.write(crate::git::TreeGuard::shared_test(), &GraphId::parse(id).unwrap(), &SavedView { name: name.into(), at, ..Default::default() }, None).unwrap();
        }
        let list = s.list();
        assert_eq!(list.iter().map(|e| (e.id.as_str(), e.name.as_str())).collect::<Vec<_>>(), [("g00000002", "New"), ("main", "Graph"), ("g00000001", "Old")]);
        for n in 0..LIST_MAX + 10 {
            std::fs::write(dir.join(".shale").join("graphs").join(format!("g{n:08x}.json")), format!("{{\"name\": \"n{n}\", \"at\": {n}}}")).unwrap();
        }
        assert_eq!(s.list().len(), LIST_MAX);
    }

    // spec: LINK-045
    #[test]
    fn link_045_forgetting_a_view_deletes_its_file_and_nothing_else() {
        let (s, dir) = store("forget");
        let (a, b) = (GraphId::parse("g00000001").unwrap(), GraphId::parse("g00000002").unwrap());
        s.write(crate::git::TreeGuard::shared_test(), &a, &SavedView::default(), None).unwrap();
        s.write(crate::git::TreeGuard::shared_test(), &b, &SavedView::default(), None).unwrap();
        std::fs::write(dir.join("note.md"), "x").unwrap();
        assert!(s.forget(&a).unwrap());
        assert!(!s.forget(&a).unwrap(), "no file, nothing deleted");
        assert!(!s.exists(&a) && s.exists(&b) && dir.join("note.md").exists());
    }

    // spec: LINK-046
    #[test]
    fn link_046_a_bad_file_a_big_file_a_link_and_a_file_with_a_bad_name_are_skipped() {
        let (s, dir) = store("untrusted");
        let folder = dir.join(".shale").join("graphs");
        std::fs::create_dir_all(&folder).unwrap();
        let bad = GraphId::parse("g00000001").unwrap();
        std::fs::write(s.path(&bad), "{ not json").unwrap();
        assert!(s.load(&bad).is_none(), "bad JSON is skipped, no panic");
        std::fs::write(s.path(&bad), "[1, 2]").unwrap();
        assert!(s.load(&bad).is_none(), "not an object");
        std::fs::write(s.path(&bad), "{\"look\": {\"follow\": \"yes\"}}").unwrap();
        assert!(s.load(&bad).is_none(), "a wrong type");
        let big = GraphId::parse("g00000002").unwrap();
        std::fs::write(s.path(&big), format!("{{\"name\": \"{}\"}}", "x".repeat(FILE_MAX))).unwrap();
        assert!(s.load(&big).is_none(), "too big");
        let folder_id = GraphId::parse("g00000003").unwrap();
        std::fs::create_dir_all(s.path(&folder_id)).unwrap();
        assert!(s.load(&folder_id).is_none(), "not a regular file");
        std::fs::write(folder.join("con.json"), "{}").unwrap();
        std::fs::write(folder.join("..json"), "{}").unwrap();
        std::fs::write(folder.join("g1.json"), "{}").unwrap();
        s.write(crate::git::TreeGuard::shared_test(), &GraphId::main(), &SavedView { name: "Fine".into(), ..Default::default() }, None).unwrap();
        assert_eq!(s.list().iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["main"], "the files the id rule does not allow are not even opened");
        #[cfg(unix)]
        {
            let target = dir.join("outside.json");
            std::fs::write(&target, "{\"name\": \"outside\"}").unwrap();
            let linked = GraphId::parse("g00000004").unwrap();
            std::os::unix::fs::symlink(&target, s.path(&linked)).unwrap();
            assert!(s.load(&linked).is_none(), "a link is not followed");
            assert!(s.write(crate::git::TreeGuard::shared_test(), &linked, &SavedView::default(), None).is_err() || std::fs::read_to_string(&target).unwrap().contains("outside"), "and never written through");
        }
    }

    // spec: LINK-046
    #[test]
    fn link_046_a_file_is_cleaned_when_it_is_read() {
        let (s, _dir) = store("clean");
        let id = GraphId::main();
        let history: Vec<String> = (0..30).map(|n| format!("{{\"at\": {n}, \"name\": \"h{n}\"}}")).collect();
        let text = format!(
            "{{\"name\": \"{}\\u0000\\n\", \"look\": {{\"layout\": \"spiral\", \"filter\": {{\"limit_over\": 99999, \"years_off\": [2023, 2021, 2021], \"months_off\": [13]}}}}, \"history\": [{}], \"future\": 1}}",
            "n".repeat(500),
            history.join(",")
        );
        std::fs::create_dir_all(s.path(&id).parent().unwrap()).unwrap();
        std::fs::write(s.path(&id), text).unwrap();
        let f = s.load(&id).unwrap();
        assert_eq!(f.name.chars().count(), NAME_MAX);
        assert_eq!(f.look.layout(), Layout::Force, "a layout this version does not know is the default");
        assert_eq!(
            (f.look.filter.limit_over, f.look.filter.years_off.clone(), f.look.filter.months_off.clone()),
            (GraphFilter::default().limit_over, vec![2021, 2023], vec![]),
            "the four numbers are the vault's, so a file's are the defaults (LINK-070)"
        );
        assert_eq!(f.history.len(), HISTORY_MAX);
    }

    // spec: LINK-046
    #[test]
    fn link_046_a_newer_file_is_read_and_not_written_over() {
        let (s, _dir) = store("newer");
        let id = GraphId::main();
        std::fs::create_dir_all(s.path(&id).parent().unwrap()).unwrap();
        let text = "{\"version\": 7, \"name\": \"From the future\", \"look\": {\"follow\": true}}";
        std::fs::write(s.path(&id), text).unwrap();
        let (file, bytes) = s.load_raw(&id).unwrap();
        assert_eq!((file.name.as_str(), file.look.follow), ("From the future", true), "read as far as it is understood");
        let mut a = Autosave::loaded(file, bytes);
        a.changed(Instant::now());
        assert!(!a.pending());
        assert!(!a.save(crate::git::TreeGuard::shared_test(), &s, &id, "Mine", &Look::default(), 1).unwrap().wrote);
        assert_eq!(std::fs::read_to_string(s.path(&id)).unwrap(), text, "the file is as it was");
    }

    // spec: LINK-047
    #[test]
    fn link_047_the_old_settings_become_the_first_view_and_are_no_longer_written() {
        let (s, dir) = store("migrate");
        let mut settings = VaultSettings { graph_layout: "rings".into(), graph_filter: GraphFilter { years_off: vec![2022], top: 7, ..Default::default() }, graph_follow: true, ..Default::default() };
        let mut g = Graphs::new();
        let (migrated, problems) = g.open_vault(&dir, true, &mut settings);
        assert!(migrated && problems.is_empty(), "{problems:?}");
        assert_eq!((g.global.layout, g.global.filter.years_off.clone(), g.global.follow), (Layout::Rings, vec![2022], true), "the graph tab has them");
        assert_eq!(g.local.layout, Layout::Force, "the side panel starts with the defaults");
        assert!(settings.graph_layout.is_empty() && settings.graph_filter.years_off.is_empty() && !settings.graph_follow, "reset in the settings");
        assert_eq!(settings.graph_filter.top, 7, "the vault-wide numbers stay in the settings");
        let text = String::from_utf8(crate::vault_state::to_bytes(&settings)).unwrap();
        assert!(!text.contains("graph_layout") && !text.contains("years_off") && !text.contains("graph_follow"), "no longer written: {text}");
        assert_eq!(s.load(&GraphId::main()).unwrap().look, Look::new(Layout::Rings, GraphFilter { years_off: vec![2022], ..Default::default() }, true), "and saved at once");
        // a second start finds the file and the default keys: nothing to migrate, the file's state is the view's
        let mut again = Graphs::new();
        let (migrated, _) = again.open_vault(&dir, true, &mut settings);
        assert!(!migrated);
        assert_eq!((again.global.layout, again.global.follow), (Layout::Rings, true));
        assert!(!again.global.save.pending(), "what was read is not a change");
    }

    // spec: LINK-047
    #[test]
    fn link_047_an_existing_main_view_wins_over_the_old_settings() {
        let (s, dir) = store("migrate-wins");
        s.write(
            crate::git::TreeGuard::shared_test(),
            &GraphId::main(),
            &SavedView { name: "Mine".into(), look: Look::new(Layout::Force, GraphFilter { years_off: vec![2020], ..Default::default() }, false), at: 3, ..Default::default() },
            None,
        )
        .unwrap();
        let mut settings = VaultSettings { graph_layout: "rings".into(), ..Default::default() };
        let mut g = Graphs::new();
        let (migrated, _) = g.open_vault(&dir, true, &mut settings);
        assert!(migrated, "the keys are dropped, so the settings are saved again");
        assert!(settings.graph_layout.is_empty());
        assert_eq!((g.global.layout, g.global.filter.years_off.clone(), g.global.name.as_str()), (Layout::Force, vec![2020], "Mine"), "the file wins");
        let mut none = VaultSettings::default();
        assert!(!Graphs::new().open_vault(&dir, true, &mut none).0, "nothing in the settings: nothing to save");
    }

    // spec: SYNC-146, LINK-047
    #[test]
    fn sync_146_the_old_look_is_shown_at_once_while_another_job_has_the_lock_and_is_written_by_the_tick_and_the_keys_go_at_the_next_opening() {
        let (s, dir) = store("busy-migrate");
        let mut settings = VaultSettings { graph_layout: "rings".into(), ..Default::default() };
        let tree = crate::git::TreeLock::for_vault(&dir);
        let other = tree.try_hold().unwrap();
        let mut g = Graphs::new();
        g.set_tree(tree.clone());
        // the break: take the keys out of the settings (`take_old(settings)`) when the lock is busy, or leave out the `save.changed` of the view
        let (migrated, problems) = g.open_vault(&dir, true, &mut settings);
        assert!((migrated, problems.is_empty()) == (false, true) && settings.graph_layout == "rings", "the keys stay in the settings");
        assert_eq!(g.global.layout, Layout::Rings, "the look is in the view at once");
        assert!(g.has_unsaved() && !s.exists(&GraphId::main()), "marked as changed, and nothing was written");
        drop(other);
        assert!(g.tick(crate::git::TreeGuard::shared_test(), Instant::now() + SAVE_AFTER * 2, 10).is_empty());
        assert_eq!(s.load(&GraphId::main()).unwrap().look.layout(), Layout::Rings, "written by the tick, when the lock is free");
        let mut again = Graphs::new();
        again.set_tree(tree);
        let (migrated, _) = again.open_vault(&dir, true, &mut settings);
        assert!(migrated && settings.graph_layout.is_empty(), "the next opening clears the keys");
        assert_eq!(again.global.layout, Layout::Rings);
    }

    // spec: SYNC-146, LINK-045, LINK-072
    #[test]
    fn sync_146_the_save_and_the_delete_of_a_view_say_so_while_another_job_has_the_lock_and_change_nothing() {
        let (s, dir) = store("busy-save-forget");
        let mut settings = VaultSettings::default();
        let tree = crate::git::TreeLock::for_vault(&dir);
        let mut g = Graphs::new();
        g.set_tree(tree.clone());
        g.open_vault(&dir, true, &mut settings);
        let main = GraphId::main();
        g.view_mut(&main).unwrap().set_layout(Layout::Rings);
        g.view_mut(&main).unwrap().save.changed(Instant::now());
        let other = tree.try_hold().unwrap();
        // the break: write in `save_now` and `forget` without the lock
        let said = g.save_now(&main);
        assert!(said.is_some_and(|m| m.contains("in use")), "the person is told");
        assert!(!s.exists(&main) && g.view(&main).unwrap().save.pending(), "nothing was written and the change is still marked");
        drop(other);
        assert_eq!(g.save_now(&main), None);
        assert!(s.exists(&main));
        let other = tree.try_hold().unwrap();
        assert!(g.forget(&main).is_some_and(|m| m.contains("in use")));
        assert!(s.exists(&main) && g.saved.iter().any(|e| e.id == main), "the file and its entry stay");
        drop(other);
        assert_eq!(g.forget(&main), None);
        assert!(!s.exists(&main));
    }

    // spec: SYNC-146
    #[test]
    fn sync_146_closing_a_tab_with_a_change_that_waits_keeps_the_view_in_memory_while_another_job_has_the_lock() {
        let (_s, dir) = store("busy-close");
        let mut settings = VaultSettings::default();
        let tree = crate::git::TreeLock::for_vault(&dir);
        let mut g = Graphs::new();
        g.set_tree(tree.clone());
        g.open_vault(&dir, true, &mut settings);
        let id = g.create();
        let other = tree.try_hold().unwrap();
        // the break: in `close` leave out the `return vec![]` for a busy lock (the view is then written without the lock and dropped)
        assert!(g.close(&id).is_empty());
        assert!(g.view(&id).is_some(), "the view stays, and the tick of the window writes it when the lock is free");
        drop(other);
        assert!(g.close(&id).is_empty() && g.view(&id).is_none(), "now it is written and dropped");
    }

    // ----- the file is replaced only over what the view has seen (LINK-046, DATA-032, #1433) -----

    /// A view `main` that was written once and read again, as the window does it: the autosave of it, and the file's path.
    fn loaded_main(s: &Store) -> (Autosave, PathBuf) {
        let id = GraphId::main();
        let mut first = Autosave::default();
        first.changed(Instant::now());
        assert!(first.save(crate::git::TreeGuard::shared_test(), s, &id, "Graph", &rings(), 5).unwrap().wrote);
        let (file, bytes) = s.load_raw(&id).unwrap();
        (Autosave::loaded(file, bytes), s.path(&id))
    }

    /// The text of a file of a view that another program saved.
    fn theirs(name: &str) -> String {
        String::from_utf8(crate::vault_state::to_bytes(&SavedView { name: name.into(), at: 9, ..Default::default() })).unwrap()
    }

    /// The conflict copies beside the files of the views in `dir`, by text.
    fn copies(dir: &Path) -> Vec<String> {
        let mut texts: Vec<String> =
            std::fs::read_dir(dir.join(".shale").join("graphs")).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".json.conflict-")).map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
        texts.sort();
        texts
    }

    // spec: LINK-046, DATA-032
    #[test]
    fn data_032_a_file_that_was_changed_by_hand_since_it_was_read_is_kept_as_a_copy_and_the_view_is_saved() {
        let (s, dir) = store("hand");
        let id = GraphId::main();
        let (mut a, path) = loaded_main(&s);
        std::fs::write(&path, theirs("Theirs")).unwrap();
        a.changed(Instant::now());
        // the break: in `Store::write` let every version count as the known one (`Some(b) => Some(b.as_slice())` as the second arm, no `keep_copy`): no copy, theirs is gone
        let saved = a.save(crate::git::TreeGuard::shared_test(), &s, &id, "Mine", &rings(), 20).unwrap();
        assert!(saved.wrote && saved.kept.len() == 1, "{saved:?}");
        assert_eq!(std::fs::read_to_string(&saved.kept[0]).unwrap(), theirs("Theirs"), "their version is whole in the copy");
        assert!(saved.kept[0].file_name().unwrap().to_string_lossy().starts_with("main.json.conflict-"), "{:?}", saved.kept);
        assert_eq!(s.load(&id).unwrap().name, "Mine", "ours is the file");
        assert_eq!(s.list().iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["main"], "the copy is no view of the list");
        assert!(GraphId::parse("main.json.conflict-2026-12-16-101010").is_none());
        // an ordinary save after that makes no copy
        a.changed(Instant::now());
        // the break: in `Autosave::save` do not set `self.known` after the write: the file now differs from what is known and is copied again
        let again = a.save(crate::git::TreeGuard::shared_test(), &s, &id, "Mine again", &rings(), 30).unwrap();
        assert!(again.wrote && again.kept.is_empty(), "{again:?}");
        assert_eq!(copies(&dir).len(), 1);
    }

    // spec: LINK-046, DATA-032
    #[test]
    fn data_032_a_file_that_was_skipped_when_it_was_read_is_kept_as_a_copy_before_the_first_write_and_one_that_was_deleted_is_made_anew() {
        let (s, dir) = store("skipped");
        let id = GraphId::main();
        std::fs::create_dir_all(s.path(&id).parent().unwrap()).unwrap();
        std::fs::write(s.path(&id), "{ not json").unwrap();
        assert!(s.load_raw(&id).is_none(), "skipped at the read: the view holds no bytes");
        let mut a = Autosave::default();
        a.changed(Instant::now());
        // the break: in `Store::write` read `known.is_none() ||` into the guard of the second arm: the unreadable file is overwritten
        let saved = a.save(crate::git::TreeGuard::shared_test(), &s, &id, "Mine", &rings(), 1).unwrap();
        assert!(saved.wrote && saved.kept.len() == 1, "{saved:?}");
        assert_eq!(copies(&dir), ["{ not json".to_string()], "the file that could not be read is kept whole");
        assert_eq!(s.load(&id).unwrap().name, "Mine");
        // deleted since it was read: not there, made anew, no copy
        let (s2, _dir2) = store("deleted");
        let (mut b, path) = loaded_main(&s2);
        std::fs::remove_file(&path).unwrap();
        b.changed(Instant::now());
        // the break: in `Store::write` answer a file that is not there with an error
        let saved = b.save(crate::git::TreeGuard::shared_test(), &s2, &id, "Mine", &rings(), 40).unwrap();
        assert!(saved.wrote && saved.kept.is_empty(), "{saved:?}");
        assert_eq!(s2.load(&id).unwrap().name, "Mine");
    }

    // spec: LINK-046, DATA-032
    #[test]
    fn data_032_a_file_of_a_newer_shale_that_appears_is_not_written_over_and_the_view_is_locked() {
        let (s, dir) = store("newer-appears");
        let id = GraphId::main();
        let (mut a, path) = loaded_main(&s);
        let newer = "{\"version\": 7, \"name\": \"From the future\"}";
        std::fs::write(&path, newer).unwrap();
        a.changed(Instant::now());
        // the break: delete the arm of `Store::write` that answers `Ok(None)` for a newer file: it is copied and replaced
        let err = a.save(crate::git::TreeGuard::shared_test(), &s, &id, "Mine", &rings(), 20).unwrap_err();
        assert!(err.to_string().contains("newer version of Shale"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newer, "the file is as it was");
        assert!(copies(&dir).is_empty(), "no copy is made of it");
        a.changed(Instant::now());
        assert!(!a.pending(), "the view is locked");
    }

    // spec: LINK-046, DATA-032
    #[test]
    fn data_032_a_file_saved_at_the_moment_of_the_replace_is_kept_as_a_copy_too_and_nothing_is_left_hidden() {
        use crate::vault::race_tests::{hidden_in, saves, their_moments};
        for plain in [false, true] {
            let (s, dir) = store(&format!("race-{plain}"));
            let id = GraphId::main();
            let (mut a, path) = loaded_main(&s);
            if !plain && !shale_fsio::exchange_supported(path.parent().unwrap()) {
                continue;
            }
            a.changed(Instant::now());
            // the break: in `Store::write` replace the `write_file_bytes(...)` call by `crate::fsutil::write_atomic_in(&self.root, &abs, &bytes)?` (the unchecked write): their version is gone and `kept` is empty
            let armed = their_moments(&path, &[saves(&theirs("Theirs"))], plain, 0);
            let saved = a.save(crate::git::TreeGuard::shared_test(), &s, &id, "Mine", &rings(), 20).unwrap();
            drop(armed);
            assert!(saved.wrote && saved.kept.len() == 1, "plain {plain}: {saved:?}");
            assert_eq!(copies(&dir), [theirs("Theirs")], "plain {plain}");
            assert_eq!(s.load(&id).unwrap().name, "Mine");
            assert!(hidden_in(path.parent().unwrap()).is_empty());
        }
    }

    // spec: LINK-072, LINK-046, DATA-032
    #[test]
    fn data_032_a_file_deleted_at_the_moment_of_the_replace_is_made_anew_and_one_saved_at_every_try_is_an_error() {
        use crate::vault::race_tests::{saves, their_moments, Theirs};
        let (s, dir) = store("race-gone");
        let id = GraphId::main();
        let (mut a, path) = loaded_main(&s);
        if !shale_fsio::exchange_supported(path.parent().unwrap()) {
            return;
        }
        a.changed(Instant::now());
        // the break: in `Store::write` delete the arm `Err(e) if read.is_some() && e.kind() == NotFound => {}` (the error of the deleted file goes up)
        let armed = their_moments(&path, &[None], false, 0);
        let saved = a.save(crate::git::TreeGuard::shared_test(), &s, &id, "Mine", &rings(), 20).unwrap();
        drop(armed);
        assert!(saved.wrote && saved.kept.is_empty(), "{saved:?}");
        assert_eq!(s.load(&id).unwrap().name, "Mine");
        // saved at every try
        a.changed(Instant::now());
        let every: Vec<Theirs> = (0..crate::vault::NOTE_TRIES).map(|i| saves(&theirs(&format!("T{i}")))).collect();
        // the break: in `Store::write` read `for _ in 0..1`, or end the function with `Ok(Some(Wrote { bytes, kept }))` after the loop
        let armed = their_moments(&path, &every, false, 0);
        let err = a.save(crate::git::TreeGuard::shared_test(), &s, &id, "Mine too", &rings(), 30).unwrap_err();
        drop(armed);
        assert!(err.to_string().contains("again and again") && err.to_string().contains("not saved"), "{err}");
        assert_eq!(s.load(&id).unwrap().name, format!("T{}", crate::vault::NOTE_TRIES - 1), "their last version stays");
        assert_eq!(copies(&dir), [theirs("T0"), theirs("T1")], "the versions that were replaced over are kept");
    }
}
