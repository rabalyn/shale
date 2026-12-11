//! Draws the tree of EXT-122 and reads its keys. The model is [`super::model`], the visible rows [`super::flat`] and the fold state
//! [`super::folds`]; this module only keeps what the window needs between frames (the built tree, the selected row, the scroll) and
//! paints the rows that are in view. A click or Enter on an item is returned as a [`Choice`]: the one place that decides what choosing an
//! item does is `addon_ui::view`.

use super::flat::{self, Key as TreeKey, Step, Vis};
use super::folds::Folds;
use super::item::{age, Item, StateType};
use super::model::{self, Branch, Child, Kind, Tree};
use crate::addon_ui::filters::draw::Request;
use crate::theme;
use eframe::egui::{self, CornerRadius, FontId, Pos2, Sense, Stroke, Ui, Vec2, WidgetInfo};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// The height of a row.
pub const ROW_H: f32 = 24.0;
/// The indent of one level.
const INDENT: f32 = 16.0;
/// The most views whose folds are kept in the vault's state.
pub const MAX_VIEWS: usize = crate::vault_state::TREE_MAX_VIEWS;

/// An item that was chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub rel: PathBuf,
    /// Ctrl+click or middle click: open it in a new tab.
    pub new_tab: bool,
}

/// What the person chose in the right-click menu of an item (EXT-123, EXT-125): the view does it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Menu {
    /// Open the note of the item in a tab.
    AsNote(PathBuf),
    /// Open the checked address of the item at its source.
    Source(String),
}

/// What is drawn this frame.
pub struct Params<'a> {
    /// Names the view in the saved state and in the ids of the widgets.
    pub salt: &'a str,
    pub items: &'a Arc<Vec<Item>>,
    /// Changes when `items` was made again.
    pub revision: u64,
    /// The words that filter by title, in lower case.
    pub words: &'a str,
    /// Whether the family declares a state type: the counts are open/total, else the total.
    pub typed: bool,
    /// Which vault the folds are from.
    pub vault: u64,
    /// The local date of today, for the ages.
    pub today: (i32, u32, u32),
    /// The name of the item family ("ticket") and of the add-on ("Zammad"), for the entries of the menu of an item.
    pub family: &'a str,
    pub addon: &'a str,
    /// What is said when there is nothing to show.
    pub empty: &'a str,
    /// Filter chips are set and the list has items: with nothing to show, the empty state offers Clear all (EXT-124).
    pub can_clear: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Sel {
    Branch(String),
    Item(PathBuf),
}

struct Built {
    revision: u64,
    words: String,
    items: Arc<Vec<Item>>,
    tree: Tree,
    rows: Vec<Vis>,
    /// The folds the rows were made with.
    fold_gen: u64,
}

/// What the window keeps of one tree between frames.
#[derive(Default)]
pub struct TreeUi {
    vault: Option<u64>,
    folds: Folds,
    fold_gen: u64,
    built: Option<Built>,
    selected: Option<Sel>,
    scroll_to: bool,
    /// What the person asked of the tree this frame outside the rows' own clicks: the view takes it (EXT-124).
    pub request: Option<Request>,
    /// What the person chose in the menu of an item this frame: the view does it.
    pub menu: Option<Menu>,
    offset: f32,
    height: f32,
    /// How many times the tree was built: a frame with nothing new builds nothing.
    #[cfg(test)]
    pub builds: usize,
    /// The rows laid out in the last frame, and the first of them: only the rows in view are.
    #[cfg(test)]
    pub drawn: usize,
    #[cfg(test)]
    pub first_drawn: usize,
}

impl TreeUi {
    fn row_of(&self, sel: &Sel) -> Option<usize> {
        let b = self.built.as_ref()?;
        b.rows.iter().position(|r| match (&r.node, sel) {
            (Child::Branch(i), Sel::Branch(k)) => &b.tree.branches[*i].key == k,
            (Child::Item(i), Sel::Item(p)) => &b.items[*i].rel == p,
            _ => false,
        })
    }

