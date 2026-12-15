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
use crate::sinks::review_window::{Go, LinkSource, Mode, Window};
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

/// What a review task came to: the keys it was asked for, the add-on's answer (none for a comparison alone) and the hashes of the plan it was made from.
struct Done {
    keys: Vec<String>,
    reviewed: Option<Reviewed>,
    hashes: BTreeMap<String, String>,
}

type Task = busy::Job<Result<Done, String>>;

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

/// The two texts of one page side by side (EXT-322: hidden characters are drawn as placeholders, a cut line says so).
struct DiffView {
    key: String,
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
}

/// What the person did in a frame.
enum Act {
    Tick(String, bool),
    Overwrite(String, bool),
    Confirm(bool),
    Diff(String),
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
        self.sink_marks.review = Some(Box::new(ReviewUi { addon: addon.to_string(), decl, window, finder: Some(finder), full, stage: Stage::Asking, task: None, go: None, problem: None, diff: None, memory, held }));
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
        let window = Window::new(Mode::OverwriteOnly, keys, true, BTreeSet::new());
        self.sink_marks.review =
            Some(Box::new(ReviewUi { addon: addon.to_string(), decl, window, finder: None, full: false, stage: Stage::Asking, task: None, go: None, problem: None, diff: None, memory: PathBuf::new(), held: BTreeSet::new() }));
    }

    /// Every frame: the review, its answer, the window, the comparison and the start of the push.
    pub(crate) fn sink_review_tick(&mut self, ctx: &egui::Context) {
        let Some(mut ui) = self.sink_marks.review.take() else { return };
        if self.review_frame(ctx, &mut ui) {
            self.sink_marks.review = Some(ui);
        }
    }

    /// A push ended: a window that waits for it comes back when pages moved (`stale`, EXT-321), else it is done.
    pub(crate) fn sink_review_pushed(&mut self, key: &str, stale: &[String]) {
        let Some(mut ui) = self.sink_marks.review.take() else { return };
        if ui.stage != Stage::Pushing || key_of(&ui.addon, &ui.decl.id) != key {
            self.sink_marks.review = Some(ui);
            return;
        }
        if stale.is_empty() {
            return;
        }
        let (mine, Some(vault)) = (settings::read(&self.vdata.settings, &ui.addon, &ui.decl.id), self.vault.as_ref()) else { return };
        ui.finder = Finder::new(vault, &self.vdata.settings, &mine, &ui.decl).map(Arc::new);
        ui.window.changed(stale);
        ui.stage = Stage::Shown;
        self.sink_marks.review = Some(ui);
    }

    fn review_frame(&mut self, ctx: &egui::Context, ui: &mut ReviewUi) -> bool {
        if ui.stage == Stage::Pushing {
            return true;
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
            if review {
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
            "Looking at what the XWiki has…",
            move |cancel| {
                let vault = Vault::open(&root).map_err(|e| format!("could not open {}: {e}", root.display()))?;
                let property = decl.note_property.clone().unwrap_or_default();
                let overlay: HashMap<PathBuf, String> = mark.iter().filter_map(|k| vault.notes.get(&PathBuf::from(k)).map(|n| (PathBuf::from(k), links::marked(&n.text, &property)))).collect();
                let make = super::sink_marks::cached_make(&cache, crate::actions::sink::render_version());
                let docs = choose::Docs { make: Some(&make), render_version: &crate::actions::sink::render_version(), overlay: Some(&overlay) };
                let built = choose::build_with(&vault, &vault_settings, &mine, &decl, &crate::actions::sink::render, docs, &mut HashCache::default())?;
                let mut hashes = built.plan.note_hashes();
                hashes.retain(|k, _| keys.contains(k));
                if !review {
                    return Ok(Done { keys, reviewed: None, hashes });
                }
                let notes = built.plan.note_keys();
                let ask: Vec<String> = keys.iter().filter(|k| notes.contains(*k)).cloned().collect();
                let job = host_review::Review::new(&addon, decl, mine.values.clone(), root, built.plan, (run_id, dirs), ask);
                Ok(Done { keys, reviewed: Some(host_review::review(launcher, job, cancel)), hashes })
            },
            move || {
                if let Some(c) = ctx {
                    c.request_repaint();
                }
            },
        );
        match job {
            Some(job) => ui.task = Some((asked, job)),
            None if review => ui.window.review_failed("another review is running".into()),
            None => ui.problem = Some("another review is running".into()),
        }
        if ui.task.is_none() && !review {
            // nothing was compared, so nothing is sent: the window stays
            ui.stage = Stage::Shown;
            ui.go = None;
        }
    }

    /// Marks the ticked notes through the edit path, remembers the confirmed links and starts the push. `false` when the window is done (the push runs or a mark failed).
    fn launch(&mut self, ui: &mut ReviewUi, go: Go) -> bool {
        let property = ui.decl.note_property.clone().unwrap_or_default();
        if let Err(why) = self.mark_notes(&go.mark, &property) {
            self.toast(format!("Nothing was sent: {why}"));
            return false;
        }
        if !ui.memory.as_os_str().is_empty() && !go.remember.is_empty() {
            let still: BTreeSet<(String, String)> = go.plain_now.iter().cloned().collect();
            let kept = confirmed::after(&ui.held, &still, &go.remember);
            if let Err(e) = confirmed::save(&ui.memory, &kept) {
                self.toast(format!("The confirmed links could not be remembered: {e}"));
            }
        }
        let only = if ui.full { None } else { Some(go.only.clone()) };
        let confirmation = Confirmed { overwrite: go.overwrite, expect: go.hashes };
        self.start_sink_push(&ui.addon.clone(), &ui.decl.id.clone(), false, only, Some(confirmation));
        let started = self.addons_app.sinks.pushing(&key_of(&ui.addon, &ui.decl.id)).is_some();
        ui.stage = Stage::Pushing;
        started
    }

    /// Marks the notes `keys` one after the other (XWIKI-182): the first that cannot be marked **stops everything**, before anything is sent, and the words name it and say how many
    /// marks before it stay (ordinary edits that can be undone).
    pub(crate) fn mark_notes(&mut self, keys: &[String], property: &str) -> Result<(), String> {
        for (i, key) in keys.iter().enumerate() {
            self.mark_note(&PathBuf::from(key), property).map_err(|why| format!("{key} could not be marked ({why}); the {i} mark(s) before it stay, they are edits you can undo"))?;
        }
        Ok(())
    }

    /// The sink's property `true` in the front matter of the note `rel`, through the edit path (an open buffer, the tree lock, an undo step, the history, the
    /// one write function of `shale-fsio`), and **read back from the file** (XWIKI-182). An error says why.
    pub(crate) fn mark_note(&mut self, rel: &std::path::Path, property: &str) -> Result<(), String> {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return Err("no vault".into()) };
        let expected = match self.notes.get(rel) {
            Some(doc) => doc.text.to_string(),
            None => self.vault.as_ref().and_then(|v| v.notes.get(rel)).map(|n| n.text.clone()).ok_or("the note is not there")?,
        };
        let name = property.to_string();
        self.edit_note_text(rel, &expected, move |t| Some(links::marked(t, &name)));
        let on_disk = crate::fsutil::read_to_string(root.join(rel)).map_err(|e| e.to_string())?;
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
fn poll(ui: &mut ReviewUi) -> Option<(Vec<String>, Result<Done, String>)> {
    let (keys, job) = ui.task.take()?;
    match job.try_recv() {
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            ui.task = Some((keys, job));
            None
        }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => Some((keys, Err("the review stopped unexpectedly".into()))),
        Ok(r) => Some((keys, r)),
    }
}

