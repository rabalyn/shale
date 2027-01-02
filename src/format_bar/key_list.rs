//! The lists of a menu used by the keyboard alone (EDIT-492, KEY-090): Insert and Link of the formatting toolbar and Insert,
//! Part and Captions of the thesis bar. The rows are given from outside ([`Source`]), so a menu shows here what it shows to
//! the mouse; the mark, its moving, Enter and Esc are those of the lists of suggestions ([`ListAssist`]). Its keys are
//! taken before the text box sees them, so the note, the selection and the undo history stay as they are until an entry is
//! chosen.

use crate::i18n::tr;
use crate::name_match::Needle;
use crate::note_entries::lists::Sub;
use crate::note_entries::row::{self, Columns, PaintNamed};
use crate::note_entries::{Item, Keys};
use crate::tag_assist::{Candidate, ListAssist};
use crate::theme;
use eframe::egui::{self, Key, Modifiers, Pos2, Ui};

/// What choosing a row does.
#[derive(Clone)]
pub(crate) enum Does<A> {
    Act(A),
    Open(Sub),
}

/// One row of the list as it is shown.
#[derive(Clone)]
pub(crate) struct Row<A> {
    pub(crate) item: Item,
    pub(crate) does: Does<A>,
    /// why the row is grey and cannot be chosen
    pub(crate) off: Option<String>,
    /// the choice that is in effect now
    pub(crate) on: bool,
}

impl<A> Row<A> {
    fn enabled(&self) -> bool {
        self.off.is_none()
    }
}

/// What a menu gives the list in each frame.
pub(crate) struct Source<'a, A> {
    pub(crate) layer: egui::Id,
    /// the rows of the list (`None`), or of the list inside it
    pub(crate) rows: &'a dyn Fn(Option<Sub>) -> Vec<Row<A>>,
    /// a line over the rows that says something about all of them
    pub(crate) above: Option<String>,
    pub(crate) keys: &'a Keys,
    pub(crate) icon: &'a PaintNamed<'a>,
}

/// The open list of the menu `menu`.
pub(crate) struct KeyList<M> {
    pub(crate) menu: M,
    /// the list inside the list that is shown
    sub: Option<Sub>,
    /// what was typed to narrow the entries
    filter: String,
    /// the mark and its keys
    mark: ListAssist,
    /// the frame it was opened in: the keys that opened it are not typed into it
    fresh: bool,
    /// The note it stands over and the last frame it was drawn in.
    over: Option<(u64, u64)>,
}

/// What the list did in this frame.
pub(crate) struct Done<A> {
    pub(crate) act: Option<A>,
    pub(crate) close: bool,
}

/// The rows that are shown: the list, the one inside it that is open, or, while something is typed, every entry of all of them
/// that matches, the best first.
fn rows<M, A>(list: &KeyList<M>, source: &Source<A>) -> Vec<Row<A>> {
    if let Some(sub) = list.sub.filter(|_| list.filter.is_empty()) {
        return (source.rows)(Some(sub));
    }
    let top = (source.rows)(None);
    if list.filter.is_empty() {
        return top;
    }
    let mut all = Vec::new();
    for r in top {
        match r.does {
            Does::Open(sub) => all.extend((source.rows)(Some(sub))),
            Does::Act(_) => all.push(r),
        }
    }
    let needle = Needle::new(&list.filter);
    let mut scored: Vec<(i32, Row<A>)> = all.into_iter().filter_map(|r| needle.score(&crate::vault::name_key(&r.item.name)).map(|s| (s, r))).collect();
    scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    scored.into_iter().map(|(_, r)| r).collect()
}

/// The first enabled row at or after `from`, going `step` rows at a time (a step of the length less one goes back).
fn enabled_from<A>(rows: &[Row<A>], from: usize, step: usize) -> usize {
    let n = rows.len().max(1);
    (0..n).map(|k| (from + k * step) % n).find(|&i| rows.get(i).is_some_and(Row::enabled)).unwrap_or(from)
}

impl<M: Copy> KeyList<M> {
    pub(crate) fn new(menu: M) -> KeyList<M> {
        KeyList { menu, sub: None, filter: String::new(), mark: ListAssist::default(), fresh: true, over: None }
    }