    fn sel_of(&self, row: usize) -> Option<Sel> {
        let b = self.built.as_ref()?;
        Some(match b.rows.get(row)?.node {
            Child::Branch(i) => Sel::Branch(b.tree.branches[i].key.clone()),
            Child::Item(i) => Sel::Item(b.items[i].rel.clone()),
        })
    }

    /// How many rows the tree has in view (not scrolled into the window: all of the open branches).
    #[cfg(test)]
    pub fn row_count(&self) -> usize {
        self.built.as_ref().map_or(0, |b| b.rows.len())
    }

    /// The item of a row (its place in the list the tree was built from).
    #[cfg(test)]
    pub fn item_at(&self, row: usize) -> Option<usize> {
        match self.built.as_ref()?.rows.get(row)?.node {
            Child::Item(i) => Some(i),
            Child::Branch(_) => None,
        }
    }

    /// The count of the branch of a row.
    #[cfg(test)]
    pub fn counts_of_row(&self, row: usize) -> Option<model::Counts> {
        let b = self.built.as_ref()?;
        match b.rows.get(row)?.node {
            Child::Branch(i) => Some(b.tree.branches[i].counts),
            Child::Item(_) => None,
        }
    }

    /// Whether the tree has the item of this note (it passed the filters), in a row that may be folded away.
    #[cfg(test)]
    pub fn has_item(&self, rel: &std::path::Path) -> bool {
        self.built.as_ref().is_some_and(|b| b.items.iter().any(|i| i.rel == rel))
    }

    /// The row that is selected, if it is in view.
    pub fn selected_row(&self) -> Option<usize> {
        self.selected.as_ref().and_then(|s| self.row_of(s))
    }

    /// Builds the tree again when the items or the words changed, and the rows when the folds did.
    fn refresh(&mut self, p: &Params, store: &mut BTreeMap<String, Vec<String>>) {
        if self.vault != Some(p.vault) {
            self.vault = Some(p.vault);
            self.folds = Folds::from_saved(store.get(p.salt).map(Vec::as_slice).unwrap_or_default());
            self.fold_gen += 1;
            self.built = None;
            self.selected = None;
        }
        if self.built.as_ref().is_none_or(|b| b.revision != p.revision || b.words != p.words) {
            let items = if p.words.is_empty() { Arc::clone(p.items) } else { Arc::new(p.items.iter().filter(|i| i.title.to_lowercase().contains(p.words)).cloned().collect()) };
            let tree = model::build(&items);
            #[cfg(test)]
            {
                self.builds += 1;
            }
            self.built = Some(Built { revision: p.revision, words: p.words.to_string(), items, tree, rows: Vec::new(), fold_gen: 0 });
        }
        let filtering = !p.words.is_empty();
        let (folds, gen) = (&self.folds, self.fold_gen);
        if let Some(b) = self.built.as_mut().filter(|b| b.fold_gen != gen || b.rows.is_empty()) {
            // with words, the tree is open along its matches
            b.rows = flat::flatten(&b.tree, &|i| filtering || folds.is_open(&b.tree.branches[i]));
            b.fold_gen = gen;
        }
    }

    fn save(&self, salt: &str, store: &mut BTreeMap<String, Vec<String>>) {
        if self.folds.is_empty() {
            store.remove(salt);
        } else if store.contains_key(salt) || store.len() < MAX_VIEWS {
            store.insert(salt.to_string(), self.folds.to_saved());
        }
    }

    /// Opens or closes the branch of a row (nothing while the words filter: the tree is open then).
    fn fold(&mut self, row: usize, open: bool, p: &Params, store: &mut BTreeMap<String, Vec<String>>) {
        if !p.words.is_empty() {
            return;
        }
        let Some(b) = self.built.as_ref() else { return };
        let Some(Child::Branch(i)) = b.rows.get(row).map(|r| r.node) else { return };
        if self.folds.set(&b.tree.branches[i].clone(), open, &b.tree) {
            self.fold_gen += 1;
            self.save(p.salt, store);
            self.refresh(p, store);
        }
    }

