//! The list view of a forge tab (FRG-133, FRG-134, FRG-137): the filter chips, the filter box, the rows of issues, pull requests, commits or runs, the keys
//! `j`, `k`, Enter, `n` and `p`, and the footer with the page, the count, the age of the answer and the refresh button. Nothing waits: a page that has not
//! arrived shows a line of words; what is held stays on screen while a refresh is on its way.

use super::state::{ForgeState, ListData, ListUi};
use super::text::{ago, line};
use super::*;
use crate::theme;
use crate::typed_ahead::{self, After};
use eframe::egui::{self, Align2, Color32, CornerRadius, Key, Modifiers, Rect, RichText, Sense, Ui, Vec2};

/// The height of a row.
const ROW_H: f32 = 26.0;

/// The height of a row, which grows with the text (CFG-100).
pub fn row_h() -> f32 {
    crate::fonts::px(ROW_H)
}
/// The room the title keeps at least before a cell on the right is left out.
const TITLE_MIN: f32 = 200.0;
/// The room between the title and the cell after it.
const TITLE_GAP: f32 = 10.0;

/// The id of the filter box of the view in pane `pane` (a key focuses it).
pub(super) fn filter_id(pane: usize) -> egui::Id {
    egui::Id::unique(("forge-filter-box", pane))
}

/// The rows the filter box leaves of a page: each row is matched as `#id title labels author` with the fuzzy matcher of the notes.
pub fn filter_rows(data: Option<&ListData>, text: &str) -> Vec<Item> {
    let Some(d) = data else { return Vec::new() };
    let q = text.trim();
    d.items
        .iter()
        .filter(|i| {
            let hay = format!("#{} {} {} {} {}", i.id, i.title, i.labels.iter().map(|l| l.name.as_str()).collect::<Vec<_>>().join(" "), i.author, i.head);
            crate::markdown::fuzzy_score(q, &hay).is_some()
        })
        .cloned()
        .collect()
}

/// The words of a state, and the glyph before them.
pub fn state_text(state: ItemState) -> String {
    let (glyph, words) = match state {
        ItemState::Open => ("●", crate::i18n::tr("forge-state-open")),
        ItemState::Closed => ("✓", crate::i18n::tr("forge-state-closed")),
        ItemState::Merged => ("✓", crate::i18n::tr("forge-state-merged")),
        ItemState::Draft => ("○", crate::i18n::tr("forge-state-draft")),
        ItemState::Unknown => ("○", crate::i18n::tr("forge-state-unknown")),
    };
    format!("{glyph} {words}")
}

/// The words of a CI state with its glyph, and the colours of its chip (text, background). None for no result.
pub fn ci_chip(ci: Ci) -> Option<(String, Color32, Color32)> {
    let pal = theme::palette();
    let (glyph, words, fg, bg) = match ci {
        Ci::Passed => ("✓", crate::i18n::tr("forge-ci-passed"), pal.good, pal.good_bg),
        Ci::Failed => ("×", crate::i18n::tr("forge-ci-failed"), pal.link_missing, pal.bad_bg),
        Ci::Pending => ("○", crate::i18n::tr("forge-ci-pending"), pal.warn, pal.warn_bg),
        Ci::Running => ("●", crate::i18n::tr("forge-ci-running"), pal.warn, pal.warn_bg),
        Ci::Cancelled => ("○", crate::i18n::tr("forge-ci-cancelled"), pal.muted, pal.faint_bg),
        Ci::Skipped => ("○", crate::i18n::tr("forge-ci-skipped"), pal.muted, pal.faint_bg),
        Ci::Unknown => ("○", crate::i18n::tr("forge-ci-unknown"), pal.muted, pal.faint_bg),
        Ci::None => return None,
    };
    Some((format!("{glyph} {words}"), fg, bg))
}

