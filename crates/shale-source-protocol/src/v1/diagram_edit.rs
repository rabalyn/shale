//! The editing of a diagram (EXT-349, EXT-350, EXT-477): `diagram/edit` changes the diagram of a session, `diagram/save` writes the file it now is
//! into the session's output folder. The helper writes no vault file: the host checks what came back and writes it itself (EXT-355, EXT-356).
//!
//! The ops are all or nothing and name the revision they are based on. The answer holds the ops that undo them (an opaque [`EditOp::Restore`]).
//! Every value is checked before the helper looks at it, and an op Shale does not know is refused.

use super::display_list::{check_chars, MAX_DISPLAY_ITEMS, MAX_TEXT_CHARS};
use super::engine::check_entry;
use crate::validate::{check_id, check_len, fail, Validate, ValidationError};
use serde::{Deserialize, Serialize};

/// `diagram/edit` (host to helper).
pub const DIAGRAM_EDIT: &str = "diagram/edit";
/// `diagram/save` (host to helper).
pub const DIAGRAM_SAVE: &str = "diagram/save";
/// The most ops of one call (EXT-360), and the most cells one op names.
pub const MAX_EDIT_OPS: usize = 1000;
/// The largest size of a coordinate an op may carry.
pub const MAX_EDIT_COORD: f64 = 1.0e7;
/// The most pieces of text a restore may carry, and their total length: an edit whose way back is larger is refused (it would not fit a message).
pub const MAX_SPLICES: usize = 8000;
/// The most bytes of the pieces of a restore (EXT-343: no message is over 1 MiB, and JSON escapes make it larger).
pub const MAX_SPLICE_BYTES: usize = 384 << 10;

/// The shapes `insert` knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NewShape {
    Rectangle,
    Rounded,
    Ellipse,
    Rhombus,
    Text,
}

/// The style keys `set_style` may change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StyleKey {
    Fill,
    Stroke,
    StrokeWidth,
    Dashed,
    FontColor,
    FontSize,
}

/// One piece of a page's text that an edit replaced: at `at` stands `now`, and before the edit stood `was`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Splice {
    pub at: usize,
    pub now: String,
    pub was: String,
}

/// One op of `diagram/edit`. Ids are the ids of the items of the display list; distances are in page units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum EditOp {
    Move {
        ids: Vec<String>,
        dx: f64,
        dy: f64,
    },
    /// The left and top edge move by `dx`, `dy`; the width and height grow by `dw`, `dh`.
    Resize {
        id: String,
        dx: f64,
        dy: f64,
        dw: f64,
        dh: f64,
    },
    SetText {
        id: String,
        text: String,
    },
    /// `value` is `#rrggbb` or `none` for a colour, a number for the others; none removes the key.
    SetStyle {
        ids: Vec<String>,
        key: StyleKey,
        value: Option<String>,
    },
    /// A new plain shape with the id the host gives.
    Insert {
        id: String,
        shape: NewShape,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        text: String,
        /// The layer the shape goes to (EXT-511); none: the first one that is visible and not locked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
    },
    /// A new connector between two items, with the id the host gives.
    Connect {
        id: String,
        source: String,
        target: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
    },
    Delete {
        ids: Vec<String>,
    },
    /// Puts a page back as it was; only what an answer of `diagram/edit` held.
    Restore {
        splices: Vec<Splice>,
    },
}

fn coord(field: &str, v: f64) -> Result<(), ValidationError> {
    if v.is_finite() && v.abs() <= MAX_EDIT_COORD {
        Ok(())
    } else {
        Err(fail(field, "is not a usable number"))
    }
}

fn ids(list: &[String]) -> Result<(), ValidationError> {
    if list.is_empty() {
        return Err(fail("edit.ids", "is empty"));
    }
    check_len("edit.ids", list.len(), MAX_EDIT_OPS)?;
    list.iter().try_for_each(|i| check_id("edit.ids", i))
}

