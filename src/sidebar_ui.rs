//! Drawing and dragging of the menubars (LAY-001…LAY-011). The model is in `sidebar.rs`, the
//! decision in ADR-0014.

use crate::addon_ui::ribbon::{AddonIcon, AddonIcons};
use crate::app::{muted, Action, LeftPanel, Modal, RightPanel, ShaleApp, View};
use crate::layout::{icon_button_sense, paint_icon, Icon};
use crate::sidebar::{drag_border, Dest, Item, Layout, Mode, Side, EQUAL};
use crate::theme;
use eframe::egui::{self, Align, CornerRadius, Id, LayerId, Layout as UiLayout, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};

/// The height of a menubar of the right sidebar, and its icons.
const BAR_H: f32 = 30.0;
const ICON: f32 = 26.0;
/// How far one entry of the menu moves the border of a view.
const VIEW_STEP: f32 = 40.0;

/// What the window knows about the icons: the layout, a drag in progress, where things were drawn.
#[derive(Default)]
pub struct SideState {
    pub layout: Layout,
    /// what the panels that read the open note's text work from (PERF-060)
    pub settle: crate::panel_settle::Settle,
    /// the measured heights of the rows of the link panels (PERF-093, PERF-094)
    pub(crate) link_rows: crate::virtual_list::RowLists,
    /// the keyboard goes to the tag list, or into the right sidebar, at its next frame (NAV-011)
    pub(crate) focus_tags: bool,
    pub(crate) focus_right: bool,
    /// the panel the left sidebar shows
    pub left: LeftPanel,
    /// the icon being dragged with the mouse
    pub drag: Option<Item>,
    /// the side of the window the drag started at
    pub(crate) drag_from: Side,
    /// a view dropped on the other side, waiting for "Move or copy?" (LAY-021)
    pub(crate) ask: Option<Ask>,
    /// a panel shown by a click on its shortcut in the ribbon (LAY-011), below the views
    pub peek: Option<RightPanel>,
    /// the share of the height of that panel (not stored, LAY-012); 0: the equal share
    pub(crate) peek_weight: u32,
    /// "Reset layout" (LAY-014): the left and the right sidebar take their default width at their
    /// next frame (LAY-018)
    pub(crate) reset_widths: [bool; 2],
    /// a width set by a key, for their next frame (LAY-018)
    pub(crate) set_widths: [Option<f32>; 2],
    /// where things were drawn this frame (and the frame before the next one)
    pub(crate) ribbon_rect: Option<Rect>,
    /// where the vault switcher is drawn this frame: the strip of the left sidebar, or the ribbon
    /// icon while that is hidden (VAULT-030); the dropdown opens at it
    pub(crate) vault_button: Option<Rect>,
    pub(crate) ribbon_icons: Vec<(Item, Rect)>,
    pub(crate) bars: Vec<Bar>,
    /// the content of each view and the place a new view would get if an icon is dropped there
    pub(crate) bodies: Vec<(usize, Rect)>,
    pub(crate) right_rect: Option<Rect>,
    /// the grips between two views: the index of the lower view and the place to grab (LAY-012)
    pub(crate) borders: Vec<(usize, Rect)>,
    /// the entries of the open icon menu (LAY-013)
    pub(crate) menu: IconMenu,
    /// what dropping now would do (for the marker, and for tests)
    pub(crate) cue: Cue,
    /// where the buttons of the question were drawn
    pub(crate) ask_buttons: AskButtons,
    /// the view state of the compact panes of the main views, one per place (LAY-031)
    pub(crate) panes: PaneStates,
    /// the icons of the add-ons that are in use (EXT-417)
    pub(crate) addons: AddonIcons,
    /// Is the forge add-on in use in the open vault: its icon is drawn then (FRG-301).
    pub(crate) forge_in_use: bool,
    /// Can an add-on make a new diagram: the icon for it is drawn then (EXT-513).
    pub(crate) new_diagram: bool,
}

/// The state of the views of the right sidebar that are companions of a main view: the account,
/// folder or feed chosen there, the selection and the scroll. Each is separate from the main tab
/// of the same kind (ADR-0038); the data and the background work are shared.
#[derive(Default)]
pub(crate) struct PaneStates {
    pub mail: crate::mail::sidebar_pane::MailPane,
    pub calendar: crate::calendar::sidebar_pane::CalendarPane,
    pub social: crate::social::sidebar_pane::SocialPane,
    pub chat: crate::chat::sidebar_pane::ChatPane,
}

