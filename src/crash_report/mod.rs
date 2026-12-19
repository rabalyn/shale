//! The report of a crash: its text, its limits, where reports are kept and the rule for a crash that repeats (CRASH-002 to CRASH-006, CRASH-008, #1451).
//!
//! A [`Report`] is made from plain values the crashed program has at hand (no window, no vault, no settings) and is a short text file: a header, one `key: value`
//! line for each fact that may be in it and for nothing else (CRASH-004), then the program's own message in a part of its own. The same text is read back by the crash
//! window, which treats the file as input: it is small, it is text and its values are limited ([`Report::parse`]). The files are kept by [`store`]: user only, the
//! ten newest, never in a vault.

mod store;
#[cfg(test)]
mod tests;

pub use store::{default_dir, dismiss, is_inside, is_report_in, load, previous_times, save_tab_copy, started_times, tab_copies_dir, unseen, write_job, write_unseen};
#[cfg(test)]
pub use store::{list, list_jobs, mark_unseen, write};

use std::path::Path;

/// How many reports are kept (CRASH-003).
pub const KEEP: usize = 10;
/// How many reports of failed jobs are kept, apart from the reports of crashes (CRASH-012): a job's report never pushes a crash report out.
pub const JOB_KEEP: usize = 10;
/// The most characters of the program's own message (CRASH-002).
pub const MAX_MESSAGE_CHARS: usize = 2_000;
/// The most bytes of the line of facts.
pub const MAX_FACTS_BYTES: usize = 6_000;
/// The most bytes of a report file: a bigger file is no report of ours and is not read (CRASH-005).
pub const MAX_FILE_BYTES: usize = 32 * 1024;
/// A crash is "soon after a start" when it comes within this many seconds of the start of its run (CRASH-008).
pub const QUICK_SECS: u64 = 120;
/// A run that follows a crash counts as its restart when it started within this many seconds after it (CRASH-008).
pub const RESTART_GAP_SECS: u64 = 600;

/// The version of the format of the file.
const FORMAT: &str = "1";
/// The first line of the report of a crash.
const HEADER: &str = "Shale crash report";
/// The first line of the report of a job that failed (CRASH-012). A reader of the older format finds no `crash-` file for it and so never reads it.
const JOB_HEADER: &str = "Shale job report";
/// The line that starts the program's own message.
const MESSAGE_MARK: &str = "--- the program's own message (it can hold text of your notes) ---";
/// What replaces the end of a text that was cut.
const CUT: char = '…';
/// The longest value of a one-line field.
const MAX_FIELD_CHARS: usize = 200;

/// The plain values a report is made from.
pub struct Parts<'a> {
    pub version: &'a str,
    pub build: &'a str,
    /// seconds since 1970, when the run started
    pub started: u64,
    /// seconds since 1970, when it crashed
    pub crashed: u64,
    /// file and line in Shale's source, as [`clean_place`] gives it
    pub place: &'a str,
    /// the kind of the open view, a plain word
    pub view: &'a str,
    /// the facts of DEV-131 as one line of JSON, or empty before the first frame
    pub facts: &'a str,
    /// what the panic said
    pub message: &'a str,
}

/// A crash report (CRASH-002).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub version: String,
    pub build: String,
    pub started: u64,
    pub crashed: u64,
    pub place: String,
    pub view: String,
    pub facts: String,
    /// the program's own message: at most [`MAX_MESSAGE_CHARS`] characters
    pub message: String,
    /// the message was longer and is cut
    pub message_cut: bool,
    /// the report is the one of a job that failed, not of a crash: the plain word of the job (CRASH-012)
    pub job: Option<String>,
}

/// When a run started and when it crashed (seconds since 1970): what the rule of a repeat looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Times {
    pub started: u64,
    pub crashed: u64,
}