    /// Whether the branch of this row is open.
    fn is_open_row(&self, row: usize, p: &Params) -> bool {
        let Some(b) = self.built.as_ref() else { return false };
        match b.rows.get(row).map(|r| r.node) {
            Some(Child::Branch(i)) => !p.words.is_empty() || self.folds.is_open(&b.tree.branches[i]),
            _ => false,
        }
    }

    fn select(&mut self, row: usize, scroll: bool) {
        self.selected = self.sel_of(row);
        self.scroll_to |= scroll;
    }
}

fn read_keys(ui: &mut Ui) -> Option<TreeKey> {
    use egui::{Key, Modifiers};
    ui.input_mut(|i| {
        [(Key::ArrowUp, TreeKey::Up), (Key::ArrowDown, TreeKey::Down), (Key::ArrowLeft, TreeKey::Left), (Key::ArrowRight, TreeKey::Right), (Key::Home, TreeKey::Home), (Key::End, TreeKey::End), (Key::Enter, TreeKey::Enter)]
            .into_iter()
            .find_map(|(k, t)| i.consume_key(Modifiers::NONE, k).then_some(t))
    })
}

/// What the keys of the frame did, applied to the tree; the item that Enter chose.
fn apply_keys(ui: &mut Ui, st: &mut TreeUi, p: &Params, store: &mut BTreeMap<String, Vec<String>>) -> Option<Choice> {
    let mut chosen = None;
    // every key of the frame, in order (a test or a fast typist sends more than one)
    while let Some(key) = read_keys(ui) {
        let Some(b) = st.built.as_ref() else { break };
        let filtering = !p.words.is_empty();
        let step = flat::step(&b.rows, &|i| filtering || st.folds.is_open(&b.tree.branches[i]), st.selected_row(), key);
        match step {
            Step::Nothing => {}
            Step::Select(row) => st.select(row, true),
            Step::Fold { row, open } => {
                st.select(row, true);
                st.fold(row, open, p, store);
            }
            Step::Choose(i) => {
                chosen = st.built.as_ref().map(|b| Choice { rel: b.items[i].rel.clone(), new_tab: false });
                break;
            }
        }
    }
    chosen
}

/// The height of the part of the tree that scrolls to the selected row, or none when it is in view already.
fn offset_for(st: &TreeUi) -> Option<f32> {
    let row = st.selected_row().filter(|_| st.scroll_to)?;
    let (top, bottom) = (row as f32 * ROW_H, (row + 1) as f32 * ROW_H);
    if st.height <= 0.0 {
        return None;
    }
    if top < st.offset {
        Some(top)
    } else if bottom > st.offset + st.height {
        Some(bottom - st.height)
    } else {
        None
    }
}

/// The mark in front of an item's title: a filled circle for open, a ring for pending, a tick for closed, nothing for unknown. The type
/// is not told by colour alone.
pub(in crate::addon_ui) fn paint_mark(ui: &Ui, at: Pos2, ty: StateType, color: egui::Color32) {
    let p = ui.painter();
    match ty {
        StateType::Open => {
            p.circle_filled(at, 3.5, color);
        }
        StateType::Pending => {
            p.circle_stroke(at, 3.5, Stroke::new(1.3, color));
        }
        StateType::Closed => {
            p.add(egui::Shape::line(vec![at + Vec2::new(-3.5, 0.0), at + Vec2::new(-1.0, 3.0), at + Vec2::new(3.5, -3.5)], Stroke::new(1.4, color)));
        }
        StateType::Unknown => {}
    }
}

