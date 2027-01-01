//! The search of the left sidebar (Ctrl+Shift+F, NAV-004, NAV-007…NAV-009): the second view of
//! the one search engine of `search_all` (NAV-022). It asks the same question as the `Space f g`
//! picker, with more lines per note ([`Query::sidebar`]), and lists the groups Notes, Mail and
//! Posts with their counts, the lines of a note under the note. The keyboard reaches every hit.

use crate::app::{muted, Action, ShaleApp};
use crate::keys::{Action as KeyAction, Scope};
use crate::search_all::{self, Ask, Ctx, Query, Refreshed, Request, Results, Slot, Start};
use crate::search_render::Look;
use crate::search_sources::{self, Bar};
use crate::theme;
use eframe::egui::{self, CornerRadius, Key, Modifiers, Sense, Ui};
use std::path::Path;

/// The hint under an empty list: the search failed because of an error in Shale (CRASH-012), nothing was found, or nothing was asked yet.
fn empty_list_hint(results: &Results) -> String {
    if results.failed() {
        crate::i18n::tr("search-failed-list")
    } else if results.is_made() {
        "Nothing found".to_string()
    } else {
        String::new()
    }
}

/// The search box of the left sidebar, the list it made and the keyboard state of the list.
#[derive(Default)]
pub struct SearchBox {
    pub query: String,
    /// the hits of `query` (NAV-024: made again when the typing has settled or the vault changed)
    results: Results,
    /// the check of the text, made again only when the text changes (QUERY-013)
    check: search_all::query::Cache,
    /// the selected hit while the list is browsed with the keyboard (an index into the hits)
    pub sel: Option<usize>,
    /// the hit chosen with the list keys while the box still has the keyboard (NAV-077): Enter opens it
    pub box_sel: Option<usize>,
    /// scroll the selected hit into view on the next frame
    pub(crate) scroll: bool,
    /// focus the search box (and select its text) in the next frame
    pub focus: bool,
    /// Enter was pressed in the box while the list was on its way: select its first hit when it is in
    enter_wanted: bool,
    /// the solo of the count buttons (NAV-052); the default selection is in the settings
    pub filter: search_sources::Filter,
    /// the filter form under the box (the ⚙ button, QUERY-027) and whether it is open
    pub form: crate::search_form::State,
    pub form_open: bool,
}

impl SearchBox {
    /// The query the list on show was made for (tests wait for it: a debounced query is no job of the worker, #659).
    #[cfg(test)]
    pub(crate) fn listed_for(&self) -> Option<&str> {
        self.results.made_for_text()
    }

    /// The hits now listed (tests).
    #[cfg(test)]
    pub fn listed(&self) -> &[crate::picker::Hit] {
        self.results.hits()
    }
}

/// A clickable block of the list: a rounded box with the muted background of the sidebar's rows.
fn row(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) -> egui::Response {
    let resp = egui::Frame::new().fill(theme::palette().bg_primary).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::symmetric(6, 3)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        contents(ui);
    });
    crate::clickable::button_like(ui, resp.response.interact(Sense::click()))
}

/// The name of a note as the heading of its lines.
fn note_name(ui: &mut Ui, v: &crate::vault::Vault, rel: &Path) -> egui::Response {
    let name = v.file(rel).map(|f| f.display_name()).unwrap_or_default();
    crate::clickable::clickable(ui, egui::Label::new(egui::RichText::new(name).color(theme::palette().text_strong)))
}

/// The frame around the hit that has the keyboard.
fn mark(ui: &Ui, rect: egui::Rect) {
    ui.painter().rect_stroke(rect.expand(1.0), CornerRadius::same(4), egui::Stroke::new(1.5, theme::palette().accent), egui::StrokeKind::Outside);
}

/// The "Show in graph" button next to the gear: greyed with its reason while the term cannot be a graph's (Mail, Posts or Chat soloed or in the prefix make no nodes, NAV-082).
fn graph_button(ui: &mut egui::Ui, shown: &Result<crate::graph::search::Term, crate::graph::search::Refused>, graphable: bool) -> egui::Response {
    let tip = match shown {
        Ok(_) => crate::i18n::tr("search-show-in-graph-tip"),
        Err(why) => why.message(),
    };
    ui.add_enabled(graphable && shown.is_ok(), egui::Button::new(crate::i18n::tr("search-show-in-graph"))).on_hover_text(tip.clone()).on_disabled_hover_text(tip)
}

impl ShaleApp {
    /// Ctrl+Shift+F: the focus goes into the box, with the old search selected (type to replace it, or press an arrow key to change it).
    fn take_search_focus(&mut self, ui: &mut Ui, id: egui::Id) {
        if std::mem::take(&mut self.search.focus) {
            crate::field_select::select_all(ui.ctx(), id, self.search.query.chars().count());
            // what is typed behind the key waits for the box (KEY-092); a box that has the keyboard already needs none
            if !ui.ctx().memory(|m| m.has_focus(id)) {
                crate::typed_ahead::opened(ui.ctx());
            }
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
    }

    /// The term of "Show in graph" (the text and the tab that is soloed, NAV-082; the check is the one of the text box) and whether the text may be sent at all.
    fn graph_term(&mut self, prefixes: crate::search_sources::Prefixes) -> (Result<crate::graph::search::Term, crate::graph::search::Refused>, bool) {
        let checked = self.search.check.get(&self.search.query, prefixes);
        let graphable = !self.search.query.trim().is_empty() && checked.error().is_none();
        (crate::graph::search::Term::from_checked(checked, self.search.filter.solo), graphable)
    }

    /// A click on "Show in graph" asks the window for a graph view of the term.
    fn ask_graph(&mut self, graph: &egui::Response, shown: Result<crate::graph::search::Term, crate::graph::search::Refused>) {
        if graph.clicked() {
            if let Ok(term) = shown {
                self.actions.push(Action::ShowInGraph(term));
            }
        }
    }
}

impl ShaleApp {
    /// Are the lines of notes that the search found drawn rendered now (NAV-058)? The setting
    /// `search.hit_display` says; "follow the editor" is rendered when the Markdown preview is on or
    /// the note in view is in the reading view.
    pub(crate) fn search_rendered(&self) -> bool {
        let reading = self.tabbar.tabs.get(self.tabbar.active).is_some_and(|t| t.reading && matches!(t.view, crate::app::View::Note(_)));
        self.cfg.search.display().rendered(self.cfg.live_preview, reading)
    }

