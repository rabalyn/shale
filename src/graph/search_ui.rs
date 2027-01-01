//! What a graph view shows of its search (LINK-077 to LINK-084): the field in the line above the graph with its row of kinds, its Depth and its notices, the keys that
//! give the field the keyboard, the tooltip of a hit with its lines, and the words the graph and its count say while a term is set.

use super::search::{judge, offered, HitLine, Term, DEPTH_MAX};
use super::GraphView;
use crate::i18n::{tr, tr_args, tr_count};
use crate::search_all::query::Cache;
use crate::search_all::DEBOUNCE;
use crate::search_sources::Prefixes;
use crate::theme;
use crate::typed_ahead::After;
use eframe::egui::{self, Response, RichText, Ui};
use std::sync::Arc;

/// The width of the field.
const FIELD_WIDTH: f32 = 170.0;
/// The tooltip of a hit is at most this wide (LINK-082).
const TIP_WIDTH: f32 = 420.0;

/// The layout of the text of the field: as it is, with the bytes of what is wrong with it underlined (QUERY-008, LINK-084). The check comes from `cache`, so the text is
/// parsed when it changes and not in every frame (QUERY-013). `kind` is the kind of the buttons, which a prefix in the text overrides.
fn layouter<'a>(cache: &'a mut Cache, prefixes: Prefixes, kind: &'a str) -> impl FnMut(&Ui, &dyn egui::TextBuffer, f32) -> Arc<egui::Galley> + 'a {
    move |ui, buf, wrap_width| {
        let text = buf.as_str();
        let span = judge(cache.get(text, prefixes), kind).span.filter(|r| r.start < r.end && text.is_char_boundary(r.start) && text.is_char_boundary(r.end));
        let font_id = egui::TextStyle::Body.resolve(ui.style());
        let plain = egui::TextFormat { font_id, color: ui.visuals().text_color(), ..Default::default() };
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = wrap_width;
        match span {
            Some(r) => {
                let bad = egui::TextFormat { underline: egui::Stroke::new(1.5, theme::palette().link_missing), ..plain.clone() };
                for (part, format) in [(&text[..r.start], plain.clone()), (&text[r.clone()], bad), (&text[r.end..], plain)] {
                    if !part.is_empty() {
                        job.append(part, 0.0, format);
                    }
                }
            }
            None => job.append(text, 0.0, plain),
        }
        ui.ctx().fonts_mut(|f| f.layout_job(job))
    }
}

impl GraphView {
    /// The search field with its row of kinds, its Depth and its notices, in the line above the graph (LINK-077, LINK-079, LINK-084). A change of the text is taken into the
    /// view when the typing has settled (`search_tick`), one of the kind or of the depth at once; each is a step of the history.
    pub(super) fn search_group(&mut self, ui: &mut Ui) {
        let id = egui::Id::unique(("graph-search", self.id.as_str()));
        if std::mem::take(&mut self.search.focus) {
            crate::field_select::select_all(ui.ctx(), id, self.search.edit.chars().count());
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
        let prefixes = self.search.prefixes;
        let prefixed = self.search.check.get(&self.search.edit, prefixes).prefix.is_some();
        let judged = judge(self.search.check.get(&self.search.edit, prefixes), &self.term.kind);
        let mut layout = layouter(&mut self.search.check, prefixes, &self.term.kind);
        let field = egui::TextEdit::singleline(&mut self.search.edit).id(id).hint_text(tr("graph-search-hint")).desired_width(FIELD_WIDTH).layouter(&mut layout);
        // what is wrong with the text is told in the tooltip too
        let r = ui.add(field).on_hover_text(judged.reason.clone().unwrap_or_else(|| tr("graph-search-tip")));
        // the layouter holds the checker until it is dropped: the rest of the group changes the search again
        drop(layout);
        let now = crate::scheduler::now();
        if r.changed() {
            // the text is taken into the view when the typing has settled (LINK-083)
            self.search.typed_at = Some(now);
            ui.ctx().request_repaint_after(DEBOUNCE);
        }
        if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            // Enter takes the text at once
            self.search.typed_at = Some(now.checked_sub(DEBOUNCE).unwrap_or(now));
            ui.ctx().request_repaint();
        }
        if (!self.search.edit.is_empty() || self.term.typed()) && ui.small_button("✕").on_hover_text(tr("graph-search-clear")).clicked() {
            self.search.edit.clear();
            self.search.typed_at = None;
            self.change_term(Term { text: String::new(), ..self.term.clone() });
            ui.ctx().request_repaint();
        }
        let offers = offered(&self.types, prefixes);
        self.search_kinds(ui, &judged.kind, prefixed);
        if self.term.typed() {
            self.search_depth(ui);
        }
        let addon_off = !self.term.kind.is_empty() && !offers.iter().any(|o| o.addon == self.term.kind);
        let muted = theme::palette().muted;
        if let Some(reason) = judged.reason {
            ui.label(RichText::new(reason).color(theme::palette().link_missing));
        }
        if addon_off {
            ui.label(RichText::new(tr("graph-search-addon-off")).color(muted));
        }
        if self.search.pending() {
            ui.add(crate::spinner::Spinner::new().size(12.0)).on_hover_text(tr("graph-search-searching"));
        }
        if self.search.active && self.search.partial {
            ui.label(RichText::new(tr("graph-search-partial")).color(muted)).on_hover_text(tr("graph-search-partial-tip"));
        }
    }

