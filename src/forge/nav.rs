//! The left side of the forge view (FRG-296 to FRG-300): the search field and the tree of favourites, accounts, owners and repositories with their leaves
//! Issues, Pull requests, Actions and Commits, drawn like the ticket tree (EXT-122) with its walk and its folds. Only the rows in view are laid out; the
//! rows are made again only when the tree, the folds or the words changed. Nothing here sends a request or reads a file in a frame: what an open account
//! needs is asked for through the state, which sends each request once.

use super::state::ForgeState;
use super::text::line;
use super::tree::{BranchKind, Leaf, Load, Tree};
use super::view::Ask;
use super::*;
use crate::i18n::{tr, tr_args};
use crate::theme;
use crate::tree_kit::flat::{self, Vis};
use crate::tree_kit::folds::Folds;
use crate::tree_kit::{elided, paint_arrow, row_h, Child, INDENT};
use eframe::egui::{self, pos2, vec2, Color32, CornerRadius, Rect, Sense, Stroke, Ui, WidgetInfo};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The name the folds of this view are kept under in the vault's state (EXT-122).
pub const FOLDS_VIEW: &str = "forge";
/// The room the star takes at the right end of a repository's row.
const STAR_W: f32 = 24.0;

/// The id of the tree of the view in pane `pane`: it has the keyboard while this one has the focus (FRG-315).
pub fn tree_id(pane: usize) -> egui::Id {
    egui::Id::unique(("forge-tree", pane))
}

/// The id of the search field of the view in pane `pane`.
pub fn search_id(pane: usize) -> egui::Id {
    egui::Id::unique(("forge-tree-search", pane))
}

/// What the window keeps of the tree between frames.
#[derive(Default)]
pub struct Nav {
    /// The words of the search field.
    pub search: String,
    /// The search field takes the keyboard in the next frame (a command that leads here).
    pub focus_search: bool,
    /// In a narrow window the tree is shown although a list is chosen (the person went back).
    pub tree_shown: bool,
    /// The star key was pressed while the tree had the keyboard (read by the window, FRG-297).
    pub star_key: bool,
    /// The width of the tree while its border is dragged.
    pub dragging: Option<f32>,
    folds: Folds,
    /// The vault the folds were read for.
    vault: Option<Option<PathBuf>>,
    fold_gen: u64,
    built: Option<Built>,
    /// The key of the selected row.
    selected: Option<String>,
    scroll_to: bool,
    offset: f32,
    height: f32,
    /// How often the rows were made, and how many were laid out in the last frame.
    #[cfg(test)]
    pub rows_built: usize,
    #[cfg(test)]
    pub drawn: usize,
}

struct Built {
    /// (the tree's builds, the fold generation, the words)
    made: (usize, u64, String),
    tree: Tree,
    rows: Vec<Vis>,
    /// Which branches the words force open (all of the kept ones but repositories).
    forced: Vec<bool>,
}

/// Is `repo` what the words look for.
fn matches(repo: &str, words: &str) -> bool {
    repo.to_lowercase().contains(words)
}

/// The part of `tree` that the words leave: the repositories whose name holds them and what is above them; an account that has more to read
/// (not opened, loading, failed or with a further page) stays. The second value says which branches the words force open.
fn filtered(tree: &Tree, words: &str) -> (Tree, Vec<bool>) {
    let mut out = Tree::default();
    let mut forced = Vec::new();
    for &root in &tree.roots {
        if let Some(at) = copy(tree, root, words, &mut out, &mut forced) {
            out.roots.push(at);
        }
    }
    (out, forced)
}