    /// Is the list still over what it opened over: the same note, unchanged, drawn in every frame since?
    pub(crate) fn stays(&mut self, note: u64, frame: u64) -> bool {
        let stays = self.over.is_none_or(|(n, f)| n == note && f + 1 >= frame);
        self.over = Some((note, frame));
        stays
    }

    /// Show the rows anew: the first one that can be chosen is marked.
    fn show_from_top(&mut self) {
        self.mark.sel = usize::MAX;
    }

    /// The mark keeps to the rows there are.
    fn fit<A>(&mut self, rows: &[Row<A>]) {
        self.mark.items = rows.iter().map(|r| Candidate { insert: String::new(), label: r.item.name.clone(), detail: String::new(), back: 0 }).collect();
        self.mark.active = true;
        if self.mark.sel >= rows.len() {
            self.mark.sel = enabled_from(rows, 0, 1);
        }
    }

    fn open_sub(&mut self, sub: Sub) {
        self.sub = Some(sub);
        self.filter.clear();
        self.show_from_top();
    }

    /// Back to the list, with the row that opened the inner one marked.
    fn back<A: Clone>(&mut self, source: &Source<A>) {
        let Some(sub) = self.sub.take() else { return };
        self.mark.sel = rows(self, source).iter().position(|r| matches!(r.does, Does::Open(s) if s == sub)).unwrap_or(0);
    }

    /// The letters and Backspace narrow the rows; Left, Right, Home and End are not for [`ListAssist`].
    fn own_keys<A: Clone>(&mut self, ui: &mut Ui, rows: &[Row<A>], source: &Source<A>) {
        let (typed, back, left, right, home, end) = ui.input_mut(|i| {
            let typed: String = i.events.iter().filter_map(typed_into_filter).collect();
            let mut key = |k| i.consume_key(Modifiers::NONE, k);
            (typed, key(Key::Backspace), key(Key::ArrowLeft), key(Key::ArrowRight), key(Key::Home), key(Key::End))
        });
        if !typed.is_empty() || back && !self.filter.is_empty() {
            if back {
                self.filter.pop();
            }
            self.filter.push_str(&typed);
            self.show_from_top();
        } else if left || back {
            self.back(source);
        } else if let Some(Does::Open(sub)) = rows.get(self.mark.sel).filter(|r| right && r.enabled()).map(|r| r.does.clone()) {
            self.open_sub(sub);
        } else if home {
            self.mark.sel = enabled_from(rows, 0, 1);
        } else if end {
            self.mark.sel = enabled_from(rows, rows.len().saturating_sub(1), rows.len().saturating_sub(1));
        }
    }

    /// Take every key that is the list's; what Enter chose.
    fn take_keys<A: Clone>(&mut self, ui: &mut Ui, source: &Source<A>) -> Done<A> {
        let layer = source.layer;
        let mut done = Done { act: None, close: false };
        if std::mem::take(&mut self.fresh) {
            swallow(ui);
            self.show_from_top();
            return done;
        }
        let shown = rows(self, source);
        self.fit(&shown);
        // Esc forgets what was typed before it closes the list
        if !self.filter.is_empty() && crate::overlay::take_esc(ui.ctx(), layer) {
            self.filter.clear();
            self.show_from_top();
        }
        self.own_keys(ui, &shown, source);
        let shown = rows(self, source);
        self.fit(&shown);
        let before = self.mark.sel;
        self.mark.take_keys(ui, layer);
        if self.mark.sel != before {
            let n = shown.len();
            let step = if self.mark.sel == (before + 1) % n.max(1) { 1 } else { n.saturating_sub(1) };
            self.mark.sel = enabled_from(&shown, self.mark.sel, step);
        }
        done.close = !self.mark.active && !shown.is_empty();
        if let Some(row) = self.mark.pick.take().and_then(|i| shown.get(i)).filter(|r| r.enabled()) {
            self.choose(row.does.clone(), &mut done);
        }
        // Esc while nothing matches
        done.close |= shown.is_empty() && self.filter.is_empty() && crate::overlay::take_esc(ui.ctx(), layer);
        swallow(ui);
        done
    }

    fn choose<A>(&mut self, does: Does<A>, done: &mut Done<A>) {
        match does {
            Does::Act(act) => {
                done.act = Some(act);
                done.close = true;
            }
            Does::Open(sub) => self.open_sub(sub),
        }
    }

