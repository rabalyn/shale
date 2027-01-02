//! The drawing of the views (EXT-570, EXT-571): in a tab the accounts and lists, the entries and the
//! details side by side; in the side bar and in a narrow tab only the pane that has the keyboard.
//! Only the visible rows are drawn.

use super::act::Ask;
use super::edit::Typed;
use super::entry_row::{entry_row, extra_row};
use super::fields;
use super::keys::{Act, ListKeys};
use super::rows::*;
use super::state::{Form, ListsState, Pane};
use super::text;
use super::typed_ahead;
use super::waiting_view::{self, Do};
use crate::i18n::{self, tr, tr_args, tr_count};
use crate::icon_pack::Pack;
use crate::list_model::*;
use eframe::egui::{self, pos2, vec2, Color32, Rect, RichText, Sense, TextStyle, Ui};
use std::sync::Arc;

/// A tab narrower than this shows one pane.
const NARROW_BELOW: f32 = 700.0;
const INDENT: f32 = 16.0;

/// What every part of the drawing needs.
pub(super) struct Env<'a> {
    pub keys: &'a ListKeys,
    pub form: Form,
    pub active: bool,
    pub row_h: f32,
    pub pack: Option<Arc<Pack>>,
}

/// What was clicked, applied after the drawing.
pub(super) enum Click {
    Act(Act),
    /// the sign of an entry, which ticks it off or puts it back
    Tick(String),
    /// an answer below an entry or in the waiting changes
    Do(Do),
    Row(RowId, bool),
    Tree(TreeId),
    Fold(Fold),
    Account(Key),
}

/// Draws the view of `form` and takes its keys when `active`.
pub fn show(ui: &mut Ui, st: &mut ListsState, source: &mut dyn Source, keys: &ListKeys, form: Form, active: bool) -> Vec<Ask> {
    st.update(&*source);
    st.drawn = true;
    st.prepare(form, active);
    #[cfg(test)]
    st.rects.clear();
    let row_h = ui.text_style_height(&TextStyle::Body) + 8.0;
    let mut asks = Vec::new();
    if active {
        asks.extend(take_keys(ui, st, source, keys, form, row_h));
    } else {
        st.place_mut(form).edit.later.clear();
    }
    // the fields say again this frame whether they have the keyboard: one that is not drawn has not
    let edit = &mut st.place_mut(form).edit;
    (edit.add_focused, edit.amount_focused) = (false, false);
    let env = Env { keys, form, active, row_h, pack: source.pack(&st.addon) };
    let mut clicks = Vec::new();
    // (the side bar has a margin of its own)
    let margin = if form == Form::Tab { 6 } else { 0 };
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(margin, 0)).show(ui, |ui| {
        header(ui, st, &env, &mut clicks);
        body(ui, st, &env, &mut clicks);
    });
    for click in clicks {
        asks.extend(run(st, source, &env, click));
    }
    if let Some(list) = st.place(form).list.clone() {
        st.wanted.push(list);
    }
    asks
}

fn run(st: &mut ListsState, source: &mut dyn Source, env: &Env, click: Click) -> Option<Ask> {
    match click {
        Click::Act(act) => return st.apply(env.form, act, source, env.row_h),
        Click::Tick(id) => st.tick_clicked(env.form, id, source),
        Click::Do(what) => st.do_waiting(env.form, what, source),
        Click::Row(id, open) => {
            let section = match &id {
                RowId::Section(key) => st.place(env.form).list.clone().map(|list| Fold::Section(list, key.clone())),
                RowId::Entry(_) | RowId::Extra(..) => None,
            };
            let place = st.place_mut(env.form);
            place.pane = if open && section.is_none() { Pane::Detail } else { Pane::Entries };
            st.choose_row(env.form, id);
            if let Some(fold) = section {
                st.toggle(env.form, fold);
            }
        }
        Click::Tree(id) => {
            let list = matches!(id, TreeId::List(_));
            st.place_mut(env.form).pane = if list { Pane::Entries } else { Pane::Tree };
            st.choose_tree(env.form, id);
        }
        Click::Fold(fold) => st.toggle(env.form, fold),
        Click::Account(key) => source.open_account(&key),
    }
    None
}

