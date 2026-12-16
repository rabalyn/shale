//! The window before a push of a sink (XWIKI-179 to XWIKI-184, #1414, #1179): linked notes that are not up to date or not marked, links that become plain text, and
//! the pages the push would refuse, to overwrite on purpose. What is ticked, asked and pressed is the pure [`Window`] of `sinks/review_window.rs`; this file starts
//! the review as a background task, draws the dialog, marks the ticked notes through the normal edit path (XWIKI-182) and then starts the push with what was
//! confirmed. **Cancel writes nothing anywhere**: no page, no mark, no state, no remembered link. The core names no add-on: the note property and everything else
//! come from the sink's manifest.

use super::ShaleApp;
use crate::busy::{self, Key};
use crate::extension::sink::review::{self as host_review, Reviewed};
use crate::extension::sink::run::RunDirs;
use crate::extension::sink::state::key_of;
use crate::history::compare_ui::source_view;
use crate::history::diff::{self, Side};
use crate::sinks::links::{self, Finder, Linked, Standing};
use crate::sinks::review_window::{Go, LinkSource, Listing, Mode, Window};
use crate::sinks::{choose, confirmed, plan::HashCache, settings, writeback};
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, Ui};
use shale_source_protocol::{visible, FileChange, ReviewPage, ReviewState, SinkDecl, MAX_REVIEW_DRAWN_LINE};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

/// The background task of a review, and of the comparison right before the marks.
const REVIEW: Key = Key::new("sink-review");

/// What a push is told that the window confirmed (XWIKI-183, XWIKI-184).
#[derive(Clone, Default)]
pub(crate) struct Confirmed {
    /// the pages to overwrite, as they were shown
    pub overwrite: Vec<shale_source_protocol::SinkOverwrite>,
    /// the hash of each note's copy that the review was made from: the push builds its plan and sends nothing when one differs
    pub expect: BTreeMap<String, String>,
}

/// What a review task came to: the keys it was asked for, the add-on's answer (none for a comparison alone), the hashes of the plan it was made from and the notes among those
/// keys that the plan leaves out (too big, or refused by the gate), with the reason (XWIKI-192).
struct Done {
    keys: Vec<String>,
    reviewed: Option<Reviewed>,
    hashes: BTreeMap<String, String>,
    left_out: Vec<(String, String)>,
}

/// Why a task did not give a [`Done`]: the plan could not be built (the vault could not be opened, or a note could not be read, DATA-034: nothing can be published), or the task
/// stopped (a review that failed, XWIKI-186).
enum Failed {
    Plan(String),
    Task(String),
}

impl Failed {
    fn why(self) -> String {
        match self {
            Failed::Plan(why) | Failed::Task(why) => why,
        }
    }
}

/// What a task came to, with the keys it was asked for.
type Polled = (Vec<String>, Result<Done, Failed>);

type Task = busy::Job<Result<Done, Failed>>;

/// Where the window is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// the review is asked; the window opens only when something needs a decision (XWIKI-179)
    Asking,
    Shown,
    /// the notes are compared with what was shown, right before the marks (XWIKI-184)
    Comparing,
    /// the push runs; its result may send the window back (a page that moved)
    Pushing,
}

/// The two texts of one page side by side (EXT-330: hidden characters are drawn as placeholders, a cut line says so).
struct DiffView {
    key: String,
    /// the hashes of the two texts it was made from: when the page of the window has others, the picture is made again or closed (XWIKI-183)
    from: (String, String),
    rows: Vec<Side>,
    shortened: bool,
}

/// The window and the work around it, in `SinkMarks::review`.
pub(crate) struct ReviewUi {
    addon: String,
    decl: SinkDecl,
    window: Window,
    finder: Option<Arc<Finder>>,
    /// a push of everything: no review before it, the plan is the whole one (XWIKI-179)
    full: bool,
    stage: Stage,
    task: Option<(Vec<String>, Task)>,
    go: Option<Go>,
    problem: Option<String>,
    diff: Option<DiffView>,
    memory: PathBuf,
    held: BTreeSet<(String, String)>,
    /// the vault and the settings of the sink the window was made for: every step compares them with what is now (XWIKI-184), else the window closes and writes nothing
    world: (PathBuf, String),
    /// the page whose texts are being asked for alone (they were left out of the answer to keep it small, EXT-328)
    loading: Option<String>,
}

/// What the person did in a frame.
enum Act {
    Tick(String, bool),
    Overwrite(String, bool),
    Confirm(bool),
    Diff(String),
    Load(String),
    Press,
    Cancel,
}

impl ShaleApp {
    /// A push of sink `sink` of add-on `addon` that the person started (the button, the palette, the note bar): `only` the notes to publish, none for all. It goes on at
    /// once when nothing needs a decision, else the window opens (XWIKI-179).
    pub(crate) fn sink_publish(&mut self, addon: &str, sink: &str, only: Option<Vec<String>>) {
        let key = key_of(addon, sink);
        if self.sink_marks.review.is_some() {
            return self.toast("The window before publishing is open already".to_string());
        }
        if self.addons_app.sinks.pushing(&key).is_some() {
            return self.start_sink_push(addon, sink, false, only, None);
        }
        let Ok((decl, _, _)) = self.addons_app.sink_target(addon, sink) else { return self.start_sink_push(addon, sink, false, only, None) };
        // a dialog that holds what was typed is not in the way of a window of its own (DATA-036, #1519): refused before anything is saved or opened
        if self.refuse_for_dialog() {
            return;
        }
        // what is typed and not saved is written first, as a push does (XWIKI-184): the review and the comparison are made from the files
        if let Err(why) = self.save_open_notes() {
            return self.toast(why);
        }
        let mine = settings::read(&self.vdata.settings, addon, sink);
        let Some(vault) = self.vault.as_ref() else { return };
        let Some(finder) = Finder::new(vault, &self.vdata.settings, &mine, &decl).map(Arc::new) else { return self.start_sink_push(addon, sink, false, only, None) };
        let full = only.is_none();
        let roots = only.unwrap_or_else(|| finder.chosen_keys());
        let data = crate::userdirs::data_dir().unwrap_or_default();
        let memory = confirmed::path_for(&data, &vault.root, addon, sink);
        let held = confirmed::load(&memory);
        let offered = host_review::offered(&decl) && !full;
        let window = Window::new(Mode::BeforePush, roots, offered, held.clone());
        let Some(world) = self.world_of(addon, sink) else { return };
        self.sink_marks.review = Some(Box::new(ReviewUi { addon: addon.to_string(), decl, window, finder: Some(finder), full, stage: Stage::Asking, task: None, go: None, problem: None, diff: None, memory, held, world, loading: None }));
    }

