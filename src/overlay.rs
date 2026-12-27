//! The one owner of Esc for the layers on top of the window (KEY-062, #786): a fullscreen picture, a
//! peek or preview, a dialog. Each layer that Esc closes says in every frame it is open
//! ([`register`]); the one that was opened last is the top one, and only it takes the Esc
//! ([`take_esc`]). So one press closes one layer, whatever order the code of the layers runs in.
//!
//! The stack lives in the egui context. [`begin_frame`] drops the layers that did not say they were
//! open in the frame before, so a layer that closed is gone from the next frame on.

use eframe::egui::{Context, Id, Key, Modifiers};

/// The open layers, the oldest first, each with whether it said so in this frame.
#[derive(Clone, Default)]
struct Stack(Vec<(Id, bool)>);

fn stack_id() -> Id {
    Id::unique("overlay-stack")
}

fn with_stack<R>(ctx: &Context, f: impl FnOnce(&mut Stack) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<Stack>(stack_id())))
}

/// The start of a frame of the window: forget the layers that were not open in the last one.
pub fn begin_frame(ctx: &Context) {
    with_stack(ctx, |s| {
        s.0.retain(|(_, seen)| *seen);
        s.0.iter_mut().for_each(|(_, seen)| *seen = false);
    });
}

/// Say that the layer `id` is open in this frame. A layer that is new goes on top.
pub fn register(ctx: &Context, id: Id) {
    with_stack(ctx, |s| match s.0.iter_mut().find(|(l, _)| *l == id) {
        Some((_, seen)) => *seen = true,
        None => s.0.push((id, true)),
    });
}

/// Is any layer open (one of this frame or of the last)?
pub fn any_open(ctx: &Context) -> bool {
    with_stack(ctx, |s| !s.0.is_empty())
}

/// Is `id` the innermost open layer?
pub fn is_top(ctx: &Context, id: Id) -> bool {
    with_stack(ctx, |s| s.0.last().is_some_and(|(l, _)| *l == id))
}

/// Register the layer `id` and, when it is the innermost one, take the Esc of this frame: true when it was pressed.
pub fn take_esc(ctx: &Context, id: Id) -> bool {
    register(ctx, id);
    is_top(ctx, id) && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
}

/// May the layer `id` read Esc this frame (it is the innermost open one)? For code that reads the key its own way.
pub fn may_take_esc(ctx: &Context, id: Id) -> bool {
    register(ctx, id);
    is_top(ctx, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;

    fn frame(ctx: &Context, esc: bool, f: impl FnOnce(&Context)) {
        let events = if esc { vec![egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }] } else { vec![] };
        let mut f = Some(f);
        let mut out = ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
            begin_frame(ui.ctx());
            if let Some(f) = f.take() {
                f(ui.ctx());
            }
        });
        out.textures_delta.clear();
    }

    // spec: KEY-062
    #[test]
    fn the_layer_opened_last_is_the_top_one_and_one_esc_closes_one_layer() {
        let ctx = Context::default();
        let (outer, inner) = (Id::unique("outer"), Id::unique("inner"));
        frame(&ctx, false, |c| register(c, outer));
        frame(&ctx, false, |c| {
            register(c, outer);
            register(c, inner);
        });
        // the outer one runs first in the frame and may not take the key; the inner one does
        let mut closed = vec![];
        frame(&ctx, true, |c| {
            if take_esc(c, outer) {
                closed.push("outer");
            }
            if take_esc(c, inner) {
                closed.push("inner");
            }
        });
        assert_eq!(closed, ["inner"]);
        // the inner one is not registered any more (after one frame without it): the next Esc is the outer one's
        frame(&ctx, false, |c| register(c, outer));
        frame(&ctx, true, |c| {
            if take_esc(c, outer) {
                closed.push("outer");
            }
        });
        assert_eq!(closed, ["inner", "outer"]);
    }

    // spec: KEY-062
    #[test]
    fn a_layer_that_stops_registering_leaves_the_stack_and_without_esc_nothing_is_taken() {
        let ctx = Context::default();
        let a = Id::unique("a");
        frame(&ctx, false, |c| assert!(!take_esc(c, a), "no key, nothing taken"));
        frame(&ctx, false, |c| assert!(is_top(c, a), "it was open in the frame before, and still counts in this one"));
        frame(&ctx, false, |c| assert!(!is_top(c, a), "it did not register in the last frame, so it is gone"));
    }
}
