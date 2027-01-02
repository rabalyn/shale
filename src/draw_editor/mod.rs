//! The drawing editor (DRAW-029): tools, toolbar, style panel, keys, mouse gestures, selection, the text box and the undo, zoom
//! and arrange bars. It names no file format: it reaches the open file only through [`Document`], in two ways. It *asks* what is on
//! screen (what is hit, where the boxes and line ends are, what the style panel shows, which tools the file takes), and it
//! *requests* changes in its own words (begin a step, move, resize, draw a new item, change a style, delete). A document may do a
//! request at once in its own model, or send it to whoever knows the file and show what comes back; the editor does not wait for an
//! answer and holds no item of the document, only ids. `guard_tests.rs` checks that no format is named here.

use crate::diagram_canvas::points::{LinePoints, PointEdit};
use crate::diagram_canvas::{Camera, Keep, UiRects, View};
use crate::i18n::tr;
use crate::shapes::board::Handle;
use crate::shapes::board_file::{BoardFile, Measure};
use crate::shapes::HueGroup;
use crate::vault::Vault;
use eframe::egui::{self, Pos2, Rect, Ui, Vec2};

mod bars;
mod clip;
pub mod commands;
mod connect;
pub mod credits;
mod highlight;
mod keys;
pub mod library;
mod menu;
mod nudge;
mod overlay;
mod panel;
mod pick_list;
mod place;
mod pointer;
mod points;
mod ring;
mod straighten;
mod text;
mod tool;
mod view;

#[cfg(test)]
mod guard_tests;

pub use self::ring::RingItem;
pub use bars::{legend, zoom_bar};
#[cfg(test)]
pub(crate) use clip::test_board;
pub use clip::Copied;
#[cfg(test)]
pub use connect::Work;
pub use connect::{CableEnd, Plain, Start};
pub use highlight::{Highlight, Outline};
#[cfg(test)]
pub use library::cost;
pub use library::ShapePanel;
#[cfg(test)]
pub use library::LOOKED;
pub use menu::shown_only;
pub use nudge::end as end_keys_gesture;
pub use panel::{Change, PanelState, Style};
#[cfg(test)]
pub use panel::{BG_COLORS, STROKE_COLORS};
pub use pointer::Drag;
#[cfg(test)]
pub(crate) use pointer::Moving;
pub use tool::Tool;
pub use view::show;

/// The ways lines can be shown in colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineColouring {
    /// every line in its own colour of the file
    Off,
    /// each line a colour that tells it from those around it
    Own,
    /// one hue for each kind
    ByKind,
}

/// The name of a hue, in the legend and in the settings.
pub fn group_name(group: HueGroup) -> String {
    match group {
        HueGroup::Picture => tr("drawing-cables-picture"),
        HueGroup::Extension => tr("drawing-cables-extension"),
        HueGroup::Network => tr("drawing-cables-network"),
        HueGroup::Fibre => tr("drawing-cables-fibre"),
        HueGroup::Audio => tr("drawing-cables-audio"),
        HueGroup::Control => tr("drawing-cables-control"),
        HueGroup::Usb => tr("drawing-cables-usb"),
        HueGroup::Power => tr("drawing-cables-power"),
        HueGroup::Other => tr("drawing-cables-other"),
    }
}

/// Where a connection end would attach: the item, the anchor as a ratio of its box, and the point.
pub type Snap = (String, [f32; 2], Pos2);

/// The sizes of the floating bars, by which they are placed.
#[derive(Clone, Copy, Default)]
pub struct BarSizes {
    pub tools: eframe::egui::Vec2,
    pub zoom: eframe::egui::Vec2,
    pub arrange: eframe::egui::Vec2,
    pub legend: eframe::egui::Vec2,
}

