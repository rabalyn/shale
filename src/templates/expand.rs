//! The expansion engine (TPL-003 to TPL-007, TPL-060, TPL-061): a pure function of the template, the
//! answers to its prompts and the context (the clock, the selection, the clipboard, the link). It
//! replaces the placeholders of TPL-003 and nothing else: there is no expression, no loop, no include
//! and no script, and a `{{…}}` that is not a placeholder stays as written. Each value is written for
//! the place where it lands (`escape`), and what was written is never read for placeholders again,
//! because the template's text is scanned once and the values go only into the output.

use super::escape::{self, Place};
use super::event::{self, EventValues, Field};
use super::model::Template;

/// A question the template asks (TPL-004): `{{prompt:Label}}` is text, `{{prompt:Label|a|b}}` a choice, `{{people:Label}}` a
/// repeated question for people (TPL-089); its answer is one line per person, already written for the note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub label: String,
    pub choices: Vec<String>,
    pub people: bool,
    /// the question for the calendar event that `{{event:…}}` is filled from (TPL-081); its answer is the key of the event, empty for none
    pub event: bool,
}

impl Prompt {
    pub fn is_choice(&self) -> bool {
        !self.choices.is_empty()
    }

    /// The answer when none is given: the first choice, else nothing.
    pub fn default_answer(&self) -> String {
        self.choices.first().cloned().unwrap_or_default()
    }
}

/// What the text is made for: a new note also has a file name, an insertion has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    NewNote,
    Insert,
    /// the text of a capture into a note (TPL-032): the patterns of its target (`file`, `heading`, `date-heading`) are read like the text
    Capture,
}

/// A moment in local time (TPL-003).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl Stamp {
    /// The local time of the UTC second `utc`.
    pub fn from_utc(utc: i64) -> Stamp {
        let (days, secs) = crate::time::utc_to_local(utc);
        let (year, month, day) = crate::time::civil_from_days(days);
        Stamp { year, month, day, hour: (secs / 3600) as u32, minute: (secs % 3600 / 60) as u32, second: (secs % 60) as u32 }
    }

    pub fn now() -> Stamp {
        Stamp::from_utc(crate::time::now())
    }

    /// The day number of the date (days since 1970-01-01).
    fn days(&self) -> i64 {
        crate::time::days_from_civil(self.year, self.month, self.day)
    }

    /// The same time of the day on the day number `days`.
    fn on(&self, days: i64) -> Stamp {
        let (year, month, day) = crate::time::civil_from_days(days);
        Stamp { year, month, day, ..*self }
    }

    /// The ISO week-year and the ISO week number (TPL-070): the year and the week count of the Thursday of the date's week, with
    /// Monday first whatever `week_starts_monday` says.
    fn iso_week(&self) -> (i32, u32) {
        let days = self.days();
        let thursday = days - i64::from(crate::time::weekday(days)) + 3;
        let (year, _, _) = crate::time::civil_from_days(thursday);
        (year, ((thursday - crate::time::days_from_civil(year, 1, 1)) / 7 + 1) as u32)
    }

    /// The first day of the date's week (TPL-087): a Monday, or a Sunday when `monday` is false.
    fn week_start(&self, monday: bool) -> Stamp {
        let days = self.days();
        let since_monday = i64::from(crate::time::weekday(days));
        self.on(days - if monday { since_monday } else { (since_monday + 1) % 7 })
    }
}

/// What the placeholders read besides the answers (TPL-003, TPL-005).
#[derive(Clone, Debug)]
pub struct Context {
    /// `{{title}}`: the name of the new note, without `.md`
    pub title: String,
    pub now: Stamp,
    /// `{{selection}}`
    pub selection: String,
    /// `{{clipboard}}`
    pub clipboard: String,
    /// `{{link}}`: the link to the note that was open, as the vault writes it
    pub link: String,
    /// `week_starts_monday`: where `{{week:start}}` and `{{week:end}}` put the week (TPL-087)
    pub week_monday: bool,
    /// The note properties of the installed sinks (EXT-134): the keys an add-on's template may not set (TPL-062). Filled from the
    /// sinks that are known now.
    pub sink_keys: Vec<String>,
    /// The `front_keys` of an add-on's template whose sink is off in this vault (EXT-153): they are dropped from the new note as well, and
    /// only while the sink is off. Filled by the window for the template it starts; empty otherwise.
    pub off_keys: Vec<String>,
    /// The event `{{event:…}}` is filled from (TPL-081); none: no event was chosen. Set by the window when the question for the event is answered.
    pub event: Option<EventValues>,
}