/// The keys of this frame, in the order typed. Once one of them gives the keyboard to a text field, everything
/// typed after it is that field's.
fn take_keys(ui: &mut Ui, st: &mut ListsState, source: &mut dyn Source, keys: &ListKeys, form: Form, row_h: f32) -> Vec<Ask> {
    let later = std::mem::take(&mut st.place_mut(form).edit.later);
    ui.input_mut(|i| typed_ahead::put_first(i, later));
    let mut field = fields::pending(st.place(form));
    if let Some(field) = field {
        typed_ahead::focus(ui.ctx(), fields::id_of(form, field));
    }
    field = field.or_else(|| fields::focused(st.place(form)));
    let mut asks = Vec::new();
    loop {
        if let Some(has) = field {
            let Typed::Left(act) = st.field_keys(ui, form, has, keys, source) else { break };
            field = None;
            if let Some(act) = act {
                asks.extend(st.apply(form, act, source, row_h));
            }
            continue;
        }
        if ui.ctx().text_edit_focused() {
            break;
        }
        let Some((at, act)) = ui.input_mut(|i| keys.take_next(i, |_| true)) else { break };
        if matches!(act, Act::NextPane | Act::PrevPane | Act::Back) {
            release_focus(ui);
        }
        asks.extend(st.apply(form, act, source, row_h));
        field = fields::pending(st.place(form));
        if let Some(field) = field {
            typed_ahead::hand_over(ui.ctx(), fields::id_of(form, field), at);
        }
    }
    asks
}

/// Takes egui's own focus away, so that Enter does not also press a button.
pub(super) fn release_focus(ui: &Ui) {
    ui.ctx().memory_mut(|m| {
        if let Some(id) = m.focused() {
            m.surrender_focus(id);
        }
        m.move_focus(egui::FocusDirection::None);
    });
}

/// A count as the person's language writes it.
fn number(count: usize) -> String {
    i18n::decimal(&count.to_string())
}

pub(super) fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).text_style(TextStyle::Small).color(crate::theme::palette().muted)
}

pub(super) fn button(ui: &mut Ui, st: &mut ListsState, env: &Env, words: String, act: Act, clicks: &mut Vec<Click>) {
    let resp = ui.button(env.keys.labelled(&words, act));
    st.note(|| act.id().to_string(), resp.rect);
    if crate::clickable::pointer(resp).clicked() {
        clicks.push(Click::Act(act));
    }
}

fn header(ui: &mut Ui, st: &mut ListsState, env: &Env, clicks: &mut Vec<Click>) {
    let place = st.place(env.form);
    let shown = place.list.as_ref().and_then(|r| account(&st.accounts, &r.key).and_then(|a| list_in(a, &r.list)));
    let title = shown.map(|(_, l)| text::name(&l.name)).unwrap_or_else(|| tr("shared-lists-title"));
    let open = place.content().map(|c| c.entries.iter().filter(|e| state_of(e) != State::Done).count());
    let has_address = st.address(env.form).is_some();
    let refused = st.refused(env.form);
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::Label::new(RichText::new(title).text_style(TextStyle::Heading)).truncate());
        if let Some(open) = open {
            ui.label(small(tr_count("shared-lists-open-count", open)));
        }
        if env.form == Form::Side {
            button(ui, st, env, tr("shared-lists-lists"), Act::Lists, clicks);
        }
        button(ui, st, env, tr("shared-lists-refresh"), Act::Refresh, clicks);
        fields::buttons(ui, st, env, clicks);
        if has_address {
            button(ui, st, env, tr("shared-lists-open-page"), Act::OpenPage, clicks);
        }
        if let Some(key) = refused {
            let resp = ui.button(env.keys.labelled(&tr("shared-lists-open-account"), Act::Account));
            st.note(|| Act::Account.id().to_string(), resp.rect);
            if crate::clickable::pointer(resp).clicked() {
                clicks.push(Click::Account(key));
            }
        }
    });
    filter_box(ui, st, env);
    legend(ui, env);
    status(ui, st, env, clicks);
    fields::head_notes(ui, st, env);
    ui.separator();
}

fn filter_box(ui: &mut Ui, st: &mut ListsState, env: &Env) {
    let id = egui::Id::unique(("shared-lists-filter", env.form));
    let hint = env.keys.labelled(&tr("shared-lists-filter"), Act::Filter);
    let place = st.place_mut(env.form);
    let resp = ui.add(egui::TextEdit::singleline(&mut place.filter).id(id).hint_text(hint).desired_width(f32::INFINITY));
    if std::mem::take(&mut place.focus_filter) {
        resp.request_focus();
    }
    place.filter_focused = env.active && resp.has_focus();
    let (changed, rect) = (resp.changed(), resp.rect);
    st.note(|| "filter".to_string(), rect);
    if changed {
        st.moved(env.form);
    }
}