/// Copies branch `b` with what matches below it; none when nothing does.
fn copy(tree: &Tree, b: usize, words: &str, out: &mut Tree, forced: &mut Vec<bool>) -> Option<usize> {
    let branch = &tree.branches[b];
    if let BranchKind::Repo { repo, .. } = &branch.kind {
        if !matches(repo, words) {
            return None;
        }
    }
    let at = out.branches.len();
    let mut new = branch.clone();
    new.children.clear();
    out.branches.push(new);
    forced.push(false);
    let repository = matches!(branch.kind, BranchKind::Repo { .. });
    let (mut found, mut more) = (repository, false);
    for child in &branch.children {
        match *child {
            Child::Branch(c) => {
                if let Some(c) = copy(tree, c, words, out, forced) {
                    out.branches[c].parent = Some(at);
                    out.branches[at].children.push(Child::Branch(c));
                    found = true;
                }
            }
            Child::Item(i) => {
                let leaf = &tree.leaves[i];
                let keep = match leaf {
                    Leaf::Kind { .. } => true,
                    Leaf::Missing { repo, .. } => matches(repo, words),
                    Leaf::Loading { .. } | Leaf::Failed { .. } | Leaf::More { .. } => true,
                };
                if keep {
                    out.branches[at].children.push(Child::Item(out.leaves.len()));
                    out.leaves.push(leaf.clone());
                    found |= matches!(leaf, Leaf::Missing { .. });
                    more |= matches!(leaf, Leaf::Loading { .. } | Leaf::Failed { .. } | Leaf::More { .. });
                }
            }
        }
    }
    let unread = matches!(&branch.kind, BranchKind::Account { load, .. } if *load != Load::Loaded);
    if found || more || unread {
        forced[at] = found && !repository;
        return Some(at);
    }
    // (nothing below was kept, so this branch is the last one that was pushed)
    out.branches.truncate(at);
    forced.truncate(at);
    None
}

/// The key of the row `v`: a branch's own, a leaf's from the branch above it and what it is.
fn row_key(tree: &Tree, rows: &[Vis], v: &Vis) -> String {
    match v.node {
        Child::Branch(b) => tree.branches[b].key.clone(),
        Child::Item(i) => {
            let above = v.parent.and_then(|p| match rows[p].node {
                Child::Branch(b) => Some(tree.branches[b].key.as_str()),
                Child::Item(_) => None,
            });
            let what = match &tree.leaves[i] {
                Leaf::Kind { kind, .. } => format!("{kind:?}"),
                Leaf::Missing { account, repo, .. } => format!("missing\u{1f}{account}\u{1f}{repo}"),
                Leaf::Loading { .. } => "loading".into(),
                Leaf::Failed { .. } => "failed".into(),
                Leaf::More { .. } => "more".into(),
            };
            format!("{}\u{1f}{what}", above.unwrap_or_default())
        }
    }
}

/// The list a leaf stands for.
fn list_of(leaf: &Leaf) -> Option<ForgeRef> {
    match leaf {
        Leaf::Kind { account, repo, kind } => Some(ForgeRef { account: account.clone(), repo: repo.clone(), kind: *kind }),
        _ => None,
    }
}

/// The repository a row stands for or belongs to, and whether it is a favourite.
fn repo_of(tree: &Tree, rows: &[Vis], row: usize) -> Option<(String, String, bool)> {
    let v = rows.get(row)?;
    let branch = match v.node {
        Child::Branch(b) => Some(b),
        Child::Item(i) => {
            if let Leaf::Missing { account, repo, .. } = &tree.leaves[i] {
                return Some((account.clone(), repo.clone(), true));
            }
            v.parent.and_then(|p| match rows[p].node {
                Child::Branch(b) => Some(b),
                Child::Item(_) => None,
            })
        }
    }?;
    match &tree.branches[branch].kind {
        BranchKind::Repo { account, repo, favourite, .. } => Some((account.clone(), repo.clone(), *favourite)),
        _ => None,
    }
}

impl Nav {
    fn is_open(&self, built: &Built, b: usize) -> bool {
        built.forced.get(b).copied().unwrap_or_default() || self.folds.is_open(&built.tree.branches[b])
    }