    /// The window of a report's "Overwrite in the XWiki…" (XWIKI-179): only the pages the push refused, `keys`.
    pub(crate) fn sink_overwrite_window(&mut self, addon: &str, sink: &str, keys: Vec<String>) {
        if self.sink_marks.review.is_some() {
            return;
        }
        let Ok((decl, _, _)) = self.addons_app.sink_target(addon, sink) else { return };
        if !host_review::offered(&decl) || keys.is_empty() {
            return;
        }
        if self.refuse_for_dialog() {
            return;
        }
        let window = Window::new(Mode::OverwriteOnly, keys, true, BTreeSet::new());
        let Some(world) = self.world_of(addon, sink) else { return };
        if let Err(why) = self.save_open_notes() {
            return self.toast(why);
        }
        self.sink_marks.review = Some(Box::new(ReviewUi {
            addon: addon.to_string(),
            decl,
            window,
            finder: None,
            full: false,
            stage: Stage::Asking,
            task: None,
            go: None,
            problem: None,
            diff: None,
            memory: PathBuf::new(),
            held: BTreeSet::new(),
            world,
            loading: None,
        }));
    }

    /// Every frame: the review, its answer, the window, the comparison and the start of the push.
    pub(crate) fn sink_review_tick(&mut self, ctx: &egui::Context) {
        let Some(mut ui) = self.sink_marks.review.take() else { return };
        if self.review_frame(ctx, &mut ui) {
            self.sink_marks.review = Some(ui);
        }
    }

    /// A push ended: a window that waits for it comes back when pages moved (`stale`, EXT-329), else it is done.
    pub(crate) fn sink_review_pushed(&mut self, key: &str, stale: &[String]) {
        let Some(mut ui) = self.sink_marks.review.take() else { return };
        if ui.stage != Stage::Pushing || key_of(&ui.addon, &ui.decl.id) != key {
            self.sink_marks.review = Some(ui);
            return;
        }
        if stale.is_empty() || self.world_of(&ui.addon, &ui.decl.id).as_ref() != Some(&ui.world) {
            return;
        }
        if ui.window.mode() == Mode::BeforePush {
            let (mine, Some(vault)) = (settings::read(&self.vdata.settings, &ui.addon, &ui.decl.id), self.vault.as_ref()) else { return };
            ui.finder = Finder::new(vault, &self.vdata.settings, &mine, &ui.decl).map(Arc::new);
        }
        ui.window.changed(stale);
        refresh_diff(&mut ui);
        ui.stage = Stage::Shown;
        self.sink_marks.review = Some(ui);
    }

    fn review_frame(&mut self, ctx: &egui::Context, ui: &mut ReviewUi) -> bool {
        if ui.stage == Stage::Pushing {
            return true;
        }
        if self.world_of(&ui.addon, &ui.decl.id).as_ref() != Some(&ui.world) {
            // another vault, or the sink's address, home folder or rules changed since the window was made: what was confirmed was for another target (XWIKI-184)
            self.toast("The vault or the settings of the sink changed while the window before publishing was open: nothing was written or sent".to_string());
            return false;
        }
        let polled = poll(ui);
        let step = {
            let Some(vault) = self.vault.as_ref() else { return false };
            let finder = ui.finder.clone();
            let src = |k: &str| finder.as_ref().map(|f| f.links_of(vault, k)).unwrap_or_default();
            decide(ctx, ui, &src, polled)
        };
        match step {
            Step::Keep => true,
            Step::Close => false,
            Step::Spawn(keys, mark, review) => {
                if let Err(why) = self.save_open_notes() {
                    ui.problem = Some(why.clone());
                    if review {
                        // (a page that cannot be loaded does not end the review)
                        if ui.loading.take().is_none() {
                            ui.window.review_failed(why);
                        }
                    } else {
                        ui.stage = Stage::Shown;
                        ui.go = None;
                    }
                    return true;
                }
                self.spawn(ui, keys, mark, review);
                ctx.request_repaint();
                true
            }
            Step::Launch(go) => self.launch(ui, go),
        }
    }

