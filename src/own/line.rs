//! The check line (OWN-003): one hidden line with the check value of each part, and the three-way merge of two of them (OWN-025).

use super::blocks::spans;
use super::canon::valid_id;

const PREFIX: &str = "<!-- shale: check ";
const SUFFIX: &str = " -->";
const VERSION: &str = "1";
const ALGORITHM: &str = "sha256-64";

/// The check value of one part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub value: String,
    /// The value of the text the **source** last gave for the part, kept only while a rewrite by the host made the part differ from it (OWN-013, #1408): the source sends
    /// that text again and it is nothing new. Never equal to `value`. In the line it follows the value after a slash (OWN-003).
    pub source: Option<String>,
}

impl Entry {
    /// An entry with no source value.
    pub fn new(id: impl Into<String>, value: impl Into<String>) -> Entry {
        Entry { id: id.into(), value: value.into(), source: None }
    }
}

/// What a note says about its parts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// The note has no line: a note from before, or the person took it away. Every part is of unknown state.
    Missing,
    /// A line of the right shape that does not read: unknown state, the line is taken away and written new.
    Damaged,
    /// A line of another version or algorithm: the note is left as it is (a newer Shale wrote it).
    Foreign,
    Entries(Vec<Entry>),
}

impl State {
    /// The value of a part, when the note has one.
    #[cfg(test)]
    pub fn get(&self, id: &str) -> Option<&str> {
        self.entry(id).map(|e| e.value.as_str())
    }

    /// The entry of a part, when the note has one.
    #[cfg(test)]
    pub fn entry(&self, id: &str) -> Option<&Entry> {
        match self {
            State::Entries(e) => e.iter().find(|e| e.id == id),
            _ => None,
        }
    }
}

fn inner(line: &str) -> Option<&str> {
    line.trim_end().strip_prefix(PREFIX)?.strip_suffix(SUFFIX)
}

/// Whether a line has the shape of the check line.
pub fn is_shaped(line: &str) -> bool {
    inner(line).is_some()
}