    /// Reads the folds of another vault, and makes the rows again when the tree, the folds or the words changed.
    fn refresh(&mut self, st: &mut ForgeState, vault: Option<&Path>, store: &BTreeMap<String, Vec<String>>) {
        if self.vault.as_ref().is_none_or(|v| v.as_deref() != vault) {
            self.vault = Some(vault.map(Path::to_path_buf));
            self.folds = Folds::from_saved(store.get(FOLDS_VIEW).map(Vec::as_slice).unwrap_or_default());
            self.fold_gen += 1;
            self.selected = None;
        }
        let words = self.search.trim().to_lowercase();
        st.tree();
        let made = (st.tree_builds(), self.fold_gen, words);
        if self.built.as_ref().is_some_and(|b| b.made == made) {
            return;
        }
        let (tree, forced) = if made.2.is_empty() { (st.tree().clone(), Vec::new()) } else { filtered(st.tree(), &made.2) };
        let mut built = Built { made, tree, rows: Vec::new(), forced };
        built.rows = flat::flatten(&built.tree, &|b| self.is_open(&built, b));
        self.built = Some(built);
        #[cfg(test)]
        {
            self.rows_built += 1;
        }
    }

    fn fold(&mut self, row: usize, open: bool, store: &mut BTreeMap<String, Vec<String>>) {
        let Some(built) = self.built.as_ref() else { return };
        let Some(Child::Branch(b)) = built.rows.get(row).map(|r| r.node) else { return };
        if built.forced.get(b).copied().unwrap_or_default() || !self.folds.set(&built.tree.branches[b], open, &built.tree) {
            return;
        }
        self.fold_gen += 1;
        if self.folds.is_empty() {
            store.remove(FOLDS_VIEW);
        } else if store.contains_key(FOLDS_VIEW) || store.len() < crate::vault_state::TREE_MAX_VIEWS {
            store.insert(FOLDS_VIEW.to_string(), self.folds.to_saved());
        }
    }

    fn selected_row(&self) -> Option<usize> {
        let (built, key) = (self.built.as_ref()?, self.selected.as_deref()?);
        built.rows.iter().position(|v| row_key(&built.tree, &built.rows, v) == key)
    }

    fn select(&mut self, row: usize, scroll: bool) {
        let Some(built) = self.built.as_ref() else { return };
        self.selected = built.rows.get(row).map(|v| row_key(&built.tree, &built.rows, v));
        self.scroll_to = scroll;
    }

    /// What activating a row does: a branch folds, a leaf opens its list, asks for the next page or tries again.
    fn activate(&mut self, row: usize, new_tab: bool, st: &mut ForgeState, store: &mut BTreeMap<String, Vec<String>>, asks: &mut Vec<Ask>) {
        let Some(built) = self.built.as_ref() else { return };
        match built.rows.get(row).map(|r| r.node) {
            Some(Child::Branch(b)) => {
                let open = self.is_open(built, b);
                self.fold(row, !open, store);
            }
            Some(Child::Item(i)) => match &built.tree.leaves[i] {
                Leaf::More { account } => st.want_more_repos(account),
                Leaf::Failed { account, .. } => st.retry_repos(account),
                leaf => {
                    if let Some(r) = list_of(leaf) {
                        self.tree_shown = false;
                        asks.push(Ask::Open { r, new_tab });
                    }
                }
            },
            None => {}
        }
    }

    /// The keys of the tree while it has the keyboard (FRG-297).
    fn keys(&mut self, ui: &mut Ui, st: &mut ForgeState, vault: Option<&Path>, store: &mut BTreeMap<String, Vec<String>>, asks: &mut Vec<Ask>) {
        use egui::{Key, Modifiers};
        if std::mem::take(&mut self.star_key) {
            let found = self.selected_row().and_then(|row| self.built.as_ref().and_then(|b| repo_of(&b.tree, &b.rows, row)));
            if let Some((account, repo, favourite)) = found {
                asks.push(Ask::Favourite { account, repo, on: !favourite });
            }
        }
        let all = [
            (Key::ArrowUp, flat::Key::Up),
            (Key::ArrowDown, flat::Key::Down),
            (Key::ArrowLeft, flat::Key::Left),
            (Key::ArrowRight, flat::Key::Right),
            (Key::Home, flat::Key::Home),
            (Key::End, flat::Key::End),
            (Key::Enter, flat::Key::Enter),
        ];
        // every key of the frame, in order
        while let Some(key) = ui.input_mut(|i| all.into_iter().find_map(|(k, t)| i.consume_key(Modifiers::NONE, k).then_some(t))) {
            self.refresh(st, vault, store);
            let Some(built) = self.built.as_ref() else { break };
            match flat::step(&built.rows, &|b| self.is_open(built, b), self.selected_row(), key) {
                flat::Step::Nothing => {}
                flat::Step::Select(row) => self.select(row, true),
                flat::Step::Fold { row, open } => {
                    self.select(row, true);
                    self.fold(row, open, store);
                }
                flat::Step::Choose(_) => {
                    if let Some(row) = self.selected_row() {
                        self.activate(row, false, st, store, asks);
                    }
                }
            }
        }
    }
}