    /// Starts a task: a review of `keys` (`review`), or only the hashes of the plan with the marks of `mark` in memory.
    fn spawn(&mut self, ui: &mut ReviewUi, keys: Vec<String>, mark: Vec<String>, review: bool) {
        let fail = |ui: &mut ReviewUi, why: String| {
            // a page whose texts were asked for alone that cannot be loaded does not end the review: the window says so and the page stays unticked
            let loading = ui.loading.take().is_some();
            if review && !loading {
                ui.window.review_failed(why);
            } else {
                ui.problem = Some(why);
            }
            if !review {
                ui.stage = Stage::Shown;
                ui.go = None;
            }
        };
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let (addon, decl) = (ui.addon.clone(), ui.decl.clone());
        let Ok((_, helper, caps)) = self.addons_app.sink_target(&addon, &decl.id) else { return fail(ui, "the add-on is not there".into()) };
        let Some(data_root) = crate::userdirs::data_dir() else { return fail(ui, "this computer has no data folder".into()) };
        let (run_id, dirs) = RunDirs::new(&data_root, &addon, &decl.id);
        let read = vec![dirs.input(), writeback::state_path(&root, &addon, &decl.id)];
        let launcher = match self.addons_app.sink_launcher(&addon, helper, caps, read, vec![dirs.output()]) {
            Ok(l) => l,
            Err(e) => return fail(ui, format!("{} cannot be started: {e}", decl.name)),
        };
        let (mine, vault_settings, cache, ctx) = (settings::read(&self.vdata.settings, &addon, &decl.id), self.vdata.settings.clone(), self.sink_marks.doc_cache(), self.ctx.clone());
        let asked = keys.clone();
        let job = self.busy.spawn_cancellable(
            REVIEW.with(&key_of(&addon, &decl.id)),
            format!("Looking at what {} has…", decl.name),
            move |cancel| {
                let vault = Vault::open(&root).map_err(|e| Failed::Plan(format!("could not open {}: {e}", root.display())))?;
                let property = decl.note_property.clone().unwrap_or_default();
                let overlay: HashMap<PathBuf, String> = mark.iter().filter_map(|k| vault.notes.get(&PathBuf::from(k)).map(|n| (PathBuf::from(k), links::marked(&n.text, &property)))).collect();
                let make = super::sink_marks::cached_make(&cache, crate::actions::sink::render_version());
                let docs = choose::Docs { make: Some(&make), render_version: &crate::actions::sink::render_version(), overlay: Some(&overlay) };
                let built = choose::build_with(&vault, &vault_settings, &mine, &decl, &crate::actions::sink::render, docs, &mut HashCache::default()).map_err(Failed::Plan)?;
                let mut hashes = built.plan.note_hashes();
                hashes.retain(|k, _| keys.contains(k));
                let left_out: Vec<(String, String)> = built.plan.left_out.iter().filter(|l| keys.contains(&l.key)).map(|l| (l.key.clone(), l.reason.clone())).collect();
                if !review {
                    return Ok(Done { keys, reviewed: None, hashes, left_out });
                }
                let notes = built.plan.note_keys();
                let ask: Vec<String> = keys.iter().filter(|k| notes.contains(*k)).cloned().collect();
                let job = host_review::Review::new(&addon, decl, mine.values.clone(), root, built.plan, (run_id, dirs), ask);
                Ok(Done { keys, reviewed: Some(host_review::review(launcher, job, cancel)), hashes, left_out })
            },
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        match job {
            Some(job) => ui.task = Some((asked, job)),
            None if review && ui.loading.take().is_none() => ui.window.review_failed("another review is running".into()),
            None if review => ui.problem = Some("another review is running".into()),
            None => ui.problem = Some("another review is running".into()),
        }
        if ui.task.is_none() && !review {
            // nothing was compared, so nothing is sent: the window stays
            ui.stage = Stage::Shown;
            ui.go = None;
        }
    }

    /// Marks the ticked notes through the edit path and starts the push with what was confirmed. `false` when the window is done (the push runs); `true` when it stays
    /// (a note could not be written, the window says which, with the marks made so far named). The confirmed links are remembered only once the push has started.
    fn launch(&mut self, ui: &mut ReviewUi, go: Go) -> bool {
        let property = ui.decl.note_property.clone().unwrap_or_default();
        if let Err(why) = self.save_open_notes().and_then(|()| self.mark_notes(&go.mark, &property)) {
            ui.problem = Some(format!("Nothing was sent: {why}"));
            ui.window.changed(&[]);
            ui.stage = Stage::Shown;
            ui.go = None;
            if let (Some(vault), Some(old)) = (self.vault.as_ref(), ui.finder.as_ref()) {
                let mine = settings::read(&self.vdata.settings, &ui.addon, &ui.decl.id);
                ui.finder = Finder::new(vault, &self.vdata.settings, &mine, &ui.decl).map(Arc::new).or_else(|| Some(old.clone()));
            }
            return true;
        }
        let mut only = if ui.full { None } else { Some(go.only.clone()) };
        if let Some(only) = &mut only {
            // the pages to overwrite are pushed whether or not they are among the notes that go (the window of a report has none that go)
            only.extend(go.overwrite.iter().map(|o| o.key.clone()).filter(|k| !go.only.contains(k)));
        }
        let confirmation = Confirmed { overwrite: go.overwrite.clone(), expect: go.hashes.clone() };
        self.start_sink_push(&ui.addon.clone(), &ui.decl.id.clone(), false, only, Some(confirmation));
        let started = self.addons_app.sinks.pushing(&key_of(&ui.addon, &ui.decl.id)).is_some();
        if started && !ui.memory.as_os_str().is_empty() && !go.remember.is_empty() {
            let still: BTreeSet<(String, String)> = go.plain_now.iter().cloned().collect();
            let kept = confirmed::after(&ui.held, &still, &go.remember);
            if let Err(e) = confirmed::save(&ui.memory, &kept) {
                self.toast(format!("The confirmed links could not be remembered: {e}"));
            }
        }
        ui.stage = Stage::Pushing;
        started
    }

    /// The vault and the sink's settings as they are now, to compare with what a window was made for; none when there is no vault or the sink is gone.
    fn world_of(&self, addon: &str, sink: &str) -> Option<(PathBuf, String)> {
        let root = self.vault.as_ref()?.root.clone();
        self.addons_app.sink_target(addon, sink).ok()?;
        Some((root, serde_json::to_string(&settings::read(&self.vdata.settings, addon, sink)).ok()?))
    }

    /// Writes what is typed and not saved yet, and the settings, as a push does before it reads the vault (XWIKI-184); an error names the notes that could not be written.
    pub(crate) fn save_open_notes(&mut self) -> Result<(), String> {
        self.flush_all();
        self.vdata.save()?;
        let unsaved: Vec<String> = self.notes.iter().filter(|(_, d)| d.dirty).map(|(p, _)| p.display().to_string()).collect();
        if unsaved.is_empty() {
            Ok(())
        } else {
            Err(format!("{} could not be saved, so nothing was sent", unsaved.join(", ")))
        }
    }

    /// Marks the notes `keys` (XWIKI-182). **Every note is checked first**: the text it would have is the note plus the mark and nothing else ([`links::mark_check`]); one that
    /// cannot be marked stops everything before the first write. Then they are written one after the other, each read back from its file; the first that fails stops, and the words name
    /// it and the notes marked so far (ordinary edits that can be undone).
    pub(crate) fn mark_notes(&mut self, keys: &[String], property: &str) -> Result<(), String> {
        for key in keys {
            let text = self.note_text_now(std::path::Path::new(key)).ok_or_else(|| format!("{key} is not there"))?;
            links::mark_check(&text, property).map_err(|why| format!("{key} could not be marked ({why}): nothing was marked"))?;
        }
        let mut done: Vec<&str> = Vec::new();
        for key in keys {
            self.mark_note(&PathBuf::from(key), property)
                .map_err(|why| format!("{key} could not be marked ({why}); marked before it, and kept as edits you can undo: {}", if done.is_empty() { "none".to_string() } else { done.join(", ") }))?;
            done.push(key);
        }
        Ok(())
    }

    /// The text of the note as the window knows it now: its buffer, or the vault's copy.
    fn note_text_now(&self, rel: &std::path::Path) -> Option<String> {
        match self.notes.get(rel) {
            Some(doc) => Some(doc.text.to_string()),
            None => self.vault.as_ref().and_then(|v| v.notes.get(rel)).filter(|n| n.unreadable.is_none()).map(|n| n.text.clone()),
        }
    }

    /// The sink's property `true` in the front matter of the note `rel`, through the edit path (an open buffer, the tree lock, an undo step, the history, the
    /// one write function of `shale-fsio`), and **read back from the file** (XWIKI-182). An error says why.
    pub(crate) fn mark_note(&mut self, rel: &std::path::Path, property: &str) -> Result<(), String> {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return Err("no vault".into()) };
        let expected = self.note_text_now(rel).ok_or("the note is not there or cannot be read")?;
        let made = links::mark_check(&expected, property)?;
        self.edit_note_text(rel, &expected, move |_| Some(made));
        // read back through the vault's own decoder, so a note in another encoding is read as it was written
        let (on_disk, _) = crate::vault::read_note_file(&root.join(rel)).map_err(|e| e.to_string())?;
        if crate::publish_rules::rules::bool_property(&on_disk, property) == Some(true) {
            Ok(())
        } else {
            Err("the file does not say it after the write".into())
        }
    }
}

