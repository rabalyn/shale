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
    pub fn get(&self, id: &str) -> Option<&str> {
        match self {
            State::Entries(e) => e.iter().find(|e| e.id == id).map(|e| e.value.as_str()),
            _ => None,
        }
    }
}

fn inner(line: &str) -> Option<&str> {
    line.strip_suffix('\r').unwrap_or(line).strip_prefix(PREFIX)?.strip_suffix(SUFFIX)
}

/// Whether a line has the shape of the check line.
pub fn is_shaped(line: &str) -> bool {
    inner(line).is_some()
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
        let Some((id, value)) = t.split_once('=') else { return State::Damaged };
        let hex = value.len() == 16 && value.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !valid_id(id) || !hex || entries.iter().any(|e| e.id == id) {
            return State::Damaged;
        }
        entries.push(Entry { id: id.to_string(), value: value.to_string() });
    }
    State::Entries(entries)
}

/// The line for these entries.
pub fn render(entries: &[Entry]) -> String {
    format!("{PREFIX}{VERSION} {ALGORITHM}{}{SUFFIX}", entries.iter().map(|e| format!(" {}={}", e.id, e.value)).collect::<String>())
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
/// line before it when nothing but blank lines follows it.
pub fn take(text: &str, is_start: &dyn Fn(&str) -> bool) -> Taken {
    let lines: Vec<&str> = text.split('\n').collect();
    let spans = spans(&lines, is_start);
    let inside = |i: usize| spans.iter().any(|s| s.0 <= i && i <= s.1);
    let Some(at) = (0..lines.len()).rev().find(|&i| !inside(i) && is_shaped(lines[i])) else { return Taken { text: text.to_string(), state: State::Missing } };
    let state = parse(lines[at]);
    if state == State::Foreign {
        return Taken { text: text.to_string(), state };
    }
    let mut before: Vec<&str> = lines[..at].to_vec();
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
        before.extend_from_slice(&lines[at + 1..]);
        before.join("\n")
    };
    Taken { text, state }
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
    let get = |list: &[Entry], id: &str| list.iter().find(|e| e.id == id).map(|e| e.value.clone());
    let mut ids: Vec<&str> = ours.iter().map(|e| e.id.as_str()).collect();
    for e in theirs {
        if !ids.contains(&e.id.as_str()) {
            ids.push(&e.id);
        }
    }
    ids.into_iter()
        .filter_map(|id| {
            let (b, o, t) = (get(base, id), get(ours, id), get(theirs, id));
            let value = if o == t || t == b {
                o
            } else if o == b {
                t
            } else {
                None
            };
            value.map(|value| Entry { id: id.to_string(), value })
        })
        .collect()
}

/// The merge of three lines (OWN-025): None when one of them is not a line that reads (a foreign, damaged or missing one is not settled here).
pub fn merge_lines(base: &str, ours: &str, theirs: &str) -> Option<String> {
    let read = |l: &str| match parse(l) {
        State::Entries(e) => Some(e),
        _ => None,
    };
    Some(render(&merge_entries(&read(base)?, &read(ours)?, &read(theirs)?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(l: &str) -> bool {
        l.starts_with("## ")
    }

    fn e(id: &str, v: u8) -> Entry {
        Entry { id: id.into(), value: format!("{v:016x}") }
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