fn is_hex16(t: &str) -> bool {
    t.len() == 16 && t.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn word(t: &str) -> bool {
    !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Read a line of the shape of the check line.
pub fn parse(line: &str) -> State {
    let Some(inner) = inner(line) else { return State::Missing };
    let mut tokens = inner.split(' ');
    let (Some(version), Some(algorithm)) = (tokens.next(), tokens.next()) else { return State::Damaged };
    if !word(version) || !word(algorithm) {
        return State::Damaged;
    }
    if version != VERSION || algorithm != ALGORITHM {
        return State::Foreign;
    }
    let mut entries: Vec<Entry> = vec![];
    for t in tokens {
        let Some((id, rest)) = t.split_once('=') else { return State::Damaged };
        // `<value>` or `<value>/<source>` (OWN-003): a second slash, an empty or short side, upper case or a source equal to the value is damaged
        let (value, source) = match rest.split_once('/') {
            Some((v, s)) => (v, Some(s)),
            None => (rest, None),
        };
        if !valid_id(id) || !is_hex16(value) || source.is_some_and(|s| !is_hex16(s) || s == value) || entries.iter().any(|e| e.id == id) {
            return State::Damaged;
        }
        entries.push(Entry { id: id.to_string(), value: value.to_string(), source: source.map(String::from) });
    }
    State::Entries(entries)
}

/// The line for these entries.
pub fn render(entries: &[Entry]) -> String {
    let token = |e: &Entry| format!(" {}={}{}", e.id, e.value, e.source.as_ref().map(|s| format!("/{s}")).unwrap_or_default());
    format!("{PREFIX}{VERSION} {ALGORITHM}{}{SUFFIX}", entries.iter().map(token).collect::<String>())
}

/// A line where the person typed right at the end of the check line (`<!-- shale: check … -->my words`), in front of it (`my words<!-- shale: check … -->`) or both: the
/// text and the line, each as a line of its own. The text is the person's and stays; nothing else is touched. A comment with text on **both** sides must read as a check line
/// (`parse` finds entries), so a damaged comment in the middle of other text is left alone; a check line that only has blanks before it is not at the start of the
/// line and is no check line.
fn glued(line: &str) -> Option<Vec<String>> {
    let p = if line.starts_with(PREFIX) { 0 } else { line.rfind(PREFIX)? };
    let k = p + PREFIX.len() + line[p + PREFIX.len()..].find(SUFFIX)? + SUFFIX.len();
    let (before, check, after) = (&line[..p], &line[p..k], &line[k..]);
    // a check line that has a backslash before it was made inert (OWN-007): it is text, not a line with text typed in front of it
    if before.ends_with('\\') {
        return None;
    }
    let (b, a) = (!before.trim().is_empty(), !after.trim().is_empty());
    let ok = match (b, a) {
        (false, false) => false,
        (false, true) => p == 0,
        (true, false) => true,
        (true, true) => matches!(parse(check), State::Entries(_) | State::Foreign) && !(before.ends_with('`') && after.starts_with('`')),
    };
    ok.then(|| [(b, before), (true, check), (a, after)].into_iter().filter(|(keep, _)| *keep).map(|(_, l)| l.to_string()).collect())
}

/// The text with every glued check line (see `glued`) split into the text and the line, outside the blocks.
pub fn unglue(text: &str, is_start: &dyn Fn(&str) -> bool) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let spans = spans(&lines, is_start);
    let out: Vec<String> = lines
        .iter()
        .enumerate()
        .flat_map(|(i, l)| match glued(l).filter(|_| !spans.iter().any(|s| s.0 <= i && i <= s.1)) {
            Some(split) => split,
            None => vec![(*l).to_string()],
        })
        .collect();
    out.join("\n")
}

/// A line that is only the beginning of a check line: it lost its ` -->` (the person cut it, an editor did) and holds the two header words and entries
/// that are whole or cut off, nothing a person could have typed. When in doubt it is not one (a last word without an `=` could be the person's).
pub fn is_cut(line: &str) -> bool {
    let t = line.trim_end();
    let t = if t == PREFIX.trim_end() { PREFIX } else { t };
    let Some(r) = t.strip_prefix(PREFIX) else { return false };
    if is_shaped(t) {
        return false;
    }
    let mut tokens = r.split(' ');
    let header = tokens.by_ref().take(2).all(|w| w.is_empty() || word(w));
    header && tokens.all(|t| t.split_once('=').is_some_and(|(id, rest)| valid_id(id) && is_cut_value(rest)))
}

/// What can follow `id=` in a cut line: a value that is whole or cut off, or a whole value, a slash and a source value that is whole or cut off (OWN-003).
fn is_cut_value(rest: &str) -> bool {
    let hex = |t: &str| t.len() <= 16 && t.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    match rest.split_once('/') {
        Some((value, source)) => is_hex16(value) && hex(source),
        None => hex(rest),
    }
}

/// `text` without the entry of a part in every check line of it, a broken or cut one included (OWN-016: a value would confirm a guessed text). The lines inside a block are
/// the person's and stay.
pub fn forget(text: &str, id: &str, is_start: &dyn Fn(&str) -> bool) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let spans = spans(&lines, is_start);
    let own = format!("{id}=");
    lines
        .iter()
        .enumerate()
        .map(|(i, l)| if l.starts_with(PREFIX) && !spans.iter().any(|s| s.0 <= i && i <= s.1) { l.split(' ').filter(|t| !t.starts_with(&own)).collect::<Vec<_>>().join(" ") } else { (*l).to_string() })
        .collect::<Vec<_>>()
        .join("\n")
}

/// What `take` found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    /// The note without its line. For a foreign line it is the note as it is.
    pub text: String,
    pub state: State,
}

