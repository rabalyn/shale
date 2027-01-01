//! The box of the palette (PAL-001, PAL-009 to PAL-015): a text field on top, the list of commands or the lines of a step
//! below it, centred over the window as a modal dialog (`Modal::Palette`, KEY-038).

use super::event::{self, Planner};
use super::planner_ui;
use super::{fuzzy, steps, Answer, Flow, Item, Open, Palette, Row, Run, Step};
use crate::dialog::Dialog;
use crate::keys::{Action, Keymap};
use crate::link_assist::{LinkAssist, Setup};
use crate::theme;
use crate::tree_kit::elided;
use eframe::egui::{self, Context, FontId, Id, Response, Sense, Ui, Vec2, WidgetInfo};
use std::path::{Path, PathBuf};

/// How tall the list is at most before it scrolls.
const LIST_HEIGHT: f32 = 340.0;
/// How tall one line is.
const ROW: f32 = 24.0;
/// The id of the line of a person step that stands for the text as typed (PAL-041).
const TYPED: &str = "typed";
/// The most lines of a [`Step::List`] that are listed (PAL-046).
const LIST_SHOWN: usize = 200;

/// The lines of a [`Step::List`] as worked out for one typed text.
struct Matched {
    typed: String,
    lines: Vec<Item>,
    /// how many rows match beyond the listed ones
    more: usize,
}

/// The step being asked and what its lines are made from.
pub struct Active {
    pub step: Step,
    /// the folders of a `Step::Folder`, read when the step opens (PAL-013); the people of a `Step::Person` that are not picked yet (PAL-041)
    folders: Vec<String>,
    /// the default of a `Step::Text` is selected in the first frame (PAL-011)
    select_all: bool,
    /// the completion of a `Step::Text` that asks for it (PAL-040)
    assist: Option<LinkAssist>,
    /// the planner of a `Step::Event`, while it is open (PAL-043)
    pub(super) planner: Option<Planner>,
    /// the lines of a `Step::List`, kept until the typed text changes: a list may have thousands of rows (PAL-046)
    matched: Option<Matched>,
    /// how often the rows of a `Step::List` were matched (tests count work)
    #[cfg(test)]
    matchings: usize,
}

impl Active {
    /// The step as it opens; a folder step lists the folders of `vault` now.
    pub fn new(step: Step, vault: Option<(&Path, &[PathBuf])>) -> Active {
        let folders = match (&step, vault) {
            (Step::Folder { .. }, Some((root, skip))) => steps::list_folders(root, skip),
            (Step::Folder { .. }, None) => vec!["/".to_string()],
            (Step::Person { people, picked, .. }, _) => people.iter().filter(|p| !picked.contains(p)).cloned().collect(),
            _ => vec![],
        };
        let select_all = matches!(&step, Step::Text { default, .. } if !default.is_empty());
        let assist = matches!(&step, Step::Text { links: true, .. }).then(|| LinkAssist::for_text(field_id()));
        Active {
            step,
            folders,
            select_all,
            assist,
            planner: None,
            matched: None,
            #[cfg(test)]
            matchings: 0,
        }
    }

    /// The text of the field and the selected line when the step opens.
    pub fn start(&self) -> (String, usize) {
        match &self.step {
            Step::Text { default, .. } => (default.clone(), 0),
            Step::Choice { .. } | Step::List { .. } | Step::Person { .. } | Step::Event { .. } => (String::new(), 0),
            Step::Folder { start, .. } => {
                let line = if start.as_os_str().is_empty() { "/".to_string() } else { crate::vault::rel_to_string(start) };
                (String::new(), self.folders.iter().position(|f| *f == line).unwrap_or(0))
            }
        }
    }

    /// The title of the box while the step is asked (TPL-093): the header of a merge question, else the question itself.
    pub(crate) fn title(&self) -> String {
        match &self.step {
            Step::Choice { header, .. } if !header.is_empty() => header.clone(),
            step => step.label().to_string(),
        }
    }

    /// The labels of [`Active::lines`] (tests).
    #[cfg(test)]
    pub(crate) fn lines_for_test(&self, text: &str) -> Vec<String> {
        self.lines(text).into_iter().map(|i| i.label).collect()
    }

