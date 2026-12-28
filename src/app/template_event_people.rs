//! The people of "Update from event" (TPL-088, #1215): who the event invited since the note was made is asked one by one (add the line or skip it),
//! who it dropped is asked one by one (strike the line through, remove it, or keep it), and the questions of the keys of #1211 are the same flow.
//! The text part is a pure function of the note: the lines the snapshot knows are found by the person's link or name on an attendee line (LINK-043,
//! LINK-044); any other line is the person's own and is never touched.

use super::person_link::{attendee_list_line, callout_attendee_line};
use super::template_merge::merge_choice_options;
use super::ShaleApp;
use crate::callout::attendees::{person_place, under_heading};
use crate::callout::Kind;
use crate::i18n::{tr, tr_args};
use crate::markdown;
use crate::palette::{self, Answer, Step};
use crate::properties::{self, Value};
use crate::templates::event::Invitee;
use crate::templates::event_details;
use crate::templates::merge::{self, Choice, Decision, Question};
use std::sync::{Arc, Mutex};

/// The source of the palette flow of the questions; like the merge's it is no line of the list.
pub(super) const SOURCE: &str = "event-update";
const ASK: &str = "ask";

/// What is done with the line of a person the event dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Removal {
    Strike,
    Remove,
    Keep,
}

/// One question of the update.
pub(super) enum Q {
    Key(Question),
    Added(Invitee),
    Removed(Invitee),
    /// a line of `{{event:details}}` (TPL-110)
    Detail(event_details::Change),
}

/// The answers: one decision for each key question, whether each invited person is added, and what is done for each dropped person (in the order asked).
pub(crate) struct Decisions {
    pub keys: Vec<Decision>,
    pub added: Vec<bool>,
    pub removed: Vec<Removal>,
    /// whether each change of a detail line is taken
    pub details: Vec<bool>,
}

pub(super) type UpdateDone = Box<dyn FnOnce(&mut ShaleApp, Decisions) + Send>;

struct Asking {
    title: String,
    qs: Vec<Q>,
    summary: String,
    /// how many answers were taken, and the index of the question that is asked now
    taken: usize,
    at: usize,
    keys: Vec<Choice>,
    rest: bool,
    added: Vec<bool>,
    removed: Vec<Removal>,
    details: Vec<bool>,
    done: Option<UpdateDone>,
}

impl Asking {
    fn person_numbers(&self) -> (usize, usize) {
        let person = |q: &&Q| matches!(q, Q::Added(_) | Q::Removed(_));
        (self.qs[..=self.at].iter().filter(person).count(), self.qs.iter().filter(person).count())
    }

    /// The step of the question about a detail line (TPL-110).
    fn detail_step(&self, c: &event_details::Change, footer: String) -> Step {
        let detail = |q: &&Q| matches!(q, Q::Detail(_));
        let (i, n) = (self.qs[..=self.at].iter().filter(detail).count().to_string(), self.qs.iter().filter(detail).count().to_string());
        let header = tr_args("tpl-event-detail-header", &[("title", self.title.as_str()), ("i", i.as_str()), ("n", n.as_str())]);
        let (label, yes, no) = if c.old.is_empty() {
            (tr_args("tpl-event-detail-added", &[("new", c.new.as_str())]), tr("tpl-event-detail-add"), tr("tpl-event-person-skip"))
        } else if c.new.is_empty() {
            (tr_args("tpl-event-detail-removed", &[("old", c.old.as_str())]), tr("tpl-event-person-remove"), tr("tpl-event-person-keep"))
        } else {
            (tr_args("tpl-event-detail-changed", &[("old", c.old.as_str()), ("new", c.new.as_str())]), tr("tpl-event-detail-replace"), tr("tpl-event-person-keep"))
        };
        Step::Choice { label, options: vec![yes, no], header, footer }
    }