/// The state of the editor that is not part of the file: the view, the tool, the selection and what is being done with the pointer
/// and the keyboard.
pub struct Editor {
    pub camera: Camera,
    pub tool: Tool,
    pub tool_locked: bool,
    /// a document just made takes the tool keys without the pointer over its canvas, until the next mouse press (DRAW-036)
    pub take_keys: bool,
    /// drawn where the keys are not this canvas's: no key changes the drawing from here (DRAW-036)
    pub keys_elsewhere: bool,
    /// the ids of the selected items
    pub selection: Vec<String>,
    /// the point of the selected line that the keys work on, by the line's id (DRAW-066)
    pub picked_point: Option<(String, usize)>,
    /// where the keys are on the canvas (DRAW-069)
    pub(crate) ring: ring::Ring,
    /// the move or resize of a held key, while it is held (DRAW-070)
    nudge: Option<nudge::Nudge>,
    /// what the next new item looks like
    pub style: Style,
    pub drag: Drag,
    /// the item whose text is being typed, and the text so far
    pub editing_text: Option<String>,
    pub text_buf: String,
    /// where to put the text cursor on the next frame
    pub text_cursor: Option<usize>,
    pub marquee: Option<Rect>,
    /// what the last arrangement did, shown above its bar
    pub layout_msg: Option<String>,
    /// the sizes the floating bars had when they were last drawn (DRAW-048)
    pub bar_sizes: BarSizes,
    /// the anchor a dragged connection end is snapped to
    pub snap_hint: Option<(String, Pos2)>,
    /// where the style panel was drawn in the last frame
    pub props_rect: Option<Rect>,
    /// the keyboard in the style panel (DRAW-073)
    panel_keys: panel::Keyboard,
    /// where the controls were drawn in the last frame (used by the UI tests)
    pub ui_rects: UiRects,
    /// the highlight of the selection as last worked out (DRAW-049)
    highlight: highlight::Cache,
    /// the right-click menu, while it is open (DRAW-040)
    menu: Option<menu::Open>,
    /// the lists of "Connect…", while they are open (DRAW-071)
    connect: Option<Box<connect::Open>>,
    /// copy, cut or paste as asked for in this frame, with the point of the drawing the menu was opened at (DRAW-043)
    clip: Option<(clip::Ask, Option<Pos2>)>,
    /// "Open link" was chosen, with the point of the drawing the menu was opened at (DRAW-015)
    follow: Option<Option<Pos2>>,
    /// who the strip below the canvas names (SHAPE-111)
    pub credits: credits::Credits,
    /// a sentence for the person, told at the end of the frame
    pub said: Option<String>,
    /// what the shape panel and the editor ask of each other
    pub shapes: library::Requests,
    /// where the canvas was drawn in the last frame
    pub canvas: Rect,
    /// `[[`, `[[p ` and `[!` helpers while a text is edited
    pub assist: crate::link_assist::LinkAssist,
}

impl Editor {
    /// Whether a held key is moving or resizing the selection, as a drag does (DRAW-070).
    pub fn nudging(&self) -> bool {
        self.nudge.as_ref().is_some_and(nudge::Nudge::changes)
    }

    /// `id` names the text box's helpers.
    pub fn new(id: egui::Id) -> Editor {
        Editor {
            camera: Camera::default(),
            tool: Tool::Select,
            tool_locked: false,
            take_keys: false,
            keys_elsewhere: false,
            selection: vec![],
            picked_point: None,
            ring: ring::Ring::default(),
            nudge: None,
            style: Style::default(),
            drag: Drag::None,
            editing_text: None,
            text_buf: String::new(),
            text_cursor: None,
            marquee: None,
            shapes: library::Requests::default(),
            canvas: Rect::NOTHING,
            layout_msg: None,
            bar_sizes: BarSizes::default(),
            snap_hint: None,
            props_rect: None,
            panel_keys: panel::Keyboard::default(),
            ui_rects: UiRects::default(),
            highlight: highlight::Cache::default(),
            menu: None,
            connect: None,
            clip: None,
            follow: None,
            credits: credits::Credits::default(),
            said: None,
            assist: crate::link_assist::LinkAssist::new(id),
        }
    }
}

/// What the typed text of an item looks like while it is typed.
pub struct TextBox {
    pub font: egui::FontFamily,
    /// in points of the drawing
    pub size: f64,
    pub color: String,
    /// for the label of an item: the item's box and where the label is centred
    pub container: Option<(Rect, Pos2)>,
    /// else the top left of the text
    pub at: Pos2,
}

/// An open file as the editor sees it. Points and boxes are in the coordinates of the drawing.
pub trait Document: BoardFile {
    /// What the view asks of the window.
    type Action;

    fn editor(&self) -> &Editor;
    fn editor_mut(&mut self) -> &mut Editor;

    // ---- the frame