    /// The row of kind buttons (LINK-084): Notes and one for each add-on that declared note types, shown only while there is an add-on to choose. The prefix in the
    /// text decides while it has one, and the buttons wait.
    fn search_kinds(&mut self, ui: &mut Ui, shown: &str, prefixed: bool) {
        let offers = offered(&self.types, self.search.prefixes);
        if offers.is_empty() {
            return;
        }
        let mut choices: Vec<(String, String, String)> = vec![(String::new(), tr("graph-search-kind-notes"), String::new())];
        for o in &offers {
            let letter = o.letter.map(|c| format!(" ({c}:)")).unwrap_or_default();
            choices.push((o.addon.clone(), o.label.clone(), letter));
        }
        for (kind, label, letter) in choices {
            let on = shown == kind;
            let tip = if prefixed { tr("graph-search-kind-prefix-tip") } else { tr_args("graph-search-kind-tip", &[("kind", label.as_str()), ("letter", letter.as_str())]) };
            let text = RichText::new(label).color(if on { theme::palette().text_strong } else { theme::palette().muted });
            let resp = ui.add_enabled(!prefixed, egui::Button::new(text).selected(on)).on_hover_text(tip.clone()).on_disabled_hover_text(tip);
            if crate::clickable::pointer(resp).clicked() {
                // the button that is on goes back to notes, as a click on a tab of the search does (NAV-052)
                let to = if on { String::new() } else { kind };
                if self.change_term(Term { kind: to, ..self.term.clone() }) {
                    ui.ctx().request_repaint();
                }
            }
        }
    }

    /// The Depth control, while a term is set (LINK-079): how many links from a hit the notes shown are at most; 0 is only the hits.
    fn search_depth(&mut self, ui: &mut Ui) {
        ui.label(RichText::new(tr("graph-search-depth")).color(theme::palette().muted));
        let mut depth = self.term.depth as i32;
        let resp = ui.add(egui::DragValue::new(&mut depth).range(0..=DEPTH_MAX as i32)).on_hover_text(tr("graph-search-depth-tip"));
        if resp.changed() && self.change_term(Term { depth: depth.max(0) as usize, ..self.term.clone() }) {
            ui.ctx().request_repaint();
        }
    }

    /// `/` and Ctrl+F give the field the keyboard while the pointer is over the graph or it has the keyboard, and no other text field has it (LINK-077).
    pub(super) fn search_keys(&mut self, ui: &Ui, resp: &Response) {
        let free = ui.memory(|m| m.focused().is_none_or(|f| f == resp.id));
        if !free || !(resp.hovered() || resp.has_focus()) || egui::Popup::is_any_open(ui.ctx()) {
            return;
        }
        // one press at a time: what follows the key belongs to the field (KEY-092)
        crate::typed_ahead::in_order(ui.ctx(), || {
            let pressed = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Slash) | i.consume_key(egui::Modifiers::COMMAND, egui::Key::F));
            if !pressed {
                return After::GoOn;
            }
            self.search.focus = true;
            ui.ctx().request_repaint();
            After::Opened
        });
    }

    /// The tooltip of the node `i` (LINK-082, LINK-052): the first lines of a hit that match, the found text marked and the heading above each; else the age of a note
    /// while the colours go by age.
    pub(super) fn hover_tooltip(&mut self, resp: &Response, i: usize) {
        let age = self.age_hint(i);
        match self.hit_lines(i).filter(|lines| !lines.is_empty()) {
            Some(lines) => {
                resp.clone().on_hover_ui(|ui| tooltip(ui, age.as_deref(), lines));
            }
            None => {
                if let Some(text) = age {
                    resp.clone().on_hover_text(text);
                }
            }
        }
    }

    /// What the graph says in the middle while a term finds nothing in it (LINK-078): “No notes match”, or how many hits the filters hid. Nothing while the first answer
    /// is on its way (the field has a spinner), nor while there are nodes.
    pub(super) fn search_message(&self) -> Option<String> {
        if !self.search.active || !self.search.answered || self.note_count > 0 {
            return None;
        }
        if self.search.failed {
            return Some(tr("search-failed-list"));
        }
        let facts = self.facts.search?;
        Some(if facts.hidden_by_filters > 0 { tr_count("graph-search-hidden", facts.hidden_by_filters) } else { tr("graph-search-none") })
    }

    /// The count above the graph while a term is set (LINK-078, LINK-080): the hits, “n of m hits” when the limit kept only some, and the notes the depth brought.
    pub(super) fn search_count_text(&self) -> Option<String> {
        let facts = self.facts.search.filter(|_| self.search.active)?;
        let head = if facts.shown < facts.hits { tr_args("graph-count-hits-limited", &[("shown", &facts.shown.to_string()), ("total", &facts.hits.to_string())]) } else { tr_count("graph-count-hits", facts.shown) };
        Some(match self.note_count.saturating_sub(facts.shown) {
            0 => head,
            near => format!("{head} · {}", tr_count("graph-count-near", near)),
        })
    }
}

/// The lines of a tooltip: the age of the note first, then each matching line with its heading above it.
fn tooltip(ui: &mut Ui, age: Option<&str>, lines: &[HitLine]) {
    ui.set_max_width(TIP_WIDTH);
    let p = theme::palette();
    if let Some(age) = age {
        ui.label(RichText::new(age).color(p.muted));
    }
    for hit in lines {
        if let Some(heading) = &hit.heading {
            ui.label(RichText::new(heading).color(p.muted));
        }
        ui.label(crate::search_render::raw_job(&hit.line.text, &hit.line.marks, 12.0, p.text));
    }
}