    /// One frame of the list below `at`.
    pub(crate) fn show<A: Clone>(&mut self, ui: &mut Ui, at: Pos2, source: &Source<A>) -> Done<A> {
        let mut done = self.take_keys(ui, source);
        if done.close {
            return done;
        }
        let shown = rows(self, source);
        self.fit(&shown);
        let area = egui::Area::new(source.layer).order(egui::Order::Foreground).fixed_pos(at).constrain(true).show(ui.ctx(), |ui| {
            let rows = |ui: &mut Ui| ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| self.draw(ui, &shown, source)).inner;
            egui::Frame::popup(ui.style()).show(ui, rows).inner
        });
        if let Some(does) = area.inner.and_then(|i| shown.get(i)).map(|r| r.does.clone()) {
            self.choose(does, &mut done);
        }
        let outside = ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
        done.close |= outside;
        done
    }

    /// The rows; the one clicked.
    fn draw<A>(&self, ui: &mut Ui, shown: &[Row<A>], source: &Source<A>) -> Option<usize> {
        let title = match (self.filter.is_empty(), self.sub) {
            (false, _) => self.filter.clone(),
            (true, Some(sub)) => format!("‹ {}", sub.item().name),
            (true, None) => tr("menu-keys-type"),
        };
        ui.label(egui::RichText::new(title).color(theme::palette().muted));
        if let Some(line) = &source.above {
            ui.label(egui::RichText::new(line).color(theme::palette().muted));
        }
        let mut reasons: Vec<&str> = shown.iter().filter_map(|r| r.off.as_deref()).collect();
        reasons.dedup();
        for why in &reasons {
            ui.label(egui::RichText::new(*why).color(theme::palette().muted));
        }
        let clicked = self.draw_rows(ui, shown, source);
        if shown.is_empty() {
            ui.label(tr("menu-keys-none"));
        }
        for why in reasons {
            ui.label(egui::RichText::new(why).color(theme::palette().faint));
        }
        ui.label(egui::RichText::new(tr("menu-keys-hint")).color(theme::palette().faint));
        clicked
    }

    fn draw_rows<A>(&self, ui: &mut Ui, shown: &[Row<A>], source: &Source<A>) -> Option<usize> {
        let mut clicked = None;
        let typed: Vec<&str> = shown.iter().map(|r| r.item.syntax.as_str()).collect();
        let columns = Columns::new(ui, shown.iter().any(|r| r.item.picture().is_some()), shown.iter().any(|r| matches!(r.does, Does::Open(_))), typed);
        let height = (ui.ctx().content_rect().height() * 0.6).max(120.0);
        egui::ScrollArea::vertical().max_height(height).show(ui, |ui| {
            for (i, r) in shown.iter().enumerate() {
                let hint = match r.does {
                    Does::Open(_) => "▸",
                    Does::Act(_) if r.on => "✔",
                    Does::Act(_) => "",
                };
                let button = row::button(ui, source.keys, &r.item, r.item.name.clone(), hint, columns).selected(i == self.mark.sel);
                let response = ui.add_enabled(r.enabled(), button).on_disabled_hover_text(r.off.clone().unwrap_or_default());
                row::dress(ui, &response, &r.item.label(source.keys), r.item.picture().as_ref(), source.icon);
                crate::script::hint(ui.ctx(), &r.item.label(source.keys), response.rect);
                if i == self.mark.sel {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    clicked = Some(i);
                }
            }
        });
        clicked
    }
}

/// What an event writes into the filter: typed letters, those of an input method or a dead key, and pasted text as one line.
fn typed_into_filter(e: &egui::Event) -> Option<String> {
    match e {
        egui::Event::Text(t) | egui::Event::Ime(egui::ImeEvent::Commit(t)) => Some(t.clone()),
        egui::Event::Paste(t) => Some(t.lines().collect::<Vec<_>>().join(" ")),
        _ => None,
    }
}

/// Until an entry is chosen nothing reaches the text. The application's shortcuts are taken before the list is drawn, so
/// every key and input still here is one the text box or the editor would act on.
fn swallow(ui: &mut Ui) {
    use egui::{Event, ImeEvent};
    ui.input_mut(|i| {
        i.events.retain(|e| !matches!(e, Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Ime(ImeEvent::Commit(_) | ImeEvent::Preedit { .. }) | Event::Key { pressed: true, .. }));
    });
}
