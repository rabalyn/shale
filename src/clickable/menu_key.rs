//! The menu key (UX-002, rabalyn/shale#1787): Menu / Shift+F10 open the context menu of the focused or selected row. The
//! core only says that the key was pressed ([`frame`]); a row opens the menu it has for the right click with the same entries
//! ([`context_menu`]), and a view with a menu of its own asks for the key ([`take`]). No view is known here (ADR-0090).

use eframe::egui::{Context, FocusDirection, Id, InnerResponse, Popup, Rect, Response, Sense, SetOpenCommand, Ui, Vec2};

/// The menu that the key opened.
#[derive(Clone, Copy)]
struct Open {
    popup: Id,
    /// what had the keyboard focus (the row, or the list around it) and gets it back when the menu closes
    back: Option<Id>,
    /// how often the entries were drawn: the first one gets the focus in the second pass, after the sizing pass
    drawn: u8,
    /// it was opened by a click made for the key, and is where that click was
    at_pointer: bool,
}

fn pressed_id() -> Id {
    Id::unique("menu-key-pressed")
}

fn open_id() -> Id {
    Id::unique("menu-key-open")
}

/// At the start of every frame: whether the menu key was pressed in it. A press that nothing takes is forgotten.
pub fn frame(ctx: &Context, pressed: bool) {
    ctx.data_mut(|d| d.insert_temp(pressed_id(), pressed));
}

fn name_id() -> Id {
    Id::unique("menu-key-name")
}

/// What the menu key is set to, for a line of keys: the app says it, the views only read it.
pub fn set_name(ctx: &Context, name: String) {
    ctx.data_mut(|d| d.insert_temp(name_id(), name));
}

/// The menu key as a line of keys names it; without an app, the key of the keyboard.
pub fn name(ctx: &Context) -> String {
    ctx.data(|d| d.get_temp::<String>(name_id())).unwrap_or_else(|| "Menu".to_string())
}

/// Whether the key was pressed in this frame and no menu took it: ask before a search that is only needed for the menu.
pub fn pressed(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(pressed_id())).unwrap_or(false)
}

/// Take the press of this frame, so that one menu opens for it. The menu has the keyboard from here on, without egui's
/// focus or with [`Keys`]: what was typed behind the key no longer waits for a focus (KEY-092).
pub fn take(ctx: &Context) -> bool {
    let took = take_press(ctx);
    if took {
        crate::typed_ahead::taken(ctx);
    }
    took
}

/// [`take`] for a menu that gets egui's focus only later: what was typed behind the key keeps waiting for it.
fn take_press(ctx: &Context) -> bool {
    ctx.data_mut(|d| std::mem::take(d.get_temp_mut_or_default::<bool>(pressed_id())))
}

/// Whether a menu that the key opened is open: it has the keyboard, so the keys of the app and of the views do nothing.
pub fn is_open(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<Open>(open_id())).is_some_and(|o| Popup::is_id_open(ctx, o.popup))
}

fn click_id() -> Id {
    Id::unique("menu-key-click")
}

/// Set by what makes a right click for a key (the text cursor, TXT-013) while that click is under way: the menu that
/// opens for it has the keyboard, as one that the menu key opens.
pub fn click_is_by_key(ctx: &Context, by_key: bool) {
    ctx.data_mut(|d| d.insert_temp(click_id(), by_key));
}

/// Whether a right click of this frame stands for a key.
pub fn by_key(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(click_id())).unwrap_or(false)
}

/// The keyboard of a menu that is a window of its own, not a popup (a formula's, a Paperless link's): the key gives it to the
/// first entry, and closing the menu gives it back.
#[derive(Clone, Copy, Debug)]
pub struct Keys {
    back: Option<Id>,
    given: bool,
}

impl Keys {
    /// As the key opens the menu: what has the keyboard now.
    pub fn new(ctx: &Context) -> Keys {
        // what is typed until the first entry has the keyboard is for it (KEY-092)
        crate::typed_ahead::opened(ctx);
        Keys { back: ctx.memory(|m| m.focused()), given: false }
    }

    /// Give `first`, the first entry, the keyboard, once, when the menu is laid out (a sizing pass takes no focus).
    pub fn give(&mut self, ui: &Ui, first: &Response) {
        if self.given {
            return;
        }
        ui.ctx().request_repaint();
        if !ui.is_sizing_pass() {
            first.request_focus();
            self.given = true;
        }
    }

