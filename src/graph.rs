//! Force-directed graph of notes and their links.

mod back;
mod build;
pub(crate) mod colours;
mod dates;
mod filter_ui;
mod follow;
mod keyboard;
pub(crate) mod left_out;
mod menu;
mod people;
pub(crate) mod rings;
mod rings_draw;
mod rings_labels;
mod rings_spread;
mod rings_weeks;
pub(crate) mod search;
mod search_ui;
mod sync_ui;
pub(crate) mod tags;
pub(crate) mod views;

pub(crate) use crate::graph::dates::DateBy;
pub(crate) use crate::graph::rings::Layout;
use crate::note_types::colours::TypeColour;
use crate::note_types::Registry;
use crate::search_all::SearchWorker;
use crate::search_sources::Prefixes;
use crate::theme;
use crate::vault::{GraphNode, Vault};
use crate::vault_state::{GraphFilter, VaultSettings};
use build::{Wanted, DEFAULT_LIMIT};
use eframe::egui::{self, Align2, FontId, Painter, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};
use search::Term;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
pub use views::{GraphId, Graphs, Roster};

/// How long the physics may take in one frame.
/// The accessible name of the drawing area of the graph: pan, zoom and click on a node are its own handling.
pub(crate) const CANVAS: &str = "Graph canvas";
const STEP_BUDGET: Duration = Duration::from_millis(6);

/// The steps of a run of movement and how hot it starts, as a share of full strength (PERF-013). A run
/// cools down in a straight line to nothing, so it ends after its steps, whatever the graph.
/// A new graph moves at full strength.
const FULL_RUN: (u32, f32) = (400, 1.0);
/// A change of a graph that was there before moves it gently: the notes that stay keep their places.
const GENTLE_RUN: (u32, f32) = (150, 0.3);
/// A change of the chosen tags or of a strength of the tag forces: the notes of a tag need room and time to come together (LINK-059).
const TAGS_RUN: (u32, f32) = (250, 0.6);
/// After a node was dragged (and while it is held).
const DRAG_RUN: (u32, f32) = (120, 0.5);
/// The movement is at rest when the notes move by less than this on average in a step.
const REST_SPEED: f32 = 0.05;
/// The year rings zoom in this far, so a day of a month is wide enough for its number (LINK-038).
const RINGS_ZOOM_MAX: f32 = 40.0;
/// The zoom to fit is at its target when it is this near (in zoom units).
const FIT_NEAR: f32 = 0.002;

/// One run of movement: `left` steps to go of `total`, started at `heat` (PERF-013).
#[derive(Clone, Copy, Debug, Default)]
struct Run {
    left: u32,
    total: u32,
    heat: f32,
}

impl Run {
    fn new((steps, heat): (u32, f32)) -> Run {
        Run { left: steps, total: steps, heat }
    }

    /// How strong the forces are now: the heat, cooled down by the share of the steps that are done.
    fn temperature(&self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        self.heat * self.left as f32 / self.total as f32
    }
}

pub struct GraphView {
    /// the id of the view and its name, which is the title of its tab (LINK-070)
    pub(crate) id: GraphId,
    pub(crate) name: String,
    /// when the view is written to its file in the vault (LINK-072)
    save: views::Autosave,
    /// the steps Back and Forward walk: the changes of the filter and of the notes left out, in memory only (LINK-054)
    history: back::History,
    /// whether the pointer was over the graph in the last frame it was drawn: Back and Forward are the graph's then (LINK-055)
    hot: bool,
    /// the vault (`uid`) and the state of its names and links (`index_epoch`) the graph was built from; none: build again
    built: Option<(u64, u64)>,
    nodes: Vec<GraphNode>,
    edges: Vec<(usize, usize)>,
    pos: Vec<Vec2>,
    vel: Vec<Vec2>,
    /// the forces of the step and the quadtree's buffers, kept so a step allocates nothing once they have grown (PERF-003)
    force: Vec<Vec2>,
    scratch: crate::graph_tree::Scratch,
    degree: Vec<usize>,
    pub offset: Vec2,
    pub zoom: f32,
    dragging: Option<usize>,
    /// the ring of the keyboard (LINK-089)
    cursor: keyboard::Cursor,
    pub show_missing: bool,
    pub show_orphans: bool,
    /// Show every note, not only the 500 most linked (LINK-029).
    pub show_all: bool,
    /// When set, only this note and its neighbours (local graph).
    pub focus: Option<PathBuf>,
    pub depth: usize,
    /// the movement that is going on; at rest when its steps are used up (PERF-013)
    run: Run,
    /// how many notes there were before the limit (LINK-029)
    total: usize,
    focus_key: Option<PathBuf>,
    /// the depth the local graph was built with: a change of depth is a rebuild of its own (LINK-017)
    depth_key: usize,
    /// Zoom to fit until the person pans or zooms themselves.
    auto_fit: bool,
    /// the label of the rings a click zoomed to: the zoom to fit aims at it instead of the whole picture or the focused month (LINK-075)
    fit_to: Option<rings_labels::Target>,
    /// the sticky label and the labels that zoom out: worked out when the view moves (LINK-074, LINK-076)
    labels: rings_labels::Labels,
    /// the keys of the notes this graph leaves out, as the vault's settings have them (LINK-030)
    left_out: Vec<String>,
    /// the node a right-click was on, by its key: the menu is about it
    menu_target: Option<String>,
    /// how the notes are laid out: the view's own (LINK-031, LINK-070); changed by `set_layout`
    layout: Layout,
    /// the date the year rings go by: the view's own, part of its look (LINK-056); changed by `set_rings_by`
    dates: DateBy,
    /// when saves that only gave `modified:` another value make the graph again, while the rings go by that date (LINK-056)
    watch: dates::Watch,
    /// when `watch` wants to look again: the frame asks to be drawn then
    wake: Option<Instant>,
    /// the notes in the slices of the weeks and days the rings show: the places for the zoom and the move to them (LINK-056)
    spread: rings_spread::Spread,
    /// the years and months that are off, the number of the most linked and the limit on the links: the view's own (LINK-034 to LINK-036, LINK-070); changed by `set_filter`
    filter: GraphFilter,
    /// the tags whose notes are pulled together, with their strengths: the view's own, part of its layout (LINK-059); changed by `set_tag_forces`
    tag_forces: Vec<tags::TagForce>,
    /// the search term with its kind and depth: the view's own, part of its look (LINK-077); changed by `set_term`
    term: Term,
    /// the text of the search field, the check of it and what the worker answered (LINK-077, LINK-083)
    search: search::Search,
    /// which of the nodes are hits of the term, worked out when the graph is built (LINK-081); none without a term
    hit_flags: Vec<bool>,
    /// the notes of each chosen tag, by place in the list of nodes, worked out when the graph is built (LINK-059); none in the year rings
    groups: Vec<tags::Group>,
    /// the nodes are the notes (the first `note_count`) and then the tag nodes; the edges are the links of the notes (the first `link_count`) and then
    /// the links to the tags (LINK-058)
    note_count: usize,
    link_count: usize,
    /// the colour of each tag node, in the order of the tag nodes, worked out with the fills (LINK-069)
    tag_fills: Vec<egui::Color32>,
    /// whether the weeks of the rings start on Monday, as the calendar setting has it (LINK-038)
    week_monday: bool,
    /// the graph tab follows the open note: the view's own (LINK-040, LINK-070); changed by `set_follow`
    follow: bool,
    /// the note the view went to last, by its key: one change of the open note is one move (LINK-040)
    followed: Option<String>,
    /// the note the view is moving to, by its key, until it is there (LINK-040)
    glide: Option<String>,
    /// what the filter lists (LINK-034, LINK-035, LINK-049)
    facts: build::Facts,
    /// the graph is the small one with its menu closed: the facts about the whole vault are not needed unless the filter has a year or type off (PERF-091)
    lean: bool,
    /// the facts about the whole vault as last worked out, with the vault (`uid`, `generation`), the missing notes and the date they are of
    vault_facts: Option<((u64, u64, bool, DateBy), build::VaultFacts)>,
    /// the note types there are, as the window last said (LINK-049): the graph is built again when they change
    types: Registry,
    /// how the notes are filled, and the fills (LINK-051 to LINK-053): the mode is the view's own, saved in its file
    colouring: colours::Colouring,
    /// the colour surface of each node that is a person with a colour, by its place in the list (PPL-018): looked up once for each build of the graph
    people: people::People,
    /// the links the year rings leave out (LINK-036): one flag for each link, none when the layout or the settings leave none out
    hidden_edges: Vec<bool>,
    hidden_links: usize,
    /// the open note of the local graph, by its place in the list
    center: Option<usize>,
    /// where the year of each ring is written on the screen, as of the last frame: a click on it switches the year off (LINK-034)
    year_labels: Vec<(Rect, i32)>,
    /// the rings the notes lie on, in the layout of the year rings; none in the other (LINK-031)
    rings: Option<rings::Arranged>,
    /// how often the nodes and edges were made again (the tests count it)
    #[cfg(test)]
    rebuilds: u32,
    /// how many centres of tags the steps worked out (the tests count it)
    #[cfg(test)]
    centroids: usize,
    /// where the pin button of the line above the graph was drawn (the tests click it)
    #[cfg(test)]
    pin_rect: Rect,
}

/// What the window says of how the graphs look and what the menus list (LINK-030, LINK-038, LINK-071, LINK-045). The layout, the follow
/// switch and the years, months and focus of the filter are not here: every view has its own (LINK-070).
#[derive(Clone, Copy)]
pub struct Prefs<'a> {
    pub left_out: &'a [String],
    /// the weeks of the year rings start on Monday: the app's calendar setting `week_starts_monday` (LINK-038)
    pub week_monday: bool,
    /// the vault-wide numbers of the filter (`top`, `limit_links`, `limit_over`, `limit_keep`, Settings → Graph): only these four are read
    pub numbers: &'a GraphFilter,
    /// the views in memory and the saved ones, for the Sync and Open menus
    pub roster: Roster<'a>,
    /// the note types there are: Shale's and those of the add-ons that are on, for the type switches of the filter (LINK-049)
    pub types: &'a Registry,
    /// the colours the person chose for the note types, on this computer (LINK-064): the colours of the graph are worked out from them
    pub type_colours: &'a [TypeColour],
    /// the letters of the prefixes of the search (Settings → Search): the search field of a graph view reads them as the sidebar does (LINK-084)
    pub prefixes: Prefixes,
}

impl<'a> Prefs<'a> {
    pub fn of(settings: &'a VaultSettings, week_monday: bool, roster: Roster<'a>, types: &'a Registry, type_colours: &'a [TypeColour], prefixes: Prefixes) -> Prefs<'a> {
        Prefs { left_out: &settings.graph_left_out, week_monday, numbers: &settings.graph_filter, roster, types, type_colours, prefixes }
    }
}

/// What the window lends a graph view for a frame besides its preferences: the state of the vault's names and links the graph is made again for, and the worker of
/// the search, which the search of the view asks (LINK-083).
pub struct Env<'a> {
    /// the keys as they are set, for the line below a picture that has the keyboard
    pub keys: &'a crate::keys::Keymap,
    /// the state of the vault's names and links (`Vault::index_epoch`) the graph is made again for: the graph of a view gives the vault's own, the local graph beside a
    /// note the one that settled (`Settle::index_epoch`, PERF-062), so that a link typed does not move it at every key
    pub epoch: u64,
    pub worker: &'a mut SearchWorker,
}

/// Where the graph is on the screen: the screen point of its origin and the zoom.
#[derive(Clone, Copy)]
struct Cam {
    center: Pos2,
    zoom: f32,
}

impl Cam {
    fn to_screen(self, p: Vec2) -> Pos2 {
        self.center + p * self.zoom
    }
}

fn radius(degree: usize) -> f32 {
    (3.5 + (degree as f32).sqrt() * 2.2).min(14.0)
}

impl GraphView {
    pub fn new(local: bool) -> Self {
        GraphView {
            id: if local { GraphId::side() } else { GraphId::main() },
            name: if local { "Side panel" } else { "Graph" }.to_string(),
            save: Default::default(),
            history: Default::default(),
            hot: false,
            built: None,
            nodes: vec![],
            edges: vec![],
            pos: vec![],
            vel: vec![],
            force: vec![],
            scratch: Default::default(),
            degree: vec![],
            offset: Vec2::ZERO,
            zoom: if local { 0.8 } else { 1.0 },
            dragging: None,
            cursor: keyboard::Cursor::default(),
            show_missing: true,
            show_orphans: true,
            show_all: false,
            focus: None,
            depth: 1,
            run: Run::default(),
            total: 0,
            focus_key: None,
            depth_key: 1,
            auto_fit: true,
            fit_to: None,
            labels: Default::default(),
            left_out: vec![],
            menu_target: None,
            layout: Layout::Force,
            dates: DateBy::Created,
            watch: Default::default(),
            wake: None,
            spread: Default::default(),
            filter: GraphFilter::default(),
            tag_forces: vec![],
            term: Term::default(),
            search: Default::default(),
            hit_flags: vec![],
            groups: vec![],
            note_count: 0,
            link_count: 0,
            tag_fills: vec![],
            week_monday: true,
            follow: false,
            followed: None,
            glide: None,
            facts: Default::default(),
            lean: false,
            vault_facts: None,
            types: Registry::new(&[]),
            colouring: Default::default(),
            people: Default::default(),
            hidden_edges: vec![],
            hidden_links: 0,
            center: None,
            year_labels: vec![],
            rings: None,
            #[cfg(test)]
            rebuilds: 0,
            #[cfg(test)]
            centroids: 0,
            #[cfg(test)]
            pin_rect: Rect::NOTHING,
        }
    }

    /// The view with the id `id`, for a view that is not one of the two the window always has (LINK-070).
    pub(crate) fn with_id(id: GraphId, local: bool) -> Self {
        GraphView { id, ..GraphView::new(local) }
    }

    /// What a pull and a push copy and a file keeps of the view (LINK-071, LINK-072).
    pub(crate) fn look(&self) -> views::Look {
        views::Look::new(self.layout, views::own_part(&self.filter), self.follow).with_colours(self.colouring.mode).by(self.dates).with_tag_forces(self.tag_forces.clone()).with_search(self.term.clone())
    }

    /// The title of the view: its name (LINK-070).
    pub(crate) fn title(&self) -> &str {
        views::shown(&self.name)
    }