/// The answer of a task: a review goes into the window; the comparison before the marks either lets the push go on or sends the window back to its start.
fn arrived(ui: &mut ReviewUi, (keys, done): (Vec<String>, Result<Done, String>), src: &dyn LinkSource) {
    if ui.stage == Stage::Comparing {
        match done {
            Ok(d) => {
                let moved = ui.window.moved(&d.hashes);
                if !moved.is_empty() {
                    ui.window.changed(&moved);
                    ui.problem = Some(format!("{} changed while this window was open: nothing was written; look at it again", moved.join(", ")));
                    ui.go = None;
                    ui.stage = Stage::Shown;
                }
            }
            Err(why) => {
                ui.problem = Some(format!("the notes could not be compared with what was shown ({why}): nothing was written"));
                ui.go = None;
                ui.stage = Stage::Shown;
            }
        }
        return;
    }
    match done {
        Ok(d) => {
            ui.window.review_arrived(&d.keys, d.reviewed.unwrap_or_else(|| Reviewed::failed("no review")), d.hashes, src);
        }
        Err(why) => {
            ui.window.review_arrived(&keys, Reviewed::failed(why), BTreeMap::new(), src);
        }
    }
}

/// One frame of the window, with no access to the app: what comes next.
fn decide(ctx: &egui::Context, ui: &mut ReviewUi, src: &dyn LinkSource, polled: Option<(Vec<String>, Result<Done, String>)>) -> Step {
    if let Some(p) = polled {
        arrived(ui, p, src);
    }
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
        if l.plain_asked.is_empty() && l.along.is_empty() && l.refused.is_empty() {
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
            Act::Confirm(on) => ui.window.confirm_plain(on),
            Act::Diff(key) => ui.diff = if ui.diff.as_ref().is_some_and(|d| d.key == key) { None } else { diff_of(&ui.window, &key) },
            Act::Press => {
                let Some(go) = ui.window.go(src) else { continue };
                let (mark, keys) = (ui.window.to_mark(src), go.only.clone());
                ui.go = Some(go);
                ui.stage = Stage::Comparing;
                return Step::Spawn(keys, mark, false);
            }
        }
    }
    Step::Keep
}

