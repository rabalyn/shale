//! The filters of a tree view as the window draws them (EXT-124): the row above the tree (the title, the words box, the Filter menu button),
//! the chips under it, and the menu with its value lists. [`FilterUi`] is what the window keeps of one view between frames: the chips, the
//! filtered items and the lists of values, each made again only when its input changed (the revision of the items, the chips, the day), and
//! the state of the menu. A list of values draws only the rows in view.

use super::model::{state_word, Catalog, Chip, Chips, Entry, Selection, Slot, Spec, TimeRule, Today, Unit, MAX_N, STATES};
use super::storage;
use crate::addon_ui::tree::draw::elided;
use crate::addon_ui::tree::item::Item;
use crate::theme;
use eframe::egui::{self, CornerRadius, Pos2, Sense, Stroke, Ui, Vec2, WidgetInfo};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The height of a row of a list of values.
const ROW_H: f32 = 24.0;

/// The height of a row, which grows with the text (CFG-100).
fn row_h() -> f32 {
    crate::fonts::px(ROW_H)
}
/// The width of the menu.
const MENU_W: f32 = 360.0;
/// The most height of a list of values.
const LIST_ROWS: f32 = 11.0;
/// The widest a chip is drawn.
const CHIP_MAX_W: f32 = 260.0;
/// The height of a chip.
const CHIP_H: f32 = 22.0;
/// The height of the title, the words box and the button of the row above the tree.
const ROW_BOX_H: f32 = 26.0;

/// Which page of the menu is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Menu,
    Time,
    State,
    Group,
    Declared(usize),
}

/// What the person asked of the tree outside the menu (a right click on a group, the button of the empty state).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Only this group (the empty path is "No group").
    OnlyGroup(Vec<String>),
    ClearAll,
}

struct Out {
    revision: u64,
    generation: u64,
    today: Today,
    items: Arc<Vec<Item>>,
    out_revision: u64,
}

/// The inputs of the menu's rule fields.
struct Inputs {
    younger: String,
    younger_unit: Unit,
    older: String,
    older_unit: Unit,
    from: String,
    to: String,
    error: Option<&'static str>,
}

impl Default for Inputs {
    fn default() -> Self {
        Inputs { younger: "3".into(), younger_unit: Unit::Months, older: "1".into(), older_unit: Unit::Years, from: String::new(), to: String::new(), error: None }
    }
}

/// What the window keeps of the filters of one view.
#[derive(Default)]
pub struct FilterUi {
    /// Which vault and which declaration the chips were read for: a change reads them again from the saved state.
    read_for: Option<(u64, Arc<Spec>)>,
    pub chips: Chips,
    /// Counts the changes of the chips.
    generation: u64,
    out: Option<Out>,
    out_counter: u64,
    catalog: Option<(u64, Arc<Catalog>)>,
    page: Page,
    search: String,
    /// The entries of the open list that the search leaves, with what they were made for.
    shown: Option<(Page, String, u64, Arc<Vec<usize>>)>,
    inputs: Inputs,
    /// How many items were tested against the chips, and how many lists of values were made: counted for the tests.
    #[cfg(test)]
    pub tested: usize,
    #[cfg(test)]
    pub catalogs: usize,
    /// The rows of the value list that were laid out in the last frame.
    #[cfg(test)]
    pub drawn: usize,
}

impl FilterUi {
    /// Reads the chips from the saved state when the vault or the declaration is not the one they were read for.
    pub fn sync(&mut self, vault: u64, spec: &Arc<Spec>, saved: Option<&Vec<String>>) {
        if self.read_for.as_ref().is_some_and(|(v, s)| *v == vault && (Arc::ptr_eq(s, spec) || **s == **spec)) {
            return;
        }
        self.read_for = Some((vault, Arc::clone(spec)));
        self.catalog = None;
        self.shown = None;
        self.out = None;
        self.chips = saved.map(|s| storage::load(s, spec)).unwrap_or_default();
        self.generation += 1;
        self.page = Page::Menu;
    }

