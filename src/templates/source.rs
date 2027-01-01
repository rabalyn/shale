//! Where templates come from and what the menus list (TPL-011, TPL-020 to TPL-025): the vault's own
//! templates, and shipped ones (the add-ons' templates, EXT-127 to EXT-131).
//! A shipped template is data that the person never edits in place: editing makes a copy in the vault
//! (`templates/notes/<addon-id>/<id>.md` with `template-origin` and `template-base`), "Restore
//! original" puts the copy in the trash, and a copy whose original changed says so. A copy stays the
//! person's own template when its source is gone.

use super::model::{read_limited, read_vault, Kind, Template, NOTES_DIR};
use crate::git::TreeGuard;
use std::io;
use std::path::{Path, PathBuf};

/// The group of the vault's own templates in the menus (TPL-011).
pub const VAULT_GROUP: &str = "Vault";

/// A shipped template that is offered: its key (`<addon-id>/<id>`, TPL-040), its menu text and the group it is shown in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub key: String,
    pub name: String,
    pub group: String,
}

/// A line of the "New note from template" menu that tells where a group of templates comes from when it is not offered now: "<group>
/// templates: set up <add-on>…" (TPL-065). `id` is what "do not show again" stores on this device (`dismissed_hints`, TPL-026).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub id: String,
    pub text: String,
    /// The id of the add-on whose page the click opens (EXT-235).
    pub addon: String,
}

/// A source of shipped templates. Today [`Builtin`]; the add-ons' source (EXT-131) is a second
/// implementation that the window registers at start ([`register`], TPL-066). `copy` and `restore` have defaults that do what TPL-022 and TPL-023 say; an implementation
/// that keeps its originals elsewhere only has to say what is offered and what the text of each is.
pub trait Shipped {
    /// What is offered now (a template of a disabled add-on is not, TPL-021).
    fn offered(&self) -> Vec<Offered>;

    /// The text of the original of `key`.
    fn text(&self, key: &str) -> Option<String>;

    /// The lines that tell where templates that are not offered now would come from (TPL-065); none by default.
    fn hints(&self) -> Vec<Hint> {
        Vec::new()
    }

    /// A number that changes whenever what this source offers changes, so that the menus' cache of the list is built again (TPL-065); 0 by default.
    fn generation(&self) -> u64 {
        0
    }

    /// The shipped templates that cannot be used, with the reason (TPL-063); none by default.
    fn problems(&self) -> Vec<super::model::Problem> {
        Vec::new()
    }

    /// Make the person's copy of `key` in the vault at `root` (nothing is replaced: a copy that is there stays) and say
    /// where it is, relative to the vault (TPL-022).
    fn copy(&self, tree: &TreeGuard, root: &Path, key: &str) -> io::Result<PathBuf> {
        let original = self.text(key).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "that template is not offered"))?;
        make_copy(tree, root, key, &original)
    }

    /// "Restore original": the copy of `key` goes to the vault's trash, as a delete does (TPL-023); where it went.
    fn restore(&self, tree: &TreeGuard, root: &Path, key: &str) -> io::Result<PathBuf> {
        restore_copy(tree, root, key)
    }
}

/// The templates that are part of Shale (a set that is data inside the program): key, group, text. Empty today;
/// the add-ons ship their own sets (EXT-127), so Shale has none.
const BUILTIN: &[(&str, &str, &str)] = &[];

/// A set that only the tests of the window have: the program's own templates are none yet, and the menus, the copies and
/// "Restore original" need a shipped template to be tested through the window.
#[cfg(test)]
pub(crate) const TEST_KEY: &str = "shale-test/hello";
#[cfg(test)]
const TEST_SET: &[(&str, &str, &str)] = &[(TEST_KEY, "Test set", "---\ntemplate:\n  name: Hello\n  kind: [new-note, insert]\n---\nHello {{prompt:Who}}\n")];

fn builtin() -> impl Iterator<Item = &'static (&'static str, &'static str, &'static str)> {
    #[cfg(test)]
    let extra = TEST_SET;
    #[cfg(not(test))]
    let extra: &'static [(&'static str, &'static str, &'static str)] = &[];
    BUILTIN.iter().chain(extra)
}

/// The shipped templates of the program itself.
pub struct Builtin;

impl Shipped for Builtin {
    fn offered(&self) -> Vec<Offered> {
        builtin().filter_map(|(key, group, text)| Some(Offered { key: key.to_string(), name: Template::parse(key, text).ok()?.name, group: group.to_string() })).collect()
    }