/// The search field over the width of the tree, and under it the button for the search over everything with the same words (FRG-296).
fn search_field(ui: &mut Ui, st: &mut ForgeState, nav: &mut Nav, asks: &mut Vec<Ask>) {
    let field = ui.add(egui::TextEdit::singleline(&mut nav.search).id(search_id(st.place.pane)).hint_text(tr("forge-search-hint")).desired_width(f32::INFINITY));
    st.rects.push(("forge:search".into(), field.rect));
    if st.place.focused && std::mem::take(&mut nav.focus_search) {
        field.request_focus();
    }
    let button = ui.button(tr("forge-search-all")).on_hover_text(tr("forge-search-all-hover"));
    st.rects.push(("forge:search-all".into(), button.rect));
    if button.clicked() {
        asks.push(Ask::Search(nav.search.trim().to_string()));
    }
}

/// Draws the search field and the tree in the room that is there. `chosen` is the list the view shows.
pub fn show(ui: &mut Ui, st: &mut ForgeState, nav: &mut Nav, chosen: Option<&ForgeRef>, vault: Option<&Path>, folds: &mut BTreeMap<String, Vec<String>>, asks: &mut Vec<Ask>) {
    // the favourites need no page of a list: their counts and states are asked for by name (FRG-292)
    let ids: Vec<String> = st.accounts.iter().map(|a| a.entry.id.clone()).collect();
    for id in &ids {
        st.want_favourites(id);
    }
    search_field(ui, st, nav, asks);
    nav.refresh(st, vault, folds);
    let unread = st.accounts.iter().any(|a| a.pages == 0 || a.next_page.is_some());
    if !nav.search.trim().is_empty() && unread {
        theme::hint(ui, tr("forge-search-partial"));
    }
    let area = ui.available_rect_before_wrap();
    let id = tree_id(st.place.pane);
    ui.interact(area, id, Sense::focusable_noninteractive());
    ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: false, escape: false }));
    let focused = ui.memory(|m| m.has_focus(id));
    if focused {
        nav.keys(ui, st, vault, folds, asks);
    }
    nav.star_key = false;
    nav.refresh(st, vault, folds);
    let mut scroll = egui::ScrollArea::vertical().id_salt("forge-tree-scroll").auto_shrink([false, false]);
    let selected = nav.selected_row();
    if let Some(row) = selected.filter(|_| nav.scroll_to && nav.height > 0.0) {
        let (top, bottom) = (row as f32 * row_h(), (row + 1) as f32 * row_h());
        if top < nav.offset {
            scroll = scroll.vertical_scroll_offset(top);
        } else if bottom > nav.offset + nav.height {
            scroll = scroll.vertical_scroll_offset(bottom - nav.height);
        }
    }
    nav.scroll_to = false;
    let Some(built) = nav.built.as_ref() else { return };
    if built.rows.is_empty() {
        theme::hint(ui, if nav.search.trim().is_empty() { tr("forge-no-account") } else { tr("forge-no-match") });
        return;
    }
    let snapshot = super::index::current();
    let mut hits: Vec<(usize, Hit)> = Vec::new();
    let mut unopened: Vec<String> = Vec::new();
    let mut shown = 0..0;
    let out = ui
        .scope(|ui| {
            // (the rows are laid out one under the other without a gap: the height of a row is all `show_rows` counts with)
            ui.spacing_mut().item_spacing.y = 0.0;
            scroll.show_rows(ui, row_h(), built.rows.len(), |ui, range| {
                shown = range.clone();
                for i in range {
                    let v = &built.rows[i];
                    let open = matches!(v.node, Child::Branch(b) if nav.is_open(built, b));
                    if let Child::Branch(b) = v.node {
                        if let BranchKind::Account { account, load: Load::NotOpened } = &built.tree.branches[b].kind {
                            if open {
                                unopened.push(account.clone());
                            }
                        }
                    }
                    let row = Row { built, v, open, selected: selected == Some(i), focused, chosen, snapshot: snapshot.as_deref() };
                    if let Some(hit) = draw_row(ui, st, &row) {
                        hits.push((i, hit));
                    }
                }
            })
        })
        .inner;
    nav.offset = out.state.clamped_offset().y;
    nav.height = out.inner_rect.height();
    #[cfg(test)]
    {
        nav.drawn = shown.len();
    }
    if focused {
        ui.painter().rect_stroke(area, CornerRadius::same(2), Stroke::new(1.0, theme::palette().accent.gamma_multiply(0.5)), egui::StrokeKind::Inside);
    }
    // (asked after the rows were drawn: the next frame shows "Loading")
    if !unopened.is_empty() {
        ui.ctx().request_repaint();
    }
    for account in unopened {
        st.want_more_repos(&account);
    }
    for (row, hit) in hits {
        ui.memory_mut(|m| m.request_focus(id));
        nav.select(row, false);
        match hit {
            Hit::Star => {
                if let Some((account, repo, favourite)) = nav.built.as_ref().and_then(|b| repo_of(&b.tree, &b.rows, row)) {
                    asks.push(Ask::Favourite { account, repo, on: !favourite });
                }
            }
            Hit::Click { new_tab } => nav.activate(row, new_tab, st, folds, asks),
            Hit::Middle => nav.activate(row, true, st, folds, asks),
        }
    }
}