    /// Writes the chips to the saved state and makes the lists again.
    fn changed(&mut self, view: &str, spec: &Spec, store: &mut BTreeMap<String, Vec<String>>) {
        self.generation += 1;
        storage::save(store, view, &self.chips, spec);
    }

    /// The items that pass the chips, and a number that changes when they were made again. Without chips these are the items; the list is
    /// made again only when the items, the chips or the day changed.
    pub fn filtered(&mut self, items: &Arc<Vec<Item>>, revision: u64, today: Today) -> (Arc<Vec<Item>>, u64) {
        let fresh = self.out.as_ref().is_some_and(|o| o.revision == revision && o.generation == self.generation && (o.today == today || self.chips.is_empty()));
        if !fresh {
            let selection = Selection::of(&self.chips);
            let list = if selection.is_empty() {
                Arc::clone(items)
            } else {
                #[cfg(test)]
                {
                    self.tested += items.len();
                }
                Arc::new(items.iter().filter(|i| selection.passes(i, today)).cloned().collect())
            };
            self.out_counter += 1;
            self.out = Some(Out { revision, generation: self.generation, today, items: list, out_revision: self.out_counter });
        }
        let out = self.out.as_ref().expect("made above");
        (Arc::clone(&out.items), out.out_revision)
    }

    pub(super) fn catalog(&mut self, items: &[Item], revision: u64, spec: &Spec) -> Arc<Catalog> {
        if let Some((r, c)) = &self.catalog {
            if *r == revision {
                return Arc::clone(c);
            }
        }
        #[cfg(test)]
        {
            self.catalogs += 1;
        }
        let c = Arc::new(Catalog::of(items, spec));
        self.catalog = Some((revision, Arc::clone(&c)));
        c
    }

    /// Does what the person asked of the tree.
    pub fn request(&mut self, req: Request, view: &str, spec: &Spec, store: &mut BTreeMap<String, Vec<String>>) {
        match req {
            Request::OnlyGroup(path) => self.chips.set_only(Chip::Group(path)),
            Request::ClearAll => self.chips.clear(),
        }
        self.changed(view, spec, store);
    }
}

/// What a frame of the header needs.
pub struct Header<'a> {
    /// The key of the view: names it in the saved state and in the ids of the widgets.
    pub salt: &'a str,
    pub title: String,
    pub spec: &'a Spec,
    /// The items before the chips, and their revision (the lists of values are made from them).
    pub items: &'a Arc<Vec<Item>>,
    pub revision: u64,
}

/// The row above the tree: the title, the words box and the Filter button, and under it the chips. `typed` is the words box.
pub fn header(ui: &mut Ui, st: &mut FilterUi, h: &Header, typed: &mut String, store: &mut BTreeMap<String, Vec<String>>) {
    let mut edits: Vec<Edit> = Vec::new();
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            // every part of the row is as high as the box, so that the title, the text of the box and the button sit on one line
            let title = egui::RichText::new(&h.title).strong();
            ui.add_sized([text_width(ui, &h.title, true), ROW_BOX_H], egui::Label::new(title));
            boxed_edit(ui, typed, "Search titles", 180.0, ("addon-filter", h.salt));
            let label = if st.chips.is_empty() { "Filter".to_string() } else { format!("Filter ({})", st.chips.list().len()) };
            let button = ui.add_sized([text_width(ui, &label, false) + 18.0, ROW_BOX_H], egui::Button::new(&label));
            let button = crate::clickable::pointer(button).on_hover_text("Filter by time, state, group and more");
            menu(st, h, &button, &mut edits);
        });
        if !st.chips.is_empty() {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                for c in st.chips.list() {
                    if chip(ui, &c.words(h.spec)) {
                        edits.push(Edit::Remove(c.clone()));
                    }
                }
                let clear = egui::Button::new(egui::RichText::new("Clear all").color(theme::palette().muted)).frame(false);
                if crate::clickable::pointer(ui.add_sized([text_width(ui, "Clear all", false) + 12.0, CHIP_H], clear)).clicked() {
                    edits.push(Edit::ClearAll);
                }
            });
        }
    });
    if apply(&mut st.chips, edits) {
        st.changed(h.salt, h.spec, store);
    }
}