    fn text(&self, key: &str) -> Option<String> {
        builtin().find(|(k, _, _)| *k == key).map(|(_, _, text)| text.to_string())
    }
}

/// How a registered source is made: a source keeps its state in its own module, so the registry holds only the way to get it.
type Make = fn() -> Box<dyn Shipped>;

/// The sources that were registered, by name (TPL-066): the engine names none of them, the window registers them at start. In a test the
/// registry is one for each thread, as the window of a test runs on its own thread.
#[cfg(not(test))]
static SOURCES: std::sync::Mutex<Vec<(&'static str, Make)>> = std::sync::Mutex::new(Vec::new());
#[cfg(test)]
thread_local! {
    static SOURCES: std::cell::RefCell<Vec<(&'static str, Make)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn sources<R>(f: impl FnOnce(&mut Vec<(&'static str, Make)>) -> R) -> R {
    #[cfg(not(test))]
    {
        f(&mut SOURCES.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        SOURCES.with(|s| f(&mut s.borrow_mut()))
    }
}

/// Register the source `name` of shipped templates: [`shipped`] lists it from now on. Registering a name again replaces the first (so a
/// window may register at every start); nothing is read here (TPL-066).
pub fn register(name: &'static str, make: Make) {
    sources(|s| match s.iter_mut().find(|(n, _)| *n == name) {
        Some(slot) => slot.1 = make,
        None => s.push((name, make)),
    });
}

/// Forget the source `name` (a test of the registry puts its source away).
#[cfg(test)]
pub(crate) fn unregister(name: &str) {
    sources(|s| s.retain(|(n, _)| *n != name));
}

/// Every source of shipped templates of this program: the program's own, then the registered ones in the order they were registered.
pub fn shipped() -> Vec<Box<dyn Shipped>> {
    let mut all: Vec<Box<dyn Shipped>> = vec![Box::new(Builtin)];
    all.extend(sources(|s| s.iter().map(|(_, make)| *make).collect::<Vec<_>>()).into_iter().map(|make| make()));
    all
}

/// A number that changes whenever what a source offers changes (the sum of the sources' [`Shipped::generation`]); no disk is read.
pub fn shipped_generation() -> u64 {
    shipped().iter().fold(0u64, |sum, s| sum.wrapping_add(s.generation()))
}

/// A key is `<addon-id>/<id>`: parts of letters, digits, `-`, `_` and `.`, none empty and none starting with a dot.
pub fn valid_key(key: &str) -> bool {
    let parts: Vec<&str> = key.split('/').collect();
    parts.len() >= 2 && parts.iter().all(|p| !p.is_empty() && !p.starts_with('.') && p.chars().all(|c| c.is_alphanumeric() || "-_.".contains(c)))
}

/// An id of a vault's own template: its path below `templates/notes/` without `.md`.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && !id.split('/').any(|p| p.is_empty() || p.starts_with('.') || p.contains(['\\', ':']))
}

/// Where the copy of `key` is, relative to the vault.
pub fn copy_rel(key: &str) -> PathBuf {
    Path::new(NOTES_DIR).join(format!("{key}.md"))
}

/// The id (TPL-040) of the template file `rel` (vault-relative), none for a file that is not below `templates/notes/` or not `.md`.
pub fn id_of(rel: &Path) -> Option<String> {
    let below = rel.strip_prefix(NOTES_DIR).ok()?;
    let text = crate::vault::rel_to_string(below);
    text.strip_suffix(".md").map(str::to_string)
}

/// `original` with `template-origin` and `template-base` (the SHA-256 of the original) in its front matter.
fn with_origin(original: &str, key: &str) -> String {
    let marks = format!("template-origin: {key}\ntemplate-base: {}\n", crate::digest::sha256_hex(original.as_bytes()));
    match original.split_once('\n') {
        Some((first, rest)) if first.trim() == "---" && crate::markdown::front_matter_lines(original) > 0 => format!("{first}\n{marks}{rest}"),
        _ => format!("---\n{marks}---\n{original}"),
    }
}

fn make_copy(tree: &TreeGuard, root: &Path, key: &str, original: &str) -> io::Result<PathBuf> {
    tree.covers(root)?;
    if !valid_key(key) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("“{key}” is not the key of a shipped template")));
    }
    let rel = copy_rel(key);
    let abs = crate::vault::abs_checked_in(root, &rel)?;
    if std::fs::symlink_metadata(&abs).is_ok() {
        return Ok(rel);
    }
    if let Some(dir) = abs.parent() {
        crate::fsutil::make_dirs_in(root, dir)?;
    }
    crate::fsutil::create_new(&abs, with_origin(original, key).as_bytes())?;
    Ok(rel)
}