/// What a row did this frame.
enum Hit {
    Click { new_tab: bool },
    Middle,
    Star,
}

struct Row<'a> {
    built: &'a Built,
    v: &'a Vis,
    open: bool,
    selected: bool,
    focused: bool,
    chosen: Option<&'a ForgeRef>,
    snapshot: Option<&'a super::index::Snapshot>,
}

/// What a row says: its words, the words at its right end with their colour, the tooltip, and the favourite state when it has a star.
struct Words {
    text: String,
    colour: Color32,
    right: Option<(String, Color32)>,
    tip: Option<String>,
    star: Option<(String, bool)>,
}

fn words_of(st: &mut ForgeState, row: &Row) -> Words {
    let pal = theme::palette();
    let mut w = Words { text: String::new(), colour: pal.text, right: None, tip: None, star: None };
    match row.v.node {
        Child::Branch(b) => {
            let branch = &row.built.tree.branches[b];
            match &branch.kind {
                BranchKind::Favourites => w.text = tr("forge-tree-favourites"),
                BranchKind::Account { account, .. } => {
                    let kind = st.account(account).map(|a| a.entry.kind.label()).unwrap_or_default();
                    w.text = format!("{} ({kind})", line(&branch.label));
                    let failed = st.account(account).is_some_and(|a| a.entry.repos.iter().any(|r| st.ci_in(row.snapshot, account, r) == Ci::Failed));
                    if failed {
                        w.right = Some(("●".into(), pal.link_missing));
                        w.tip = Some(tr("forge-ci-failed-marker"));
                    }
                }
                BranchKind::Owner { .. } => w.text = line(&branch.label),
                BranchKind::Repo { account, repo, favourite, .. } => {
                    w.text = line(&branch.label);
                    w.tip = Some(line(repo));
                    w.star = Some((line(repo), *favourite));
                    // the CI of a favourite that is in view (FRG-233)
                    if *favourite {
                        st.want_head_ci(account, repo);
                    }
                }
            }
        }
        Child::Item(i) => match &row.built.tree.leaves[i] {
            Leaf::Kind { account, repo, kind } => {
                w.text = kind.title();
                let counts = row.v.parent.and_then(|p| match row.built.rows[p].node {
                    Child::Branch(b) => match row.built.tree.branches[b].kind {
                        BranchKind::Repo { open_issues, open_pulls, .. } => Some((open_issues, open_pulls)),
                        _ => None,
                    },
                    Child::Item(_) => None,
                });
                let count = counts.and_then(|(issues, pulls)| match kind {
                    ItemKind::Issue => issues,
                    ItemKind::Pull => pulls,
                    ItemKind::Run | ItemKind::Commit => None,
                });
                w.right = count.map(|n| (n.to_string(), pal.muted));
                if *kind == ItemKind::Run && st.ci_in(row.snapshot, account, repo) == Ci::Failed {
                    w.right = super::list::ci_chip(Ci::Failed).map(|(words, fg, _)| (words, fg));
                }
            }
            Leaf::Missing { repo, why, .. } => {
                w.text = tr_args("forge-favourite-gone", &[("repo", &line(repo))]);
                w.colour = pal.muted;
                w.tip = Some(line(why));
                w.star = Some((line(repo), true));
            }
            Leaf::Loading { .. } => {
                w.text = tr("forge-loading");
                w.colour = pal.muted;
            }
            Leaf::Failed { why, .. } => {
                w.text = tr_args("forge-tree-failed", &[("why", &line(why))]);
                w.colour = pal.link_missing;
                w.tip = Some(line(why));
                w.right = Some((tr("forge-retry"), pal.accent));
            }
            Leaf::More { .. } => {
                w.text = tr("forge-tree-more");
                w.colour = pal.accent;
            }
        },
    }
    w
}