/// The keys that move in the view and have no button, in words; Home, End and the pages are left to the key settings.
fn legend(ui: &mut Ui, env: &Env) {
    let acts: &[Act] = match env.form {
        Form::Tab => &[Act::Up, Act::Down, Act::NextSection, Act::Fold, Act::Open, Act::Filter, Act::NextPane, Act::Lists, Act::Back],
        Form::Side => &[Act::Up, Act::Down, Act::Open, Act::Filter, Act::NextPane, Act::Back],
    };
    let parts: Vec<String> = acts.iter().filter_map(|a| env.keys.hint(*a).map(|k| format!("{k} {}", a.words()))).collect();
    ui.add(egui::Label::new(small(parts.join(" · "))).wrap());
}

/// The time of the last good reading, the reason of a failure, and that something is new.
fn status(ui: &mut Ui, st: &mut ListsState, env: &Env, clicks: &mut Vec<Click>) {
    let place = st.place(env.form);
    let found = place.list.as_ref().and_then(|r| account(&st.accounts, &r.key).map(|a| (a, list_in(a, &r.list))));
    let read_at = found.as_ref().and_then(|(a, l)| l.and_then(|(_, l)| l.read_at).or(a.read_at));
    let reading = found.as_ref().is_some_and(|(a, _)| a.reading);
    let failure = place.content().and(st.failure(env.form));
    let waiting = place.waiting;
    ui.horizontal_wrapped(|ui| {
        if let Some(at) = read_at {
            ui.label(small(tr_args("shared-lists-read-at", &[("time", &text::when(at))])));
        }
        if reading {
            ui.label(small(tr("shared-lists-reading")));
        }
    });
    if let Some(why) = failure {
        let words = format!("{} {}", tr("shared-lists-could-not-read"), text::why(&why));
        ui.add(egui::Label::new(RichText::new(words).color(crate::theme::palette().link_missing)).wrap());
    }
    if waiting {
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("shared-lists-new-data"));
            button(ui, st, env, tr("shared-lists-show-new"), Act::Refresh, clicks);
        });
    }
}

fn body(ui: &mut Ui, st: &mut ListsState, env: &Env, clicks: &mut Vec<Click>) {
    if st.place(env.form).edit.waiting {
        waiting_view::show(ui, st, env, clicks);
        return;
    }
    let pane = st.place(env.form).pane;
    if env.form == Form::Side || ui.available_width() < NARROW_BELOW {
        match pane {
            Pane::Tree => tree_pane(ui, st, env, clicks),
            Pane::Entries => entries_pane(ui, st, env, clicks),
            Pane::Detail => detail_pane(ui, st, env),
        }
        return;
    }
    let width = ui.available_width();
    egui::Panel::left(egui::Id::unique(("shared-lists-tree", env.form))).resizable(true).default_size(width * 0.22).show(ui, |ui| tree_pane(ui, st, env, clicks));
    egui::Panel::right(egui::Id::unique(("shared-lists-detail", env.form))).resizable(true).default_size(width * 0.3).show(ui, |ui| detail_pane(ui, st, env));
    entries_pane(ui, st, env, clicks);
}

/// The offset that keeps the row `at` in view.
fn revealed(at: usize, row_h: f32, offset: f32, viewport: f32) -> f32 {
    let top = at as f32 * row_h;
    if top < offset {
        top
    } else if viewport > 0.0 && top + row_h > offset + viewport {
        top + row_h - viewport
    } else {
        offset
    }
}

/// A row: its fill when chosen, and an outline when the keyboard is on it.
pub(super) fn row_frame(ui: &mut Ui, env: &Env, chosen: bool, focused: bool) -> (Rect, egui::Response) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), env.row_h), Sense::click());
    let palette = crate::theme::palette();
    if chosen {
        ui.painter().rect_filled(rect, 4.0, palette.bg_active);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, palette.bg_hover);
    }
    if chosen && focused && env.active {
        ui.painter().rect_stroke(rect, 4.0, egui::Stroke::new(2.0, palette.accent), egui::StrokeKind::Inside);
    }
    (rect, crate::clickable::pointer(resp))
}

/// `text` from `x` on in one line of at most `width`; gives the width used.
pub(super) fn line(ui: &Ui, rect: Rect, x: f32, width: f32, text: &str, colour: Color32) -> f32 {
    let font = TextStyle::Body.resolve(ui.style());
    let Some(galley) = crate::tree_kit::elided(ui.painter(), text, font, colour, width) else { return 0.0 };
    let size = galley.size();
    ui.painter().galley(pos2(x, rect.center().y - size.y / 2.0), galley, colour);
    size.x
}