    /// Lay the notes out like this. The other layout starts from nothing: the places of one are no start for the other (LINK-031). A change
    /// is saved later (LINK-072). Whether it changed.
    pub(crate) fn set_layout(&mut self, layout: Layout) -> bool {
        if self.layout == layout {
            return false;
        }
        self.layout = layout;
        self.rings = None;
        self.built = None;
        self.nodes.clear();
        self.people.forget();
        self.pos.clear();
        self.note_count = 0;
        self.link_count = 0;
        self.run = Run::default();
        self.auto_fit = true;
        self.fit_to = None;
        self.save.changed(crate::scheduler::now());
        true
    }

    /// Let the year rings go by this date (LINK-056): the notes' days, the years and months of the filter and the month focus all follow it, so
    /// the graph is made again. A change is saved later (LINK-072). Whether it changed.
    pub(crate) fn set_rings_by(&mut self, dates: DateBy) -> bool {
        if self.dates == dates {
            return false;
        }
        self.dates = dates;
        self.built = None;
        self.save.changed(crate::scheduler::now());
        true
    }

    /// Show what this filter lets through (clamped, LINK-034). A month to focus on, or all months again, goes there (LINK-039). A change
    /// is saved later (LINK-072). Whether it changed.
    pub(crate) fn set_filter(&mut self, filter: GraphFilter) -> bool {
        // the numbers stay what the vault's settings say
        let filter = views::with_numbers(filter, &self.filter).clamped();
        if self.filter == filter {
            return false;
        }
        if self.filter.focus != filter.focus {
            // the view goes to the focused month, or to the whole picture again, not to a label clicked before (LINK-075)
            self.auto_fit = true;
            self.fit_to = None;
        }
        self.filter = filter;
        self.built = None;
        self.save.changed(crate::scheduler::now());
        true
    }

    /// Pull the notes of these tags together, each with its strength (LINK-059; cleaned by `tags::clean`). The graph is built again at the next frame, which
    /// works the groups out and starts one run of movement when they changed. A change is saved later (LINK-072). Whether it changed.
    pub(crate) fn set_tag_forces(&mut self, list: Vec<tags::TagForce>) -> bool {
        let list = tags::clean(list);
        if self.tag_forces == list {
            return false;
        }
        self.tag_forces = list;
        self.built = None;
        self.save.changed(crate::scheduler::now());
        true
    }

    /// Whether the graph follows the open note (LINK-040).
    pub(crate) fn follows(&self) -> bool {
        self.follow
    }

    /// Follow the open note, or not (LINK-040). A change is saved later (LINK-072). Whether it changed.
    pub(crate) fn set_follow(&mut self, on: bool) -> bool {
        if self.follow == on {
            return false;
        }
        self.follow = on;
        self.save.changed(crate::scheduler::now());
        true
    }

    /// The layout, the filter, the tag forces, the follow switch, the colour mode and the search term of `look`; whether any changed. (Pull and Push take the layout,
    /// the filter and the tag forces only, LINK-071.)
    pub(crate) fn set_look(&mut self, look: &views::Look) -> bool {
        let layout = self.set_layout(look.layout());
        let dates = self.set_rings_by(look.dates());
        let filter = self.set_filter(look.filter.clone());
        let follow = self.set_follow(look.follow);
        let colours = self.set_colours(look.colours());
        let forces = self.set_tag_forces(look.tag_forces.clone());
        let search = self.set_term(look.search.clone());
        layout | dates | filter | follow | colours | forces | search
    }

    /// Take an earlier version of this view (LINK-045): its name too, when it had one.
    pub(crate) fn restore(&mut self, version: &views::Version) -> bool {
        let changed = self.set_look(&version.look);
        if changed {
            self.history.clear();
        }
        let name = views::clean_name(&version.name);
        let renamed = !name.is_empty() && name != self.name;
        if renamed {
            self.name = name;
            self.save.changed(crate::scheduler::now());
        }
        changed | renamed
    }

    /// Take what a file says, which is no change: nothing is written for it (LINK-072).
    pub(crate) fn apply_file(&mut self, file: views::SavedView, bytes: Vec<u8>) {
        if !file.name.is_empty() {
            self.name = file.name.clone();
        }
        self.set_look(&file.look);
        self.save = views::Autosave::loaded(file, bytes);
    }

    /// Apply a click that changes the view itself: the layout, the filter, the follow switch. Whether it changed.
    pub(crate) fn apply(&mut self, click: &GraphClick) -> bool {
        match click {
            GraphClick::Layout(layout) => self.set_layout(*layout),
            GraphClick::RingsBy(dates) => self.set_rings_by(*dates),
            GraphClick::Filter(filter) => {
                // a change the person made is a step of the history (LINK-054)
                let before = views::own_part(&self.filter);
                let changed = self.set_filter(filter.clone());
                if changed {
                    self.history.record(back::Change::Filter { before, after: views::own_part(&self.filter) });
                }
                changed
            }
            GraphClick::Follow(on) => self.set_follow(*on),
            GraphClick::Colours(mode) => self.set_colours(*mode),
            GraphClick::TagForces(list) => self.set_tag_forces(list.clone()),
            _ => false,
        }
    }

    /// Note a change of the notes left out, which the window makes in the vault's list, as a step of this view (LINK-054).
    pub(crate) fn record_left_out(&mut self, keys: Vec<String>, out: bool) {
        self.history.record(back::Change::LeftOut { keys, out });
    }

    /// Undo the newest step (`undo`) or do the newest undone step again (LINK-054). A step of the filter is made here, one of the notes
    /// left out in `list`, the vault's list. Whether the filter or the list changed.
    pub(crate) fn walk(&mut self, undo: bool, list: &mut Vec<String>) -> bool {
        let Some(change) = (if undo { self.history.back() } else { self.history.forward() }) else { return false };
        match &change {
            back::Change::Filter { before, after } => {
                let to = if undo { before } else { after };
                self.set_filter(to.clone())
            }
            back::Change::Search { before, after } => {
                let to = if undo { before } else { after };
                self.set_term(to.clone())
            }
            back::Change::LeftOut { .. } => change.apply_list(list, undo),
        }
    }

    /// Write the view to its file when its time has come, or when `force` says so (LINK-072). Whether a file was written, and the sentence that tells the other version
    /// of the file that was kept as a copy while this one was saved (#1433); a problem as text.
    pub(crate) fn write(&mut self, tree: &crate::git::TreeGuard, store: &views::Store, now: Instant, unix: u64, force: bool) -> Result<(bool, Option<String>), String> {
        if !(force || self.save.is_due(now)) {
            return Ok((false, None));
        }
        let look = self.look();
        let saved = self.save.save(tree, store, &self.id, &self.name, &look, unix).map_err(|e| crate::i18n::tr_args("graph-view-save-failed", &[("name", self.title()), ("why", &e.to_string())]))?;
        let said = (!saved.kept.is_empty()).then(|| {
            let copies = saved.kept.iter().map(|c| c.display().to_string()).collect::<Vec<_>>().join(", ");
            crate::i18n::tr_args("graph-view-kept", &[("name", self.title()), ("copies", &copies)])
        });
        Ok((saved.wrote, said))
    }

    /// Write a change that waits, now (a tab or the vault closes). A problem as text, or the sentence about a kept copy.
    pub(crate) fn flush(&mut self, tree: &crate::git::TreeGuard, store: &views::Store) -> Option<String> {
        if !self.save.pending() {
            return None;
        }
        match self.write(tree, store, Instant::now(), crate::scheduler::unix_now(), true) {
            Ok((_, said)) => said,
            Err(e) => Some(e),
        }
    }

    /// How many notes the limit leaves out (LINK-029).
    pub(crate) fn hidden(&self) -> usize {
        self.total.saturating_sub(self.note_count)
    }

    /// Whether the notes still move (PERF-013): no repaint is asked for when they do not, also while a node is held still.
    pub(crate) fn moving(&self) -> bool {
        self.run.left > 0
    }

    /// Start a run of movement, unless the one that is going on is hotter (PERF-013).
    fn warm(&mut self, run: (u32, f32)) {
        let new = Run::new(run);
        if new.temperature() >= self.run.temperature() {
            self.run = new;
        }
    }

    /// Build the graph again if the vault, its names and links, or what the view shows changed (PERF-014).
    fn sync(&mut self, vault: &Vault, prefs: Prefs, epoch: u64) {
        let left_out = prefs.left_out;
        // the colours the person chose or the colour scheme changed: the fills are worked out again, the graph is not built again (LINK-051)
        let recolour = self.colouring.set_inputs(prefs.type_colours, theme::palette());
        // the four numbers of the filter are the vault's (Settings → Graph): no change of the view, so nothing is saved
        let numbers = views::with_numbers(self.filter.clone(), prefs.numbers).clamped();
        if self.filter != numbers {
            self.filter = numbers;
            self.built = None;
        }
        if self.week_monday != prefs.week_monday {
            // the weeks are worked out with the places (LINK-038)
            self.week_monday = prefs.week_monday;
            self.built = None;
        }
        if self.left_out != left_out {
            self.left_out = left_out.to_vec();
            self.built = None;
        }
        // an add-on was switched on or off: its notes change type, so the graph is built again (LINK-049)
        if self.types != *prefs.types {
            self.types = prefs.types.clone();
            self.vault_facts = None;
            self.built = None;
        }

        if self.focus_key.as_deref() != self.focus.as_deref() {
            self.focus_key = self.focus.clone();
            self.built = None;
            self.nodes.clear();
            self.people.forget();
            self.pos.clear();
        }
        if self.depth_key != self.depth {
            // the nodes that stay keep their places in `rebuild`
            self.depth_key = self.depth;
            self.built = None;
        }
        // a save that only gave `modified:` another value moves no epoch: with the rings going by that date it makes the graph again, once the
        // typing has settled (LINK-056)
        let now = crate::scheduler::now();
        if self.layout == Layout::Rings && self.dates == DateBy::Modified {
            match self.watch.poll(vault.modified_edits(), now) {
                dates::Poll::Rebuild => self.built = None,
                dates::Poll::Wait(at) => self.wake = Some(at),
                dates::Poll::Idle => {}
            }
        }
        let state = (vault.uid, epoch);
        if self.built != Some(state) {
            self.built = Some(state);
            self.watch.built(vault.modified_edits(), now);
            self.rebuild(vault);
        } else if recolour {
            self.recolour();
        }
    }

    /// Make the nodes and edges again. When they are the ones the graph has, nothing moves; otherwise
    /// the notes that stay keep their places and the movement starts again, gently (PERF-014).
    pub(crate) fn rebuild(&mut self, vault: &Vault) {
        #[cfg(test)]
        {
            self.rebuilds += 1;
        }
        let state = self.term_state();
        let want = Wanted {
            show_missing: self.show_missing,
            show_orphans: self.show_orphans,
            focus: self.focus.as_deref().map(|f| (f, self.depth)),
            limit: (!self.show_all).then_some(DEFAULT_LIMIT),
            left_out: &self.left_out,
            filter: &self.filter,
            newest: self.layout == Layout::Rings,
            registry: &self.types,
            by: self.dates,
            tags: None,
            search: self.hits_for(&state),
        };
        let mut built = build::build(vault, &want);
        self.total = built.total;
        (self.note_count, self.link_count) = (built.notes, built.links);
        self.facts = std::mem::take(&mut built.facts);
        // a year or a type that is off is counted against the years and types of the vault (`filter_ui::off_count`)
        if !self.lean || !self.filter.years_off.is_empty() || !self.filter.types_off.is_empty() {
            self.complete_facts(vault);
        }
        if !build::same((&built.nodes, &built.edges), (&self.nodes, &self.edges)) {
            self.take(built);
        }
        let focus_key = self.focus.as_deref().map(crate::vault::rel_to_string);
        self.center = focus_key.and_then(|k| self.nodes.iter().position(|n| n.key == k));
        // which nodes are hits: once for this build (LINK-081)
        self.flag_hits();
        self.hidden_edges.clear();
        self.hidden_links = 0;
        if self.layout == Layout::Rings {
            self.arrange_rings();
            self.limit_links();
        }
        self.work_out_groups(vault);
        // the types and dates of the new nodes: the fills are worked out once for this build (LINK-051)
        self.recolour();
    }

    /// Fill in the facts about the whole vault, if the last build left them out (PERF-091): they are worked out once for a state of the vault.
    fn complete_facts(&mut self, vault: &Vault) {
        if !self.facts.partial {
            return;
        }
        let key = (vault.uid, vault.generation, self.show_missing, self.dates);
        if self.vault_facts.as_ref().is_none_or(|(k, _)| *k != key) {
            self.vault_facts = Some((key, build::vault_facts(vault, self.show_missing, self.dates, &self.types)));
        }
        if let Some((_, all)) = &self.vault_facts {
            self.facts.complete(all);
        }
    }

    /// The places of the year rings (LINK-031): worked out again with the graph, whose notes or dates changed, and never by a frame.
    /// Nothing moves, so the movement is over.
    fn arrange_rings(&mut self) {
        let items: Vec<(&str, Option<i64>)> = tags::notes(&self.nodes, self.note_count).iter().map(|n| (n.key.as_str(), n.day)).collect();
        let arranged = rings::arrange(&items, self.center, &self.filter.years_off, self.filter.focus, self.week_monday);
        self.pos = arranged.pos.clone();
        // the tag nodes lie in columns beside the rings (LINK-068)
        self.pos.extend(tags::beside(self.nodes.len().saturating_sub(self.note_count), arranged.radius));
        self.vel = vec![Vec2::ZERO; self.pos.len()];
        self.dragging = None;
        self.run = Run::default();
        self.rings = Some(arranged);
        // the labels are worked out again for these rings (LINK-074)
        self.labels.generation += 1;
        // the notes of the weeks and days the rings show lie in their slices (LINK-056)
        self.respread();
    }

    /// The links a busy note leaves out in the year rings (LINK-036), worked out with the places.
    fn limit_links(&mut self) {
        if !self.filter.limit_links {
            return;
        }
        let items: Vec<(&str, Option<i64>)> = tags::notes(&self.nodes, self.note_count).iter().map(|n| (n.key.as_str(), n.day)).collect();
        let out = rings::left_out_links(&items, &self.edges[..self.link_count], self.filter.limit_over, self.filter.limit_keep);
        self.hidden_links = out.iter().filter(|o| **o).count();
        self.hidden_edges = if self.hidden_links > 0 { out } else { vec![] };
    }

