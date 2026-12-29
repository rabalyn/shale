//! The end of the log of a failed job (FRG-234, #1501): in the detail of a run, a failed job whose id is known has a button that asks for its log; the last lines come back as
//! plain text and are drawn in a box of a fixed height.
//!
//! **A log is untrusted text and can hold a secret that a job printed.** So: nothing is asked without the click, and one click is one request; the window holds **one** log at
//! a time, in memory only (never in a file, the index, a note or a draft, and no line of it is in a log line, a message or a `Debug` output, [`JobLog`] names only counts); it is
//! drawn line by line as a plain label in a monospace font, never as Markdown, a link, a picture or a chip, and an address in it is text; and it goes when it is hidden, when
//! another item is shown, when the person refreshes the detail or closes it, when the tab is not drawn and when the account is removed. An answer that comes after that is dropped.
//! The 10 s poll of a live run neither drops it nor asks for it again.

use super::state::ForgeState;
use super::*;
use crate::theme;
use eframe::egui::{self, RichText, Ui};

/// The height of the box that holds the lines, in points.
const BOX_HEIGHT: f32 = 260.0;

/// What the window holds of the one log it shows.
#[derive(Debug)]
enum Body {
    /// The request is on its way.
    Loading,
    Lines(JobLog),
    /// The words of why it could not be had.
    Failed(String),
}

/// The log of one job of one run, and what is needed to draw its heading.
#[derive(Debug)]
struct Open {
    key: ItemKey,
    job: String,
    /// The job's name, as the detail shows it (already cleaned).
    name: String,
    body: Body,
}

/// How a job's button looks, by what the window holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// Not asked: "Show the end of the log".
    Show,
    /// The request is on its way.
    Loading,
    /// Shown: the same button hides it.
    Hide,
}

/// What a frame's drawing wants done with the log, after the borrow of the drawing ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Hide,
    /// A request for the log again (Try again).
    Again,
}

/// The one log of the window, and whether a frame drew it since the last tick.
#[derive(Debug, Default)]
pub struct JobLogState {
    open: Option<Open>,
    /// The detail that holds the log was drawn since the last tick: a log that is not drawn is hidden (a tab that is not shown, a detail that is closed).
    seen: bool,
}

impl JobLogState {
    /// How the button of job `job` of run `key` looks.
    pub fn look(&self, key: &ItemKey, job: &str) -> Look {
        match &self.open {
            Some(o) if o.key == *key && o.job == job => match o.body {
                Body::Loading => Look::Loading,
                Body::Lines(_) | Body::Failed(_) => Look::Hide,
            },
            _ => Look::Show,
        }
    }

    /// Whether a log of the run `key` is held (shown, on its way or failed).
    pub fn holds(&self, key: &ItemKey) -> bool {
        self.open.as_ref().is_some_and(|o| o.key == *key)
    }

    /// The button of a job was pressed to ask: whatever was held goes, and the request is made (one for the click). None while the request of this job is on its way already.
    pub fn ask(&mut self, key: &ItemKey, job: &str, name: &str) -> Option<ForgeCommand> {
        if self.look(key, job) == Look::Loading {
            return None;
        }
        self.open = Some(Open { key: key.clone(), job: job.to_string(), name: name.to_string(), body: Body::Loading });
        Some(ForgeCommand::JobLog { key: key.clone(), job: job.to_string() })
    }

    /// The log is hidden: it goes from memory.
    pub fn hide(&mut self) {
        self.open = None;
    }

    /// What the source delivered: kept when it is the answer to the request that is on its way, else dropped (a late answer for another job, another item, a log that was
    /// hidden meanwhile or one that was answered already).
    pub fn arrived(&mut self, key: &ItemKey, job: &str, log: JobLog) {
        if let Some(o) = self.on_its_way(key, job) {
            o.body = Body::Lines(log);
        }
    }

    /// The request failed: the words are shown, when it is the one on its way.
    pub fn failed(&mut self, key: &ItemKey, job: &str, why: String) {
        if let Some(o) = self.on_its_way(key, job) {
            o.body = Body::Failed(why);
        }
    }

    fn on_its_way(&mut self, key: &ItemKey, job: &str) -> Option<&mut Open> {
        self.open.as_mut().filter(|o| o.key == *key && o.job == job && matches!(o.body, Body::Loading))
    }

    /// The person refreshed the detail of `key`, or its item is gone: its log goes.
    pub fn drop_item(&mut self, key: &ItemKey) {
        if self.holds(key) {
            self.open = None;
        }
    }

    /// The account was removed: its log goes.
    pub fn drop_account(&mut self, account: &str) {
        if self.open.as_ref().is_some_and(|o| o.key.r.account == account) {
            self.open = None;
        }
    }

    /// Once in every frame, before the views are drawn: the log goes when the detail was not drawn since the last tick (hidden) or when the tab does not show its run any more
    /// (`shown` says whether a tab has the item selected).
    pub fn settle(&mut self, shown: impl Fn(&ItemKey) -> bool) {
        let drawn = std::mem::take(&mut self.seen);
        if self.open.as_ref().is_some_and(|o| !drawn || !shown(&o.key)) {
            self.open = None;
        }
    }

