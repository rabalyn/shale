//! The push marks of the file list (XWIKI-094 to XWIKI-100, EXT-138, #1155), worked out for the first sink of an add-on that is switched on for this vault
//! and writes a status: **the host knows no add-on**. The status of entries (`.shale/sinks/<add-on>/<sink>.status.json`) says what the add-on found at
//! its last run; the host works out the rest with its own plan: the hash of each chosen note's plan entry as it would be sent now (the tree of the note as
//! JSON, EXT-149), the rules that choose the notes, and the notes that are gone. So N, M and grey are right between pushes with no network, and the remote
//! states (`!`, D) are as fresh as the last run, whose time the list shows.
//!
//! Nothing heavy is done on the UI thread: the plan is built by a quiet task on a thread of its own with an owned copy of what it needs, which asks for a
//! repaint once when it ends. It starts again only when what it came from changed: the vault (a saved edit changes its `generation`), the sink's settings,
//! or a push or dry run that wrote the status file; at most once a second, and not while a push runs. A sink whose settings have home folders (`home`, or where its
//! manifest's `home_keys` says, EXT-152; the XWiki's, XWIKI-053) shows marks only for the notes in them.

use crate::app::ShaleApp;
use crate::busy::{self, Key};
use crate::extension::sink::state::key_of;
use crate::push_status::{marks, model, Marks};
use crate::sinks::{
    choose,
    doc_cache::{fingerprint, DocCache},
    homes, new_note,
    plan::HashCache,
    settings::{self, SinkSettings},
    writeback,
};
use crate::vault::{FileKind, Vault};
use crate::vault_state::VaultSettings;
use shale_source_protocol::{EntryKind, SinkDecl, SinkWriteBack};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The counts of the notes, files and held-back files of a plan, and what they hash to (see [`cached_make`]).
type Common = Option<((usize, usize, usize), String)>;

/// The plan and the marks as a task; housekeeping, so the indicator lists it only when it takes long (JOB-022).
pub(crate) const SINK_MARKS: Key = Key::new("sink-marks");

/// The fewest seconds between the starts of two runs: a stream of saves makes one run a second, not one per save. Counted on the clock of the window
/// (`ctx.input(|i| i.time)`), which a test sets itself (DEV-130: no test waits for a real second).
const AT_MOST_EVERY: f64 = 1.0;

/// The sink the marks are about, owned so that a thread can have it.
#[derive(Clone)]
pub(super) struct Target {
    pub(super) addon: String,
    pub(super) decl: SinkDecl,
    pub(super) mine: SinkSettings,
    /// what the file list calls the source, the add-on's name
    pub(super) source: String,
}

/// What the marks were worked out from.
#[derive(Clone, Debug, PartialEq)]
struct Basis {
    /// the vault: its id, its scans and its generation
    vault: (u64, u64, u64),
    sink: (String, String),
    settings: SinkSettings,
    book_folders: Vec<String>,
    /// bumps when a push or dry run ended: the status file may have changed
    status: u64,
}

/// A run in progress.
struct Work {
    basis: Basis,
    job: busy::Job<Result<Marks, String>>,
}

/// The state of the work, in `ShaleApp::sink_marks`.
#[derive(Default)]
pub struct SinkMarks {
    work: Option<Work>,
    /// what the marks in the file list were worked out from
    done: Option<Basis>,
    status: u64,
    /// the trees of the notes the plans made, kept so that a pass builds only the notes that changed (it is dropped with the vault)
    cache: Arc<DocCache>,
    /// the time of the window when the last run started
    started: Option<f64>,
    epoch: u64,
    /// the dialog of "Update cookie" of the note bar of a sink (#1175)
    pub(super) cookie: super::sink_note_bar::CookieDialog,
    /// the window before a push of a sink (XWIKI-179)
    pub(super) review: Option<Box<super::sink_review::ReviewUi>>,
    /// a test's own clock: while it is set, it is the time, whatever the window says
    #[cfg(test)]
    pub(crate) clock: Option<f64>,
    /// how many runs started (a test counts them)
    #[cfg(test)]
    pub(crate) starts: usize,
}

impl SinkMarks {
    /// The kept trees, for a push to share (EXT-154).
    pub(crate) fn doc_cache(&self) -> Arc<DocCache> {
        self.cache.clone()
    }

    /// A push or dry run ended: the status file may have changed.
    pub(crate) fn status_changed(&mut self) {
        self.status += 1;
    }

    /// The time now, in seconds, on the clock of the window.
    fn now(&self, ctx: &eframe::egui::Context) -> f64 {
        #[cfg(test)]
        if let Some(t) = self.clock {
            return t;
        }
        ctx.input(|i| i.time)
    }
}

