//! A canvas takes the keyboard without anybody typing in it (DRAW-069, LINK-089): it says so while it has it, and what must
//! wait for somebody who types asks [`typing`]. egui's own `egui_wants_keyboard_input` means any focus. No view is known here
//! (ADR-0090).

use eframe::egui::{Context, Id};

fn canvas_id() -> Id {
    Id::unique("canvas-with-keyboard")
}

/// The canvas `id` has the keyboard.
pub fn mark(ctx: &Context, id: Id) {
    ctx.data_mut(|d| d.insert_temp(canvas_id(), id));
}

/// Whether something that is not a canvas has the keyboard.
pub fn typing(ctx: &Context) -> bool {
    ctx.memory(|m| m.focused()).is_some_and(|f| ctx.data(|d| d.get_temp::<Id>(canvas_id())) != Some(f))
}
