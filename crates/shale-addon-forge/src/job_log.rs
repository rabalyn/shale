//! The end of the log of one CI job (FRG-234, EXT-329): the bytes the host kept of the end of the answer (EXT-328) become at most 200 lines of at most 500 characters of plain text.
//!
//! **A log is untrusted text and can hold a secret.** Nothing here writes it anywhere, caches it or puts it in an error, a message or a `Debug` output; the functions take the bytes
//! and give the lines back, and the answer is built in this one place. The cleaning, in this order: the bytes are read as UTF-8 (what is not, becomes U+FFFD); when the log was cut,
//! the first line goes (the cut can be in the middle of it); a line ends at `\r\n`, `\n` or a lone `\r` (so that a carriage return can not overwrite what came before it unseen);
//! the escape sequences of a terminal go with what they hold (CSI, also as the one character U+009B; OSC, DCS, SOS, PM and APC up to BEL or the string terminator; the escapes of two or
//! three characters; a sequence that does not end before the end of its line goes to the end of the line); then every control character (a tab becomes a space), every bidi and zero-width
//! character ([`sanitize::is_hidden`], FRG-012) and the line and paragraph separators go. The marker lines of GitLab (`section_start:` and `section_end:` with a time and a name) are not
//! part of the text. A line over 500 characters is cut, only the last 200 lines are kept, a line of nothing but escape sequences is no line, and the empty lines at the end go. The work is linear in the size of the input.

use crate::backend::Cx;
use crate::error::ForgeError;
use crate::sanitize::is_hidden;
use shale_source_protocol::{ForgeJobLogAnswer, MAX_JOB_LOG_LINE, MAX_JOB_LOG_LINES};
use std::collections::VecDeque;

/// The bytes of the end of a log that [`crate::client::Client::get_tail`] asks the host to keep (EXT-328: the most a request can ask for).
pub const TAIL_BYTES: u32 = shale_source_protocol::MAX_TAIL_BYTES;

/// The job number of a request, in digits (EXT-329): a forge's own text is never put into an address unless it is this.
pub fn job_number(job: &str) -> Result<&str, ForgeError> {
    if !job.is_empty() && job.len() <= shale_source_protocol::MAX_JOB_ID_DIGITS && job.bytes().all(|b| b.is_ascii_digit()) {
        Ok(job)
    } else {
        Err(ForgeError::Setup("a job is named by its number".into()))
    }
}

/// The end of the log at `target` of the account's API: one request for the last [`TAIL_BYTES`] bytes, made into the answer ([`answer`]).
pub fn fetch(cx: &Cx, target: &str) -> Result<ForgeJobLogAnswer, ForgeError> {
    let tail = cx.get_tail(target, TAIL_BYTES)?;
    Ok(answer(&tail.bytes, tail.whole))
}

/// The answer of `forge/job_log` for the end of a log: `kept` are the last bytes of it and `whole` the length of the whole log in bytes.
pub fn answer(kept: &[u8], whole: u64) -> ForgeJobLogAnswer {
    let text = String::from_utf8_lossy(kept);
    let was_cut = whole > kept.len() as u64;
    let mut out = Lines { lines: VecDeque::new(), cut: was_cut };
    let mut rest: &str = &text;
    // the first line of a cut log may be half a line
    if was_cut {
        rest = match next_line(rest) {
            Some((_, after)) => after,
            None => "",
        };
    }
    while let Some((raw, after)) = next_line(rest) {
        out.push(raw);
        rest = after;
    }
    out.finish(whole)
}

/// The lines kept so far: the last [`MAX_JOB_LOG_LINES`] of them.
struct Lines {
    lines: VecDeque<String>,
    cut: bool,
}

impl Lines {
    fn push(&mut self, raw: &str) {
        let (line, cut) = clean(raw);
        self.cut |= cut;
        // (a line that held nothing but escape sequences, like the `ESC [0K` that follows a marker of GitLab, is no line)
        if (line.is_empty() && !raw.is_empty()) || is_marker(&line) {
            return;
        }
        if self.lines.len() == MAX_JOB_LOG_LINES {
            self.lines.pop_front();
            self.cut = true;
        }
        self.lines.push_back(line);
    }