    /// The step of the question to ask now (TPL-078, TPL-088).
    fn step(&self) -> Step {
        let footer = self.summary.clone();
        match &self.qs[self.at] {
            Q::Detail(c) => self.detail_step(c, footer),
            Q::Key(q) => {
                let n = self.qs.iter().filter(|q| matches!(q, Q::Key(_))).count();
                let i = self.qs[..=self.at].iter().filter(|q| matches!(q, Q::Key(_))).count();
                let (i, n) = (i.to_string(), n.to_string());
                Step::Choice {
                    label: tr_args("tpl-merge-field", &[("key", q.key.as_str()), ("old", q.old.as_str()), ("new", q.new.as_str())]),
                    options: merge_choice_options(q),
                    header: tr_args("tpl-merge-header", &[("title", self.title.as_str()), ("i", i.as_str()), ("n", n.as_str())]),
                    footer,
                }
            }
            q => {
                let (i, n) = self.person_numbers();
                let (i, n) = (i.to_string(), n.to_string());
                let header = tr_args("tpl-event-person-header", &[("title", self.title.as_str()), ("i", i.as_str()), ("n", n.as_str())]);
                match q {
                    Q::Added(p) => Step::Choice { label: tr_args("tpl-event-person-added", &[("name", p.name.as_str())]), options: vec![tr("tpl-event-person-add"), tr("tpl-event-person-skip")], header, footer },
                    Q::Removed(p) => {
                        Step::Choice { label: tr_args("tpl-event-person-removed", &[("name", p.name.as_str())]), options: vec![tr("tpl-event-person-strike"), tr("tpl-event-person-remove"), tr("tpl-event-person-keep")], header, footer }
                    }
                    Q::Key(_) | Q::Detail(_) => unreachable!("handled above"),
                }
            }
        }
    }

    /// Take the answer `i` of the question that was asked.
    fn take(&mut self, i: usize) {
        match &self.qs[self.at] {
            Q::Key(q) => {
                if let Some(choice) = merge::choices(q.is_list).get(i) {
                    self.keys.push(*choice);
                    self.rest = matches!(choice, Choice::KeepRest | Choice::OverwriteRest);
                }
            }
            Q::Added(_) => self.added.push(i == 0),
            Q::Detail(_) => self.details.push(i == 0),
            Q::Removed(_) => self.removed.push([Removal::Strike, Removal::Remove, Removal::Keep].get(i).copied().unwrap_or(Removal::Keep)),
        }
        self.at += 1;
        // "all the rest" decided the keys that follow
        while self.rest && self.qs.get(self.at).is_some_and(|q| matches!(q, Q::Key(_))) {
            self.at += 1;
        }
    }

    fn finished(&self) -> bool {
        self.at >= self.qs.len()
    }

    fn decisions(&self) -> Decisions {
        let n = self.qs.iter().filter(|q| matches!(q, Q::Key(_))).count();
        Decisions { keys: merge::decide(n, &self.keys), added: self.added.clone(), removed: self.removed.clone(), details: self.details.clone() }
    }
}

impl ShaleApp {
    /// Ask the questions of "Update from event": the keys that differ, then the people invited, then the people dropped, all in the box as one flow.
    /// `done` gets the decisions when the last is answered; Esc drops the flow and `done` never runs (TPL-080). With no question `done` runs at once.
    pub(super) fn ask_update(&mut self, title: String, qs: Vec<Q>, summary: String, done: UpdateDone) {
        let Some(ctx) = self.ctx.clone().filter(|_| !qs.is_empty()) else {
            let asking = Asking { title, qs, summary, taken: 0, at: 0, keys: vec![], rest: false, added: vec![], removed: vec![], details: vec![], done: None };
            return done(self, asking.decisions());
        };
        let slot = Arc::new(Mutex::new(Some(Asking { title, qs, summary, taken: 0, at: 0, keys: vec![], rest: false, added: vec![], removed: vec![], details: vec![], done: Some(done) })));
        let held = slot.clone();
        self.register_palette_handler(SOURCE, Arc::new(move |app, flow| app.update_questions(&held, flow)));
        let asking = palette::Flow::new(SOURCE, ASK, self.palette_context(&ctx));
        if self.palette.flow.is_some() {
            self.palette.begin(asking.clone());
            self.update_questions(&slot, &asking);
        } else {
            self.run_palette_command(&ctx, asking);
        }
    }

    /// The handler of the questions (PAL-014): take the last answer, then ask the next question or finish.
    fn update_questions(&mut self, slot: &Mutex<Option<Asking>>, flow: &palette::Flow) {
        let Some(mut asking) = slot.lock().ok().and_then(|mut s| s.take()) else { return };
        if flow.answers.len() > asking.taken {
            asking.taken = flow.answers.len();
            if let Some(Answer::Choice(i)) = flow.answers.last() {
                asking.take(*i);
            }
        }
        if asking.finished() {
            let decisions = asking.decisions();
            if let Some(done) = asking.done.take() {
                done(self, decisions);
            }
            return;
        }
        self.palette.ask(asking.step());
        if let Ok(mut s) = slot.lock() {
            *s = Some(asking);
        }
    }
}