    /// How often the rows of a list step were matched.
    #[cfg(test)]
    pub(crate) fn matchings_for_test(&self) -> usize {
        self.matchings
    }

    /// The lines to show for `text` and how many more match than are listed. Those of a [`Step::List`] are worked out when `text` changed
    /// and else taken as kept.
    fn shown(&mut self, text: &str) -> (Vec<Item>, usize) {
        let Step::List { rows, .. } = &self.step else { return (self.lines(text), 0) };
        if self.matched.as_ref().is_none_or(|m| m.typed != text) {
            let (lines, more) = row_lines(rows, text);
            self.matched = Some(Matched { typed: text.to_string(), lines, more });
            #[cfg(test)]
            {
                self.matchings += 1;
            }
        }
        self.matched.as_ref().map_or_else(Default::default, |m| (m.lines.clone(), m.more))
    }

    /// The lines for `text`: the options or folders that match, best first. The `id` of a line is its place in the
    /// options or folders.
    fn lines(&self, text: &str) -> Vec<Item> {
        let names: &[String] = match &self.step {
            Step::Text { .. } => return vec![],
            Step::Event { list, .. } => return event_lines(list, text),
            Step::List { rows, .. } => return row_lines(rows, text).0,
            Step::Choice { options, .. } => options,
            Step::Folder { .. } | Step::Person { .. } => &self.folders,
        };
        let line = |id: String, label: String| Item { id, label, group: String::new(), key: None, run: Run::Source { source: String::new(), key: String::new() }, also: String::new(), recent: None };
        let mut out: Vec<Item> = fuzzy::filter(text, names).into_iter().map(|i| line(i.to_string(), names[i].clone())).collect();
        // a person step also offers the text as typed, for a name that is in no address book (PAL-041)
        let typed = text.trim();
        if matches!(self.step, Step::Person { .. }) && !typed.is_empty() && !names.iter().any(|n| n.to_lowercase() == typed.to_lowercase()) {
            out.push(line(TYPED.to_string(), crate::i18n::tr_args("palette-person-typed", &[("name", typed)])));
        }
        out
    }

    /// Where the line that heads the `later` rows of a [`Step::List`] goes among `lines`, and what it says (PAL-046).
    fn later_head(&self, lines: &[Item]) -> Option<(usize, String)> {
        let Step::List { rows, later_title, .. } = &self.step else { return None };
        let at = lines.iter().position(|l| l.id.parse::<usize>().ok().and_then(|i| rows.get(i)).is_some_and(|r| r.later))?;
        Some((at, later_title.clone()))
    }
}

/// The lines of a list step (PAL-046): with nothing typed the rows that are not `later`, in their order; else those that match, best first, then the
/// `later` ones that match, best first. At most [`LIST_SHOWN`] of them; the second value says how many more there are. The `id` of a line is the place
/// of its row.
fn row_lines(rows: &[Row], text: &str) -> (Vec<Item>, usize) {
    let typed = text.trim();
    let mut hits: Vec<(bool, i32, usize)> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| match typed.is_empty() {
            true => (!r.later).then_some((false, 0, i)),
            false => fuzzy::score(typed, &r.label, &r.detail, "").map(|s| (r.later, s, i)),
        })
        .collect();
    hits.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
    let more = hits.len().saturating_sub(LIST_SHOWN);
    let lines = hits
        .into_iter()
        .take(LIST_SHOWN)
        .map(|(_, _, i)| {
            let r = &rows[i];
            let key = Some(r.right.clone()).filter(|t| !t.is_empty());
            Item { id: i.to_string(), label: r.label.clone(), group: r.detail.clone(), key, run: Run::Source { source: String::new(), key: String::new() }, also: String::new(), recent: None }
        })
        .collect();
    (lines, more)
}

/// The lines of an event step: the rows with the calendar as the tag at the right, then the entries (PAL-042).
fn event_lines(list: &event::EventList, text: &str) -> Vec<Item> {
    list.lines(text)
        .into_iter()
        .map(|(id, label, tag)| Item { id, label, group: String::new(), key: Some(tag).filter(|t| !t.is_empty()), run: Run::Source { source: String::new(), key: String::new() }, also: String::new(), recent: None })
        .collect()
}