impl Context {
    pub fn new(now: Stamp) -> Context {
        Context { title: String::new(), now, selection: String::new(), clipboard: String::new(), link: String::new(), week_monday: true, sink_keys: crate::sinks::new_note::properties(), off_keys: Vec::new(), event: None }
    }
}

/// The result: the text, the byte of it where the cursor goes (the end without `{{cursor}}`, TPL-006) and the file name
/// of a new note (without `.md`, TPL-007).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expanded {
    pub text: String,
    pub cursor: usize,
    pub file_name: String,
}

enum Ph {
    Title,
    Date(Option<String>),
    Time,
    /// `{{week:start}}` and `{{week:end}}` (`end` true) with an optional date format (TPL-087)
    Week {
        end: bool,
        format: Option<String>,
    },
    Cursor,
    Selection,
    Clipboard,
    Link,
    Prompt(Prompt),
    Ref(usize),
    /// `{{people:Label}}`: a question for people, asked when the placeholder is in the body (TPL-089)
    People(String),
    /// `{{people:N}}`: the answers of the N-th question
    PeopleRef(usize),
    /// `{{event:name}}`: a value of the calendar event the template asked for (TPL-081)
    Event(Field),
    Unknown,
}

enum Token<'a> {
    Text(&'a str),
    /// a placeholder and the text it was written as
    Ph(Ph, &'a str),
}

fn parse_placeholder(inner: &str) -> Ph {
    if let Some(week) = inner.strip_prefix("week:") {
        return parse_week(week);
    }
    match inner {
        "title" => Ph::Title,
        "date" => Ph::Date(None),
        "time" => Ph::Time,
        "cursor" => Ph::Cursor,
        "selection" => Ph::Selection,
        "clipboard" => Ph::Clipboard,
        "link" => Ph::Link,
        _ => match (inner.strip_prefix("date:"), inner.strip_prefix("prompt:"), inner.strip_prefix("people:"), inner.strip_prefix("event:")) {
            (Some(format), _, _, _) => Ph::Date(Some(format.to_string())),
            (_, Some(prompt), _, _) => parse_prompt(prompt),
            (_, _, Some(people), _) => parse_people(people),
            (_, _, _, Some(event)) => Field::parse(event).map_or(Ph::Unknown, Ph::Event),
            _ => Ph::Unknown,
        },
    }
}

/// `{{week:start}}`, `{{week:end}}`, each with an optional `:FORMAT` (TPL-087); `w` is what follows `week:`.
fn parse_week(w: &str) -> Ph {
    let (edge, format) = match w.split_once(':') {
        Some((edge, format)) => (edge, Some(format.to_string())),
        None => (w, None),
    };
    match edge {
        "start" => Ph::Week { end: false, format },
        "end" => Ph::Week { end: true, format },
        _ => Ph::Unknown,
    }
}

/// `{{people:Label}}` or `{{people:N}}` (TPL-089).
fn parse_people(p: &str) -> Ph {
    let label = p.split('|').next().unwrap_or("").trim();
    if label.is_empty() {
        return Ph::Unknown;
    }
    if label.bytes().all(|b| b.is_ascii_digit()) {
        return match label.parse::<usize>() {
            Ok(n) if n >= 1 => Ph::PeopleRef(n),
            _ => Ph::Unknown,
        };
    }
    Ph::People(label.to_string())
}

fn parse_prompt(p: &str) -> Ph {
    if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
        return match p.parse::<usize>() {
            Ok(n) if n >= 1 => Ph::Ref(n),
            _ => Ph::Unknown,
        };
    }
    let mut parts = p.split('|');
    let label = parts.next().unwrap_or("").trim();
    if label.is_empty() {
        return Ph::Unknown;
    }
    Ph::Prompt(Prompt { label: label.to_string(), choices: parts.map(|c| c.trim().to_string()).filter(|c| !c.is_empty()).collect(), people: false, event: false })
}

/// The text cut into literal parts and placeholders. A placeholder is on one line and has no `{` inside.
fn tokens(text: &str) -> Vec<Token<'_>> {
    let mut out = Vec::new();
    let (mut from, mut scan) = (0, 0);
    while let Some(found) = text[scan..].find("{{") {
        let open = scan + found;
        let after = open + 2;
        match text[after..].find("}}").map(|c| after + c) {
            Some(close) if close - after <= 300 && !text[after..close].contains(['\n', '{']) => {
                if from < open {
                    out.push(Token::Text(&text[from..open]));
                }
                out.push(Token::Ph(parse_placeholder(&text[after..close]), &text[open..close + 2]));
                from = close + 2;
                scan = from;
            }
            _ => scan = open + 1,
        }
    }
    if from < text.len() {
        out.push(Token::Text(&text[from..]));
    }
    out
}