fn style_value(key: StyleKey, value: &str) -> bool {
    match key {
        StyleKey::Fill | StyleKey::Stroke | StyleKey::FontColor => value == "none" || (value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit())),
        StyleKey::StrokeWidth | StyleKey::FontSize => value.len() <= 6 && value.parse::<f64>().is_ok_and(|v| (0.0..=1000.0).contains(&v)),
        StyleKey::Dashed => value == "0" || value == "1",
    }
}

impl Validate for EditOp {
    fn validate(&self) -> Result<(), ValidationError> {
        match self {
            EditOp::Move { ids: list, dx, dy } => ids(list).and(coord("edit.dx", *dx)).and(coord("edit.dy", *dy)),
            EditOp::Resize { id, dx, dy, dw, dh } => {
                check_id("edit.id", id)?;
                [dx, dy, dw, dh].into_iter().try_for_each(|v| coord("edit.resize", *v))
            }
            EditOp::SetText { id, text } => check_id("edit.id", id).and(check_chars("edit.text", text, MAX_TEXT_CHARS, true)),
            EditOp::SetStyle { ids: list, key, value } => {
                ids(list)?;
                match value {
                    Some(v) if !style_value(*key, v) => Err(fail("edit.value", "is not a value of this style")),
                    _ => Ok(()),
                }
            }
            EditOp::Insert { id, x, y, width, height, text, layer, .. } => {
                check_id("edit.id", id)?;
                layer.iter().try_for_each(|l| check_id("edit.layer", l))?;
                [x, y, width, height].into_iter().try_for_each(|v| coord("edit.insert", *v))?;
                if *width <= 0.0 || *height <= 0.0 {
                    return Err(fail("edit.insert", "has no size"));
                }
                check_chars("edit.text", text, MAX_TEXT_CHARS, true)
            }
            EditOp::Connect { id, source, target, layer } => [id, source, target].into_iter().chain(layer.iter()).try_for_each(|i| check_id("edit.id", i)),
            EditOp::Delete { ids: list } => ids(list),
            EditOp::Restore { splices } => {
                check_len("edit.splices", splices.len(), MAX_SPLICES)?;
                let bytes: usize = splices.iter().map(|s| s.now.len() + s.was.len()).sum();
                check_len("edit.splices", bytes, MAX_SPLICE_BYTES)
            }
        }
    }
}

/// The params of `diagram/edit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagramEdit {
    pub session: String,
    /// The revision the ops are based on; another one is refused.
    pub revision: u64,
    pub page: String,
    pub ops: Vec<EditOp>,
}

impl Validate for DiagramEdit {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("diagram.session", &self.session)?;
        check_id("diagram.page", &self.page)?;
        if self.ops.is_empty() {
            return Err(fail("edit.ops", "is empty"));
        }
        check_len("edit.ops", self.ops.len(), MAX_EDIT_OPS)?;
        self.ops.iter().try_for_each(Validate::validate)
    }
}

/// The answer of `diagram/edit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagramEdited {
    pub revision: u64,
    /// The ids of the items the ops removed.
    #[serde(default)]
    pub removed: Vec<String>,
    /// The ops that undo these, in the order to apply them.
    pub inverse: Vec<EditOp>,
}

impl Validate for DiagramEdited {
    fn validate(&self) -> Result<(), ValidationError> {
        check_len("edited.removed", self.removed.len(), MAX_DISPLAY_ITEMS)?;
        self.removed.iter().try_for_each(|i| check_id("edited.removed", i))?;
        check_len("edited.inverse", self.inverse.len(), MAX_EDIT_OPS)?;
        self.inverse.iter().try_for_each(Validate::validate)
    }
}

/// The answer of `diagram/save`: the file the diagram now is, in the session's output folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagramSaved {
    pub revision: u64,
    pub file: String,
    pub bytes: u64,
}

impl Validate for DiagramSaved {
    fn validate(&self) -> Result<(), ValidationError> {
        check_entry("saved.file", &self.file)
    }
}

/// The params of `diagram/save` (EXT-350): the helper reads no clock; `now` is the host's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagramSave {
    pub session: String,
    pub revision: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<String>,
}

impl Validate for DiagramSave {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("diagram.session", &self.session)?;
        self.now.as_deref().map_or(Ok(()), |n| check_chars("save.now", n, 40, false))
    }
}
