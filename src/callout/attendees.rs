//! The attendee list (EDIT-467 to EDIT-472): a callout `> [!attendees]` whose tick boxes say who is present. Which callouts are such
//! boxes (the built-in word and the vault's own words, `set`), which lines of one count, and the two edits (a person added at the end
//! of a box, a heading list turned into a box). Pure but for the vault's words; no UI.

use super::custom::{self, CustomType};
use super::model::{fenced_lines, levels, marks_len, Callout};
use super::Kind;
use crate::i18n::{tr, tr_args};
use crate::markdown;
use crate::thesis::Lang;
use serde_json::Value;
use std::collections::HashMap;
use std::ops::Range;
#[cfg(not(test))]
use std::sync::RwLock;

/// The built-in word: it always works and no setting takes it away, so no note loses its meaning.
pub const WORD: &str = "attendees";
/// The longest word of the vault's own, in characters.
pub const MAX_WORD: usize = 32;

/// The vault's words: the ones beside `attendees` that work, and the one Shale writes (empty: `attendees`).
#[derive(Default, PartialEq)]
struct Current {
    words: Vec<String>,
    write: String,
}

/// The words are one per process (the open vault's); in a test build one per thread, as the custom types are.
#[cfg(not(test))]
static CURRENT: RwLock<Current> = RwLock::new(Current { words: Vec::new(), write: String::new() });
#[cfg(test)]
thread_local! {
    static CURRENT: std::cell::RefCell<Current> = std::cell::RefCell::new(Current::default());
}

#[cfg(not(test))]
fn read<T>(f: impl FnOnce(&Current) -> T) -> T {
    f(&CURRENT.read().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(not(test))]
fn write<T>(f: impl FnOnce(&mut Current) -> T) -> T {
    f(&mut CURRENT.write().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(test)]
fn read<T>(f: impl FnOnce(&Current) -> T) -> T {
    CURRENT.with(|c| f(&c.borrow()))
}

#[cfg(test)]
fn write<T>(f: impl FnOnce(&mut Current) -> T) -> T {
    CURRENT.with(|c| f(&mut c.borrow_mut()))
}

/// The words of a setting as it is in the file: a list of texts. A hand-edited value of another shape gives no word; it is never
/// written back over unless the person edits the field (CFG-097).
pub fn words_of(value: &Value) -> Vec<String> {
    value.as_array().map(|a| a.iter().filter_map(|w| w.as_str()).map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect()).unwrap_or_default()
}

/// What `check` makes of the vault's words: the ones that work (lower case) and why each of the others does not, in words.
#[derive(Debug, PartialEq)]
pub struct Checked {
    pub words: Vec<String>,
    pub problems: Vec<String>,
}

/// Check the vault's own words (CFG-097): letters, digits, `-` and `_`, no word twice, and none that is already a callout type.
pub fn check(words: &[String], custom_types: &[CustomType]) -> Checked {
    let types = custom::check(custom_types).valid;
    let mut out = Checked { words: Vec::new(), problems: Vec::new() };
    for word in words {
        let low = word.trim().to_lowercase();
        let typed = [("word", word.trim())];
        let problem = if low.is_empty() {
            Some(tr("attendee-words-empty"))
        } else if low.chars().count() > MAX_WORD || !low.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            Some(tr_args("attendee-words-characters", &typed))
        } else if low == WORD || out.words.contains(&low) {
            Some(tr_args("attendee-words-twice", &typed))
        } else if Kind::built_in_word(&low) || types.iter().any(|(_, r)| r.words.iter().any(|w| w.to_lowercase() == low)) {
            Some(tr_args("attendee-words-taken", &typed))
        } else {
            None
        };
        match problem {
            Some(problem) => out.problems.push(problem),
            None => out.words.push(low),
        }
    }
    out
}

/// Make the vault's words the ones every parse knows. Does nothing when they are the ones already set, so a frame may call it;
/// the caches of what was parsed follow (`custom::generation`).
pub fn set(words: &Value, write_word: &Value, custom_types: &[CustomType]) {
    let words = check(&words_of(words), custom_types).words;
    let wanted = write_word.as_str().map(|w| w.trim().to_lowercase()).unwrap_or_default();
    let now = Current { write: if words.contains(&wanted) { wanted } else { String::new() }, words };
    if read(|c| *c != now) {
        write(|c| *c = now);
        custom::bump();
    }
}

/// Is `word` of a marker `[!word]` the word of an attendee list: `attendees` or one of the vault's own, without case?
pub fn is_word(word: &str) -> bool {
    word.eq_ignore_ascii_case(WORD) || read(|c| c.words.iter().any(|w| *w == word.to_lowercase()))
}

/// The word Shale writes when it makes a box.
pub fn write_word() -> String {
    read(|c| if c.write.is_empty() { WORD.to_string() } else { c.write.clone() })
}

/// Every word that makes a box: the written one first.
pub fn words() -> Vec<String> {
    let first = write_word();
    let rest = std::iter::once(WORD.to_string()).chain(read(|c| c.words.clone())).filter(|w| *w != first);
    std::iter::once(first.clone()).chain(rest).collect()
}

/// The check box of a presence line, `- [ ]` or `- [x]` after the indent of `content` (the line without its quote marks): the byte
/// of the check character and whether it is ticked. A numbered line or another mark is no presence line.
pub fn presence(content: &str) -> Option<(usize, bool)> {
    let t = content.trim_start();
    let rest = ["- ", "* ", "+ "].iter().find_map(|m| t.strip_prefix(m))?.trim_start_matches(' ');
    let b = rest.as_bytes();
    if b.len() < 3 || b[0] != b'[' || b[2] != b']' || !matches!(b.get(3), None | Some(b' ' | b'\r' | b'\t')) {
        return None;
    }
    let present = match b[1] {
        b' ' => false,
        b'x' | b'X' => true,
        _ => return None,
    };
    Some((content.len() - rest.len() + 1, present))
}

/// A presence line that counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// the line of the note, from 0
    pub line: usize,
    /// the byte of the check character in the note
    pub offset: usize,
    pub present: bool,
}