/// What a frame of the window asks the app to do.
enum Step {
    Keep,
    Close,
    /// start a task: the keys, the notes to mark in memory, and whether it is a review (else only the comparison of the hashes)
    Spawn(Vec<String>, Vec<String>, bool),
    Launch(Go),
}

/// The answer of the task, if it has ended: the keys it was asked for and what it came to.
fn poll(ui: &mut ReviewUi) -> Option<Polled> {
    let (keys, job) = ui.task.take()?;
    match job.try_recv() {
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            ui.task = Some((keys, job));
            None
        }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Some((keys, Err(Failed::Task("the review stopped unexpectedly".into())))),
        Ok(r) => Some((keys, r)),
    }
}

/// The button was pressed: the comparison of the notes that are sent with what was shown, before anything is marked (XWIKI-184). Not while a task runs (a page's texts being
/// loaded, a review on its way): what the button stands for may change in it.
fn press(ui: &mut ReviewUi, src: &dyn LinkSource) -> Option<Step> {
    let go = ui.window.go(src).filter(|_| ui.task.is_none())?;
    let (mark, keys) = (ui.window.to_mark(src), go.sent.clone());
    ui.loading = None;
    ui.go = Some(go);
    ui.stage = Stage::Comparing;
    Some(Step::Spawn(keys, mark, false))
}

/// The answer of a task, and the open diff made again from the page as it is now (a new review may have other texts, XWIKI-183).
fn arrived(ui: &mut ReviewUi, answer: Polled, src: &dyn LinkSource) {
    arrived_in(ui, answer, src);
    refresh_diff(ui);
}

/// The answer of a task: a review goes into the window; the comparison before the marks either lets the push go on or sends the window back to its start.
fn arrived_in(ui: &mut ReviewUi, (keys, done): Polled, src: &dyn LinkSource) {
    if ui.stage == Stage::Comparing {
        match done {
            Ok(d) => {
                let sent = ui.go.as_ref().map(|g| g.sent.clone()).unwrap_or_default();
                let moved = ui.window.moved(&sent, &d.hashes);
                if !moved.is_empty() {
                    ui.window.changed(&moved);
                    ui.problem = Some(format!("{} changed while this window was open: nothing was written; look at it again", moved.join(", ")));
                    ui.go = None;
                    ui.stage = Stage::Shown;
                }
            }
            Err(failed) => {
                ui.problem = Some(format!("the notes could not be compared with what was shown ({}): nothing was written", failed.why()));
                ui.go = None;
                ui.stage = Stage::Shown;
            }
        }
        return;
    }
    if let Some(key) = ui.loading.take() {
        // the texts of one page that were left out of the answer: they replace the page only when it is the page that was shown (XWIKI-183)
        let page = done.ok().and_then(|d| d.reviewed).filter(Reviewed::done).and_then(|r| r.pages.into_iter().find(|p| p.key == key));
        match page {
            Some(p) if ui.window.loaded(p) => ui.diff = diff_of(&ui.window, &key),
            _ => ui.window.changed(&[key]),
        }
        return;
    }
    match done {
        Ok(d) => {
            ui.window.review_arrived(&d.keys, d.reviewed.unwrap_or_else(|| Reviewed::failed("no review")), d.hashes, d.left_out, src);
        }
        // the plan could not be built: nothing can be published, which is no review that failed (XWIKI-186)
        Err(Failed::Plan(why)) => ui.window.plan_failed(why),
        Err(Failed::Task(why)) => {
            ui.window.review_arrived(&keys, Reviewed::failed(why), BTreeMap::new(), Vec::new(), src);
        }
    }
}

/// One frame of the window, with no access to the app: what comes next.
fn decide(ctx: &egui::Context, ui: &mut ReviewUi, src: &dyn LinkSource, polled: Option<Polled>) -> Step {
    if let Some(p) = polled {
        arrived(ui, p, src);
    }
    refresh_diff(ui);
    if ui.stage == Stage::Comparing {
        return match (ui.task.is_some(), ui.go.take()) {
            (false, Some(go)) => Step::Launch(go),
            (_, go) => {
                ui.go = go;
                Step::Keep
            }
        };
    }
    if ui.task.is_none() {
        if let Some(keys) = ui.window.want_review(src) {
            return Step::Spawn(keys, ui.window.to_mark(src), true);
        }
    }
    if ui.stage == Stage::Asking && !ui.window.pending(src) && ui.task.is_none() {
        let l = ui.window.listing(src);
        // (a review that failed is said in the window: the push is not started behind it, XWIKI-186)
        if nothing_to_decide(&l, ui.window.failure().is_some() || ui.window.no_plan().is_some()) {
            return ui.window.go(src).map_or(Step::Close, Step::Launch);
        }
        ui.stage = Stage::Shown;
    }
    if ui.stage != Stage::Shown {
        return Step::Keep;
    }
    let acts = draw(ctx, ui, src);
    for act in acts {
        match act {
            Act::Cancel => return Step::Close,
            Act::Tick(key, on) => ui.problem = ui.window.tick(&key, on, src).err(),
            Act::Overwrite(key, on) => ui.problem = ui.window.tick_overwrite(&key, on, src).err(),
            Act::Confirm(on) => ui.window.confirm_plain(on, src),
            Act::Load(key) if ui.task.is_none() => {
                ui.loading = Some(key.clone());
                return Step::Spawn(vec![key], ui.window.to_mark(src), true);
            }
            Act::Load(_) => {}
            Act::Diff(key) => ui.diff = if ui.diff.as_ref().is_some_and(|d| d.key == key) { None } else { diff_of(&ui.window, &key) },
            Act::Press => {
                if let Some(step) = press(ui, src) {
                    return step;
                }
            }
        }
    }
    Step::Keep
}