    pub(crate) fn search_panel(&mut self, ui: &mut Ui) {
        ui.label(egui::RichText::new("Search").color(theme::palette().muted));
        let id = egui::Id::unique("search-input");
        self.take_search_focus(ui, id);
        // ↓ in the box goes into the result list (checked before the box sees the key)
        let box_focused = ui.ctx().memory(|m| m.has_focus(id));
        let down_from_box = box_focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown));
        // the keys of the list windows (Ctrl+J / Ctrl+K) choose a hit with the keyboard staying in the box (NAV-077)
        let (box_next, box_prev) = if box_focused { ui.input_mut(|i| (self.keymap.take(i, KeyAction::ListNext), self.keymap.take(i, KeyAction::ListPrev))) } else { (false, false) };
        // Tab / Shift+Tab choose the source (NAV-055), in the box and while the list is browsed. They are
        // taken before the box is drawn: egui moves the focus on Tab, and the box must not get it.
        // (A selection means the last frame ended with no widget focused, so what has the focus now
        // got it from this Tab: it is taken away again below.)
        let browsing = self.search.sel.is_some();
        let step = if box_focused || browsing { ui.input_mut(|i| (self.keymap.take(i, KeyAction::HitSourcePrev), self.keymap.take(i, KeyAction::HitSourceNext))) } else { (false, false) };
        let tabbed = step.0 || step.1;
        // (the text box underlines what is wrong with the query, QUERY-008)
        // (laid out from the right: the ⚙ button first, then the box takes what is left, in this frame, NAV-079)
        // (the text and the tab that is soloed make the term of "Show in graph", NAV-082; the check is the one of the text box)
        let prefixes = self.cfg.search.prefixes();
        let (shown, graphable) = self.graph_term(prefixes);
        let (r, gear, graph) = ui
            .horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let gear = ui.add(egui::Button::new("⚙").selected(self.search.form_open)).on_hover_text("Filter form");
                    // (greyed with its reason while Mail, Posts or Chat is soloed or in the prefix: they make no nodes)
                    let graph = graph_button(ui, &shown, graphable);
                    let mut layouter = search_sources::error_layouter(&mut self.search.check, self.cfg.search.prefixes(), None);
                    let r = ui.add(egui::TextEdit::singleline(&mut self.search.query).id(id).hint_text("Search notes, mail and posts…").desired_width(ui.available_width()).lock_focus(true).layouter(&mut layouter));
                    (r, gear, graph)
                })
                .inner
            })
            .inner;
        self.ask_graph(&graph, shown);
        // (the key of the form works in the box, and while the form is open)
        let form_key = (box_focused || self.search.form_open) && ui.input_mut(|i| self.keymap.take(i, KeyAction::HitForm));
        if gear.clicked() || form_key {
            self.search.form_open = !self.search.form_open;
            if self.search.form_open {
                self.search.form.focus();
            }
        }
        if tabbed && !box_focused {
            if let Some(grabbed) = ui.ctx().memory(|m| m.focused()) {
                ui.ctx().memory_mut(|m| m.surrender_focus(grabbed));
            }
        } else if r.changed() || r.has_focus() {
            self.search.sel = None;
        }
        if r.changed() {
            self.search.enter_wanted = false;
        }
        let enter_from_box = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        // Enter with a hit chosen from the box opens that hit (NAV-077)
        let enter_open = if enter_from_box { self.search.box_sel.take() } else { None };
        if r.changed() || !(r.has_focus() || enter_from_box) {
            self.search.box_sel = None;
        }
        // (an empty box keeps the keyboard when nothing else wants it: never from another field, and never while a dialog is open, NAV-082)
        if self.search.query.is_empty() && !r.has_focus() && self.search.sel.is_none() && self.modal.is_none() && ui.memory(|m| m.focused().is_none()) {
            r.request_focus();
        }
        ui.add_space(6.0);
        let Some(v) = self.vault.as_ref() else { return };
        let data = Ctx { vault: v, mail: self.mail.index(), posts: &self.social.index, chat: Some(&self.chat) };
        // the same engine as the picker; Enter in the box makes the list of what is typed now, and
        // an emptied box empties the list at once
        let typed = !self.search.query.trim().is_empty();
        let prefixed = prefixes.parse(&self.search.query).prefix.is_some();
        let available = Bar::available(data.mail.is_some(), data.chat_open());
        if !prefixed && tabbed {
            self.search.filter.step(step.1, &available);
        }
        let query = &self.search.query;
        let checked = self.search.check.get(query, prefixes);
        let ask = search_all::note_drawn(Query::sidebar(query).with_sources(prefixes, self.search.filter.shown(self.cfg.search.selection())).with_checked(checked));
        let worker = &mut self.search_worker;
        let listed = ask.listed();
        let by = Ask { slot: Slot::SIDEBAR, text: query, stamp: data.stamp(), debounced: typed, now: enter_from_box, listed: ask.listed(), blank: ask.is_blank(), invalid: checked.error().is_some() };
        let refreshed = self.search.results.refresh(worker, &by, |w| Start::Queued(w.submit(Slot::SIDEBAR, Request::new(&data, &ask))));
        if matches!(refreshed, Refreshed::Waits | Refreshed::Relisted) {
            ui.ctx().request_repaint_after(search_all::DEBOUNCE);
        }
        let relisted = refreshed == Refreshed::Relisted;
        if relisted {
            self.search.box_sel = None;
        }
        let before = self.search.filter;
        let bar =
            Bar { counts: self.search.results.counts(), limit: search_all::SIDEBAR_GROUP_LIMIT, mail_open: data.mail.is_some(), chat_open: data.chat_open(), listed: ask.listed(), prefixed, searching: self.search.results.is_pending() };
        let save = search_sources::bar(ui, &bar, &mut self.search.filter, &mut self.cfg.search);
        let skipped: Vec<String> = self.search.results.skipped(ask.listed()).map(search_all::Skipped::message).collect();
        search_sources::notices(ui, checked.error(), &skipped, self.search.results.stopped_early());
        if save || self.search.filter != before {
            // the list of the new sources, in the next frame
            ui.ctx().request_repaint();
        }
        let mut save = save;
        if self.search.form_open {
            let count = self.search.results.counts().map(|c| c.matches_text(listed, search_all::SIDEBAR_GROUP_LIMIT));
            let mut opts = crate::search_form::Opts { vault: v, worker: &mut self.search_worker, prefixes, host_box: true, count: count.as_deref() };
            let changed = crate::search_form::show(ui, &mut self.search.form, &mut self.search.query, &mut self.search.check, &mut self.cfg.search.advanced, None, &mut opts);
            save |= changed.advanced;
            if changed.query {
                // what the form wrote is searched like what was typed: when the typing has settled
                self.search.enter_wanted = false;
                self.search.sel = None;
                ui.ctx().request_repaint();
            }
        }
        let hits = self.search.results.hits();
        if relisted && self.search.sel.is_some() {
            // browsing: the first hit of the other list
            self.search.sel = Some(0);
            self.search.scroll = true;
        }
        // Enter in the box browses the list of what is typed: when it is still on its way from the
        // worker, the first hit is selected when it arrives
        self.search.enter_wanted |= enter_from_box && enter_open.is_none();
        let enter_ready = self.search.enter_wanted && !self.search.results.is_pending();
        self.search.enter_wanted &= !enter_ready;
        if (box_next || box_prev) && !hits.is_empty() {
            let last = hits.len() - 1;
            let new = match (self.search.box_sel, box_next) {
                (None, true) => Some(0),
                (None, false) => None,
                (Some(i), true) => Some((i + 1).min(last)),
                (Some(i), false) => Some(i.saturating_sub(1)),
            };
            self.search.scroll |= new != self.search.box_sel;
            self.search.box_sel = new;
        }
        if let Some(hit) = enter_open.and_then(|i| hits.get(i)) {
            self.actions.push(hit.action.clone());
        }
        let entering = (down_from_box || enter_ready) && !hits.is_empty();
        if entering {
            self.search.sel = Some(0);
            self.search.scroll = true;
            ui.ctx().memory_mut(|m| m.surrender_focus(id));
        }
        // browsing: only while no text field has the keyboard (so j and k never type)
        let mut open_sel = false;
        // (not in the frame the list was entered: the Enter that got us here must not open it)
        if let Some(sel) = self.search.sel.filter(|_| !entering) {
            let free = ui.ctx().memory(|m| m.focused().is_none());
            if !free || hits.is_empty() {
                self.search.sel = None;
            } else {
                let sel = sel.min(hits.len() - 1);
                let (action, enter, back) = ui.input_mut(|i| (self.keymap.poll(i, Scope::SearchResults), i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape) | i.consume_key(Modifiers::NONE, Key::Slash)));
                let new = match action {
                    Some(KeyAction::HitNextFile) => search_all::next_block(hits, sel),
                    Some(KeyAction::HitPrevFile) => search_all::prev_block(hits, sel),
                    Some(KeyAction::HitNext) => (sel + 1).min(hits.len() - 1),
                    Some(KeyAction::HitPrev) => sel.saturating_sub(1),
                    _ => sel,
                };
                self.search.sel = Some(new);
                self.search.scroll |= new != sel;
                if back {
                    self.search.sel = None;
                    ui.ctx().memory_mut(|m| m.request_focus(id));
                } else if enter {
                    open_sel = true;
                }
            }
        }
        if typed {
            let source_keys = [(KeyAction::HitSourceNext, "next"), (KeyAction::HitSourcePrev, "previous")].into_iter().filter_map(|(a, what)| self.keymap.hint(a).map(|k| format!("{k} {what} source"))).collect::<Vec<_>>().join(", ");
            let source_keys = if source_keys.is_empty() { String::new() } else { format!(", {source_keys}") };
            let hint = if self.search.box_sel.is_some() {
                "Enter opens the chosen hit, keep typing to change the search".to_string()
            } else if self.search.sel.is_some() {
                format!("j/k hit to hit, Shift+J/K next/previous file or group{source_keys}, Enter opens, Esc back")
            } else if hits.is_empty() {
                empty_list_hint(&self.search.results)
            } else {
                // (the arrows are the way into the list; the other keys of the list windows choose a hit from the box)
                let keys = |a| self.keymap.bindings(a).iter().map(|b| b.display()).filter(|k| k != "↓" && k != "↑").collect::<Vec<_>>().join(" / ");
                let (next, prev) = (keys(KeyAction::ListNext), keys(KeyAction::ListPrev));
                if next.is_empty() && prev.is_empty() {
                    "↓ to browse".to_string()
                } else {
                    format!("↓ to browse, {next} next hit, {prev} previous hit")
                }
            };
            if !hint.is_empty() {
                ui.label(muted(hint));
            }
        }
        let rendered = self.search_rendered();
        let selected = self.search.sel.or(self.search.box_sel);
        if open_sel {
            if let Some(hit) = selected.and_then(|i| hits.get(i)) {
                // an open note takes the keyboard into its editor, as after a pick in the picker
                self.actions.push(hit.action.clone());
            }
            self.search.sel = None;
        }
        let scroll = std::mem::take(&mut self.search.scroll);
        let headers = search_all::group_headers(hits, search_all::SIDEBAR_GROUP_LIMIT);
        // (never higher than the room that is left: under a tall form it would paint over what is below the sidebar)
        egui::ScrollArea::vertical().auto_shrink([false, false]).min_scrolled_height(24.0).show(ui, |ui| {
            let (mut group, mut file) = ("", None::<&Path>);
            self.social.hit_rects.clear();
            let mut posts = 0;
            for (i, h) in hits.iter().enumerate() {
                if h.group != group {
                    group = h.group;
                    file = None;
                    if let Some((_, text)) = headers.iter().find(|(g, _)| *g == group) {
                        ui.label(muted(text));
                    }
                }
                let resp = match &h.action {
                    // a note: its name once, its found lines under it; a name-only hit is the name
                    Action::GotoMatch { rel, .. } if h.group == search_all::NOTES => {
                        if file != Some(rel.as_path()) {
                            file = Some(rel);
                            ui.add_space(4.0);
                            if note_name(ui, v, rel).clicked() {
                                self.actions.push(Action::Open { rel: rel.clone(), new_tab: false });
                            }
                        }
                        // (the title is at most search_render::MAX_SHOWN_CHARS long)
                        let job = h.job(Look { rendered, size: 12.5, raw_colour: theme::palette().muted });
                        row(ui, |ui| {
                            let shown = ui.add(egui::Label::new(job.clone()).wrap());
                            crate::search_render::paint_task_boxes(ui, &job, |_| shown.rect.min);
                        })
                    }
                    Action::Open { rel, .. } if h.group == search_all::NOTES => {
                        file = Some(rel);
                        ui.add_space(4.0);
                        note_name(ui, v, rel)
                    }
                    // a formula SVG: its TeX, and the file under it
                    Action::OpenFormula { .. } => {
                        file = None;
                        ui.add_space(4.0);
                        row(ui, |ui| {
                            ui.add(egui::Label::new(h.job(Look { rendered: false, size: 12.5, raw_colour: theme::palette().text_strong })).wrap());
                            ui.add(egui::Label::new(egui::RichText::new(&h.detail).color(theme::palette().muted)).truncate());
                        })
                    }
                    a if a.is_open_source(crate::open_sources::OpenOp::MAIL_MESSAGE) => row(ui, |ui| {
                        ui.add(egui::Label::new(h.job(Look { rendered: false, size: 12.5, raw_colour: theme::palette().text_strong })).truncate());
                        ui.add(egui::Label::new(egui::RichText::new(&h.detail).color(theme::palette().muted)).truncate());
                    }),
                    _ => {
                        let resp = row(ui, |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(&h.detail).color(theme::palette().text_strong)).truncate());
                            ui.add(egui::Label::new(h.job(Look { rendered: false, size: 12.5, raw_colour: theme::palette().muted })).wrap());
                        });
                        // the rows of posts, for the tests that click them
                        self.social.hit_rects.push((posts, resp.rect));
                        posts += 1;
                        resp
                    }
                };
                if selected == Some(i) {
                    mark(ui, resp.rect);
                    if scroll {
                        resp.scroll_to_me(Some(egui::Align::Center));
                    }
                }
                if resp.clicked() {
                    self.actions.push(h.action.clone());
                }
                ui.add_space(if h.group == search_all::NOTES { 2.0 } else { 4.0 });
            }
        });
        if save {
            // Shift+click on a button changed the default selection
            self.save_config();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Options;
    use eframe::egui::{self, Event, Key, Modifiers, Pos2, RawInput, Rect, Vec2};
    use std::path::PathBuf;

    fn key(k: Key, modifiers: Modifiers) -> Event {
        Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers }
    }
    /// Press a key (also sending the letter as typed text, as a real keyboard does).
    fn press(frame: &mut dyn FnMut(&mut ShaleApp, Vec<Event>), app: &mut ShaleApp, k: Key, m: Modifiers) -> Option<usize> {
        let typed = if m.ctrl || !matches!(k, Key::J | Key::K) { vec![] } else { vec![Event::Text(format!("{k:?}").to_lowercase())] };
        frame(app, [vec![key(k, m)], typed].concat());
        app.search.sel
    }
    /// Wait until the typing has settled (NAV-024): the next frame makes the list.
    fn pause() {
        std::thread::sleep(search_all::DEBOUNCE + std::time::Duration::from_millis(30));
    }
    /// Frames until the worker has answered (QUERY-014): the list of the sidebar comes from another thread.
    fn wait(frame: &mut dyn FnMut(&mut ShaleApp, Vec<Event>), app: &mut ShaleApp) {
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while app.search.results.is_pending() {
            assert!(std::time::Instant::now() < end, "the worker never answered");
            std::thread::sleep(std::time::Duration::from_millis(2));
            frame(app, vec![]);
        }
    }
    const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

    /// A vault where "apple" is found: twice in A, by name only in "apple notes", once in B.
    fn browse_app(tag: &str) -> (ShaleApp, test_dir::TestDir) {
        let d = test_dir::TestDir::new(&format!("search-{tag}"));
        std::fs::write(d.join("A.md"), "first apple\nno\nsecond Apple here\n").unwrap();
        std::fs::write(d.join("apple notes.md"), "nothing to see\n").unwrap();
        std::fs::write(d.join("B.md"), "  Ünïcode ÄPFEL apple\n").unwrap();
        (ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false), d)
    }

    /// The left sidebar on the last frame: the left-most tall block in the colour of the sidebars
    /// (the right sidebar has the same colour, and is not the one).
    fn left_sidebar(h: &crate::ui_test_support::Headless) -> egui::Rect {
        h.rects.iter().filter(|(r, c)| *c == theme::palette().bg_secondary && r.height() > 500.0).map(|(r, _)| *r).min_by(|a, b| a.left().total_cmp(&b.left())).expect("the sidebar was painted")
    }

    // spec: NAV-079
    #[test]
    fn nav_079_the_sidebar_keeps_its_width_at_any_font_size() {
        use crate::ui_test_support::Headless;
        let (mut app, _d) = browse_app("width");
        // the whole window, as it runs: its real layout, fonts and text sizes
        let mut h = Headless::new();
        h.set_size(Vec2::new(1200.0, 800.0));
        app.side.left = crate::app::LeftPanel::Search;
        let id = egui::Id::unique("search-input");
        let default_size = app.cfg.fonts.all.size;
        for size in [default_size, 14.0, 20.0, 28.0] {
            // (everything shares one font by default: its size is the dialogs' size, CFG-030)
            app.cfg.fonts.all.size = size;
            let mut seen = vec![];
            for i in 0..20 {
                h.frame(&mut app, if i == 8 { vec![Event::Text("apple".into())] } else { vec![] });
                assert_eq!(h.ctx().global_style().text_styles[&egui::TextStyle::Body].size, size, "the size is applied");
                let edit = h.ctx().read_response(id).expect("the box was drawn").rect;
                let gear = h.text.iter().find(|(t, _)| t == "⚙").expect("the gear was drawn").1;
                seen.push((left_sidebar(&h), edit, gear.x));
            }
            for (i, (side, edit, gear)) in seen.iter().enumerate() {
                // (the painted block is the panel less its 1 point border: 259 of the 260 of LEFT_WIDTH)
                assert!((side.width() - 259.0).abs() < 0.01, "size {size}, frame {i}: the sidebar is {} wide", side.width());
                assert!((side.left() - seen[0].0.left()).abs() < 0.01, "size {size}, frame {i}: the sidebar moved");
                assert!(edit.right() <= *gear && *gear < side.right() - 8.0, "size {size}, frame {i}: the box {edit:?} and the gear at {gear} are not inside the sidebar {side:?}");
                // (a new font takes a frame or two to reach the widgets: from the third frame on the box keeps its width)
                if i >= 3 {
                    assert!((edit.width() - seen[3].1.width()).abs() < 0.01, "size {size}, frame {i}: the box is {} wide, at the third frame {}", edit.width(), seen[3].1.width());
                }
            }
        }
    }

    // spec: NAV-079
    #[test]
    fn nav_079_the_picker_keeps_its_width_at_a_large_font() {
        use crate::ui_test_support::Headless;
        let (mut app, _d) = browse_app("picker-width");
        let mut h = Headless::new();
        h.set_size(Vec2::new(1200.0, 800.0));
        app.cfg.fonts.all.size = 28.0;
        app.modal = Some(crate::app::Modal::Picker(crate::picker::Picker::new(crate::picker::Source::Everything)));
        let window = egui::Id::unique(("dialog", "picker"));
        let mut widths = vec![];
        for i in 0..20 {
            h.frame(&mut app, if i == 8 { vec![Event::Text("apple".into())] } else { vec![] });
            widths.push(h.ctx().memory(|m| m.area_rect(window)).expect("the picker was shown").width());
        }
        for (i, w) in widths.iter().enumerate() {
            assert!((w - 520.0).abs() < 0.01, "frame {i}: the picker is {w} wide");
        }
    }

    // spec: NAV-007
    #[test]
    fn the_search_box_says_what_it_searches() {
        let (mut app, _d) = browse_app("hint");
        let ctx = egui::Context::default();
        let mut texts = vec![];
        for i in 0..2 {
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(0.05 * (i + 1) as f64), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.search_panel(ui));
            });
            out.textures_delta.clear();
            texts = out.shapes.iter().filter_map(|c| if let egui::epaint::Shape::Text(t) = &c.shape { Some(t.galley.text().to_string()) } else { None }).collect();
        }
        assert!(texts.iter().any(|t| t == "Search notes, mail and posts…"), "{texts:?}");
    }

    // spec: NAV-007, NAV-008, NAV-009
    #[test]
    fn search_results_are_browsed_with_j_k_and_ctrl_j_k() {
        let (mut app, _d) = browse_app("browse");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut frame = |app: &mut ShaleApp, events: Vec<Event>| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.search_panel(ui));
            });
            out.textures_delta.clear();
        };
        let id = egui::Id::unique("search-input");
        frame(&mut app, vec![]);
        frame(&mut app, vec![Event::Text("apple".into())]);
        pause();
        frame(&mut app, vec![]);
        wait(&mut frame, &mut app);
        assert_eq!(app.search.query, "apple");
        assert_eq!(app.search.sel, None, "typing in the box is not browsing");
        // ↓ goes into the list: stops are A:0, A:2, "apple notes" (name only), B:0
        frame(&mut app, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(app.search.sel, Some(0));
        assert!(!ctx.memory(|m| m.has_focus(id)), "the box gives up the keyboard");
        assert_eq!(press(&mut frame, &mut app, Key::J, Modifiers::NONE), Some(1));
        assert_eq!(press(&mut frame, &mut app, Key::J, Modifiers::NONE), Some(2));
        assert_eq!(press(&mut frame, &mut app, Key::J, Modifiers::NONE), Some(3));
        assert_eq!(press(&mut frame, &mut app, Key::J, Modifiers::NONE), Some(3), "stops at the end");
        assert_eq!(press(&mut frame, &mut app, Key::K, Modifiers::NONE), Some(2));
        assert_eq!(app.search.query, "apple", "j and k did not type into the box");
        // Ctrl+J / Ctrl+K: first stop of the next / previous file
        assert_eq!(press(&mut frame, &mut app, Key::K, CTRL), Some(0), "back to A");
        assert_eq!(press(&mut frame, &mut app, Key::J, CTRL), Some(2), "on to \"apple notes\"");
        assert_eq!(press(&mut frame, &mut app, Key::J, CTRL), Some(3), "on to B");
        assert_eq!(press(&mut frame, &mut app, Key::J, CTRL), Some(3), "no file after B");
        assert_eq!(press(&mut frame, &mut app, Key::ArrowUp, Modifiers::NONE), Some(2), "arrow keys work too");
        assert_eq!(press(&mut frame, &mut app, Key::K, Modifiers::NONE), Some(1));
        // Enter opens the second hit in A at "Apple"
        app.actions.clear();
        press(&mut frame, &mut app, Key::Enter, Modifiers::NONE);
        assert_eq!(app.search.sel, None);
        let Some(Action::GotoMatch { rel, line, col }) = app.actions.pop() else { panic!("Enter opens the hit") };
        assert_eq!((rel.as_path(), line, col), (Path::new("A.md"), 2, 7));
        app.goto_match(&rel, line, col);
        assert_eq!(app.current_path(), Some(PathBuf::from("A.md")));
        let text = &app.notes[Path::new("A.md")].text;
        let cursor = app.tabbar.tabs[app.tabbar.active].editor.pending_cursor.expect("cursor placed (and the editor focused)");
        assert!(text.chars().skip(cursor).collect::<String>().starts_with("Apple here"));
        // a name-only stop opens the file; non-ASCII text before the match is counted right
        frame(&mut app, vec![]);
        ctx.memory_mut(|m| m.request_focus(id));
        frame(&mut app, vec![]);
        frame(&mut app, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        press(&mut frame, &mut app, Key::J, CTRL);
        app.actions.clear();
        press(&mut frame, &mut app, Key::Enter, Modifiers::NONE);
        assert!(matches!(app.actions.pop(), Some(Action::Open { rel, .. }) if rel == Path::new("apple notes.md")));
    }

    // spec: NAV-077
    #[test]
    fn nav_077_ctrl_j_k_choose_a_hit_from_the_search_box() {
        let (mut app, _d) = browse_app("boxjk");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut frame = |app: &mut ShaleApp, events: Vec<Event>| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.search_panel(ui));
            });
            out.textures_delta.clear();
        };
        let id = egui::Id::unique("search-input");
        frame(&mut app, vec![]);
        frame(&mut app, vec![Event::Text("apple".into())]);
        pause();
        frame(&mut app, vec![]);
        wait(&mut frame, &mut app);
        // stops: A:0, A:2, "apple notes" (name only), B:0; hit by hit, not block by block
        let ctrl = |frame: &mut dyn FnMut(&mut ShaleApp, Vec<Event>), app: &mut ShaleApp, k: Key| {
            frame(app, vec![key(k, CTRL)]);
            app.search.box_sel
        };
        assert_eq!(ctrl(&mut frame, &mut app, Key::K), None, "nothing chosen yet: Ctrl+K stays");
        assert_eq!(ctrl(&mut frame, &mut app, Key::J), Some(0));
        assert_eq!(ctrl(&mut frame, &mut app, Key::J), Some(1), "hit by hit");
        assert_eq!(ctrl(&mut frame, &mut app, Key::J), Some(2));
        assert_eq!(ctrl(&mut frame, &mut app, Key::J), Some(3));
        assert_eq!(ctrl(&mut frame, &mut app, Key::J), Some(3), "stops at the end");
        assert_eq!(ctrl(&mut frame, &mut app, Key::K), Some(2));
        assert!(ctx.memory(|m| m.has_focus(id)), "the keyboard stays in the box");
        assert_eq!(app.search.sel, None);
        assert_eq!(app.search.query, "apple", "Ctrl+J and Ctrl+K did not type");
        // typing goes on and forgets the choice
        frame(&mut app, vec![Event::Text("s".into())]);
        assert_eq!((app.search.query.as_str(), app.search.box_sel), ("apples", None));
        // ("apples" finds nothing, and Enter below asks for the list again: back to "apple", whose list is settled
        // before a hit is chosen, so the list does not change under the keys)
        frame(&mut app, vec![key(Key::Backspace, Modifiers::NONE)]);
        assert_eq!(app.search.query, "apple");
        pause();
        frame(&mut app, vec![]);
        wait(&mut frame, &mut app);
        assert_eq!(app.search.results.hits().len(), 4);
        // Enter opens the chosen hit
        frame(&mut app, vec![key(Key::J, CTRL)]);
        assert_eq!(app.search.box_sel, Some(0));
        app.actions.clear();
        frame(&mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        assert!(matches!(app.actions.pop(), Some(Action::GotoMatch { .. })), "Enter opens the chosen hit");
        assert_eq!((app.search.box_sel, app.search.sel), (None, None));
        // ↓ still goes into the list
        ctx.memory_mut(|m| m.request_focus(id));
        frame(&mut app, vec![]);
        // (Enter asked the worker for the list again: ↓ needs its answer, or there is no hit to go into yet)
        wait(&mut frame, &mut app);
        frame(&mut app, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(app.search.sel, Some(0));
    }

    // spec: NAV-007, NAV-009
    #[test]
    fn enter_in_the_box_selects_and_esc_goes_back() {
        let (mut app, _d) = browse_app("enter");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut frame = |app: &mut ShaleApp, events: Vec<Event>| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.search_panel(ui));
            });
            out.textures_delta.clear();
        };
        let id = egui::Id::unique("search-input");
        frame(&mut app, vec![]);
        frame(&mut app, vec![Event::Text("äpfel".into())]);
        wait(&mut frame, &mut app);
        frame(&mut app, vec![key(Key::Enter, Modifiers::NONE)]);
        wait(&mut frame, &mut app);
        assert_eq!(app.search.sel, Some(0), "Enter in the box selects the first hit, when the list of what is typed is in");
        assert!(app.actions.is_empty(), "…and does not open it yet");
        frame(&mut app, vec![key(Key::Escape, Modifiers::NONE)]);
        frame(&mut app, vec![]);
        assert_eq!(app.search.sel, None);
        assert!(ctx.memory(|m| m.has_focus(id)), "Esc goes back into the box");
        // the match position counts bytes of the original line (Ü, ï are two bytes each)
        let v = app.vault.as_ref().unwrap();
        let hits = search_all::note_hits(v, &Query::sidebar("äpfel"));
        assert_eq!(hits.len(), 1);
        let Action::GotoMatch { col, .. } = hits[0].action else { panic!("a line of a note") };
        assert_eq!(&"  Ünïcode ÄPFEL apple"[col..], "ÄPFEL apple");
    }

    // spec: NAV-004
    #[test]
    fn the_search_shortcut_always_focuses_and_selects_the_old_search() {
        let d = test_dir::TestDir::new("search-focus");
        crate::userguide::write_demo_vault(&d).unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut frame = |app: &mut ShaleApp, events: Vec<Event>| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.search_panel(ui));
            });
            out.textures_delta.clear();
        };
        app.search.query = "garden".into();
        frame(&mut app, vec![]);
        // focus elsewhere (as after working in a note), then the shortcut
        ctx.memory_mut(|m| m.surrender_focus(egui::Id::unique("search-input")));
        frame(&mut app, vec![]);
        let id = egui::Id::unique("search-input");
        assert!(!ctx.memory(|m| m.has_focus(id)));
        app.search.focus = true;
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        assert!(ctx.memory(|m| m.has_focus(id)), "the box has focus although it isn't empty");
        let range = egui::text_edit::TextEditState::load(&ctx, id).and_then(|s| s.cursor.char_range()).unwrap();
        assert_eq!((range.primary.index.0.min(range.secondary.index.0), range.primary.index.0.max(range.secondary.index.0)), (0, 6), "the old search is selected");
        // typing replaces it
        frame(&mut app, vec![Event::Text("compost".into())]);
        assert_eq!(app.search.query, "compost");
        // an arrow key keeps it and moves the cursor
        app.search.focus = true;
        frame(&mut app, vec![]);
        frame(&mut app, vec![Event::Key { key: Key::ArrowRight, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
        frame(&mut app, vec![Event::Text("s".into())]);
        assert_eq!(app.search.query, "composts");
    }

    /// The sidebar with a frame of its own: the hits it lists as (group, title).
    fn listed(app: &ShaleApp) -> Vec<(&'static str, String)> {
        app.search.listed().iter().map(|h| (h.group, h.title.clone())).collect()
    }

    // spec: NAV-023, NAV-024, PERF-004, QUERY-014
    #[test]
    fn the_sidebar_search_takes_wildcards_waits_for_the_typing_and_follows_the_vault() {
        let (mut app, d) = browse_app("engine");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut frame = |app: &mut ShaleApp, events: Vec<Event>| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.search_panel(ui));
            });
            out.textures_delta.clear();
        };
        frame(&mut app, vec![]);
        // a key right after the first frame waits; the old (empty) list stays meanwhile
        frame(&mut app, vec![Event::Text("ap?le".into())]);
        frame(&mut app, vec![]);
        assert!(listed(&app).is_empty(), "the list is not made while the typing may go on");
        pause();
        frame(&mut app, vec![]);
        assert!(app.search.results.is_pending(), "the list is on its way from the worker (QUERY-018)");
        assert!(listed(&app).is_empty(), "and the old one stays until it arrives");
        wait(&mut frame, &mut app);
        let titles: Vec<String> = listed(&app).into_iter().map(|h| h.1).collect();
        assert_eq!(titles, ["first apple", "second Apple here", "apple notes", "Ünïcode ÄPFEL apple"], "a wildcard finds the lines, in the sidebar too, and the name");
        // no re-search for the same query and state: the list is the same object
        let before = app.search.listed().as_ptr();
        frame(&mut app, vec![]);
        assert_eq!(app.search.listed().as_ptr(), before);
        // a note edited while the search is shown shows up (after the debounce)
        app.vault.as_mut().unwrap().set_note_text(Path::new("B.md"), "# B\nanother apple\n");
        pause();
        frame(&mut app, vec![]);
        wait(&mut frame, &mut app);
        assert_eq!(listed(&app).iter().filter(|h| h.1 == "another apple").count(), 1, "{:?}", listed(&app));
        // up to 20 lines of one note, where the picker has three
        std::fs::write(d.join("Many.md"), "pear\n".repeat(25)).unwrap();
        app.vault.as_mut().unwrap().rescan();
        app.search.query = "pear".into();
        pause();
        frame(&mut app, vec![]);
        wait(&mut frame, &mut app);
        assert_eq!(listed(&app).len(), 20, "{:?}", listed(&app));
        // an emptied box empties the list at once
        app.search.query.clear();
        frame(&mut app, vec![]);
        assert!(listed(&app).is_empty());
    }

    // spec: QUERY-008, QUERY-013
    #[test]
    fn the_sidebar_shows_a_syntax_error_and_keeps_the_last_valid_list() {
        let (mut app, _d) = browse_app("invalid");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut frame = |app: &mut ShaleApp, events: Vec<Event>| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.search_panel(ui));
            });
            out.textures_delta.clear();
        };
        frame(&mut app, vec![]);
        app.search.query = "apple".into();
        pause();
        frame(&mut app, vec![]);
        wait(&mut frame, &mut app);
        let before = listed(&app);
        assert_eq!(before.len(), 4);
        app.search.query = "apple AND (".into();
        pause();
        frame(&mut app, vec![]);
        assert!(!app.search.results.is_pending() && !app.search_worker.busy(), "nothing is asked of the worker");
        assert_eq!(listed(&app), before, "the last valid list stays");
        let prefixes = app.cfg.search.prefixes();
        assert!(app.search.check.get("apple AND (", prefixes).error().is_some(), "the error is kept with the text");
        let parses = app.search.check.parses;
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        assert_eq!(app.search.check.parses, parses, "QUERY-013: frames do not parse again");
        // a text that is valid again is searched
        app.search.query = "apple NOT second".into();
        pause();
        frame(&mut app, vec![]);
        wait(&mut frame, &mut app);
        assert_eq!(listed(&app).len(), 2, "A has a line with 'second', so the note is out: {:?}", listed(&app));
        // a field selects notes: the one with the apple on its first line only (its name has the word, too)
        app.search.query = "path:B apple".into();
        pause();
        frame(&mut app, vec![]);
        wait(&mut frame, &mut app);
        assert_eq!(listed(&app), [("Notes", "Ünïcode ÄPFEL apple".to_string())]);
    }

    // spec: QUERY-018
    #[test]
    fn the_search_box_keeps_drawing_with_the_last_list_while_a_search_runs() {
        fn hold(_: &mut search_all::worker::Conns, _: &search_all::Request, cancel: &std::sync::atomic::AtomicBool) -> Option<search_all::Found> {
            let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !cancel.load(std::sync::atomic::Ordering::Relaxed) && std::time::Instant::now() < end {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            None
        }
        let (mut app, _d) = browse_app("keeps-drawing");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let mut frame = |app: &mut ShaleApp, events: Vec<Event>| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.search_panel(ui));
            });
            out.textures_delta.clear();
        };
        frame(&mut app, vec![]);
        frame(&mut app, vec![Event::Text("apple".into())]);
        pause();
        frame(&mut app, vec![]);
        wait(&mut frame, &mut app);
        assert_eq!(listed(&app).len(), 4);
        // the next query never ends: the window goes on, with the last list and a spinner
        app.search_worker = search_all::SearchWorker::with_runner(hold);
        pause();
        app.search.query = "apple pie".into();
        frame(&mut app, vec![]);
        assert!(app.search.results.is_pending() && app.search_worker.busy());
        let began = std::time::Instant::now();
        for _ in 0..20 {
            frame(&mut app, vec![]);
        }
        assert!(began.elapsed() < std::time::Duration::from_secs(60), "typing and drawing are not blocked (the worker never ends: a blocked frame would hang; a guard, DEV-130)");
        assert!(app.search.results.is_pending(), "still searching");
        assert_eq!(listed(&app).len(), 4, "the last valid list stays");
        // a newer query gives the old one up
        pause();
        app.search.query = "apple".into();
        frame(&mut app, vec![]);
        frame(&mut app, vec![]);
        assert!(app.search.results.is_pending());
        drop(app);
    }

    // spec: NAV-075
    #[test]
    fn nav_075_the_sidebar_lists_a_formula_svg_with_its_notes_and_each_hit_opens_what_it_names() {
        let d = test_dir::TestDir::new("search-formula");
        std::fs::write(d.join("f.svg"), crate::math::svg::write("\\alpha + x^2", false, "Uses.md").unwrap()).unwrap();
        std::fs::write(d.join("Uses.md"), "# Uses\nSee ![[f.svg]]\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(d.to_path_buf()), view: None, keys: None }, false);
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let texts = std::cell::RefCell::new(Vec::<String>::new());
        let mut frame = |app: &mut ShaleApp, events: Vec<Event>| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.search_panel(ui));
            });
            out.textures_delta.clear();
            *texts.borrow_mut() = out.shapes.iter().filter_map(|c| if let egui::epaint::Shape::Text(t) = &c.shape { Some(t.galley.text().to_string()) } else { None }).collect();
        };
        frame(&mut app, vec![]);
        frame(&mut app, vec![Event::Text("x^2".into())]);
        pause();
        frame(&mut app, vec![]);
        wait(&mut frame, &mut app);
        frame(&mut app, vec![]);
        let listed: Vec<(&str, &str)> = app.search.listed().iter().map(|h| (h.title.as_str(), h.detail.as_str())).collect();
        assert_eq!(listed, [("\\alpha + x^2", "formula  ·  f.svg  ·  in 1 note"), ("See ![[f.svg]]", "Uses  ·  line 2")]);
        let texts = texts.borrow().clone();
        assert!(texts.iter().any(|t| t == "\\alpha + x^2") && texts.iter().any(|t| t == "formula  ·  f.svg  ·  in 1 note"), "the TeX and the file are drawn: {texts:?}");
        assert!(texts.iter().any(|t| t == "Notes  2"), "the group counts the hits: {texts:?}");
        // the file: a click (Enter) opens it as a formula; the note: at the embed
        frame(&mut app, vec![key(Key::ArrowDown, Modifiers::NONE)]);
        assert_eq!(app.search.sel, Some(0), "↓ goes into the list");
        frame(&mut app, vec![]);
        app.actions.clear();
        press(&mut frame, &mut app, Key::Enter, Modifiers::NONE);
        assert_eq!(app.actions.len(), 1);
        assert!(matches!(app.actions.pop(), Some(Action::OpenFormula { rel }) if rel == Path::new("f.svg")));
        app.search.sel = Some(1);
        app.actions.clear();
        press(&mut frame, &mut app, Key::Enter, Modifiers::NONE);
        assert!(matches!(app.actions.pop(), Some(Action::GotoMatch { rel, line: 1, col: 4 }) if rel == Path::new("Uses.md")));
    }

    /// The middle of the text `label` on the last frame, where a button of that name is.
    fn text_centre(shapes: &[egui::epaint::ClippedShape], label: &str) -> Option<Pos2> {
        fn walk(shape: &egui::epaint::Shape, label: &str) -> Option<Pos2> {
            match shape {
                egui::epaint::Shape::Text(t) if t.galley.text() == label => Some(t.pos + t.galley.rect.center().to_vec2()),
                egui::epaint::Shape::Vec(v) => v.iter().find_map(|s| walk(s, label)),
                _ => None,
            }
        }
        shapes.iter().find_map(|c| walk(&c.shape, label))
    }

    /// A click at `p`: the pointer goes there, is pressed and let go.
    fn click(frame: &mut dyn FnMut(&mut ShaleApp, Vec<Event>), app: &mut ShaleApp, p: Pos2) {
        frame(app, vec![Event::PointerMoved(p)]);
        for pressed in [true, false] {
            frame(app, vec![Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
        }
    }

    /// The term the sidebar asked a graph view for, if it did.
    fn asked(app: &ShaleApp) -> Option<crate::graph::search::Term> {
        app.actions.iter().find_map(|a| if let Action::ShowInGraph(t) = a { Some(t.clone()) } else { None })
    }

    /// The id of the graph view that a tab shows.
    fn graph_tab(app: &ShaleApp) -> Option<crate::graph::GraphId> {
        app.tabbar.tabs.iter().find_map(|t| if let crate::app::View::Graph(id) = &t.view { Some(id.clone()) } else { None })
    }

    // spec: NAV-082
    #[test]
    fn nav_082_show_in_graph_opens_a_graph_view_with_the_text_and_the_soloed_kind() {
        let (mut app, _d) = browse_app("show-in-graph");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let at = std::cell::Cell::new(None::<Pos2>);
        let mut frame = |app: &mut ShaleApp, events: Vec<Event>| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.search_panel(ui));
            });
            out.textures_delta.clear();
            at.set(text_centre(&out.shapes, "Graph"));
        };
        frame(&mut app, vec![]);
        let button = at.get().expect("the button is next to the gear");
        click(&mut frame, &mut app, button);
        assert!(asked(&app).is_none(), "the button is off while nothing is typed");
        app.search.query = "apple".into();
        frame(&mut app, vec![]);
        click(&mut frame, &mut app, button);
        let term = asked(&app).expect("a click asks for a graph view");
        assert_eq!((term.text.as_str(), term.kind.as_str(), term.depth), ("apple", "", 0), "the text as typed, and notes");
        // the window makes a graph view of it, in a new tab, as no graph view is open
        assert!(graph_tab(&app).is_none());
        let tabs = app.tabbar.tabs.len();
        app.show_in_graph(term.clone());
        let id = graph_tab(&app).expect("a graph view is open now");
        assert_eq!(app.tabbar.tabs.len(), tabs + 1, "in a new tab");
        assert_eq!(app.graphs.view(&id).map(|v| v.term().clone()), Some(term), "its term is the text, a step of its history");
        // a prefix and a soloed tab of the search go with it
        app.actions.clear();
        app.search.query = "printer".into();
        app.search.filter.solo = Some(search_sources::Kind::NOTES);
        frame(&mut app, vec![]);
        click(&mut frame, &mut app, button);
        assert_eq!(asked(&app).map(|t| (t.text, t.kind)), Some(("printer".to_string(), String::new())));
    }

    // spec: NAV-082
    #[test]
    fn nav_082_show_in_graph_reuses_the_graph_view_that_is_open() {
        let (mut app, _d) = browse_app("show-in-graph-reuse");
        let term = |text: &str| crate::graph::search::Term { text: text.into(), ..Default::default() };
        app.show_in_graph(term("apple"));
        let id = graph_tab(&app).expect("a graph view");
        let tabs = app.tabbar.tabs.len();
        app.show_in_graph(term("banana"));
        assert_eq!((app.tabbar.tabs.len(), graph_tab(&app).as_ref()), (tabs, Some(&id)), "the view in the active tab takes it: no new tab");
        assert_eq!(app.graphs.view(&id).map(|v| v.term().text.clone()).as_deref(), Some("banana"));
        // the graph view is in a tab that is not the active one: that tab is brought forward
        app.show_view(crate::app::View::Tasks, true);
        assert!(!matches!(app.tabbar.tabs[app.tabbar.active].view, crate::app::View::Graph(_)));
        let tabs = app.tabbar.tabs.len();
        app.show_in_graph(term("cherry"));
        assert_eq!(app.tabbar.tabs.len(), tabs, "no new tab");
        assert!(matches!(&app.tabbar.tabs[app.tabbar.active].view, crate::app::View::Graph(g) if *g == id), "the tab of the graph view is in front");
        assert_eq!(app.graphs.view(&id).map(|v| v.term().text.clone()).as_deref(), Some("cherry"));
    }

    // spec: NAV-082
    #[test]
    fn nav_082_the_button_is_greyed_for_mail_posts_and_chat() {
        let (mut app, _d) = browse_app("show-in-graph-grey");
        let ctx = egui::Context::default();
        let mut t = 0.0;
        let at = std::cell::Cell::new(None::<Pos2>);
        let mut frame = |app: &mut ShaleApp, events: Vec<Event>| {
            t += 0.05;
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| app.search_panel(ui));
            });
            out.textures_delta.clear();
            at.set(text_centre(&out.shapes, "Graph"));
        };
        app.search.query = "apple".into();
        frame(&mut app, vec![]);
        let button = at.get().expect("the button");
        for kind in [search_sources::Kind::MAIL, search_sources::Kind::POSTS, search_sources::Kind::CHAT] {
            app.search.filter.solo = Some(kind);
            frame(&mut app, vec![]);
            click(&mut frame, &mut app, button);
            assert!(asked(&app).is_none(), "{} is soloed: the button does nothing", kind.group());
        }
        // a prefix of one of them does the same
        app.search.filter.solo = None;
        app.search.query = "m: apple".into();
        frame(&mut app, vec![]);
        click(&mut frame, &mut app, button);
        assert!(asked(&app).is_none(), "the prefix m: is Mail");
        // and a text that fails the check
        app.search.query = "apple AND".into();
        frame(&mut app, vec![]);
        click(&mut frame, &mut app, button);
        assert!(asked(&app).is_none());
        // notes: the button works
        app.search.query = "apple".into();
        frame(&mut app, vec![]);
        click(&mut frame, &mut app, button);
        assert!(asked(&app).is_some());
    }
}