/// The lines of the body of the box `c` that are its own: the ones of its quote level, and the ones of a group block inside it
/// (PPL-042), each with the bytes of its quote marks. The lines of a code block or of another quote or callout inside are not.
fn own_lines(lines: &[(usize, &str)], fenced: &[bool], c: &Callout) -> Vec<(usize, usize)> {
    let mut group = false;
    let mut out = vec![];
    for n in c.body.clone() {
        let Some((_, line)) = lines.get(n).filter(|_| !fenced[n]) else { continue };
        let depth = levels(line).0;
        let cut = marks_len(line, depth);
        if depth == c.depth + 1 {
            group = false;
            out.push((n, cut));
        } else if depth == c.depth + 2 {
            let head = line[cut..].trim_start();
            if head.starts_with("[!") {
                group = head.get(..8).is_some_and(|h| h.eq_ignore_ascii_case("[!group]"));
            } else if group {
                out.push((n, cut));
            }
        }
    }
    out
}

/// The line of `text` that holds byte `at`: its number, its start and the line without its line end.
fn line_at<'a>(lines: &[(usize, &'a str)], at: usize) -> Option<(usize, usize, &'a str)> {
    let n = lines.iter().rposition(|(from, _)| *from <= at)?;
    let (from, line) = lines[n];
    Some((n, from, line.trim_end_matches('\r')))
}

/// A presence line of an attendee list at the cursor.
struct Tick {
    /// the quote level of the box
    depth: usize,
    /// the line of the note, from 0
    line: usize,
    from: usize,
    /// the bytes of its quote marks
    marks: usize,
    /// the byte of the line behind the `]` of its check box
    boxed: usize,
}

/// The presence line that holds byte `at`, when it is one of an attendee list.
fn tick_line(text: &str, lines: &[(usize, &str)], at: usize) -> Option<Tick> {
    let (n, from, line) = line_at(lines, at)?;
    if !line.trim_start().starts_with('>') || !line.contains('[') {
        return None;
    }
    let fenced = fenced_lines(text, lines);
    let boxes = super::model::find(text);
    let mut boxes: Vec<&Callout> = boxes.iter().filter(|c| c.kind == Kind::Attendees && c.body.contains(&n)).collect();
    boxes.sort_by_key(|c| std::cmp::Reverse(c.lines.start));
    boxes.into_iter().find_map(|c| {
        let (_, marks) = own_lines(lines, &fenced, c).into_iter().find(|(l, _)| *l == n)?;
        let (check, _) = presence(&line[marks..])?;
        Some(Tick { depth: c.depth, line: n, from, marks, boxed: marks + check + 2 })
    })
}

/// The line ending the note uses, for a break that is written into it: CRLF when it has one, else LF.
pub(crate) fn line_break(text: &str) -> &'static str {
    if text.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