    /// The notes of each chosen tag, worked out once for each build of the graph (LINK-059): none in the year rings, which fix the places. A change of
    /// them (another tag or strength, or notes that gained or lost the tag) starts one run of movement.
    fn work_out_groups(&mut self, vault: &Vault) {
        let groups = if self.layout == Layout::Force && !self.tag_forces.is_empty() {
            let per: Vec<&[String]> = tags::notes(&self.nodes, self.note_count).iter().map(|n| n.rel.as_deref().map_or(&[][..], |r| vault.tags_of(r))).collect();
            tags::groups(&self.tag_forces, &per)
        } else {
            vec![]
        };
        if groups != self.groups {
            self.groups = groups;
            if self.layout == Layout::Force {
                self.warm(TAGS_RUN);
            }
        }
    }

    /// Take the new graph: the notes that stay keep their places and the movement starts again, gently.
    fn take(&mut self, built: build::Built) {
        let (n, old_links, links) = (built.nodes.len(), self.edges.len(), built.edges.len());
        let kept = self.adopt(built.nodes, built.edges);
        // gently only when the graph is mostly the one that was there: a quarter new notes or more need the whole run to spread out,
        // and so do a quarter of the links gone (a hub left out, LINK-030)
        let mostly_the_same = kept > 0 && (n - kept) * 4 <= n && links * 4 >= old_links * 3;
        self.warm(if mostly_the_same { GENTLE_RUN } else { FULL_RUN });
    }

    /// Take the new nodes and edges, with the places of the nodes that were there; how many were.
    fn adopt(&mut self, nodes: Vec<GraphNode>, edges: Vec<(usize, usize)>) -> usize {
        let old: HashMap<&str, Vec2> = self.nodes.iter().zip(self.pos.iter()).map(|(n, p)| (n.key.as_str(), *p)).collect();
        let mut pos: Vec<Option<Vec2>> = nodes.iter().map(|n| old.get(n.key.as_str()).copied()).collect();
        let kept = pos.iter().flatten().count();
        if kept > 0 {
            place_new(&mut pos, &edges);
        }
        self.pos = pos.iter().enumerate().map(|(i, p)| p.unwrap_or_else(|| spiral(i))).collect();
        let n = nodes.len();
        self.vel = vec![Vec2::ZERO; n];
        self.degree = vec![0; n];
        for (a, b) in &edges {
            self.degree[*a] += 1;
            self.degree[*b] += 1;
        }
        // the held node is followed by its key: its place in the list may have changed, or it is gone
        let held = self.dragging.and_then(|i| self.nodes.get(i)).map(|h| h.key.clone());
        self.dragging = held.and_then(|key| nodes.iter().position(|n| n.key == key));
        self.nodes = nodes;
        self.people.forget();
        self.edges = edges;
        kept
    }

    pub(crate) fn step(&mut self) {
        let n = self.pos.len();
        if n == 0 {
            self.run.left = 0;
            return;
        }
        // every note pushes every other away: pair by pair for a small graph, by quadtree for a big one
        let mut force = std::mem::take(&mut self.force);
        crate::graph_tree::forces_into(&self.pos, &mut force, &mut self.scratch);
        for (a, b) in &self.edges {
            let d = self.pos[*b] - self.pos[*a];
            let len = d.length().max(0.01);
            let f = d / len * (len - 90.0) * 0.04;
            force[*a] += f;
            force[*b] -= f;
        }
        // the notes of a chosen tag are pulled towards the centre of that tag's notes: one centre for each tag, no pair of notes (LINK-059)
        let _centres = tags::pull(&self.groups, &self.pos, &mut force);
        #[cfg(test)]
        {
            self.centroids += _centres;
        }
        let temperature = self.run.temperature();
        let mut total = 0.0;
        #[allow(clippy::needless_range_loop)] // i also indexes self.pos and self.vel
        for i in 0..n {
            force[i] -= self.pos[i] * 0.012;
            if Some(i) == self.dragging {
                self.vel[i] = Vec2::ZERO;
                continue;
            }
            self.vel[i] = (self.vel[i] + force[i] * temperature) * 0.6;
            let v = if self.vel[i].length() > 30.0 { self.vel[i].normalized() * 30.0 } else { self.vel[i] };
            self.pos[i] += v;
            total += v.length();
        }
        self.force = force;
        self.run.left = self.run.left.saturating_sub(1);
        if total / n as f32 <= REST_SPEED {
            self.run.left = 0;
        }
        if self.run.left == 0 {
            self.vel.fill(Vec2::ZERO);
        }
    }

    /// Up to three steps of the physics while it is moving, but not more once `budget` is used up
    /// (at least one): a big graph takes a few frames more to settle instead of a slow frame
    /// (PERF-007). Returns how many steps it made.
    pub(crate) fn relax(&mut self, budget: Duration) -> usize {
        let start = Instant::now();
        let mut steps = 0;
        while steps < 3 && self.moving() {
            self.step();
            steps += 1;
            if start.elapsed() >= budget {
                break;
            }
        }
        steps
    }