struct TreeDraw {
    id: TreeId,
    depth: usize,
    folded: Option<bool>,
    words: String,
}

fn tree_words(accounts: &[Arc<Account>], row: &TreeRow) -> String {
    let (a, g, l) = row.at;
    let account = &accounts[a];
    match row.id {
        TreeId::Account(_) => format!("{} ({})", text::name(&account.name), text::clean(&account.source)),
        TreeId::Group(..) => text::name(&account.groups[g].name),
        TreeId::List(_) => {
            let list = &account.groups[g].lists[l];
            match &list.content {
                Some(c) => format!("{} ({})", text::name(&list.name), number(c.entries.iter().filter(|e| state_of(e) != State::Done).count())),
                None => text::name(&list.name),
            }
        }
    }
}

/// What could not be read of the accounts and groups, each with its reason.
fn failures(accounts: &[Arc<Account>]) -> Vec<String> {
    let said = |name: &str, why: &Option<Why>| why.as_ref().map(|w| format!("{}: {}", text::name(name), text::why(w)));
    let mut all = Vec::new();
    for account in accounts {
        all.extend(said(&account.name, &account.failed));
        all.extend(account.groups.iter().filter_map(|g| said(&g.name, &g.failed)));
    }
    all
}

fn tree_pane(ui: &mut Ui, st: &mut ListsState, env: &Env, clicks: &mut Vec<Click>) {
    let failed = failures(&st.accounts);
    if !failed.is_empty() {
        egui::Panel::bottom(egui::Id::unique(("shared-lists-failures", env.form))).show(ui, |ui| {
            for words in &failed {
                ui.add(egui::Label::new(small(words.as_str())).wrap());
            }
        });
    }
    let rows = tree_rows(&st.accounts, &st.folded);
    let at = st.tree_at(env.form, &rows);
    let place = st.place_mut(env.form);
    let mut area = egui::ScrollArea::vertical().id_salt(("shared-lists-tree-rows", env.form)).auto_shrink([false, false]);
    if std::mem::take(&mut place.tree_reveal) {
        area = area.vertical_scroll_offset(revealed(at, env.row_h, place.tree_offset, place.tree_viewport));
    }
    let focused = place.pane == Pane::Tree;
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut rects = Vec::new();
    let out = area.show_rows(ui, env.row_h, rows.len(), |ui, range| {
        for i in range {
            let row = &rows[i];
            let draw = TreeDraw { id: row.id.clone(), depth: row.depth, folded: row.folded, words: tree_words(&st.accounts, row) };
            rects.push((format!("tree:{i}"), tree_row(ui, env, draw, i == at, focused, clicks)));
        }
    });
    let place = st.place_mut(env.form);
    place.tree_offset = out.state.clamped_offset().y;
    place.tree_viewport = out.inner_rect.height();
    rects.into_iter().for_each(|(name, rect)| st.note(|| name, rect));
}

fn tree_row(ui: &mut Ui, env: &Env, draw: TreeDraw, chosen: bool, focused: bool, clicks: &mut Vec<Click>) -> Rect {
    let (rect, resp) = row_frame(ui, env, chosen, focused);
    let colour = crate::theme::palette().text;
    let mut x = rect.left() + 4.0 + draw.depth as f32 * INDENT;
    if let Some(folded) = draw.folded {
        line(ui, rect, x, INDENT, if folded { "▸" } else { "▾" }, colour);
    }
    x += INDENT;
    line(ui, rect, x, rect.right() - x - 4.0, &draw.words, colour);
    let label = draw.words.clone();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, label.clone()));
    if resp.clicked() {
        match (&draw.id, draw.folded) {
            (TreeId::Account(key), Some(_)) => clicks.push(Click::Fold(Fold::Account(key.clone()))),
            (TreeId::Group(key, id), Some(_)) => clicks.push(Click::Fold(Fold::Group(key.clone(), id.clone()))),
            _ => clicks.push(Click::Tree(draw.id.clone())),
        }
    }
    rect
}