/// The note's line: the **last line of the check shape outside the blocks, wherever it stands** (OWN-003). A person who types at the end of the note
/// types below it; that text stays where it is and belongs where it would belong without the line. The line is taken out with the one empty
/// line before it when nothing but blank lines follows it. Text typed right at the end of the line, or in front of it, becomes a line of its own
/// and stays (`glued`). A last line that lost its ` -->` and holds nothing a person could have typed (`is_cut`) is taken out as a damaged line.
pub fn take(text: &str, is_start: &dyn Fn(&str) -> bool) -> Taken {
    let (mut taken, _) = take_at(text, is_start);
    // (a foreign note is returned as it is, as it always was; only `take_at` splits the glued lines, for a reader that must find the line again)
    if taken.state == State::Foreign {
        taken.text = text.to_string();
    }
    taken
}

/// [`take`], and for a **foreign** line the index of the line it judged in the text it returns (that text has the glued lines split, so the index is for it): a reader that
/// must keep the line whole takes exactly this one out and no other that has the shape (OWN-027). None for any other state.
pub fn take_at(text: &str, is_start: &dyn Fn(&str) -> bool) -> (Taken, Option<usize>) {
    let orig: Vec<&str> = text.split('\n').collect();
    let spans = spans(&orig, is_start);
    let inside_orig = |i: usize| spans.iter().any(|s| s.0 <= i && i <= s.1);
    let (mut lines, mut inside): (Vec<String>, Vec<bool>) = (vec![], vec![]);
    for (i, l) in orig.iter().enumerate() {
        let ins = inside_orig(i);
        match glued(l).filter(|_| !ins) {
            Some(split) => {
                inside.extend(split.iter().map(|_| false));
                lines.extend(split);
            }
            None => {
                lines.push((*l).to_string());
                inside.push(ins);
            }
        }
    }
    let shaped = (0..lines.len()).rev().find(|&i| !inside[i] && is_shaped(&lines[i]));
    let cut = || (0..lines.len()).rev().find(|&i| !inside[i] && !lines[i].trim().is_empty()).filter(|&i| is_cut(&lines[i]));
    let Some(at) = shaped.or_else(cut) else { return (Taken { text: text.to_string(), state: State::Missing }, None) };
    let state = if shaped.is_some() { parse(&lines[at]) } else { State::Damaged };
    if state == State::Foreign {
        return (Taken { text: lines.join("\n"), state }, Some(at));
    }
    let mut before: Vec<&str> = lines[..at].iter().map(String::as_str).collect();
    let text = if lines[at + 1..].iter().all(|l| l.trim().is_empty()) {
        if before.last() == Some(&"") {
            before.pop();
        }
        if before.is_empty() {
            String::new()
        } else {
            format!("{}\n", before.join("\n"))
        }
    } else {
        before.extend(lines[at + 1..].iter().map(String::as_str));
        before.join("\n")
    };
    (Taken { text, state }, None)
}

/// The note with its line last: the text ends with a newline, an empty line, the line, a newline.
pub fn attach(text: &str, entries: &[Entry]) -> String {
    let mut t = text.to_string();
    if !t.is_empty() {
        if !t.ends_with('\n') {
            t.push('\n');
        }
        t.push('\n');
    }
    t.push_str(&render(entries));
    t.push('\n');
    t
}

/// The entries of two sides of a merge and their common ancestor, settled one by one (OWN-025): a value changed on one side only is that value;
/// changed on both sides to different values the entry is dropped (the part is of unknown state); the same on both sides is kept. The result
/// has the order of `ours`, then the ids that only `theirs` has, in their order; the caller puts them in the order of the merged note.
pub fn merge_entries(base: &[Entry], ours: &[Entry], theirs: &[Entry]) -> Vec<Entry> {
    let mut ids: Vec<&str> = ours.iter().map(|e| e.id.as_str()).collect();
    for e in theirs {
        if !ids.contains(&e.id.as_str()) {
            ids.push(&e.id);
        }
    }
    ids.into_iter()
        .filter_map(|id| {
            let (b, o, t) = (entry_of(base, id), entry_of(ours, id), entry_of(theirs, id));
            let (vb, vo, vt) = (b.map(|e| e.value.as_str()), o.map(|e| e.value.as_str()), t.map(|e| e.value.as_str()));
            let settled = if vo == vt || vt == vb {
                vo
            } else if vo == vb {
                vt
            } else {
                None
            };
            let value = settled?;
            Some(Entry { id: id.to_string(), value: value.to_string(), source: merged_source(value, b, o, t) })
        })
        .collect()
}