/// What the CI chip of a row of a pull request or a commit says on hover, and to a screen reader: the words of its state, "no checks" when the forge has none, and that the
/// state is not loaded yet when it is not known: a row that is not known never claims there is no CI (FRG-230).
pub fn ci_hover(ci: Option<Ci>) -> String {
    match ci {
        None => crate::i18n::tr("forge-ci-hover-unknown"),
        Some(Ci::None) => crate::i18n::tr("forge-ci-hover-none"),
        Some(state) => ci_chip(state).map_or_else(String::new, |(words, _, _)| words),
    }
}

fn state_colour(state: ItemState) -> Color32 {
    let pal = theme::palette();
    match state {
        ItemState::Open => pal.good,
        ItemState::Merged => pal.accent,
        ItemState::Closed | ItemState::Draft | ItemState::Unknown => pal.muted,
    }
}

/// Draws the list of tab `r`: chips, filter box, the rows and the footer.
pub fn show(ui: &mut Ui, st: &mut ForgeState, r: &ForgeRef) {
    let mut u = st.ui_of(r).clone();
    chips(ui, st, r, &mut u);
    let key = ListKey { r: r.clone(), filter: u.filter.clone(), page: u.page() };
    st.want_list(&key);
    let data = st.lists.get(&key).cloned();
    let rows = filter_rows(data.as_ref(), &u.text);
    if st.place.focused {
        keys(ui, &mut u, &rows, data.as_ref().and_then(|d| d.next_page), filter_id(st.place.pane));
    }
    // the page may have changed by a key: the footer and the rows are of the page that is shown now
    let key = ListKey { r: r.clone(), filter: u.filter.clone(), page: u.page() };
    st.want_list(&key);
    let data = st.lists.get(&key).cloned();
    let rows = filter_rows(data.as_ref(), &u.text);
    u.cursor = u.cursor.min(rows.len().saturating_sub(1));
    // the CI of the rows of pull requests and commits comes from the page of runs, shared with the tree (FRG-235); a list of runs that has one going on is asked for again (FRG-232)
    match r.kind {
        ItemKind::Pull | ItemKind::Commit => st.want_runs(&r.account, &r.repo),
        ItemKind::Run if data.as_ref().is_some_and(|d| d.items.iter().any(|i| super::ci::is_live(i.ci))) => st.note_poll(ForgeCommand::List(key.clone())),
        ItemKind::Issue | ItemKind::Run => {}
    }
    egui::Panel::bottom(egui::Id::unique(("forge-footer", st.place.pane, r.account.as_str(), r.repo.as_str(), r.kind))).show(ui, |ui| footer(ui, st, &key, &mut u, data.as_ref()));
    notices(ui, st, &key, data.is_some());
    if data.is_some() && rows.is_empty() {
        // (a page of a list that is filtered here may be empty with more to come, FRG-310)
        let words = match data.as_ref().filter(|d| d.items.is_empty()) {
            Some(d) if d.next_page.is_some() => crate::i18n::tr("forge-page-empty"),
            Some(_) => crate::i18n::tr("forge-nothing-here"),
            None => crate::i18n::tr("forge-no-match"),
        };
        ui.label(RichText::new(words).color(theme::palette().muted));
    }
    if std::mem::take(&mut u.open_cursor) {
        if let Some(i) = rows.get(u.cursor) {
            u.sel = Some(i.id.clone());
        }
    }
    rows_view(ui, st, r, &mut u, &rows);
    if let Some(id) = u.sel.clone() {
        st.want_detail(&ItemKey { r: r.clone(), id });
    }
    *st.ui_of(r) = u;
}