impl Report {
    /// The report of `parts`. Every value is made fit: one line, limited, no control character; the person's home folder in the message is `~` (`home`).
    pub fn new(parts: &Parts<'_>, home: Option<&Path>) -> Report {
        let (message, message_cut) = cut_chars(&clean_message(parts.message, home), MAX_MESSAGE_CHARS);
        let facts = if parts.facts.len() > MAX_FACTS_BYTES { "(too long to keep)".to_string() } else { one_line(parts.facts, MAX_FACTS_BYTES) };
        Report {
            version: one_line(parts.version, 64),
            build: one_line(parts.build, 64),
            started: parts.started,
            crashed: parts.crashed,
            place: one_line(parts.place, MAX_FIELD_CHARS),
            view: plain_word(parts.view, 40),
            facts,
            message,
            message_cut,
            job: None,
        }
    }

    /// The report of a job that failed (CRASH-012): the same fields and limits as [`Report::new`], marked as the report of `job` (a plain word). `crashed` is
    /// the time of the failure. It is no crash: it is kept in its own files and counts for none of the rules of a crash.
    pub fn for_job(parts: &Parts<'_>, job: &str, home: Option<&Path>) -> Report {
        Report { job: Some(plain_word(job, 40)), ..Report::new(parts, home) }
    }

    /// The times of the rule of a repeat.
    pub fn times(&self) -> Times {
        Times { started: self.started, crashed: self.crashed }
    }

    /// The whole text of the file.
    pub fn to_text(&self) -> String {
        self.render(true)
    }

    /// The text of the report with the program's own message (`with_message`) or without it: what "Copy report" copies (CRASH-004). The message can hold
    /// text of a note, a mail or a chat, so a copy that leaves the computer has it only when the person said so.
    pub fn render(&self, with_message: bool) -> String {
        let header = if self.job.is_some() { JOB_HEADER } else { HEADER };
        let job_line = self.job.as_ref().map_or_else(String::new, |job| format!("job: {job}\n"));
        let mut text =
            format!("{header}\nformat: {FORMAT}\n{job_line}version: {}\nbuild: {}\nstarted: {}\ncrashed: {}\nplace: {}\nview: {}\nfacts: {}\n", self.version, self.build, self.started, self.crashed, self.place, self.view, self.facts);
        if with_message {
            text.push_str(&format!("message cut: {}\n{MESSAGE_MARK}\n{}\n", if self.message_cut { "yes" } else { "no" }, self.message));
        } else {
            text.push_str("message: left out of this copy, it can hold text of your notes\n");
        }
        text
    }

    /// Read the text of a report file. The file is input: any text that is not the format, too big, with a control character, with a number that is none or a
    /// message over the limit is refused with the reason in words (CRASH-005).
    pub fn parse(text: &str) -> Result<Report, String> {
        if text.len() > MAX_FILE_BYTES {
            return Err("the file is too big for a report".to_string());
        }
        if text.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t')) {
            return Err("the file is not plain text".to_string());
        }
        let (head, message) = text.split_once(&format!("\n{MESSAGE_MARK}\n")).ok_or("the part with the program's message is missing")?;
        let mut lines = head.lines();
        let is_job = match lines.next() {
            Some(HEADER) => false,
            Some(JOB_HEADER) => true,
            _ => return Err("the file is not a Shale crash report".to_string()),
        };
        let field = |key: &str| head.lines().skip(1).find_map(|l| l.strip_prefix(key).and_then(|rest| rest.strip_prefix(": "))).ok_or_else(|| format!("the field {key} is missing"));
        if field("format")? != FORMAT {
            return Err("the report is of a format this Shale does not know".to_string());
        }
        let number = |key: &str| field(key)?.parse::<u64>().map_err(|_| format!("the field {key} is not a number"));
        let message = message.strip_suffix('\n').unwrap_or(message);
        if message.chars().count() > MAX_MESSAGE_CHARS {
            return Err("the message is longer than a report holds".to_string());
        }
        let facts = field("facts")?;
        if facts.len() > MAX_FACTS_BYTES {
            return Err("the facts are longer than a report holds".to_string());
        }
        Ok(Report {
            version: field("version")?.to_string(),
            build: field("build")?.to_string(),
            started: number("started")?,
            crashed: number("crashed")?,
            place: field("place")?.to_string(),
            view: field("view")?.to_string(),
            facts: facts.to_string(),
            message: message.to_string(),
            message_cut: field("message cut")? == "yes",
            job: if is_job { Some(field("job")?.to_string()) } else { None },
        })
    }
}

