//! The preview of "Update shapes" (SHAPE-017, SHAPE-119): what it shows, its keys and the one step it asks the file for. What it
//! lists comes from [`super::update_list`]; the file is reached only through [`Document`]. It is used by keyboard alone: the line in
//! use has the focus, Space ticks it, the keys named below the list do the rest.

use super::update_list::{gone, List, Offered, Sources, State, Why};
use super::{names, rows, Document, ShapePanel, Shapes};
use crate::i18n::{tr, tr_args};
use crate::shapes::board::{Device, Handle};
use crate::shapes::board_file::{Ask, Refused, Step};
use crate::shapes::update::{Back, Choice, Difference, Stays};
use crate::shapes::Catalogue;
use eframe::egui::{self, Key, Modifiers, Ui};

/// The preview while it is open.
pub(super) struct Preview {
    /// the drawing it belongs to
    owner: egui::Id,
    revision: u64,
    list: List,
    /// the line in use: one of the offered ones
    sel: usize,
    /// give the focus to the line in use
    focus: bool,
    message: Option<String>,
    /// the widgets of the lines as last drawn
    lines: Vec<egui::Id>,
    /// nobody has seen this list yet: the keys and clicks of the frame that draws it first are not for it
    unseen: bool,
}

/// What the menu was told last: whether the entry is off.
#[derive(Default)]
pub(super) struct Asked {
    made: Option<(u64, u64, u64, Vec<String>)>,
    off: Option<String>,
}

/// What was done in the preview in one frame.
enum Act {
    Tick(usize, bool),
    TickAll,
    Choose(usize, Choice),
    Use(usize),
    Apply,
    Cancel,
}

impl ShapePanel {
    /// The list of the drawing as it is now, or the sentence that says why there is none.
    fn update_list<D: Document>(&self, ctx: &egui::Context, doc: &D, catalogue: &Catalogue) -> Result<List, String> {
        if let Some(why) = doc.refuses(Ask::Devices) {
            return Err(names::refusal(why));
        }
        let board = doc.board();
        let devices: &[Device] = board.pages.first().map_or(&[], |p| &p.devices);
        let selected = doc.selected_devices();
        let (asked, rest): (Vec<&Device>, Vec<&Device>) = devices.iter().partition(|d| selected.as_ref().is_none_or(|s| s.contains(&d.handle)));
        if asked.is_empty() {
            return Err(if devices.is_empty() { tr("shapes-update-no-device") } else { tr("shapes-update-none-selected") });
        }
        let handles: Vec<Handle> = asked.iter().map(|d| d.handle.clone()).collect();
        let asked = asked.into_iter().zip(doc.parts_of(&handles)).collect();
        let from = Sources { catalogue, off: &self.person.off, key_of: rows::library_key };
        let list = List::build(&from, board.stamp, asked, &rest, &*doc.measure(ctx));
        if list.lines.is_empty() {
            return Err(tr("shapes-update-same"));
        }
        Ok(list)
    }

    /// Why the menu entry is off; none when there is something to show (SHAPE-119). Worked out anew only for another drawing,
    /// selection, catalogue or state of the panel, and only asked while the menu is open.
    pub(super) fn update_off<D: Document>(&mut self, ctx: &egui::Context, doc: &D, shapes: Shapes) -> Option<String> {
        let Some((catalogue, revision)) = shapes else { return Some(tr("shapes-loading")) };
        let made = Some((revision, self.changes, doc.stamp(), doc.editor().selection.clone()));
        if self.update_asked.made != made {
            self.update_asked = Asked { off: self.update_list(ctx, doc, catalogue).err(), made };
            ctx.request_repaint();
        }
        self.update_asked.off.clone()
    }