/// A one-line text field with a frame that shows in the dark and the light theme.
fn boxed_edit(ui: &mut Ui, text: &mut String, hint: &str, width: f32, id: impl std::hash::Hash + std::fmt::Debug) -> egui::Response {
    let pal = theme::palette();
    egui::Frame::NONE
        .fill(pal.widget_bg)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(6, 0))
        .show(ui, |ui| ui.add(egui::TextEdit::singleline(text).frame(egui::Frame::NONE).hint_text(hint).desired_width(width - 12.0).min_size(Vec2::new(0.0, ROW_BOX_H - 2.0)).align(egui::Align2::LEFT_CENTER).id_salt(id)))
        .inner
}

/// The width a text takes in the body font (strong: the title's).
fn text_width(ui: &Ui, text: &str, strong: bool) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let color = theme::palette().text;
    ui.painter().layout_no_wrap(text.chars().take(80).collect(), font, color).size().x + if strong { 4.0 } else { 0.0 }
}

/// A change to the chips that the menu or a chip asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Edit {
    Toggle(Chip),
    Add(Chip),
    Remove(Chip),
    ClearAll,
}

fn apply(chips: &mut Chips, edits: Vec<Edit>) -> bool {
    let before = chips.clone();
    for e in edits {
        match e {
            Edit::Toggle(c) => chips.toggle(c),
            Edit::Add(c) => {
                chips.add(c);
            }
            Edit::Remove(c) => {
                chips.remove(&c);
            }
            Edit::ClearAll => chips.clear(),
        }
    }
    *chips != before
}

/// A chip: the text and a cross; true when it was clicked (it is removed alone).
fn chip(ui: &mut Ui, text: &str) -> bool {
    let pal = theme::palette();
    let font = theme::body_font();
    let cross = 14.0;
    let galley_w = (CHIP_MAX_W - cross - 14.0).min(ui.available_width().max(120.0) - cross - 14.0);
    let Some(g) = elided(ui.painter(), text, font, pal.text, galley_w) else { return false };
    let size = Vec2::new(g.size().x + cross + 14.0, CHIP_H);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let resp = crate::clickable::ringed(ui, resp).on_hover_text(format!("{text}. Click to remove."));
    let fill = if resp.hovered() { pal.bg_hover } else { pal.bg_active };
    ui.painter().rect(rect, CornerRadius::same(11), fill, Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
    ui.painter().galley(Pos2::new(rect.min.x + 8.0, rect.center().y - g.size().y / 2.0), g, pal.text);
    let c = Pos2::new(rect.max.x - 11.0, rect.center().y);
    let s = Stroke::new(1.3, if resp.hovered() { pal.text_strong } else { pal.muted });
    ui.painter().line_segment([c + Vec2::new(-3.0, -3.0), c + Vec2::new(3.0, 3.0)], s);
    ui.painter().line_segment([c + Vec2::new(-3.0, 3.0), c + Vec2::new(3.0, -3.0)], s);
    resp.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, text));
    resp.clicked()
}

/// The menu under the Filter button.
fn menu(st: &mut FilterUi, h: &Header, button: &egui::Response, edits: &mut Vec<Edit>) {
    let shown = egui::Popup::from_toggle_button_response(button).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).width(MENU_W).show(|ui| {
        ui.set_width(MENU_W);
        match st.page {
            Page::Menu => menu_page(ui, st, h),
            page => {
                ui.horizontal(|ui| {
                    if crate::clickable::pointer(ui.button("‹ Back")).clicked() {
                        st.page = Page::Menu;
                        st.search.clear();
                    }
                    let name = match page {
                        Page::Declared(i) => h.spec.filters().get(i).map(|f| f.label.clone()).unwrap_or_default(),
                        Page::Time => "Time".to_string(),
                        Page::State => "State".to_string(),
                        _ => "Group".to_string(),
                    };
                    ui.label(egui::RichText::new(name).strong());
                });
                ui.add_space(4.0);
                match page {
                    Page::Time => time_page(ui, st, h, edits),
                    Page::State => state_page(ui, st, h, edits),
                    Page::Group | Page::Declared(_) => list_page(ui, st, h, page, edits),
                    Page::Menu => {}
                }
            }
        }
    });
    if shown.is_none() {
        st.page = Page::Menu;
        st.search.clear();
    }
}

