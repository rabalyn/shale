//! The badges that show the Alt key of a button while Alt is held (KEY-016): a small label with the
//! key's text (`B`, `1`, `,`, `←`) at the corner of each shown, enabled button whose action has a
//! single-chord Alt key, following a rebound key (Alt+Shift+Y shows `⇧Y`), in every view: the note
//! view, the tab bar, the ribbon, mail and the chat box.

use crate::keys::{defs, Action, Keymap, SHIFT_MARK};
use crate::theme;
use eframe::egui::{Align2, Color32, Context, CornerRadius, FontFamily, Id, LayerId, Order, Pos2, Rect, Stroke, StrokeKind, Ui, Vec2};
use std::collections::HashMap;

/// The size of a badge at the default font: a mark (`theme::mark_font`).
#[cfg(test)]
pub const FONT_SIZE: f32 = 11.5;

/// The kind of button a badge sits on, which says where it goes ([`place`]).
#[derive(Clone, Copy, Debug)]
pub enum Face {
    /// A drawn icon or sign: the badge is at its bottom right corner.
    Picture,
    /// A button with a word, `pad` points from the end of the word to the button's right edge: the badge
    /// starts where the word ends and stays short of what comes after the button.
    Text { pad: f32 },
}

/// How far a badge reaches over the edge of a button when nothing limits it.
const OVER: f32 = 2.0;

/// Where a badge of `size` goes on the button `rect` (KEY-016). On a word it reaches to the right and
/// below at most the `gap` between elements less 1 and never over `clip`; one too wide for that moves
/// back over the word rather than over what follows.
pub fn place(rect: Rect, size: Vec2, face: Face, gap: Vec2, clip: Rect) -> Rect {
    let min = match face {
        Face::Picture => Pos2::new(rect.right() + OVER - size.x, rect.bottom() + OVER - size.y),
        Face::Text { pad } => {
            let right = (rect.right() + (gap.x - 1.0).max(0.0)).min(clip.right());
            let bottom = (rect.bottom() + (gap.y - 1.0).clamp(0.0, OVER)).min(clip.bottom());
            Pos2::new((rect.right() - pad).min(right - size.x), bottom - size.y)
        }
    };
    Rect::from_min_size(min, size)
}

/// The badge texts of one frame: empty unless Alt is held without Ctrl (so AltGr, which Windows
/// reports as Ctrl+Alt, shows none).
#[derive(Debug, Default)]
pub struct Badges(HashMap<Action, String>);

impl Badges {
    pub fn of_frame(keys: &Keymap, ui: &Ui) -> Badges {
        Badges::of_ctx(keys, ui.ctx())
    }

    /// [`Badges::of_frame`] for state that is set before its view has a `Ui`.
    pub fn of_ctx(keys: &Keymap, ctx: &Context) -> Badges {
        let m = ctx.input(|i| i.modifiers);
        if !m.alt || m.ctrl || m.command {
            return Badges::default();
        }
        Badges(defs().filter_map(|d| keys.alt_badge(d.action).map(|t| (d.action, t))).collect())
    }

    /// Draw the badge of `a` at the bottom right corner of the picture button `rect`, when it has one.
    pub fn paint(&self, ui: &Ui, rect: Rect, a: Action) {
        self.paint_on(ui, rect, Face::Picture, a);
    }

    /// [`Badges::paint`] for an `egui::Button` with a word, whose padding is the space after the word.
    pub fn paint_text(&self, ui: &Ui, rect: Rect, a: Action) {
        self.paint_on(ui, rect, Face::Text { pad: ui.spacing().button_padding.x }, a);
    }

    /// Draw the badge of `a` on the button `rect` of this kind, when it has one.
    pub fn paint_on(&self, ui: &Ui, rect: Rect, face: Face, a: Action) {
        let Some(text) = self.0.get(&a) else { return };
        // on top of the neighbouring buttons and of what clips the bar
        let painter = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, Id::unique("key-badges")));
        // the sign of Shift is in the monospace font only
        let mut font = crate::theme::mark_font();
        if text.contains(SHIFT_MARK) {
            font.family = FontFamily::Monospace;
        }
        let galley = painter.layout_no_wrap(text.clone(), font, theme::palette().text_strong);
        let size = galley.size() + Vec2::new(6.0, 2.0);
        let badge = place(rect, size, face, ui.spacing().item_spacing, ui.clip_rect());
        painter.rect(badge, CornerRadius::same(3), theme::palette().bg_active, Stroke::new(1.0, theme::palette().accent), StrokeKind::Inside);
        painter.galley(Align2::CENTER_CENTER.align_size_within_rect(galley.size(), badge).min, galley, Color32::PLACEHOLDER);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: KEY-016
    #[test]
    fn key_016_a_badge_starts_where_the_word_ends_and_stays_short_of_what_follows() {
        let button = Rect::from_min_max(Pos2::new(100.0, 50.0), Pos2::new(160.0, 70.0));
        let all = Rect::EVERYTHING;
        let row = Vec2::new(6.0, 4.0);
        let word = |w: f32, gap: Vec2, clip: Rect| place(button, Vec2::new(w, 16.0), Face::Text { pad: 8.0 }, gap, clip);
        // 13 points fit between the end of the word and the gap of the row less 1
        assert_eq!((word(13.0, row, all).left(), word(13.0, row, all).right()), (152.0, 165.0));
        // 16 points (M) and a long key name move back over the word, not over the neighbour
        assert_eq!((word(16.0, row, all).left(), word(16.0, row, all).right()), (149.0, 165.0));
        assert_eq!((word(40.0, row, all).left(), word(40.0, row, all).right()), (125.0, 165.0));
        // a gap of 1 or none: not past the button
        assert_eq!(word(13.0, Vec2::new(1.0, 1.0), all).right_bottom(), button.right_bottom());
        assert_eq!(word(13.0, Vec2::ZERO, all).right_bottom(), button.right_bottom());
        // below: at most 2, less than the gap between rows, and not over the clip edge
        assert_eq!(word(13.0, row, all).bottom(), 72.0);
        assert_eq!(word(13.0, Vec2::new(6.0, 2.0), all).bottom(), 71.0);
        assert_eq!(word(13.0, row, button).right_bottom(), button.right_bottom());
        // a picture keeps the corner, whatever the gap
        let picture = place(button, Vec2::new(13.0, 16.0), Face::Picture, Vec2::ZERO, button);
        assert_eq!(picture.right_bottom(), Pos2::new(162.0, 72.0));
    }
}
