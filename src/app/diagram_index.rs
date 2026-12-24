//! The links and texts of diagrams in the window (EXT-363, DRAW-016, #1439). **View only: nothing here reads a diagram for any other reason than to hash or copy it for the add-on's index, and
//! nothing writes, moves or removes a file of the vault.** The one sub-state of the window ([`DiagramIndexer`], `ShaleApp::diagram_index`) that keeps the index of the diagrams of the add-ons'
//! file formats current and hands it to the vault ([`Vault::put_diagrams`]), where backlinks, the graph, the Outgoing panel and the search read it like the links of a drawing.
//!
//! **A frame that has nothing to do costs a comparison.** The registry of the formats is made again only when the installed add-ons or the switched-on list changed (the vault learns the
//! suffixes then); a plan is made only when the vault's `diagram_epoch` (a candidate came, went or changed its time) or the registry moved. A vault with no candidate starts no thread, no helper and
//! hashes nothing.
//!
//! **A plan** lists the candidates of the vault in the order the person needs them (the diagrams that are open first), starts the first step (`extension::diagram::index_cache`: on a thread, the
//! cache file is read, each file is looked at with no link followed, hashed only when its size and time are not those of the cache, and the cache asked) and gives the vault what the cache knows
//! at once, so a start of Shale with nothing changed asks no add-on. What the cache does not know goes to the add-on's worker as a run, in small batches, one batch between the calls of the open
//! diagrams (`extension::diagram`); the window is woken once for each finished batch and takes it in at its next frame. A new plan (a file changed, an add-on switched) replaces the running one
//! and keeps what was learned; an entry stays in the vault until its new index arrives, so nothing flickers. The same file under two names is asked once. Leaving the vault or ending Shale drops the
//! running work (it is cancelled) and the cache is written from a short thread.
//!
//! **An add-on that is off** keeps the index it had (when the cache knows it) for the rename message only; its diagrams are in no backlink, graph, list of links or search.

use super::{ShaleApp, View};
use crate::chat::Waker;
use crate::extension::app::AddonsApp;
use crate::extension::diagram::index_cache::{self, Cached, Pending, Prepare, PrepareInput, Prepared, Shared, TextKey, Want};
use crate::extension::diagram::{Diagrams, Formats, IndexEvent, IndexFile, IndexJob, IndexOutcome};
use crate::vault::{Found, LinkUpdate, Vault};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The most names of diagrams that the message of a rename lists; the rest is counted.
const LISTED: usize = 5;
/// The most characters of the reason a file failed.
const WHY_CHARS: usize = 1000;

/// What the registry of the formats was made for.
struct Registry {
    /// The vault (its `uid`) whose suffixes it gave.
    vault: u64,
    generation: u64,
    enabled: Vec<String>,
    formats: Arc<Formats>,
}

/// A run at one add-on, with the add-on and version its answers are cached under.
struct Running {
    job: IndexJob,
    /// The key of the format (`<addon>/<id>`).
    format: String,
    addon: String,
    version: String,
}

/// The index of the diagrams of the window (a sub-state of `ShaleApp`, not more fields on it).
#[derive(Default)]
pub struct DiagramIndexer {
    registry: Option<Registry>,
    /// Moves whenever the registry is made again.
    registry_id: u64,
    /// The vault (its `uid`) everything below is for.
    vault: Option<u64>,
    /// What the last plan was made for: the vault, its `diagram_epoch` and the registry.
    planned: Option<(u64, u64, u64)>,
    /// The folder of the add-ons' data and the waker of the window, taken at the first tick of a vault.
    env: Option<(PathBuf, Waker)>,
    /// The service with a worker of its own for each add-on, made with the first run. **Apart from the tabs' service on purpose:** an index run must never delay a page of an open diagram.
    diagrams: Option<Diagrams>,
    cache: Option<Shared>,
    prepare: Option<Prepare>,
    jobs: Vec<Running>,
    /// The files that wait for the answer of a run, by what the answer is kept under.
    in_flight: HashMap<TextKey, Vec<PathBuf>>,
    /// What is known of each diagram.
    results: HashMap<PathBuf, Cached>,
    /// Whether the add-on of each diagram is on.
    usable: HashMap<PathBuf, bool>,
    /// The diagrams whose result or state changed since the vault was told.
    touched: HashSet<PathBuf>,
    /// Something was under way: the cache is written when it ends.
    busy: bool,
}