    /// The box around everything in the file; `None` for an empty one.
    fn content_bounds(&self) -> Option<Rect>;
    /// Lays out and paints the items; whether the pointer is on something that opens on a click.
    fn paint(&mut self, ui: &mut Ui, view: &View, dark: bool, resp: &egui::Response, painter: &egui::Painter, vault: &Vault) -> bool;
    /// What a click at the screen point `at` follows (a link), if anything.
    fn follow(&mut self, ui: &Ui, view: &View, at: Pos2, tol: f32) -> Option<Self::Action>;
    /// What following the link of the item at the point of the drawing `at` asks for, with no point the link of the one selected
    /// item; none without a link (DRAW-015).
    fn link_action(&self, at: Option<Pos2>) -> Option<Self::Action>;
    /// What the helpers of the text box ask of the window.
    fn box_action(action: crate::editor::EditorAction) -> Self::Action;

    // ---- what is on screen

    fn hit(&self, at: Pos2, tol: f32) -> Option<String>;
    /// How lines are shown (DRAW-051, DRAW-056), a way of looking only.
    fn line_colouring(&self) -> LineColouring;
    fn set_line_colouring(&mut self, to: LineColouring);
    /// Turns the last way of colouring on or off.
    fn toggle_coloured_lines(&mut self);
    /// The colours in use that have a meaning, with their words; drawn as a legend on the canvas.
    fn line_legend(&self, dark: bool) -> Vec<(egui::Color32, String)>;
    /// Whether boxes are tinted by their place in the signal way (DRAW-057), a way of looking only.
    fn signal_tints(&self) -> bool;
    fn toggle_signal_tints(&mut self);
    /// What stands out for the selection (DRAW-049, DRAW-050).
    fn highlight(&self) -> Highlight;
    /// The edges of the items `ids` as they are now, as plain geometry; asked in every picture of a drag.
    fn outlines(&self, ids: &[String]) -> std::collections::HashMap<String, Outline>;
    /// Paints these items once more, above the highlight (DRAW-050).
    fn paint_over(&self, ids: &[String], painter: &egui::Painter, view: &View, dark: bool);
    /// The box of each selected item.
    fn selected_boxes(&self) -> Vec<Rect>;
    /// The box around the selection.
    fn selection_bounds(&self) -> Option<Rect>;
    /// The box of the group that is gone into while something inside it is selected (DRAW-042).
    fn entered_bounds(&self) -> Option<Rect>;
    /// Whether `id` is a line between two ends (it has end handles and attaches to items).
    fn is_line(&self, id: &str) -> bool;
    /// The two ends of the line `id` and whether each is attached; `None` for anything else.
    fn line_ends(&self, id: &str) -> Option<[(Pos2, bool); 2]>;
    /// Whether `id` is a freehand scribble.
    fn is_scribble(&self, id: &str) -> bool;
    fn snap(&self, at: Pos2, skip: Option<&str>) -> Option<Snap>;
    /// The item the one end of the line `id` is attached to.
    fn attached_to(&self, id: &str, start: bool) -> Option<String>;
    /// The point of the line `id` next to its one end.
    fn end_neighbour(&self, id: &str, start: bool) -> Option<Pos2>;
    /// Where lines can attach to `id`.
    fn anchors(&self, id: &str) -> Vec<Pos2>;
    /// The items that lie inside `area`, grown to what goes together.
    fn items_within(&mut self, area: Rect) -> Vec<String>;

    // ---- the points of a line (DRAW-066)

    /// The points of the line `id`; `None` when they cannot be edited.
    fn line_points(&self, id: &str) -> Option<LinePoints>;
    /// Change one point of the line `id` within a step; false when nothing was changed.
    fn edit_point(&mut self, id: &str, edit: PointEdit) -> bool;
    /// The step that changed points of `id` ends; one that left the line as it was is none.
    fn finish_points(&mut self, id: &str);
    /// Why "Remove bends" does nothing for the selection; `None`: it can be done.
    fn why_no_bends(&self) -> Option<String>;
    /// Take the inner points from the selected lines that are attached to a shape, as one step.
    fn remove_bends(&mut self);

    // ---- history

    /// What follows is one undo step.
    fn begin_step(&mut self);
    /// The eraser goes down: its undo step is taken only when it takes something away.
    fn begin_erase(&mut self);
    fn undo(&mut self);
    fn redo(&mut self);
    /// Whether there is something to undo and to redo; `None` when the file is only shown.
    fn history(&self) -> Option<(bool, bool)>;