/// How many chips a filter has.
fn count_of(chips: &Chips, slot: Slot) -> usize {
    chips.list().iter().filter(|c| c.slot() == slot).count()
}

fn menu_page(ui: &mut Ui, st: &mut FilterUi, h: &Header) {
    let go = |ui: &mut Ui, name: &str, slot: Slot, page: Page, st: &mut FilterUi| {
        let n = count_of(&st.chips, slot);
        let text = if n == 0 { name.to_string() } else { format!("{name} ({n})") };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h()), Sense::click());
        let resp = crate::clickable::ringed(ui, resp);
        let pal = theme::palette();
        if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(4), pal.bg_hover);
        }
        if let Some(g) = elided(ui.painter(), &text, theme::body_font(), pal.text, rect.width() - 36.0) {
            ui.painter().galley(Pos2::new(rect.min.x + 8.0, rect.center().y - g.size().y / 2.0), g, pal.text);
        }
        let c = Pos2::new(rect.max.x - 12.0, rect.center().y);
        ui.painter().add(egui::Shape::line(vec![c + Vec2::new(-2.0, -4.0), c + Vec2::new(2.5, 0.0), c + Vec2::new(-2.0, 4.0)], Stroke::new(1.4, pal.muted)));
        resp.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &text));
        if resp.clicked() {
            st.page = page;
            st.search.clear();
        }
    };
    if h.spec.has_time() {
        go(ui, "Time", Slot::Time, Page::Time, st);
    }
    if h.spec.has_state() {
        go(ui, "State", Slot::State, Page::State, st);
    }
    go(ui, "Group", Slot::Group, Page::Group, st);
    for (i, f) in h.spec.filters().iter().enumerate() {
        go(ui, &f.label, Slot::Declared(i), Page::Declared(i), st);
    }
    if !st.chips.is_empty() {
        ui.separator();
        theme::hint(ui, "Different filters are combined. Several values of one filter are alternatives.");
    }
}

fn toggle_row(ui: &mut Ui, on: bool, text: &str, count: Option<usize>) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h()), Sense::click());
    let resp = crate::clickable::ringed(ui, resp);
    paint_row(ui, rect, &resp, on, text, count);
    resp.widget_info(|| WidgetInfo::selected(egui::Role::CheckBox, true, on, text));
    resp.clicked()
}

fn paint_row(ui: &Ui, rect: egui::Rect, resp: &egui::Response, on: bool, text: &str, count: Option<usize>) {
    let pal = theme::palette();
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(4), pal.bg_hover);
    }
    let boxr = egui::Rect::from_center_size(Pos2::new(rect.min.x + 12.0, rect.center().y), Vec2::splat(13.0));
    ui.painter().rect_stroke(
        boxr,
        CornerRadius::same(3),
        Stroke::new(
            1.2,
            if on {
                pal.accent
            } else if resp.hovered() {
                pal.text_strong
            } else {
                pal.muted
            },
        ),
        egui::StrokeKind::Inside,
    );
    if on {
        let c = boxr.center();
        ui.painter().add(egui::Shape::line(vec![c + Vec2::new(-3.0, 0.0), c + Vec2::new(-1.0, 2.5), c + Vec2::new(3.5, -2.5)], Stroke::new(1.5, pal.accent)));
    }
    let mut right = rect.max.x - 8.0;
    if let Some(n) = count {
        let g = ui.painter().layout_no_wrap(n.to_string(), theme::body_font(), pal.muted);
        right -= g.size().x;
        ui.painter().galley(Pos2::new(right, rect.center().y - g.size().y / 2.0), g, pal.muted);
        right -= 8.0;
    }
    if let Some(g) = elided(ui.painter(), text, theme::body_font(), pal.text, right - (rect.min.x + 26.0)) {
        ui.painter().galley(Pos2::new(rect.min.x + 26.0, rect.center().y - g.size().y / 2.0), g, pal.text);
    }
}