/// A drop of Files, Search or Tags on the other side that waits for the answer to "Move or copy?".
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Ask {
    pub item: Item,
    pub dest: Dest,
    pub from: Side,
    /// where the question is drawn
    pub at: Pos2,
}

/// Where the entries of the open icon menu are (LAY-013, LAY-014).
#[derive(Default)]
pub(crate) struct IconMenu {
    pub remove: Option<Rect>,
    pub reset: Option<Rect>,
    pub restore: Vec<(Item, Rect)>,
    /// "Move to / Copy to the other side" (LAY-024)
    pub to_other: Option<(Rect, Rect)>,
}

/// Where the buttons of the question "Move or copy?" are drawn (LAY-021).
#[derive(Default)]
pub(crate) struct AskButtons {
    pub moved: Option<Rect>,
    pub copied: Option<Rect>,
    pub cancel: Option<Rect>,
}

/// The menubar of one view of the right sidebar, as drawn.
pub(crate) struct Bar {
    pub view: usize,
    pub rect: Rect,
    pub icons: Vec<(Item, Rect)>,
}

/// What the pointer shows while an icon is dragged.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub enum Cue {
    #[default]
    None,
    /// the icon would land in the ribbon with this many icons above it; the marker line is `line`
    Ribbon { at: usize, line: [Pos2; 2] },
    /// the icon would land in the menubar of this view with this many icons before it
    Bar { view: usize, at: usize, line: [Pos2; 2] },
    /// the icon would make a new view at this place of the stack; the zone is highlighted (LAY-009)
    Zone { at: usize, rect: Rect },
    /// the icon cannot live here (LAY-006)
    Refused,
}

impl SideState {
    pub fn new(layout: Layout) -> SideState {
        SideState { layout, ..SideState::default() }
    }

    /// Forget where things were drawn (before a frame draws them again).
    pub(crate) fn clear_geometry(&mut self) {
        self.ribbon_rect = None;
        self.vault_button = None;
        self.ribbon_icons.clear();
        self.bars.clear();
        self.bodies.clear();
        self.right_rect = None;
        self.borders.clear();
        self.menu = IconMenu::default();
    }

    /// Is the icon drawn: an add-on's only while the add-on is in use in the vault (EXT-417).
    pub(crate) fn shows(&self, item: Item) -> bool {
        // (the Forges icon is a source of the host, and follows the same rule, FRG-301)
        if item == Item::FORGE {
            return self.forge_in_use;
        }
        if item == Item::Diagram {
            return self.new_diagram;
        }
        !matches!(item, Item::Addon(id) if !self.addons.in_use.contains_key(id))
    }

    /// The icons of the ribbon that are drawn, in order.
    pub(crate) fn drawn_ribbon(&self) -> impl Iterator<Item = Item> + '_ {
        self.layout.ribbon.iter().copied().filter(|i| self.shows(*i))
    }

    fn addon(&self, item: Item) -> Option<&AddonIcon> {
        match item {
            Item::Addon(id) => self.addons.in_use.get(id),
            _ => None,
        }
    }

    pub(crate) fn icon_of(&self, item: Item) -> Icon {
        self.addon(item).map_or_else(|| item.icon(), |a| a.icon)
    }

    pub(crate) fn name_of(&self, item: Item) -> &'static str {
        self.addon(item).map_or_else(|| item.name(), |a| a.name)
    }

    pub(crate) fn tip_of(&self, item: Item) -> &'static str {
        self.addon(item).map_or_else(|| item.tip(), |a| a.name)
    }

    /// What dropping `item` at `pos` would do.
    fn cue_at(&self, item: Item, pos: Pos2) -> Cue {
        if let Some(r) = self.ribbon_rect.filter(|r| r.contains(pos)) {
            let at = self.ribbon_icons.iter().filter(|(_, ir)| ir.center().y < pos.y).count();
            let y = match (at.checked_sub(1).and_then(|i| self.ribbon_icons.get(i)), self.ribbon_icons.get(at)) {
                (Some((_, a)), Some((_, b))) => (a.max.y + b.min.y) / 2.0,
                (None, Some((_, b))) => b.min.y - 2.0,
                (Some((_, a)), None) => a.max.y + 2.0,
                (None, None) => r.min.y,
            };
            return Cue::Ribbon { at, line: [Pos2::new(r.min.x + 6.0, y), Pos2::new(r.max.x - 6.0, y)] };
        }
        if let Some(b) = self.bars.iter().find(|b| b.rect.contains(pos)) {
            if !item.fits_right() {
                return Cue::Refused;
            }
            let at = b.icons.iter().filter(|(_, ir)| ir.center().x < pos.x).count();
            let x = match (at.checked_sub(1).and_then(|i| b.icons.get(i)), b.icons.get(at)) {
                (Some((_, l)), Some((_, r))) => (l.max.x + r.min.x) / 2.0,
                (None, Some((_, r))) => r.min.x - 1.0,
                (Some((_, l)), None) => l.max.x + 1.0,
                (None, None) => b.rect.min.x,
            };
            return Cue::Bar { view: b.view, at, line: [Pos2::new(x, b.rect.min.y + 3.0), Pos2::new(x, b.rect.max.y - 3.0)] };
        }
        let zone = self.bodies.iter().find(|(_, r)| r.contains(pos)).copied().or_else(|| self.right_rect.filter(|r| self.layout.views.is_empty() && r.contains(pos)).map(|r| (0, r)));
        match zone {
            Some(_) if !item.fits_right() => Cue::Refused,
            Some((at, rect)) => Cue::Zone { at, rect },
            None => Cue::None,
        }
    }
}