/// The sentence that stands in place of the entries, if one does: loading, never read, empty,
/// failed and "nothing matches" are five different ones.
fn sentence(st: &ListsState, form: Form) -> Option<String> {
    let place = st.place(form);
    if let Some(content) = place.content() {
        if content.entries.is_empty() && content.more == 0 {
            return Some(tr("shared-lists-empty"));
        }
        return (place.rows.is_empty() && !place.filter.is_empty()).then(|| tr("shared-lists-nothing-matches"));
    }
    if st.accounts.is_empty() {
        return Some(tr("shared-lists-no-account"));
    }
    let own = place.list.as_ref().and_then(|r| account(&st.accounts, &r.key));
    let reading = own.map_or_else(|| st.accounts.iter().any(|a| a.reading), |a| a.reading);
    if reading {
        return Some(tr("shared-lists-loading"));
    }
    let failure = st.failure(form).or_else(|| st.accounts.iter().find_map(|a| a.failed.clone().or_else(|| a.groups.iter().find_map(|g| g.failed.clone()))));
    if let Some(why) = failure {
        return Some(format!("{} {}", tr("shared-lists-could-not-read"), text::why(&why)));
    }
    let read = own.is_none() && st.accounts.iter().all(|a| a.read_at.is_some());
    Some(if read { tr("shared-lists-no-lists") } else { tr("shared-lists-never-read") })
}

/// One row of the entries as the drawing needs it.
enum Drawn {
    Section(SectionKey, String, usize, bool),
    Entry(Box<Entry>),
    Extra(Extra),
}

/// Says that entries are missing here, whatever else the pane says.
fn more_line(ui: &mut Ui, st: &mut ListsState, env: &Env) {
    let more = st.place(env.form).content().map_or(0, |c| c.more);
    if more > 0 {
        let count = usize::try_from(more).unwrap_or(usize::MAX);
        egui::Panel::bottom(egui::Id::unique(("shared-lists-more", env.form))).show(ui, |ui| ui.label(small(tr_count("shared-lists-more", count))));
    }
}

fn entries_pane(ui: &mut Ui, st: &mut ListsState, env: &Env, clicks: &mut Vec<Click>) {
    more_line(ui, st, env);
    fields::add_line(ui, st, env);
    if let Some(words) = sentence(st, env.form) {
        let resp = ui.add(egui::Label::new(words).wrap());
        st.note(|| "sentence".to_string(), resp.rect);
        if !st.place(env.form).filter.is_empty() {
            button(ui, st, env, tr("shared-lists-clear-filter"), Act::Back, clicks);
        }
        return;
    }
    entry_list(ui, st, env, clicks);
}

fn entry_list(ui: &mut Ui, st: &mut ListsState, env: &Env, clicks: &mut Vec<Click>) {
    let place = st.place_mut(env.form);
    let mut area = egui::ScrollArea::vertical().id_salt(("shared-lists-entries", env.form)).auto_shrink([false, false]);
    if std::mem::take(&mut place.reveal) {
        area = area.vertical_scroll_offset(revealed(place.cursor.at, env.row_h, place.offset, place.viewport));
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let place = st.place(env.form);
    let (at, focused, total) = (place.cursor.at, place.pane == Pane::Entries, place.rows.len());
    let mut rects = Vec::new();
    let out = area.show_rows(ui, env.row_h, total, |ui, range| {
        for i in range {
            let place = st.place(env.form);
            let Some(row) = place.rows.get(i) else { continue };
            let drawn = match row {
                Row::Section { key, count, folded } => Some(Drawn::Section(key.clone(), section_name(place.content(), key), *count, *folded)),
                Row::Entry { at, .. } => place.content().and_then(|c| c.entries.get(*at)).cloned().map(|e| Drawn::Entry(Box::new(e))),
                Row::Extra { line, .. } => Some(Drawn::Extra(line.clone())),
            };
            match drawn {
                Some(Drawn::Section(key, name, count, folded)) => {
                    let rect = section_row(ui, env, (&key, &name, count, folded), i == at, focused, clicks);
                    rects.push((format!("section:{name}"), rect));
                }
                Some(Drawn::Entry(entry)) => {
                    let rect = entry_row(ui, st, env, &entry, (i == at, focused), clicks);
                    rects.push((format!("entry:{}", entry.id), rect));
                }
                Some(Drawn::Extra(line)) => {
                    let rect = extra_row(ui, env, &line, (i == at, focused), clicks);
                    rects.push((format!("extra:{i}"), rect));
                }
                None => {}
            }
        }
    });
    let (offset, viewport) = (out.state.clamped_offset().y, out.inner_rect.height());
    let place = st.place_mut(env.form);
    place.offset = offset;
    place.viewport = viewport;
    rects.into_iter().for_each(|(name, rect)| st.note(|| name, rect));
}

fn section_name(content: Option<&Content>, key: &SectionKey) -> String {
    match key {
        SectionKey::Named(id) => content.and_then(|c| c.sections.iter().find(|s| s.id == *id)).map(|s| text::name(&s.name)).unwrap_or_default(),
        SectionKey::Unnamed => tr("shared-lists-no-section"),
        SectionKey::Done => tr("shared-lists-done-section"),
    }
}

fn section_row(ui: &mut Ui, env: &Env, section: (&SectionKey, &str, usize, bool), chosen: bool, focused: bool, clicks: &mut Vec<Click>) -> Rect {
    let (key, name, count, folded) = section;
    let (rect, resp) = row_frame(ui, env, chosen, focused);
    let count = number(count);
    let words = format!("{} {name} ({count})", if folded { "▸" } else { "▾" });
    line(ui, rect, rect.left() + 4.0, rect.width() - 8.0, &words, crate::theme::palette().text_strong);
    let state = if folded { tr("shared-lists-folded") } else { tr("shared-lists-unfolded") };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, format!("{name}, {count}, {state}")));
    if resp.clicked() {
        clicks.push(Click::Row(RowId::Section(key.clone()), false));
    }
    rect
}