fn state_page(ui: &mut Ui, st: &mut FilterUi, h: &Header, edits: &mut Vec<Edit>) {
    let catalog = st.catalog(h.items, h.revision, h.spec);
    for (i, s) in STATES.into_iter().enumerate() {
        let chip = Chip::State(s);
        let name = state_word(s);
        let mut text = name.to_string();
        if let Some(first) = text.get_mut(..1) {
            first.make_ascii_uppercase();
        }
        if toggle_row(ui, st.chips.contains(&chip), &text, Some(catalog.states[i])) {
            edits.push(Edit::Toggle(chip));
        }
    }
}

/// A field of digits; true when Enter was pressed in it.
fn number(ui: &mut Ui, text: &mut String, id: &str) -> bool {
    let r = ui.add(egui::TextEdit::singleline(text).desired_width(44.0).id_salt(id));
    text.retain(|c| c.is_ascii_digit());
    text.truncate(4);
    entered(ui, &r)
}

/// Enter was pressed in the field that has just lost the focus.
fn entered(ui: &Ui, r: &egui::Response) -> bool {
    r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

/// The three units as labels to choose from (a menu inside the menu would close it).
fn unit_box(ui: &mut Ui, unit: &mut Unit, label: &str) {
    for u in Unit::ALL {
        let resp = crate::clickable::pointer(ui.selectable_label(*unit == u, u.code()));
        resp.widget_info(|| WidgetInfo::selected(egui::Role::Button, true, *unit == u, format!("{label} {}", u.code())));
        if resp.clicked() {
            *unit = u;
        }
    }
}

/// A row of a label and its fields. The row is as high as its tallest widget (a button) from its first widget on, so that all of them are
/// centred in it: in `ui.horizontal` the row starts as high as a label, and a field that is taller sits lower than the label before it.
fn line(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let high = ui.spacing().interact_size.y.max(ui.text_style_height(&egui::TextStyle::Body) + 2.0 * ui.spacing().button_padding.y);
    ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), high), egui::Layout::left_to_right(egui::Align::Center), add);
}

fn time_page(ui: &mut Ui, st: &mut FilterUi, h: &Header, edits: &mut Vec<Edit>) {
    let year = Chip::Time(TimeRule::ThisYear);
    if toggle_row(ui, st.chips.contains(&year), "This year", None) {
        edits.push(Edit::Toggle(year));
    }
    ui.add_space(6.0);
    let salt = h.salt;
    let rule = |ui: &mut Ui, label: &str, text: &mut String, unit: &mut Unit, make: fn(u32, Unit) -> TimeRule, error: &mut Option<&'static str>, edits: &mut Vec<Edit>| {
        line(ui, |ui| {
            ui.label(label);
            let entered = number(ui, text, &format!("{salt}-{label}"));
            unit_box(ui, unit, label);
            if crate::clickable::pointer(ui.button("Add")).on_hover_text(format!("{label} this many {}", unit.code())).clicked() || entered {
                match text.parse::<u32>().ok().filter(|n| (1..=MAX_N).contains(n)) {
                    Some(n) => {
                        *error = None;
                        edits.push(Edit::Add(Chip::Time(make(n, *unit))));
                    }
                    None => *error = Some("Enter a number from 1 to 9999."),
                }
            }
        });
    };
    let inputs = &mut st.inputs;
    rule(ui, "Younger than", &mut inputs.younger, &mut inputs.younger_unit, TimeRule::Younger, &mut inputs.error, edits);
    rule(ui, "Older than", &mut inputs.older, &mut inputs.older_unit, TimeRule::Older, &mut inputs.error, edits);
    ui.add_space(6.0);
    line(ui, |ui| {
        ui.label("From");
        let from = ui.add(egui::TextEdit::singleline(&mut inputs.from).hint_text("2026-01-31").desired_width(100.0).id_salt((salt, "from")));
        ui.label("to");
        let to = ui.add(egui::TextEdit::singleline(&mut inputs.to).hint_text("2026-02-28").desired_width(100.0).id_salt((salt, "to")));
        if crate::clickable::pointer(ui.button("Add")).on_hover_text("Add the range").clicked() || entered(ui, &from) || entered(ui, &to) {
            match (super::model::parse_day(&inputs.from), super::model::parse_day(&inputs.to)) {
                (Some(a), Some(b)) => {
                    inputs.error = None;
                    edits.push(Edit::Add(Chip::Time(TimeRule::between(a, b))));
                }
                _ => inputs.error = Some("Enter both days as year-month-day, for example 2026-01-31."),
            }
        }
    });
    if let Some(e) = inputs.error {
        theme::hint(ui, e);
    }
    theme::hint(ui, "Both days of a range count. Items without a date match no time filter.");
}