fn entry_of<'a>(list: &'a [Entry], id: &str) -> Option<&'a Entry> {
    list.iter().find(|e| e.id == id)
}

fn with_value<'a>(e: Option<&'a Entry>, value: &str) -> Option<&'a Entry> {
    e.filter(|e| e.value == value)
}

/// The source value of a merged entry (OWN-025): it belongs to the value it was stored with, never to another. When one side only has the merged value, that side's source; when both have it, the
/// same source on both is kept, a source that only one side changed (against the ancestor, when that has this value) is that one, and anything else is none. A source is a help to
/// tell "nothing new" and never a reason to drop a value, so a source that differs never drops the entry.
fn merged_source(value: &str, base: Option<&Entry>, ours: Option<&Entry>, theirs: Option<&Entry>) -> Option<String> {
    match (with_value(ours, value), with_value(theirs, value)) {
        (Some(o), None) => o.source.clone(),
        (None, Some(t)) => t.source.clone(),
        (Some(o), Some(t)) if o.source == t.source => o.source.clone(),
        (Some(o), Some(t)) => match with_value(base, value) {
            Some(b) if o.source == b.source => t.source.clone(),
            Some(b) if t.source == b.source => o.source.clone(),
            _ => None,
        },
        (None, None) => None,
    }
}

#[cfg(test)]
/// The merge of three lines (OWN-025): None when one of them is not a line that reads (a foreign, damaged or missing one is not settled here).
pub fn merge_lines(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let read = |l: &str| match parse(l) {
        State::Entries(e) => Some(e),
        _ => None,
    };
    Some(render(&merge_entries(&read(base)?, &read(ours)?, &read(theirs)?)))
}

/// For the tests of the notes that an add-on writes: the text without its check line and the blank line it stands behind, as the note was before it had a line.
#[cfg(test)]
pub fn without_line(text: &str) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if let Some(i) = lines.iter().rposition(|l| is_shaped(l)) {
        lines.remove(i);
        if i > 0 && lines[i - 1].is_empty() {
            lines.remove(i - 1);
        }
    }
    lines.join("\n")
}