/// The function that makes the tree of a note for a plan (EXT-149), through `cache` (EXT-154): a tree is kept by the note's file (key, size, modified time) and by
/// what it may name: the notes and files of the plan, the page keys, the diagrams that were drawn and the version of the drawing (MERM-025), and **the text it was made from when that is not the
/// note's own** (an overlay, EXT-331). The marks of the file
/// list and a push use the same cache, so a plan builds only the trees of the notes that changed since the one before.
pub(crate) fn cached_make(cache: &DocCache, render_version: String) -> impl Fn(&Vault, &Path, &str, &choose::DocInputs) -> (Vec<u8>, Vec<String>) + '_ {
    // what the notes, files and held-back files of the plan hash to, worked out once for the plan and again when their counts change: a plan made again
    // without a note that was too big (ADDON-044) moves files from `files` to `held`, never the other way, so a changed set has other counts
    let common: std::cell::RefCell<Common> = std::cell::RefCell::new(None);
    move |vault: &Vault, rel: &Path, text: &str, inputs: &choose::DocInputs| {
        let counts = (inputs.notes.len(), inputs.files.len(), inputs.held.len());
        let known = common.borrow().as_ref().filter(|(c, _)| *c == counts).map(|(_, f)| f.clone());
        let common = known.unwrap_or_else(|| {
            let (mut notes, mut files, mut held): (Vec<&str>, Vec<&str>, Vec<&str>) = (inputs.notes.iter().map(String::as_str).collect(), inputs.files.iter().map(String::as_str).collect(), inputs.held.iter().map(String::as_str).collect());
            notes.sort_unstable();
            files.sort_unstable();
            held.sort_unstable();
            // the files held back are in the key too (ADDON-044): a file that a private note links makes a link in a tree its words only
            let made = fingerprint(notes.into_iter().chain(["\u{1}"]).chain(files).chain(["\u{1}"]).chain(held).chain(["\u{1}"]).chain(inputs.page_keys.iter().map(String::as_str)).chain(["\u{1}", render_version.as_str()])).to_string();
            *common.borrow_mut() = Some((counts, made.clone()));
            made
        });
        let mut drawn: Vec<u32> = inputs.drawn.iter().copied().collect();
        drawn.sort_unstable();
        // a text that is not the vault's own for the note (the overlay of a note ticked in the window, EXT-331) is in the key: a tree made from it is never given for the file, nor the other way round
        let overlay = (!vault.notes.get(rel).is_some_and(|n| n.text == text)).then(|| fingerprint([text]).to_string());
        let fp = fingerprint([common.as_str(), drawn.iter().map(u32::to_string).collect::<Vec<_>>().join(",").as_str(), overlay.as_deref().unwrap_or("")]);
        cache.get(&crate::vault::rel_to_string(rel), &vault.abs(rel), fp, || crate::sink_doc::make_json(vault, rel, text, inputs))
    }
}

/// The marks of `root` for the sink `t`: the plan as a push would build it, the status file, and the rules (see the module). Runs on a thread of its own.
fn compute(root: &Path, vault_settings: &VaultSettings, t: &Target, cache: &DocCache) -> Result<Marks, String> {
    let vault = Vault::open_existing(root).map_err(|e| format!("could not open {}: {e}", root.display()))?;
    let make = cached_make(cache, crate::actions::sink::render_version());
    let built = choose::build_with(
        &vault,
        vault_settings,
        &t.mine,
        &t.decl,
        &crate::actions::sink::render_probe,
        choose::Docs { make: Some(&make), render_version: &crate::actions::sink::render_version(), overlay: None },
        &mut HashCache::default(),
    )?;
    let (status, dropped) = model::read(&writeback::status_path(root, &t.addon, &t.decl.id))?.unwrap_or_default();
    // the hash of each note of the plan as it would be sent now
    let mut current: HashMap<PathBuf, String> = HashMap::new();
    let mut offset = 0u64;
    loop {
        let page = built.plan.page(offset);
        if page.entries.is_empty() {
            break;
        }
        offset += page.entries.len() as u64;
        current.extend(page.entries.into_iter().filter(|e| e.kind == EntryKind::Note).map(|e| (e.key.split('/').collect::<PathBuf>(), e.sha256)));
    }
    // the home folders: where the manifest's `home_keys` says, else the plain key `home` (EXT-152)
    let homes = homes::of_decl(&t.decl, &t.mine.values);
    let notes: Vec<PathBuf> = vault.files.iter().filter(|f| f.kind == FileKind::Note && homes::holds(&homes, &f.rel)).map(|f| f.rel.clone()).collect();
    let folders: HashSet<&Path> = vault.folders.iter().map(PathBuf::as_path).collect();
    let inputs = marks::Inputs {
        status: &status,
        notes: &notes,
        scope: &|p| homes::holds(&homes, p),
        current: &|p| current.get(p).cloned(),
        chosen: &|p| current.contains_key(p),
        exists: &|p| vault.file(p).is_some(),
        folder_shown: &|p| folders.contains(p),
    };
    let mut out = marks::compute(&inputs, &t.source);
    // XWIKI-158: a note with the sink's property that lies outside every home folder has a mark of its own, so the property is not read as "published"
    if let Some(property) = t.decl.note_property.as_deref() {
        let has = |rel: &Path| vault.notes.get(rel).is_some_and(|n| new_note::has_key(&n.text, property));
        out.add_outside(vault.files.iter().filter(|f| f.kind == FileKind::Note && !homes::holds(&homes, &f.rel) && has(&f.rel)).map(|f| f.rel.clone()));
    }
    // what the file held over its limit is counted with the ghost rows that are not drawn (XWIKI-099)
    out.more_ghosts += dropped.orphans;
    out.unused = dropped.entries;
    Ok(out)
}