fn list_page(ui: &mut Ui, st: &mut FilterUi, h: &Header, page: Page, edits: &mut Vec<Edit>) {
    let catalog = st.catalog(h.items, h.revision, h.spec);
    boxed_edit(ui, &mut st.search, "Search values", ui.available_width() - 14.0, (h.salt, "values"));
    let query = st.search.trim().to_lowercase();
    match page {
        Page::Group => values(ui, st, &List { entries: &catalog.groups, page, query: &query, revision: h.revision, make: &|k: &Vec<String>| Chip::Group(k.clone()) }, edits),
        Page::Declared(i) => {
            if let Some(entries) = catalog.declared.get(i) {
                values(ui, st, &List { entries, page, query: &query, revision: h.revision, make: &|k: &Option<String>| Chip::Declared(i, k.clone()) }, edits);
            }
        }
        _ => {}
    }
}

/// A list of values: the entries, which page it is, what is searched, and how an entry becomes a chip.
struct List<'a, K> {
    entries: &'a [Entry<K>],
    page: Page,
    query: &'a str,
    revision: u64,
    make: &'a dyn Fn(&K) -> Chip,
}

/// A list of values with only the rows in view drawn; the search leaves the entries that have the words in them.
fn values<K>(ui: &mut Ui, st: &mut FilterUi, list: &List<K>, edits: &mut Vec<Edit>) {
    let fresh = st.shown.as_ref().is_some_and(|(p, q, r, _)| *p == list.page && q == list.query && *r == list.revision);
    if !fresh {
        let found: Vec<usize> = list.entries.iter().enumerate().filter(|(_, e)| list.query.is_empty() || e.lower.contains(list.query)).map(|(i, _)| i).collect();
        st.shown = Some((list.page, list.query.to_string(), list.revision, Arc::new(found)));
    }
    let found = Arc::clone(&st.shown.as_ref().expect("made above").3);
    ui.add_space(4.0);
    if found.is_empty() {
        theme::hint(ui, if list.entries.is_empty() { "No values yet." } else { "Nothing matches." });
        return;
    }
    // about eleven rows, fewer when the window is low or the list is short; the menu is as high as that on every page
    let room = (ui.ctx().content_rect().bottom() - ui.next_widget_position().y - 24.0).max(4.0 * row_h());
    let height = (LIST_ROWS * row_h()).min(room).min(found.len() as f32 * row_h());
    // the rows lie one under the other with no gap, and `show_rows` counts a row as its height plus the gap: the gap is none before it is
    // asked (as in the tree), not inside, where the positions it worked out would not fit the rows
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().id_salt((page_id(list.page), "values")).min_scrolled_height(height).max_height(height).auto_shrink([false, false]).show_rows(ui, row_h(), found.len(), |ui, range| {
            #[cfg(test)]
            {
                st.drawn = range.len();
            }
            for row in range {
                let Some(e) = found.get(row).and_then(|&i| list.entries.get(i)) else { continue };
                let chip = (list.make)(&e.key);
                if toggle_row(ui, st.chips.contains(&chip), &e.label, Some(e.count)) {
                    edits.push(Edit::Toggle(chip));
                }
            }
        });
    });
}

fn page_id(page: Page) -> String {
    format!("{page:?}")
}