    /// Returns a note to open when a node is clicked.
    /// `prefs.left_out` is the list of the vault's settings (LINK-030). `env` says the state of the vault's names and links the graph is made again for, and lends the
    /// worker of the search (LINK-083).
    pub fn ui(&mut self, ui: &mut Ui, vault: &Vault, current: Option<&Path>, compact: bool, prefs: Prefs, env: Env) -> Option<GraphClick> {
        let Env { epoch, worker, keys } = env;
        // the search: the letters of the prefixes first, then the typing that settled, the question and the answer (LINK-083)
        self.set_prefixes(prefs.prefixes);
        self.search_tick(vault, worker, ui.ctx());
        self.lean = compact;
        self.sync(vault, prefs, epoch);
        // the local graph of the side panel is not moved by the open note: it is built round it (LINK-040)
        if !compact {
            self.follow_note(current);
        }
        let mut tool = None;
        if !compact {
            let (changed, click) = self.toolbar(ui, prefs.roster);
            tool = click;
            if changed {
                self.built = None;
                self.sync(vault, prefs, epoch);
            }
        }
        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::GenericContainer, true, CANVAS));
        self.hot = resp.hovered();
        if !compact {
            self.search_keys(ui, &resp);
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme::palette().bg_primary);

        self.relax(STEP_BUDGET);
        let fitting = self.fit(rect, compact);
        let gliding = self.glide_step();
        let spreading = self.spread_step();
        if self.moving() || fitting || gliding || spreading {
            ui.ctx().request_repaint();
        }
        if let Some(at) = self.wake.take() {
            ui.ctx().request_repaint_after(at.saturating_duration_since(crate::scheduler::now()));
        }
        self.wheel(ui, &resp, rect);
        let current_key = current.map(crate::vault::rel_to_string);
        let typed = self.keyboard(ui, &resp, rect, current_key.as_deref());
        let cam = Cam { center: rect.center() + self.offset, zoom: self.zoom };
        self.refresh_labels(rect);
        let hover_pos = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p));
        // the years are written over the dots on plates, and the plate wins: a dot under it is not hovered (LINK-033)
        let avoid = self.center_label(cam);
        let plates = self.rings.as_ref().map(|a| rings_draw::year_plates(&painter, cam, &a.rings, if compact { 24.0 } else { 14.0 }, avoid, &self.labels.out)).unwrap_or_default();
        self.year_labels = plates.iter().map(|p| (p.rect, p.year)).collect();
        let over_plate = hover_pos.is_some_and(|p| self.year_labels.iter().any(|(r, _)| r.contains(p)));
        let hovered = self.node_at(cam, hover_pos.filter(|_| !over_plate));
        let highlight = self.dragging.or(hovered);
        // the ages are counted from the open note in the side panel's graph (LINK-052); the graph tab has the note that was clicked
        if compact {
            self.select(current_key.clone());
        }
        if let Some(i) = hovered {
            self.hover_tooltip(&resp, i);
        }
        let lit = self.lit_place(highlight, current_key.as_deref());
        if let Some(a) = &self.rings {
            rings_draw::draw(&painter, cam, a, lit, &self.labels);
        }
        self.draw_edges(&painter, cam, highlight);
        // the colours of the people: looked up again only when the theme, the person colours or the nodes changed (PPL-018)
        self.people.refresh(&self.nodes);
        self.draw_nodes(&painter, cam, highlight, current_key.as_deref(), compact);
        self.draw_legend(&painter, rect, compact);
        rings_draw::draw_years(&painter, &plates, lit.map(|(y, _)| y));
        if resp.has_focus() {
            self.draw_keyboard(&painter, cam, rect, keys);
            crate::clickable::focus_ring(ui, &resp);
        }
        if let Some(text) = &self.labels.sticky {
            rings_draw::draw_sticky(&painter, rect, text);
        }
        let unlinked = self.draw_hint(&painter, rect);
        let sign = compact_sign(self.hidden(), filter_ui::off_count(&self.filter, &self.facts), filter_ui::focus_text(&self.filter).as_deref(), self.layout == Layout::Rings);
        if compact && !sign.is_empty() {
            painter.text(rect.left_bottom() + Vec2::new(6.0, -4.0), Align2::LEFT_BOTTOM, sign, theme::mark_font(), theme::palette().muted);
        }
        // one hint at a time: without any link the line about the dates stays away (LINK-037)
        if !unlinked && self.no_dates() {
            let galley = painter.layout(NO_DATES.to_string(), theme::body_font(), theme::palette().muted, (rect.width() - 16.0).max(40.0));
            painter.galley(rect.left_top() + Vec2::new(8.0, 6.0), galley, theme::palette().muted);
        }
        // the menu lists the years and types of the whole vault (PERF-091)
        let by_key = resp.has_focus() && crate::clickable::menu_key::pressed(ui.ctx());
        if by_key {
            self.menu_target = self.ringed().map(|i| self.nodes[i].key.clone());
        }
        if by_key || resp.secondary_clicked() || resp.context_menu_opened() {
            self.complete_facts(vault);
        }
        let menu = self.node_menu(&resp, hovered, compact, prefs.roster);
        let click = self.interact(ui, &resp, hovered, cam);
        if !compact && resp.clicked_by(egui::PointerButton::Primary) && self.select(hovered.map(|i| self.nodes[i].key.clone())) {
            ui.ctx().request_repaint();
        }
        tool.or(menu).or(click).or(typed).or_else(|| self.escape(ui, &resp))
    }

    /// The line in the middle of the graph, or at its top: what the search found, else that nothing is linked; whether it is the
    /// latter.
    fn draw_hint(&self, painter: &egui::Painter, rect: egui::Rect) -> bool {
        // with a term, a graph of hits has no links at depth 0: it says what the search found instead (LINK-078)
        if let Some(text) = self.search_message() {
            painter.text(rect.center(), Align2::CENTER_CENTER, text, theme::body_font(), theme::palette().muted);
            return false;
        }
        if !self.edges.is_empty() || self.search.active {
            return false;
        }
        // in the middle of an empty view; above the dots when notes are drawn, so that none of them lies under the words (#1694)
        let (at, side) = match self.nodes.is_empty() {
            true => (rect.center(), Align2::CENTER_CENTER),
            false => (rect.center_top() + Vec2::new(0.0, 6.0), Align2::CENTER_TOP),
        };
        painter.text(at, side, "No linked notes yet", theme::body_font(), theme::palette().muted);
        true
    }

    /// Esc in the graph shows every month again when it is focused on one (LINK-039): while the pointer is over the graph or it has the
    /// keyboard, and no popup is open (it takes the key to close itself).
    fn escape(&self, ui: &Ui, resp: &Response) -> Option<GraphClick> {
        self.filter.focus?;
        if !(resp.hovered() || resp.has_focus()) || egui::Popup::is_any_open(ui.ctx()) {
            return None;
        }
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)).then(|| self.all_months())
    }

    /// What a click on empty ground at `at` does (LINK-039): on a month part of a ring, with no month focused on, it focuses on that
    /// month (`Some(Some((year, month 1 to 12)))`); outside the rings, with one focused on, it shows every month again
    /// (`Some(None)`); else nothing: inside the rings with a month focused on, a week or a day has no filter of its own.
    fn month_target(&self, cam: Cam, at: Pos2) -> Option<Option<(i32, u32)>> {
        let hit = rings::month_at(&self.rings.as_ref()?.rings, (at - cam.center) / cam.zoom);
        match (hit, self.filter.focus) {
            (Some((year, month)), None) => Some(Some((year, month + 1))),
            (None, Some(_)) => Some(None),
            _ => None,
        }
    }

    fn ring_click(&self, cam: Cam, at: Pos2) -> Option<GraphClick> {
        let focus = self.month_target(cam, at)?;
        Some(GraphClick::Filter(GraphFilter { focus, ..self.filter.clone() }))
    }

    /// What a click at `at` would do, for the tooltip (LINK-039).
    fn month_hint(&self, cam: Cam, at: Pos2) -> Option<String> {
        Some(match self.month_target(cam, at)? {
            Some((year, month)) => crate::i18n::tr_args("graph-month-only", &[("month", crate::time::MONTHS[month as usize - 1]), ("year", &year.to_string())]),
            None => crate::i18n::tr("graph-month-all"),
        })
    }

    /// The filter as it is, with no month focused on (LINK-039).
    fn all_months(&self) -> GraphClick {
        GraphClick::Filter(GraphFilter { focus: None, ..self.filter.clone() })
    }

    /// Whether the year rings have no date to show (LINK-037): every note shown lies on the spiral in the middle, and the filter has not
    /// switched a year or month off (then the dates are only hidden, and the sign says how many filters are off).
    fn no_dates(&self) -> bool {
        let dates_off = filter_ui::off_count(&self.filter, &self.facts) - usize::from(self.filter.undated_off) - filter_ui::types_off_count(&self.filter, &self.facts);
        self.layout == Layout::Rings && dates_off == 0 && !self.nodes.is_empty() && self.nodes.iter().all(|n| n.day.is_none())
    }

    /// The right-click menu of a node and of the empty area, with the **Filter** submenu (LINK-030, LINK-048).
    fn node_menu(&mut self, resp: &Response, hovered: Option<usize>, compact: bool, roster: Roster) -> Option<GraphClick> {
        if resp.secondary_clicked() {
            self.menu_target = hovered.map(|i| self.nodes[i].key.clone());
        }
        // a tag node has no menu of a note: the menu of the empty area
        let node = self.menu_target.as_deref().and_then(|k| self.nodes.iter().find(|n| n.key == k)).filter(|n| !tags::is_tag(n));
        let list: &[String] = if compact { &self.left_out } else { &[] };
        let focus_key = self.focus.as_deref().map(crate::vault::rel_to_string);
        let mut out = None;
        // the compact graph has no line above it: its menu is where the layout is switched (LINK-031); every menu has the Filter submenu (LINK-048)
        let shown = compact.then_some(menu::Compact { layout: self.layout, colours: self.colouring.mode, dates: self.dates, left_out: &self.left_out, own: sync_ui::Own { id: &self.id, history: self.save.history(), roster } });
        let filtering = menu::Filtering { filter: &self.filter, facts: &self.facts, history: &self.history, swatches: self.type_swatches() };
        crate::clickable::menu_key::context_menu(resp, false, |ui| out = menu::items(ui, node, focus_key.as_deref(), list, &filtering, shown.as_ref()));
        out
    }

    /// The line above the graph; whether a choice changed that needs the graph made again, and what a click in it asks for.
    fn toolbar(&mut self, ui: &mut Ui, roster: Roster) -> (bool, Option<GraphClick>) {
        ui.horizontal_wrapped(|ui| {
            let mut changed = false;
            let mut click = back::buttons(ui, &self.history);
            // the search field, its kinds and its depth (LINK-077, LINK-079, LINK-084)
            self.search_group(ui);
            changed |= crate::clickable::pointer(ui.checkbox(&mut self.show_missing, "Show missing notes")).changed();
            changed |= crate::clickable::pointer(ui.checkbox(&mut self.show_orphans, "Show unlinked notes")).changed();
            if ui.button(crate::i18n::tr("graph-show-all")).on_hover_text(crate::i18n::tr("graph-show-all-tip")).clicked() {
                self.auto_fit = true;
                self.fit_to = None;
                self.glide = None;
                if self.filter.focus.is_some() {
                    click = Some(self.all_months());
                }
            }
            let pin = follow::pin_button(ui, self.follow);
            #[cfg(test)]
            {
                self.pin_rect = pin.rect;
            }
            if pin.clicked() {
                click = Some(GraphClick::Follow(!self.follow));
            }
            ui.menu_button(format!("Layout: {}", self.layout.label()), |ui| click = menu::layouts(ui, self.layout));
            // the tag forces are an option of the force-directed layout: the year rings fix the places (LINK-059, LINK-068)
            if self.layout == Layout::Force {
                if let Some(c) = tags::forces_button(ui, &self.tag_forces, &self.facts.vault_tags) {
                    click = Some(c);
                }
            }
            let mode = self.colouring.mode;
            ui.menu_button(colours::button_text(mode), |ui| click = colours::choices(ui, mode));
            if self.layout == Layout::Rings {
                let by = ui.menu_button(crate::i18n::tr_args("graph-rings-by-now", &[("date", self.dates.label().as_str())]), |ui| menu::dates(ui, self.dates));
                by.response.on_hover_text(crate::i18n::tr("graph-rings-by-tip"));
                if let Some(c) = by.inner.flatten() {
                    click = Some(c);
                }
            }
            if let Some(c) = filter_ui::button(ui, &self.filter, &self.facts, &self.left_out, self.type_swatches()) {
                click = Some(c);
            }
            // the name of the view, Sync and Open (LINK-070 to LINK-045)
            if let Some(c) = sync_ui::name_menu(ui, &mut self.name) {
                click = Some(c);
            }
            let own = sync_ui::Own { id: &self.id, history: self.save.history(), roster };
            let (synced, opened) = (sync_ui::sync_menu(ui, &own), sync_ui::open_menu(ui, &own));
            if let Some(c) = synced.or(opened) {
                click = Some(c);
            }
            ui.label(egui::RichText::new(self.count_text()).color(theme::palette().muted));
            if self.total > DEFAULT_LIMIT {
                let text = if self.show_all { self.limit_only_text() } else { crate::i18n::tr_args("graph-limit-show-all", &[("total", &self.total.to_string())]) };
                let why = if self.layout == Layout::Rings { crate::i18n::tr("graph-limit-why-newest") } else { crate::i18n::tr("graph-limit-why-linked") };
                if ui.button(text).on_hover_text(why).clicked() {
                    self.show_all = !self.show_all;
                    changed = true;
                }
            }
            if !self.left_out.is_empty() {
                let list = &self.left_out;
                ui.menu_button(crate::i18n::tr_count("graph-left-out-n", list.len()), |ui| click = menu::entries(ui, list));
            }
            // the three dots: Graph settings… (LINK-053)
            if let Some(c) = colours::more_button(ui) {
                click = Some(c);
            }
            (changed, click)
        })
        .inner
    }

    /// What the limit keeps, in the words of the layout: the most linked notes, or the newest in the year rings (LINK-029).
    fn limit_only_text(&self) -> String {
        if self.layout == Layout::Rings {
            crate::i18n::tr("graph-limit-only-newest")
        } else {
            crate::i18n::tr("graph-limit-only-linked")
        }
    }

    /// The count above the graph: one text, with the hidden notes in it when there are some (LINK-029).
    fn count_text(&self) -> String {
        let links = match self.hidden_links {
            0 => crate::i18n::tr_count("graph-count-links", self.link_count),
            n => crate::i18n::tr_args("graph-count-links-hidden", &[("links", &self.link_count.to_string()), ("hidden", &n.to_string())]),
        };
        let tags = match self.nodes.len().saturating_sub(self.note_count) {
            0 => String::new(),
            n => format!(" · {}", crate::i18n::tr_count("graph-count-tags", n)),
        };
        if let Some(notes) = self.search_count_text() {
            return format!("{notes} · {links}{tags}");
        }
        if self.hidden() > 0 {
            let args = [("shown", self.note_count.to_string()), ("total", self.total.to_string())];
            let args: Vec<(&str, &str)> = args.iter().map(|(k, v)| (*k, v.as_str())).collect();
            let notes = if self.layout == Layout::Rings { crate::i18n::tr_args("graph-count-limited-newest", &args) } else { crate::i18n::tr_args("graph-count-limited-linked", &args) };
            format!("{notes} · {links}{tags}")
        } else {
            format!("{} · {links}{tags}", crate::i18n::tr_count("graph-count-notes", self.note_count))
        }
    }

    /// The zoom to fit, one step towards its target while it is on; whether it still has to move (PERF-013).
    fn fit(&mut self, rect: Rect, compact: bool) -> bool {
        // a month with no note has its ring all the same (LINK-039): there is something to fit
        if !self.auto_fit || (self.pos.is_empty() && self.rings.as_ref().is_none_or(|a| a.rings.is_empty())) {
            return false;
        }
        // all of it, with room round it; or a label of the rings that was clicked, or one month of a ring, as close as the zoom goes
        // (LINK-075, LINK-039)
        let clicked = self.fit_to.and_then(|t| {
            let ring = self.rings.as_ref()?.rings.iter().find(|r| r.year == t.year())?;
            Some((t.bbox(ring), self.target_zoom(rect, t, ring)))
        });
        let month = clicked.map(|c| c.0).or_else(|| self.month_box());
        let (lo, hi) = month.unwrap_or_else(|| self.bounds());
        let (room, floor, most) = if month.is_some() { (16.0, 10.0, self.zoom_range().1) } else { (80.0, 60.0, if compact { 1.6 } else { 2.2 }) };
        let target = clicked.map_or_else(|| self.box_zoom(rect, (lo, hi), room, floor, most), |c| c.1);
        let near = (target - self.zoom).abs() <= FIT_NEAR;
        self.zoom = if near { target } else { self.zoom + (target - self.zoom) * 0.2 };
        self.offset = -((lo + hi) / 2.0) * self.zoom;
        !near
    }

    /// The zoom that fits the box `lo..hi` in `rect` with `room` points round it (and at least `floor` units of box), at 0.85 of the view, kept
    /// between the least zoom of the layout and `most`: the one rule of the zoom to fit and of the labels that say where a click goes (LINK-076).
    fn box_zoom(&self, rect: Rect, (lo, hi): (Vec2, Vec2), room: f32, floor: f32, most: f32) -> f32 {
        let ext = (hi - lo).max(Vec2::splat(floor)) + Vec2::splat(room);
        ((rect.width() / ext.x).min(rect.height() / ext.y) * 0.85).clamp(if self.rings.is_some() { self.zoom_range().0 } else { 0.3 }, most)
    }

    /// The corners of what the graph covers: the notes, or the whole disc of the rings, which has its middle at the origin.
    fn bounds(&self) -> (Vec2, Vec2) {
        if let Some(a) = &self.rings {
            // the tag nodes beside the rings are in the picture too (LINK-068)
            let (mut lo, mut hi) = (Vec2::splat(-a.radius), Vec2::splat(a.radius));
            for p in self.pos.iter().skip(self.note_count) {
                lo = lo.min(*p);
                hi = hi.max(*p);
            }
            return (lo, hi);
        }
        let mut lo = Vec2::splat(f32::MAX);
        let mut hi = Vec2::splat(f32::MIN);
        for p in &self.pos {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        (lo, hi)
    }

    /// The box of the month the graph is focused on, in its ring (LINK-039).
    fn month_box(&self) -> Option<(Vec2, Vec2)> {
        let (year, month) = self.filter.focus?;
        let ring = self.rings.as_ref()?.rings.iter().find(|r| r.year == year)?;
        Some(rings::month_box(ring, month.saturating_sub(1)))
    }

    /// The least and the most the view can be zoomed to: the rings of many years need a wider view, and the days of a month a close one
    /// (LINK-038).
    fn zoom_range(&self) -> (f32, f32) {
        if self.rings.is_some() {
            (0.04, RINGS_ZOOM_MAX)
        } else {
            (0.15, 5.0)
        }
    }

    /// Zoom with the wheel or a pinch, about the pointer.
    fn wheel(&mut self, ui: &Ui, resp: &Response, rect: Rect) {
        if !resp.contains_pointer() {
            return;
        }
        crate::interface_size::claim_wheel(ui.ctx());
        let (scroll, zd, hover) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta(), i.pointer.hover_pos()));
        let factor = if zd != 1.0 { zd } else { (scroll * 0.002).exp() };
        let Some(h) = hover.filter(|_| factor != 1.0) else { return };
        self.auto_fit = false;
        self.glide = None;
        let center = rect.center() + self.offset;
        let before = (h - center) / self.zoom;
        self.zoom = (self.zoom * factor).clamp(self.zoom_range().0, self.zoom_range().1);
        let after = (h - center) / self.zoom;
        self.offset += (after - before) * self.zoom;
    }

    /// The year and month (0 to 11) of the note pointed at, else of the open one, whose ring and part of the ring are tinted; none for a
    /// note without a date and in the other layout (LINK-033). Looks up one note.
    fn lit_place(&self, highlight: Option<usize>, current_key: Option<&str>) -> Option<(i32, u32)> {
        self.rings.as_ref()?;
        let i = highlight.or_else(|| current_key.and_then(|k| self.nodes.iter().position(|n| n.key == k)))?;
        let (year, month, _, _) = rings::civil(self.nodes[i].day?);
        Some((year, month))
    }

    /// Where the name of the open note of the local graph is written, which the years keep clear of.
    fn center_label(&self, cam: Cam) -> Option<Rect> {
        let n = self.center?;
        let p = cam.to_screen(self.pos[n]);
        let width = self.nodes[n].label.chars().count() as f32 * 6.5 + 8.0;
        Some(Rect::from_center_size(p + Vec2::new(0.0, self.dot(n) + 12.0), Vec2::new(width, 16.0)))
    }

    /// The node under the pointer, the nearest one.
    fn node_at(&self, cam: Cam, hover: Option<Pos2>) -> Option<usize> {
        let hp = hover?;
        let dist = |i: usize| (cam.to_screen(self.pos[i]) - hp).length();
        // a dot is drawn at most twice its size (`draw_nodes`); the zoom of the rings goes much further, the dot to hit stays as drawn
        let scale = if self.rings.is_some() { cam.zoom.clamp(0.6, 2.0) } else { cam.zoom.max(0.6) };
        (0..self.nodes.len()).filter(|i| dist(*i) < self.dot(*i) * scale + 4.0).min_by(|a, b| dist(*a).partial_cmp(&dist(*b)).unwrap_or(std::cmp::Ordering::Equal))
    }

    /// The radius of the dot of a node, in graph units: by its links, and not wider than the room the rings give a note.
    fn dot(&self, i: usize) -> f32 {
        let r = radius(self.degree[i]);
        if self.rings.is_some() {
            r.min(rings::PITCH * 0.45)
        } else {
            r
        }
    }

    /// Whether the link `e` is drawn: one a busy note leaves out (LINK-036) only when the open note of the local graph or the
    /// hovered or held one is at either end of it.
    fn link_shown(&self, e: usize, highlight: Option<usize>) -> bool {
        let (a, b) = self.edges[e];
        self.hidden_edges.get(e) != Some(&true) || [a, b].iter().any(|i| Some(*i) == highlight || Some(*i) == self.center)
    }

    fn draw_edges(&self, painter: &Painter, cam: Cam, highlight: Option<usize>) {
        // on the rings the links are faint, so the rings stay readable; the ones of the note in focus are as strong as ever
        let faint = if self.rings.is_some() { 0.4 } else { 1.0 };
        for (e, (a, b)) in self.edges.iter().enumerate() {
            if e >= self.link_count {
                self.draw_tag_link(painter, cam, (*a, *b), highlight);
                continue;
            }
            if !self.link_shown(e, highlight) {
                continue;
            }
            // the links of the open note are not faint: they are what the local graph is about
            let faint = if [*a, *b].iter().any(|i| Some(*i) == self.center) { 1.0 } else { faint };
            let lit = highlight.map(|h| h == *a || h == *b).unwrap_or(false);
            let col = if lit {
                theme::palette().accent
            } else if highlight.is_some() {
                theme::palette().graph_edge_dim.gamma_multiply(faint)
            } else {
                theme::palette().graph_edge.gamma_multiply(faint)
            };
            painter.line_segment([cam.to_screen(self.pos[*a]), cam.to_screen(self.pos[*b])], Stroke::new(if lit { 1.6 } else { 1.0 }, col));
        }
    }

    /// The line from a note to a tag node (LINK-069): thinner and fainter than a link, in the colour of the tag.
    fn draw_tag_link(&self, painter: &Painter, cam: Cam, (a, b): (usize, usize), highlight: Option<usize>) {
        let base = self.tag_fill(b).unwrap_or(theme::palette().graph_edge);
        let col = if highlight.is_some_and(|h| h == a || h == b) {
            theme::palette().accent
        } else if highlight.is_some() {
            base.gamma_multiply(0.15)
        } else {
            base.gamma_multiply(0.45)
        };
        painter.line_segment([cam.to_screen(self.pos[a]), cam.to_screen(self.pos[b])], Stroke::new(0.8, col));
    }

    /// The colour of the tag node `i`; none for a note (LINK-069).
    fn tag_fill(&self, i: usize) -> Option<egui::Color32> {
        self.tag_fills.get(i.checked_sub(self.note_count)?).copied()
    }

    fn draw_nodes(&self, painter: &Painter, cam: Cam, highlight: Option<usize>, current_key: Option<&str>, compact: bool) {
        let zoom = cam.zoom;
        let neighbours: Vec<usize> = match highlight {
            Some(h) => self
                .edges
                .iter()
                .filter_map(|(a, b)| {
                    if *a == h {
                        Some(*b)
                    } else if *b == h {
                        Some(*a)
                    } else {
                        None
                    }
                })
                .collect(),
            None => vec![],
        };
        for (i, n) in self.nodes.iter().enumerate() {
            let p = cam.to_screen(self.pos[i]);
            if !painter.clip_rect().expand(40.0).contains(p) {
                continue;
            }
            let r = self.dot(i) * zoom.clamp(0.5, 2.0);
            let is_current = current_key == Some(n.key.as_str());
            let dim = highlight.is_some() && highlight != Some(i) && !neighbours.contains(&i);
            // the fill of a person, else of a tag, the colour mode or the kind of file, and the ring that marks the open note (LINK-051, PPL-018)
            // a tag is a rounded square, a note a circle (LINK-069)
            self.look_of(i, is_current || highlight == Some(i), dim).paint(painter, p, r, tags::is_tag(n));
            // a hit of the term has a ring, a note the depth brought has none (LINK-081)
            if self.is_hit(i) {
                painter.circle_stroke(p, r + 3.0, Stroke::new(1.5, theme::palette().accent));
            }
            let show_label = zoom > if self.rings.is_some() { 1.6 } else { 0.55 } || highlight == Some(i) || neighbours.contains(&i) || is_current;
            if show_label && !(compact && dim) {
                let tc = if dim { theme::palette().muted.gamma_multiply(0.5) } else { theme::palette().text };
                painter.text(p + Vec2::new(0.0, r + 3.0), Align2::CENTER_TOP, &n.label, FontId::proportional(if compact { 11.0 } else { 12.5 }), tc);
            }
        }
    }

    /// Dragging a node or the view, the cursor, a click on a node.
    fn interact(&mut self, ui: &Ui, resp: &Response, hovered: Option<usize>, cam: Cam) -> Option<GraphClick> {
        if resp.drag_started() {
            // a dot on a ring has its place: dragging it pans the view (LINK-031)
            self.dragging = hovered.filter(|_| self.rings.is_none());
        }
        if resp.dragged() {
            let d = resp.drag_delta();
            match self.dragging {
                // a node held still moves nothing: no step, no repaint (PERF-013)
                Some(i) if d != Vec2::ZERO => {
                    self.pos[i] += d / self.zoom;
                    self.warm(DRAG_RUN);
                }
                Some(_) => {}
                None => {
                    self.auto_fit = false;
                    self.glide = None;
                    self.offset += d;
                }
            }
        }
        if resp.drag_stopped() {
            self.dragging = None;
        }
        // (`clicked()` is also Enter on the focused picture, which is the ring's)
        let clicked = resp.clicked_by(egui::PointerButton::Primary);
        // a label written on the rings (a year, a month, a week or a day): a click zooms into it (LINK-075); a note under a week or a day wins
        let label = ui.input(|i| i.pointer.hover_pos()).filter(|p| resp.rect.contains(*p)).and_then(|p| self.label_at(cam, p)).filter(|t| hovered.is_none() || matches!(t, rings_labels::Target::Year(_)));
        if hovered.is_some() || label.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if let Some(target) = label {
            resp.clone().on_hover_text(self.label_hint(target));
        }
        if let Some(target) = label.filter(|_| clicked) {
            return self.label_click(ui.ctx(), target);
        }
        // empty ground of a ring or outside the rings (LINK-039)
        if hovered.is_none() && label.is_none() {
            let at = ui.input(|i| i.pointer.hover_pos()).filter(|p| resp.rect.contains(*p));
            if let Some(month) = at.and_then(|p| self.month_hint(cam, p)) {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                resp.clone().on_hover_text(month);
            }
            if let Some(c) = clicked.then(|| resp.interact_pointer_pos().and_then(|p| self.ring_click(cam, p))).flatten() {
                return Some(c);
            }
        }
        self.open_node(hovered.filter(|_| clicked)?)
    }
}