    /// The detail of `key` is drawn in this frame and holds the log (kept from being hidden by [`JobLogState::settle`]).
    fn touch(&mut self, key: &ItemKey) {
        if self.holds(key) {
            self.seen = true;
        }
    }
}

/// The button of a failed job: drawn for a job of a run that failed and whose id the forge gave (FRG-234); a press asks for its log (once), or hides it.
pub fn button(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, c: &Check) {
    if key.r.kind != ItemKind::Run || c.ci != Ci::Failed || c.job.is_empty() {
        return;
    }
    let look = st.job_log.look(key, &c.job);
    let (label, hover, enabled) = match look {
        Look::Show => (crate::i18n::tr("forge-log-show"), crate::i18n::tr("forge-log-show-hover"), true),
        Look::Loading => (crate::i18n::tr("forge-log-loading"), crate::i18n::tr("forge-log-loading"), false),
        Look::Hide => (crate::i18n::tr("forge-log-hide"), crate::i18n::tr("forge-log-memory"), true),
    };
    let b = ui.add_enabled(enabled, egui::Button::new(RichText::new(label).size(12.0)).small()).on_hover_text(hover.as_str()).on_disabled_hover_text(hover.as_str());
    st.rects.push((format!("forge:log:{}", c.job), b.rect));
    if !b.clicked() {
        return;
    }
    match look {
        Look::Show => ask(st, key, &c.job, &c.name),
        Look::Hide => st.job_log.hide(),
        Look::Loading => {}
    }
}

/// Makes the request of a click: the state holds the log as on its way, the source gets the command.
fn ask(st: &mut ForgeState, key: &ItemKey, job: &str, name: &str) {
    if let Some(cmd) = st.job_log.ask(key, job, name) {
        st.send_cmd(cmd);
    }
}

/// The box of the log under the CI row of the run `key`, when the window holds one for it.
pub fn show(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey) {
    st.job_log.touch(key);
    let action = match st.job_log.open.as_ref().filter(|o| o.key == *key) {
        Some(open) => draw(ui, &mut st.rects, open),
        None => return,
    };
    match action {
        Action::None => {}
        Action::Hide => st.job_log.hide(),
        Action::Again => {
            let again = st.job_log.open.as_ref().map(|o| (o.job.clone(), o.name.clone()));
            if let Some((job, name)) = again {
                // (the request that failed is over: this click is a new one)
                st.job_log.hide();
                ask(st, key, &job, &name);
            }
        }
    }
}

fn draw(ui: &mut Ui, rects: &mut Vec<(String, egui::Rect)>, open: &Open) -> Action {
    let pal = theme::palette();
    let mut action = Action::None;
    ui.add_space(4.0);
    ui.group(|ui| {
        ui.horizontal_wrapped(|ui| {
            crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr_args("forge-log-title", &[("name", open.name.as_str())])).strong().size(12.5)));
            let hide = ui.small_button(crate::i18n::tr("forge-log-hide"));
            rects.push(("forge:log-hide".into(), hide.rect));
            if hide.clicked() {
                action = Action::Hide;
            }
        });
        match &open.body {
            Body::Loading => {
                crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr("forge-log-loading")).color(pal.muted).size(12.5)));
            }
            Body::Failed(why) => {
                crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr_args("forge-log-failed", &[("why", why.as_str())])).color(pal.link_missing).size(12.5)));
                let again = ui.small_button(crate::i18n::tr("forge-retry"));
                rects.push(("forge:log-retry".into(), again.rect));
                if again.clicked() {
                    action = Action::Again;
                }
            }
            Body::Lines(log) => lines(ui, open, log),
        }
        crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr("forge-log-memory")).color(pal.muted).size(11.5)));
    });
    action
}

/// The lines, as plain labels in a monospace font in a box of a fixed height that draws only the rows in view and opens at the last line; the words that say it is only the end come first.
fn lines(ui: &mut Ui, open: &Open, log: &JobLog) {
    let pal = theme::palette();
    if log.cut {
        crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr("forge-log-cut")).color(pal.muted).size(12.0)));
    }
    if log.lines.is_empty() {
        crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr("forge-log-empty")).color(pal.muted).size(12.5)));
        return;
    }
    let row = ui.text_style_height(&egui::TextStyle::Monospace);
    // (all lines are drawn while something is selected, so that a copy lacks none of them, TXT-005)
    let whole = crate::text_select::keeps_all(ui);
    let area = egui::ScrollArea::both().id_salt(("forge-job-log", open.key.r.account.as_str(), open.key.r.repo.as_str(), open.key.id.as_str(), open.job.as_str())).auto_shrink([false, false]).max_height(BOX_HEIGHT).stick_to_bottom(true);
    let draw = |ui: &mut Ui, range: std::ops::Range<usize>| {
        for line in &log.lines[range] {
            // (a plain label: the text is never read as Markdown, an address or a link in it is only text)
            crate::text_select::label(ui, egui::Label::new(RichText::new(line.as_str()).monospace().size(12.0)).extend());
        }
    };
    if whole {
        area.show(ui, |ui| draw(ui, 0..log.lines.len()));
    } else {
        area.show_rows(ui, row, log.lines.len(), draw);
    }
}
