//! "Waiting changes" of an account (EXT-599): each change with what it wants, when and why it waits,
//! the files that cannot be read and what is to be said once. Arrows go from answer to answer, Enter
//! gives it, Esc goes back.

use super::conflict;
use super::keys::Act;
use super::state::{Form, ListsState};
use super::text;
use super::view::{button, small, Click, Env};
use crate::i18n::{tr, tr_args};
use crate::list_model::*;
use eframe::egui::{self, RichText, TextStyle, Ui};

/// What an answer does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Do {
    Ask(Ask),
    Dismiss,
}

/// One thing drawn, top to bottom.
#[derive(Debug, PartialEq, Eq)]
pub enum Item {
    Title(String),
    Words(String),
    Answer(String, Do),
}

fn answer(words: String, ask: Ask) -> Item {
    Item::Answer(words, Do::Ask(ask))
}

fn wanted(change: &PendingChange) -> String {
    let value = conflict::value(&change.wanted);
    match change.op {
        Op::Add => tr_args("shared-lists-wants-add", &[("value", &value)]),
        Op::Done => tr("shared-lists-wants-tick"),
        Op::PutBack => tr("shared-lists-wants-put-back"),
        Op::Amount => tr_args("shared-lists-wants-amount", &[("value", &value)]),
    }
}

fn answers(change: &PendingChange, writable: bool) -> Vec<Item> {
    let id = change.id.clone();
    let discard = || answer(tr("shared-lists-discard"), Ask::Discard { change: id.clone() });
    let again = || answer(tr("shared-lists-send-again"), Ask::SendAgain { change: id.clone() });
    match &change.status {
        Status::Waiting | Status::OtherAddress => vec![discard()],
        Status::Sending => Vec::new(),
        Status::NotKnown { can_send_again } => (writable && *can_send_again).then(again).into_iter().chain([discard()]).collect(),
        Status::Refused(_) => writable.then(again).into_iter().chain([discard()]).collect(),
        Status::Different { .. } => {
            let keep = answer(tr("shared-lists-keep-theirs"), Ask::KeepTheirs { change: id.clone() });
            let take = writable.then(|| answer(tr("shared-lists-take-mine"), Ask::TakeMine { change: id.clone(), amount: None }));
            [keep].into_iter().chain(take).collect()
        }
        Status::Choose(found) => {
            let chosen = |c: &Candidate| Item::Answer(text::name(&c.name), Do::Ask(Ask::Choose { change: id.clone(), candidate: c.id.clone() }));
            found.iter().filter(|_| writable).map(chosen).chain([discard()]).collect()
        }
    }
}

fn file_why(why: &FileWhy) -> String {
    match why {
        FileWhy::Link => tr("shared-lists-file-link"),
        FileWhy::NotAFile => tr("shared-lists-file-not-a-file"),
        FileWhy::TooBig => tr("shared-lists-file-too-big"),
        FileWhy::Io(words) => format!("{} {}", tr("shared-lists-file-io"), text::clean(words)),
        FileWhy::Damaged => tr("shared-lists-file-damaged"),
        FileWhy::Newer => tr("shared-lists-file-newer"),
        FileWhy::WrongPlace => tr("shared-lists-file-wrong-place"),
        FileWhy::BadName => tr("shared-lists-file-bad-name"),
    }
}

fn of_change(change: &PendingChange, writable: bool) -> Vec<Item> {
    let list = change.list_name.as_deref().map_or_else(|| tr("shared-lists-list-gone"), text::name);
    let mut out = vec![Item::Title(format!("{} · {list}", text::name(&change.name)))];
    out.push(Item::Words(format!("{} · {}", wanted(change), text::when(change.at))));
    out.push(Item::Words(text::status(&change.status)));
    match &change.status {
        Status::Refused(why) => out.push(Item::Words(text::why(why))),
        Status::Different { now } => out.push(Item::Words(tr_args("shared-lists-theirs", &[("value", &conflict::value(now))]))),
        _ => {}
    }
    out.extend(answers(change, writable));
    out
}

fn of_notice(notice: &Notice) -> String {
    match notice {
        Notice::NotAsWanted { list, name } => tr_args("shared-lists-notice-not-as-wanted", &[("name", &text::name(name)), ("list", &text::name(list))]),
        Notice::Stopped { why, .. } => tr_args("shared-lists-notice-stopped", &[("why", &text::why(why))]),
    }
}