/// Whether the push goes on at once, with no window: no link to confirm, no page behind, nothing refused and **no note the plan leaves out** (it is said, XWIKI-192), and a
/// review that did not fail (it is said in the window, the push is not started behind it, XWIKI-186).
fn nothing_to_decide(l: &Listing, review_failed: bool) -> bool {
    l.plain_asked.is_empty() && l.along.is_empty() && l.refused.is_empty() && l.left_out.is_empty() && !review_failed
}

/// The open diff stands for the page as it is now: when the page has other texts than the picture was made from (a new review, a page that moved), the picture is made
/// again from the page, or closed when there is none (XWIKI-183: what is on screen is what the box beside it stands for).
fn refresh_diff(ui: &mut ReviewUi) {
    let Some(d) = &ui.diff else { return };
    let key = d.key.clone();
    let now = ui.window.page(&key).map(|p| (p.remote_text.sha256.clone(), p.new_text.sha256.clone()));
    if now.as_ref() != Some(&d.from) {
        ui.diff = diff_of(&ui.window, &key);
    }
}

/// The side-by-side of the page `key`: the text on the server against the text Shale would write, hidden characters drawn as placeholders (EXT-330).
fn diff_of(window: &Window, key: &str) -> Option<DiffView> {
    let p: &ReviewPage = window.page(key)?;
    let (old, new) = (p.remote_text.text.as_deref()?, p.new_text.text.as_deref()?);
    let (a, b) = (visible(old, MAX_REVIEW_DRAWN_LINE), visible(new, MAX_REVIEW_DRAWN_LINE));
    Some(DiffView { key: key.to_string(), from: (p.remote_text.sha256.clone(), p.new_text.sha256.clone()), rows: diff::side_by_side(&a.text, &b.text), shortened: a.cut || b.cut })
}

/// What a state of a page says in words.
fn state_words(state: &ReviewState) -> &'static str {
    match state {
        ReviewState::New => "new: its page does not exist yet",
        ReviewState::Changed => "changed here since the last push",
        ReviewState::Same => "up to date",
        ReviewState::Refused => "refused",
        ReviewState::Other(_) => "in a state this version does not know",
    }
}

fn shown_line(text: &str) -> String {
    visible(text, shale_source_protocol::MAX_REVIEW_LINE).text
}

fn private_label(l: &Linked) -> &'static str {
    if l.private {
        " (private)"
    } else {
        ""
    }
}

fn draw(ctx: &egui::Context, st: &ReviewUi, src: &dyn LinkSource) -> Vec<Act> {
    let mut acts: Vec<Act> = Vec::new();
    let button = st.window.button(src);
    let title = match st.window.mode() {
        Mode::BeforePush => "Before publishing".to_string(),
        Mode::OverwriteOnly => format!("Overwrite pages in {}", st.decl.name),
    };
    let r = crate::dialog::Dialog::new("sink-review", title).width(760.0).show_with_footer(
        ctx,
        &mut acts,
        |ui, acts| body(ui, st, src, acts),
        |ui, acts| {
            ui.horizontal(|ui| {
                if ui.add_enabled(button.enabled && st.task.is_none(), egui::Button::new(button.label.clone())).clicked() {
                    acts.push(Act::Press);
                }
                if ui.button("Cancel").clicked() {
                    acts.push(Act::Cancel);
                }
            });
        },
    );
    if r.should_close() {
        acts.push(Act::Cancel);
    }
    acts
}

fn body(ui: &mut Ui, st: &ReviewUi, src: &dyn LinkSource, acts: &mut Vec<Act>) {
    let l = st.window.listing(src);
    egui::ScrollArea::vertical().max_height(460.0).auto_shrink([false, true]).show(ui, |ui| {
        if let Some(p) = &st.problem {
            theme::problem(ui, p.clone());
        }
        if let Some(why) = st.window.no_plan() {
            theme::problem(ui, format!("Nothing can be published: {why}"));
        } else if let Some(why) = st.window.failure() {
            theme::problem(ui, format!("The review could not be made: {}. You can still publish; no page is overwritten.", shown_line(why)));
        } else if st.window.pending(src) {
            theme::hint(ui, format!("Checking what {} has…", st.decl.name));
        }
        let unchecked = st.window.unchecked(src);
        if !unchecked.is_empty() {
            theme::problem(ui, format!("{} page(s) are beyond the {} a review is asked about: they are not checked, and no overwrite is offered for them.", unchecked.len(), shale_source_protocol::MAX_REVIEW_PAGES));
        }
        if st.window.mode() == Mode::BeforePush {
            theme::hint(ui, format!("Publishes: {}", st.window.going(src).join(", ")));
        }
        along_section(ui, st, &l.along, acts);
        marking_section(ui, st, &l, acts);
        plain_section(ui, st, &l, src, acts);
        refused_section(ui, st, &l.refused, src, acts);
        left_out_section(ui, &l.left_out);
    });
}

/// The notes the plan leaves out (too big, or refused by the gate), each with its reason: they are not sent and cannot be ticked (XWIKI-192).
fn left_out_section(ui: &mut Ui, left_out: &[(String, String)]) {
    if left_out.is_empty() {
        return;
    }
    ui.separator();
    ui.strong("Not sent");
    for (key, why) in left_out {
        theme::hint(ui, format!("{} is not sent: {}", shown_line(key.rsplit('/').next().unwrap_or(key).trim_end_matches(".md")), shown_line(why)));
    }
}