/// The filter chips and the filter box above the rows.
fn chips(ui: &mut Ui, st: &mut ForgeState, r: &ForgeRef, u: &mut ListUi) {
    let has_state = matches!(r.kind, ItemKind::Issue | ItemKind::Pull);
    ui.horizontal_wrapped(|ui| {
        let before = (u.filter.clone(), u.text.clone());
        if has_state {
            for (state, id, words) in [(StateFilter::Open, "open", crate::i18n::tr("forge-chip-open")), (StateFilter::Closed, "closed", crate::i18n::tr("forge-chip-closed")), (StateFilter::All, "all", crate::i18n::tr("forge-chip-all"))] {
                let resp = ui.selectable_label(u.filter.state == state, words);
                st.rects.push((format!("forge:chip:{id}"), resp.rect));
                if resp.clicked() {
                    u.filter.state = state;
                }
            }
            for (on, id, words) in [(0, "mine", crate::i18n::tr("forge-chip-mine")), (1, "assigned", crate::i18n::tr("forge-chip-assigned")), (2, "review", crate::i18n::tr("forge-chip-review"))] {
                if on == 2 && r.kind != ItemKind::Pull {
                    continue;
                }
                let flag = match on {
                    0 => &mut u.filter.mine,
                    1 => &mut u.filter.assigned,
                    _ => &mut u.filter.review,
                };
                let resp = ui.selectable_label(*flag, words);
                st.rects.push((format!("forge:chip:{id}"), resp.rect));
                if resp.clicked() {
                    *flag = !*flag;
                }
            }
            label_menu(ui, st, r, u);
        }
        let hint = if r.kind == ItemKind::Run { crate::i18n::tr("forge-filter-hint-branch") } else { crate::i18n::tr("forge-filter-hint") };
        let resp = ui.add(egui::TextEdit::singleline(&mut u.text).id(filter_id(st.place.pane)).hint_text(hint).desired_width(220.0));
        st.rects.push(("forge:filter".into(), resp.rect));
        if resp.lost_focus() {
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                u.text.clear();
                u.filter.query.clear();
            } else if pressed(ui, Key::Enter) {
                // (consumed: the same key must not also open the row of the cursor)
                // Enter asks the server for this text (the filter's `query`, FRG-133)
                u.filter.query = u.text.trim().to_string();
            }
        }
        if (u.filter.clone(), u.text.clone()) != before {
            u.page = 1;
            u.cursor = 0;
        }
    });
}

/// The menu of labels: the ones the held pages have, each a check that adds it to the filter.
fn label_menu(ui: &mut Ui, st: &mut ForgeState, r: &ForgeRef, u: &mut ListUi) {
    let mut names: Vec<String> = st.lists.iter().filter(|(k, _)| k.r == *r).flat_map(|(_, d)| d.items.iter().flat_map(|i| i.labels.iter().map(|l| l.name.clone()))).collect();
    names.extend(u.filter.labels.iter().cloned());
    names.sort();
    names.dedup();
    names.truncate(60);
    let join_word = match u.filter.label_join {
        LabelJoin::And => crate::i18n::tr("forge-label-word-and"),
        LabelJoin::Or => crate::i18n::tr("forge-label-word-or"),
    };
    let word = format!(" {join_word} ");
    let title = if u.filter.labels.is_empty() { crate::i18n::tr("forge-chip-label") } else { format!("{}: {}", crate::i18n::tr("forge-chip-label"), u.filter.labels.join(&word)) };
    let mut join_rects: Vec<(String, Rect)> = Vec::new();
    let rect = ui
        .menu_button(format!("{title} ▾"), |ui| {
            if names.is_empty() {
                ui.label(RichText::new(crate::i18n::tr("forge-no-labels")).color(theme::palette().muted));
            }
            for n in &names {
                let mut on = u.filter.labels.contains(n);
                let check = ui.checkbox(&mut on, n.as_str());
                join_rects.push((format!("forge:label:{n}"), check.rect));
                if check.changed() {
                    u.filter.labels.retain(|x| x != n);
                    if on {
                        u.filter.labels.push(n.clone());
                    }
                }
            }
            ui.separator();
            for (join, key, text) in [(LabelJoin::Or, "forge:label-join:or", crate::i18n::tr("forge-label-join-or")), (LabelJoin::And, "forge:label-join:and", crate::i18n::tr("forge-label-join-and"))] {
                let r = ui.radio_value(&mut u.filter.label_join, join, text);
                join_rects.push((key.into(), r.rect));
            }
        })
        .response
        .rect;
    st.rects.push(("forge:chip:label".into(), rect));
    st.rects.extend(join_rects);
}

