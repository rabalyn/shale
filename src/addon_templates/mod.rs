//! The note templates that add-ons ship (EXT-127 to EXT-131, EXT-153, #1148): what the host gives the template engine. The engine owns
//! `templates` (the files of the vault, the menus, the placeholders); this module only says **which templates the add-ons offer now**, with
//! their text, and fills the engine's [`Shipped`](crate::templates::Shipped) source. Nothing here names an add-on (EXT-141): the ids, the
//! groups, the sinks and the keys all come from the manifests.
//!
//! * **Read once.** The text of a template is read when its add-on is first seen switched on (or its version changes) and kept; it is dropped
//!   when the add-on is switched off or removed. [`offered`](Addons) and `text` read no file while the app runs (EXT-131).
//! * **Offered while the add-on is on, and the sink is on.** A template may say `needs_sink = "<sink id>"` (EXT-153): it is offered only while
//!   that sink of its add-on is switched on in the vault (Settings → Add-ons → Publishing). While it is off the menu shows the hint "<group> templates:
//!   set up <add-on name>…" instead (TPL-065).
//! * **`front_keys`** of a template are front matter keys that are dropped from the new note while its sink is off (EXT-153); nothing else is.
//! * **Untrusted text** (EXT-116, TPL-063): at most 256 KB a file, 64 templates and 4 MB a package, UTF-8, no NUL; a bad entry is refused
//!   with a message that names it and the others stay.
//!
//! The window tells this module what is on ([`refresh`], every frame, cheap when nothing changed); the engine reads it through [`Addons`].

use crate::extension::package::installer::{Installer, Shipped as Installed};
use crate::sinks::settings;
use crate::templates::{Hint, Offered, Shipped, Template};
use crate::vault_state::VaultSettings;
use shale_source_protocol::{usable_templates, MAX_TEMPLATE_BYTES, MAX_TEMPLATE_TOTAL};
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(not(test))]
use std::sync::Mutex;

#[cfg(test)]
mod tests;

/// One template of an add-on that is switched on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub addon: String,
    /// the name of the add-on as its manifest gives it, else its id
    pub addon_name: String,
    /// `<addon-id>/<id>` (EXT-127)
    pub key: String,
    pub name: String,
    pub group: String,
    pub text: Arc<str>,
    /// the sink of the add-on that must be on for the template to be offered (EXT-153)
    pub needs_sink: Option<String>,
    /// the front matter keys that are dropped while that sink is off (EXT-153)
    pub front_keys: Vec<String>,
    /// the sink is on in the vault (always true for a template that needs none)
    pub sink_on: bool,
}

/// What the add-ons give now: the templates, what is wrong with some entries, and a number that changes with every change.
struct State {
    entries: Vec<Entry>,
    /// `(key or add-on id, reason)` of the entries that cannot be used
    problems: Vec<(String, String)>,
    generation: u64,
}

/// What was read of one add-on: the templates (their sink taken as on) and the problems of the entries that were refused.
#[derive(Clone)]
struct Loaded {
    entries: Vec<Entry>,
    problems: Vec<(String, String)>,
}

/// What the last [`refresh`] was made for: the add-ons that were on and the vault's `sinks` block. Both are in memory, so asking whether
/// they changed reads no disk; the add-ons that are installed change only at start (the in-app install is not built, #1028).
#[derive(PartialEq)]
struct Seen {
    enabled: Vec<String>,
    sinks: Option<serde_json::Value>,
}

/// Everything this module keeps: one value for the whole program, or for each thread in a test (a test runs its window on its own thread, so
/// tests never see each other's add-ons and need no turns).
struct Globals {
    state: State,
    seen: Option<Seen>,
    /// the texts read, by add-on id and version
    cache: Option<HashMap<(String, String), Loaded>>,
}

impl Globals {
    const NEW: Globals = Globals { state: State { entries: Vec::new(), problems: Vec::new(), generation: 0 }, seen: None, cache: None };
}

#[cfg(not(test))]
static GLOBALS: Mutex<Globals> = Mutex::new(Globals::NEW);