fn paint_arrow(ui: &Ui, at: Pos2, open: bool) {
    let pts = if open { vec![at + Vec2::new(-4.0, -2.0), at + Vec2::new(0.0, 2.5), at + Vec2::new(4.0, -2.0)] } else { vec![at + Vec2::new(-2.0, -4.0), at + Vec2::new(2.5, 0.0), at + Vec2::new(-2.0, 4.0)] };
    ui.painter().add(egui::Shape::line(pts, Stroke::new(1.4, theme::palette().muted)));
}

/// The most characters of a title, a state or a label that are laid out (a hostile value can be very long).
const MAX_SHOWN: usize = 160;
/// The least width a title or a label is given before the columns beside it are dropped.
const MIN_TEXT: f32 = 60.0;
const GAP: f32 = 8.0;
/// The widest the state's name is given.
const MAX_STATE_W: f32 = 110.0;

/// The columns of an item row, as spans of x: the title from `left`, and from the right the age and the state if they fit beside a title
/// of [`MIN_TEXT`]. In a narrow pane the state goes first, then the age. Nothing overlaps and no span is negative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cols {
    pub title: (f32, f32),
    pub state: Option<(f32, f32)>,
    pub age: Option<(f32, f32)>,
}

pub fn item_cols(left: f32, right: f32, age_w: f32, state_w: f32) -> Cols {
    let right = right.max(left);
    let mut end = right;
    let take = |w: f32, end: &mut f32| -> Option<(f32, f32)> {
        (w > 0.0 && *end - w - GAP >= left + MIN_TEXT).then(|| {
            let span = (*end - w, *end);
            *end -= w + GAP;
            span
        })
    };
    let age = take(age_w, &mut end);
    let state = take(state_w.min(MAX_STATE_W), &mut end);
    Cols { title: (left, end.max(left)), state, age }
}

/// The columns of a branch row: the label from `left`, and the count on the right if it fits beside a label of [`MIN_TEXT`].
pub fn branch_cols(left: f32, right: f32, count_w: f32) -> ((f32, f32), Option<(f32, f32)>) {
    let right = right.max(left);
    if count_w > 0.0 && right - count_w - GAP >= left + MIN_TEXT {
        ((left, right - count_w - GAP), Some((right - count_w, right)))
    } else {
        ((left, right), None)
    }
}

