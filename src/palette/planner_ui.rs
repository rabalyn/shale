//! The planner of the event step, drawn and driven by the keyboard (PAL-043, #1215): Day, Week and Month, the range with ‹ ›, the days as
//! columns from the first day of the week the setting says, the events as blocks in their calendar's colour (a declined one struck through and grey,
//! the selected one outlined) and the search field at the bottom. The state and the moves are `event::Planner`; this only draws and reads the keys.

use super::event::{date_text, EventList, EventRow, PlanMode, Planner};
use super::ui::{field_id, Outcome};
use super::{Item, Open, Run, Step};
use crate::i18n::{tr, tr_count};
use crate::theme;
use eframe::egui::{self, Color32, FontId, Key, Modifiers, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2};

/// How tall the grid is at most before it scrolls.
const GRID_HEIGHT: f32 = 300.0;
/// How tall a block of an event is.
const BLOCK: f32 = 22.0;
/// How many events a day of the month shows before "+n".
const MONTH_SHOWN: usize = 3;
/// How many results the search lists.
const RESULTS: usize = 50;

/// What a click on the grid did.
enum Click {
    Day(i64),
    Select(usize),
    Pick(usize),
}

/// What the keys did.
enum Keyed {
    Nothing,
    /// Esc in the grid: back to the step
    Leave,
    /// Esc or Tab in the search: back to the grid
    EndSearch,
    /// Enter on this row
    Pick(usize),
}

/// `#rrggbb` as a colour.
fn hex(c: &str) -> Option<Color32> {
    let h = c.strip_prefix('#')?;
    let n = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some(Color32::from_rgb(n(0)?, n(2)?, n(4)?))
}

fn key(ui: &mut Ui, k: Key) -> bool {
    ui.input_mut(|i| i.consume_key(Modifiers::NONE, k))
}

/// The name of a weekday, Monday is 0.
fn weekday_name(w: u32) -> String {
    match w {
        0 => tr("palette-weekday-0"),
        1 => tr("palette-weekday-1"),
        2 => tr("palette-weekday-2"),
        3 => tr("palette-weekday-3"),
        4 => tr("palette-weekday-4"),
        5 => tr("palette-weekday-5"),
        _ => tr("palette-weekday-6"),
    }
}

/// The keys of a frame: they are read before anything is drawn (PAL-043).
fn read_keys(ui: &mut Ui, plan: &mut Planner, list: &EventList, sel: &mut usize, found: &[usize]) -> Keyed {
    if key(ui, Key::Escape) {
        return if plan.searching { Keyed::EndSearch } else { Keyed::Leave };
    }
    if plan.searching {
        if key(ui, Key::Tab) {
            return Keyed::EndSearch;
        }
        if key(ui, Key::ArrowDown) {
            *sel = (*sel + 1).min(found.len().saturating_sub(1));
        }
        if key(ui, Key::ArrowUp) {
            *sel = sel.saturating_sub(1);
        }
        return if key(ui, Key::Enter) { found.get(*sel).map_or(Keyed::Nothing, |i| Keyed::Pick(*i)) } else { Keyed::Nothing };
    }
    if key(ui, Key::Tab) || key(ui, Key::Slash) {
        plan.searching = true;
    }
    if key(ui, Key::ArrowLeft) {
        plan.day_step(-1, list);
    }
    if key(ui, Key::ArrowRight) {
        plan.day_step(1, list);
    }
    if key(ui, Key::ArrowUp) {
        plan.event_step(-1, list);
    }
    if key(ui, Key::ArrowDown) {
        plan.event_step(1, list);
    }
    if key(ui, Key::PageUp) {
        plan.page(-1);
    }
    if key(ui, Key::PageDown) {
        plan.page(1);
    }
    for (k, mode) in [(Key::D, PlanMode::Day), (Key::W, PlanMode::Week), (Key::M, PlanMode::Month)] {
        if key(ui, k) {
            plan.set_mode(mode);
        }
    }
    match (key(ui, Key::Enter), plan.sel) {
        (true, Some(i)) => Keyed::Pick(i),
        _ => Keyed::Nothing,
    }
}

