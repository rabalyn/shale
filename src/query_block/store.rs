//! What the window does for the query blocks it draws (QUERY-034). A view asks ([`ask`]) with the note
//! the block is in and what its lines say, and is given what there is to show now, [`Shown`]. The window
//! calls [`Store::tick`] once a frame: it takes the asks of the last frame, gives each distinct query a
//! queue of the search worker (the machinery of the board lanes, [`Runs`]), follows the vault, and
//! makes the entries of every block that is on screen. The views and the store meet in the data of the
//! egui context, so that no view needs the window.

use super::entries::{self, Listed};
use super::{Source, Spec};
use crate::bases::plan::{self, Plan};
use crate::board::file::{self, Board};
use crate::board::lanes::{Runs, Search};
use crate::search_all::{MatchLines, SearchWorker};
use crate::vault::Vault;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What a block shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    /// the search has no answer yet, or the first ask has not been taken in
    Waiting,
    /// the lines or the query are refused (QUERY-032)
    Error(String),
    /// the board or the lane the block names is not there (QUERY-032)
    Missing(String),
    Found {
        listed: Listed,
        table: bool,
        columns: Vec<String>,
        /// a newer search is on its way: this is the last answer (QUERY-018)
        refreshing: bool,
        /// the query an Obsidian search was translated into (QUERY-039, QUERY-049)
        translated: Option<String>,
    },
}

type Key = u64;

/// The state of the vault a result was made for: its identity and its generation.
type Stamp = (u64, u64);

struct Ask {
    host: PathBuf,
    spec: Spec,
}

#[derive(Default)]
struct Shared {
    /// what the views asked since the last tick
    asks: HashMap<Key, Ask>,
    /// what the last tick made of the asks of the frame before
    shown: HashMap<Key, Arc<Shown>>,
}

fn shared_id() -> egui::Id {
    egui::Id::unique("query-block-store")
}

fn shared(ctx: &egui::Context) -> Arc<Mutex<Shared>> {
    ctx.data_mut(|d| d.get_temp_mut_or_insert_with(shared_id(), Arc::<Mutex<Shared>>::default).clone())
}

fn key_of(host: &Path, spec: &Spec) -> Key {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    host.hash(&mut h);
    spec.hash(&mut h);
    h.finish()
}

/// What a view of the block of the note `host` with the lines `spec` shows now. The first ask of a
/// block is answered with [`Shown::Waiting`] and wakes the window, which takes it in with its next frame.
pub fn ask(ctx: &egui::Context, host: &Path, spec: &Spec) -> Arc<Shown> {
    let key = key_of(host, spec);
    let shared = shared(ctx);
    let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
    s.asks.entry(key).or_insert_with(|| Ask { host: host.to_path_buf(), spec: spec.clone() });
    match s.shown.get(&key) {
        Some(shown) => shown.clone(),
        None => {
            ctx.request_repaint();
            Arc::new(Shown::Waiting)
        }
    }
}

/// The queue the blocks' queries use: above the lanes and the forms' vocabularies.
const BASE: u64 = 1 << 31;
/// How many distinct queries run at once.
pub(super) const MAX_QUERIES: usize = 64;
/// How many ticks a query stays after the last view that asked for it went (the editor takes a block
/// out of its drawing while the cursor is in its lines).
pub(super) const KEEP_TICKS: u32 = 300;

/// A query as the block asks for it: the text and the sort.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Resolved {
    pub(super) query: String,
    pub(super) sort: String,
    /// the query as translated from an Obsidian search, shown in the frame (QUERY-039)
    pub(super) translated: Option<String>,
    /// the view of a base the block draws (QUERY-045): its columns, order and limit
    pub(super) plan: Option<Plan>,
}

/// The state of the window's query blocks.
pub struct Store {
    runs: Runs,
    /// the query of each queue of `runs`; blank: free
    queries: Vec<String>,
    /// the ticks since a view asked for the query of each queue
    idle: Vec<u32>,
    resolved: HashMap<Key, (Stamp, Result<Resolved, String>)>,
    made: HashMap<Key, Made>,
}

/// A block as it was made, and what it was made from.
struct Made {
    stamp: Stamp,
    version: u64,
    refreshing: bool,
    shown: Arc<Shown>,
}

impl Default for Store {
    fn default() -> Store {
        Store { runs: Runs::at(BASE), queries: Vec::new(), idle: Vec::new(), resolved: HashMap::new(), made: HashMap::new() }
    }
}