    /// The menu closed.
    pub fn give_back(self, ctx: &Context) {
        if let Some(back) = self.back {
            ctx.memory_mut(|m| m.request_focus(back));
        }
    }
}

/// `Response::context_menu` that the menu key opens too, at the row: when `resp` has the keyboard focus, or when `cursor`
/// says that a list's own cursor is on this row and the list has the keyboard.
pub fn context_menu(resp: &Response, cursor: bool, add: impl FnOnce(&mut Ui)) -> Option<InnerResponse<()>> {
    match opened(resp, cursor || resp.has_focus(), resp.secondary_clicked()) {
        Some((open, clicked)) => show(resp, open, clicked, add),
        None => Popup::context_menu(resp).show(add),
    }
}

/// `Response::container_context_menu` that the menu key opens too: for a row that holds widgets of its own. `keys` is what
/// takes the keyboard for the row.
pub fn container_context_menu(resp: &Response, keys: &Response, add: impl FnOnce(&mut Ui)) -> Option<InnerResponse<()>> {
    match opened(resp, keys.has_focus(), resp.container_secondary_clicked()) {
        Some((open, clicked)) => show(resp, open, clicked, add),
        None => resp.container_context_menu(add),
    }
}

/// Open the menu of `resp` when the key was pressed and `has_keyboard`, or `clicked` by a click made for a key; the menu
/// of the key that is open for `resp`, and whether this click opens it.
fn opened(resp: &Response, has_keyboard: bool, clicked: bool) -> Option<(Open, bool)> {
    let ctx = &resp.ctx;
    let id = Popup::default_response_id(resp);
    let clicked = clicked && by_key(ctx);
    if clicked || (has_keyboard && take_press(ctx)) {
        let back = ctx.memory(|m| m.focused());
        ctx.data_mut(|d| d.insert_temp(open_id(), Open { popup: id, back, drawn: 0, at_pointer: clicked }));
        if !clicked {
            Popup::open_id(ctx, id);
        }
        ctx.request_repaint();
    }
    // (a menu of the key that was closed some other way is forgotten, so the right click opens it as ever)
    ctx.data(|d| d.get_temp::<Open>(open_id())).filter(|o| o.popup == id && (clicked || Popup::is_id_open(ctx, id))).map(|o| (o, clicked))
}

/// Draw the menu that the key opened, and give the keyboard back when it closes.
fn show(resp: &Response, open: Open, clicked: bool, add: impl FnOnce(&mut Ui)) -> Option<InnerResponse<()>> {
    let ctx = resp.ctx.clone();
    let mut menu = Popup::menu(resp).open_memory(clicked.then_some(SetOpenCommand::Bool(true)));
    if open.at_pointer {
        menu = menu.at_pointer_fixed();
    }
    let shown = menu.show(|ui| {
        focus_first_entry(ui, open);
        add(ui);
    });
    if !Popup::is_id_open(&ctx, open.popup) {
        ctx.data_mut(|d| d.remove::<Open>(open_id()));
        ctx.memory_mut(|m| match (open.back, m.focused()) {
            (Some(back), _) => m.request_focus(back),
            // the list's own cursor has the keyboard again
            (None, Some(entry)) => m.surrender_focus(entry),
            (None, None) => {}
        });
    }
    shown
}

/// Before the entries: give the focus to the first of them, as Tab would from a widget just before it.
fn focus_first_entry(ui: &mut Ui, open: Open) {
    if open.drawn > 1 {
        return;
    }
    ui.ctx().data_mut(|d| d.insert_temp(open_id(), Open { drawn: open.drawn + 1, ..open }));
    ui.ctx().request_repaint();
    if open.drawn == 1 {
        let before = ui.scope_id().with("menu-key-first");
        ui.memory_mut(|m| {
            m.request_focus(before);
            m.move_focus(FocusDirection::Next);
        });
        ui.interact(Rect::from_min_size(ui.cursor().min, Vec2::ZERO), before, Sense::focusable_noninteractive());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: UX-002
    #[test]
    fn ux_002_a_press_of_the_menu_key_opens_one_menu() {
        let ctx = Context::default();
        frame(&ctx, true);
        assert!(take(&ctx));
        assert!(!take(&ctx), "a second row does not open a menu too");
        frame(&ctx, false);
        assert!(!take(&ctx));
    }
}