impl DiagramIndexer {
    /// The vault was left, or another one was opened: what runs is cancelled and dropped (the helper ends when it is idle), the cache is written, and nothing of the vault is kept.
    pub(crate) fn stop(&mut self) {
        if self.vault.is_none() {
            return;
        }
        if let Some(cache) = &self.cache {
            index_cache::flush_later(cache);
        }
        *self = DiagramIndexer { registry: self.registry.take(), registry_id: self.registry_id, ..DiagramIndexer::default() };
    }

    /// Something runs: the first step or a run at an add-on.
    fn active(&self) -> bool {
        self.prepare.is_some() || !self.jobs.is_empty()
    }

    /// The registry of the formats, made again when the installed add-ons, the switched-on list or the vault changed; the vault learns the suffixes the formats claim.
    fn registry(&mut self, v: &mut Vault, addons: &AddonsApp, enabled: &[String]) {
        let generation = addons.installed_generation();
        if self.registry.as_ref().is_some_and(|r| r.vault == v.uid && r.generation == generation && r.enabled == enabled) {
            return;
        }
        let disabled = self.diagrams.as_ref().map(|d| d.disabled().clone()).unwrap_or_default();
        let formats = Arc::new(addons.file_formats(enabled, &disabled));
        v.set_diagram_suffixes(formats.suffixes());
        self.registry_id += 1;
        self.registry = Some(Registry { vault: v.uid, generation, enabled: enabled.to_vec(), formats });
    }

    /// Whether the diagrams must be looked at again: another vault, a candidate that came, went or changed, or other formats.
    fn needs_plan(&self, v: &Vault) -> bool {
        self.vault != Some(v.uid) || self.planned != Some((v.uid, v.diagram_epoch(), self.registry_id))
    }

    /// One frame of work: a new plan when it is needed, then what the first step and the runs have to say.
    fn step(&mut self, v: &mut Vault, data_root: &Path, open: Vec<PathBuf>, replan: bool, ctx: &egui::Context) {
        if self.vault != Some(v.uid) {
            self.stop();
            self.vault = Some(v.uid);
        }
        if self.env.is_none() {
            let ctx = ctx.clone();
            self.env = Some((data_root.to_path_buf(), Arc::new(move || ctx.request_repaint())));
        }
        if replan {
            self.plan(v, &open);
        }
        self.collect(v);
    }

    /// A new plan (see the top of this file): what runs is replaced, what the vault holds of what is no diagram of an add-on any more goes, the vault gets what is known, and the first step starts.
    fn plan(&mut self, v: &mut Vault, open: &[PathBuf]) {
        self.planned = Some((v.uid, v.diagram_epoch(), self.registry_id));
        // (what the runs finished is taken in before they are dropped: nothing learned is thrown away)
        self.poll_jobs();
        self.prepare = None;
        self.jobs.clear();
        self.in_flight.clear();
        let Some(formats) = self.registry.as_ref().map(|r| Arc::clone(&r.formats)) else { return };
        let (mut first, mut rest, mut usable) = (Vec::new(), Vec::new(), HashMap::new());
        for rel in v.diagram_candidates() {
            let Some((format, suffix)) = formats.owner_of(&rel) else { continue };
            usable.insert(rel.clone(), format.usable());
            let want =
                Want { abs: v.abs(&rel), addon: format.addon.clone(), version: format.version.clone(), format: format.key(), suffix: suffix.to_string(), max_bytes: format.decl.limits.max_bytes, usable: format.usable(), rel: rel.clone() };
            if open.contains(&rel) {
                first.push(want);
            } else {
                rest.push(want);
            }
        }
        let keep: HashSet<PathBuf> = usable.keys().cloned().collect();
        v.retain_diagrams(&keep);
        self.results.retain(|rel, _| keep.contains(rel));
        self.touched.retain(|rel| keep.contains(rel));
        for (rel, on) in &usable {
            if self.usable.get(rel) != Some(on) {
                self.touched.insert(rel.clone());
            }
        }
        self.usable = usable;
        self.apply(v);
        if first.is_empty() && rest.is_empty() {
            return;
        }
        first.append(&mut rest);
        let cache = Arc::clone(self.cache.get_or_insert_with(index_cache::new_shared));
        let Some((_, waker)) = &self.env else { return };
        self.prepare = Some(Prepare::start(PrepareInput { wants: first, keep, root: v.root.clone() }, &cache, Arc::clone(waker)));
        self.busy = true;
    }