impl ShaleApp {
    /// Show the History panel in the right sidebar: in the view that has it, else as a shortcut panel (HIST-003).
    pub(crate) fn show_history_in_sidebar(&mut self) {
        if !self.side.layout.show_panel(RightPanel::History) {
            self.side.peek = Some(RightPanel::History);
            self.side.peek_weight = EQUAL;
        }
        self.cfg.show_right = true;
    }

    /// Show a view of the left sidebar where it is: in the left sidebar when its icon is in the
    /// ribbon, else in the right view that has it (LAY-025).
    pub(crate) fn show_left_view(&mut self, panel: LeftPanel) {
        self.side.left = panel;
        let item = panel.item();
        if !self.side.layout.on_left(item) && self.side.layout.on_right(item) {
            if let Some(v) = self.side.layout.views.iter_mut().find(|v| v.icons.contains(&item)) {
                v.active = item;
            }
            self.cfg.show_right = true;
        } else {
            self.cfg.show_left = true;
        }
    }

    /// Show or close a panel from its shortcut in the ribbon (LAY-011).
    pub(crate) fn toggle_peek(&mut self, panel: RightPanel) {
        if self.side.peek == Some(panel) && self.cfg.show_right {
            self.side.peek = None;
        } else {
            self.side.peek = Some(panel);
            self.side.peek_weight = EQUAL;
            self.cfg.show_right = true;
        }
    }

    /// The icons of the ribbon between the two sidebar toggles and Settings (LAY-001).
    pub(crate) fn ribbon_items(&mut self, ui: &mut Ui) {
        self.side.ribbon_rect = Some(ui.max_rect().expand2(Vec2::new(6.0, 8.0)));
        let cur = self.tabbar.tabs.get(self.tabbar.active).map(|t| t.view.clone());
        let badges = crate::key_badges::Badges::of_frame(&self.keymap, ui);
        let drawn: Vec<Item> = self.side.drawn_ribbon().collect();
        for (slot, item) in drawn.into_iter().enumerate() {
            let active = match item {
                Item::Files => self.cfg.show_left && self.side.left == LeftPanel::Files,
                Item::Search => self.cfg.show_left && self.side.left == LeftPanel::Search,
                Item::Tags => self.cfg.show_left && self.side.left == LeftPanel::Tags,
                Item::Graph => cur == Some(View::graph()),
                Item::Tasks => cur == Some(View::Tasks),
                Item::Boards => cur == Some(View::Boards),
                Item::Keymap => cur == Some(View::Keymap),
                Item::Unlinked => cur == Some(View::Unlinked),
                Item::Trash => cur == Some(View::Trash),
                Item::Source(s) => s.shows(cur.as_ref()),
                Item::Import => matches!(self.modal, Some(Modal::Import(_))),
                Item::Panel(p) => self.cfg.show_right && self.side.peek == Some(p),
                Item::Addon(id) => self.side.addons.in_use.get(id).is_some_and(|a| a.shows(cur.as_ref())),
                Item::Switcher | Item::Drawing | Item::NewNote | Item::Diagram => false,
            };
            let resp = icon_button_sense(ui, self.side.icon_of(item), 30.0, active, self.side.tip_of(item), Sense::click_and_drag());
            self.side.ribbon_icons.push((item, resp.rect));
            if let Some(&key) = crate::keys::RIBBON_SLOTS.get(slot) {
                badges.paint(ui, resp.rect, key);
            }
            if resp.drag_started() {
                self.side.drag = Some(item);
                self.side.drag_from = Side::Left;
            } else if resp.clicked() {
                self.ribbon_click(item);
            } else if resp.middle_clicked() {
                self.ribbon_middle_click(item);
            }
            crate::clickable::menu_key::context_menu(&resp, false, |ui| self.icon_menu(ui, item, false));
        }
    }