/// The query and the sort of a block, or why there is none (a board or a lane that is not there).
pub(super) fn resolve(vault: &Vault, host: &Path, spec: &Spec) -> Result<Resolved, String> {
    match &spec.source {
        Source::Query(q) => Ok(Resolved { query: q.clone(), sort: spec.sort.clone().unwrap_or_default(), translated: None, plan: None }),
        Source::Obsidian(text) => {
            crate::search_all::obsidian::from_obsidian(text).map(|q| Resolved { translated: Some(q.clone()), query: q, sort: spec.sort.clone().unwrap_or_default(), plan: None }).map_err(|e| format!("This Obsidian search is not read: {e}"))
        }
        Source::Lane { board, lane } => {
            let rel = vault.resolve(board, Some(host)).filter(|r| vault.notes.get(r).is_some_and(|n| file::is_board(&n.text))).ok_or_else(|| format!("No board “{board}”"))?;
            let text = vault.notes.get(&rel).map(|n| n.text.as_str()).unwrap_or_default();
            let parsed = Board::parse(text);
            let wanted = lane.trim().to_lowercase();
            let found = parsed.lanes.iter().find(|l| l.name.trim().to_lowercase() == wanted).ok_or_else(|| format!("No lane “{lane}” in “{board}”"))?;
            Ok(Resolved { query: found.query().to_string(), sort: spec.sort.clone().unwrap_or_else(|| found.sort().to_string()), translated: None, plan: None })
        }
        Source::Base { target, view } => {
            let rel = vault.resolve(target, Some(host)).filter(|r| vault.bases.contains_key(r)).ok_or_else(|| format!("No base “{target}”"))?;
            let index = &vault.bases[&rel];
            if let Some(why) = &index.unreadable {
                return Err(why.clone());
            }
            base_view(&index.text, view.as_deref())
        }
        Source::BaseText { yaml, view } => base_view(yaml, view.as_deref()),
    }
}

impl Store {
    /// Take in the asks of the last frame and bring the searches and what is shown in step with the
    /// vault. Called once a frame, before the views are drawn.
    pub fn tick(&mut self, ctx: &egui::Context, worker: &mut SearchWorker, vault: Option<&Vault>) {
        let shared = shared(ctx);
        let asks = std::mem::take(&mut shared.lock().unwrap_or_else(|e| e.into_inner()).asks);
        let Some(vault) = vault else {
            *self = Store::default();
            shared.lock().unwrap_or_else(|e| e.into_inner()).shown.clear();
            return;
        };
        let stamp = (vault.uid, vault.generation);
        // what each block asks for: the board of a lane is read again when the vault changed
        self.resolved.retain(|k, _| asks.contains_key(k));
        for (key, ask) in &asks {
            if self.resolved.get(key).is_none_or(|(s, _)| *s != stamp) {
                self.resolved.insert(*key, (stamp, resolve(vault, &ask.host, &ask.spec)));
            }
        }
        // a queue for each distinct query
        let wanted: Vec<&str> = {
            let mut seen = HashSet::new();
            self.resolved.values().filter_map(|(_, r)| r.as_ref().ok()).map(|r| r.query.as_str()).filter(|q| seen.insert(*q)).collect()
        };
        let mut slot_of: HashMap<String, usize> = HashMap::new();
        let mut full = false;
        for q in &wanted {
            if let Some(i) = self.queries.iter().position(|x| x == q) {
                self.idle[i] = 0;
                slot_of.insert((*q).to_string(), i);
                continue;
            }
            let free = (0..self.queries.len()).filter(|i| !wanted.contains(&self.queries[*i].as_str())).max_by_key(|i| if self.queries[*i].is_empty() { u32::MAX } else { self.idle[*i] });
            match free {
                Some(i) => {
                    self.queries[i] = (*q).to_string();
                    self.idle[i] = 0;
                    slot_of.insert((*q).to_string(), i);
                }
                None if self.queries.len() < MAX_QUERIES => {
                    self.queries.push((*q).to_string());
                    self.idle.push(0);
                    slot_of.insert((*q).to_string(), self.queries.len() - 1);
                }
                None => full = true,
            }
        }
        for i in 0..self.queries.len() {
            if !wanted.contains(&self.queries[i].as_str()) {
                self.idle[i] = self.idle[i].saturating_add(1);
                if self.idle[i] > KEEP_TICKS {
                    self.queries[i].clear();
                }
            }
        }
        // no query block asks and every queue has been let go (blank): there is nothing to run (PERF-033). A block whose query is
        // blank does ask, so its lane (which has no search and an empty answer) is made as before.
        let idle = wanted.is_empty() && self.queries.iter().all(String::is_empty);
        let texts: Vec<&str> = if idle { Vec::new() } else { self.queries.iter().map(String::as_str).collect() };
        self.runs.update(worker, vault, Path::new("query-blocks"), &texts);
        // what each block shows
        self.made.retain(|k, _| asks.contains_key(k));
        let mut shown = HashMap::new();
        for (key, ask) in &asks {
            let version = self.runs.version;
            let Some((_, resolved)) = self.resolved.get(key) else { continue };
            let made = match resolved {
                Err(why) => Arc::new(Shown::Missing(why.clone())),
                Ok(r) => match slot_of.get(&r.query) {
                    None => Arc::new(if full { Shown::Error("Too many query blocks are open at once".into()) } else { Shown::Waiting }),
                    Some(&i) => {
                        let refreshing = self.runs.pending(i);
                        match self.made.get(key) {
                            Some(m) if m.stamp == stamp && m.version == version && m.refreshing == refreshing => m.shown.clone(),
                            _ => {
                                let s = Arc::new(shown_of(vault, ask, r, self.runs.search(i), self.runs.lines(i).filter(|_| matches!(ask.spec.source, Source::Obsidian(_))), refreshing));
                                self.made.insert(*key, Made { stamp, version, refreshing, shown: s.clone() });
                                s
                            }
                        }
                    }
                },
            };
            shown.insert(*key, made);
        }
        let mut s = shared.lock().unwrap_or_else(|e| e.into_inner());
        let changed = s.shown.len() != shown.len() || shown.iter().any(|(k, v)| s.shown.get(k).is_none_or(|o| **o != **v));
        s.shown = shown;
        drop(s);
        if changed {
            ctx.request_repaint();
        }
    }
}