/// Whether byte `at` of `text` is on a presence line of an attendee list.
pub(super) fn on_tick_line(text: &str, at: usize) -> bool {
    tick_line(text, &markdown::lines_with_offsets(text), at).is_some()
}

/// The first presence line of a box that has none (EDIT-474): with the cursor `cursor` (a byte) at the end of the title line of an
/// attendee list with no quote line below, the new text with an empty tick line and the cursor behind it.
pub fn starter(text: &str, cursor: usize) -> Option<(String, usize)> {
    let lines = markdown::lines_with_offsets(text);
    let (n, from, line) = line_at(&lines, cursor)?;
    let end = from + line.len();
    if cursor < end || !line.trim_start().starts_with('>') {
        return None;
    }
    let c = super::model::find(text).into_iter().find(|c| c.lines.start == n && c.kind == Kind::Attendees)?;
    if lines.get(n + 1).is_some_and(|(_, next)| levels(next).0 > c.depth) {
        return None;
    }
    let mut marks = line[..marks_len(line, c.depth + 1)].to_string();
    if !marks.ends_with(' ') {
        marks.push(' ');
    }
    let insert = format!("{}{marks}- [ ] ", line_break(text));
    Some((format!("{}{insert}{}", &text[..end], &text[end..]), end + insert.len()))
}

/// Enter (or vim's `o`) with the cursor `cursor` (a byte) in an attendee list (EDIT-474): the new text and the cursor in it, or none
/// when Enter is the plain break. On the title line the [`starter`] line; in a presence line a new open one below with the same quote
/// marks, indent and bullet, which takes what stands behind the cursor; an empty presence line that ends the box goes, and the box is
/// left.
pub fn enter(text: &str, cursor: usize) -> Option<(String, usize)> {
    if let Some(made) = starter(text, cursor) {
        return Some(made);
    }
    let lines = markdown::lines_with_offsets(text);
    let t = tick_line(text, &lines, cursor)?;
    let line = lines[t.line].1.trim_end_matches('\r');
    let cursor = cursor.min(t.from + line.len());
    if cursor < t.from + t.boxed {
        return None;
    }
    if line[t.boxed..].trim().is_empty() {
        // more of the box below: Enter is the plain break
        if lines.get(t.line + 1).is_some_and(|(_, next)| levels(next).0 > t.depth) {
            return None;
        }
        // a box inside another quote leaves the cursor in that quote
        let outer = &line[..marks_len(line, t.depth)];
        let new = format!("{}{outer}{}", &text[..t.from], &text[t.from + line.len()..]);
        return Some((new, t.from + outer.len()));
    }
    let content = &line[t.marks..];
    let item = content.trim_start();
    let insert = format!("{}{}{} [ ] ", line_break(text), &line[..line.len() - item.len()], &item[..1]);
    let new = format!("{}{insert}{}", &text[..cursor], text[cursor..].trim_start_matches(' '));
    Some((new, cursor + insert.len()))
}

/// What is typed on a presence line of an attendee list, for the list of people (EDIT-475).
#[derive(Debug, PartialEq, Eq)]
pub struct Typed {
    /// where the line starts
    pub line: usize,
    /// where the typed text starts: behind the check box and its spaces
    pub start: usize,
    pub text: String,
}

/// The text typed on the presence line whose end the cursor `cursor` (a byte) is at; none off such a line, and none for text that
/// is something else: a link, begun or finished, `@`, a tag or the `!` menu.
pub fn typed_at(text: &str, cursor: usize) -> Option<Typed> {
    let lines = markdown::lines_with_offsets(text);
    let (_, from, line) = line_at(&lines, cursor)?;
    if cursor < from + line.len() {
        return None;
    }
    let t = tick_line(text, &lines, cursor)?;
    let rest = &line[t.boxed..];
    let typed = rest.trim_start();
    if typed.contains(['[', ']', '@', '|']) || typed.starts_with(['!', '#']) {
        return None;
    }
    Some(Typed { line: from, start: from + line.len() - typed.len(), text: typed.to_string() })
}

/// The head line of the innermost attendee list that holds byte `at` of `text`.
pub fn box_at(text: &str, at: usize) -> Option<usize> {
    let line = text.get(..at)?.matches('\n').count();
    super::model::find(text).into_iter().filter(|c| c.kind == Kind::Attendees && c.lines.contains(&line)).map(|c| c.lines.start).max()
}