// ---- the text

/// What is changed in the attendee lines of a note (TPL-088).
#[derive(Default)]
pub(crate) struct Edits {
    /// the lines to add, written as `{{event:attendees}}` writes them
    pub added: Vec<String>,
    /// (how the note writes the person, what to do)
    pub removed: Vec<(String, Removal)>,
    /// (how the note writes the person, the words the old reply may be written with, the new reply word)
    pub replied: Vec<(String, Vec<String>, String)>,
}

/// The words of the headings that make a list an attendee list, compared without case.
pub(super) fn heading_names() -> Vec<String> {
    crate::i18n::tr_all("link-attendees-heading").iter().map(|h| h.trim().to_lowercase()).collect()
}

/// Where the content of a list line starts: (the end of the quote marks, the end of the list marker, is it a list line).
/// The box of a task, in any state the editor knows, is part of the marker (TPL-088, #1683): the content starts after it.
pub(super) fn split_prefix(line: &str) -> (usize, usize, bool) {
    let t = line.trim_start_matches([' ', '>']);
    let quote = line.len() - t.len();
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let marker = if ["- ", "* ", "+ "].iter().any(|m| t.starts_with(m)) {
        2
    } else if digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") ")) {
        digits + 2
    } else {
        return (quote, quote, false);
    };
    let start = match markdown::parse_task_line(&line[quote..]) {
        Some((mark, ..)) => {
            // the mark, the `]` and the blank after it
            let close = quote + mark + 2;
            close + usize::from(line[close..].starts_with(' '))
        }
        None => quote + marker,
    };
    (quote, start, true)
}

/// Has the list line `line` the box of a task?
fn boxed(line: &str) -> bool {
    markdown::parse_task_line(&line[split_prefix(line).0..]).is_some()
}

/// Where the done stamp at the end of a tick box line starts (`✅ 2026-11-26` with the blank before it, TASK-007), else the length
/// of `line` (without its `\r`). The stamp is part of the tick: the person's line is what stands before it, and it stays.
pub(super) fn stamp_start(line: &str) -> usize {
    let start = split_prefix(line).1;
    let stamp = markdown::done_stamp(&line[start..]).filter(|r| boxed(line) && line[start..][r.clone()].ends_with(|c: char| c.is_ascii_digit()) && line[start + r.end..].trim().is_empty());
    stamp.map_or(line.len(), |r| start + r.start)
}

/// The list lines of `text` that are attendee lines (LINK-043, LINK-044), by line number.
pub(super) fn attendee_lines(text: &str, names: &[String]) -> Vec<usize> {
    let front = markdown::front_matter_lines(text);
    text.split('\n')
        .enumerate()
        .filter(|(i, line)| if *i < front { attendee_list_line(text, *i) } else { split_prefix(line).2 && callout_attendee_line(text, *i, names).unwrap_or_else(|| under_heading(text, *i, names)) })
        .map(|(i, _)| i)
        .collect()
}

/// The attendee line of the person written `who` that came from the event: the content starts with it, and no strike-through is on it.
fn person_line(lines: &[String], names: &[String], who: &str) -> Option<usize> {
    attendee_lines(&lines.join("\n"), names).into_iter().find(|i| {
        let line = lines[*i].trim_end_matches('\r');
        let content = &line[split_prefix(line).1..stamp_start(line)];
        // the line the event made is the person and, when there is one, the reply in parentheses: a line that says more is the person's own
        content.starts_with(who) && {
            let rest = &content[who.len()..];
            rest.is_empty() || (rest.starts_with(" (") && rest.ends_with(')'))
        }
    })
}

/// Is there an attendee line in `text` for the person written `who` that the event made (TPL-088)? A dropped person with none is not asked about.
pub(crate) fn line_exists(text: &str, who: &str) -> bool {
    let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    person_line(&lines, &heading_names(), who).is_some()
}

/// Add `new` (a line without its marker) to the first attendee list box of `lines` (TPL-106): into an empty line of it, else as a new open line at its end. False without one.
fn add_to_box(lines: &mut Vec<String>, new: &str) -> bool {
    let text = lines.join("\n");
    let Some(head) = crate::callout::model::find(&text).into_iter().find(|c| c.kind == Kind::Attendees).map(|c| c.lines.start) else { return false };
    let Some((at, lead)) = person_place(&text, head) else { return false };
    *lines = format!("{}{lead}{new}{}", &text[..at], &text[at..]).split('\n').map(str::to_string).collect();
    true
}