/// `text` laid out on one line in `width`, cut with "…" when it does not fit (at most [`MAX_SHOWN`] characters are laid out); none when
/// there is no room for any of it.
pub(in crate::addon_ui) fn elided(painter: &egui::Painter, text: &str, font: FontId, color: egui::Color32, width: f32) -> Option<Arc<egui::Galley>> {
    if width < 8.0 || text.is_empty() {
        return None;
    }
    let shown: String = text.chars().take(MAX_SHOWN).collect();
    let mut job = egui::text::LayoutJob::simple_singleline(shown, font, color);
    job.wrap = egui::text::TextWrapping { max_width: width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    Some(painter.layout_job(job))
}

/// What a row did this frame.
enum Hit {
    Click { new_tab: bool },
    Middle,
}

fn draw_row(ui: &mut Ui, row: &Vis, b: &Built, folds: &Folds, p: &Params, (selected, focused): (bool, bool), (request, menu): (&mut Option<Request>, &mut Option<Menu>)) -> (egui::Response, Option<Hit>) {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_H), Sense::click());
    let resp = crate::clickable::pointer(resp);
    let pal = theme::palette();
    if selected {
        ui.painter().rect_filled(rect, CornerRadius::same(4), pal.bg_active);
        if focused {
            ui.painter().rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.5, pal.accent), egui::StrokeKind::Inside);
        }
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(4), pal.bg_hover);
    }
    let x = rect.min.x + 6.0 + row.depth as f32 * INDENT;
    let mid = rect.center().y;
    let painter = ui.painter().clone();
    let (label, tip) = match row.node {
        Child::Branch(i) => {
            let br: &Branch = &b.tree.branches[i];
            let open = !p.words.is_empty() || folds.is_open(br);
            paint_arrow(ui, Pos2::new(x + 6.0, mid), open);
            let cg = painter.layout_no_wrap(br.counts.short(p.typed), FontId::proportional(12.0), pal.muted);
            let (label_span, count_span) = branch_cols(x + 16.0, rect.max.x - 8.0, cg.size().x);
            if let Some((cx, _)) = count_span {
                painter.galley(Pos2::new(cx, mid - cg.size().y / 2.0), cg, pal.muted);
            }
            let color = if br.kind == Kind::Account { pal.text_strong } else { pal.text };
            if let Some(g) = elided(&painter, &br.label, FontId::proportional(13.5), color, label_span.1 - label_span.0) {
                painter.galley(Pos2::new(label_span.0, mid - g.size().y / 2.0), g, color);
            }
            // a group can be the only one shown (EXT-124)
            if let Some(path) = &br.group {
                resp.context_menu(|ui| {
                    if crate::clickable::pointer(ui.button("Only this group")).clicked() {
                        *request = Some(Request::OnlyGroup(path.clone()));
                        ui.close();
                    }
                });
            }
            (br.label.clone(), br.counts.words(p.typed))
        }
        Child::Item(i) => {
            let it = &b.items[i];
            let ty = it.fields.state_type;
            let color = if ty == StateType::Open || ty == StateType::Unknown { pal.text } else { pal.muted };
            paint_mark(ui, Pos2::new(x + 7.0, mid), ty, color);
            let age_text = it.fields.date.and_then(|d| age(&d, p.today)).unwrap_or_default();
            let ag = painter.layout_no_wrap(age_text, FontId::proportional(12.0), pal.muted);
            let state_w = painter.layout_no_wrap(it.fields.state.chars().take(MAX_SHOWN).collect(), FontId::proportional(12.0), pal.muted).size().x;
            let cols = item_cols(x + 20.0, rect.max.x - 8.0, ag.size().x, state_w);
            if let Some((ax, _)) = cols.age {
                painter.galley(Pos2::new(ax, mid - ag.size().y / 2.0), ag, pal.muted);
            }
            if let Some((sx0, sx1)) = cols.state {
                if let Some(sg) = elided(&painter, &it.fields.state, FontId::proportional(12.0), pal.muted, sx1 - sx0) {
                    painter.galley(Pos2::new(sx0, mid - sg.size().y / 2.0), sg, pal.muted);
                }
            }
            if let Some(tg) = elided(&painter, &it.title, FontId::proportional(13.5), color, cols.title.1 - cols.title.0) {
                painter.galley(Pos2::new(cols.title.0, mid - tg.size().y / 2.0), tg, color);
            }
            // the same two ways to open an item as the button of the pane has (EXT-123, EXT-125)
            resp.context_menu(|ui| {
                if crate::clickable::pointer(ui.button(format!("Open {} as note", p.family))).clicked() {
                    *menu = Some(Menu::AsNote(it.rel.clone()));
                    ui.close();
                }
                if let Some(url) = &it.fields.source_url {
                    let entry = crate::clickable::pointer(ui.button(format!("Open in {}", p.addon))).on_hover_text(url);
                    if entry.clicked() {
                        *menu = Some(Menu::Source(url.clone()));
                        ui.close();
                    }
                }
            });
            (it.title.clone(), it.title.clone())
        }
    };
    finish(ui, resp.on_hover_text(tip), &label, selected)
}

fn finish(ui: &Ui, resp: egui::Response, label: &str, selected: bool) -> (egui::Response, Option<Hit>) {
    resp.widget_info(|| WidgetInfo::selected(egui::Role::TreeItem, true, selected, label));
    let hit = if resp.middle_clicked() {
        Some(Hit::Middle)
    } else if resp.clicked() {
        Some(Hit::Click { new_tab: ui.input(|i| i.modifiers.command) })
    } else {
        None
    };
    (resp, hit)
}