/// One event as a block of its calendar's colour; a declined one is grey and struck through, the selected one has an outline (PAL-043).
fn block(ui: &mut Ui, row: &EventRow, selected: bool, with_time: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), BLOCK), Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let pal = theme::palette();
    let colour = hex(&row.color).unwrap_or(pal.accent);
    let (fill, text) = if row.declined { (colour.gamma_multiply(0.15), pal.muted) } else { (colour.gamma_multiply(0.5), pal.text_strong) };
    ui.painter().rect_filled(rect, 3.0, fill);
    let label = if with_time { format!("{} {}", row.time_text(), row.title) } else { row.title.clone() };
    let painter = ui.painter_at(rect.shrink2(Vec2::new(2.0, 0.0)));
    let galley = painter.layout_no_wrap(label, FontId::proportional(12.0), text);
    let at = egui::pos2(rect.left() + 4.0, rect.center().y - galley.size().y / 2.0);
    if row.declined {
        let y = rect.center().y;
        painter.line_segment([egui::pos2(at.x, y), egui::pos2(at.x + galley.size().x, y)], Stroke::new(1.0, text));
    }
    painter.galley(at, galley, text);
    if selected {
        ui.painter().rect_stroke(rect, 3.0, Stroke::new(2.0, pal.accent), StrokeKind::Inside);
    }
    resp
}

/// What a click on a block did: a double click picks.
fn clicked(resp: &Response, i: usize) -> Option<Click> {
    if resp.double_clicked() {
        Some(Click::Pick(i))
    } else {
        resp.clicked().then_some(Click::Select(i))
    }
}

/// The head of a day: the weekday and the day of the month; today in the accent colour, the selected day strong.
fn day_head(ui: &mut Ui, plan: &Planner, list: &EventList, day: i64, dim: bool) -> Option<Click> {
    let (_, _, dom) = crate::time::civil_from_days(day);
    let text = format!("{} {dom:02}", weekday_name(crate::time::weekday(day)));
    let mut rich = RichText::new(text).size(12.0);
    rich = if day == list.today {
        rich.color(theme::palette().accent)
    } else if dim {
        rich.color(theme::palette().muted)
    } else {
        rich
    };
    if day == plan.cursor {
        rich = rich.strong().underline();
    }
    crate::clickable::clickable(ui, egui::Label::new(rich)).clicked().then_some(Click::Day(day))
}

/// One day as a column of blocks (Day and Week).
fn day_column(ui: &mut Ui, plan: &Planner, list: &EventList, day: i64) -> Option<Click> {
    let mut click = day_head(ui, plan, list, day, false);
    for i in plan.events_on(&list.rows, day) {
        let resp = block(ui, &list.rows[i], plan.sel == Some(i), true);
        click = clicked(&resp, i).or(click);
    }
    click
}

/// One day of the month: its number and the first events.
fn month_cell(ui: &mut Ui, plan: &Planner, list: &EventList, day: i64) -> Option<Click> {
    let (_, month, _) = crate::time::civil_from_days(day);
    let (_, shown, _) = crate::time::civil_from_days(plan.anchor);
    let mut click = day_head(ui, plan, list, day, month != shown);
    let on = plan.events_on(&list.rows, day);
    for i in on.iter().take(MONTH_SHOWN) {
        let resp = block(ui, &list.rows[*i], plan.sel == Some(*i), false);
        click = clicked(&resp, *i).or(click);
    }
    if on.len() > MONTH_SHOWN {
        theme::hint(ui, tr_count("palette-planner-more", on.len() - MONTH_SHOWN));
    }
    click
}

/// The days of the range, as columns (a week or a day) or as the weeks of a month; what was clicked.
fn grid(ui: &mut Ui, plan: &Planner, list: &EventList) -> Option<Click> {
    let days = plan.days(list.week_monday);
    let mut click = None;
    egui::ScrollArea::vertical().id_salt("planner-grid").max_height(GRID_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
        let month = plan.mode == PlanMode::Month;
        for week in days.chunks(if month { 7 } else { days.len() }) {
            ui.columns(week.len(), |cols| {
                for (col, day) in cols.iter_mut().zip(week) {
                    let got = if month { month_cell(col, plan, list, *day) } else { day_column(col, plan, list, *day) };
                    click = got.or(click.take());
                }
            });
        }
    });
    click
}