fn restore_copy(tree: &TreeGuard, root: &Path, key: &str) -> io::Result<PathBuf> {
    if !valid_key(key) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("“{key}” is not the key of a shipped template")));
    }
    let rel = copy_rel(key);
    let abs = crate::vault::abs_checked_in(root, &rel)?;
    // only a copy is put away: a template the person made is theirs
    let is_copy = read_limited(&abs).ok().and_then(|t| Template::parse(key, &t).ok()).is_some_and(|t| t.origin.as_deref() == Some(key));
    if !is_copy {
        return Err(io::Error::new(io::ErrorKind::NotFound, "there is no copy of that template to put away"));
    }
    crate::vault::move_to_trash(tree, root, &rel)
}

/// How an entry of the menus relates to a shipped template.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// the person's own template
    Own,
    /// a shipped template, not edited
    Original,
    /// the person's copy of a shipped template; `newer`: the original is not the one the copy was made from (TPL-024)
    Copy { newer: bool },
}

/// One template in the menus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub group: String,
    /// the sub-folders of the vault's own templates, which the menus show as sub-menus
    pub folders: Vec<String>,
    pub kinds: Vec<Kind>,
    pub state: State,
}

/// What the menus list: every template of the vault and of the shipped sources, and the problems of the files that cannot be used.
#[derive(Debug, Default)]
pub struct List {
    pub entries: Vec<Entry>,
    pub problems: Vec<super::model::Problem>,
    /// the lines of the sources whose templates are not offered now (TPL-065)
    pub hints: Vec<Hint>,
}

impl List {
    /// The list for the vault at `root` with the `shipped` sources (TPL-011, TPL-020 to TPL-022, TPL-025).
    pub fn build(root: &Path, shipped: &[Box<dyn Shipped>]) -> List {
        let found = read_vault(root);
        let offered: Vec<(Offered, &dyn Shipped)> = shipped.iter().flat_map(|s| s.offered().into_iter().map(move |o| (o, &**s))).collect();
        let mut entries: Vec<Entry> = Vec::new();
        let mut copied: Vec<&str> = Vec::new();
        for t in &found.templates {
            let source = t.origin.as_deref().and_then(|k| offered.iter().find(|(o, _)| o.key == k));
            match source {
                Some((o, s)) => {
                    let newer = match (&t.base, s.text(&o.key)) {
                        (Some(base), Some(text)) => *base != crate::digest::sha256_hex(text.as_bytes()),
                        _ => false,
                    };
                    copied.push(&o.key);
                    let own_name = t.id.rsplit('/').next() != Some(t.name.as_str());
                    entries.push(Entry { id: t.id.clone(), name: if own_name { t.name.clone() } else { o.name.clone() }, group: o.group.clone(), folders: vec![], kinds: t.kinds.clone(), state: State::Copy { newer } });
                }
                None => {
                    let mut folders: Vec<String> = t.id.split('/').map(str::to_string).collect();
                    folders.pop();
                    entries.push(Entry { id: t.id.clone(), name: t.name.clone(), group: VAULT_GROUP.into(), folders, kinds: t.kinds.clone(), state: State::Own });
                }
            }
        }
        for (o, s) in &offered {
            let hidden = copied.contains(&o.key.as_str()) || found.templates.iter().any(|t| t.id == o.key);
            if hidden || entries.iter().any(|e| e.id == o.key) {
                continue;
            }
            if let Some(t) = s.text(&o.key).and_then(|text| Template::parse(&o.key, &text).ok()) {
                entries.push(Entry { id: o.key.clone(), name: o.name.clone(), group: o.group.clone(), folders: vec![], kinds: t.kinds, state: State::Original });
            }
        }
        entries.sort_by_cached_key(|e| (e.folders.clone(), e.name.to_lowercase()));
        let mut problems = found.problems;
        problems.extend(shipped.iter().flat_map(|s| s.problems()));
        List { entries, problems, hints: shipped.iter().flat_map(|s| s.hints()).collect() }
    }

    /// The templates of "New note from template" (TPL-011): kinds `new-note` and `capture`.
    pub fn for_new_note(&self) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.kinds.iter().any(|k| matches!(k, Kind::NewNote | Kind::Capture))).collect()
    }

    /// The templates of "Insert template" (TPL-012): kinds `insert` and `new-note`.
    pub fn for_insert(&self) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.kinds.iter().any(|k| matches!(k, Kind::NewNote | Kind::Insert))).collect()
    }

    /// The ids of "Insert template" with their names, the folders before them (the Insert list by keyboard, EDIT-492).
    pub fn names_for_insert(&self) -> Vec<(String, String)> {
        self.for_insert().into_iter().map(|e| (e.id.clone(), e.folders.iter().chain([&e.name]).cloned().collect::<Vec<_>>().join(" / "))).collect()
    }
}