    /// The command: the preview opens, or the reason is said why there is nothing to show.
    pub(super) fn open_update<D: Document>(&mut self, ui: &Ui, doc: &mut D, shapes: Shapes, owner: egui::Id) {
        // what is being typed goes in first, as when the box is closed: the preview is made from what the file then holds
        if doc.editor().editing_text.is_some() {
            doc.commit_text(ui);
        }
        let Some((catalogue, revision)) = shapes else {
            doc.editor_mut().said = Some(tr("shapes-loading"));
            return;
        };
        match self.update_list(ui.ctx(), doc, catalogue) {
            Ok(list) => {
                let sel = list.lines.iter().position(|l| matches!(l.state, State::Offered(_))).unwrap_or(0);
                self.update = Some(Preview { owner, revision, list, sel, focus: true, message: None, lines: vec![], unseen: true });
                doc.editor_mut().take_keys = false;
            }
            Err(why) => doc.editor_mut().said = Some(why),
        }
        ui.ctx().request_repaint();
    }

    /// One frame of the preview. However it closes, the canvas has the keys again (SHAPE-119).
    pub(super) fn updating<D: Document>(&mut self, ctx: &egui::Context, doc: &mut D, shapes: Shapes, owner: egui::Id) {
        let Some(mut preview) = self.update.take() else { return };
        // a preview of another file is dropped
        if preview.owner == owner && self.update_frame(ctx, doc, shapes, &mut preview) {
            self.update = Some(preview);
        } else {
            doc.editor_mut().take_keys = true;
            ctx.request_repaint();
        }
    }

    /// Draws the preview and does what was asked in it; false closes it.
    fn update_frame<D: Document>(&mut self, ctx: &egui::Context, doc: &mut D, shapes: Shapes, preview: &mut Preview) -> bool {
        let Some((catalogue, revision)) = shapes else { return false };
        if (preview.list.on, preview.revision) != (doc.stamp(), revision) && !self.remake(ctx, doc, catalogue, revision, preview) {
            return false;
        }
        // where the keys are not the canvas's, Enter must not replace the shapes (DRAW-036)
        let mut acts = if doc.editor().keys_elsewhere { vec![] } else { keys(ctx, preview) };
        let close = draw(ctx, preview, &mut acts);
        if std::mem::take(&mut preview.unseen) {
            ctx.request_repaint();
            return true;
        }
        for act in acts {
            ctx.request_repaint();
            match act {
                Act::Tick(at, on) => preview.list.tick(at, on),
                Act::TickAll => preview.list.tick_all(),
                Act::Choose(at, choice) => preview.list.choose(at, choice, &*doc.measure(ctx)),
                Act::Use(at) => preview.sel = at,
                // what follows was meant for the list as it was
                Act::Apply => return self.apply_update(ctx, doc, catalogue, revision, preview),
                Act::Cancel => return false,
            }
        }
        !close
    }

    /// Makes the list again for a file or a catalogue that changed, keeping what was ticked; false closes the preview.
    fn remake<D: Document>(&mut self, ctx: &egui::Context, doc: &mut D, catalogue: &Catalogue, revision: u64, preview: &mut Preview) -> bool {
        match self.update_list(ctx, doc, catalogue) {
            Ok(mut list) => {
                list.keep(&preview.list, &*doc.measure(ctx));
                preview.sel = preview.sel.min(list.lines.len() - 1);
                (preview.list, preview.revision, preview.focus) = (list, revision, true);
                preview.message = Some(tr("shapes-update-changed"));
                preview.unseen = true;
                true
            }
            Err(why) => {
                doc.editor_mut().said = Some(why);
                false
            }
        }
    }

    /// Asks the file for the ticked updates as one step; false closes the preview.
    fn apply_update<D: Document>(&mut self, ctx: &egui::Context, doc: &mut D, catalogue: &Catalogue, revision: u64, preview: &mut Preview) -> bool {
        let step = Step { on: preview.list.on, edits: preview.list.edits() };
        // with nothing ticked Enter does nothing
        if step.edits.is_empty() {
            return true;
        }
        let measure = doc.measure(ctx);
        match doc.apply_step(&step, &*measure) {
            Ok(()) => {
                self.changes += 1;
                false
            }
            // the file is not what the list was made from, or a device of it is no longer there
            Err(Refused::Changed | Refused::Gone) => self.remake(ctx, doc, catalogue, revision, preview),
            Err(why) => {
                preview.message = Some(names::refusal(why));
                true
            }
        }
    }
}