/// `j` and `k` move the row, Enter opens it, `n` and `p` turn the page, `/` goes to the filter box. The keys are read while no text field has the keyboard.
fn keys(ui: &mut Ui, u: &mut ListUi, rows: &[Item], next: Option<u32>, filter: egui::Id) {
    let ctx = ui.ctx().clone();
    if ctx.text_edit_focused() {
        return;
    }
    // one press at a time, in the order pressed (KEY-091); what follows "/" belongs to the filter (KEY-092)
    typed_ahead::in_order(&ctx, || {
        if pressed(ui, Key::Slash) {
            ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t == "/")));
            ctx.memory_mut(|m| m.request_focus(filter));
            return After::Opened;
        }
        row_keys(ui, u, rows, next);
        After::GoOn
    });
}

/// The keys of the rows and the pages, for the one press that is shown.
fn row_keys(ui: &mut Ui, u: &mut ListUi, rows: &[Item], next: Option<u32>) {
    if pressed(ui, Key::J) && u.cursor + 1 < rows.len() {
        u.cursor += 1;
        reveal(u);
    }
    if pressed(ui, Key::K) && u.cursor > 0 {
        u.cursor -= 1;
        reveal(u);
    }
    if pressed(ui, Key::Enter) && !rows.is_empty() {
        u.open_cursor = true;
    }
    if pressed(ui, Key::N) && next.is_some() {
        u.page = u.page() + 1;
        u.cursor = 0;
        u.scroll_to = Some(0.0);
    }
    if pressed(ui, Key::P) && u.page() > 1 {
        u.page = u.page() - 1;
        u.cursor = 0;
        u.scroll_to = Some(0.0);
    }
}

fn pressed(ui: &mut Ui, key: Key) -> bool {
    ui.input_mut(|i| i.consume_key(Modifiers::NONE, key))
}

/// Scrolls so that the row of the cursor is in the view.
fn reveal(u: &mut ListUi) {
    if u.viewport <= 0.0 {
        return;
    }
    let (top, bottom) = (u.cursor as f32 * row_h(), (u.cursor + 1) as f32 * row_h());
    if top < u.offset {
        u.scroll_to = Some(top);
    } else if bottom > u.offset + u.viewport {
        u.scroll_to = Some(bottom - u.viewport);
    }
}

/// The lines above the rows that say how things are: the helper does not run, a request failed, the page has not come.
fn notices(ui: &mut Ui, st: &mut ForgeState, key: &ListKey, have: bool) {
    let pal = theme::palette();
    if !st.running {
        ui.label(RichText::new(crate::i18n::tr("forge-not-running")).color(pal.warn));
    }
    if let Some(line) = st.failure_line(&ForgeCommand::List(key.clone())) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(line).color(pal.link_missing));
            let retry = ui.button(crate::i18n::tr("forge-retry"));
            st.rects.push(("forge:retry".into(), retry.rect));
            if retry.clicked() {
                st.refresh_list(key);
            }
        });
    } else if !have && st.running {
        ui.label(RichText::new(crate::i18n::tr("forge-loading")).color(pal.muted));
    }
}