    fn finish(mut self, whole: u64) -> ForgeJobLogAnswer {
        while self.lines.back().is_some_and(|l| l.trim().is_empty()) {
            self.lines.pop_back();
        }
        ForgeJobLogAnswer { lines: self.lines.into(), cut: self.cut, bytes: whole }
    }
}

/// The first line of `text` (without its end) and what follows it, or none when `text` is empty. A line ends at `\r\n`, `\n` or a lone `\r`; the text after the last end is a line
/// when it is not empty.
fn next_line(text: &str) -> Option<(&str, &str)> {
    if text.is_empty() {
        return None;
    }
    let Some(at) = text.find(['\r', '\n']) else { return Some((text, "")) };
    let (line, rest) = text.split_at(at);
    let after = if rest.starts_with("\r\n") { &rest[2..] } else { &rest[1..] };
    Some((line, after))
}

/// Whether a (cleaned) line is a marker of GitLab's folded sections: `section_start:` or `section_end:`, a time in digits, a colon and a name without a space.
fn is_marker(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("section_start:").or_else(|| line.strip_prefix("section_end:")) else { return false };
    let Some((time, name)) = rest.split_once(':') else { return false };
    !time.is_empty() && time.bytes().all(|b| b.is_ascii_digit()) && !name.is_empty() && !name.contains(' ')
}

/// Whether `c` stays out of a line after the escape sequences are gone: a control character, a bidi or zero-width character and the line and paragraph separators.
fn is_dropped(c: char) -> bool {
    c.is_control() || is_hidden(c) || matches!(c, '\u{2028}' | '\u{2029}')
}

/// One line without its escape sequences and without what [`is_dropped`] names, a tab as a space, at most [`MAX_JOB_LOG_LINE`] characters; the flag says that it was cut.
fn clean(raw: &str) -> (String, bool) {
    let mut out = String::new();
    let mut count = 0usize;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => skip_escape(&mut chars),
            '\u{9b}' => skip_csi(&mut chars),
            '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => skip_string(&mut chars),
            _ => {
                let c = if c == '\t' { ' ' } else { c };
                if is_dropped(c) {
                    continue;
                }
                if count == MAX_JOB_LOG_LINE {
                    return (out, true);
                }
                out.push(c);
                count += 1;
            }
        }
    }
    (out, false)
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// After `ESC`: a CSI (`[`), a string sequence (`]`, `P`, `X`, `^`, `_`) or an escape of one final character with intermediates (`ESC ( B`, `ESC 7`). Anything else leaves only the `ESC` out.
fn skip_escape(chars: &mut Chars<'_>) {
    match chars.peek().copied() {
        Some('[') => {
            chars.next();
            skip_csi(chars);
        }
        Some(']' | 'P' | 'X' | '^' | '_') => {
            chars.next();
            skip_string(chars);
        }
        Some(c) if ('\u{20}'..='\u{2f}').contains(&c) => {
            while chars.next_if(|c| ('\u{20}'..='\u{2f}').contains(c)).is_some() {}
            chars.next_if(|c| ('\u{30}'..='\u{7e}').contains(c));
        }
        Some(c) if ('\u{30}'..='\u{7e}').contains(&c) => {
            chars.next();
        }
        _ => {}
    }
}

/// The rest of a CSI: parameter characters (`0` to `?`), intermediates (space to `/`) and one final character (`@` to `~`). A character that is none of them ends the sequence
/// without being part of it (it is read as text); the end of the line ends it too.
fn skip_csi(chars: &mut Chars<'_>) {
    while chars.next_if(|c| ('\u{20}'..='\u{3f}').contains(c)).is_some() {}
    chars.next_if(|c| ('\u{40}'..='\u{7e}').contains(c));
}

/// The rest of a string sequence (OSC, DCS, SOS, PM, APC): up to and including BEL, `ESC \` or the one character U+009C; to the end of the line when none comes.
fn skip_string(chars: &mut Chars<'_>) {
    while let Some(c) = chars.next() {
        match c {
            '\u{07}' | '\u{9c}' => return,
            '\u{1b}' if chars.peek() == Some(&'\\') => {
                chars.next();
                return;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "job_log_tests.rs"]
mod tests;