    /// A middle click on the Mail, Feeds or Calendar icon opens that view in a new tab (LAY-017).
    fn ribbon_middle_click(&mut self, item: Item) {
        let view = match item {
            Item::Source(source) => Some(source.view()),
            Item::Addon(id) => self.side.addons.in_use.get(id).and_then(AddonIcon::open),
            _ => None,
        };
        self.actions.extend(view.map(Action::ShowViewInNewTab));
    }

    /// The right-click menu of an icon: remove it, restore removed ones, reset the layout
    /// (LAY-013, LAY-014).
    fn icon_menu(&mut self, ui: &mut Ui, item: Item, in_view: bool) {
        // the last icon of the ribbon stays, so that this menu can always be opened
        let removable = in_view || self.side.drawn_ribbon().count() > 1;
        let remove = ui.add_enabled(removable, egui::Button::new(if in_view { "Remove from this view" } else { "Remove from the ribbon" }));
        self.side.menu.remove = Some(remove.rect);
        if remove.clicked() {
            self.side.layout.hide(item, if in_view { Side::Right } else { Side::Left });
            if matches!(item, Item::Panel(p) if self.side.peek == Some(p)) {
                self.side.peek = None;
            }
            self.layout_changed();
            ui.close();
        }
        self.movable_menu(ui, item, in_view);
        for hidden in self.side.layout.hidden.clone() {
            if !self.side.shows(hidden) {
                continue;
            }
            let entry = ui.button(format!("Restore {}", self.side.name_of(hidden)));
            self.side.menu.restore.push((hidden, entry.rect));
            if entry.clicked() {
                self.side.layout.restore(hidden);
                self.layout_changed();
                ui.close();
            }
        }
        ui.separator();
        let reset = ui.button("Reset layout");
        self.side.menu.reset = Some(reset.rect);
        if reset.clicked() {
            self.side.layout = Layout::default();
            self.side.peek = None;
            self.cfg.widths.left_sidebar_width = None;
            self.cfg.widths.right_sidebar_width = None;
            self.side.reset_widths = [true, true];
            self.layout_changed();
            ui.close();
        }
    }

    /// "Move to / Copy to" the other side for Files, Search and Tags: the path to LAY-021 and
    /// LAY-022 without the mouse (LAY-024). Not offered when the view is on the other side
    /// already (then "Remove" does the same).
    fn movable_menu(&mut self, ui: &mut Ui, item: Item, in_view: bool) {
        let from = if in_view { Side::Right } else { Side::Left };
        let there = if in_view { self.side.layout.on_left(item) } else { self.side.layout.on_right(item) };
        if !item.is_movable() || there {
            return;
        }
        let (to, dest) = if in_view {
            ("left", Dest::Ribbon(self.side.layout.ribbon.len()))
        } else {
            match self.side.layout.views.len() {
                0 => ("right", Dest::NewView { at: 0 }),
                n => ("right", Dest::Bar { view: n - 1, at: self.side.layout.views[n - 1].icons.len() }),
            }
        };
        let moved = ui.button(format!("Move to the {to} sidebar"));
        let copied = ui.button(format!("Copy to the {to} sidebar"));
        self.side.menu.to_other = Some((moved.rect, copied.rect));
        let mode = if moved.clicked() {
            Mode::Move
        } else if copied.clicked() {
            Mode::Copy
        } else {
            return;
        };
        self.place_view(item, dest, from, mode);
        if dest.side() == Side::Right {
            self.cfg.show_right = true;
        }
        ui.close();
    }