/// The buttons Day, Week and Month, and "‹ range ›".
fn toolbar(ui: &mut Ui, plan: &mut Planner, monday: bool) {
    ui.horizontal(|ui| {
        for (mode, label) in [(PlanMode::Day, tr("palette-planner-day")), (PlanMode::Week, tr("palette-planner-week")), (PlanMode::Month, tr("palette-planner-month"))] {
            if ui.selectable_label(plan.mode == mode, label).clicked() {
                plan.set_mode(mode);
            }
        }
        ui.add_space(12.0);
        if ui.button("‹").clicked() {
            plan.page(-1);
        }
        ui.label(RichText::new(plan.range_text(monday)).strong());
        if ui.button("›").clicked() {
            plan.page(1);
        }
    });
}

/// The results of the search, one line each; the row that was clicked.
fn results(ui: &mut Ui, list: &EventList, found: &[usize], sel: usize) -> Option<usize> {
    if found.is_empty() {
        theme::hint(ui, tr("palette-planner-no-match"));
        return None;
    }
    let mut picked = None;
    egui::ScrollArea::vertical().id_salt("planner-results").max_height(GRID_HEIGHT).auto_shrink([false, true]).show(ui, |ui| {
        for (n, i) in found.iter().take(RESULTS).enumerate() {
            let row = &list.rows[*i];
            let mut text = RichText::new(format!("{} · {}", date_text(row.day), row.label(row.day)));
            if row.declined {
                text = text.strikethrough().color(theme::palette().muted);
            }
            if ui.selectable_label(n == sel, text).clicked() {
                picked = Some(*i);
            }
        }
    });
    picked
}

/// An answer for `show`: the row `i`, as the line of the step that stands for it.
fn pick(i: usize) -> (Outcome, Vec<Item>) {
    (Outcome::Pick(0), vec![Item { id: i.to_string(), label: String::new(), group: String::new(), key: None, run: Run::Source { source: String::new(), key: String::new() }, also: String::new(), recent: None }])
}

/// One frame of the planner: the keys, the toolbar, the grid or the results, the search field. Returns what `ui::body` returns: a pick of a
/// row, or nothing (PAL-043).
pub(super) fn frame(ui: &mut Ui, open: &mut Open) -> (Outcome, Vec<Item>) {
    let Some(active) = open.step.as_mut() else { return (Outcome::Stay, vec![]) };
    let Some(mut plan) = active.planner.take() else { return (Outcome::Stay, vec![]) };
    let Step::Event { list, .. } = &active.step else { return (Outcome::Stay, vec![]) };
    let id = field_id();
    if !plan.searching {
        ui.memory_mut(|m| m.surrender_focus(id));
    }
    let found = if plan.searching && !open.text.trim().is_empty() { list.search(&open.text) } else { vec![] };
    let mut picked = None;
    let mut back = false;
    match read_keys(ui, &mut plan, list, &mut open.sel, &found) {
        Keyed::Leave => back = true,
        Keyed::EndSearch => {
            plan.searching = false;
            open.text.clear();
        }
        Keyed::Pick(i) => picked = Some(i),
        Keyed::Nothing => {}
    }
    if open.text.is_empty() {
        open.sel = 0;
    }
    toolbar(ui, &mut plan, list.week_monday);
    if found.is_empty() && open.text.trim().is_empty() {
        match grid(ui, &plan, list) {
            Some(Click::Day(d)) => {
                plan.cursor = d;
                plan.sel = plan.events_on(&list.rows, d).first().copied();
            }
            Some(Click::Select(i)) => {
                plan.cursor = list.rows[i].day;
                plan.sel = Some(i);
            }
            Some(Click::Pick(i)) => picked = Some(i),
            None => {}
        }
    } else {
        picked = results(ui, list, &found, open.sel).or(picked);
    }
    let field = egui::TextEdit::singleline(&mut open.text).id(id).hint_text(tr("palette-planner-search")).desired_width(f32::INFINITY).font(FontId::proportional(14.0)).show(ui);
    if plan.searching {
        field.response.request_focus();
    } else if field.response.clicked() || field.response.gained_focus() {
        plan.searching = true;
    }
    theme::hint(ui, tr("palette-planner-keys"));
    if let Some(i) = picked {
        return pick(i);
    }
    if !back {
        active.planner = Some(plan);
    }
    (Outcome::Stay, vec![])
}
