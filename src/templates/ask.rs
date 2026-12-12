//! Asking the prompts of a template (TPL-004) before anything is made. The asking itself is the UI's:
//! it asks them as the palette's steps (PAL-010 to PAL-015, `app/templates.rs`); this is what it asks and what it hands back.

use super::expand::{self, Context, Expanded, Mode, Prompt};
use super::model::Template;
use std::ops::Range;
use std::path::PathBuf;

/// What the finished flow makes (TPL-008, TPL-012).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// a new note in this folder (empty: the top of the vault, or the template's own `folder`)
    NewNote { folder: PathBuf },
    /// the text goes into `note`, in place of the bytes `replace` of it (the selection when it was started)
    Insert { note: PathBuf, replace: Range<usize> },
    /// a capture (TPL-030): the text is shown in the capture window and goes to the target of the template; `new_note_in` is
    /// the folder of a capture that makes a new note (empty: the template's own `folder`), none for a target in a note
    Capture { new_note_in: Option<PathBuf> },
}

impl Target {
    pub fn mode(&self) -> Mode {
        match self {
            Target::NewNote { .. } => Mode::NewNote,
            Target::Insert { .. } => Mode::Insert,
            Target::Capture { new_note_in: Some(_) } => Mode::NewNote,
            Target::Capture { new_note_in: None } => Mode::Capture,
        }
    }
}

/// A template being started: its questions, and the answers so far.
#[derive(Clone)]
pub struct Flow {
    pub template: Template,
    pub target: Target,
    pub ctx: Context,
    asks: Vec<Prompt>,
    /// the name of a new note, while it is not asked yet (only a template that uses `{{title}}` asks it)
    name: Option<Prompt>,
    answers: Vec<String>,
    /// the people picked so far for the question that is asked now, when it is one for people (TPL-066)
    picked: Vec<String>,
    /// the keys of the rows of the event step that is asked now, by row: the answer is the number of a row (TPL-081)
    pub event_keys: Vec<String>,
}

impl Flow {
    pub fn new(template: Template, target: Target, ctx: Context) -> Flow {
        let mode = target.mode();
        let name = (mode == Mode::NewNote && expand::uses_title(&template, mode)).then(|| Prompt { label: "Name".into(), choices: vec![], people: false, event: false });
        let asks = expand::prompts(&template, mode);
        Flow { template, target, ctx, asks, name, answers: Vec::new(), picked: Vec::new(), event_keys: Vec::new() }
    }

    /// The question to ask now: the name of a new note first, then the prompts of the template in the order of their first
    /// use. None: everything is answered.
    pub fn current(&self) -> Option<&Prompt> {
        self.name.as_ref().or_else(|| self.asks.get(self.answers.len()))
    }

    /// The name of the new note is known already (the person typed it before the rule was found, TPL-043): it is the `title`, and the name is not
    /// asked again. An empty name changes nothing.
    pub fn titled(mut self, name: &str) -> Flow {
        if !name.trim().is_empty() {
            self.ctx.title = name.trim().to_string();
            self.name = None;
        }
        self
    }

    /// Is the question to ask now the name of a new note (not one of the template's prompts)?
    pub fn asks_name(&self) -> bool {
        self.name.is_some()
    }

    pub fn done(&self) -> bool {
        self.current().is_none()
    }

    /// Answer `current()` and go on to the next.
    pub fn answer(&mut self, text: String) {
        if self.name.take().is_some() {
            self.ctx.title = text;
        } else if self.answers.len() < self.asks.len() {
            self.answers.push(text);
        }
    }

    /// The names picked so far for the question for people that is asked now (TPL-066).
    pub fn picked(&self) -> &[String] {
        &self.picked
    }

    /// One more name for the question for people: it is asked again (PAL-041). The question is answered by [`Flow::answer`] with
    /// the lines of the people, which the caller makes from [`Flow::picked`] when the person ended it.
    pub fn pick(&mut self, name: String) {
        self.picked.push(name);
    }

    /// Answer the question for people with `lines` (one per person, written for the note) and go on to the next question.
    pub fn answer_people(&mut self, lines: &[String]) {
        self.picked.clear();
        self.answer(lines.join("\n"));
    }

    /// `pattern` (a part of the capture's target) with the answers so far.
    pub fn pattern(&self, pattern: &str) -> String {
        expand::expand_pattern(&self.template, self.target.mode(), &self.answers, &self.ctx, pattern)
    }

    /// The text, the cursor and the file name; what is not answered has its default.
    pub fn expand(&self) -> Expanded {
        expand::expand(&self.template, self.target.mode(), &self.answers, &self.ctx)
    }
}