pub enum GraphClick {
    Open(PathBuf),
    /// open the note at the line and column (0-based, bytes) of the first match of the term: a click on a hit (LINK-082)
    OpenAt {
        rel: PathBuf,
        line: usize,
        col: usize,
    },
    Create(String),
    /// leave the note with this key out of the graph (LINK-030)
    LeaveOut(String),
    /// bring the note with this key back
    BringBack(String),
    /// bring every note back
    BringAllBack,
    /// lay the graphs out like this (LINK-031)
    Layout(Layout),
    /// the year rings of the view go by this date (LINK-056)
    RingsBy(DateBy),
    /// the filter of the graphs is now this (LINK-034 to LINK-036)
    Filter(GraphFilter),
    /// follow the open note, or not: a switch of the view (LINK-040)
    Follow(bool),
    /// undo the newest step of the filter or of the notes left out; and do the newest undone step again (LINK-054, LINK-055)
    Back,
    Forward,
    /// fill the notes like this: a switch of the view, not copied by Pull and Push (LINK-051)
    Colours(colours::Mode),
    /// the tags the force-directed layout pulls together, with their strengths: the view's own, copied by Pull and Push (LINK-059)
    TagForces(Vec<tags::TagForce>),
    /// open Settings on the Graph tab: the three dots (LINK-053)
    Settings,
    /// the name of the view was edited (LINK-070)
    Renamed,
    /// take the layout and the filter of this other view into the view the click came from (LINK-071)
    Pull(GraphId),
    /// send the layout and the filter of the view the click came from to this other view (LINK-071)
    Push(GraphId),
    /// open the saved view with this id in its tab (LINK-045)
    OpenSaved(GraphId),
    /// delete the saved file of the view with this id (LINK-045)
    Forget(GraphId),
    /// put the version of the history with this index into the view (LINK-045)
    Restore(usize),
    /// the Open menu was opened: read the saved views again (LINK-045)
    RefreshSaved,
    /// make a new graph view in a new tab (LINK-070)
    NewView,
    /// save the view now (LINK-072)
    SaveNow,
}

/// What the year rings say when no note shown has a date (LINK-037), in the picture of both graphs.
const NO_DATES: &str = "None of these notes has a date yet, so they all lie in the middle. A date comes from created: in a note's properties or from a date at the start of its file name.";