    // ---- selection

    /// A click or the start of a drag on `id`; `toggle` adds it or takes it away.
    fn pick(&mut self, id: &str, toggle: bool);
    fn clear_selection(&mut self);
    fn select_all(&mut self);
    /// Go one level into the group of `id`; false when there is none.
    fn enter_group(&mut self, id: &str) -> bool;
    /// Go one level into the group of `id` when that group alone is selected and a click may go into it; false otherwise (DRAW-042).
    fn enter_selected_group(&mut self, id: &str) -> bool;
    /// Whether taking `id` alone would change what is selected.
    fn select_only_changes(&self, id: &str) -> bool;
    /// Remember what is selected and gone into, before a click that may be the first of a double-click.
    fn keep_selection(&mut self);
    /// Put back what the last [`Document::keep_selection`] remembered, once.
    fn restore_selection(&mut self);

    // ---- connecting by keyboard (DRAW-071)

    /// What a connection can start at among the items `ids`; the error says why nothing.
    fn connect_start(&self, ids: &[String]) -> Result<Start, String>;
    /// The shapes a line can go to that are neither a device nor a part of one.
    fn connect_shapes(&self) -> Vec<Plain>;
    /// What each end of the line `id` is on, its start first.
    fn connect_ends(&self, id: &str) -> [CableEnd; 2];
    /// Where an end on `target` sits, seen from `toward`; none when it takes none or is gone.
    fn connect_point(&self, target: &Handle, toward: Pos2) -> Option<Snap>;

    // ---- the keyboard ring (DRAW-069)

    /// What the ring can stand on, at the level one has gone into: each item alone, or a group of them that counts as one.
    fn ring_items(&self) -> Vec<RingItem>;
    /// What a person would call the item.
    fn ring_name(&self, item: &RingItem) -> String;
    /// Select nothing, but stay in the group that is gone into.
    fn deselect(&mut self);
    /// Whether a group is gone into.
    fn is_inside(&self) -> bool;
    /// Go one level out of the group that is gone into, and select it.
    fn leave_group(&mut self);

    // ---- gestures

    /// Keep the items `ids` as they are now, for `resize` and `scale`; false when there is none.
    fn hold(&mut self, ids: &[String]) -> bool;
    /// Let go of the attachments of the selected lines to items that are not selected.
    fn detach_unselected(&mut self);
    /// The cables with one end on something of `ids` that a move takes along and the other not, by their id (DRAW-059). A cable
    /// that has right angles of its own is none.
    fn cables_out(&self, ids: &[String]) -> Vec<(String, crate::diagram_canvas::Cable)>;
    /// The boxes of the shapes that a move of `ids` takes along, and of all other shapes. Cables and their texts are none.
    fn shape_boxes(&self, ids: &[String]) -> (Vec<Rect>, Vec<Rect>);
    /// The shape the cable `id` is attached to at its arrow end, else at its start; why it cannot be put straight.
    fn cable_shape(&self, id: &str) -> Result<String, String>;
    /// Whether the line has right angles of its own, which no lock changes.
    fn has_right_angles(&self, id: &str) -> bool;
    /// A new item of the tool at `at`, still without a size; its id.
    fn begin_item(&mut self, tool: Tool, at: Pos2) -> String;
    fn draw_line(&mut self, id: &str, start: Pos2, end: Pos2);
    /// Add `to` to the scribble that began at `start`, if it is `min_step` away from its last point.
    fn draw_scribble(&mut self, id: &str, start: Pos2, to: Pos2, min_step: f64);
    fn draw_box(&mut self, id: &str, area: Rect);
    /// The end of a new item: attach it, give a too small one (below `min`) its default size.
    fn finish_item(&mut self, id: &str, start: Option<(String, [f32; 2])>, end: Option<(String, [f32; 2])>, min: f32);
    /// Move one end of a line, not attached.
    fn move_end(&mut self, id: &str, start: bool, to: Pos2);
    /// The end was let go: attach it to `target` or leave it free.
    fn attach_end(&mut self, id: &str, start: bool, target: Option<(String, [f32; 2])>);
    /// Move the selection.
    fn move_by(&mut self, by: Vec2);
    /// Whether the held items keep their proportions, and how small they get (DRAW-054).
    fn resize_rule(&self) -> Keep;
    /// Resize the one held item: the corner opposite `anchor` follows `to`.
    fn resize(&mut self, id: &str, anchor: Pos2, to: Pos2);
    /// Scale the held items by `kx`, `ky` from `anchor`.
    fn scale(&mut self, anchor: Pos2, kx: f32, ky: f32);
    /// The end of a move or resize of the selection.
    fn finish_change(&mut self);
    fn erase(&mut self, at: Pos2, tol: f32);
    /// A plain click with a shape tool: an item of the default size.
    fn drop_item(&mut self, tool: Tool, at: Pos2);
    /// The box that a click of the tool at `at` gives its item (DRAW-072).
    fn drop_area(&self, tool: Tool, at: Pos2) -> Rect;