/// Is `inner`, the text between `{{` and `}}`, a placeholder (TPL-003)? The parser above is the one that decides; the tests of the table of the placeholders ask it (EDIT-295).
#[cfg(test)]
pub fn is_placeholder(inner: &str) -> bool {
    !matches!(parse_placeholder(inner), Ph::Unknown)
}

/// The `{{…}}` of `text` that are no placeholder and stay as written (TPL-060), as byte ranges with the braces (EDIT-298).
pub fn unknown_ranges(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut out = Vec::new();
    let mut at = 0;
    for tok in tokens(text) {
        match tok {
            Token::Text(t) => at += t.len(),
            Token::Ph(ph, written) => {
                if matches!(ph, Ph::Unknown) {
                    out.push(at..at + written.len());
                }
                at += written.len();
            }
        }
    }
    out
}

/// The labels of the questions in `text`, in the order of their first use, each once (TPL-004).
pub fn prompt_labels(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tok in tokens(text) {
        let label = match tok {
            Token::Ph(Ph::Prompt(p), _) => p.label,
            Token::Ph(Ph::People(label), _) => label,
            _ => continue,
        };
        if !out.contains(&label) {
            out.push(label);
        }
    }
    out
}

/// The tokens of a line of the front matter: a `{{people:…}}` there is no placeholder but literal text, so it stays as written (TPL-089).
fn front_tokens(text: &str) -> Vec<Token<'_>> {
    tokens(text).into_iter().map(|t| if let Token::Ph(Ph::People(_) | Ph::PeopleRef(_), raw) = t { Token::Text(raw) } else { t }).collect()
}

/// The texts of the template that are expanded: the file name pattern of a new note first, then the text; a capture into a note has
/// the patterns of its target after the text.
fn sources(t: &Template, mode: Mode) -> Vec<&str> {
    match mode {
        Mode::NewNote => vec![t.filename.as_str(), t.text.as_str()],
        Mode::Insert => vec![t.text.as_str()],
        Mode::Capture => [Some(t.text.as_str()), t.capture.get("file").map(String::as_str), t.capture.get("heading").map(String::as_str), t.capture.get("date-heading").map(String::as_str)].into_iter().flatten().collect(),
    }
}