/// Where the group block `block` (PPL-042, as `render` writes it) goes in the box whose head is line `head`, and its lines as
/// they stand there: a quote inside the box, each person with an open tick. It takes the place of an empty last line, else follows
/// the last line. None when there is no box there, or the block would not be part of it (an unclosed code block).
pub fn group_place(text: &str, head: usize, block: &str) -> Option<(Range<usize>, String)> {
    let c = super::model::find(text).into_iter().find(|c| c.lines.start == head && c.kind == Kind::Attendees)?;
    let lines = markdown::lines_with_offsets(text);
    let last = c.lines.end - 1;
    let (start, line) = *lines.get(last)?;
    let end = line_end(&lines, last);
    let content = &line[marks_len(line, c.depth + 1).min(line.len())..];
    let empty = last > head && presence(content).is_some_and(|(at, _)| content[at + 2..].trim().is_empty());
    let head_line = lines.get(head)?.1;
    let mut marks = head_line[..marks_len(head_line, c.depth + 1)].to_string();
    if !marks.ends_with(' ') {
        marks.push(' ');
    }
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let inner = group_lines(block, &marks, eol);
    let (range, new) = if empty { (start..end, inner) } else { (end..end, format!("{eol}{inner}")) };
    let after = format!("{}{new}{}", &text[..range.start], &text[range.end..]);
    let first = after[..range.start + new.len() - new.trim_start_matches(['\r', '\n']).len()].matches('\n').count();
    super::model::find(&after).iter().any(|g| g.lines.start == first && g.depth == c.depth + 1).then_some((range, new))
}

/// The group block `block` in the place of the tick line `line` of the box whose head is line `head` (EDIT-481), wherever in the
/// box it is. None when that line is no line of the box itself, or the block would not be part of it.
pub fn group_instead(text: &str, head: usize, line: usize, block: &str) -> Option<(Range<usize>, String)> {
    let c = super::model::find(text).into_iter().find(|c| c.lines.start == head && c.kind == Kind::Attendees)?;
    let lines = markdown::lines_with_offsets(text);
    let (start, was) = *lines.get(line).filter(|_| c.body.contains(&line))?;
    if was.trim_start().chars().take_while(|ch| *ch == '>' || *ch == ' ').filter(|ch| *ch == '>').count() != c.depth + 1 {
        return None;
    }
    let head_line = lines.get(head)?.1;
    let mut marks = head_line[..marks_len(head_line, c.depth + 1)].to_string();
    if !marks.ends_with(' ') {
        marks.push(' ');
    }
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let (range, new) = (start..start + was.trim_end_matches('\r').len(), group_lines(block, &marks, eol));
    let after = format!("{}{new}{}", &text[..range.start], &text[range.end..]);
    super::model::find(&after).iter().any(|g| g.lines.start == line && g.depth == c.depth + 1).then_some((range, new))
}

/// The link on line `line` of `text`, when that is a tick line of an attendee list that holds one link and nothing else (EDIT-482):
/// the head line of the list and the link's target.
pub fn lone_link(text: &str, line: usize) -> Option<(usize, String)> {
    let lines = markdown::lines_with_offsets(text);
    let (start, was) = *lines.get(line)?;
    let head = box_at(text, start)?;
    let c = super::model::find(text).into_iter().find(|c| c.lines.start == head)?;
    let content = was.get(marks_len(was, c.depth + 1).min(was.len())..)?;
    let (at, _) = presence(content)?;
    let rest = content.get(at + 2..)?.trim();
    let links = markdown::find_links(rest);
    let alone = rest.starts_with("[[") && rest.ends_with("]]") && links.len() == 1;
    alone.then(|| (head, links[0].target.clone()))
}

/// The lines of the group block `block` behind the quote marks `marks` of a box, each person with an open tick.
pub fn group_lines(block: &str, marks: &str, eol: &str) -> String {
    let line = |l: &str| match l.strip_prefix("> - ") {
        Some(person) => format!("{marks}> - [ ] {}", person.strip_prefix("[ ] ").unwrap_or(person)),
        None => format!("{marks}{l}"),
    };
    block.lines().map(line).collect::<Vec<_>>().join(eol)
}