fn along_section(ui: &mut Ui, st: &ReviewUi, rows: &[crate::sinks::review_window::Row], acts: &mut Vec<Act>) {
    if rows.is_empty() {
        return;
    }
    ui.separator();
    ui.strong("Linked notes whose page is not up to date");
    for row in rows {
        ui.horizontal(|ui| {
            let mut on = row.ticked;
            if ui.checkbox(&mut on, format!("{}{}", row.linked.title, private_label(&row.linked))).changed() {
                acts.push(Act::Tick(row.linked.key.clone(), on));
            }
            ui.label(if row.unchecked { "not checked: more than 200 pages" } else { row.state.as_ref().map_or("checking…", state_words) });
            if st.window.page(&row.linked.key).is_some_and(|p| p.remote_text.text.is_some() || p.new_text.text.is_some()) && ui.small_button("Show changes").clicked() {
                acts.push(Act::Diff(row.linked.key.clone()));
            }
        });
        diff_area(ui, st, &row.linked.key);
    }
}

fn marking_section(ui: &mut Ui, st: &ReviewUi, l: &crate::sinks::review_window::Listing, acts: &mut Vec<Act>) {
    if l.unmarked.is_empty() && l.cannot.is_empty() {
        return;
    }
    ui.separator();
    ui.strong("Linked notes that are not published");
    let property = st.finder.as_ref().map(|f| f.property().to_string()).unwrap_or_default();
    for row in &l.unmarked {
        let mut on = row.ticked;
        let what = format!("{}{}: not marked. Ticking writes “{property}: true” into it and publishes it with this note.", row.linked.title, private_label(&row.linked));
        if ui.checkbox(&mut on, what).changed() {
            acts.push(Act::Tick(row.linked.key.clone(), on));
        }
    }
    for linked in &l.cannot {
        let Standing::Cannot(why) = &linked.standing else { continue };
        ui.label(format!("{}{}: cannot be published, {why}", linked.title, private_label(linked)));
    }
}

fn plain_section(ui: &mut Ui, st: &ReviewUi, l: &crate::sinks::review_window::Listing, src: &dyn LinkSource, acts: &mut Vec<Act>) {
    if !l.plain_asked.is_empty() {
        ui.separator();
        for (from, to) in &l.plain_asked {
            theme::hint(ui, format!("The link to “{}” in “{}” is published as plain text, without a link.", to.title, from.trim_end_matches(".md")));
        }
        let mut on = st.window.plain_line_ticked(src);
        let n = l.plain_asked.len();
        if ui.checkbox(&mut on, format!("Publish {n} link{} as plain text", if n == 1 { "" } else { "s" })).changed() {
            acts.push(Act::Confirm(on));
        }
    }
    if !l.plain_folded.is_empty() {
        egui::CollapsingHeader::new(format!("Confirmed earlier: {} link{} as plain text", l.plain_folded.len(), if l.plain_folded.len() == 1 { "" } else { "s" })).id_salt("sink-review-folded").show(ui, |ui| {
            for (from, to) in &l.plain_folded {
                theme::hint(ui, format!("“{}” in “{}”", to.title, from.trim_end_matches(".md")));
            }
        });
    }
}

fn refused_section(ui: &mut Ui, st: &ReviewUi, keys: &[String], src: &dyn LinkSource, acts: &mut Vec<Act>) {
    if keys.is_empty() {
        return;
    }
    ui.separator();
    ui.strong(format!("Pages {} refuses", st.decl.name));
    for key in keys {
        let Some(p) = st.window.page(key) else { continue };
        let tickable = p.overwrite().is_some() && !st.window.pending(src);
        let mut on = st.window.is_overwrite_ticked(key);
        let words = format!("Overwrite {}", shown_line(&p.reference));
        ui.add_enabled_ui(tickable, |ui| {
            if ui.checkbox(&mut on, words).changed() {
                acts.push(Act::Overwrite(key.clone(), on));
            }
        });
        page_details(ui, st, p, acts);
        if let Some((_, why)) = st.window.taken_back.iter().find(|(k, _)| k == key) {
            theme::problem(ui, format!("Not ticked any more: {why}"));
        }
        diff_area(ui, st, key);
    }
}

/// What the window says of a page whose text is too large to show: it has no tick, and what to do instead (XWIKI-183). The limit is the protocol's.
fn too_large_words() -> String {
    format!("A text over {} KB is too large to show, so this page cannot be overwritten from here: merge the change in the wiki by hand, or make the page smaller.", shale_source_protocol::MAX_REVIEW_TEXT / 1024)
}

fn page_details(ui: &mut Ui, st: &ReviewUi, p: &ReviewPage, acts: &mut Vec<Act>) {
    if let Some(r) = &p.refusal {
        theme::hint(ui, shown_line(&r.why));
    }
    if let Some(r) = &p.remote {
        theme::hint(ui, format!("On {}: version {}, by {}, {}; {} bytes. Shale would write {} bytes.", st.decl.name, shown_line(&r.version), shown_line(&r.author), shown_line(&r.modified), p.remote_text.bytes, p.new_text.bytes));
    }
    if p.remote_text.too_large || p.new_text.too_large {
        theme::problem(ui, too_large_words());
    } else if p.remote_text.text_omitted || p.new_text.text_omitted {
        theme::hint(ui, "The texts were left out of the answer to keep it small. Load them to see the changes; the page can be ticked after that.");
        if ui.small_button("Load the texts").clicked() {
            acts.push(Act::Load(p.key.clone()));
        }
    } else if p.remote_text.text.is_some() && ui.small_button("Show changes").clicked() {
        acts.push(Act::Diff(p.key.clone()));
    }
    for f in &p.files {
        let what = match f.change {
            FileChange::Replaced => "was replaced by somebody there and is overwritten with this page",
            FileChange::Added => "was added by somebody there and stays",
            FileChange::Missing => "is gone from there and is sent again",
            FileChange::Changed => "changed here since it was sent and is sent again",
            FileChange::Unknown => "is there, and whether somebody replaced it cannot be told; it is sent again with this page",
            _ => "is new",
        };
        theme::hint(ui, format!("File {} {what}.", shown_line(&f.name)));
    }
    if p.files_over {
        theme::problem(ui, "this page has more file changes than can be shown here: it cannot be overwritten in this window");
    }
    if st.window.changed_meanwhile.contains(&p.key) {
        theme::problem(ui, "changed while this window was open: shown again");
    }
}