impl ShaleApp {
    /// The first sink of an add-on that is switched on and writes a status, when this vault has it switched on.
    pub(super) fn marked_sink(&self) -> Option<Target> {
        self.vault.as_ref()?;
        self.addons_app.sink_list(&self.cfg.enabled_addons).into_iter().filter(|(_, decl)| decl.writes_back.contains(&SinkWriteBack::Status)).find_map(|(addon, decl)| {
            let mine = settings::read(&self.vdata.settings, &addon, &decl.id);
            let source = self.addons_app.manifest_name(&addon).unwrap_or_else(|| crate::addon_settings::name_of(&addon));
            mine.enabled.then_some(Target { addon, decl, mine, source })
        })
    }

    /// Every frame (cheap when nothing changed): take what the task made, or start the work again when what it came from changed.
    pub(crate) fn sink_marks_tick(&mut self, ctx: &eframe::egui::Context) {
        self.sink_marks_work(ctx);
        // the editor and the reader tint the front matter of the open note from the same marks (XWIKI-139)
        crate::push_status::front::publish(ctx, &self.tree.marks);
        self.sink_cookie_dialog(ctx);
        self.sink_review_tick(ctx);
    }

    /// The work of [`sink_marks_tick`](Self::sink_marks_tick) on the marks.
    fn sink_marks_work(&mut self, ctx: &eframe::egui::Context) {
        self.publish_known_sinks();
        self.publish_addon_templates();
        let Some(target) = self.marked_sink() else {
            // no vault, or no sink that is on: nothing to show
            self.sink_marks.work = None;
            self.sink_marks.done = None;
            if !self.tree.marks.is_empty() {
                self.set_push_marks(Marks::default());
            }
            return;
        };
        let Some(vault) = self.vault.as_ref() else { return };
        let want = Basis { vault: vault.tree_state(), sink: (target.addon.clone(), target.decl.id.clone()), settings: target.mine.clone(), book_folders: self.vdata.settings.book_folders(), status: self.sink_marks.status };
        if let Some(work) = self.sink_marks.work.take() {
            match work.job.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    // the task asks for a repaint when it ends
                    self.sink_marks.work = Some(work);
                    return;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) | Ok(Err(_)) | Ok(Ok(Err(_))) => {
                    // the task failed or panicked: no marks for this state, and not again until it changes
                    self.sink_marks.done = Some(work.basis);
                    self.set_push_marks(Marks::default());
                    return;
                }
                Ok(Ok(Ok(marks))) => {
                    self.sink_marks.done = Some(work.basis.clone());
                    if work.basis == want {
                        self.set_push_marks(marks);
                        return;
                    }
                    // the vault changed meanwhile: the work starts again below
                }
            }
        }
        // a push runs and will say when it is done
        if self.sink_marks.done.as_ref() == Some(&want) || self.addons_app.sinks.pushing(&key_of(&target.addon, &target.decl.id)).is_some() {
            return;
        }
        let now = self.sink_marks.now(ctx);
        if let Some(wait) = self.sink_marks.started.map(|t| AT_MOST_EVERY - (now - t)).filter(|w| *w > 0.0) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        self.sink_marks.started = Some(now);
        #[cfg(test)]
        {
            self.sink_marks.starts += 1;
        }
        let (root, settings, notify, cache) = (vault.root.clone(), self.vdata.settings.clone(), ctx.clone(), Arc::clone(&self.sink_marks.cache));
        let job = self.busy.spawn_quiet(SINK_MARKS, "Working out which notes changed since the last push…", move || compute(&root, &settings, &target, &cache), move || notify.request_repaint());
        if let Some(job) = job {
            self.sink_marks.work = Some(Work { basis: want, job });
        }
    }

    /// Put `marks` into the file list; the rows are made again only when they differ from the ones shown.
    fn set_push_marks(&mut self, mut marks: Marks) {
        marks.epoch = self.tree.marks.epoch;
        if *self.tree.marks != marks {
            self.sink_marks.epoch += 1;
            marks.epoch = self.sink_marks.epoch;
            self.tree.marks = Arc::new(marks);
        }
    }
}