/// Everything "Waiting changes" shows of an account.
pub fn items(waiting: &Waiting) -> Vec<Item> {
    let writable = waiting.no_write.is_none();
    let mut out = Vec::new();
    if !waiting.notices.is_empty() {
        out.extend(waiting.notices.iter().map(|n| Item::Words(of_notice(n))));
        out.push(Item::Answer(tr("shared-lists-dismiss"), Do::Dismiss));
    }
    for file in &waiting.unreadable {
        out.push(Item::Title(text::clean(&file.file)));
        out.push(Item::Words(file_why(&file.why)));
        out.push(answer(tr("shared-lists-put-aside"), Ask::PutAside { file: file.file.clone() }));
    }
    out.extend(waiting.changes.iter().flat_map(|c| of_change(c, writable)));
    if out.is_empty() {
        out.push(Item::Words(tr("shared-lists-nothing-waits")));
    }
    out
}

fn answers_of(items: &[Item]) -> Vec<&Do> {
    items
        .iter()
        .filter_map(|i| match i {
            Item::Answer(_, what) => Some(what),
            _ => None,
        })
        .collect()
}

impl ListsState {
    /// The keys while "Waiting changes" is open; false for those it leaves to the view.
    pub(super) fn waiting_keys(&mut self, form: Form, act: Act, source: &mut dyn Source) -> bool {
        let Some(account) = self.place(form).held.clone() else { return false };
        let items = items(&account.waiting);
        let answers = answers_of(&items);
        let last = answers.len().saturating_sub(1);
        let pick = self.place(form).edit.pick.min(last);
        let to = match act {
            Act::Up | Act::PrevPane => pick.saturating_sub(1),
            Act::Down | Act::NextPane => (pick + 1).min(last),
            Act::First | Act::PageUp => 0,
            Act::Last | Act::PageDown => last,
            Act::Open => {
                if let Some(what) = answers.get(pick) {
                    self.do_waiting(form, (*what).clone(), source);
                }
                pick
            }
            Act::Back | Act::Waiting => {
                self.place_mut(form).edit.waiting = false;
                return true;
            }
            Act::Refresh | Act::OpenPage | Act::Account => return false,
            _ => return true,
        };
        let edit = &mut self.place_mut(form).edit;
        edit.pick = to;
        edit.pick_moved = true;
        true
    }

    /// Gives an answer of "Waiting changes".
    pub(super) fn do_waiting(&mut self, form: Form, what: Do, source: &mut dyn Source) {
        match what {
            Do::Ask(ask) => {
                self.send_or_say(form, ask, source);
            }
            Do::Dismiss => {
                let Some(key) = self.place(form).list.as_ref().map(|l| l.key.clone()) else { return };
                source.dismiss(&key);
                self.update(&*source);
                self.moved(form);
            }
        }
    }
}

/// Draws "Waiting changes" in place of the panes.
pub(super) fn show(ui: &mut Ui, st: &mut ListsState, env: &Env, clicks: &mut Vec<Click>) {
    let Some(account) = st.place(env.form).held.clone() else { return };
    ui.horizontal_wrapped(|ui| {
        let title = tr_args("shared-lists-waiting-of", &[("account", &text::name(&account.name))]);
        ui.label(RichText::new(title).text_style(TextStyle::Heading));
        button(ui, st, env, tr("shared-lists-back"), Act::Back, clicks);
    });
    let items = items(&account.waiting);
    let last = answers_of(&items).len().saturating_sub(1);
    let place = st.place_mut(env.form);
    let pick = place.edit.pick.min(last);
    place.edit.pick = pick;
    let moved = std::mem::take(&mut place.edit.pick_moved);
    let mut rects = Vec::new();
    egui::ScrollArea::vertical().id_salt(("shared-lists-waiting", env.form)).auto_shrink([false, false]).show(ui, |ui| {
        let mut at = 0;
        for item in &items {
            match item {
                Item::Title(words) => {
                    ui.separator();
                    ui.add(egui::Label::new(RichText::new(words).strong()).wrap());
                }
                Item::Words(words) => {
                    ui.add(egui::Label::new(small(words.as_str())).wrap());
                }
                Item::Answer(words, what) => {
                    let chosen = at == pick;
                    let resp = ui.button(words.as_str());
                    if chosen && env.active {
                        let stroke = egui::Stroke::new(2.0, crate::theme::palette().accent);
                        ui.painter().rect_stroke(resp.rect, 4.0, stroke, egui::StrokeKind::Outside);
                    }
                    if chosen && moved {
                        resp.scroll_to_me(None);
                    }
                    rects.push((format!("answer:{at}"), resp.rect));
                    if crate::clickable::pointer(resp).clicked() {
                        clicks.push(Click::Do(what.clone()));
                    }
                    at += 1;
                }
            }
        }
    });
    rects.into_iter().for_each(|(name, rect)| st.note(|| name, rect));
}