/// The keys of the list, taken before its widgets. Space and Tab stay with a widget that has the focus and is no line; on a
/// line, or with the focus nowhere, Space ticks the line in use.
fn keys(ctx: &egui::Context, preview: &mut Preview) -> Vec<Act> {
    let focused = ctx.memory(|m| m.focused());
    // a press beside the widgets takes the focus away: the line in use gets it back
    preview.focus |= focused.is_none();
    let on_a_line = focused.is_none_or(|id| preview.lines.contains(&id));
    let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
    let offered: Vec<usize> = (0..preview.list.lines.len()).filter(|&i| matches!(preview.list.lines[i].state, State::Offered(_))).collect();
    let here = offered.iter().position(|&i| i == preview.sel).unwrap_or(0);
    let mut acts = vec![];
    for (key, to) in [(Key::ArrowDown, here + 1), (Key::ArrowUp, here.saturating_sub(1))] {
        if pressed(key) {
            if let Some(&line) = offered.get(to) {
                preview.sel = line;
            }
            preview.focus = true;
        }
    }
    let choice = match preview.list.lines.get(preview.sel).map(|l| &l.state) {
        Some(State::Offered(o)) => Some(o.choice),
        _ => None,
    };
    if let Some(choice) = choice {
        if pressed(Key::P) {
            acts.push(Act::Choose(preview.sel, Choice { picture: !choice.picture, ..choice }));
        }
        if pressed(Key::N) {
            acts.push(Act::Choose(preview.sel, Choice { new_ports: !choice.new_ports, ..choice }));
        }
    }
    let ticked = match preview.list.lines.get(preview.sel).map(|l| &l.state) {
        Some(State::Offered(o)) if !o.plan.is_empty() => Some(o.ticked),
        _ => None,
    };
    if let Some(ticked) = ticked.filter(|_| on_a_line && pressed(Key::Space)) {
        acts.push(Act::Tick(preview.sel, !ticked));
    }
    if pressed(Key::A) {
        acts.push(Act::TickAll);
    }
    if on_a_line && pressed(Key::Enter) {
        acts.push(Act::Apply);
    }
    acts
}

/// The window; true when it is to close.
fn draw(ctx: &egui::Context, preview: &mut Preview, acts: &mut Vec<Act>) -> bool {
    let shown = crate::dialog::Dialog::new("shape-update", tr("shapes-update-title")).width(560.0).show_with_footer(
        ctx,
        &mut (preview, acts),
        |ui, (preview, acts)| content(ui, preview, acts),
        |ui, (preview, acts)| {
            // beside the buttons, not in the list: the list scrolls to the line in use, and this is to be seen
            if let Some(message) = &preview.message {
                ui.colored_label(crate::diagram_canvas::panel_warning(ui.visuals()), message);
            }
            let ticked = preview.list.ticked();
            ui.horizontal(|ui| {
                let apply = egui::Button::new(tr_args("shapes-update-apply", &[("count", &ticked.to_string())]));
                if ui.add_enabled(ticked > 0, apply).clicked() {
                    acts.push(Act::Apply);
                }
                if ui.button(tr("shapes-update-cancel")).clicked() {
                    acts.push(Act::Cancel);
                }
            });
        },
    );
    shown.should_close()
}