/// The lines of the details of one entry.
fn detail_lines(content: &Content, entry: &Entry) -> Vec<String> {
    let mut lines = vec![tr_args("shared-lists-state", &[("state", &text::state(state_of(entry)))])];
    if let Some(pending) = &entry.pending {
        lines.push(format!("{}: {}", text::status(&pending.status), super::conflict::value(&pending.wanted)));
    }
    if let Some(amount) = &entry.amount {
        let shown = text::amount(amount);
        let raw = text::clean(&amount.raw);
        if !shown.is_empty() {
            lines.push(tr_args("shared-lists-amount", &[("amount", &shown)]));
        }
        if raw != shown && !raw.is_empty() {
            lines.push(tr_args("shared-lists-amount-raw", &[("amount", &raw)]));
        }
    }
    let section = entry.section.as_deref().and_then(|id| content.sections.iter().find(|s| s.id == id));
    let section = section.map_or_else(|| tr("shared-lists-no-section"), |s| text::name(&s.name));
    lines.push(tr_args("shared-lists-section", &[("section", &section)]));
    let picture = entry.picture.as_deref().map(text::clean).filter(|p| !p.is_empty());
    if let Some(picture) = picture {
        lines.push(tr_args("shared-lists-picture", &[("picture", &picture)]));
    }
    if let Some(who) = entry.added_by.as_deref().filter(|who| !text::clean(who).is_empty()) {
        lines.push(text::added_by(who));
    }
    if let Some(at) = entry.added_at {
        lines.push(tr_args("shared-lists-added-at", &[("time", &text::when(at))]));
    }
    if let Some(at) = entry.done_at {
        lines.push(tr_args("shared-lists-done-at", &[("time", &text::when(at))]));
    }
    lines
}

fn detail_pane(ui: &mut Ui, st: &mut ListsState, env: &Env) {
    let place = st.place_mut(env.form);
    let mut area = egui::ScrollArea::vertical().id_salt(("shared-lists-detail-text", env.form)).auto_shrink([false, false]);
    if let Some(to) = place.detail_to.take() {
        area = area.vertical_scroll_offset(to);
    }
    let focused = place.pane == Pane::Detail && env.active;
    let place = st.place(env.form);
    let found = place.entry().zip(place.content());
    let out = area.show(ui, |ui| {
        let Some((entry, content)) = found else {
            ui.add(egui::Label::new(small(tr("shared-lists-no-entry"))).wrap());
            return None;
        };
        let title = RichText::new(text::name(&entry.name)).text_style(TextStyle::Heading);
        let rect = ui.add(egui::Label::new(title).wrap()).rect;
        for words in detail_lines(content, entry) {
            ui.add(egui::Label::new(words).wrap());
        }
        Some(rect)
    });
    if focused {
        let stroke = egui::Stroke::new(2.0, crate::theme::palette().accent);
        ui.painter().rect_stroke(out.inner_rect, 4.0, stroke, egui::StrokeKind::Inside);
    }
    let (offset, title) = (out.state.clamped_offset().y, out.inner);
    st.place_mut(env.form).detail_offset = offset;
    if let Some(rect) = title {
        st.note(|| "detail".to_string(), rect);
    }
}