/// The footer: the pages, the count, how long ago the answer was fetched, a hint when it was stale, and the refresh button.
fn footer(ui: &mut Ui, st: &mut ForgeState, key: &ListKey, u: &mut ListUi, data: Option<&ListData>) {
    let pal = theme::palette();
    ui.horizontal_wrapped(|ui| {
        let prev = ui.add_enabled(u.page() > 1, egui::Button::new("◂"));
        st.rects.push(("forge:prev".into(), prev.rect));
        ui.label(u.page().to_string());
        let next = ui.add_enabled(data.is_some_and(|d| d.next_page.is_some()), egui::Button::new("▸"));
        st.rects.push(("forge:next".into(), next.rect));
        if prev.clicked() || next.clicked() {
            u.page = if next.clicked() { u.page() + 1 } else { u.page() - 1 };
            u.cursor = 0;
            u.scroll_to = Some(0.0);
        }
        if let Some(d) = data {
            let shown = d.items.len().to_string();
            let text = match d.total {
                _ if d.approximate => crate::i18n::tr_args("forge-footer-approx", &[("shown", shown.as_str())]),
                Some(t) => crate::i18n::tr_args("forge-footer-count", &[("shown", shown.as_str()), ("total", t.to_string().as_str())]),
                None => crate::i18n::tr_args("forge-footer-shown", &[("shown", shown.as_str())]),
            };
            ui.label(RichText::new(text).color(pal.muted));
            if d.fetched > 0 {
                let age = ago(st.now, d.fetched);
                ui.label(RichText::new(crate::i18n::tr_args("forge-updated", &[("age", age.as_str())])).color(pal.muted));
            }
            if d.stale {
                ui.label(RichText::new(crate::i18n::tr("forge-stale")).color(pal.warn));
            }
        }
        let refresh = ui.button(crate::i18n::tr("forge-refresh"));
        st.rects.push(("forge:refresh".into(), refresh.rect));
        if refresh.clicked() {
            st.refresh_list(key);
            st.refresh_rows(&key.r);
        }
        super::composer::new_buttons(ui, st, &key.r);
    });
}

/// The rows in a scroll area that draws only the ones in view; the keys of the rows in view are noted for `forge/view` (EXT-304).
fn rows_view(ui: &mut Ui, st: &mut ForgeState, r: &ForgeRef, u: &mut ListUi, rows: &[Item]) {
    // (the rows have no space between them: the scroll area counts a row as its height plus the spacing)
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut area = egui::ScrollArea::vertical().id_salt(("forge-rows", r.account.as_str(), r.repo.as_str(), r.kind)).auto_shrink([false, false]);
    if let Some(offset) = u.scroll_to.take() {
        area = area.vertical_scroll_offset(offset);
    }
    let (cursor, sel, now) = (u.cursor, u.sel.clone(), st.now);
    let mut clicked: Option<usize> = None;
    let mut seen: Vec<String> = Vec::new();
    let mut row_rects: Vec<(String, Rect)> = Vec::new();
    let out = area.show_rows(ui, row_h(), rows.len(), |ui, range| {
        for i in range {
            let item = &rows[i];
            seen.push(r.item_key(&item.id));
            let ci = st.row_ci(r, item);
            let resp = row(ui, item, r.kind, now, sel.as_deref() == Some(item.id.as_str()), cursor == i, ci);
            row_rects.push((format!("forge:row:{}", item.id), resp.rect));
            if resp.clicked() {
                clicked = Some(i);
            }
        }
    });
    st.rects.extend(row_rects);
    u.offset = out.state.clamped_offset().y;
    u.viewport = out.inner_rect.height();
    if let Some(i) = clicked {
        u.cursor = i;
        u.sel = Some(rows[i].id.clone());
    }
    st.note_visible(r.list_key());
    for k in seen {
        st.note_visible(k);
    }
    if let Some(id) = u.sel.clone() {
        st.note_visible(r.item_key(&id));
    }
}

/// Draws a text clipped to a cell, vertically centred.
fn cell(ui: &Ui, rect: Rect, text: &str, size: f32, colour: Color32, mono: bool) {
    let font = if mono { egui::FontId::monospace(size) } else { crate::fonts::font(size) };
    ui.painter().with_clip_rect(rect).text(rect.left_center(), Align2::LEFT_CENTER, text, font, colour);
}

/// Draws the title of a row in one line, ending in "…" where it does not fit (FRG-312); whether it was shortened.
fn title_cell(ui: &Ui, rect: Rect, text: &str, colour: Color32) -> bool {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), theme::body_font(), colour);
    job.wrap = egui::text::TextWrapping { max_width: rect.width(), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = ui.painter().layout_job(job);
    let shortened = galley.elided;
    ui.painter().with_clip_rect(rect).galley(egui::pos2(rect.left(), rect.center().y - galley.size().y / 2.0), galley, colour);
    shortened
}