/// Add `new` (a line without its marker) at the end of the attendee list of `lines` (TPL-088), with an open box when that list has tick boxes: in an attendee list box; else after the last line of the first list of attendee lines; else under
/// an `Attendees` heading; else in a callout titled so; else as an item of the property `attendees`; else under a new heading at the end of the note.
fn add_line(lines: &mut Vec<String>, new: &str, names: &[String], heading: &str) {
    if add_to_box(lines, new) {
        return;
    }
    let cr = if lines.iter().any(|l| l.ends_with('\r')) { "\r" } else { "" };
    let text = lines.join("\n");
    let found = attendee_lines(&text, names);
    if let Some(first) = found.first() {
        let mut last = *first;
        while found.contains(&(last + 1)) {
            last += 1;
        }
        let (quote, _, _) = split_prefix(lines[last].trim_end_matches('\r'));
        let prefix = lines[last][..quote].to_string();
        // the list has boxes when a line of it on the level of its first one has one: a task nested below a person says nothing
        let level = split_prefix(&lines[*first]).0;
        let tick = if lines[*first..=last].iter().any(|l| split_prefix(l).0 == level && boxed(l.trim_end_matches('\r'))) { "[ ] " } else { "" };
        lines.insert(last + 1, format!("{prefix}- {tick}{new}{cr}"));
        return;
    }
    let under = markdown::find_headings(&text).into_iter().find(|(at, _, title)| *at >= markdown::front_matter_lines(&text) && names.contains(&markdown::heading_plain(title).to_lowercase()));
    if let Some((at, _, _)) = under {
        if lines.get(at + 1).is_some_and(|l| l.trim().is_empty()) {
            lines.insert(at + 2, format!("- {new}{cr}"));
            if lines.get(at + 3).is_some_and(|l| !l.trim().is_empty()) {
                lines.insert(at + 3, cr.to_string());
            }
        } else {
            lines.splice(at + 1..at + 1, [cr.to_string(), format!("- {new}{cr}"), cr.to_string()]);
        }
        return;
    }
    let callout = crate::callout::model::find(&text).into_iter().find(|c| c.title.as_deref().is_some_and(|t| names.contains(&markdown::heading_plain(t).to_lowercase())));
    if let Some(c) = callout {
        let last = c.body.end.max(c.lines.start + 1) - 1;
        lines.insert(last + 1, format!("> - {new}{cr}"));
        return;
    }
    let property = markdown::front_matter_values(&text).into_iter().find(|(k, _)| k.eq_ignore_ascii_case("attendees"));
    if let Some((_, mut items)) = property {
        items.push(new.to_string());
        *lines = properties::write(&text, "attendees", &Value::List(items)).split('\n').map(str::to_string).collect();
        return;
    }
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.extend([cr.to_string(), format!("## {heading}{cr}"), cr.to_string(), format!("- {new}{cr}"), String::new()]);
}

/// `text` with `edits` done (TPL-088). A line that is not an attendee line of the event's people is never touched.
pub(crate) fn apply(text: &str, edits: &Edits, removed_word: &str) -> String {
    let (names, heading) = (heading_names(), tr("link-attendees-heading"));
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    for (who, old_words, new_word) in &edits.replied {
        let Some(i) = person_line(&lines, &names, who) else { continue };
        let line = lines[i].trim_end_matches('\r').to_string();
        let cr = &lines[i][line.len()..];
        let (_, start, _) = split_prefix(&line);
        let stamp = stamp_start(&line);
        let rest = &line[start + who.len()..stamp];
        if old_words.iter().any(|w| rest == format!(" ({w})")) {
            lines[i] = format!("{}{who} ({new_word}){}{cr}", &line[..start], &line[stamp..]);
        }
    }
    for (who, how) in &edits.removed {
        let Some(i) = person_line(&lines, &names, who) else { continue };
        let line = lines[i].trim_end_matches('\r').to_string();
        let cr = lines[i][line.len()..].to_string();
        let (_, start, _) = split_prefix(&line);
        match how {
            Removal::Strike => {
                let stamp = stamp_start(&line);
                lines[i] = format!("{}~~{}~~ ({removed_word}){}{cr}", &line[..start], &line[start..stamp], &line[stamp..]);
            }
            Removal::Remove => {
                lines.remove(i);
            }
            Removal::Keep => {}
        }
    }
    for new in &edits.added {
        add_line(&mut lines, new, &names, &heading);
    }
    lines.join("\n")
}