/// For the tests: what a person typing at the end of a note (above its check line, as the window shows it) leaves: `add` follows the text and the line stays last.
#[cfg(test)]
pub fn typed_at_end(text: &str, add: &str) -> String {
    let taken = take(text, &|l| l.starts_with("## "));
    match taken.state {
        State::Entries(e) => attach(&format!("{}\n{add}", taken.text.trim_end()), &e),
        _ => format!("{text}{add}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(l: &str) -> bool {
        l.starts_with("## ")
    }

    fn e(id: &str, v: u8) -> Entry {
        Entry::new(id, format!("{v:016x}"))
    }

    // spec: OWN-003
    #[test]
    fn own_003_the_line_is_read_and_written_exactly() {
        let entries = vec![e("m-0123456789abcdef", 1), e("s:11", 2), e("f:state", 255)];
        let l = render(&entries);
        assert_eq!(l, "<!-- shale: check 1 sha256-64 m-0123456789abcdef=0000000000000001 s:11=0000000000000002 f:state=00000000000000ff -->");
        assert_eq!(parse(&l), State::Entries(entries.clone()));
        assert_eq!(parse(&format!("{l}\r")), State::Entries(entries.clone()), "a \\r at the end is ignored");
        assert_eq!(State::Entries(entries).get("s:11"), Some("0000000000000002"));
        assert!(is_shaped(&l) && !is_shaped("<!-- shale: check -->") && !is_shaped(" <!-- shale: check 1 sha256-64 -->"));
    }

    // spec: OWN-003
    #[test]
    fn own_003_damaged_and_foreign_lines_are_told_apart() {
        let ok = "0123456789abcdef";
        for bad in [
            "<!-- shale: check  -->".to_string(),
            "<!-- shale: check 1 -->".to_string(),
            format!("<!-- shale: check 1 sha256-64 a={ok} a={ok} -->"),
            format!("<!-- shale: check 1 sha256-64 a={} -->", "0123456789abcde"),
            format!("<!-- shale: check 1 sha256-64 a={}G -->", "0123456789abcde"),
            format!("<!-- shale: check 1 sha256-64 a b={ok} -->"),
            format!("<!-- shale: check 1 sha256-64  a={ok} -->"),
            format!("<!-- shale: check 1 sha256-64 =a{ok} -->"),
            format!("<!-- shale: check 1 sha256-64 a={ok}  -->"),
        ] {
            assert_eq!(parse(&bad), State::Damaged, "{bad}");
        }
        assert_eq!(parse(&format!("<!-- shale: check 2 sha256-64 a={ok} -->")), State::Foreign);
        assert_eq!(parse(&format!("<!-- shale: check 1 blake3-128 a={ok} -->")), State::Foreign);
        assert_eq!(parse("<!-- shale: check 1 sha256-64 -->"), State::Entries(vec![]));
    }

    fn with_source(id: &str, v: u8, source: u8) -> Entry {
        Entry { source: Some(format!("{source:016x}")), ..e(id, v) }
    }

    // spec: OWN-003, OWN-013
    #[test]
    fn own_003_an_entry_can_hold_the_value_of_the_source_after_a_slash_and_only_in_this_form() {
        let entries = vec![with_source("a", 1, 2), e("b", 3)];
        let l = render(&entries);
        assert_eq!(l, "<!-- shale: check 1 sha256-64 a=0000000000000001/0000000000000002 b=0000000000000003 -->");
        assert_eq!(parse(&l), State::Entries(entries.clone()));
        assert_eq!(State::Entries(entries).entry("a").and_then(|x| x.source.as_deref()), Some("0000000000000002"));
        // a source equal to the value, upper case, a short or empty side, a second slash: damaged, never read in part
        let (v, s) = ("0000000000000001", "0000000000000002");
        for bad in [format!("a={v}/{v}"), format!("a={v}/000000000000000A"), format!("a={v}/0000000000000"), format!("a={v}/"), format!("a=/{s}"), format!("a={v}/{s}/{s}"), format!("a=00000000000001/{s}"), format!("a={v}/{s}/")] {
            assert_eq!(parse(&format!("<!-- shale: check 1 sha256-64 {bad} -->")), State::Damaged, "{bad}");
        }
    }

    // spec: OWN-003
    #[test]
    fn own_003_every_prefix_of_a_line_with_a_source_is_a_line_that_lost_its_end() {
        let l = render(&[with_source("a", 1, 2), with_source("b", 3, 4)]);
        let whole = &l[..l.len() - SUFFIX.len()];
        for n in PREFIX.len() + 1..=whole.len() {
            // (a last word without an `=` could be the person's, so it is not cut: only the cuts inside a value or a source)
            let head = &whole[..n];
            if head.rsplit(' ').next().is_some_and(|w| w.contains('=')) {
                assert!(is_cut(head), "{head:?}");
            }
        }
        // in doubt it is the person's: a word after a source, a second slash
        assert!(!is_cut(&format!("{whole} hello")) && !is_cut("<!-- shale: check 1 sha256-64 a=0000000000000001/0000000000000002/00"));
        let t = take(&format!("## a\nbody\n\n{whole}\n"), &start);
        assert_eq!((t.text.as_str(), &t.state), ("## a\nbody\n", &State::Damaged));
    }

    // spec: OWN-016
    #[test]
    fn own_016_forgetting_a_part_takes_its_value_and_its_source_value() {
        let m = "m-0123456789abcdef";
        let l = render(&[with_source(m, 1, 2), with_source("b", 3, 4)]);
        assert_eq!(forget(&l, m, &start), render(&[with_source("b", 3, 4)]));
        let cut = format!("<!-- shale: check 1 sha256-64 {m}=0000000000000001/00000 b=0000000000000003");
        assert_eq!(forget(&cut, m, &start), "<!-- shale: check 1 sha256-64 b=0000000000000003");
    }

    // spec: OWN-025
    #[test]
    fn own_025_the_source_value_follows_the_value_it_was_stored_with() {
        let ids = |m: &[Entry]| m.iter().map(|x| (x.id.clone(), x.value.clone(), x.source.clone())).collect::<Vec<_>>();
        let src = |x: &Entry| x.source.clone();
        // one side changed the value: that side's source, or none; the source of the old value is not carried to the new one
        let m = merge_entries(&[e("a", 1)], &[with_source("a", 2, 7)], &[e("a", 1)]);
        assert_eq!(src(&m[0]), with_source("a", 2, 7).source);
        let m = merge_entries(&[with_source("a", 1, 7)], &[with_source("a", 1, 7)], &[e("a", 3)]);
        assert_eq!((m[0].value.as_str(), src(&m[0])), ("0000000000000003", None));
        // both sides hold the value: the same source is kept, one that only a side changed is that one, any other is none, and the value stays
        let m = merge_entries(&[e("a", 2)], &[with_source("a", 2, 7)], &[with_source("a", 2, 7)]);
        assert_eq!(src(&m[0]), with_source("a", 2, 7).source);
        let m = merge_entries(&[e("a", 2)], &[with_source("a", 2, 7)], &[e("a", 2)]);
        assert_eq!(src(&m[0]), with_source("a", 2, 7).source, "only ours changed it");
        let m = merge_entries(&[with_source("a", 2, 5)], &[with_source("a", 2, 5)], &[with_source("a", 2, 8)]);
        assert_eq!(src(&m[0]), with_source("a", 2, 8).source, "only theirs changed it");
        let m = merge_entries(&[e("a", 2)], &[with_source("a", 2, 7)], &[with_source("a", 2, 8)]);
        assert_eq!(ids(&m), vec![("a".to_string(), "0000000000000002".to_string(), None)], "a source that differs drops the source and never the value");
        let m = merge_entries(&[], &[with_source("a", 2, 7)], &[with_source("a", 2, 8)]);
        assert_eq!(m, vec![e("a", 2)], "no ancestor with this value");
        // both sides changed the value differently: dropped, sources and all
        assert_eq!(merge_entries(&[e("a", 1)], &[with_source("a", 2, 7)], &[with_source("a", 3, 7)]), vec![]);
    }

    // spec: OWN-003
    #[test]
    fn own_003_the_line_goes_last_and_a_note_comes_back_as_it_was() {
        let l = vec![e("a", 1)];
        for x in ["", "A\n", "A\n\n\n", "# T\n\n## a\nbody\n", "A\nB\n"] {
            let t = take(&attach(x, &l), &start);
            assert_eq!((t.text.as_str(), &t.state), (x, &State::Entries(l.clone())), "{x:?}");
        }
        // a note that did not end with a newline gets one, once
        assert_eq!(take(&attach("A", &l), &start).text, "A\n");
        assert_eq!(take("A\n", &start), Taken { text: "A\n".into(), state: State::Missing });
    }

    // spec: OWN-003
    #[test]
    fn own_003_text_typed_below_the_line_is_the_persons_and_stays_where_it_is() {
        let l = vec![e("a", 1)];
        let note = attach("## a\nbody\n", &l);
        let typed = format!("{note}my own line\nand more\n");
        let t = take(&typed, &start);
        assert_eq!(t.state, State::Entries(l.clone()), "typing at the end of the note is no doubt about the state");
        assert_eq!(t.text, "## a\nbody\n\nmy own line\nand more\n");
        // the next write puts the line last again, the typed text above it
        assert_eq!(attach(&t.text, &l), "## a\nbody\n\nmy own line\nand more\n\n<!-- shale: check 1 sha256-64 a=0000000000000001 -->\n");
        // blank lines after the line are no text
        assert_eq!(take(&format!("{note}\n\n"), &start).text, "## a\nbody\n");
    }

    // spec: OWN-003
    #[test]
    fn own_003_a_line_in_a_block_is_text_and_a_foreign_line_is_left_in_the_note() {
        let ok = render(&[e("a", 1)]);
        let inside = format!("## a\n{}\n{ok}\n{}\n", super::super::blocks::OPEN, super::super::blocks::CLOSE);
        assert_eq!(take(&inside, &start), Taken { text: inside.clone(), state: State::Missing });
        let foreign = "x\n\n<!-- shale: check 9 sha256-64 a=0000000000000001 -->\n";
        assert_eq!(take(foreign, &start), Taken { text: foreign.into(), state: State::Foreign });
        // two lines: the last is the note's, the other is text
        let two = format!("{ok}\n\n{}\n", render(&[e("b", 2)]));
        let t = take(&two, &start);
        assert_eq!(t.state, State::Entries(vec![e("b", 2)]));
        assert!(t.text.contains("a=0000000000000001"));
        // a damaged line is taken out and reported
        let t = take("x\n\n<!-- shale: check 1 sha256-64 a=zz -->\n", &start);
        assert_eq!((t.text.as_str(), t.state), ("x\n", State::Damaged));
    }

    // spec: OWN-003
    #[test]
    fn own_003_text_typed_right_at_the_end_of_the_line_or_in_front_of_it_stays_a_line_of_its_own() {
        let l = vec![e("a", 1)];
        let line = render(&l);
        // at the end of the last line of the file, no final newline
        let t = take(&format!("## a\nbody\n\n{line}my words"), &start);
        assert_eq!((t.text.as_str(), &t.state), ("## a\nbody\n\nmy words", &State::Entries(l.clone())));
        // in front of the line, the line last
        let t = take(&format!("## a\nbody\n\nmy words{line}\n"), &start);
        assert_eq!((t.text.as_str(), &t.state), ("## a\nbody\n\nmy words\n", &State::Entries(l.clone())));
        // the line is not last: the text still is a line of its own where it was
        let t = take(&format!("## a\n{line} typed\nafter\n"), &start);
        assert_eq!((t.text.as_str(), &t.state), ("## a\n typed\nafter\n", &State::Entries(l.clone())));
        // a comment in the middle of other text, or a quoted one, is no check line; in a block it is text
        for x in ["a <!-- shale: check x --> b\n".to_string(), format!("`{line}`\n"), format!(" {line}\n")] {
            assert_eq!(take(&x, &start), Taken { text: x.clone(), state: State::Missing }, "{x:?}");
        }
        let in_block = format!("## a\n{}\ntyped {line}\n{}\n", super::super::blocks::OPEN, super::super::blocks::CLOSE);
        assert_eq!(take(&in_block, &start).text, in_block);
        // a line made inert by a backslash is text
        let inert = "a\n\\<!-- shale: check 1 sha256-64 a=0000000000000001 -->\nb\n";
        assert_eq!(take(inert, &start), Taken { text: inert.into(), state: State::Missing });
        // text on both sides
        let t = take("## a\nP1<!-- shale: check 1 sha256-64 a=0000000000000001 -->P2\n", &start);
        assert_eq!((t.text.as_str(), &t.state), ("## a\nP1\nP2\n", &State::Entries(l.clone())));
        // what reads the same: the unglued text, and the output
        assert_eq!(unglue(&format!("x\n{line}tail\n"), &start), format!("x\n{line}\ntail\n"));
        assert!(is_shaped(&format!("{line}  \t")), "blanks after the line are no text");
    }

    // spec: OWN-003
    #[test]
    fn own_003_a_line_that_lost_its_end_is_taken_out_when_it_holds_nothing_a_person_typed() {
        for cut in ["<!-- shale: check 1 sha256-64 a=0000000000000001 b=00000000000", "<!-- shale: check 1 sha256-64", "<!-- shale: check ", "<!-- shale: check 1 sha256-64 a="] {
            let t = take(&format!("## a\nbody\n\n{cut}\n"), &start);
            assert_eq!((t.text.as_str(), &t.state), ("## a\nbody\n", &State::Damaged), "{cut:?}");
            assert!(is_cut(cut));
        }
        // in doubt it stays: a word that may be the person's, text after it, a line that is not the last
        for stay in ["<!-- shale: check 1 sha256-64 a=0000000000000001 hello", "<!-- shale: check 1 sha256-64 a=0000000000000001 --", "<!-- shale: check 1 sha256-64 a=zz"] {
            assert!(!is_cut(stay), "{stay}");
            let x = format!("x\n\n{stay}\n");
            assert_eq!(take(&x, &start), Taken { text: x.clone(), state: State::Missing });
        }
        let not_last = "x\n\n<!-- shale: check 1 sha256-64 a=00\nmore text\n";
        assert_eq!(take(not_last, &start).state, State::Missing);
    }

    // spec: OWN-016
    #[test]
    fn own_016_a_value_is_taken_out_of_every_line_of_the_note_the_broken_ones_included() {
        let m = "m-0123456789abcdef";
        let ok = render(&[e(m, 1), e("b", 2)]);
        let cut = format!("<!-- shale: check 1 sha256-64 {m}=00000000000 b=0000000000000002");
        let in_block = format!("{}\n{ok}\n{}", super::super::blocks::OPEN, super::super::blocks::CLOSE);
        let text = format!("## a\n{in_block}\n{ok}\n{cut}\nm-0123456789abcdef=text stays\n");
        let out = forget(&text, m, &start);
        assert!(out.contains("<!-- shale: check 1 sha256-64 b=0000000000000002 -->"));
        assert!(out.contains("<!-- shale: check 1 sha256-64 b=0000000000000002\n"));
        assert_eq!(out.matches(m).count(), 2, "the person's block and their text keep theirs: {out}");
        assert_eq!(out.lines().filter(|l| l.contains(&format!("{m}=0"))).count(), 1, "only the one in the block");
    }

    // spec: OWN-025
    #[test]
    fn own_025_two_lines_are_settled_entry_by_entry() {
        let base = [e("a", 1), e("b", 1), e("c", 1)];
        let ours = [e("a", 2), e("b", 1), e("c", 3), e("n", 9)];
        let theirs = [e("a", 1), e("b", 4), e("c", 5)];
        // a: only ours changed; b: only theirs; c: both, differently, so dropped; n: new on ours
        assert_eq!(merge_entries(&base, &ours, &theirs), vec![e("a", 2), e("b", 4), e("n", 9)]);
        // the same change on both sides is kept, a removal on one side with no change on the other is a removal
        assert_eq!(merge_entries(&[e("a", 1)], &[e("a", 2)], &[e("a", 2)]), vec![e("a", 2)]);
        assert_eq!(merge_entries(&[e("a", 1), e("b", 1)], &[e("a", 1)], &[e("a", 1), e("b", 1)]), vec![e("a", 1)]);
        // a part that only theirs has comes after ours
        assert_eq!(merge_entries(&[], &[e("a", 1)], &[e("z", 2)]), vec![e("a", 1), e("z", 2)]);
        let m = merge_lines(&render(&base), &render(&ours), &render(&theirs)).unwrap();
        assert_eq!(parse(&m), State::Entries(vec![e("a", 2), e("b", 4), e("n", 9)]));
        assert_eq!(merge_lines(&render(&base), "<!-- shale: check 2 sha256-64 -->", &render(&theirs)), None);
        assert_eq!(merge_lines("x", &render(&ours), &render(&theirs)), None);
    }
}