fn content(ui: &mut Ui, preview: &mut Preview, acts: &mut Vec<Act>) {
    crate::theme::hint(ui, tr("shapes-update-keys"));
    let focus = std::mem::take(&mut preview.focus);
    preview.lines.clear();
    for (at, line) in preview.list.lines.iter().enumerate() {
        ui.separator();
        match &line.state {
            State::Offered(o) => {
                let mut ticked = o.ticked;
                let tick = ui.add_enabled(!o.plan.is_empty(), egui::Checkbox::new(&mut ticked, &line.name));
                preview.lines.push(tick.id);
                if tick.changed() {
                    acts.push(Act::Tick(at, ticked));
                }
                if tick.gained_focus() {
                    acts.push(Act::Use(at));
                }
                if focus && at == preview.sel {
                    tick.request_focus();
                    tick.scroll_to_me(None);
                }
                if tick.has_focus() {
                    // the arrows are the list's: egui would move the focus to whatever lies in that direction
                    ui.memory_mut(|m| m.set_focus_lock_filter(tick.id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
                }
                ui.indent(("update", at), |ui| device(ui, at, o, acts));
            }
            State::Gone(ports) => {
                ui.weak(&line.name);
                for port in ports {
                    ui.weak(tr_args("shapes-update-gone", &[("port", port)]));
                }
            }
            State::Cannot(why) => {
                ui.weak(&line.name);
                ui.weak(reason(*why));
            }
        }
    }
}

/// What changes for one device, in plain words, and what can be left out.
fn device(ui: &mut Ui, at: usize, o: &Offered, acts: &mut Vec<Act>) {
    for said in words(o) {
        ui.label(said);
    }
    let (mut no_picture, mut no_ports) = (!o.choice.picture, !o.choice.new_ports);
    ui.horizontal_wrapped(|ui| {
        if ui.checkbox(&mut no_picture, tr("shapes-update-without-picture")).changed() {
            acts.push(Act::Choose(at, Choice { picture: !no_picture, ..o.choice }));
        }
        if ui.checkbox(&mut no_ports, tr("shapes-update-without-ports")).changed() {
            acts.push(Act::Choose(at, Choice { new_ports: !no_ports, ..o.choice }));
        }
    });
}

/// The lines of one device: the ports that are gone first.
fn words(o: &Offered) -> Vec<String> {
    let mut said: Vec<String> = gone(&o.plan).iter().map(|port| tr_args("shapes-update-gone", &[("port", port)])).collect();
    if o.file.locked {
        said.push(tr("shapes-update-locked"));
    }
    said.extend(o.plan.differences.iter().filter_map(difference));
    said.extend(o.plan.comes_back.iter().map(|back| match back {
        Back::Port(port) => tr_args("shapes-update-port-added", &[("port", port)]),
        Back::Picture => tr("shapes-update-picture-added"),
        Back::Mark => tr("shapes-update-mark-added"),
    }));
    if !o.touches.is_empty() {
        said.push(tr_args("shapes-update-touches", &[("names", &o.touches.join(", "))]));
    }
    if o.leaves_frame {
        said.push(tr("shapes-update-leaves-frame"));
    }
    if o.plan.is_empty() {
        said.push(tr("shapes-update-nothing-left"));
    } else if said.is_empty() {
        said.push(tr("shapes-update-data"));
    }
    said
}

/// A difference in words; the gone ports, what is touched and the frame are told apart from these.
fn difference(d: &Difference) -> Option<String> {
    match d {
        Difference::PortGone(_) | Difference::Touches(_) | Difference::LeavesFrame => None,
        Difference::PortRenamed { from, to } => Some(tr_args("shapes-update-port-renamed", &[("from", from), ("to", to)])),
        Difference::PortsMoved { moved, cabled } => Some(tr_args("shapes-update-ports-moved", &[("moved", &moved.to_string()), ("cabled", &cabled.to_string())])),
        Difference::PortData(port) => Some(tr_args("shapes-update-port-data", &[("port", port)])),
        Difference::TextKept(text) => Some(tr_args("shapes-update-text-kept", &[("text", text)])),
        Difference::Headings => Some(tr("shapes-update-headings")),
        Difference::Tint => Some(tr("shapes-update-tint")),
        Difference::Mark => Some(tr("shapes-update-mark")),
        Difference::Maker { from, to, url, only } => Some(maker_words(from.as_deref(), to, url.is_some(), *only)),
        Difference::PictureChanged => Some(tr("shapes-update-picture-changed")),
        Difference::PictureKept => Some(tr("shapes-update-picture-kept")),
        Difference::PictureNoRoom => Some(tr("shapes-update-picture-no-room")),
        Difference::PictureCovered => Some(tr("shapes-update-picture-covered")),
        Difference::Crowded(port) => Some(tr_args("shapes-update-crowded", &[("port", port)])),
        Difference::Larger([left, top, right, bottom]) => {
            let [left, top, right, bottom] = [left, top, right, bottom].map(|by| format!("{by:.0}"));
            Some(tr_args("shapes-update-larger", &[("left", &left), ("top", &top), ("right", &right), ("bottom", &bottom)]))
        }
    }
}

/// The manufacturer in words. When nothing else changes, the sentence says exactly what is done to the data: `from` is what the
/// device names (`None` when it has no note of it), `to` what the library names, both empty for nobody.
fn maker_words(from: Option<&str>, to: &str, url: bool, only: bool) -> String {
    if !only {
        return if to.is_empty() { tr("shapes-update-maker-none") } else { tr_args("shapes-update-maker", &[("maker", to)]) };
    }
    match (from, to) {
        (None, "") => tr("shapes-update-only-maker-note"),
        (None | Some(""), _) if !to.is_empty() && url => tr_args("shapes-update-only-maker-added-address", &[("maker", to)]),
        (None | Some(""), _) if !to.is_empty() => tr_args("shapes-update-only-maker-added", &[("maker", to)]),
        (Some(from), _) if from == to => tr("shapes-update-only-maker-address"),
        (Some(from), "") => tr_args("shapes-update-only-maker-removed", &[("from", from)]),
        (from, _) => tr_args("shapes-update-only-maker-changed", &[("from", from.unwrap_or_default()), ("maker", to)]),
    }
}

/// The message of a reason why a device stays as it is.
fn reason(why: Why) -> String {
    match why {
        Why::Missing => tr("shapes-update-why-missing"),
        Why::Off => tr("shapes-update-why-off"),
        Why::Ambiguous => tr("shapes-update-why-ambiguous"),
        Why::NoParts => tr("shapes-update-why-damaged"),
        Why::Stays(Stays::Damaged) => tr("shapes-update-why-damaged"),
        Why::Stays(Stays::Turned) => tr("shapes-update-why-turned"),
        Why::Stays(Stays::NoScale) => tr("shapes-update-why-scale"),
        Why::Stays(Stays::TooMany) => tr("shapes-update-why-many"),
        Why::Stays(Stays::OutOfReach) => tr("shapes-update-why-reach"),
    }
}

#[cfg(test)]
mod tests {
    use super::maker_words;

    // spec: SHAPE-118, SHAPE-119
    #[test]
    fn shape_119_a_change_of_the_manufacturer_alone_is_said_as_what_it_does() {
        let unseen = "Nothing you see on the device changes.";
        for (from, to, url, said) in [
            (None, "Made Maker", true, "Only the manufacturer's name and web address are added to its data: Made Maker."),
            (Some(""), "Made Maker", false, "Only the manufacturer's name is added to its data: Made Maker."),
            (None, "", false, "Only a note is added to its data that the library names no manufacturer."),
            (Some("Old Maker"), "Made Maker", true, "Only the manufacturer in its data changes from Old Maker to Made Maker."),
            (Some("Made Maker"), "Made Maker", false, "Only the manufacturer's web address in its data changes."),
            (Some("Old Maker"), "", false, "Only the manufacturer Old Maker is removed from its data, because the library names no manufacturer."),
        ] {
            assert_eq!(maker_words(from, to, url, true), format!("{said} {unseen}"));
        }
        assert_eq!(maker_words(None, "Made Maker", true, false), "The manufacturer is taken from the library: Made Maker.");
    }
}