/// The id of the text field, which the completion works on.
pub(super) fn field_id() -> Id {
    Id::unique("palette-field")
}

/// The keys of the list (PAL-009): the list-window actions of the keymap.
struct Keys {
    down: bool,
    up: bool,
    next_group: bool,
    prev_group: bool,
    enter: bool,
    esc: bool,
    toggle: bool,
    tab: bool,
}

impl Keys {
    fn take(ui: &mut Ui, keymap: &Keymap) -> Keys {
        ui.input_mut(|i| Keys {
            next_group: keymap.take(i, Action::ListNextGroup),
            prev_group: keymap.take(i, Action::ListPrevGroup),
            down: keymap.take(i, Action::ListNext),
            up: keymap.take(i, Action::ListPrev),
            enter: keymap.take(i, Action::ListOpen),
            esc: keymap.take(i, Action::ListClose),
            toggle: keymap.take(i, Action::CommandPalette),
            tab: i.consume_key(egui::Modifiers::NONE, egui::Key::Tab),
        })
    }

    /// The hint under the list, from the keys as they are bound now.
    fn hint(keymap: &Keymap) -> String {
        [
            (Action::ListNext, crate::i18n::tr("palette-key-next")),
            (Action::ListPrev, crate::i18n::tr("palette-key-previous")),
            (Action::ListNextGroup, crate::i18n::tr("palette-key-next-group")),
            (Action::ListPrevGroup, crate::i18n::tr("palette-key-previous-group")),
            (Action::ListOpen, crate::i18n::tr("palette-key-run")),
            (Action::ListClose, crate::i18n::tr("palette-key-close")),
        ]
        .into_iter()
        .filter_map(|(a, what)| keymap.hint(a).map(|k| crate::i18n::tr_args("palette-hint-item", &[("key", k.as_str()), ("what", what.as_str())])))
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

/// What the frame decided.
pub(super) enum Outcome {
    Stay,
    /// Esc, the key of the palette, a click outside: the box closes and a flow is dropped (PAL-015)
    Close,
    /// Enter or a click on this line
    Pick(usize),
    /// Enter in a text step
    Enter,
}

/// Draw the box and act on what the person did. Returns the flow to hand to its handler: a command of a source was run
/// (its answers are empty) or a step was answered (PAL-014). A Global action chosen is queued for the shortcut path of
/// the app ([`Palette::take_action`]).
pub fn show(ctx: &Context, p: &mut Palette, keymap: &Keymap, setup: Option<Setup>) -> Option<Flow> {
    let mut open = p.open.take()?;
    let mut outcome = Outcome::Stay;
    let mut lines = vec![];
    let title = open.step.as_ref().map_or_else(|| crate::i18n::tr("palette-title"), Active::title);
    let resp = Dialog::new("command-palette", title).width(560.0).show(ctx, |ui| {
        let (o, l) = body(ui, p, &mut open, keymap, setup);
        (outcome, lines) = (o, l);
    });
    if resp.should_close() {
        outcome = Outcome::Close;
    }
    let flow = match outcome {
        Outcome::Stay => None,
        Outcome::Close => {
            p.close(ctx);
            return None;
        }
        Outcome::Pick(i) if opens_planner(&mut open, &lines, i) => None,
        Outcome::Pick(i) if asks_refresh(p, &lines, i) => None,
        Outcome::Pick(i) => picked(p, &open, &lines, i),
        Outcome::Enter => answered(p, &open, Answer::Text(open.text.clone())),
    };
    // a flow's handler runs with the box shut and shows the next step or leaves it shut (`Palette::finish_call`); a Global action
    // only closes it; anything else (a line that is no answer) leaves the box as it was
    if flow.is_none() {
        if p.queued.is_some() {
            p.close(ctx);
        } else {
            p.open = Some(open);
        }
    }
    flow
}

/// The text field and the lines; the lines are returned for what `show` does with a pick.
fn body(ui: &mut Ui, p: &Palette, open: &mut Open, keymap: &Keymap, setup: Option<Setup>) -> (Outcome, Vec<Item>) {
    if open.step.as_ref().is_some_and(|a| a.planner.is_some()) {
        return planner_ui::frame(ui, open);
    }
    // the completion of a text step that asks for it has its keys first: Down, Up, Enter, Tab and Esc are the list's while one is open (PAL-040)
    let mut handled = false;
    if let (Some(s), Some(a)) = (&setup, open.step.as_mut().and_then(|a| a.assist.as_mut())) {
        a.set_up(s);
        handled = a.take_keys(ui, &mut open.text, s.vault).handled;
    }
    let keys = Keys::take(ui, keymap);
    if keys.esc || keys.toggle {
        return (Outcome::Close, vec![]);
    }
    step_header(ui, open);
    if keys.tab {
        open_planner(open);
    }
    let id = field_id();
    if open.step.as_mut().is_some_and(|a| std::mem::take(&mut a.select_all)) {
        crate::field_select::select_all(ui.ctx(), id, open.text.chars().count());
    }
    let hint = field_hint(open);
    if let Some(a) = open.step.as_mut().and_then(|a| a.assist.as_mut()) {
        a.arm(&open.text, handled);
    }
    let field = egui::TextEdit::singleline(&mut open.text).id(id).hint_text(hint).desired_width(f32::INFINITY).font(FontId::proportional(16.0)).show(ui);
    field.response.request_focus();
    if let (Some(s), Some(a)) = (&setup, open.step.as_mut().and_then(|a| a.assist.as_mut())) {
        // (the helpers only take text here, so no pick has an action to do)
        a.after(ui, &mut open.text, s.vault, &field, true, handled);
    }
    let typed = open.text != open.last_text;
    if typed {
        open.sel = 0;
        open.last_text = open.text.clone();
    }
    let (lines, more) = match &mut open.step {
        Some(a) => a.shown(&open.text),
        None => (p.listed(keymap, &open.context, &open.text), 0),
    };
    let n = lines.len();
    let before = open.sel;
    if keys.down {
        open.sel += 1;
    }
    if keys.up {
        open.sel = open.sel.saturating_sub(1);
    }
    if keys.next_group {
        open.sel = fuzzy::next_group(&lines, open.sel.min(n.saturating_sub(1)));
    }
    if keys.prev_group {
        open.sel = fuzzy::prev_group(&lines, open.sel.min(n.saturating_sub(1)));
    }
    open.sel = open.sel.min(n.saturating_sub(1));
    let scroll = typed || open.sel != before;
    let mut outcome = Outcome::Stay;
    let head = open.step.as_ref().and_then(|a| a.later_head(&lines));
    egui::ScrollArea::vertical().max_height(LIST_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
        for (i, line) in lines.iter().enumerate() {
            if let Some((_, title)) = head.as_ref().filter(|h| h.0 == i) {
                theme::hint(ui, title.clone());
            }
            let r = row(ui, line, i == open.sel);
            if scroll && i == open.sel {
                r.scroll_to_me(None);
            }
            if r.clicked() {
                open.sel = i;
                outcome = Outcome::Pick(i);
            }
        }
    });
    if more > 0 {
        theme::hint(ui, crate::i18n::tr_count("palette-more-rows", more));
    }
    list_hints(ui, open, &lines, keymap);
    if keys.enter {
        outcome = match (&open.step, n) {
            (Some(a), _) if matches!(a.step, Step::Text { .. }) => Outcome::Enter,
            // an empty field ends a person step (PAL-041)
            (Some(a), _) if matches!(a.step, Step::Person { .. }) && open.text.trim().is_empty() => Outcome::Enter,
            (_, 0) => Outcome::Stay,
            _ => Outcome::Pick(open.sel),
        };
    }
    (outcome, lines)
}

/// The line "Planner…" of an event step was picked: the planner opens and the step is not answered (PAL-043).
fn opens_planner(open: &mut Open, lines: &[Item], i: usize) -> bool {
    let asked = lines.get(i).is_some_and(|l| l.id == event::PLANNER);
    asked && open_planner(open)
}

/// The line "Refresh the calendars" of an event step was picked: the app is asked to load them and the step stays open (TPL-084).
fn asks_refresh(p: &mut Palette, lines: &[Item], i: usize) -> bool {
    let asked = lines.get(i).is_some_and(|l| l.id == event::REFRESH);
    p.refresh |= asked;
    asked
}

/// Open the planner of an event step; the field is the search field of it then, empty (PAL-043). False for any other step.
fn open_planner(open: &mut Open) -> bool {
    let opened = open.step.as_mut().is_some_and(|a| a.open_planner());
    if opened {
        open.text.clear();
    }
    opened
}

/// What is said above the field: the header of a merge question, the label, who was picked so far, and for the event step the "Today" group and
/// "as of" (PAL-042).
fn step_header(ui: &mut Ui, open: &Open) {
    let Some(a) = &open.step else { return };
    // the title of the box is the header of a merge question or else the question (TPL-093); the question is said once
    if matches!(&a.step, Step::Choice { header, .. } if !header.is_empty()) {
        ui.label(egui::RichText::new(a.step.label()).strong());
    }
    match &a.step {
        Step::Person { picked, .. } => {
            theme::hint(ui, if picked.is_empty() { crate::i18n::tr("palette-person-none") } else { crate::i18n::tr_args("palette-person-picked", &[("names", picked.join(", ").as_str())]) });
        }
        Step::Event { list, .. } => {
            if let Some(at) = list.as_of {
                let (_, secs) = crate::time::utc_to_local(at);
                let time = format!("{:02}:{:02}", secs / 3600, secs % 3600 / 60);
                theme::hint(ui, crate::i18n::tr_args("palette-event-as-of", &[("time", time.as_str())]));
            }
            if open.text.trim().is_empty() {
                theme::hint(ui, crate::i18n::tr("palette-event-today"));
            }
        }
        _ => {}
    }
}

/// The hint inside the empty field.
fn field_hint(open: &Open) -> String {
    match open.step.as_ref().map(|a| &a.step) {
        Some(Step::Event { .. }) => crate::i18n::tr("palette-event-field"),
        Some(_) => String::new(),
        None => crate::i18n::tr("palette-hint"),
    }
}

/// The hints under the lines: how many matched, the summary of a merge, who an event step has the replies of, the keys (PAL-009).
fn list_hints(ui: &mut Ui, open: &Open, lines: &[Item], keymap: &Keymap) {
    let n = lines.len();
    if open.step.is_none() && !open.text.is_empty() {
        theme::hint(ui, if n == 0 { crate::i18n::tr("palette-no-match") } else { crate::i18n::tr_count("palette-matches", n) });
    }
    match open.step.as_ref().map(|a| &a.step) {
        Some(Step::Choice { footer, .. }) if !footer.is_empty() => {
            theme::hint(ui, footer.clone());
        }
        Some(Step::Event { list, .. }) => {
            let own = lines.get(open.sel).and_then(|l| list.row_of(&l.id)).map(|r| r.own.clone()).unwrap_or_default();
            if !own.is_empty() {
                theme::hint(ui, crate::i18n::tr_args("palette-event-own", &[("replies", own.as_str())]));
            }
            theme::hint(ui, crate::i18n::tr("palette-event-keys"));
        }
        _ => {}
    }
    theme::hint(ui, Keys::hint(keymap));
    if matches!(open.step.as_ref().map(|a| &a.step), Some(Step::Person { .. })) {
        theme::hint(ui, crate::i18n::tr("palette-person-end"));
    }
}

impl Active {
    /// Open the planner of an event step (PAL-043); false for any other step.
    fn open_planner(&mut self) -> bool {
        let Step::Event { list, .. } = &self.step else { return false };
        self.planner = Some(Planner::new(list));
        true
    }
}

/// One line: the label, the group dimmer after it, the key at the right.
fn row(ui: &mut Ui, line: &Item, selected: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &line.label));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let vis = ui.visuals().clone();
    if selected {
        ui.painter().rect_filled(rect, 3.0, vis.selection.bg_fill);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 3.0, vis.widgets.hovered.weak_bg_fill);
    }
    let color = if selected { vis.selection.stroke.color } else { vis.text_color() };
    let weak = vis.weak_text_color();
    row_texts(ui.painter(), rect, line, color, weak);
    resp
}