/// The link targets on the tick lines of the attendee list that holds line `line` of `text`, group blocks inside included, without
/// those of line `skip`: who is in the box already (EDIT-475).
pub fn linked(text: &str, line: usize, skip: Option<usize>) -> Vec<String> {
    let lines = markdown::lines_with_offsets(text);
    let fenced = fenced_lines(text, &lines);
    let boxes = super::model::find(text);
    let Some(c) = boxes.iter().filter(|c| c.kind == Kind::Attendees && c.lines.contains(&line)).max_by_key(|c| c.lines.start) else { return Vec::new() };
    own_lines(&lines, &fenced, c).into_iter().filter(|(n, cut)| Some(*n) != skip && presence(&lines[*n].1[*cut..]).is_some()).flat_map(|(n, cut)| markdown::find_links(&lines[n].1[cut..])).map(|link| link.target).collect()
}

/// The lines of the box `c` of `text` that count: its own presence lines (see `own_lines`), on the smallest indent.
pub fn entries(text: &str, c: &Callout) -> Vec<Entry> {
    let lines = markdown::lines_with_offsets(text);
    let fenced = fenced_lines(text, &lines);
    let found: Vec<(usize, Entry)> = own_lines(&lines, &fenced, c)
        .into_iter()
        .filter_map(|(n, cut)| {
            let (start, line) = lines[n];
            let content = &line[cut..];
            let (at, present) = presence(content)?;
            Some((content.len() - content.trim_start().len(), Entry { line: n, offset: start + cut + at, present }))
        })
        .collect();
    let level = found.iter().map(|f| f.0).min().unwrap_or(0);
    found.into_iter().filter(|f| f.0 == level).map(|f| f.1).collect()
}

/// The lines of the attendee lists among `callouts` of `text`, by line number, for drawing them: whether a presence line is
/// ticked; None for any other line of the box, which is shown as it is and is never drawn as a task.
pub fn box_lines(text: &str, callouts: &[Callout]) -> HashMap<usize, Option<bool>> {
    let lines = markdown::lines_with_offsets(text);
    let fenced = fenced_lines(text, &lines);
    let mut out = HashMap::new();
    for c in callouts.iter().filter(|c| c.kind == Kind::Attendees) {
        for (n, cut) in own_lines(&lines, &fenced, c) {
            out.insert(n, presence(&lines[n].1[cut..]).map(|p| p.1));
        }
    }
    out
}

/// How many of the box are present, and how many there are. Computed for display, never written.
pub fn count(text: &str, c: &Callout) -> (usize, usize) {
    // (a line with nothing behind its box is nobody yet)
    let named = |e: &Entry| text[e.offset + 2..].lines().next().is_some_and(|rest| !rest.trim().is_empty());
    let e: Vec<Entry> = entries(text, c).into_iter().filter(named).collect();
    (e.iter().filter(|e| e.present).count(), e.len())
}

/// "2 of 4 present", in the language of the title; None for a box with no line that counts.
pub fn count_label(text: &str, c: &Callout, lang: Lang) -> Option<String> {
    let (present, total) = count(text, c);
    (total > 0).then(|| match lang {
        Lang::De => format!("{present} von {total} anwesend"),
        Lang::En => format!("{present} of {total} present"),
    })
}

/// The title of a callout in an export: the shown one, and for an attendee list its count after it.
pub fn export_title(text: &str, c: &Callout, lang: Lang) -> String {
    let title = c.shown_title(lang);
    match (c.kind == Kind::Attendees).then(|| count_label(text, c, lang)).flatten() {
        Some(count) => format!("{title} \u{b7} {count}"),
        None => title,
    }
}