fn diff_area(ui: &mut Ui, st: &ReviewUi, key: &str) {
    let Some(d) = st.diff.as_ref().filter(|d| d.key == key) else { return };
    if d.shortened {
        theme::hint(ui, "shown shortened: a long line was cut");
    }
    theme::hint(ui, "Left: the page there now. Right: what Shale would write.");
    ui.allocate_ui(egui::vec2(ui.available_width(), 260.0), |ui| source_view(ui, &d.rows, None));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sinks::links::Linked;
    use shale_source_protocol::{Refusal, RefusalKind, ReviewRemote, ReviewText, SinkOutcome};

    const H: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";
    const H3: &str = "3333333333333333333333333333333333333333333333333333333333333333";

    fn linked(key: &str, standing: Standing) -> Linked {
        Linked { key: key.into(), title: key.into(), standing, private: false }
    }

    /// `a.md` links to the published `p.md`.
    fn links(k: &str) -> Vec<Linked> {
        if k == "a.md" {
            vec![linked("p.md", Standing::Published)]
        } else {
            Vec::new()
        }
    }

    fn page(key: &str, state: ReviewState, new: (&str, &str)) -> ReviewPage {
        let text = |sha: &str, t: &str| ReviewText { sha256: sha.into(), bytes: t.len() as u64, text: Some(t.into()), ..ReviewText::default() };
        let refused = state == ReviewState::Refused;
        ReviewPage {
            key: key.into(),
            reference: key.into(),
            state,
            refusal: refused.then(|| Refusal { kind: RefusalKind::RemoteChanged, why: "changed".into() }),
            remote: refused.then(|| ReviewRemote { version: "3.2".into(), author: "ada".into(), modified: "m".into() }),
            remote_text: if refused { text(H, "Guide\n\nold") } else { ReviewText::default() },
            new_text: text(new.0, new.1),
            files: Vec::new(),
            files_over: false,
        }
    }

    fn ui(mode: Mode, roots: &[&str]) -> ReviewUi {
        let decl: SinkDecl = serde_json::from_value(serde_json::json!({"id": "push", "name": "Test sink", "push_label": "Push", "review": true})).unwrap();
        let window = Window::new(mode, roots.iter().map(|r| r.to_string()).collect(), true, BTreeSet::new());
        ReviewUi {
            addon: "x".into(),
            decl,
            window,
            finder: None,
            full: false,
            stage: Stage::Shown,
            task: None,
            go: None,
            problem: None,
            diff: None,
            memory: PathBuf::new(),
            held: BTreeSet::new(),
            world: (PathBuf::new(), String::new()),
            loading: None,
        }
    }

    /// The review of what the window wants now arrives, with `pages` and the hashes of their notes.
    fn review(ui: &mut ReviewUi, pages: Vec<ReviewPage>, hashes: &[(&str, &str)]) {
        let keys = ui.window.want_review(&links).expect("a review is wanted");
        let reviewed = Reviewed { outcome: SinkOutcome::Done, summary: String::new(), pages, dropped: Vec::new() };
        let done = Done { keys: keys.clone(), reviewed: Some(reviewed), hashes: hashes.iter().map(|(k, h)| (k.to_string(), h.to_string())).collect(), left_out: Vec::new() };
        arrived(ui, (keys, Ok(done)), &links);
    }

    fn compared(ui: &mut ReviewUi, keys: Vec<String>, hashes: &[(&str, &str)]) {
        let done = Done { keys: keys.clone(), reviewed: None, hashes: hashes.iter().map(|(k, h)| (k.to_string(), h.to_string())).collect(), left_out: Vec::new() };
        arrived(ui, (keys, Ok(done)), &links);
    }

    fn spawned(step: Option<Step>) -> Vec<String> {
        match step {
            Some(Step::Spawn(keys, _, false)) => keys,
            _ => panic!("the comparison was not started"),
        }
    }

    // spec: XWIKI-184, XWIKI-189
    #[test]
    fn xwiki_184_pressing_with_a_published_linked_note_that_does_not_go_compares_what_is_sent_and_goes_on() {
        let mut u = ui(Mode::BeforePush, &["a.md"]);
        review(&mut u, vec![page("a.md", ReviewState::Changed, (H2, "Guide\n\nnew")), page("p.md", ReviewState::Same, (H2, "x"))], &[("a.md", "h-a"), ("p.md", "h-p")]);
        u.window.confirm_plain(true, &links);
        let keys = spawned(press(&mut u, &links));
        assert_eq!(keys, ["a.md"], "p is linked and published and does not go: its hash is not compared");
        assert!(u.stage == Stage::Comparing && u.go.is_some());
        compared(&mut u, keys.clone(), &[("a.md", "h-a")]);
        assert!(u.stage == Stage::Comparing && u.go.is_some(), "nothing moved: the push goes on");
        // the same press, and a note that is sent changed meanwhile: the window is back at its start, nothing was written
        let mut u = ui(Mode::BeforePush, &["a.md"]);
        review(&mut u, vec![page("a.md", ReviewState::Changed, (H2, "x")), page("p.md", ReviewState::Same, (H2, "x"))], &[("a.md", "h-a"), ("p.md", "h-p")]);
        u.window.confirm_plain(true, &links);
        let keys = spawned(press(&mut u, &links));
        compared(&mut u, keys, &[("a.md", "h-other")]);
        assert!(u.stage == Stage::Shown && u.go.is_none() && u.problem.as_deref().is_some_and(|p| p.contains("a.md changed")), "{:?}", u.problem);
    }

    // spec: XWIKI-184, XWIKI-189
    #[test]
    fn xwiki_184_the_window_of_a_report_compares_the_ticked_pages_and_the_push_gets_their_hashes() {
        let mut u = ui(Mode::OverwriteOnly, &["a.md", "p.md"]);
        review(&mut u, vec![page("a.md", ReviewState::Refused, (H2, "x")), page("p.md", ReviewState::Refused, (H2, "x"))], &[("a.md", "h-a"), ("p.md", "h-p")]);
        u.window.tick_overwrite("a.md", true, &links).unwrap();
        let keys = spawned(press(&mut u, &links));
        assert_eq!(keys, ["a.md"], "the pages to overwrite are what is sent, though no note goes");
        assert_eq!(u.go.as_ref().unwrap().hashes.keys().collect::<Vec<_>>(), ["a.md"], "the push has a note hash to compare");
        compared(&mut u, keys, &[("a.md", "h-a")]);
        assert!(u.stage == Stage::Comparing && u.go.is_some(), "it goes on");
    }

    // spec: XWIKI-179
    #[test]
    fn xwiki_179_a_page_that_cannot_be_loaded_does_not_stay_loading_and_is_shown_anew() {
        let mut u = ui(Mode::OverwriteOnly, &["a.md"]);
        review(&mut u, vec![page("a.md", ReviewState::Refused, (H2, "x"))], &[("a.md", "h-a")]);
        u.window.tick_overwrite("a.md", true, &links).unwrap();
        u.loading = Some("a.md".into());
        // the load ended with nothing: `loading` is gone, the page is shown anew and its tick is taken back
        arrived(&mut u, (vec!["a.md".into()], Err(Failed::Task("no".into()))), &links);
        assert!(u.loading.is_none() && !u.window.is_overwrite_ticked("a.md"));
        review(&mut u, vec![page("a.md", ReviewState::Refused, (H2, "x"))], &[("a.md", "h-a")]);
        u.window.tick_overwrite("a.md", true, &links).unwrap();
        let keys = spawned(press(&mut u, &links));
        assert!(u.loading.is_none() && keys == ["a.md"], "a comparison starts with no page marked as loading");
    }

    // spec: XWIKI-192
    #[test]
    fn xwiki_192_a_note_the_plan_leaves_out_is_said_in_the_window_and_the_push_is_not_started_behind_it() {
        let mut u = ui(Mode::BeforePush, &["a.md", "big.md"]);
        let keys = u.window.want_review(&links).unwrap();
        assert_eq!(keys, ["a.md", "big.md", "p.md"]);
        let reviewed = Reviewed { outcome: SinkOutcome::Done, summary: String::new(), pages: vec![page("a.md", ReviewState::Same, (H2, "x")), page("p.md", ReviewState::Same, (H2, "x"))], dropped: Vec::new() };
        let done = Done { keys: keys.clone(), reviewed: Some(reviewed), hashes: BTreeMap::new(), left_out: vec![("big.md".to_string(), "too big: 11 MB is over the limit of 10 MB".to_string())] };
        arrived(&mut u, (keys, Ok(done)), &links);
        // the break: pass `Vec::new()` instead of `d.left_out` to `review_arrived` in `arrived_in` and the note is not said, and it goes
        let l = u.window.listing(&links);
        assert_eq!(l.left_out, [("big.md".to_string(), "too big: 11 MB is over the limit of 10 MB".to_string())]);
        assert!(!nothing_to_decide(&l, false), "this alone opens the window: nothing else is to decide");
        assert!(nothing_to_decide(&Listing::default(), false) && !nothing_to_decide(&Listing::default(), true));
        // the review of the smaller set follows (it is the only one more), and then the window is stable
        review(&mut u, vec![page("a.md", ReviewState::Same, (H2, "x")), page("p.md", ReviewState::Same, (H2, "x"))], &[("a.md", "h-a")]);
        assert!(u.window.want_review(&links).is_none());
        assert_eq!(u.window.going(&links), ["a.md"]);
        assert!(!nothing_to_decide(&u.window.listing(&links), false), "still said: the list is sticky until a note changes");
        // every note that goes is left out: nothing goes, the button is off and says 0
        let mut none = ui(Mode::BeforePush, &["big.md"]);
        let keys = none.window.want_review(&links).unwrap();
        let done = Done {
            keys: keys.clone(),
            reviewed: Some(Reviewed { outcome: SinkOutcome::Done, summary: String::new(), pages: Vec::new(), dropped: Vec::new() }),
            hashes: BTreeMap::new(),
            left_out: vec![("big.md".to_string(), "too big".to_string())],
        };
        arrived(&mut none, (keys, Ok(done)), &links);
        assert!(none.window.want_review(&links).is_none(), "nothing is asked about: no review");
        let b = none.window.button(&links);
        assert!(!b.enabled && b.label == "Publish 0 pages" && press(&mut none, &links).is_none());
    }

    // spec: XWIKI-183
    #[test]
    fn xwiki_183_the_words_for_a_text_too_large_to_show_give_the_limit_of_the_protocol_and_what_to_do() {
        let words = too_large_words();
        assert!(words.contains(&format!("{} KB", shale_source_protocol::MAX_REVIEW_TEXT / 1024)) && words.contains("cannot be overwritten from here"), "{words}");
        assert!(words.contains("by hand") && words.contains("smaller"), "{words}");
    }

    // spec: XWIKI-183
    #[test]
    fn xwiki_183_the_open_diff_is_made_again_after_a_new_review_and_closed_when_the_page_is_gone() {
        let mut u = ui(Mode::OverwriteOnly, &["a.md"]);
        review(&mut u, vec![page("a.md", ReviewState::Refused, (H2, "Guide\n\nnew"))], &[("a.md", "h-a")]);
        u.diff = diff_of(&u.window, "a.md");
        let shows = |u: &ReviewUi, text: &str| u.diff.as_ref().is_some_and(|d| d.rows.iter().any(|r| r.right.as_ref().is_some_and(|(_, spans)| spans.iter().any(|s| s.text.contains(text)))));
        assert!(shows(&u, "new"));
        // a second review: Shale would write other text now
        u.window.changed(&[]);
        review(&mut u, vec![page("a.md", ReviewState::Refused, (H3, "Guide\n\nnewer"))], &[("a.md", "h-a")]);
        assert!(shows(&u, "newer") && u.diff.as_ref().unwrap().from.1 == H3, "what is on screen is the text the box beside it stands for");
        // changed(): the page is not there until the next review, and the picture goes
        u.window.changed(&["a.md".to_string()]);
        refresh_diff(&mut u);
        assert!(u.diff.is_none());
    }
}