/// The texts of a line. The key has its place first; the label and then the group are cut with "…" in what is left of the line,
/// so that none of them runs into the key (a long key, a long name, a large font).
fn row_texts(painter: &egui::Painter, rect: egui::Rect, line: &Item, color: egui::Color32, weak: egui::Color32) {
    let paint = |x: f32, galley: std::sync::Arc<egui::Galley>| {
        let width = galley.size().x;
        painter.galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, color);
        x + width
    };
    let mut end = rect.right() - 8.0;
    if let Some(key) = &line.key {
        let key = painter.layout_no_wrap(key.clone(), FontId::proportional(12.0), weak);
        let left = end - key.size().x;
        paint(left, key);
        end = left - 10.0;
    }
    let mut x = rect.left() + 8.0;
    if let Some(label) = elided(painter, &line.label, FontId::proportional(14.0), color, end - x) {
        x = paint(x, label) + 10.0;
    }
    if let Some(group) = elided(painter, &line.group, FontId::proportional(12.0), weak, end - x) {
        paint(x, group);
    }
}

/// A line of the list of commands was picked: a Global action is queued, a command of a source is handed back with
/// no answers. A line of a step is its answer.
fn picked(p: &mut Palette, open: &Open, lines: &[Item], i: usize) -> Option<Flow> {
    let line = lines.get(i)?;
    if let Some(a) = &open.step {
        if line.id == TYPED {
            return answered(p, open, Answer::Text(open.text.trim().to_string()));
        }
        if matches!(a.step, Step::Event { .. }) {
            let Step::Event { list, .. } = &a.step else { return None };
            return answered(p, open, Answer::Event(event::pick_of(list, &line.id)?));
        }
        let place: usize = line.id.parse().ok()?;
        let answer = match &a.step {
            Step::Choice { .. } | Step::List { .. } => Answer::Choice(place),
            Step::Person { .. } => Answer::Text(a.folders.get(place)?.clone()),
            _ => Answer::Folder(steps::folder_of(a.folders.get(place)?)),
        };
        return answered(p, open, answer);
    }
    p.used(&line.id);
    match &line.run {
        Run::Action(a) => {
            p.queued = Some(*a);
            None
        }
        Run::Source { source, key } => {
            let flow = Flow::new(source, key, open.context.clone());
            p.flow = Some(flow.clone());
            Some(flow)
        }
    }
}