    /// Put an icon at a place and keep the layout (LAY-005, LAY-021).
    fn place_view(&mut self, item: Item, dest: Dest, from: Side, mode: Mode) {
        if self.side.layout.apply(item, dest, from, mode).is_ok() {
            if let Item::Panel(p) = item {
                if self.side.peek == Some(p) {
                    self.side.peek = None;
                }
            }
            self.layout_changed();
        }
    }

    /// The question after a view was dropped on the other side: move, copy or cancel (LAY-021).
    /// Esc cancels.
    pub(crate) fn side_ask_tick(&mut self, ctx: &egui::Context) {
        self.side.ask_buttons = AskButtons::default();
        let Some(ask) = self.side.ask else { return };
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.side.ask = None;
            return;
        }
        let to = if ask.dest.side() == Side::Right { "right" } else { "left" };
        let mut answer = None;
        let mut buttons = AskButtons::default();
        egui::Window::new("Move or copy?").order(Order::Foreground).collapsible(false).resizable(false).fixed_pos(ask.at).show(ctx, |ui| {
            ui.set_max_width(300.0);
            ui.label(format!("{} to the {to} sidebar: take it from the other side (move), or show it on both sides (copy)?", ask.item.name()));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let moved = ui.button("Move");
                let copied = ui.button("Copy");
                let cancel = ui.button("Cancel");
                (buttons.moved, buttons.copied, buttons.cancel) = (Some(moved.rect), Some(copied.rect), Some(cancel.rect));
                answer = if moved.clicked() {
                    Some(Some(Mode::Move))
                } else if copied.clicked() {
                    Some(Some(Mode::Copy))
                } else if cancel.clicked() {
                    Some(None)
                } else {
                    None
                };
            });
        });
        self.side.ask_buttons = buttons;
        if let Some(choice) = answer {
            self.side.ask = None;
            if let Some(mode) = choice {
                self.place_view(ask.item, ask.dest, ask.from, mode);
            }
        }
    }

    /// "Taller", "Lower" and "Equal heights" in the menu of the title of the `i`th view of the right sidebar (LAY-012): what
    /// dragging its border does, for the keyboard. Nothing when it is the only one.
    fn height_menu(&mut self, ui: &mut Ui, i: usize) {
        let n = self.side.layout.views.len() + usize::from(self.side.peek.is_some());
        if n < 2 {
            return;
        }
        ui.separator();
        for (label, by) in [(crate::i18n::tr("menu-view-taller"), VIEW_STEP), (crate::i18n::tr("menu-view-lower"), -VIEW_STEP)] {
            if ui.button(label).clicked() {
                self.step_view_height(i, by);
                ui.close();
            }
        }
        if ui.button(crate::i18n::tr("menu-view-equal")).clicked() {
            self.side.layout.views.iter_mut().for_each(|v| v.weight = EQUAL);
            self.side.peek_weight = EQUAL;
            self.layout_changed();
            ui.close();
        }
    }

    /// The `i`th view takes `by` points from the one below it, the last one from the one above it.
    fn step_view_height(&mut self, i: usize, by: f32) {
        let Some(full) = self.side.right_rect else { return };
        let mut weights: Vec<u32> = self.side.layout.views.iter().map(|v| v.weight).collect();
        if self.side.peek.is_some() {
            weights.push(if self.side.peek_weight == 0 { EQUAL } else { self.side.peek_weight });
        }
        let all: u32 = weights.iter().sum();
        // the border that moves is below the view `top`
        let (top, by) = if i + 1 < weights.len() { (i, by) } else { (i.saturating_sub(1), -by) };
        let Some(&[a, b]) = weights.get(top..top + 2) else { return };
        let height = full.height() * a as f32 / all as f32;
        let (wa, wb) = drag_border(a, b, all, full.height(), height + by);
        self.set_view_weight(top, wa);
        self.set_view_weight(top + 1, wb);
        self.layout_changed();
    }

    /// The `k`th place below the views is the panel of a ribbon shortcut.
    fn set_view_weight(&mut self, k: usize, weight: u32) {
        match self.side.layout.views.get_mut(k) {
            Some(v) => v.weight = weight,
            None => self.side.peek_weight = weight,
        }
    }

    /// The right sidebar: the views stacked, each with its menubar and its panel (LAY-003), and
    /// the panel of a ribbon shortcut below them (LAY-011).
    pub(crate) fn right_views(&mut self, ui: &mut Ui) {
        let full = ui.available_rect_before_wrap();
        self.side.right_rect = Some(full);
        let views = self.side.layout.views.len();
        let n = views + usize::from(self.side.peek.is_some());
        if n == 0 {
            self.side.focus_right = false;
            ui.label(muted("No panel is shown here. Drag a panel icon here, for example from the ribbon."));
            return;
        }
        let mut weights: Vec<u32> = self.side.layout.views.iter().map(|v| v.weight).collect();
        if self.side.peek.is_some() {
            weights.push(if self.side.peek_weight == 0 { EQUAL } else { self.side.peek_weight });
        }
        let all: u32 = weights.iter().sum();
        let mut tops = vec![full.min.y];
        for w in &weights {
            tops.push(tops.last().copied().unwrap_or(full.min.y) + full.height() * *w as f32 / all as f32);
        }
        for i in 0..n {
            let rect = Rect::from_min_max(Pos2::new(full.min.x, tops[i]), Pos2::new(full.max.x, tops[i + 1]));
            if i > 0 {
                ui.painter().line_segment([rect.left_top(), rect.right_top()], Stroke::new(1.0, theme::palette().border));
            }
            let top = if i > 0 { rect.min.y + 3.0 } else { rect.min.y };
            let bar = Rect::from_min_max(Pos2::new(rect.min.x, top), Pos2::new(rect.max.x, top + BAR_H));
            let body = Rect::from_min_max(Pos2::new(rect.min.x, bar.max.y + 2.0), rect.max);
            let mut bar_ui = ui.new_child(UiBuilder::new().max_rect(bar).layout(UiLayout::left_to_right(Align::Center)));
            bar_ui.spacing_mut().item_spacing.x = 2.0;
            let panel = if i < views {
                let (icons, active) = (self.side.layout.views[i].icons.clone(), self.side.layout.views[i].active);
                let mut drawn = vec![];
                for item in icons {
                    let resp = icon_button_sense(&mut bar_ui, item.icon(), ICON, item == active, item.tip(), Sense::click_and_drag());
                    drawn.push((item, resp.rect));
                    if item == active && std::mem::take(&mut self.side.focus_right) {
                        resp.request_focus();
                    }
                    if resp.drag_started() {
                        self.side.drag = Some(item);
                        self.side.drag_from = Side::Right;
                    } else if resp.clicked() {
                        self.side.layout.views[i].active = item;
                        self.layout_changed();
                    }
                    crate::clickable::menu_key::context_menu(&resp, false, |ui| {
                        self.icon_menu(ui, item, true);
                        self.height_menu(ui, i);
                    });
                }
                self.side.bars.push(Bar { view: i, rect: bar, icons: drawn });
                self.side.bodies.push((i + 1, body));
                active
            } else {
                // the shortcut's panel: its icon closes it again
                let p = self.side.peek.unwrap_or(RightPanel::Backlinks);
                let close = icon_button_sense(&mut bar_ui, Item::Panel(p).icon(), ICON, true, "Close this panel", Sense::click());
                if std::mem::take(&mut self.side.focus_right) {
                    close.request_focus();
                }
                crate::clickable::menu_key::context_menu(&close, false, |ui| self.height_menu(ui, i));
                if close.clicked() {
                    self.side.peek = None;
                }
                bar_ui.label(muted(Item::Panel(p).tip()));
                self.side.bodies.push((n, body));
                Item::Panel(p)
            };
            // an id of its own per place and panel (a panel does not inherit the offset of the one before it): the scroll areas of the panels would share one otherwise,
            // and the wheel would scroll none of them
            let mut body_ui = ui.new_child(UiBuilder::new().id_salt(("right-view-body", i, panel.id())).max_rect(body));
            body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
            match panel {
                Item::Panel(p) => self.right_panel_body(&mut body_ui, p),
                view => self.movable_view_body(&mut body_ui, view),
            }
        }
        // the views are laid out by hand: claim the whole width, or the panel takes the width of
        // nothing when the drag ends and snaps back
        ui.allocate_rect(full, Sense::hover());
        // the grips between the views come last, so that they win where a panel reaches the border
        for i in 1..n {
            let grip = Rect::from_min_max(Pos2::new(full.min.x, tops[i] - 1.0), Pos2::new(full.max.x, tops[i] + 3.0));
            self.side.borders.push((i, grip));
            let resp = ui.interact(grip, ui.scope_id().with(("view-border", i)), Sense::drag()).on_hover_cursor(egui::CursorIcon::ResizeVertical);
            if resp.dragged() {
                let (wa, wb) = drag_border(weights[i - 1], weights[i], all, full.height(), tops[i] - tops[i - 1] + resp.drag_delta().y);
                for (k, w) in [(i - 1, wa), (i, wb)] {
                    self.set_view_weight(k, w);
                }
            }
            if resp.drag_stopped() {
                self.layout_changed();
            }
        }
    }

    /// The layout changed: keep it in the settings.
    pub(crate) fn layout_changed(&mut self) {
        self.side.layout.store(&mut self.cfg);
        self.save_config();
    }

    /// While an icon is dragged: the marker, the zone and the dragged icon, Esc, and the drop.
    /// Runs after everything is drawn, so the places are known (LAY-001, LAY-005, LAY-009,
    /// LAY-010).
    pub(crate) fn side_drag_tick(&mut self, ui: &mut Ui) {
        let Some(item) = self.side.drag else { return };
        let ctx = ui.ctx().clone();
        let (released, down, esc) = ctx.input_mut(|i| (i.pointer.any_released(), i.pointer.any_down(), i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)));
        if esc || (!released && !down) {
            self.side.drag = None;
            self.side.cue = Cue::None;
            return;
        }
        let pos = ctx.pointer_latest_pos();
        self.side.cue = pos.map(|p| self.side.cue_at(item, p)).unwrap_or_default();
        if released {
            self.side.drag = None;
            let dest = match self.side.cue {
                // (`at` counts the drawn icons; the layout also holds those of add-ons that are not in use, EXT-417)
                Cue::Ribbon { at, .. } => Some(Dest::Ribbon(self.side.layout.ribbon.iter().enumerate().filter(|(_, i)| self.side.shows(**i)).nth(at).map_or(self.side.layout.ribbon.len(), |(k, _)| k))),
                Cue::Bar { view, at, .. } => Some(Dest::Bar { view, at }),
                Cue::Zone { at, .. } => Some(Dest::NewView { at }),
                Cue::Refused | Cue::None => None,
            };
            self.side.cue = Cue::None;
            if let Some(d) = dest {
                let from = self.side.drag_from;
                // a view on its way to the other side: ask, unless it is there already (LAY-021)
                let there = if d.side() == Side::Right { self.side.layout.on_right(item) } else { self.side.layout.on_left(item) };
                if item.is_movable() && from != d.side() && !there {
                    self.side.ask = Some(Ask { item, dest: d, from, at: pos.unwrap_or_default() });
                } else {
                    self.place_view(item, d, from, Mode::Move);
                }
            }
            return;
        }
        let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("side-drag")));
        match self.side.cue {
            Cue::Ribbon { line, .. } | Cue::Bar { line, .. } => {
                painter.line_segment(line, Stroke::new(2.0, theme::palette().accent));
            }
            Cue::Zone { rect, .. } => {
                painter.rect_filled(rect, CornerRadius::same(6), theme::palette().accent.gamma_multiply(0.22));
                painter.rect_stroke(rect.shrink(2.0), CornerRadius::same(6), Stroke::new(2.0, theme::palette().accent), StrokeKind::Inside);
                let galley = painter.layout("Drop to open this icon in a new view".into(), theme::body_font(), theme::palette().text_strong, rect.width() - 24.0);
                painter.galley(rect.center() - galley.size() / 2.0, galley, theme::palette().text_strong);
            }
            Cue::Refused | Cue::None => {}
        }
        if let Some(p) = pos {
            let refused = self.side.cue == Cue::Refused;
            let r = Rect::from_center_size(p + Vec2::new(16.0, 16.0), Vec2::splat(26.0));
            painter.rect_filled(r, CornerRadius::same(5), theme::palette().bg_active);
            paint_icon(&painter, r.shrink(5.0), self.side.icon_of(item), if refused { theme::palette().link_missing } else { theme::palette().accent });
            if refused {
                painter.circle_stroke(r.center(), 13.0, Stroke::new(2.0, theme::palette().link_missing));
                painter.line_segment([r.center() + Vec2::new(-9.0, 9.0), r.center() + Vec2::new(9.0, -9.0)], Stroke::new(2.0, theme::palette().link_missing));
            }
            ctx.set_cursor_icon(if refused { egui::CursorIcon::NoDrop } else { egui::CursorIcon::Grabbing });
        }
    }
}