/// The plan of a view of the base `text` as the query of a block (QUERY-045, QUERY-046), or why the
/// view is not drawn: the base is not read, it has no such view, the view is of a type Shale does not
/// draw, or a filter says what the query language cannot (QUERY-044).
fn base_view(text: &str, view: Option<&str>) -> Result<Resolved, String> {
    let base = crate::bases::read::read(text)?;
    let at = base.find_view(view).ok_or_else(|| match view {
        Some(name) => format!("The base has no view “{name}”"),
        None => "The base has no view".to_string(),
    })?;
    let plan = plan::plan(&base, at).ok_or("The base has no such view")?;
    if !plan::is_drawn(&plan.kind) {
        return Err(format!("A {} view is not supported yet", plan.kind));
    }
    // the filters the query cannot say are run per note (QUERY-044, QUERY-048); one that is not read, or
    // that calls a function there is none of, is named
    let unread: Vec<String> = plan
        .residual
        .iter()
        .filter_map(|text| match crate::bases::expr::parse(text) {
            Ok(e) => crate::bases::eval::check(&e).err().map(|why| format!("{text} ({why})")),
            Err(_) => Some(text.clone()),
        })
        .collect();
    if !unread.is_empty() {
        return Err(format!("This view has a filter that is not read: {}", unread.join("; ")));
    }
    Ok(Resolved { query: plan.query.clone(), sort: String::new(), translated: None, plan: Some(plan) })
}

fn shown_of(vault: &Vault, ask: &Ask, r: &Resolved, search: Search, lines: Option<&MatchLines>, refreshing: bool) -> Shown {
    match search {
        Search::Waiting => Shown::Waiting,
        Search::Invalid(e) => Shown::Error(e.reason.clone()),
        Search::Found { notes, partial } if r.plan.is_some() => {
            let plan = r.plan.as_ref().expect("a plan");
            Shown::Found { listed: entries::arrange_base(vault, &ask.host, notes, plan, partial, crate::markdown::export_scope::Scope::All), table: true, columns: plan.headers.clone(), refreshing, translated: None }
        }
        Search::Found { notes, partial } => match entries::arrange(vault, &ask.host, notes, lines.unwrap_or(&MatchLines::new()), &r.sort, &ask.spec, partial) {
            Ok(listed) => Shown::Found { listed, table: ask.spec.table, columns: ask.spec.columns.clone(), refreshing, translated: r.translated.clone() },
            Err(why) => Shown::Error(why),
        },
    }
}