    /// What the first step and the runs have told since the last frame, given to the vault; the cache is written when everything is over.
    fn collect(&mut self, v: &mut Vault) {
        while let Some(prepared) = self.prepare.as_mut().and_then(Prepare::poll) {
            match prepared {
                Prepared::Known(list) => {
                    for (rel, cached) in list {
                        self.touched.insert(rel.clone());
                        self.results.insert(rel, cached);
                    }
                }
                Prepared::Run(pending) => self.launch(pending),
                Prepared::Done => self.prepare = None,
            }
        }
        self.poll_jobs();
        self.apply(v);
        if self.busy && !self.active() {
            self.finish();
        }
    }

    /// The files the cache did not know, as runs at the add-ons (a file whose bytes are being asked about already waits for that answer).
    fn launch(&mut self, pending: Vec<Pending>) {
        let Some(formats) = self.registry.as_ref().map(|r| Arc::clone(&r.formats)) else { return };
        let mut groups: Vec<(String, Vec<IndexFile>)> = Vec::new();
        for p in pending {
            if let Some(rels) = self.in_flight.get_mut(&p.key) {
                rels.push(p.rel);
                continue;
            }
            self.in_flight.insert(p.key.clone(), vec![p.rel.clone()]);
            let file = p.index_file();
            match groups.iter().position(|g| g.0 == p.format) {
                Some(i) => groups[i].1.push(file),
                None => groups.push((p.format, vec![file])),
            }
        }
        if self.diagrams.is_none() {
            if let Some((root, waker)) = &self.env {
                self.diagrams = Some(Diagrams::system(root, Arc::clone(waker)));
            }
        }
        let Some(diagrams) = self.diagrams.as_ref() else { return };
        for (key, files) in groups {
            if let Some(format) = formats.find(&key) {
                self.jobs.push(Running { job: diagrams.index(format, files), format: key.clone(), addon: format.addon.clone(), version: format.version.clone() });
            }
        }
    }

    /// The batches the runs finished, kept in the cache and for the files that wait for them; the runs that are over are dropped.
    fn poll_jobs(&mut self) {
        let (mut batches, mut finished) = (Vec::new(), Vec::new());
        for (i, run) in self.jobs.iter_mut().enumerate() {
            while let Some(event) = run.job.poll() {
                match event {
                    IndexEvent::Files(list) => batches.push((run.addon.clone(), run.version.clone(), run.format.clone(), list)),
                    IndexEvent::Done => {
                        finished.push(i);
                        break;
                    }
                }
            }
        }
        for (addon, version, format, list) in batches {
            let unavailable = list.iter().any(|(_, o)| matches!(o, IndexOutcome::Unavailable(_)));
            for (digest, outcome) in list {
                self.settle(&addon, &version, digest, outcome);
            }
            if unavailable {
                self.learn_feature(&addon, &version, &format);
            }
        }
        for i in finished.into_iter().rev() {
            self.jobs.remove(i);
        }
    }

    /// A run could not be used because the helper lacks the feature `diagrams` (the service has noted it, EXT-343): the registry is made again once, so that the format is disabled and no run asks
    /// for it any more. It cannot loop: a format that is disabled is not usable, so no run is made for it and nothing can be unavailable again for that reason.
    fn learn_feature(&mut self, addon: &str, version: &str, format: &str) {
        let noted = self.diagrams.as_ref().is_some_and(|d| d.disabled().get(addon, version).is_some());
        let still_usable = self.registry.as_ref().and_then(|r| r.formats.find(format)).is_some_and(|f| f.disabled.is_none());
        if noted && still_usable {
            self.registry = None;
        }
    }

    /// What came of the file with these bytes: the lines of its index (made flat and bounded, [`crate::diagram_links`]) or why it failed; kept in the cache and for every file that waits.
    fn settle(&mut self, addon: &str, version: &str, digest: String, outcome: IndexOutcome) {
        let key = TextKey { digest, addon: addon.to_string(), version: version.to_string() };
        let cached = match outcome {
            IndexOutcome::Indexed(file) => Cached::Text(crate::diagram_links::index_text(&file)),
            IndexOutcome::Failed(why) => Cached::Failed(crate::diagram_links::flat(&why, WHY_CHARS)),
            // not the file's doing: nothing is kept, not even for this session's results; the next plan or start asks again
            IndexOutcome::Unavailable(_) => {
                self.in_flight.remove(&key);
                return;
            }
        };
        for rel in self.in_flight.remove(&key).unwrap_or_default() {
            self.touched.insert(rel.clone());
            self.results.insert(rel, cached.clone());
        }
        if let Some(cache) = &self.cache {
            index_cache::store(cache, key, cached);
        }
    }