    // ---- text

    /// A click with the text tool: edit the text at `at` or start one.
    fn type_at(&mut self, at: Pos2, tol: f32);
    /// A double-click: edit the text or the label of what is at `at`, or start a text.
    fn open_at(&mut self, at: Pos2, tol: f32);
    fn can_label(&self, id: &str) -> bool;
    fn edit_label(&mut self, id: &str);
    /// What Enter or "Edit text" types into, if anything: the selected text or thing that takes a label, or a text at `at` (where the
    /// menu was opened) of what is selected as one.
    fn text_to_edit(&self, at: Option<Pos2>) -> Option<String>;
    fn edit_text(&mut self, id: &str);
    /// The item whose text is being typed, if it still is there.
    fn live_text(&mut self) -> Option<String>;
    fn text_box(&self, id: &str) -> Option<TextBox>;
    /// The text box may have changed in this frame.
    fn typed(&mut self, ctx: &egui::Context);
    fn commit_text(&mut self, ui: &Ui);

    // ---- the style panel and its actions

    /// What the panel shows for the selection, or for the current tool, and which of its parts the file stores for that item.
    fn panel(&self) -> PanelState;
    fn apply(&mut self, changes: Vec<Change>);
    fn reorder_selection(&mut self, to_front: bool);
    fn duplicate_selection(&mut self);
    fn delete_selection(&mut self);
    /// The selection as the clipboard takes it; nothing changes. The error is a sentence.
    fn copy(&self, vault: &Vault) -> Result<Copied, String>;
    /// Put what `text` says into the file with its middle at `at`, as one step, and select it; `kept` is what was remembered beside
    /// this very text. Both what was left out and the error are sentences; with an error nothing changed.
    fn paste(&mut self, text: &str, kept: &[(String, String)], at: Pos2) -> Result<Option<String>, String>;
    /// Why Group (`make`) or Ungroup is off, when what is selected holds together by itself (DRAW-055).
    fn fixed_reason(&self, make: bool) -> Option<String>;
    /// Whether Group would make a new group of the selection.
    fn can_group(&self) -> bool;
    /// Whether Ungroup has a group to take away.
    fn can_ungroup(&self) -> bool;
    fn group_selection(&mut self);
    fn ungroup_selection(&mut self);

    // ---- arrangement

    fn auto_arrange(&mut self);
    fn spread(&mut self, factor: f32);
    /// Whether arranging takes the selection only.
    fn arranges_selection(&self) -> bool;

    /// What the devices of the file say about where they come from (SHAPE-111).
    fn maker_marks(&self) -> Vec<crate::shapes::makers::Mark>;

    // ----- shapes of a library (SHAPE-018); what the file holds of them and takes is its [`BoardFile`]
    /// How wide a text of this file is drawn, for [`BoardFile::apply_step`].
    fn measure(&self, ctx: &egui::Context) -> Box<Measure<'static>>;
    /// The devices of the selected items (a selected part counts as its device); none when nothing is selected.
    fn selected_devices(&self) -> Option<Vec<crate::shapes::board::Handle>>;
    /// The boxes of the devices on the board, with the dots of their ports.
    fn device_boxes(&self) -> Vec<Rect>;
    /// The size the device of this shape takes when it is put, measured as it is drawn, with the dots of its ports.
    fn shape_size(&self, ctx: &egui::Context, shape: &crate::shapes::Shape, article: Option<&str>) -> Vec2;
}