#[cfg(test)]
thread_local! {
    static GLOBALS: std::cell::RefCell<Globals> = const { std::cell::RefCell::new(Globals::NEW) };
    /// How many times a refresh did its work (listed the add-ons), on this thread: the tests count work, not time (DEV-130).
    static WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn globals<R>(f: impl FnOnce(&mut Globals) -> R) -> R {
    #[cfg(not(test))]
    {
        f(&mut GLOBALS.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        GLOBALS.with(|g| f(&mut g.borrow_mut()))
    }
}

/// The work of the refreshes of this thread so far.
#[cfg(test)]
pub(crate) fn work() -> usize {
    WORK.with(std::cell::Cell::get)
}

/// Forget what was read and what it was made for: the next [`refresh`] lists the add-ons and reads their templates again.
#[cfg(test)]
pub(crate) fn invalidate() {
    register();
    globals(|g| {
        g.seen = None;
        g.cache = None;
    });
}

/// The name this module's source has in the engine's registry.
const SOURCE: &str = "addons";

/// Register the add-ons' templates as a source of the template engine (TPL-066): the window does it at start, the engine names no add-on.
pub fn register() {
    crate::templates::register(SOURCE, || Box::new(Addons));
}

/// The templates of the add-ons that are switched on, offered or not.
#[cfg(test)]
pub fn entries() -> Vec<Entry> {
    globals(|g| g.state.entries.clone())
}

/// The front matter keys that a new note made from the add-on template `key` loses now: its `front_keys` while its sink is off, none otherwise
/// (EXT-153). A template that is not an add-on's has none.
pub fn dropped_keys(key: &str) -> Vec<String> {
    globals(|g| g.state.entries.iter().find(|e| e.key == key && !e.sink_on).map(|e| e.front_keys.clone()).unwrap_or_default())
}

/// Replace what the add-ons give; a change (of the entries or of the problems) counts as a new generation.
fn set(entries: Vec<Entry>, problems: Vec<(String, String)>) {
    globals(|g| {
        if g.state.entries != entries || g.state.problems != problems {
            g.state.entries = entries;
            g.state.problems = problems;
            g.state.generation += 1;
        }
    });
}

/// Read what add-on `installed` ships (EXT-127): the manifest's `[[templates]]`, each checked, each text read now. The package folder is
/// the one of the helper; a helper that ships with the app has no such folder, and its manifest carries the text (`text`).
fn load(installer: &dyn Installer, installed: &Installed) -> Loaded {
    let id = installed.id.as_str();
    let Some(manifest) = installer.manifest(id) else { return Loaded { entries: Vec::new(), problems: Vec::new() } };
    let addon_name = crate::addon_settings::addon_name(manifest.name.as_deref(), id);
    let dir = installer.helper(id).and_then(|h| h.parent().map(std::path::Path::to_path_buf));
    let (usable, refused) = usable_templates(&manifest.templates);
    let mut problems: Vec<(String, String)> = refused.into_iter().map(|r| (id.to_string(), r)).collect();
    let (mut entries, mut total) = (Vec::new(), 0usize);
    for decl in usable {
        let key = decl.key(id);
        let text = match &decl.text {
            Some(t) => Some(t.clone()),
            None => dir.as_ref().and_then(|d| {
                // a file of the package, not a link out of it (ADDON-003)
                let path = d.join(&decl.file);
                std::fs::symlink_metadata(&path).ok().filter(|m| m.is_file())?;
                crate::fsutil::read_small_to_string(path, MAX_TEMPLATE_BYTES + 1)
            }),
        };
        let Some(text) = text else {
            problems.push((key, "its file is missing, is not UTF-8 or is larger than 256 KB".into()));
            continue;
        };
        if text.len() > MAX_TEMPLATE_BYTES || text.contains('\0') {
            problems.push((key, "its text is larger than 256 KB or has a NUL".into()));
            continue;
        }
        total += text.len();
        if total > MAX_TEMPLATE_TOTAL {
            problems.push((key, "the templates of the package are larger than 4 MB in all".into()));
            continue;
        }
        if let Err(why) = Template::parse(&key, &text) {
            problems.push((key, why));
            continue;
        }
        entries.push(Entry {
            addon: id.to_string(),
            addon_name: addon_name.clone(),
            key,
            name: decl.name.trim().to_string(),
            group: decl.group.trim().to_string(),
            text: Arc::from(text),
            needs_sink: decl.needs_sink.clone(),
            front_keys: decl.front_keys.clone(),
            sink_on: true,
        });
    }
    Loaded { entries, problems }
}

/// Tell what the add-ons that are switched on (`enabled`) offer for the vault whose settings are `settings`. Called every frame and free when
/// nothing changed (no disk is read); a text is read only the first time an add-on, at that version, is seen on. A template that needs a sink is `sink_on` when that sink is
/// switched on in the vault's settings (EXT-153).
pub fn refresh(installer: &dyn Installer, enabled: &[String], vault: &VaultSettings) {
    // every frame asks: nothing is listed or read unless the add-ons that are on or the vault's sinks changed
    let now = Seen { enabled: enabled.to_vec(), sinks: vault.other.get("sinks").cloned() };
    let changed = globals(|g| {
        let same = g.seen.as_ref() == Some(&now);
        g.seen = Some(now);
        !same
    });
    if !changed {
        return;
    }
    #[cfg(test)]
    WORK.with(|w| w.set(w.get() + 1));
    // a switched-off or removed add-on, or another version, is forgotten (EXT-131)
    let installed: Vec<Installed> = installer.installed().into_iter().filter(|s| enabled.contains(&s.id)).collect();
    let (entries, problems) = globals(|g| {
        let cache = g.cache.get_or_insert_with(HashMap::new);
        cache.retain(|(id, version), _| installed.iter().any(|s| &s.id == id && &s.version == version));
        let (mut entries, mut problems) = (Vec::new(), Vec::new());
        for s in &installed {
            let loaded = cache.entry((s.id.clone(), s.version.clone())).or_insert_with(|| load(installer, s));
            problems.extend(loaded.problems.iter().cloned());
            for e in &loaded.entries {
                let sink_on = e.needs_sink.as_ref().is_none_or(|sink| settings::read(vault, &e.addon, sink).enabled);
                entries.push(Entry { sink_on, ..e.clone() });
            }
        }
        (entries, problems)
    });
    set(entries, problems);
}

/// The templates of the add-ons as a source of shipped templates for the engine (EXT-131).
pub struct Addons;

impl Shipped for Addons {
    /// What is offered now: the templates of the add-ons that are on, whose sink (if they need one) is on (TPL-021, EXT-153).
    fn offered(&self) -> Vec<Offered> {
        globals(|g| g.state.entries.iter().filter(|e| e.sink_on).map(|e| Offered { key: e.key.clone(), name: e.name.clone(), group: e.group.clone() }).collect())
    }

    fn text(&self, key: &str) -> Option<String> {
        globals(|g| g.state.entries.iter().find(|e| e.key == key && e.sink_on).map(|e| e.text.to_string()))
    }

    /// A number that changes whenever what the add-ons offer changes: the menus' cache of the template list is built again when it does.
    fn generation(&self) -> u64 {
        globals(|g| g.state.generation)
    }

    /// One line for each group whose templates wait for a sink that is off: "<group> templates: set up <add-on name>…" (TPL-065).
    fn hints(&self) -> Vec<Hint> {
        let mut out: Vec<Hint> = Vec::new();
        globals(|g| {
            for e in g.state.entries.iter().filter(|e| !e.sink_on) {
                let id = format!("templates.hint.{}.{}", e.addon, e.group);
                if !out.iter().any(|h| h.id == id) {
                    out.push(Hint { id, text: format!("{} templates: set up {}…", e.group, e.addon_name), addon: e.addon.clone() });
                }
            }
        });
        out
    }

    fn problems(&self) -> Vec<crate::templates::Problem> {
        globals(|g| g.state.problems.iter().map(|(id, reason)| crate::templates::Problem { id: id.clone(), reason: reason.clone(), usable: false }).collect())
    }
}