fn draw_row(ui: &mut Ui, st: &mut ForgeState, row: &Row) -> Option<Hit> {
    let words = words_of(st, row);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h()), Sense::click());
    let resp = crate::clickable::ringed(ui, resp);
    let pal = theme::palette();
    let chosen = match row.v.node {
        Child::Item(i) => row.chosen.is_some() && list_of(&row.built.tree.leaves[i]).as_ref() == row.chosen,
        Child::Branch(_) => false,
    };
    if row.selected || chosen {
        ui.painter().rect_filled(rect, CornerRadius::same(4), pal.bg_active);
        if row.selected && row.focused {
            ui.painter().rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.5, pal.accent), egui::StrokeKind::Inside);
        }
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(4), pal.bg_hover);
    }
    let x = rect.min.x + 6.0 + row.v.depth as f32 * INDENT;
    let mid = rect.center().y;
    if matches!(row.v.node, Child::Branch(_)) {
        paint_arrow(ui, pos2(x + 5.0, mid), row.open);
    }
    let left = x + 16.0;
    let painter = ui.painter().clone();
    let font = theme::body_font();
    let mut right = rect.max.x - 6.0;
    if words.star.is_some() {
        right -= STAR_W;
    }
    if let Some((text, colour)) = &words.right {
        let galley = painter.layout_no_wrap(text.clone(), theme::body_font(), *colour);
        if right - galley.size().x > left + 60.0 {
            right -= galley.size().x;
            painter.galley(pos2(right, mid - galley.size().y / 2.0), galley, *colour);
            right -= 8.0;
        }
    }
    if let Some(galley) = elided(&painter, &words.text, font, words.colour, right - left) {
        painter.galley(pos2(left, mid - galley.size().y / 2.0), galley, words.colour);
    }
    // the key of the row without the separator, for the tests
    let name = row_key(&row.built.tree, &row.built.rows, row.v).replace('\u{1f}', "/");
    st.rects.push((format!("forge:tree:{name}"), rect));
    let mut hit = None;
    if let Some((repo, on)) = &words.star {
        let at = Rect::from_min_size(pos2(rect.max.x - 6.0 - STAR_W, rect.min.y), vec2(STAR_W, row_h()));
        let star = crate::clickable::ringed(ui, ui.interact(at, resp.id.with("star"), Sense::click()));
        let args = [("repo", repo.as_str())];
        let label = if *on { tr_args("forge-favourite-remove", &args) } else { tr_args("forge-favourite-add", &args) };
        star.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, *on, label.as_str()));
        let colour = if *on {
            pal.warn
        } else if star.hovered() {
            pal.text
        } else {
            pal.muted
        };
        paint_star(ui, at.center(), *on, colour);
        st.rects.push((format!("forge:star:{name}"), at));
        if star.on_hover_text(label).clicked() {
            hit = Some(Hit::Star);
        }
    }
    let said = match &words.right {
        Some((right, _)) => format!("{} {right}", words.text),
        None => words.text.clone(),
    };
    resp.widget_info(|| WidgetInfo::selected(egui::Role::TreeItem, true, row.selected, said.as_str()));
    let resp = match words.tip {
        Some(tip) => resp.on_hover_text(tip),
        None => resp,
    };
    if resp.middle_clicked() {
        hit = Some(Hit::Middle);
    } else if resp.clicked() {
        hit = Some(Hit::Click { new_tab: ui.input(|i| i.modifiers.command) });
    }
    hit
}