/// `text` as one line: control characters are spaces, runs of white space are one space, and the length is limited.
fn one_line(text: &str, max: usize) -> String {
    let spaced: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    cut_chars(&spaced.split_whitespace().collect::<Vec<_>>().join(" "), max).0
}

/// `text` when it is a plain word of at most `max` characters (letters, digits, `.`, `-`, `_`, `+`, `/`), else `other`; `none` for no text.
fn plain_word(text: &str, max: usize) -> String {
    if text.is_empty() {
        "none".to_string()
    } else if text.chars().count() <= max && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+' | '/')) {
        text.to_string()
    } else {
        "other".to_string()
    }
}

/// The program's message made fit for the file: no control character but the line break and the tab, and the person's home folder is `~` (it can be in an error text).
fn clean_message(text: &str, home: Option<&Path>) -> String {
    let mut text = text.replace("\r\n", "\n").replace('\r', "\n");
    // a home of one character (`/`) would replace every slash
    if let Some(home) = home.map(|h| h.display().to_string()).filter(|h| h.chars().count() > 1) {
        text = text.replace(&home, "~").replace(&home.replace('\\', "/"), "~");
    }
    text.chars().map(|c| if c.is_control() && !matches!(c, '\n' | '\t') { ' ' } else { c }).collect()
}

/// The first `max` characters of `text`, the last of them `…` when it was longer: the cut is on a character boundary. The flag says whether it was cut.
pub fn cut_chars(text: &str, max: usize) -> (String, bool) {
    if text.chars().count() <= max {
        return (text.to_string(), false);
    }
    let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
    cut.push(CUT);
    (cut, true)
}

/// The place of a panic as it is shown: the file and the line, without the folders of the machine that built Shale. The file of a panic is the path the compiler
/// was given: relative for Shale's own source (`src/app.rs`), absolute for a crate of the registry (`.../registry/src/<index>/<crate>/src/x.rs`) and for the
/// standard library (`/rustc/<hash>/library/...`). A registry file is shown from its crate, a library file from `library`, any other absolute path by its last two parts.
pub fn clean_place(file: &str, line: u32, column: u32) -> String {
    let file = file.replace('\\', "/");
    let after = |marker: &str| file.find(marker).map(|at| &file[at + marker.len()..]).map(|rest| rest.split_once('/').map_or(rest, |(_, tail)| tail).to_string());
    let shown = after("/registry/src/").or_else(|| after("/rustc/")).unwrap_or_else(|| {
        let absolute = file.starts_with('/') || file.as_bytes().get(1) == Some(&b':');
        if absolute {
            let parts: Vec<&str> = file.split('/').filter(|p| !p.is_empty()).collect();
            parts[parts.len().saturating_sub(2)..].join("/")
        } else {
            file.clone()
        }
    });
    format!("{shown}:{line}:{column}")
}

/// Is `now` a crash that repeats (CRASH-008)? It and the crash before it (`previous`) both came soon after the start of their run ([`QUICK_SECS`]), and the run
/// of `now` started after the earlier crash and within [`RESTART_GAP_SECS`] of it. The times are inputs, so the rule needs no clock.
pub fn repeats(previous: Option<Times>, now: Times) -> bool {
    let quick = |t: Times| t.crashed >= t.started && t.crashed - t.started <= QUICK_SECS;
    previous.is_some_and(|p| quick(p) && quick(now) && now.started >= p.crashed && now.started - p.crashed <= RESTART_GAP_SECS)
}