/// `entries` by group in the order of the menus: the vault's first, then the sources' in the order they were offered.
pub fn groups<'a>(entries: &[&'a Entry]) -> Vec<(String, Vec<&'a Entry>)> {
    let mut out: Vec<(String, Vec<&Entry>)> = Vec::new();
    for e in entries.iter().copied() {
        match out.iter().position(|(g, _)| *g == e.group) {
            Some(at) => out[at].1.push(e),
            None => out.push((e.group.clone(), vec![e])),
        }
    }
    out.sort_by_key(|(g, _)| g != VAULT_GROUP);
    out
}

/// The template `id` to use: the vault's file `templates/notes/<id>.md` (the copy of a shipped one, or the person's own),
/// else the shipped one of that key. An error is what the person is told.
pub fn resolve(root: &Path, shipped: &[Box<dyn Shipped>], id: &str) -> Result<Template, String> {
    if valid_id(id) {
        let abs = root.join(NOTES_DIR).join(format!("{id}.md"));
        if std::fs::symlink_metadata(&abs).is_ok_and(|m| m.is_file()) {
            let text = read_limited(&abs).map_err(|e| format!("The template “{id}” cannot be used: {e}"))?;
            return Template::parse(id, &text).map_err(|e| format!("The template “{id}” cannot be used: {e}"));
        }
    }
    for s in shipped {
        if let Some(text) = s.text(id) {
            let mut t = Template::parse(id, &text).map_err(|e| format!("The template “{id}” cannot be used: {e}"))?;
            t.origin = Some(id.to_string());
            return Ok(t);
        }
    }
    Err(format!("The template “{id}” is not there any more"))
}

/// A copy whose shipped original changed since it was made (TPL-024).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Newer {
    pub key: String,
    /// the copy's note, relative to the vault
    pub copy: PathBuf,
    pub mine: String,
    pub original: String,
    /// the SHA-256 of `original`: what `template-base` becomes when the person keeps the copy
    pub hash: String,
}

/// The shipped template the note `rel` is the copy of, and its copy's text: none for a note that is not a copy of an
/// offered template (an own template, or a copy whose source is gone, TPL-025).
pub fn copy_of(shipped: &[Box<dyn Shipped>], rel: &Path, text: &str) -> Option<(String, Template)> {
    let t = Template::parse(&id_of(rel)?, text).ok()?;
    let key = t.origin.clone()?;
    shipped.iter().any(|s| s.offered().iter().any(|o| o.key == key)).then_some((key, t))
}

/// Does the note `rel`, whose text is `text`, say that a newer original exists (TPL-024)?
pub fn newer_original(shipped: &[Box<dyn Shipped>], rel: &Path, text: &str) -> Option<Newer> {
    let (key, t) = copy_of(shipped, rel, text)?;
    let original = shipped.iter().find_map(|s| s.text(&key))?;
    let hash = crate::digest::sha256_hex(original.as_bytes());
    let base = t.base.as_ref()?;
    (*base != hash).then(|| Newer { key, copy: rel.to_path_buf(), mine: text.to_string(), original, hash })
}

/// The file of the template `id` when the vault has one: opening it for editing writes nothing.
pub fn own_file(root: &Path, id: &str) -> Option<PathBuf> {
    let rel = Path::new(NOTES_DIR).join(format!("{id}.md"));
    (valid_id(id) && std::fs::symlink_metadata(root.join(&rel)).is_ok_and(|m| m.is_file())).then_some(rel)
}

/// The note to open for editing the template `id` (relative to the vault): its file when the vault has one, else the
/// person's copy of the shipped template, made now (TPL-022).
pub fn edit_path(tree: Option<&TreeGuard>, root: &Path, shipped: &[Box<dyn Shipped>], id: &str) -> io::Result<PathBuf> {
    if let Some(rel) = own_file(root, id) {
        return Ok(rel);
    }
    match shipped.iter().find(|s| s.offered().iter().any(|o| o.key == id)) {
        Some(s) => s.copy(tree.ok_or_else(|| io::Error::other(crate::i18n::tr("templates-tree-busy")))?, root, id),
        None => Err(io::Error::new(io::ErrorKind::NotFound, "that template is not there any more")),
    }
}