/// A five-pointed star, filled or as an outline.
fn paint_star(ui: &Ui, at: egui::Pos2, filled: bool, colour: Color32) {
    let points: Vec<egui::Pos2> = (0..10)
        .map(|i| {
            let angle = std::f32::consts::PI * (i as f32 / 5.0) - std::f32::consts::FRAC_PI_2;
            let r = if i % 2 == 0 { 6.5 } else { 2.8 };
            at + vec2(angle.cos() * r, angle.sin() * r)
        })
        .collect();
    if filled {
        // (a star is not convex: its inner pentagon and its five tips)
        let inner: Vec<egui::Pos2> = points.iter().skip(1).step_by(2).copied().collect();
        ui.painter().add(egui::Shape::convex_polygon(inner, colour, Stroke::NONE));
        for tip in (0..10).step_by(2) {
            ui.painter().add(egui::Shape::convex_polygon(vec![points[(tip + 9) % 10], points[tip], points[tip + 1]], colour, Stroke::NONE));
        }
    }
    ui.painter().add(egui::Shape::closed_line(points, Stroke::new(1.2, colour)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forge::tree::{Branch, LEAVES};

    fn tree() -> Tree {
        let branch = |key: &str, kind, parent, children| Branch { key: key.into(), kind, label: String::new(), default_open: false, parent, children };
        let account = BranchKind::Account { account: "a".into(), load: Load::Loaded };
        let repo = |name: &str| BranchKind::Repo { account: "a".into(), repo: name.into(), favourite: false, open_issues: None, open_pulls: None };
        let leaves = LEAVES.map(|kind| Leaf::Kind { account: "a".into(), repo: "o/abc".into(), kind }).to_vec();
        let branches = vec![branch("a", account, None, vec![Child::Branch(1), Child::Branch(2)]), branch("x", repo("o/xyz"), Some(0), vec![]), branch("b", repo("o/abc"), Some(0), (0..leaves.len()).map(Child::Item).collect())];
        Tree { branches, leaves, roots: vec![0] }
    }

    // spec: FRG-296
    #[test]
    fn frg_296_the_words_leave_the_repositories_that_hold_them_and_what_is_above_them() {
        let (out, forced) = filtered(&tree(), "bc");
        assert_eq!(out.branches.iter().map(|b| b.key.as_str()).collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(out.branches[0].children, [Child::Branch(1)]);
        assert_eq!(forced, [true, false], "the account is opened, the repository is left as it was");
        assert_eq!(out.leaves.len(), LEAVES.len());
        assert!(filtered(&tree(), "nothing").0.branches.is_empty(), "an account with nothing and nothing left to read goes");
    }
}
