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
    /// the text goes into the open note, where it was started (TPL-012, TPL-100)
    Insert(InsertAt),
    /// a capture (TPL-030): the text is shown in the capture window and goes to the target of the template; `new_note_in` is
    /// the folder of a capture that makes a new note (empty: the template's own `folder`), none for a target in a note
    Capture { new_note_in: Option<PathBuf> },
    /// the new note of a selection turned into a note (EDIT-455), in a folder that has a rule
    Split { split: Box<Split>, folder: PathBuf, name: String, text: String },
}

/// Where a template is inserted, as it was when the person started it: nothing goes anywhere else (TPL-100).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertAt {
    /// the vault of the note
    pub root: PathBuf,
    pub note: PathBuf,
    /// the bytes of `seen` the text replaces (the selection)
    pub replace: Range<usize>,
    /// the text of the note
    pub seen: std::sync::Arc<String>,
}

/// The text a person turns into a note (EDIT-450): the note it is in, as it was, and the bytes of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Split {
    pub rel: PathBuf,
    pub seen: std::sync::Arc<String>,
    /// without the blank lines in front and the white space behind
    pub sel: Range<usize>,
}

impl Target {
    pub fn mode(&self) -> Mode {
        match self {
            Target::NewNote { .. } | Target::Split { .. } => Mode::NewNote,
            Target::Insert(_) => Mode::Insert,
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
    /// the people picked so far for the question that is asked now, when it is one for people (TPL-089)
    picked: Vec<String>,
    /// the group picked among them whose answer, the link or all its people, is asked now (PPL-041)
    group_asked: Option<String>,
    /// the groups picked so far: the entry of the list and whether all its people are inserted, not the link (PPL-041)
    groups: Vec<(String, bool)>,
    /// a question was answered with text (a name, a choice, people) or a text was handed in from outside, so what the flow makes holds more than the template (#1509)
    given: bool,
    /// the text handed in from outside, which is in the flow only (in its selection when the template reads one) until the questions are answered (#1509)
    handed: Option<String>,
}

impl Flow {
    pub fn new(template: Template, target: Target, ctx: Context) -> Flow {
        let mode = target.mode();
        let name = (mode == Mode::NewNote && expand::uses_title(&template, mode)).then(|| Prompt { label: "Name".into(), choices: vec![], people: false, event: false });
        let asks = expand::prompts(&template, mode);
        Flow { template, target, ctx, asks, name, answers: Vec::new(), picked: Vec::new(), group_asked: None, groups: Vec::new(), given: false, handed: None }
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

    /// A text was handed in from outside (`shale capture <key> <text>`), not the selection of the open note, which is still in the note (#1509).
    pub fn handed_in(mut self, text: Option<&str>) -> Flow {
        self.handed = text.filter(|t| !t.trim().is_empty()).map(str::to_string);
        self.given |= self.handed.is_some();
        self
    }

    /// The text handed in from outside ([`Flow::handed_in`]), whether or not the template uses it.
    pub fn handed_text(&self) -> Option<&str> {
        self.handed.as_deref()
    }

    /// Does what the flow makes hold text that is nowhere else: a question was answered with non-blank text, or a text was handed in (#1509)?
    pub fn gave_text(&self) -> bool {
        self.given
    }

    /// Answer `current()` and go on to the next.
    pub fn answer(&mut self, text: String) {
        self.given |= !text.trim().is_empty();
        if self.name.take().is_some() {
            self.ctx.title = text;
        } else if self.answers.len() < self.asks.len() {
            self.answers.push(text);
        }
    }

    /// The names picked so far for the question for people that is asked now (TPL-089).
    pub fn picked(&self) -> &[String] {
        &self.picked
    }

    /// One more name for the question for people: it is asked again (PAL-041). The question is answered by [`Flow::answer`] with
    /// the lines of the people, which the caller makes from [`Flow::picked`] when the person ended it.
    pub fn pick(&mut self, name: String) {
        self.picked.push(name);
    }

    /// The entry `entry` of the list is a group (PPL-041): what to insert for it, the link or its people, is asked now.
    pub fn ask_group(&mut self, entry: String) {
        self.group_asked = Some(entry);
    }

    /// The group whose answer is asked now, taken: the question is answered.
    pub fn take_group_asked(&mut self) -> Option<String> {
        self.group_asked.take()
    }

    /// The entry of the group that is asked about now.
    pub fn asked_group(&self) -> Option<&str> {
        self.group_asked.as_deref()
    }

    /// Is the answer for a group asked now?
    pub fn group_asked(&self) -> bool {
        self.group_asked.is_some()
    }

    /// The group `entry` is picked with its answer: `people` is all its people, else the link (PPL-041).
    pub fn answer_group(&mut self, entry: String, people: bool) {
        self.groups.push((entry.clone(), people));
        self.picked.push(entry);
    }

    /// What was answered for the picked group `entry`: Some(all its people) or Some(false) for the link; None for a name that is no group.
    pub fn group_answer(&self, entry: &str) -> Option<bool> {
        self.groups.iter().find(|(e, _)| e == entry).map(|(_, people)| *people)
    }

    /// Answer the question for people with `lines` (one per person, written for the note) and go on to the next question.
    pub fn answer_people(&mut self, lines: &[String]) {
        self.picked.clear();
        self.groups.clear();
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