/// A step was answered: the answer joins those of the flow, which goes back to its handler (PAL-014).
fn answered(p: &mut Palette, open: &Open, answer: Answer) -> Option<Flow> {
    let flow = p.flow.get_or_insert_with(|| Flow::new("", "", open.context.clone()));
    flow.answers.push(answer);
    Some(flow.clone())
}

#[cfg(test)]
mod row_tests {
    use super::*;

    // spec: PAL-002
    #[test]
    fn pal_002_a_long_name_and_group_do_not_run_into_the_key() {
        let line = Item { id: "x".into(), label: "A command with a long name".into(), group: "A group with a long name".into(), key: Some("Ctrl+Alt+6".into()), run: Run::Action(Action::AlternateView), also: String::new(), recent: None };
        let ctx = egui::Context::default();
        for width in [260.0, 360.0, 900.0] {
            let out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, ROW));
                row_texts(ui.painter(), rect, &line, egui::Color32::WHITE, egui::Color32::GRAY);
            });
            let texts: Vec<egui::Rect> = out
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(egui::Rect::from_min_size(t.pos, t.galley.size())),
                    _ => None,
                })
                .collect();
            let key = texts[0];
            assert!(texts.len() > 1, "the name is shown at {width}");
            // no painter here: the fonts' texture changes are dropped on purpose
            let mut out = out;
            out.textures_delta.clear();
            for (i, a) in texts.iter().enumerate().skip(1) {
                assert!(a.right() < key.left(), "text {i} stops before the key at {width}: {a:?} {key:?}");
                assert!(texts[1..i].iter().all(|b| b.right() < a.left()), "the group follows the name at {width}");
            }
        }
    }
}