/// What the pointer on a row says: the whole title where the row shortens it, and the state of the CI of a pull request or a commit.
fn hover_text(kind: ItemKind, shortened: Option<String>, ci: Option<Ci>) -> Option<String> {
    let ci = matches!(kind, ItemKind::Pull | ItemKind::Commit).then(|| ci_hover(ci));
    let lines: Vec<String> = shortened.into_iter().chain(ci).filter(|l| !l.is_empty()).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// A chip: a rounded background with text, `width` wide at `x`.
fn chip(ui: &Ui, rect: Rect, text: &str, fg: Color32, bg: Color32) {
    ui.painter().rect_filled(rect, CornerRadius::same(4), bg);
    cell(ui, rect.shrink2(Vec2::new(5.0, 0.0)), text, 11.5, fg, false);
}

/// One row: the state, the number, the title, and as many cells on the right as the width has room for. `ci` is the state of the row's CI as the window knows it: none when it
/// is not known (no chip, and the hover says it is not loaded yet, never that there is no CI).
fn row(ui: &mut Ui, item: &Item, kind: ItemKind, now: i64, selected: bool, cursor: bool, ci: Option<Ci>) -> egui::Response {
    let pal = theme::palette();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h()), Sense::click());
    crate::clickable::focus_ring(ui, &resp);
    if selected || cursor || resp.hovered() {
        let fill = if selected { pal.bg_active } else { pal.bg_hover };
        ui.painter().rect_filled(rect.shrink2(Vec2::new(0.0, 1.0)), CornerRadius::same(3), fill);
    }
    let mid = rect.center().y;
    let cell_rect = |x: f32, w: f32| Rect::from_min_max(egui::pos2(x, mid - row_h() / 2.0 + 2.0), egui::pos2(x + w, mid + row_h() / 2.0 - 2.0));
    let shown = ci.unwrap_or(Ci::None);
    let mut x = rect.min.x + 6.0;
    match kind {
        ItemKind::Issue | ItemKind::Pull => cell(ui, cell_rect(x, 84.0), &state_text(item.state), 12.5, state_colour(item.state), false),
        ItemKind::Commit => cell(ui, cell_rect(x, 84.0), &item.id.chars().take(7).collect::<String>(), 12.5, pal.muted, true),
        // a run leads with its state (FRG-231)
        ItemKind::Run => {
            if let Some((text, fg, bg)) = ci_chip(shown) {
                chip(ui, cell_rect(x, 84.0), &text, fg, bg);
            }
        }
    }
    x += 88.0;
    if matches!(kind, ItemKind::Issue | ItemKind::Pull) {
        cell(ui, cell_rect(x, 52.0), &format!("#{}", item.id), 12.5, pal.muted, false);
        x += 56.0;
    }
    // the cells on the right, from the right edge: each is left out when the title would get less than its minimum
    let mut right = rect.max.x - 6.0;
    let mut cells: Vec<(f32, Cell)> = Vec::new();
    let wanted: Vec<(f32, Cell)> = if kind == ItemKind::Run {
        vec![(120.0, Cell::Branch), (64.0, Cell::Duration), (104.0, Cell::Time), (84.0, Cell::Author)]
    } else {
        vec![(104.0, Cell::Ci), (92.0, Cell::Comments), (104.0, Cell::Time), (84.0, Cell::Author), (170.0, Cell::Labels)]
    };
    for (w, c) in wanted {
        let needed = match c {
            Cell::Ci => shown != Ci::None,
            Cell::Comments => item.comments > 0,
            Cell::Time => item.updated > 0,
            Cell::Branch => !item.head.is_empty(),
            Cell::Duration => item.duration_s.is_some(),
            Cell::Author | Cell::Labels => true,
        };
        if needed && right - w - x >= TITLE_MIN {
            right -= w + 4.0;
            cells.push((right, c));
        }
    }
    let title = line(&item.title);
    let shortened = title_cell(ui, cell_rect(x, (right - x - TITLE_GAP).max(10.0)), &title, pal.text);
    for (cx, c) in cells {
        match c {
            Cell::Ci => {
                if let Some((text, fg, bg)) = ci_chip(shown) {
                    chip(ui, cell_rect(cx, 100.0), &text, fg, bg);
                }
            }
            Cell::Comments => cell(ui, cell_rect(cx, 88.0), &crate::i18n::tr_count("forge-comments", item.comments as usize), 12.0, pal.muted, false),
            Cell::Time => cell(ui, cell_rect(cx, 100.0), &ago(now, item.updated), 12.0, pal.muted, false),
            Cell::Author => cell(ui, cell_rect(cx, 80.0), &item.author, 12.0, pal.muted, false),
            Cell::Labels => label_chips(ui, cell_rect(cx, 166.0), &item.labels),
            Cell::Branch => cell(ui, cell_rect(cx, 116.0), &item.head, 12.0, pal.muted, true),
            Cell::Duration => cell(ui, cell_rect(cx, 60.0), &super::ci::duration_words(item.duration_s.unwrap_or(0)), 12.0, pal.muted, false),
        }
    }
    let resp = match hover_text(kind, shortened.then_some(title), ci) {
        Some(text) => resp.on_hover_text(text),
        None => resp,
    };
    crate::clickable::pointer(resp)
}