/// The prompts of a template, in the order of their first use (TPL-004): the file name pattern of a new note first, then
/// the text. A label used twice is asked once.
pub fn prompts(t: &Template, mode: Mode) -> Vec<Prompt> {
    let mut out: Vec<Prompt> = Vec::new();
    let sources = sources(t, mode);
    for src in sources {
        // a `{{people:…}}` asks only in the body of the text; in the front matter and in a pattern it stays as written (TPL-089)
        let fence = if src == t.text { crate::markdown::front_matter_lines(src) } else { 0 };
        for (i, line) in src.split_inclusive('\n').enumerate() {
            let in_front = fence > 2 && i > 0 && i + 1 < fence;
            for tok in tokens(line) {
                let asked = match tok {
                    Token::Ph(Ph::Prompt(p), _) => Some(p),
                    Token::Ph(Ph::People(label), _) if !in_front && src == t.text => Some(Prompt { label, choices: vec![], people: true, event: false }),
                    // `{{event:…}}` asks once, wherever it is: in the file name, the front matter or the body (TPL-081)
                    Token::Ph(Ph::Event(_), _) => Some(Prompt { label: event::LABEL.to_string(), choices: vec![], people: false, event: true }),
                    _ => None,
                };
                if let Some(p) = asked.filter(|p| !out.iter().any(|q| q.label == p.label)) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// Does the template use `{{title}}`, so that the name of a new note is asked?
pub fn uses_title(t: &Template, mode: Mode) -> bool {
    let sources = sources(t, mode);
    sources.iter().any(|src| tokens(src).iter().any(|tok| matches!(tok, Token::Ph(Ph::Title, _))))
}

/// What a template reads of the world besides the clock (TPL-064): only what it names is read, when it is started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reads {
    pub clipboard: bool,
    pub selection: bool,
    pub link: bool,
}

pub fn reads(t: &Template, mode: Mode) -> Reads {
    let sources = sources(t, mode);
    let mut r = Reads::default();
    for tok in sources.iter().flat_map(|src| tokens(src)) {
        match tok {
            Token::Ph(Ph::Clipboard, _) => r.clipboard = true,
            Token::Ph(Ph::Selection, _) => r.selection = true,
            Token::Ph(Ph::Link, _) => r.link = true,
            _ => {}
        }
    }
    r
}

/// `fmt` with `YYYY`, `YY`, `GGGG`, `WW`, `MM`, `DD`, `HH`, `mm` and `ss` replaced; any other character stays (TPL-003, TPL-070).
pub(super) fn format_date(fmt: &str, s: &Stamp) -> String {
    let mut out = String::new();
    let mut rest = fmt;
    while !rest.is_empty() {
        let two = |n: u32| format!("{n:02}");
        let (shown, len) = match rest {
            r if r.starts_with("YYYY") => (format!("{:04}", s.year), 4),
            r if r.starts_with("YY") => (two(s.year.rem_euclid(100) as u32), 2),
            r if r.starts_with("GGGG") => (format!("{:04}", s.iso_week().0), 4),
            r if r.starts_with("WW") => (two(s.iso_week().1), 2),
            r if r.starts_with("MM") => (two(s.month), 2),
            r if r.starts_with("DD") => (two(s.day), 2),
            r if r.starts_with("HH") => (two(s.hour), 2),
            r if r.starts_with("mm") => (two(s.minute), 2),
            r if r.starts_with("ss") => (two(s.second), 2),
            r => {
                let Some(c) = r.chars().next() else { break };
                (c.to_string(), c.len_utf8())
            }
        };
        out.push_str(&shown);
        rest = &rest[len..];
    }
    out
}

/// The front matter of `text` without the top-level keys `keys` and what belongs to them (TPL-062: a note made from an
/// add-on's template cannot choose where it is published); the front matter goes when nothing is left of it.
fn strip_front_keys(text: &str, keys: &[&str]) -> String {
    let fence = crate::markdown::front_matter_lines(text);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    if fence < 2 || fence > lines.len() {
        return text.to_string();
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut skipping = false;
    for l in &lines[1..fence - 1] {
        if !l.starts_with(char::is_whitespace) && !l.trim().is_empty() && !l.starts_with("- ") {
            skipping = l.split_once(':').is_some_and(|(k, _)| keys.contains(&k.trim()));
        }
        if !skipping {
            kept.push(l);
        }
    }
    let mut out = String::new();
    if kept.iter().any(|l| !l.trim().is_empty()) {
        out.push_str(lines[0]);
        kept.iter().for_each(|l| out.push_str(l));
        out.push_str(lines[fence - 1]);
    }
    lines[fence..].iter().for_each(|l| out.push_str(l));
    out
}

/// The `> ` marks that a line starts with (with the indent before them); empty for a line that is no quote.
fn quote_prefix(line: &str) -> String {
    let t = line.trim_start_matches(' ');
    let marks = t.chars().take_while(|c| *c == '>' || *c == ' ').count();
    if t.starts_with('>') {
        line[..line.len() - t.len() + marks].to_string()
    } else {
        String::new()
    }
}

/// A line `answer` of a group block (a group picked with all its people) for a line that holds only the placeholder `toks[k]`
/// behind a list marker: the block takes the place of the marker. Behind a tick box its people get open boxes (PPL-080); in an
/// attendee list (`> - [ ] {{people:…}}`) it goes into the list as a quote inside it (PPL-042). None: any other line.
fn group_on_marker_line(toks: &[Token<'_>], k: usize, answer: &str) -> Option<String> {
    let text_of = |t: &Token<'_>| match t {
        Token::Text(s) => Some(s.to_string()),
        Token::Ph(..) => None,
    };
    let before: String = toks[..k].iter().map(text_of).collect::<Option<_>>()?;
    let alone = toks[k + 1..].iter().all(|t| text_of(t).is_some_and(|s| s.trim().is_empty()));
    let unboxed = before.strip_suffix("[ ] ");
    let marker = unboxed.unwrap_or(&before);
    let marks = ["- ", "* ", "+ "].iter().find_map(|m| marker.strip_suffix(*m))?;
    if !alone || !answer.starts_with("> ") {
        return None;
    }
    if marks.trim().is_empty() {
        let person = answer.strip_prefix("> - ").filter(|p| unboxed.is_some() && !p.starts_with("[ ] "));
        return Some(person.map_or_else(|| format!("{marks}{answer}"), |p| format!("{marks}> - [ ] {p}")));
    }
    (unboxed.is_some() && marks.trim_end().ends_with('>')).then(|| crate::callout::attendees::group_lines(answer, marks, "\n"))
}

/// A value of several lines in the body: in a callout or a quote every line gets the `> ` of the line it is in (TPL-081, TPL-104).
fn quoted(value: &str, line: &str, out: &mut String) {
    if out.is_empty() && value.lines().next().is_some_and(|l| l.trim() == "---") {
        out.push('\n');
    }
    let prefix = quote_prefix(line);
    for (i, l) in value.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
            out.push_str(if l.is_empty() { prefix.trim_end() } else { prefix.as_str() });
        }
        out.push_str(l);
    }
}

fn is_heading(line: &str) -> bool {
    let t = line.trim_start_matches(' ');
    let hashes = t.chars().take_while(|c| *c == '#').count();
    line.len() - t.len() <= 3 && (1..=6).contains(&hashes) && t[hashes..].chars().next().is_none_or(|c| c == ' ' || c == '\t')
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Link {
    #[default]
    Plain,
    /// after `[`: the text of a Markdown link
    Label,
    /// after `[…]`: `(` starts the target
    AfterLabel,
    /// after `[[`
    Wiki,
    /// after `](`
    Target,
}

/// Where in a link the literal text read so far stands (TPL-007).
#[derive(Default)]
struct LinkState {
    at: Link,
    prev: char,
}

impl LinkState {
    fn feed(&mut self, s: &str) {
        for c in s.chars() {
            self.at = match (self.at, c) {
                (Link::Plain, '[') => Link::Label,
                (Link::Label, '[') if self.prev == '[' => Link::Wiki,
                (Link::Label, ']') => Link::AfterLabel,
                (Link::AfterLabel, '(') => Link::Target,
                (Link::AfterLabel, '[') => Link::Label,
                (Link::AfterLabel, _) => Link::Plain,
                (Link::Wiki, ']') if self.prev == ']' => Link::Plain,
                (Link::Target, ')') => Link::Plain,
                (at, _) => at,
            };
            self.prev = c;
        }
    }

    fn place(&self) -> Place {
        match self.at {
            Link::Label => Place::Label,
            Link::Wiki => Place::Wiki,
            Link::Target => Place::Target,
            Link::Plain | Link::AfterLabel => Place::Body,
        }
    }
}

enum Val {
    Text(String),
    Cursor,
    /// not a placeholder, or one that names nothing: it stays as written
    Raw,
}

struct Expander<'a> {
    prompts: Vec<Prompt>,
    answers: &'a [String],
    ctx: &'a Context,
    /// the file name pattern is being expanded: with no event `{{event:date}}` is today (TPL-081)
    name: bool,
}

impl Expander<'_> {
    fn answer(&self, i: usize) -> Val {
        Val::Text(self.answers.get(i).cloned().unwrap_or_else(|| self.prompts[i].default_answer()))
    }

    /// The lines of a `{{people:…}}` of the body: one per answer (TPL-068). An answer that is no people question is one line.
    fn people_lines(&self, ph: &Ph) -> Option<Vec<String>> {
        if let Ph::Event(Field::Attendees) = ph {
            return Some(self.ctx.event.as_ref().map(|e| e.attendees.clone()).unwrap_or_default());
        }
        if let Ph::Event(Field::Details) = ph {
            return Some(self.ctx.event.as_ref().map(|e| super::event_details::lines(e).into_iter().map(|(_, l)| l).collect()).unwrap_or_default());
        }
        let i = match ph {
            Ph::People(label) => self.prompts.iter().position(|q| q.label == *label)?,
            Ph::PeopleRef(n) if *n <= self.prompts.len() => n - 1,
            _ => return None,
        };
        let answer = self.answers.get(i).cloned().unwrap_or_default();
        Some(if self.prompts[i].people {
            answer.lines().filter(|l| !l.trim().is_empty()).map(str::to_string).collect()
        } else {
            let mut one = String::new();
            escape::into(Place::Line, answer.trim(), &mut one);
            Some(one).filter(|l| !l.is_empty()).into_iter().collect()
        })
    }

    /// The value of `field` of the event: empty with no event, except the title, which is the word for a meeting everywhere (TPL-094), and the date in the file name, which is today's.
    /// `flat`: on one line, for a place that cannot hold a line break.
    fn event_text(&self, field: &Field, flat: bool) -> String {
        match (&self.ctx.event, field) {
            (Some(e), f) if flat => e.flat(f),
            (Some(e), f) => e.value(f),
            (None, Field::Date) if self.name => format_date("YYYY-MM-DD", &self.ctx.now),
            (None, Field::Title) => crate::i18n::tr("tpl-event-fallback-title"),
            (None, _) => String::new(),
        }
    }

    fn value(&self, ph: &Ph) -> Val {
        match ph {
            Ph::Event(f) => Val::Text(self.event_text(f, false)),
            Ph::Title => Val::Text(self.ctx.title.clone()),
            Ph::Date(f) => Val::Text(format_date(f.as_deref().filter(|f| !f.is_empty()).unwrap_or("YYYY-MM-DD"), &self.ctx.now)),
            Ph::Time => Val::Text(format_date("HH:mm", &self.ctx.now)),
            Ph::Week { end, format } => {
                let first = self.ctx.now.week_start(self.ctx.week_monday);
                let day = if *end { first.on(first.days() + 6) } else { first };
                Val::Text(format_date(format.as_deref().filter(|f| !f.is_empty()).unwrap_or("YYYY-MM-DD"), &day))
            }
            Ph::Selection => Val::Text(self.ctx.selection.clone()),
            Ph::Clipboard => Val::Text(self.ctx.clipboard.clone()),
            Ph::Link => Val::Text(self.ctx.link.clone()),
            Ph::Prompt(p) => self.prompts.iter().position(|q| q.label == p.label).map_or(Val::Raw, |i| self.answer(i)),
            Ph::Ref(n) if *n <= self.prompts.len() => self.answer(n - 1),
            Ph::Cursor => Val::Cursor,
            Ph::Ref(_) | Ph::People(_) | Ph::PeopleRef(_) | Ph::Unknown => Val::Raw,
        }
    }

    /// Write the placeholder `ph` (written as `raw`) for `place`.
    fn put(&self, ph: &Ph, raw: &str, place: Place, out: &mut String, cursor: &mut Option<usize>) {
        let val = match ph {
            Ph::Event(f) if place != Place::Body => Val::Text(self.event_text(f, true)),
            // words of other people's calendars start nothing in a note (TPL-109)
            Ph::Event(f @ (Field::Categories | Field::Repeats)) => Val::Text(crate::event_link::inert(&self.event_text(f, false))),
            _ => self.value(ph),
        };
        match val {
            Val::Cursor => {
                cursor.get_or_insert(out.len());
            }
            Val::Raw => out.push_str(raw),
            Val::Text(v) => {
                // a value at the very start must not make the front matter of the note
                if place == Place::Body && out.is_empty() && v.lines().next().is_some_and(|l| l.trim() == "---") {
                    out.push('\n');
                }
                escape::into(place, &v, out);
            }
        }
    }

    /// The text of the selection or the clipboard.
    fn value_text(&self, ph: &Ph) -> &str {
        if matches!(ph, Ph::Clipboard) {
            &self.ctx.clipboard
        } else {
            &self.ctx.selection
        }
    }

    fn all(&self, toks: &[Token<'_>], place: Place, out: &mut String, cursor: &mut Option<usize>) {
        for tok in toks {
            match tok {
                Token::Text(s) => out.push_str(s),
                Token::Ph(ph, raw) => self.put(ph, raw, place, out, cursor),
            }
        }
    }

    /// The whole text: the front matter line by line, then the body line by line.
    fn text(&self, src: &str, out: &mut String, cursor: &mut Option<usize>) {
        let fence = crate::markdown::front_matter_lines(src);
        for (i, line) in src.split_inclusive('\n').enumerate() {
            let content = line.trim_end_matches(['\r', '\n']);
            let ending = &line[content.len()..];
            if fence > 2 && i > 0 && i + 1 < fence {
                self.front_line(content, out, cursor);
            } else {
                match self.people_line(content, ending, out, cursor) {
                    None => self.body_line(content, out, cursor),
                    Some(false) => continue,
                    Some(true) => {}
                }
            }
            out.push_str(ending);
        }
    }

    /// A body line with a `{{people:…}}` that asks (TPL-068): written once per answer, the text before and after the placeholder
    /// repeated, and left out whole (no empty line, no bare prefix) with no answer. None: the line has no such placeholder.
    /// Some(written): whether anything was written (the caller then writes the end of the line).
    fn people_line(&self, line: &str, ending: &str, out: &mut String, cursor: &mut Option<usize>) -> Option<bool> {
        let toks = tokens(line);
        let (k, lines) = toks.iter().enumerate().find_map(|(k, t)| match t {
            Token::Ph(ph, _) => self.people_lines(ph).map(|l| (k, l)),
            Token::Text(_) => None,
        })?;
        for (j, l) in lines.iter().enumerate() {
            match group_on_marker_line(&toks, k, l) {
                Some(block) => out.push_str(&block),
                None => self.body_tokens(line, &toks, Some((k, l)), out, cursor),
            }
            if j + 1 < lines.len() {
                out.push_str(if ending.is_empty() { "\n" } else { ending });
            }
        }
        Some(!lines.is_empty())
    }

    fn body_line(&self, line: &str, out: &mut String, cursor: &mut Option<usize>) {
        self.body_tokens(line, &tokens(line), None, out, cursor);
    }

    /// The tokens of the body line `line`; the token `over.0` is written as the text `over.1` (a person's line, made for the note already).
    fn body_tokens(&self, line: &str, toks: &[Token<'_>], over: Option<(usize, &str)>, out: &mut String, cursor: &mut Option<usize>) {
        let heading = is_heading(line);
        let mut link = LinkState::default();
        for (k, tok) in toks.iter().enumerate() {
            if let Some((_, text)) = over.filter(|(at, _)| *at == k) {
                out.push_str(text);
                continue;
            }
            match tok {
                Token::Text(s) => {
                    out.push_str(s);
                    link.feed(s);
                }
                Token::Ph(ph, raw) => {
                    let place = match link.place() {
                        Place::Body if heading => Place::Heading,
                        p => p,
                    };
                    match ph {
                        Ph::Event(f) if place == Place::Body && (f.multi_line() || self.event_text(f, false).contains('\n')) => quoted(&self.event_text(f, false), line, out),
                        // every line of the selection or the clipboard stays in the quote that the placeholder is in (TPL-104)
                        Ph::Selection | Ph::Clipboard if place == Place::Body && !quote_prefix(line).is_empty() => quoted(self.value_text(ph).trim_end_matches('\n'), line, out),
                        _ => self.put(ph, raw, place, out, cursor),
                    }
                }
            }
        }
    }

    fn front_line(&self, line: &str, out: &mut String, cursor: &mut Option<usize>) {
        let toks = front_tokens(line);
        if toks.iter().all(|t| matches!(t, Token::Text(_))) {
            out.push_str(line);
            return;
        }
        match value_start(line, &toks) {
            Some(at) => {
                let (head, value) = line.split_at(at);
                self.all(&front_tokens(head), Place::Line, out, cursor);
                self.front_value(value, out, cursor);
            }
            None => self.all(&toks, Place::Line, out, cursor),
        }
    }

    /// The value of a front matter line: written as it is quoted, or as a plain scalar that is quoted when it must be.
    fn front_value(&self, value: &str, out: &mut String, cursor: &mut Option<usize>) {
        let v = value.trim_start();
        out.push_str(&value[..value.len() - v.len()]);
        let toks = front_tokens(v);
        let starts_with_placeholder = matches!(toks.first(), Some(Token::Ph(..)));
        match (starts_with_placeholder, v.chars().next()) {
            (false, Some('"')) => self.all(&toks, Place::DoubleQuoted, out, cursor),
            (false, Some('\'')) => self.all(&toks, Place::SingleQuoted, out, cursor),
            (false, Some('[' | '{')) => self.flow(&toks, out, cursor),
            _ => {
                let (mut plain, mut at) = (String::new(), None);
                self.all(&toks, Place::Line, &mut plain, &mut at);
                let written = escape::yaml_value(&plain);
                if let Some(c) = at {
                    cursor.get_or_insert(out.len() + if written == plain { c } else { written.len() });
                }
                out.push_str(&written);
            }
        }
    }

    /// A flow list or mapping: a value that is a whole item becomes a quoted scalar, one inside other text loses the
    /// characters of the list.
    fn flow(&self, toks: &[Token<'_>], out: &mut String, cursor: &mut Option<usize>) {
        let mut prev: Option<char> = None;
        for (i, tok) in toks.iter().enumerate() {
            match tok {
                Token::Text(s) => {
                    out.push_str(s);
                    prev = s.trim_end().chars().last().or(prev);
                }
                Token::Ph(ph, raw) => {
                    let next = match toks.get(i + 1) {
                        Some(Token::Text(s)) => s.trim_start().chars().next(),
                        _ => None,
                    };
                    let whole = matches!(prev, Some('[' | '{' | ',' | ':')) && matches!(next, Some(',' | ']' | '}'));
                    match self.value(ph) {
                        Val::Text(v) if whole => out.push_str(&escape::yaml_double(&v)),
                        Val::Text(v) => escape::into(Place::FlowInline, &v, out),
                        Val::Cursor => {
                            cursor.get_or_insert(out.len());
                        }
                        Val::Raw => out.push_str(raw),
                    }
                    prev = Some('x');
                }
            }
        }
    }
}

/// Where the value of a front matter line starts: after `key: `, or after the `- ` of a list item.
fn value_start(line: &str, toks: &[Token<'_>]) -> Option<usize> {
    let mut at = 0;
    for tok in toks {
        match tok {
            Token::Text(s) => {
                if let Some(i) = s.find(": ") {
                    return Some(at + i + 2);
                }
                if s.ends_with(':') && at + s.len() == line.len() {
                    return Some(line.len());
                }
                at += s.len();
            }
            Token::Ph(_, raw) => at += raw.len(),
        }
    }
    let t = line.trim_start();
    t.starts_with("- ").then(|| line.len() - t.len() + 2)
}

/// The front matter keys of the template whose whole value is one `{{event:…}}`: what the snapshot of the made note keeps (TPL-086).
fn event_entries(src: &str, ev: &EventValues) -> Vec<event::Entry> {
    let fence = crate::markdown::front_matter_lines(src);
    let mut out = Vec::new();
    for (i, line) in src.split_inclusive('\n').enumerate() {
        if !(fence > 2 && i > 0 && i + 1 < fence) || line.starts_with(|c: char| c.is_whitespace() || c == '-' || c == '#') {
            continue;
        }
        let Some((key, rest)) = line.trim_end_matches(['\r', '\n']).split_once(':') else { continue };
        let rest = rest.trim();
        let unquoted = rest.trim_matches(|c| c == '"' || c == '\'');
        let Some(inner) = unquoted.strip_prefix("{{").and_then(|r| r.strip_suffix("}}")).filter(|r| !r.contains(['{', '}'])) else { continue };
        if let Ph::Event(f) = parse_placeholder(inner) {
            out.push(event::Entry { key: key.trim().to_string(), field: inner.trim_start_matches("event:").to_string(), value: ev.flat(&f) });
        }
    }
    out
}

/// `text` with the keys that tie it to the event (TPL-083) and the cursor where it stands then: the keys go into the front matter, before the body.
fn tie_to_event(text: String, cursor: usize, ev: &EventValues, snapshot: &[event::Entry], template: &str) -> (String, usize) {
    // the lines are remembered only for a note that was given them (TPL-110)
    let detailed = tokens(template).iter().any(|t| matches!(t, Token::Ph(Ph::Event(Field::Details), _)));
    let details = if detailed { super::event_details::lines(ev) } else { Vec::new() };
    let tied = event::with_keys(&text, ev, snapshot, &details);
    let shifted = if cursor >= super::merge::front_len(&text) { cursor + tied.len() - text.len() } else { cursor };
    (tied, shifted)
}

/// Expand the template: `answers` are the answers to `prompts(t, mode)` in that order (a missing one is the prompt's
/// default). A pure function: the same input gives the same output.
pub fn expand(t: &Template, mode: Mode, answers: &[String], ctx: &Context) -> Expanded {
    let e = Expander { prompts: prompts(t, mode), answers, ctx, name: false };
    let src = if t.origin.is_some() { strip_front_keys(&t.text, &ctx.sink_keys.iter().chain(&ctx.off_keys).map(String::as_str).chain(["publish"]).collect::<Vec<_>>()) } else { t.text.clone() };
    let (mut text, mut cursor) = (String::new(), None);
    e.text(&src, &mut text, &mut cursor);
    let (mut name, mut none) = (String::new(), None);
    let named = Expander { prompts: e.prompts.clone(), answers, ctx, name: true };
    named.all(&tokens(&t.filename), Place::Body, &mut name, &mut none);
    let mut cursor = cursor.unwrap_or(text.len());
    if let (Some(ev), true) = (&ctx.event, matches!(mode, Mode::NewNote | Mode::Insert) && e.prompts.iter().any(|p| p.event)) {
        (text, cursor) = tie_to_event(text, cursor, ev, &event_entries(&src, ev), &src);
    }
    Expanded { cursor, text, file_name: escape::file_name(&name) }
}

/// `pattern` (a part of the target of a capture: a file name, a heading) expanded with the answers of `prompts(t, mode)`; the
/// values are written as typed (the caller makes them a file name or a heading line).
pub fn expand_pattern(t: &Template, mode: Mode, answers: &[String], ctx: &Context, pattern: &str) -> String {
    let e = Expander { prompts: prompts(t, mode), answers, ctx, name: false };
    let (mut out, mut none) = (String::new(), None);
    e.all(&tokens(pattern), Place::Body, &mut out, &mut none);
    out
}