/// The side-by-side of the page `key`: the text on the server against the text Shale would write, hidden characters drawn as placeholders (EXT-322).
fn diff_of(window: &Window, key: &str) -> Option<DiffView> {
    let p: &ReviewPage = window.page(key)?;
    let (old, new) = (p.remote_text.text.as_deref()?, p.new_text.text.as_deref()?);
    let (a, b) = (visible(old, MAX_REVIEW_DRAWN_LINE), visible(new, MAX_REVIEW_DRAWN_LINE));
    Some(DiffView { key: key.to_string(), rows: diff::side_by_side(&a.text, &b.text), shortened: a.cut || b.cut })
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
        Mode::BeforePush => "Before publishing",
        Mode::OverwriteOnly => "Overwrite pages in the XWiki",
    };
    let r = crate::dialog::Dialog::new("sink-review", title).width(760.0).show_with_footer(
        ctx,
        &mut acts,
        |ui, acts| body(ui, st, src, acts),
        |ui, acts| {
            ui.horizontal(|ui| {
                if ui.add_enabled(button.enabled, egui::Button::new(button.label.clone())).clicked() {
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
        if let Some(why) = st.window.failure() {
            theme::problem(ui, format!("The review could not be made: {}. You can still publish; no page is overwritten.", shown_line(why)));
        } else if st.window.pending(src) {
            theme::hint(ui, "Checking what the XWiki has…");
        }
        if st.window.mode() == Mode::BeforePush {
            theme::hint(ui, format!("Publishes: {}", st.window.going(src).join(", ")));
        }
        along_section(ui, st, &l.along, acts);
        marking_section(ui, st, &l, acts);
        plain_section(ui, st, &l, acts);
        refused_section(ui, st, &l.refused, src, acts);
    });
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
            ui.label(row.state.as_ref().map_or("checking…", state_words));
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

fn plain_section(ui: &mut Ui, st: &ReviewUi, l: &crate::sinks::review_window::Listing, acts: &mut Vec<Act>) {
    if !l.plain_asked.is_empty() {
        ui.separator();
        for (from, to) in &l.plain_asked {
            theme::hint(ui, format!("The link to “{}” in “{}” is published as plain text, without a link.", to.title, from.trim_end_matches(".md")));
        }
        let mut on = st.window.plain_confirmed();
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
    ui.strong("Pages the XWiki refuses");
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

fn page_details(ui: &mut Ui, st: &ReviewUi, p: &ReviewPage, acts: &mut Vec<Act>) {
    if let Some(r) = &p.refusal {
        theme::hint(ui, shown_line(&r.why));
    }
    if let Some(r) = &p.remote {
        theme::hint(ui, format!("In the XWiki: version {}, by {}, {}; {} bytes. Shale would write {} bytes.", shown_line(&r.version), shown_line(&r.author), shown_line(&r.modified), p.remote_text.bytes, p.new_text.bytes));
    }
    if p.remote_text.too_large || p.new_text.too_large || p.remote_text.text_omitted || p.new_text.text_omitted {
        theme::problem(ui, "too large to show: you overwrite it without seeing the changes");
    } else if p.remote_text.text.is_some() && ui.small_button("Show changes").clicked() {
        acts.push(Act::Diff(p.key.clone()));
    }
    for f in &p.files {
        let what = match f.change {
            FileChange::Replaced => "was replaced by somebody in the XWiki and is overwritten with this page",
            FileChange::Added => "was added by somebody in the XWiki and stays",
            FileChange::Missing => "is gone from the XWiki and is sent again",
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
    theme::hint(ui, "Left: the page in the XWiki now. Right: what Shale would write.");
    ui.allocate_ui(egui::vec2(ui.available_width(), 260.0), |ui| source_view(ui, &d.rows, None));
}