#[derive(Clone, Copy)]
enum Cell {
    Ci,
    Comments,
    Time,
    Author,
    Labels,
    Branch,
    Duration,
}

/// The label chips of a row side by side, as many as the cell has room for.
pub fn label_chips(ui: &Ui, rect: Rect, labels: &[Label]) {
    let pal = theme::palette();
    let mut x = rect.min.x;
    for l in labels {
        let galley = ui.painter().layout_no_wrap(l.name.clone(), theme::mark_font(), pal.text);
        let w = galley.size().x + 10.0;
        if x + w > rect.max.x {
            break;
        }
        let colour = l.colour.map_or(pal.faint_bg, |[r, g, b]| Color32::from_rgb(r, g, b).gamma_multiply(0.35));
        let chip_rect = Rect::from_min_size(egui::pos2(x, rect.min.y + 3.0), Vec2::new(w, rect.height() - 6.0));
        ui.painter().rect_filled(chip_rect, CornerRadius::same(4), colour);
        ui.painter().with_clip_rect(chip_rect).text(chip_rect.left_center() + Vec2::new(5.0, 0.0), Align2::LEFT_CENTER, &l.name, theme::mark_font(), pal.text);
        x += w + 4.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: FRG-312
    #[test]
    fn frg_312_a_long_title_ends_in_an_ellipsis_with_a_gap_before_the_time_and_the_hover_has_all_of_it() {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let long = "A title that goes on and on, far past the room that the row of a narrow list has for it".to_string();
        let item = Item { id: "7".into(), title: long.clone(), updated: 1_000, ..Item::default() };
        let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(600.0, 200.0))), ..Default::default() };
        let mut out = ctx.run_ui(raw, |ui| {
            row(ui, &item, ItemKind::Issue, 1_240, false, false, None);
        });
        out.textures_delta.clear();
        let painted = crate::reader::tests::shapes_text(&out.shapes);
        let at = |text: &str| painted.iter().find(|(t, _)| t == text).unwrap_or_else(|| panic!("{text}: {painted:?}")).1;
        let (title, time) = (at(&long), at(&ago(1_240, 1_000)));
        assert!(title.right() + TITLE_GAP - 2.0 <= time.left(), "{title:?} {time:?}");
        assert_eq!(hover_text(ItemKind::Issue, Some(long.clone()), None), Some(long));
        assert_eq!(hover_text(ItemKind::Issue, None, None), None);
    }
}