/// Draws the tree of `p.items` (EXT-122): only the rows in view are laid out. Returns the item that was chosen by a click or Enter.
pub fn show(ui: &mut Ui, st: &mut TreeUi, p: &Params, store: &mut BTreeMap<String, Vec<String>>) -> Option<Choice> {
    st.refresh(p, store);
    if st.built.as_ref().is_none_or(|b| b.items.is_empty()) {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
            theme::hint(ui, p.empty);
            if p.can_clear && crate::clickable::pointer(ui.button("Clear all")).clicked() {
                st.request = Some(Request::ClearAll);
            }
        });
        return None;
    }
    let area = ui.available_rect_before_wrap();
    let id = ui.make_persistent_id(("addon-tree", p.salt));
    // the tree takes the arrow keys while it has the focus: egui must not move the focus to the next widget with them
    ui.interact(area, id, Sense::focusable_noninteractive());
    ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, tab: false, escape: false }));
    let focused = ui.memory(|m| m.has_focus(id));
    let mut chosen = if focused { apply_keys(ui, st, p, store) } else { None };
    let mut area_ui = egui::ScrollArea::vertical().id_salt(("addon-tree-scroll", p.salt)).auto_shrink([false, false]);
    if let Some(off) = offset_for(st) {
        area_ui = area_ui.vertical_scroll_offset(off);
    }
    st.scroll_to = false;
    let selected_row = st.selected_row();
    let Some(b) = st.built.as_ref() else { return chosen };
    let mut hits: Vec<(usize, Hit)> = Vec::new();
    let mut request: Option<Request> = None;
    let mut menu: Option<Menu> = None;
    #[cfg(test)]
    let mut seen = 0..0;
    let out = ui
        .scope(|ui| {
            // (the rows are laid out one under the other without a gap: the height of a row is all `show_rows` counts with)
            ui.spacing_mut().item_spacing.y = 0.0;
            let folds = &st.folds;
            area_ui.show_rows(ui, ROW_H, b.rows.len(), |ui, range| {
                #[cfg(test)]
                {
                    seen = range.clone();
                }
                for i in range {
                    let (_, hit) = draw_row(ui, &b.rows[i], b, folds, p, (selected_row == Some(i), focused), (&mut request, &mut menu));
                    if let Some(hit) = hit {
                        hits.push((i, hit));
                    }
                }
            })
        })
        .inner;
    #[cfg(test)]
    {
        (st.drawn, st.first_drawn) = (seen.len(), seen.start);
    }
    if request.is_some() {
        st.request = request;
    }
    if menu.is_some() {
        st.menu = menu;
    }
    st.offset = out.state.clamped_offset().y;
    st.height = out.inner_rect.height();
    if focused {
        ui.painter().rect_stroke(area, CornerRadius::same(2), Stroke::new(1.0, theme::palette().accent.gamma_multiply(0.5)), egui::StrokeKind::Inside);
    }
    for (row, hit) in hits {
        ui.memory_mut(|m| m.request_focus(id));
        st.select(row, false);
        let node = st.built.as_ref().and_then(|b| b.rows.get(row)).map(|r| r.node);
        match (node, hit) {
            (Some(Child::Branch(_)), Hit::Click { .. }) => {
                let open = st.is_open_row(row, p);
                st.fold(row, !open, p, store);
            }
            (Some(Child::Item(i)), Hit::Click { new_tab }) => chosen = st.built.as_ref().map(|b| Choice { rel: b.items[i].rel.clone(), new_tab }),
            (Some(Child::Item(i)), Hit::Middle) => chosen = st.built.as_ref().map(|b| Choice { rel: b.items[i].rel.clone(), new_tab: true }),
            _ => {}
        }
    }
    chosen
}