/// The small sign of the compact graph, which has no line above it: notes the limit leaves out (LINK-029), the month the graph is
/// focused on (LINK-039) and the years, months or undated notes the filter has off (LINK-034).
fn compact_sign(hidden: usize, off: usize, focus: Option<&str>, newest: bool) -> String {
    let filter = match (focus, off) {
        (None, 0) => None,
        (None, n) => Some(crate::i18n::tr_args("graph-sign-filter-off", &[("off", &n.to_string())])),
        (Some(f), 0) => Some(crate::i18n::tr_args("graph-sign-filter-focus", &[("focus", f)])),
        (Some(f), n) => Some(crate::i18n::tr_args("graph-sign-filter-focus-off", &[("focus", f), ("off", &n.to_string())])),
    };
    let hide = |hidden: usize| {
        let n = hidden.to_string();
        let args = [("hidden", n.as_str())];
        if newest {
            crate::i18n::tr_args("graph-sign-older-hidden", &args)
        } else {
            crate::i18n::tr_args("graph-sign-hidden", &args)
        }
    };
    let parts = [(hidden > 0).then(|| hide(hidden)), filter];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// Where the notes of a graph start when it is new: a deterministic spiral.
fn spiral(i: usize) -> Vec2 {
    let a = i as f32 * 2.399;
    let r = 30.0 * (i as f32 + 1.0).sqrt();
    Vec2::new(a.cos() * r, a.sin() * r)
}

/// A new note of a graph that was there before starts beside the notes it is linked to that stay,
/// so it does not fly in from the middle (PERF-014); one without such a link starts on the spiral.
fn place_new(pos: &mut [Option<Vec2>], edges: &[(usize, usize)]) {
    let mut sum = vec![(Vec2::ZERO, 0u32); pos.len()];
    for (a, b) in edges {
        if let Some(pb) = pos[*b] {
            sum[*a].0 += pb;
            sum[*a].1 += 1;
        }
        if let Some(pa) = pos[*a] {
            sum[*b].0 += pa;
            sum[*b].1 += 1;
        }
    }
    for (i, (s, count)) in sum.into_iter().enumerate() {
        if pos[i].is_none() && count > 0 {
            let a = i as f32 * 2.399;
            pos[i] = Some(s / count as f32 + Vec2::new(a.cos(), a.sin()) * 30.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::FileKind;

    fn vault(n: usize) -> (Vault, test_dir::TestDir) {
        let dir = test_dir::TestDir::new(&format!("graph-{n}"));
        for i in 0..n {
            std::fs::write(dir.join(format!("N{i}.md")), format!("[[N{}]] [[N{}]]", (i + 1) % n, (i * 7 + 3) % n)).unwrap();
        }
        (Vault::open(&dir).unwrap(), dir)
    }

    // spec: PERF-007
    #[test]
    fn perf_007_a_frame_makes_up_to_three_steps_but_one_when_its_time_is_used_up() {
        let (v, _dir) = vault(40);
        let mut g = GraphView::new(false);
        g.rebuild(&v);
        assert_eq!(g.relax(Duration::from_secs(60)), 3, "three steps while it moves");
        assert_eq!(g.relax(Duration::ZERO), 1, "one step, however little time there is");
        g.run = Run::default();
        assert_eq!(g.relax(Duration::from_secs(60)), 0, "nothing while it rests");
    }

    // spec: PERF-003
    #[cfg(feature = "bench")]
    #[test]
    fn perf_003_a_step_allocates_nothing_once_its_buffers_have_grown() {
        // 40 notes are worked out pair by pair, 700 by quadtree
        for n in [40, 700] {
            let (v, _dir) = vault(n);
            let mut g = GraphView::new(false);
            g.rebuild(&v);
            for _ in 0..30 {
                g.step(); // the buffers grow here
            }
            // the counter is the process's (other tests run beside this one): the quietest try counts
            let quietest = (0..300)
                .map(|_| {
                    let before = crate::bench::alloc::snapshot().allocs;
                    g.step();
                    crate::bench::alloc::snapshot().allocs - before
                })
                .min()
                .unwrap();
            assert_eq!(quietest, 0, "a step of a graph of {n} notes allocates");
        }
    }

    // spec: PERF-003
    #[test]
    fn perf_003_a_big_graph_settles_into_a_spread_out_layout_like_a_small_one() {
        let (v, _dir) = vault(700);
        let mut g = GraphView::new(false);
        g.rebuild(&v);
        for _ in 0..60 {
            g.step();
        }
        // not collapsed on one spot, not flung away, and every position is a number
        assert!(g.pos.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
        let mean_r = g.pos.iter().map(|p| p.length()).sum::<f32>() / g.pos.len() as f32;
        assert!((50.0..5000.0).contains(&mean_r), "{mean_r}");
        let near = g.pos.windows(2).filter(|w| (w[0] - w[1]).length() < 1.0).count();
        assert!(near < 20, "{near} neighbours on top of each other");
    }

    // ------------------------------------------------------------ the interaction, with real pointer events

    /// A graph view in a headless egui context of 400 x 400 points; the view fills the screen.
    struct Frames {
        ctx: egui::Context,
        t: f64,
        _dir: test_dir::TestDir,
        vault: Vault,
        g: GraphView,
        /// what the last frame returned, the cursor it asked for, the text it painted
        click: Option<GraphClick>,
        cursor: egui::CursorIcon,
        text: Vec<String>,
        /// the text painted and where its middle is on the screen
        boxes: Vec<(String, Pos2)>,
        /// whether the last frame asked for another one at once
        repaint: bool,
        /// the narrow view of the side panel (no line above the graph)
        compact: bool,
        /// the size of the window
        screen: Vec2,
        /// the notes the vault's settings leave out of the graph (LINK-030)
        left_out: Vec<String>,
        /// the layout the view is given (LINK-031)
        layout: Layout,
        /// the filter the view is given (LINK-034)
        filter: GraphFilter,
        /// whether the weeks of the rings start on Monday (the calendar's setting, LINK-038)
        week_monday: bool,
        /// whether the graph tab follows the open note (the view's switch, LINK-040)
        follow: bool,
        /// the views in memory and the saved ones the menus list (LINK-071, LINK-045)
        live: Vec<views::Entry>,
        saved: Vec<views::Entry>,
        /// the colour mode the view is given (LINK-051), the colours the person chose and the note types there are
        colour_mode: colours::Mode,
        type_colours: Vec<TypeColour>,
        registry: Registry,
        /// the worker of the search the view asks (LINK-083)
        worker: SearchWorker,
        keys: crate::keys::Keymap,
        /// the circles painted without a fill, by their middle and their radius: the rings of the hits (LINK-081)
        rings: Vec<(Pos2, f32)>,
        /// the note that is open in the window, by its path (the vault graph marks it, LINK-033)
        current: Option<PathBuf>,
        /// the colour the last frame painted each text with, when it was not its own (the year of a ring in the accent)
        colours: Vec<(String, Option<egui::Color32>)>,
        /// the accessibility tree as the frames sent it: what each node is, what it is called, what names it, and which one has the focus
        a11y: HashMap<egui::accesskit::NodeId, (egui::accesskit::Role, String, Vec<egui::accesskit::NodeId>)>,
        focused: Option<egui::accesskit::NodeId>,
    }

    fn collect_text(shape: &egui::Shape, out: &mut Vec<(String, Pos2)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.pos + t.galley.rect.center().to_vec2())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| collect_text(s, out)),
            _ => {}
        }
    }

    fn collect_rings(shape: &egui::Shape, out: &mut Vec<(Pos2, f32)>) {
        match shape {
            egui::Shape::Circle(c) if c.fill == egui::Color32::TRANSPARENT && c.stroke.width > 0.0 => out.push((c.center, c.radius)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| collect_rings(s, out)),
            _ => {}
        }
    }

    fn collect_colours(shape: &egui::Shape, out: &mut Vec<(String, Option<egui::Color32>)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.override_text_color)),
            egui::Shape::Vec(v) => v.iter().for_each(|s| collect_colours(s, out)),
            _ => {}
        }
    }

    impl Frames {
        /// A vault of `files` (name, text), the view built and still: no physics, no auto fit, zoom 1, no offset.
        fn new(tag: &str, files: &[(&str, &str)]) -> Frames {
            Frames::of(tag, files.iter().map(|(n, t)| (n.to_string(), t.to_string())).collect())
        }

        /// The same for files made by a test.
        fn of(tag: &str, files: Vec<(String, String)>) -> Frames {
            let dir = test_dir::TestDir::new(&format!("graph-ui-{tag}"));
            for (name, text) in &files {
                std::fs::write(dir.join(name), text).unwrap();
            }
            let vault = Vault::open(&dir).unwrap();
            let ctx = egui::Context::default();
            crate::theme::apply(&ctx);
            ctx.enable_accesskit();
            let mut f = Frames {
                ctx,
                t: 0.0,
                _dir: dir,
                vault,
                g: GraphView::new(false),
                click: None,
                cursor: egui::CursorIcon::Default,
                text: vec![],
                boxes: vec![],
                repaint: false,
                compact: true,
                screen: Vec2::splat(400.0),
                left_out: vec![],
                layout: Layout::Force,
                filter: GraphFilter::default(),
                week_monday: true,
                follow: false,
                live: vec![],
                saved: vec![],
                a11y: HashMap::new(),
                focused: None,
                current: None,
                colours: vec![],
                colour_mode: colours::Mode::Off,
                type_colours: vec![],
                registry: Registry::new(&[]),
                worker: SearchWorker::default(),
                keys: crate::keys::Keymap::default(),
                rings: vec![],
            };
            f.frame(vec![]);
            f.g.auto_fit = false;
            f.g.zoom = 1.0;
            f.g.offset = Vec2::ZERO;
            f.g.run = Run::default();
            f
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.t += 0.05;
            self.worker.begin_frame(&self.ctx);
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.screen)), time: Some(self.t), events, ..Default::default() };
            let (g, vault) = (&mut self.g, &self.vault);
            let mut click = None;
            let compact = self.compact;
            let left_out = self.left_out.clone();
            let (current, filter, live, saved) = (self.current.clone(), self.filter.clone(), self.live.clone(), self.saved.clone());
            // the view owns its layout, filter and follow switch (LINK-070): the test sets them as the window would by a click
            g.set_layout(self.layout);
            g.set_filter(filter.clone());
            g.set_follow(self.follow);
            g.set_colours(self.colour_mode);
            let (type_colours, registry) = (self.type_colours.clone(), self.registry.clone());
            let (worker, keys) = (&mut self.worker, &self.keys);
            let mut out = self.ctx.run_ui(raw, |ui| {
                click = g.ui(
                    ui,
                    vault,
                    current.as_deref(),
                    compact,
                    Prefs { left_out: &left_out, week_monday: self.week_monday, numbers: &filter, roster: Roster { live: &live, saved: &saved }, types: &registry, type_colours: &type_colours, prefixes: Prefixes::default() },
                    Env { epoch: vault.index_epoch(), worker, keys },
                )
            });
            out.textures_delta.clear();
            if click.is_some() {
                self.click = click;
            }
            if let Some(tree) = out.platform_output.accesskit_update.take() {
                for (id, n) in tree.nodes {
                    self.a11y.insert(id, (n.role(), n.label().or(n.value()).unwrap_or_default().to_string(), n.labelled_by().to_vec()));
                }
                self.focused = Some(tree.focus);
            }
            self.cursor = out.platform_output.cursor_icon;
            self.repaint = out.viewport_output.values().any(|v| v.repaint_delay.is_zero());
            self.boxes.clear();
            out.shapes.iter().for_each(|c| collect_text(&c.shape, &mut self.boxes));
            self.colours.clear();
            out.shapes.iter().for_each(|c| collect_colours(&c.shape, &mut self.colours));
            self.rings.clear();
            out.shapes.iter().for_each(|c| collect_rings(&c.shape, &mut self.rings));
            self.text = self.boxes.iter().map(|(t, _)| t.clone()).collect();
        }

        fn index(&self, label: &str) -> usize {
            self.g.nodes.iter().position(|n| n.label == label).unwrap_or_else(|| panic!("no node {label}"))
        }

        /// Where the node is on the screen now.
        fn screen(&self, label: &str) -> Pos2 {
            Pos2::new(200.0, 200.0) + self.g.offset + self.g.pos[self.index(label)] * self.g.zoom
        }

        fn move_to(&mut self, p: Pos2) {
            self.frame(vec![egui::Event::PointerMoved(p)]);
        }

        fn button(&mut self, p: Pos2, pressed: bool) {
            self.frame(vec![egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }]);
        }

        /// Move to `p`, press and release the right button there, and let the menu it opens be drawn.
        fn right_click_at(&mut self, p: Pos2) {
            self.move_to(p);
            for pressed in [true, false] {
                self.frame(vec![egui::Event::PointerButton { pos: p, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE }]);
            }
            self.frame(vec![]);
            self.frame(vec![]);
        }

        /// Where the text `label` was painted last frame.
        fn at(&self, label: &str) -> Pos2 {
            self.boxes.iter().find(|(t, _)| t == label).map(|(_, p)| *p).unwrap_or_else(|| panic!("no {label}: {:?}", self.text))
        }

        /// Move to `p`, press and release there; what the release returned.
        fn click_at(&mut self, p: Pos2) -> Option<GraphClick> {
            self.move_to(p);
            self.button(p, true);
            self.button(p, false);
            self.click.take()
        }

        /// Press at `from` and move in small steps to `to`, the button stays down.
        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.move_to(from);
            self.button(from, true);
            let n = ((to - from).length() / 2.0).ceil().max(1.0) as u32;
            for k in 1..=n {
                self.move_to(from + (to - from) * (k as f32 / n as f32));
            }
        }
    }

    const LINKED: &[(&str, &str)] = &[("A.md", "[[B]] [[Missing]]"), ("B.md", "[[A]]")];

    /// Put the three notes of `LINKED` apart, where nothing else is near them.
    fn place(f: &mut Frames) {
        for (label, p) in [("A", Vec2::new(-80.0, 0.0)), ("B", Vec2::new(80.0, 0.0)), ("Missing", Vec2::new(0.0, 90.0))] {
            let i = f.index(label);
            f.g.pos[i] = p;
        }
        f.frame(vec![]);
    }

    fn press(f: &mut Frames, key: egui::Key, modifiers: egui::Modifiers) {
        let ev = |pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
        f.frame(vec![ev(true)]);
        f.frame(vec![ev(false)]);
    }

    fn ringed(f: &mut Frames) -> Option<String> {
        f.g.ringed().map(|i| f.g.nodes[i].label.clone())
    }

    // spec: LINK-089
    #[test]
    fn link_089_the_ring_moves_opens_and_leaves_by_keyboard_without_searching_each_frame() {
        use egui::{Key, Modifiers};
        let mut f = Frames::new("keys", LINKED);
        place(&mut f);
        f.g.take_keyboard();
        f.frame(vec![]);
        f.frame(vec![]);
        assert_eq!(ringed(&mut f), None, "no ring until a key asks for one");
        press(&mut f, Key::ArrowRight, Modifiers::NONE);
        let first = ringed(&mut f).expect("a ring");
        for _ in 0..3 {
            press(&mut f, Key::ArrowLeft, Modifiers::NONE);
        }
        assert_eq!(ringed(&mut f).as_deref(), Some("A"), "from {first}: nothing left of A, the ring stays");
        press(&mut f, Key::ArrowRight, Modifiers::NONE);
        assert_ne!(ringed(&mut f).as_deref(), Some("A"));
        press(&mut f, Key::ArrowLeft, Modifiers::NONE);
        // egui itself asks for a repaint after a frame with input, and every such request is two passes: these two let
        // that pass, and a repaint that the graph asks for in every frame still shows
        f.frame(vec![]);
        f.frame(vec![]);
        assert!(!f.repaint, "no repaint of its own while nothing moves");
        // Tab reaches every node and comes round
        let mut seen = vec![ringed(&mut f).unwrap()];
        for _ in 0..3 {
            press(&mut f, Key::Tab, Modifiers::NONE);
            seen.push(ringed(&mut f).unwrap());
        }
        assert_eq!(seen[3], seen[0]);
        seen.truncate(3);
        seen.sort();
        assert_eq!(seen, ["A", "B", "Missing"]);
        press(&mut f, Key::Tab, Modifiers::SHIFT);
        // the ring stays with its node while the layout moves it
        let before = ringed(&mut f);
        let searches = f.g.cursor.searches;
        f.g.pos.iter_mut().for_each(|p| *p += Vec2::new(3.0, 5.0));
        f.frame(vec![]);
        assert_eq!(ringed(&mut f), before);
        assert_eq!(f.g.cursor.searches, searches, "no search over the nodes in a frame");
        // Enter opens it, or creates the note of a missing one
        assert_eq!(ringed(&mut f).as_deref(), Some("Missing"));
        press(&mut f, Key::Enter, Modifiers::NONE);
        assert!(matches!(f.click.take(), Some(GraphClick::Create(name)) if name == "Missing"));
        // (up to A or B, which are as far from it, then left to A)
        press(&mut f, Key::ArrowUp, Modifiers::NONE);
        press(&mut f, Key::ArrowLeft, Modifiers::NONE);
        press(&mut f, Key::Enter, Modifiers::NONE);
        assert!(matches!(f.click.take(), Some(GraphClick::Open(p)) if p == Path::new("A.md")));
        // the view pans and zooms
        let (offset, zoom) = (f.g.offset, f.g.zoom);
        press(&mut f, Key::ArrowRight, Modifiers::SHIFT);
        assert_eq!(f.g.offset, offset - Vec2::new(40.0, 0.0));
        press(&mut f, Key::Plus, Modifiers::NONE);
        assert!(f.g.zoom > zoom);
        press(&mut f, Key::Minus, Modifiers::NONE);
        assert!((f.g.zoom - zoom).abs() < 1e-3);
        press(&mut f, Key::Num0, Modifiers::NONE);
        assert!(f.g.auto_fit);
        press(&mut f, Key::Plus, Modifiers::NONE);
        assert!(!f.g.auto_fit);
        press(&mut f, Key::F, Modifiers::NONE);
        assert!(f.g.auto_fit, "F fits too, as in a drawing");
        // the line names the keys as they are set
        f.keys.set(crate::keys::Action::MAIL_MENU, crate::keys::Binding::parse("F9").unwrap()).unwrap();
        f.frame(vec![]);
        assert!(f.text.iter().any(|t| t.contains("F9")), "{:?}", f.text);
        press(&mut f, Key::Escape, Modifiers::NONE);
        assert_eq!(ringed(&mut f), None);
    }

    // spec: LINK-017
    #[test]
    fn graph_the_wheel_zooms_on_the_pointer_clamped_and_stops_the_auto_fit() {
        let mut f = Frames::new("wheel", LINKED);
        place(&mut f);
        f.g.auto_fit = true;
        f.g.zoom = 1.0;
        let p = Pos2::new(300.0, 150.0);
        f.move_to(p);
        f.frame(vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, 100.0), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }]);
        for _ in 0..8 {
            f.frame(vec![]);
        }
        assert!(f.g.zoom > 1.0, "scrolling up zooms in: {}", f.g.zoom);
        assert!(!f.g.auto_fit, "zooming by hand ends the zoom to fit");
        let zoomed_in = f.g.zoom;
        let world_before = (p - Pos2::new(200.0, 200.0) - f.g.offset) / f.g.zoom;
        f.frame(vec![egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, -300.0), modifiers: egui::Modifiers::NONE, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel }]);
        for _ in 0..8 {
            f.frame(vec![]);
        }
        assert!(f.g.zoom < zoomed_in, "scrolling down zooms out");
        let world_after = (p - Pos2::new(200.0, 200.0) - f.g.offset) / f.g.zoom;
        assert!((world_before - world_after).length() < 1.0, "the point under the pointer stays: {world_before:?} {world_after:?}");
    }

    // spec: LINK-017
    #[test]
    fn graph_a_pinch_zoom_is_kept_between_015_and_5() {
        let mut f = Frames::new("pinch", LINKED);
        f.move_to(Pos2::new(200.0, 200.0));
        f.frame(vec![egui::Event::Zoom(1000.0)]);
        assert_eq!(f.g.zoom, 5.0, "the largest zoom");
        f.frame(vec![egui::Event::Zoom(0.0001)]);
        assert_eq!(f.g.zoom, 0.15, "the smallest zoom");
        f.frame(vec![egui::Event::Zoom(2.0)]);
        assert!((f.g.zoom - 0.3).abs() < 1e-4, "{}", f.g.zoom);
    }

    // spec: LINK-017
    #[test]
    fn graph_the_wheel_does_nothing_when_the_pointer_is_not_over_the_view() {
        let mut f = Frames::new("wheel-outside", LINKED);
        f.g.auto_fit = true;
        f.frame(vec![egui::Event::PointerMoved(Pos2::new(900.0, 900.0)), egui::Event::Zoom(2.0)]);
        assert!(f.g.auto_fit, "no zoom by hand");
    }

    // spec: LINK-017
    #[test]
    fn graph_the_pointer_over_a_node_is_a_pointing_hand_and_over_empty_space_is_not() {
        let mut f = Frames::new("hover", LINKED);
        place(&mut f);
        let a = f.screen("A");
        f.move_to(a);
        f.frame(vec![]);
        assert_eq!(f.cursor, egui::CursorIcon::PointingHand);
        f.move_to(Pos2::new(20.0, 20.0));
        f.frame(vec![]);
        assert_ne!(f.cursor, egui::CursorIcon::PointingHand);
    }

    // spec: LINK-017
    #[test]
    fn graph_dragging_a_node_moves_it_and_wakes_the_physics_and_dragging_space_pans_and_stops_the_auto_fit() {
        let mut f = Frames::new("drag", LINKED);
        place(&mut f);
        let a = f.index("A");
        let a0 = f.g.pos[a];
        let from = f.screen("A");
        f.g.run = Run::default();
        f.drag(from, from + Vec2::new(0.0, 60.0));
        assert_eq!(f.g.dragging, Some(a), "the node under the pointer is held");
        assert!(f.g.moving(), "the physics is awake");
        assert!(f.g.pos[a].y > a0.y + 20.0 && (f.g.pos[a].x - a0.x).abs() < 5.0, "the node follows the pointer down: {:?} -> {:?}", a0, f.g.pos[a]);
        assert_eq!(f.g.offset, Vec2::ZERO, "dragging a node does not pan");
        f.button(from + Vec2::new(0.0, 60.0), false);
        assert_eq!(f.g.dragging, None, "let go");
        // empty space pans
        f.g.run = Run::default();
        f.g.auto_fit = true;
        let empty = Pos2::new(30.0, 360.0);
        let pos_before = f.g.pos.clone();
        f.drag(empty, empty + Vec2::new(50.0, -20.0));
        f.button(empty + Vec2::new(50.0, -20.0), false);
        assert!(!f.g.auto_fit, "panning by hand ends the zoom to fit");
        assert!(f.g.offset.x > 20.0 && f.g.offset.y < -5.0, "the view moved with the pointer: {:?}", f.g.offset);
        assert_eq!(f.g.pos.len(), pos_before.len());
    }

    // spec: LINK-017
    #[test]
    fn graph_a_click_on_a_note_opens_it_and_a_click_on_a_missing_one_creates_it_and_empty_space_does_nothing() {
        let mut f = Frames::new("click", LINKED);
        place(&mut f);
        let p = f.screen("B");
        match f.click_at(p) {
            Some(GraphClick::Open(rel)) => assert_eq!(rel, PathBuf::from("B.md")),
            _ => panic!("a click on a note opens it"),
        }
        let p = f.screen("Missing");
        match f.click_at(p) {
            Some(GraphClick::Create(name)) => assert_eq!(name, "Missing"),
            _ => panic!("a click on a missing note creates it"),
        }
        assert!(f.click_at(Pos2::new(30.0, 360.0)).is_none());
    }

    // spec: LINK-017
    #[test]
    fn graph_click_turns_a_click_into_the_action_that_opens_or_creates() {
        let mut actions = vec![];
        crate::app::graph_click(&mut actions, GraphClick::Open(PathBuf::from("dir/B.md")));
        crate::app::graph_click(&mut actions, GraphClick::Create("Missing".into()));
        assert!(matches!(&actions[0], crate::app::Action::Open { rel, new_tab: false } if rel == Path::new("dir/B.md")));
        assert!(matches!(&actions[1], crate::app::Action::OpenLink { target, heading: None, from: None, new_tab: false, .. } if target == "Missing"));
        assert_eq!(actions.len(), 2);
    }

    // spec: LINK-017
    #[test]
    fn graph_a_vault_without_links_says_so_and_a_vault_with_notes_does_not() {
        let mut f = Frames::new("empty", &[]);
        f.frame(vec![]);
        assert!(f.text.iter().any(|t| t == "No linked notes yet"), "{:?}", f.text);
        // two notes without a link: both are drawn ("Show unlinked notes" is on) and it still says so (#951)
        let mut f = Frames::new("unlinked", &[("A.md", "x"), ("B.md", "y")]);
        f.frame(vec![]);
        assert!(f.text.iter().any(|t| t == "A") && f.text.iter().any(|t| t == "B"), "the unlinked notes are drawn: {:?}", f.text);
        assert!(f.text.iter().any(|t| t == "No linked notes yet"), "{:?}", f.text);
        let mut f = Frames::new("not-empty", LINKED);
        f.frame(vec![]);
        assert!(!f.text.iter().any(|t| t == "No linked notes yet"));
        // with a note drawn the words are at the top, clear of the dot in the middle (#1694); without one they are in the middle
        let mut f = Frames::new("one", &[("A.md", "x")]);
        f.g.pos[0] = Vec2::ZERO;
        f.frame(vec![]);
        assert!(f.at("No linked notes yet").y < f.screen("A").y - 100.0, "{:?}", f.boxes);
        let mut f = Frames::new("none", &[]);
        f.frame(vec![]);
        assert_eq!(f.at("No linked notes yet").y.round(), 200.0, "{:?}", f.boxes);
    }

    // spec: LINK-017
    #[test]
    fn graph_a_change_of_depth_redraws_the_local_graph_at_once_and_keeps_the_places_of_the_nodes_that_stay() {
        let mut f = Frames::new("depth", &[("A.md", "[[B]]"), ("B.md", "[[C]]"), ("C.md", "[[D]]"), ("D.md", "x")]);
        f.g.focus = Some(PathBuf::from("A.md"));
        f.g.depth = 1;
        f.frame(vec![]);
        assert_eq!(f.g.nodes.len(), 2, "depth 1: A and B");
        let a = f.index("A");
        f.g.pos[a] = Vec2::new(-33.0, 17.0);
        f.g.run = Run::default();
        for (depth, count) in [(2, 3), (3, 4), (1, 2)] {
            f.g.depth = depth;
            f.frame(vec![]);
            assert_eq!(f.g.nodes.len(), count, "depth {depth}");
            let a = f.index("A");
            assert!(f.g.pos[a].x < 0.0, "A keeps its place on the left at depth {depth}: {:?}", f.g.pos[a]);
        }
    }

    // ------------------------------------------------------------ rest, restart and limit (PERF-013, PERF-014, LINK-029)

    /// A vault of `files`, opened.
    fn vault_of(tag: &str, files: &[(String, String)]) -> (Vault, test_dir::TestDir) {
        let dir = test_dir::TestDir::new(&format!("graph-{tag}"));
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        (Vault::open(&dir).unwrap(), dir)
    }

    fn note(name: &str, links: &[String]) -> (String, String) {
        (format!("{name}.md"), links.iter().map(|l| format!("[[{l}]] ")).collect())
    }

    /// The steps the physics makes until it is at rest, as the frames make them: three at a time.
    fn steps_to_rest(g: &mut GraphView) -> usize {
        let mut steps = 0;
        loop {
            let n = g.relax(Duration::MAX);
            if n == 0 {
                return steps;
            }
            steps += n;
            assert!(steps <= FULL_RUN.0 as usize + 3, "it does not end");
        }
    }

    /// Graphs that are awkward for the physics, by name.
    fn awkward() -> Vec<(&'static str, Vec<(String, String)>)> {
        let names = |p: &str, n: usize| (0..n).map(|i| format!("{p}{i}")).collect::<Vec<_>>();
        let mut star = vec![note("Hub", &names("L", 80))];
        star.extend(names("L", 80).iter().map(|l| note(l, &[])));
        let unlinked: Vec<_> = names("U", 200).iter().map(|u| note(u, &[])).collect();
        let ring = |p: &str, n: usize| {
            let ns = names(p, n);
            (0..n).map(|i| note(&ns[i], &[ns[(i + 1) % n].clone()])).collect::<Vec<_>>()
        };
        let mut two = ring("A", 40);
        two.extend(ring("B", 40));
        vec![("star", star), ("unlinked", unlinked), ("two clusters", two), ("one note", vec![note("Only", &[])]), ("two notes", vec![note("X", &["Y".into()]), note("Y", &[])])]
    }

    // spec: PERF-013
    #[test]
    fn perf_013_the_movement_ends_within_its_steps_for_every_kind_of_graph() {
        for (what, files) in awkward() {
            let (v, _dir) = vault_of("rest", &files);
            let mut g = GraphView::new(false);
            g.rebuild(&v);
            let steps = steps_to_rest(&mut g);
            assert!(steps <= FULL_RUN.0 as usize + 2, "{what}: {steps} steps");
            assert!(!g.moving(), "{what}: at rest");
            assert!(g.pos.iter().all(|p| p.x.is_finite() && p.y.is_finite()), "{what}: every place is a number");
            assert_eq!(g.relax(Duration::MAX), 0, "{what}: nothing moves at rest");
        }
    }

    // spec: PERF-013
    #[test]
    fn perf_013_notes_on_one_spot_spread_out_and_the_movement_still_ends() {
        let (v, _dir) = vault_of("one-spot", &(0..60).map(|i| note(&format!("N{i}"), &[format!("N{}", (i + 1) % 60)])).collect::<Vec<_>>());
        let mut g = GraphView::new(false);
        g.rebuild(&v);
        g.pos.iter_mut().for_each(|p| *p = Vec2::ZERO);
        let steps = steps_to_rest(&mut g);
        assert!(steps <= FULL_RUN.0 as usize + 2, "{steps}");
        assert!(g.pos.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    }

    // spec: PERF-013
    #[test]
    fn perf_013_steps_until_rest_of_500_and_1500_notes() {
        for n in [500, 1500] {
            let (v, _dir) = vault(n);
            let mut g = GraphView::new(false);
            g.show_all = true;
            g.rebuild(&v);
            assert_eq!(g.nodes.len(), n);
            let steps = steps_to_rest(&mut g);
            eprintln!("steps until rest, {n} notes: {steps}");
            assert!(steps <= FULL_RUN.0 as usize + 2, "{steps}");
        }
    }

    // spec: PERF-013
    #[test]
    fn perf_013_a_view_at_rest_asks_for_no_repaint_and_the_zoom_to_fit_ends_too() {
        let mut f = Frames::new("repaint", LINKED);
        f.compact = false;
        f.g.auto_fit = true;
        f.g.warm(FULL_RUN);
        f.frame(vec![]);
        assert!(f.repaint, "it moves, so it asks for the next frame");
        let mut frames = 0;
        while f.repaint {
            f.frame(vec![]);
            frames += 1;
            assert!(frames <= FULL_RUN.0 as usize / 3 + 120, "the picture does not come to rest");
        }
        assert!(!f.g.moving());
        let (zoom, offset, pos) = (f.g.zoom, f.g.offset, f.g.pos.clone());
        for _ in 0..5 {
            f.frame(vec![]);
            assert!(!f.repaint, "no repaint at rest");
        }
        assert_eq!((f.g.zoom, f.g.offset, &f.g.pos), (zoom, offset, &pos), "and nothing moves");
        assert!(f.g.auto_fit, "the zoom to fit is still on, it only reached its target");
    }

    // spec: PERF-013
    #[test]
    fn perf_013_dragging_a_node_warms_the_movement_up_and_it_ends_after_the_drop() {
        let mut f = Frames::new("drag-rest", LINKED);
        place(&mut f);
        let from = f.screen("A");
        f.drag(from, from + Vec2::new(0.0, 40.0));
        assert!(f.g.moving() && f.repaint, "the node is held: it moves");
        f.button(from + Vec2::new(0.0, 40.0), false);
        let mut frames = 0;
        while f.g.moving() {
            f.frame(vec![]);
            frames += 1;
            assert!(frames <= DRAG_RUN.0 as usize + 2, "the movement after the drop is bounded");
        }
        f.frame(vec![]);
        assert!(!f.repaint, "at rest again");
    }

    /// Frames of a vault with a few notes and one unlinked, the view at rest.
    fn small() -> Frames {
        let mut f = Frames::new("small", &[("A.md", "First line\nSome prose here.\n[[B]]"), ("B.md", "[[A]]"), ("C.md", "alone")]);
        f.g.warm(FULL_RUN);
        steps_to_rest(&mut f.g);
        f
    }

    // spec: PERF-014
    #[test]
    fn perf_014_typing_prose_rebuilds_nothing_and_makes_no_step() {
        let mut f = small();
        let (rebuilds, pos, epoch) = (f.g.rebuilds, f.g.pos.clone(), f.vault.index_epoch());
        let generation = f.vault.generation;
        for (i, typed) in ["First line\nSome prosxe here.\n[[B]]", "First line\nSome prosxye here.\n[[B]]", "First line\nSome prosxyze here.\n[[B]]"].iter().enumerate() {
            f.vault.set_note_text(Path::new("A.md"), typed);
            assert_eq!(f.vault.generation, generation + i as u64 + 1, "every key moves the generation");
            f.frame(vec![]);
        }
        f.frame(vec![]);
        assert_eq!(f.vault.index_epoch(), epoch, "typing in prose changes no name and no link");
        assert_eq!(f.g.rebuilds, rebuilds, "no rebuild");
        assert_eq!(f.g.pos, pos, "no step: nothing moved");
        assert!(!f.g.moving() && !f.repaint);
    }

    // spec: PERF-014
    #[test]
    fn perf_014_a_change_that_leaves_the_nodes_and_edges_alone_does_not_move_the_graph() {
        let mut f = small();
        let pos = f.g.pos.clone();
        // a link written in another way is the same edge: the check by epoch passes, the comparison finds nothing new
        f.vault.set_note_text(Path::new("A.md"), "First line\nSome prose here.\n[[B|the other]]");
        assert!(f.g.built != Some((f.vault.uid, f.vault.index_epoch())), "the epoch moved");
        let rebuilds = f.g.rebuilds;
        f.frame(vec![]);
        assert_eq!(f.g.rebuilds, rebuilds + 1, "it looked");
        f.frame(vec![]);
        assert_eq!(f.g.pos, pos);
        assert!(!f.g.moving(), "and did not restart: {:?}", f.g.run);
        assert!(!f.repaint, "and asks for nothing");
    }

    // spec: PERF-014
    #[test]
    fn perf_014_every_change_the_graph_is_made_of_moves_the_epoch() {
        let (mut v, _dir) = vault_of("epoch", &[note("A", &["B".into()]), note("B", &[])]);
        let mut last = (v.index_epoch(), v.graph(true));
        let mut check = |what: &str, v: &Vault| {
            let now = (v.index_epoch(), v.graph(true));
            assert!(now.0 > last.0, "{what}: the epoch moved");
            assert!(now.1 .0 != last.1 .0 || now.1 .1 != last.1 .1, "{what}: and the graph is another");
            last = now;
        };
        v.create_file(crate::git::TreeGuard::shared_test(), Path::new("C.md"), "[[A]]").unwrap();
        check("a new note", &v);
        v.set_note_text(Path::new("C.md"), "[[A]] [[Ghost]]");
        check("a link to a note that is not there", &v);
        v.set_note_text(Path::new("C.md"), "[[A]] [[Ghost]] [[B]]");
        check("a link to another note", &v);
        v.rename(crate::git::TreeGuard::shared_test(), Path::new("B.md"), Path::new("Renamed.md"), false).unwrap();
        check("a rename", &v);
        v.trash(crate::git::TreeGuard::shared_test(), Path::new("C.md")).unwrap();
        check("a note moved to the trash", &v);
    }

    // spec: PERF-014
    #[test]
    fn perf_014_a_new_link_restarts_the_movement_gently_and_the_places_stay() {
        let mut f = small();
        let before: Vec<(String, Vec2)> = f.g.nodes.iter().map(|n| n.key.clone()).zip(f.g.pos.clone()).collect();
        f.vault.set_note_text(Path::new("C.md"), "[[A]] and [[B]]");
        let rebuilds = f.g.rebuilds;
        f.g.rebuild(&f.vault);
        assert_eq!(f.g.rebuilds, rebuilds + 1);
        assert_eq!((f.g.run.left, f.g.run.heat), GENTLE_RUN, "gently, not at full strength");
        assert!(GENTLE_RUN.1 < FULL_RUN.1 && GENTLE_RUN.0 < FULL_RUN.0);
        for (key, p) in before {
            let i = f.g.nodes.iter().position(|n| n.key == key).unwrap();
            assert_eq!(f.g.pos[i], p, "{key} keeps its place");
        }
        assert_eq!(f.g.edges.len(), 3);
        let steps = steps_to_rest(&mut f.g);
        assert!(steps <= GENTLE_RUN.0 as usize + 2, "{steps}");
    }

    // spec: PERF-014
    #[test]
    fn perf_014_a_new_note_starts_beside_the_notes_it_is_linked_to() {
        let mut f = small();
        let b = f.index("B");
        f.g.pos[b] = Vec2::new(400.0, -300.0);
        f.vault.set_note_text(Path::new("B.md"), "[[A]] [[Brand new]]");
        f.g.rebuild(&f.vault);
        let (new, b) = (f.index("Brand new"), f.index("B"));
        assert!((f.g.pos[new] - f.g.pos[b]).length() < 40.0, "{:?} {:?}", f.g.pos[new], f.g.pos[b]);
    }

    // spec: PERF-014
    #[test]
    fn perf_014_a_change_of_what_the_view_shows_keeps_the_places_and_restarts_gently() {
        let mut f = small();
        let a = f.index("A");
        let place = f.g.pos[a];
        f.g.show_orphans = false;
        f.g.built = None;
        f.frame(vec![]);
        assert_eq!(f.g.nodes.len(), 2, "C is unlinked");
        assert_eq!(f.g.run.heat, GENTLE_RUN.1);
        let a = f.index("A");
        assert!((f.g.pos[a] - place).length() < 40.0, "A stays where it was");
    }

    /// 600 notes: ten hubs (N000..N009) that every other note links to by its number, so the others have one link.
    fn hubs() -> Vec<(String, String)> {
        (0..600).map(|i| note(&format!("N{i:03}"), &[format!("N{:03}", i % 10)])).collect()
    }

    // spec: LINK-029
    #[test]
    fn link_029_the_graph_shows_the_500_most_linked_notes_and_says_how_many_are_hidden() {
        let (v, _dir) = vault_of("limit", &hubs());
        let mut g = GraphView::new(false);
        g.rebuild(&v);
        assert_eq!((g.nodes.len(), g.total, g.hidden()), (500, 600, 100));
        let keys: Vec<&str> = g.nodes.iter().map(|n| n.key.as_str()).collect();
        for hub in 0..10 {
            assert!(keys.contains(&format!("N{hub:03}.md").as_str()), "hub {hub} is shown");
        }
        // the others have one link each: the first 490 by key are shown, a tie is broken by the key
        let mut shown: Vec<&str> = keys.iter().copied().filter(|k| !k.starts_with("N00")).collect();
        shown.sort();
        let expected: Vec<String> = (10..500).map(|i| format!("N{i:03}.md")).collect();
        assert_eq!(shown, expected.iter().map(String::as_str).collect::<Vec<_>>());
        assert!(g.edges.iter().all(|(a, b)| *a < 500 && *b < 500), "no edge to a note that is left out");
        let mut again = GraphView::new(false);
        again.rebuild(&v);
        assert_eq!(again.nodes, g.nodes, "the same notes every time");
    }

    // spec: LINK-029
    #[test]
    fn link_029_missing_notes_and_drawings_count_like_the_others_and_links_are_counted_before_the_limit() {
        // 520 notes with one link each to the next; a missing note and a drawing that 30 notes also link to
        let mut files: Vec<(String, String)> = (0..520).map(|i| note(&format!("P{i:03}"), &[format!("P{:03}", (i + 1) % 520)])).collect();
        for f in files.iter_mut().take(30) {
            f.1.push_str("[[Ghost]] [[Sketch.excalidraw]]");
        }
        files.push(("Sketch.excalidraw.md".into(), "x".into()));
        let (v, _dir) = vault_of("limit-kinds", &files);
        let mut g = GraphView::new(false);
        g.rebuild(&v);
        assert_eq!(g.nodes.len(), 500);
        assert_eq!(g.total, 522);
        assert!(g.nodes.iter().any(|n| n.rel.is_none() && n.label == "Ghost"), "the missing note is shown: 30 links");
        assert!(g.nodes.iter().any(|n| n.kind == FileKind::Drawing), "the drawing is shown: 30 links");
        // without the missing notes there is one node fewer to count
        let mut g = GraphView::new(false);
        g.show_missing = false;
        g.rebuild(&v);
        assert_eq!(g.total, 521);
    }

    // spec: LINK-029
    #[test]
    fn link_029_show_all_draws_every_note_and_the_choice_goes_back() {
        let mut f = Frames::of("show-all", hubs());
        f.compact = false;
        f.screen = Vec2::new(1000.0, 400.0);
        f.frame(vec![]);
        assert_eq!((f.g.nodes.len(), f.g.hidden()), (500, 100));
        let links = f.g.edges.len();
        assert!(f.text.iter().any(|t| *t == format!("500 most linked of 600 notes · {links} links")), "{:?}", f.text);
        assert!(!f.text.iter().any(|t| t.starts_with("500 notes")), "the count is said once");
        let at = |f: &Frames, label: &str| f.boxes.iter().find(|(t, _)| t == label).map(|(_, p)| *p).unwrap_or_else(|| panic!("no {label}: {:?}", f.text));
        let p = at(&f, "Show all 600");
        f.click_at(p);
        f.frame(vec![]);
        assert!(f.g.show_all);
        assert_eq!((f.g.nodes.len(), f.g.hidden()), (600, 0));
        assert!(f.text.iter().any(|t| t.starts_with("600 notes · ")), "{:?}", f.text);
        assert!(!f.text.iter().any(|t| t.contains("most linked of")), "nothing is hidden");
        let p = at(&f, "Show only the 500 most linked");
        f.click_at(p);
        f.frame(vec![]);
        assert!(!f.g.show_all);
        assert_eq!((f.g.nodes.len(), f.g.hidden()), (500, 100));
    }

    // spec: LINK-029
    #[test]
    fn link_029_the_compact_graph_has_a_small_sign_for_the_hidden_notes_and_a_small_vault_none() {
        let mut f = Frames::of("compact-sign", hubs());
        f.frame(vec![]);
        assert!(f.text.iter().any(|t| t == "+100 hidden"), "{:?}", f.text);
        let mut f = Frames::new("compact-none", LINKED);
        f.frame(vec![]);
        assert!(!f.text.iter().any(|t| t.contains("hidden")), "{:?}", f.text);
    }

    // spec: LINK-029
    #[test]
    fn link_029_the_local_graph_keeps_the_open_note_and_its_neighbours_before_farther_notes() {
        // C links to 300 notes, each of which links to a note of its own that is farther
        let near: Vec<String> = (0..300).map(|i| format!("L{i:03}")).collect();
        let mut files = vec![note("C", &near)];
        for (i, l) in near.iter().enumerate() {
            files.push(note(l, &[format!("F{i:03}")]));
            files.push(note(&format!("F{i:03}"), &[]));
        }
        let (v, _dir) = vault_of("local-limit", &files);
        let mut g = GraphView::new(true);
        g.focus = Some(PathBuf::from("C.md"));
        g.depth = 2;
        g.rebuild(&v);
        assert_eq!((g.nodes.len(), g.total, g.hidden()), (500, 601, 101));
        let keys: Vec<&str> = g.nodes.iter().map(|n| n.key.as_str()).collect();
        assert!(keys.contains(&"C.md"), "the open note stays");
        assert!(near.iter().all(|l| keys.contains(&format!("{l}.md").as_str())), "every neighbour stays");
        assert_eq!(keys.iter().filter(|k| k.starts_with('F')).count(), 199, "the rest are farther notes, by their key");
        // depth 1 is below the limit
        g.depth = 1;
        g.rebuild(&v);
        assert_eq!((g.nodes.len(), g.hidden()), (301, 0));
    }

    mod back_tests;
    mod calendar_tests;
    mod colour_tests;
    mod dates_tests;
    mod filter_tests;
    mod follow_tests;
    mod label_tests;
    mod left_out_tests;
    mod near_tests;
    mod people_tests;
    mod rings_tests;
    mod search_tests;
    mod spread_tests;
    mod tag_tests;
    mod type_tests;
    mod views_tests;

    // spec: NAV-047
    #[test]
    fn nav_047_the_choice_to_show_all_notes_is_part_of_the_graph_tab() {
        let saved = crate::vault_state::SavedGraph { show_all: true, ..Default::default() };
        assert_ne!(saved, crate::vault_state::SavedGraph::default(), "it is saved");
        let json = serde_json::to_string(&saved).unwrap();
        assert!(serde_json::from_str::<crate::vault_state::SavedGraph>(&json).unwrap().show_all);
        assert!(!serde_json::from_str::<crate::vault_state::SavedGraph>("{}").unwrap().show_all, "an older file has it off");
    }

    // spec: PERF-013
    #[test]
    fn perf_013_a_node_held_still_asks_for_no_repaint_once_the_run_is_over() {
        let mut f = Frames::new("held-still", LINKED);
        place(&mut f);
        let from = f.screen("A");
        f.drag(from, from + Vec2::new(0.0, 40.0));
        let held = f.g.dragging;
        assert!(held.is_some() && f.repaint);
        let mut frames = 0;
        while f.repaint {
            f.frame(vec![]);
            frames += 1;
            assert!(frames <= DRAG_RUN.0 as usize + 2, "the button is down and the pointer is still: it ends");
        }
        assert_eq!(f.g.dragging, held, "the node is still held");
        f.frame(vec![]);
        assert!(!f.g.moving() && !f.repaint, "nothing is asked for while it is held still");
        // moving it again wakes the movement
        let to = from + Vec2::new(0.0, 40.0);
        f.move_to(to + Vec2::new(10.0, 0.0));
        assert!(f.g.moving() && f.repaint);
    }

    /// How far the notes are from their middle on average: the spread of a layout.
    fn spread(g: &GraphView) -> f32 {
        let mid = g.pos.iter().fold(Vec2::ZERO, |s, p| s + *p) / g.pos.len() as f32;
        g.pos.iter().map(|p| (*p - mid).length()).sum::<f32>() / g.pos.len() as f32
    }

    // spec: PERF-014
    #[test]
    fn perf_014_many_new_notes_get_the_whole_run_and_spread_out_like_a_new_graph() {
        let (v, _dir) = vault(1000);
        let mut g = GraphView::new(false);
        g.rebuild(&v);
        steps_to_rest(&mut g);
        assert_eq!(g.nodes.len(), 500);
        // show all: 500 new notes, half of the graph
        g.show_all = true;
        g.rebuild(&v);
        assert_eq!((g.run.left, g.run.heat), FULL_RUN, "a big share is new: the whole run");
        steps_to_rest(&mut g);
        let mut fresh = GraphView::new(false);
        fresh.show_all = true;
        fresh.rebuild(&v);
        steps_to_rest(&mut fresh);
        let ratio = spread(&g) / spread(&fresh);
        assert!((0.8..1.25).contains(&ratio), "the spread is about the one of a new graph: {ratio}");
        // a few new notes (a tenth) stay gentle
        let mut small = GraphView::new(false);
        small.rebuild(&v);
        steps_to_rest(&mut small);
        small.nodes.truncate(450);
        small.pos.truncate(450);
        small.vel.truncate(450);
        small.edges.retain(|(a, b)| *a < 450 && *b < 450);
        small.degree.truncate(450);
        small.rebuild(&v);
        assert_eq!((small.run.left, small.run.heat), GENTLE_RUN, "50 of 500 are new: gently");
    }

    // spec: PERF-014
    #[test]
    fn perf_014_a_held_node_is_followed_by_its_key_when_the_list_changes() {
        let mut f = small();
        let b = f.index("A");
        f.g.dragging = Some(b);
        // the same notes in the opposite order: A has another index
        let n = f.g.nodes.len();
        let mut nodes = f.g.nodes.clone();
        nodes.reverse();
        let edges: Vec<(usize, usize)> = f.g.edges.iter().map(|(x, y)| (n - 1 - y, n - 1 - x)).collect();
        f.g.adopt(nodes, edges);
        assert_ne!(f.g.dragging, Some(b), "the index changed");
        assert_eq!(f.g.dragging.map(|i| f.g.nodes[i].label.clone()).as_deref(), Some("A"), "and the node it points to is still A");
        // the held note is gone: nothing is held
        let (v, _dir) = vault_of("held-gone", &[note("X", &[]), note("Y", &[])]);
        f.g.focus = Some(PathBuf::from("X.md"));
        f.g.rebuild(&v);
        assert_eq!(f.g.dragging, None);
    }

    // spec: PERF-014
    #[test]
    fn perf_014_the_same_graph_in_another_order_is_the_same_graph() {
        let (v, _dir) = vault_of("order", &[note("A", &["B".into(), "Ghost".into()]), note("B", &["C".into()]), note("C", &[])]);
        let (nodes, edges) = v.graph(true);
        let mut rev_nodes = nodes.clone();
        rev_nodes.reverse();
        let n = nodes.len();
        let mut rev_edges: Vec<(usize, usize)> = edges.iter().map(|(a, b)| (n - 1 - b, n - 1 - a)).collect();
        rev_edges.reverse();
        assert!(build::same((&nodes, &edges), (&rev_nodes, &rev_edges)), "only the order differs");
        assert!(!build::same((&nodes, &edges), (&rev_nodes, &rev_edges[1..])), "one link fewer");
        let mut other = rev_nodes.clone();
        other[0].label = "Other".into();
        assert!(!build::same((&nodes, &edges), (&other, &rev_edges)), "a label differs");
    }

    // spec: PERF-014
    #[test]
    fn perf_014_a_rescan_that_moves_the_epoch_but_not_the_graph_moves_nothing() {
        let mut f = small();
        let (pos, epoch, rebuilds) = (f.g.pos.clone(), f.vault.index_epoch(), f.g.rebuilds);
        // a file that is no note and a note rewritten with the same links, found by a rescan
        std::fs::write(f._dir.join("picture.png"), [1u8, 2, 3]).unwrap();
        std::fs::write(f._dir.join("B.md"), "[[A]]\n\nmore prose, no new link").unwrap();
        f.vault.rescan();
        assert!(f.vault.index_epoch() > epoch, "the epoch moved");
        f.frame(vec![]);
        f.frame(vec![]);
        assert_eq!(f.g.rebuilds, rebuilds + 1, "it looked once");
        assert_eq!(f.g.pos, pos, "and nothing moved");
        assert!(!f.g.moving() && !f.repaint);
    }
}