    /// Gives the vault what changed: the diagrams with an index get an entry, the others lose theirs.
    fn apply(&mut self, v: &mut Vault) {
        if self.touched.is_empty() {
            return;
        }
        let (mut found, mut gone) = (Vec::new(), Vec::new());
        for rel in self.touched.drain() {
            match (self.results.get(&rel), self.usable.get(&rel)) {
                (Some(Cached::Text(lines)), Some(on)) => found.push(Found { text: lines.text.clone(), pages: lines.pages.clone(), on: *on, rel }),
                // no result yet (a file just renamed or moved, a run that is still under way): the entry the vault has stays, only its state is set
                (None, Some(on)) => {
                    v.set_diagram_on(&rel, *on);
                }
                _ => gone.push(rel),
            }
        }
        v.put_diagrams(found);
        v.forget_diagrams(&gone);
    }

    /// Everything is over: a file nobody answered (a worker that ended) is not known, and the cache is written.
    fn finish(&mut self) {
        self.busy = false;
        for (_, rels) in self.in_flight.drain() {
            for rel in rels {
                self.results.insert(rel.clone(), Cached::Failed("The add-on gave no answer for this file.".to_string()));
                self.touched.insert(rel);
            }
        }
        if let Some(cache) = &self.cache {
            index_cache::flush_later(cache);
        }
    }
}

impl ShaleApp {
    /// Each frame: the index of the diagrams of the add-ons' file formats is kept current (see the top of this file). Cheap when nothing changed.
    pub(super) fn diagram_index_tick(&mut self, ctx: &egui::Context) {
        if self.vault.is_none() {
            self.diagram_index.stop();
            return;
        }
        // (borrowed without counting, and counted only when the index did change: this runs in every frame, VAULT-072)
        let open = self.open_diagrams();
        let Some(v) = self.vault.uncounted().as_mut() else { return };
        let before = (v.index_epoch(), v.diagram_epoch());
        self.diagram_index.registry(v, &self.addons_app, &self.cfg.enabled_addons);
        let replan = self.diagram_index.needs_plan(v);
        if replan || self.diagram_index.active() {
            self.diagram_index.step(v, self.addons_app.data_root(), open, replan, ctx);
        }
        if (v.index_epoch(), v.diagram_epoch()) != before {
            self.vault.count();
        }
    }

    /// A line of a diagram (a result of the search, a backlink) opens the diagram at the page the line belongs to, by the id the index carries beside it, not by the name in the line, which is
    /// shortened and may be shared by two pages (EXT-363). True when `rel` is a diagram of the index and its tab was asked; a file that is no diagram, and a graph node or an Outgoing link,
    /// which belong to no page, are opened as before.
    pub(super) fn ask_diagram_page(&mut self, rel: &Path, line: usize) -> bool {
        let Some(id) = self.vault.as_ref().and_then(|v| v.diagram_page_of_line(rel, line)).map(str::to_string) else { return false };
        self.diagram_tabs.ask_page_id(rel, &id);
        true
    }

    /// The diagrams that are open in a tab, which the index asks for first.
    fn open_diagrams(&self) -> Vec<PathBuf> {
        self.all_tabs()
            .filter_map(|t| match &t.view {
                View::Diagram(rel) => Some(rel.clone()),
                _ => None,
            })
            .collect()
    }
}

/// The end of the message of a rename or move: the diagrams whose links still point at the old name (EXT-363). Their links are never rewritten, and no diagram is written at all. At most
/// [`LISTED`] are named, then "and N more". Empty when there are none.
pub(super) fn diagram_problems(u: &LinkUpdate) -> String {
    if u.diagrams.is_empty() {
        return String::new();
    }
    let names: Vec<String> = u.diagrams.iter().take(LISTED).map(|p| format!("“{}”", crate::vault::rel_to_string(p))).collect();
    let list = names.join(", ");
    let more = u.diagrams.len().saturating_sub(LISTED);
    let text = if more == 0 { crate::i18n::tr_args("diagram-links-not-updated", &[("names", &list)]) } else { crate::i18n::tr_args("diagram-links-not-updated-more", &[("names", &list), ("count", &more.to_string())]) };
    format!(". {text}")
}

#[cfg(test)]
mod index_tests;