/// The body of a box for an export that draws no box of its own: a tick box as a mark that says present or not, never a task.
pub fn readable(body: &str) -> String {
    let lines = markdown::lines_with_offsets(body);
    let fenced = fenced_lines(body, &lines);
    body.split('\n')
        .enumerate()
        .map(|(n, line)| match presence(line).filter(|_| !fenced.get(n).copied().unwrap_or(false) && levels(line).0 == 0) {
            Some((at, present)) => format!("{}{}{}", &line[..at - 1], if present { "\u{2705}" } else { "\u{2b1c}" }, &line[at + 2..]),
            None => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The end of line `line` of `text` (before its line break).
fn line_end(lines: &[(usize, &str)], line: usize) -> usize {
    lines.get(line).map_or(0, |(start, l)| start + l.trim_end_matches('\r').len())
}

/// Where the next person goes in the box whose head is line `head`, and what stands before the link there: at the end of an empty
/// box line, else a new open box line after the last line of the box. None when there is no box there (any more), or when the
/// new line would not be one of it (an unclosed code block).
pub fn person_place(text: &str, head: usize) -> Option<(usize, String)> {
    let c = super::model::find(text).into_iter().find(|c| c.lines.start == head && c.kind == Kind::Attendees)?;
    let lines = markdown::lines_with_offsets(text);
    let last = c.lines.end - 1;
    let end = line_end(&lines, last);
    let content = lines.get(last).map(|(_, l)| &l[marks_len(l, c.depth + 1).min(l.len())..]).unwrap_or_default();
    let empty = last > head && presence(content).is_some_and(|(at, _)| content[at + 2..].trim().is_empty());
    let lead = if empty {
        if text[..end].ends_with(' ') {
            String::new()
        } else {
            " ".to_string()
        }
    } else {
        let head_line = lines.get(head).map(|(_, l)| *l)?;
        let mut marks = head_line[..marks_len(head_line, c.depth + 1)].to_string();
        if !marks.ends_with(' ') {
            marks.push(' ');
        }
        let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
        format!("{eol}{marks}- [ ] ")
    };
    let after = format!("{}{lead}x{}", &text[..end], &text[end..]);
    let at = end + lead.len();
    let line = after[..at].matches('\n').count();
    let found = super::model::find(&after).into_iter().find(|c| c.lines.start == head && c.kind == Kind::Attendees)?;
    entries(&after, &found).iter().any(|e| e.line == line).then_some((end, lead))
}

/// Is byte `at` of `text` still where a box of it takes a person behind `lead`: what `person_place` said when the list opened?
pub fn takes_person(text: &str, at: usize, lead: &str) -> bool {
    super::model::find(text).iter().filter(|c| c.kind == Kind::Attendees).any(|c| person_place(text, c.lines.start).is_some_and(|(a, l)| a == at && l == lead))
}

/// Is line `line` of `text` below the nearest heading above it, when that is one of `names` (lower case)?
pub fn under_heading(text: &str, line: usize, names: &[String]) -> bool {
    let above = markdown::find_headings(text).into_iter().rev().find(|(at, _, _)| *at < line);
    above.is_some_and(|(_, _, title)| names.contains(&markdown::heading_plain(&title).to_lowercase()))
}

/// The words of the headings that make a list an attendee list, in lower case (LINK-043).
pub fn heading_names() -> Vec<String> {
    crate::i18n::tr_all("link-attendees-heading").iter().map(|h| h.trim().to_lowercase()).collect()
}

/// An unindented tick box line that is no quote.
fn top_box(line: &str) -> bool {
    !line.starts_with(char::is_whitespace) && presence(line).is_some()
}

/// A line that goes on below a list line: indented, not blank.
fn below(line: &str) -> bool {
    line.starts_with([' ', '\t']) && !line.trim().is_empty() && !line.trim_start().starts_with('>')
}

/// "Turn into attendee list" (EDIT-471) for the list that holds line `line`: the bytes of those lines and what takes their place (a
/// head line, then each line behind `> `, nothing else of it changed). None unless it is a list of tick boxes under an `Attendees`
/// heading, at least one of them with a link, not in a quote, a code block or the properties.
pub fn wrap(text: &str, line: usize, names: &[String], word: &str) -> Option<(Range<usize>, String)> {
    let lines = markdown::lines_with_offsets(text);
    let fenced = fenced_lines(text, &lines);
    let front = markdown::front_matter_lines(text);
    let part = |n: usize| n >= front && lines.get(n).is_some_and(|(_, l)| !fenced[n] && (top_box(l) || below(l)));
    if !part(line) {
        return None;
    }
    let mut first = line;
    while first > 0 && part(first - 1) {
        first -= 1;
    }
    while first < line && !top_box(lines[first].1) {
        first += 1;
    }
    let mut last = line;
    while part(last + 1) {
        last += 1;
    }
    let linked = (first..=last).any(|n| top_box(lines[n].1) && markdown::find_links(lines[n].1).iter().any(|l| !l.embed));
    if !top_box(lines[first].1) || !linked || !under_heading(text, first, names) {
        return None;
    }
    let (from, to) = (lines[first].0, line_end(&lines, last));
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    // a quote right before or a text right after would become part of the box
    let apart_before = first > 0 && lines[first - 1].1.trim_start().starts_with('>');
    let apart_after = lines.get(last + 1).is_some_and(|(_, l)| !l.trim().is_empty() && !l.starts_with('#'));
    let quoted = text[from..to].split('\n').map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n");
    let mut out = String::new();
    if apart_before {
        out.push_str(eol);
    }
    out.push_str(&format!("> [!{word}]{eol}{quoted}"));
    if apart_after {
        out.push_str(eol);
    }
    Some((from..to, out))
}
