//! The note of a whole-note proposal (EXT-057, OWN-001 to OWN-019, ADR-0080, #1396): an add-on that sends a title, a text and tags and no layout. The note is the front
//! matter the host writes (`imported`, `source`, `source_id`, `tags`), the person's lines above the title, and **one part**, `note`: the title line and the text, to the end.
//! The functions of `crate::own` decide; this file reads the note and writes it, and finds it again.
//!
//! * the add-on's version is `N`, what the host wrote last time is `S` (the value in the check line), what the note holds is `C`; the three ways of OWN-009 apply:
//!   `N` equal to what was written: the note stays as it is, edited or not; `C` untouched: replaced; edited: the new version, and the person's version, or only what they added
//!   below, in a block below it;
//! * a note that has no check line (a note from before, a line the person took away) is of unknown state: it is copied whole, as `Name (conflict …).md`, before the first
//!   change that replaces its text, and not when nothing differs; the hash the host kept of the note this session counts as the proof that nobody edited it (OWN-017 b);
//! * the front matter keys of the person's, the lines above the title and everything after the text are theirs; the tags are merged (the add-on's are added, the person's stay);
//!   `imported` keeps the day of the first import;
//! * a note whose line is of a newer Shale is not written and says so.

use crate::own::blocks::{self, Rules};
use crate::own::canon::value;
use crate::own::line::{self, attach, Entry, State};
use crate::own::parts::{decide, entries_of, needs_copy, settle, Current, Decision, Settle};

pub use crate::own::kinds::{title_at, WHOLE_PART as PART};

/// What the add-on proposes of a note.
pub struct Version<'a> {
    pub title: &'a str,
    pub text: &'a str,
    /// The tags, already made safe.
    pub tags: &'a [String],
}

impl Version<'_> {
    /// The part: the title line and the text, as the host writes it: a line of the text that has the shape of a marker or of the check line is made inert (OWN-005, OWN-007),
    /// so the add-on's words are never read back as a block of the person's.
    pub fn body(&self) -> String {
        format!("# {}\n\n{}", self.title.trim().lines().next().unwrap_or(""), blocks::escape_markers(self.text.trim_end()))
    }
}

pub use crate::own::kinds::{Foreign, Made};

use crate::own::kinds::whole_is_start as is_start;

fn with_rules<R>(f: impl FnOnce(&Rules) -> R) -> R {
    let structure = |l: &str| l.starts_with("# ");
    let cut = |l: &str| l.to_string();
    f(&Rules { is_structure: &structure, cut_id: &cut })
}

/// A new note: `front` (what `import::front` made) then the part, then the check line.
pub fn new_note(front: &str, v: &Version) -> String {
    let body = v.body();
    let entries = entries_of(&[(PART.to_string(), body.clone())]);
    attach(&format!("{front}\n{body}\n"), &entries)
}

/// The entries of front-matter lines: a key and its lines (the lines of a key that continue it belong to it).
fn entries(lines: &[String]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = vec![];
    for l in lines {
        let top = !l.starts_with([' ', '\t', '-', '#']) && l.contains(':');
        match (top, out.last_mut()) {
            (true, _) => out.push((l.split(':').next().unwrap_or("").trim().to_string(), vec![l.clone()])),
            (false, Some(e)) => e.1.push(l.clone()),
            (false, None) => out.push((String::new(), vec![l.clone()])),
        }
    }
    out
}

/// The lines of the key `tags` with the tags `missing` added **in the form the note has**: `tags: [a, b]` gets `, c`, a block list gets `  - c` lines with its indent, a plain single
/// value becomes a list. A form that is not understood (a quote, a comment, a flow list on several lines, a block scalar) is left as it is: None.
fn add_tags(lines: &[String], missing: &[String]) -> Option<Vec<String>> {
    let first = lines.first()?;
    let rest = first.strip_prefix("tags:")?.trim();
    if lines.len() == 1 && rest.starts_with('[') && rest.ends_with(']') && !rest.contains('#') && !rest.contains(['"', '\'']) {
        let inner = rest[1..rest.len() - 1].trim();
        let all = if inner.is_empty() { missing.join(", ") } else { format!("{inner}, {}", missing.join(", ")) };
        return Some(vec![format!("tags: [{all}]")]);
    }
    if rest.is_empty() && lines.len() > 1 && lines[1..].iter().all(|l| l.trim_start().starts_with("- ")) {
        let last = lines.last()?;
        let indent: String = last.chars().take_while(|c| c.is_whitespace()).collect();
        let mut out = lines.to_vec();
        out.extend(missing.iter().map(|t| format!("{indent}- {t}")));
        return Some(out);
    }
    if lines.len() == 1 && !rest.is_empty() && !rest.starts_with(['[', '"', '\'', '|', '>', '&', '*', '!']) && !rest.contains(['#', ',', ':']) {
        return Some(vec![format!("tags: [{rest}, {}]", missing.join(", "))]);
    }
    None
}

/// A value of the front matter as the note says it, without the comment after it (`x # comment`, `\"x\" # comment`): the reader of the front matter keeps the comment in the value.
pub fn plain(v: &str) -> String {
    let v = v.trim();
    for q in ['"', '\''] {
        if let Some(rest) = v.strip_prefix(q) {
            if let Some(end) = rest.find(q) {
                return rest[..end].to_string();
            }
        }
    }
    v.split(" #").next().unwrap_or(v).trim().to_string()
}

/// The front matter of an update, **only where something differs**: the tags that the note lacks (added to
/// the note's own list in its own form, compared without case). Every other line, quote and comment stays as it is. None: nothing changes.
fn edit_front(lines: &[String], v: &Version) -> Option<Vec<String>> {
    let doc = format!("{}\n", lines.join("\n"));
    let values = crate::markdown::front_matter_values(&doc);
    let mut all = entries(&lines[1..lines.len() - 1]);
    let mut changed = false;
    let have: Vec<String> = values.iter().find(|(k, _)| k == "tags").map(|(_, v)| v.clone()).unwrap_or_default();
    let mut missing: Vec<String> = vec![];
    for t in v.tags {
        if !have.iter().chain(&missing).any(|x| x.eq_ignore_ascii_case(t)) {
            missing.push(t.clone());
        }
    }
    if !missing.is_empty() {
        match all.iter_mut().find(|e| e.0 == "tags") {
            Some(e) => {
                if let Some(new) = add_tags(&e.1, &missing) {
                    e.1 = new;
                    changed = true;
                }
            }
            None => {
                all.push(("tags".to_string(), vec![format!("tags: [{}]", missing.join(", "))]));
                changed = true;
            }
        }
    }
    changed.then(|| {
        let mut out = vec![lines[0].clone()];
        out.extend(all.into_iter().flat_map(|e| e.1));
        out.push(lines[lines.len() - 1].clone());
        out
    })
}

/// The note `old` brought up to date with the add-on's version `v`. A value in the check line always wins: `proven` (the host kept the hash of this very text when it wrote the
/// note) counts only for a note **without** a line (OWN-017 b). What does not change stays byte for byte, the note itself when nothing changes, and the line ends of the
/// note are kept (a note with `\r\n` is written with `\r\n`).
pub fn merge(old: &str, v: &Version, proven: bool) -> Result<Made, Foreign> {
    let crlf = crate::own::canon::uses_crlf(old);
    let unchanged = |m: Made| Made { text: crate::own::canon::with_ends(&m.text, crlf), ..m };
    let text = crate::own::canon::unix(old);
    let taken = line::take(&text, &is_start);
    if taken.state == State::Foreign {
        return Err(Foreign);
    }
    let lines: Vec<&str> = taken.text.split('\n').collect();
    let n = crate::markdown::front_matter_lines(&taken.text).min(lines.len());
    let (front, rest) = lines.split_at(n);
    let spans = blocks::spans(rest, &is_start);
    let at = title_at(rest, &spans).unwrap_or(0);
    // the part: from the title line to the end, without the blocks that are in it; what is above it (blocks too) is the person's and stays as it is
    let held: Vec<String> = spans.iter().filter(|s| s.0 >= at).map(|s| rest[s.0 + 1..s.1].join("\n")).collect();
    let body_lines: Vec<&str> = blocks::outside(rest, &spans, at);
    let body = body_lines.join("\n").trim_end().to_string();
    let stored: Option<Entry> = match (&taken.state, proven) {
        (State::Entries(e), _) => e.iter().find(|e| e.id == PART).cloned(),
        (_, true) => Some(Entry::new(PART, value(&body))),
        _ => None,
    };
    let new = v.body();
    let cur = Current { body: &body, shown: None, heading: None, odd_heading: false };
    let d = with_rules(|r| decide(stored.as_ref(), &cur, &new, &held, r));
    let copy = needs_copy(std::slice::from_ref(&d));
    let replaced = matches!(d, Decision::Replace { .. } | Decision::ReplaceAfterCopy { .. });
    let final_body = if replaced { new.clone() } else { body.clone() };
    let known = d.entry(PART, stored.as_ref());
    let entries = settle(&[Settle { id: PART.to_string(), known, of_text: value(&final_body) }], copy);
    let front_text: Vec<String> = front.iter().map(|l| (*l).to_string()).collect();
    let front_edit = if front_text.len() >= 2 { edit_front(&front_text, v) } else { None };
    // nothing changes: the note itself, as it is
    let same_line = matches!(&taken.state, State::Entries(e) if *e == entries);
    if !replaced && front_edit.is_none() && same_line {
        return Ok(Made { text: old.to_string(), copy: false, blocks: 0 });
    }
    let mut out: Vec<String> = front_edit.unwrap_or(front_text);
    out.extend(rest[..at].iter().map(|l| (*l).to_string()));
    let mut made = 0;
    let tail: String = if replaced {
        let mut t = final_body.clone();
        for b in &held {
            t.push_str(&format!("\n\n{}", blocks::wrap(b)));
        }
        if let Decision::Replace { block: Some(b), .. } = &d {
            t.push_str(&format!("\n\n{}", blocks::wrap(&blocks::escape_markers(b.trim_matches('\n')))));
            made = 1;
        }
        t
    } else {
        rest[at..].join("\n").trim_end().to_string()
    };
    let mut text = out.join("\n");
    if !out.is_empty() {
        text.push('\n');
    }
    text.push_str(&tail);
    text.push('\n');
    let text = if entries.is_empty() { text } else { attach(&text, &entries) };
    Ok(unchanged(Made { text, copy, blocks: made }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own::blocks::{CLOSE, OPEN};

    fn v<'a>(title: &'a str, text: &'a str, tags: &'a [String]) -> Version<'a> {
        Version { title, text, tags }
    }

    fn front(tags: &[String]) -> String {
        let t = if tags.is_empty() { String::new() } else { format!("tags: [{}]\n", tags.join(", ")) };
        format!("---\nimported: 2026-12-15\nsource: \"zammad\"\nsource_id: \"t1\"\n{t}---\n")
    }

    fn first(text: &str) -> String {
        new_note(&front(&[]), &v("One", text, &[]))
    }

    // spec: OWN-002, OWN-003
    #[test]
    fn own_002_a_new_whole_note_has_one_part_and_the_check_line_last_and_the_same_text_again_changes_nothing() {
        let n = first("first");
        assert!(n.starts_with("---\nimported: 2026-12-15\n") && n.contains("\n# One\n\nfirst\n") && n.trim_end().lines().last().unwrap().starts_with("<!-- shale: check 1 sha256-64 note="), "{n}");
        let again = merge(&n, &v("One", "first", &[]), false).unwrap();
        assert_eq!((again.text.as_str(), again.copy, again.blocks), (n.as_str(), false, 0));
    }

    // spec: OWN-009, OWN-026
    #[test]
    fn own_009_an_edit_of_the_text_gets_the_new_version_and_theirs_below_and_what_they_added_alone() {
        let n = first("first");
        // the source says nothing new: what the person wrote stays, and nothing is written
        let edited = n.replace("first\n", "first, mine\n");
        assert_eq!(merge(&edited, &v("One", "first", &[]), false).unwrap().text, edited);
        // the source changed: the new version, and the person's below it
        let m = merge(&edited, &v("One", "second", &[]), false).unwrap();
        assert!(!m.copy && m.blocks == 1 && m.text.contains(&format!("second\n\n{OPEN}\n")) && m.text.contains("first, mine") && m.text.contains(CLOSE), "{}", m.text);
        // a second run: no second block
        let again = merge(&m.text, &v("One", "second", &[]), false).unwrap();
        assert_eq!((again.text.as_str(), again.blocks), (m.text.as_str(), 0));
        // text only added below is kept alone
        let added = n.replace("first\n", "first\n\nMY COMMENT\n");
        let m = merge(&added, &v("One", "second", &[]), false).unwrap();
        assert!(m.text.contains(&format!("{OPEN}\nMY COMMENT\n{CLOSE}")) && !m.text.contains("first"), "{}", m.text);
    }

    // spec: OWN-003
    #[test]
    fn own_003_text_typed_below_the_line_and_the_persons_keys_and_lines_stay() {
        let n = first("first");
        let mine = n.replacen("source: \"zammad\"\n", "source: \"zammad\"\nrating: 5\n", 1).replacen("\n# One", "\nMy line above.\n\n# One", 1) + "typed below the line\n";
        let m = merge(&mine, &v("One", "second", &[]), false).unwrap();
        assert!(m.text.contains("rating: 5\n") && m.text.contains("\nMy line above.\n\n# One\n\nsecond") && m.text.contains("typed below the line"), "{}", m.text);
        assert!(m.blocks == 1 && !m.copy, "what they typed below the line is added text: {}", m.text);
        assert!(m.text.trim_end().lines().last().unwrap().starts_with("<!-- shale: check"), "{}", m.text);
    }

    // spec: OWN-017
    #[test]
    fn own_017_a_note_without_a_line_is_copied_whole_only_when_its_text_would_be_replaced_and_the_hash_of_the_host_proves_it_unedited() {
        let n = first("first");
        let before = line::take(&n, &is_start).text;
        // nothing differs: nothing changes (the line is made), no copy
        let same = merge(&before, &v("One", "first", &[]), false).unwrap();
        assert!(!same.copy && same.text.contains("shale: check"));
        // the text differs: a copy first, no block
        let c = merge(&before.replace("first", "first, mine"), &v("One", "second", &[]), false).unwrap();
        assert!(c.copy && c.blocks == 0 && c.text.contains("second") && !c.text.contains("mine"), "{}", c.text);
        // the host kept the hash of this text (this session): proven, no copy
        let p = merge(&before, &v("One", "second", &[]), true).unwrap();
        assert!(!p.copy && p.blocks == 0 && p.text.contains("second"));
    }

    // spec: OWN-003, OWN-027
    #[test]
    fn own_003_a_note_of_a_newer_shale_is_not_written() {
        let n = first("first").replace("shale: check 1 ", "shale: check 2 ");
        assert_eq!(merge(&n, &v("One", "second", &[]), false), Err(Foreign));
    }

    // spec: OWN-009
    #[test]
    fn own_009_the_tags_are_merged_and_the_day_of_the_first_import_stays() {
        let tags = ["a".to_string()];
        let n = new_note(&front(&tags), &v("One", "first", &tags));
        let mine = n.replace("tags: [a]", "tags: [a, mine]");
        let more = ["b".to_string(), "A".to_string()];
        let m = merge(&mine, &v("One", "first", &more), false).unwrap();
        assert!(m.text.contains("tags: [a, mine, b]\n") && m.text.contains("imported: 2026-12-15\n"), "{}", m.text);
    }

    const F: &str = "---\nimported: 2026-12-01\nsource: x\nsource_id: 1\n---\n";

    fn w<'a>(t: &'a str, tags: &'a [String]) -> Version<'a> {
        Version { title: "T", text: t, tags }
    }

    fn go(old: &str, t: &str, proven: bool) -> Made {
        merge(old, &w(t, &[]), proven).unwrap()
    }

    // spec: OWN-005, OWN-007
    #[test]
    fn own_007_the_add_ons_own_text_is_made_inert_and_never_read_back_as_the_persons_block() {
        let t = "a\n<!-- shale: mine -->\nx\n<!-- /shale: mine -->\nb";
        let n = new_note(F, &w(t, &[]));
        assert_eq!(go(&n, t, false).text, n, "nothing new");
        let b = go(&n, "new", false);
        assert!(!b.text.contains("\nx\n") && b.blocks == 0, "the add-on's words did not become the person's: {}", b.text);
        // a check line in the add-on's text is no check line
        let t = "a\n<!-- shale: check 2 sha256-64 note=00000000000000aa -->\nb";
        let n = new_note(F, &w(t, &[]));
        let m = go(&n, "new", false);
        assert!(m.blocks == 0 && !m.text.contains("check 2"), "{}", m.text);
        let t = "a\n<!-- shale: check 2 sha256-64 note=00000000000000aa -->";
        let m = go(&new_note(F, &w(t, &[])), "new", false);
        assert_eq!(m.blocks, 0);
    }

    // spec: OWN-009
    #[test]
    fn own_009_nothing_new_changes_not_a_byte_and_blocks_stay_where_they_are() {
        let n = new_note(F, &w("one\n\ntwo", &[])).replace("one\n", "one\n\n<!-- shale: mine -->\nmid\n<!-- /shale: mine -->\n").replace("\n# T", "\n\n<!-- shale: mine -->\ntop\n<!-- /shale: mine -->\n\n# T");
        assert_eq!(go(&n, "one\n\ntwo", false).text, n);
        // a block above the title stays above it; one inside goes below the new text, in order
        let m = go(&n, "three", false);
        assert!(m.text.find("top").unwrap() < m.text.find("# T").unwrap() && m.text.find("three").unwrap() < m.text.find("mid").unwrap(), "{}", m.text);
        // the line of the person's own key and quotes stay too
        let quoted = new_note("---\nsource: x\nsource_id: 1\nnote: 'quoted' # mine\n---\n", &w("one", &[]));
        assert_eq!(go(&quoted, "one", false).text, quoted);
    }

    // spec: OWN-017
    #[test]
    fn own_017_a_value_in_the_line_always_wins_and_the_proof_counts_only_for_a_note_without_a_line() {
        let n = new_note(F, &w("one", &[])).replace("one\n", "one MINE\n");
        let m = go(&n, "two", true);
        assert!(m.text.contains("MINE") && m.blocks == 1 && !m.copy, "{}", m.text);
        let bare = line::take(&n, &is_start).text;
        let p = go(&bare, "two", true);
        assert!(!p.text.contains("MINE") && !p.copy, "a note without a line that the host proved unedited: {}", p.text);
    }

    // spec: OWN-009
    #[test]
    fn own_009_a_comment_after_source_is_no_change_and_the_note_is_found_by_the_value_without_it() {
        let f = "---\nsource: x # mine\nsource_id: \"1\" # and mine\n---\n";
        let n = new_note(f, &w("one", &[]));
        assert_eq!(go(&n, "one", false).text, n, "the note is not touched: its identity is what found it");
        assert_eq!((plain("x # mine"), plain("\"1\" # and mine"), plain("'a b' # c"), plain("plain")), ("x".into(), "1".into(), "a b".into(), "plain".into()));
    }

    // spec: OWN-009
    #[test]
    fn own_009_the_persons_tags_are_not_rewritten_and_only_a_missing_tag_is_added_in_the_form_the_note_has() {
        let f = "---\nsource: x\nsource_id: 1\ntags:\n  - \"a: b\" # mine\n  - c\n---\n";
        let n = new_note(f, &w("one", &[]));
        let c = ["c".to_string()];
        assert_eq!(merge(&n, &w("one", &c), false).unwrap().text, n, "no tag is missing: not a byte changes");
        let m = merge(&n, &w("two", &["c".to_string(), "d".to_string()]), false).unwrap();
        assert!(m.text.contains("  - \"a: b\" # mine\n  - c\n  - d\n"), "{}", m.text);
        // a flow list, a single value, a form that is not understood
        let flow = new_note("---\nsource: x\nsource_id: 1\ntags: [a, b]\n---\n", &w("one", &[]));
        assert!(merge(&flow, &w("one", &["c".to_string()]), false).unwrap().text.contains("tags: [a, b, c]\n"));
        let single = new_note("---\nsource: x\nsource_id: 1\ntags: a\n---\n", &w("one", &[]));
        assert!(merge(&single, &w("one", &["c".to_string()]), false).unwrap().text.contains("tags: [a, c]\n"));
        let odd = new_note("---\nsource: x\nsource_id: 1\ntags: [a, \"b: c\"] # mine\n---\n", &w("one", &[]));
        assert_eq!(merge(&odd, &w("one", &["z".to_string()]), false).unwrap().text, odd, "a form that is not understood is left alone");
        let none = new_note("---\nsource: x\nsource_id: 1\n---\n", &w("one", &[]));
        assert!(merge(&none, &w("one", &["z".to_string()]), false).unwrap().text.contains("tags: [z]\n"));
    }

    // spec: OWN-005
    #[test]
    fn own_005_a_note_with_crlf_keeps_its_line_ends_and_is_not_taken_for_edited() {
        let n = new_note(F, &w("one\n\ntwo", &[])).replace('\n', "\r\n");
        let same = go(&n, "one\n\ntwo", false);
        assert_eq!((same.blocks, same.copy), (0, false));
        assert_eq!(same.text, n);
        let m = go(&n, "three", false);
        assert!(m.text.contains("three") && !m.text.replace("\r\n", "").contains('\n') && !m.text.replace("\r\n", "").contains('\r'), "{:?}", m.text);
    }

    // spec: OWN-009, OWN-017
    #[test]
    fn own_009_a_changed_title_a_note_without_a_title_and_a_title_in_a_code_fence_lose_no_word() {
        // the person changed the title line: an edit of the part, kept in a block
        let n = new_note(F, &w("one", &[])).replace("# T\n", "# My own title\n");
        let m = go(&n, "two", false);
        assert!(m.text.contains("# T\n\ntwo") && m.text.contains(&format!("{OPEN}\n\\# My own title")), "{}", m.text);
        // no title line at all
        let bare = format!("{F}\nJust my words.\n");
        let m = go(&line::take(&new_note(F, &w("one", &[])), &is_start).text.replace("# T\n\none", "Just my words."), "two", false);
        assert!(m.copy && m.text.contains("# T\n\ntwo"), "{}", m.text);
        let _ = bare;
        // a `# ` line in a code fence above the title is no title: what is above the real title is the person's and stays
        let n = new_note(F, &w("one", &[])).replace("\n# T", "\n```\n# not a title\n```\n\n# T");
        let m = go(&n, "two", false);
        assert!(m.text.contains("```\n# not a title\n```\n\n# T\n\ntwo"), "{}", m.text);
    }

    fn entry_of(text: &str) -> Entry {
        match line::take(text, &is_start).state {
            State::Entries(e) => e.into_iter().find(|e| e.id == PART).expect("the part has an entry"),
            other => panic!("{other:?}"),
        }
    }

    /// The note after a rename made the host rewrite the link in it, as `Vault::write_rewrite` does.
    fn renamed(note: &str) -> String {
        crate::note_rules::rewritten(note, &note.replace("[[Old]]", "[[New]]"))
    }

    // spec: OWN-013
    #[test]
    fn own_013_a_link_the_host_corrected_stays_when_the_source_sends_the_same_text_again() {
        let n = first("see [[Old]]");
        let r = renamed(&n);
        assert!(r.contains("see [[New]]") && !r.contains("[[Old]]"), "{r}");
        // the source sends the text it sent before: nothing is written and the link stays
        let again = merge(&r, &v("One", "see [[Old]]", &[]), false).unwrap();
        assert_eq!((again.text.as_str(), again.copy, again.blocks), (r.as_str(), false, 0));
        // (the line holds the value of what the source gave)
        assert_eq!(entry_of(&r).source.as_deref(), Some(entry_of(&n).value.as_str()));
        // a real update of the source replaces the part with no block, and the line forgets the old source value
        let real = merge(&r, &v("One", "see [[Old]], and more", &[]), false).unwrap();
        assert!(real.text.contains("see [[Old]], and more") && !real.text.contains("[[New]]") && (real.blocks, real.copy) == (0, false), "{}", real.text);
        assert_eq!(entry_of(&real.text), Entry::new(PART, value("# One\n\nsee [[Old]], and more")));
        // the source gives the corrected text: only the line changes (it forgets the source value), so that a later return to the old text is an update
        let adopted = merge(&r, &v("One", "see [[New]]", &[]), false).unwrap();
        assert_eq!(line::take(&adopted.text, &is_start).text, line::take(&r, &is_start).text);
        assert_eq!(entry_of(&adopted.text).source, None);
        let back = merge(&adopted.text, &v("One", "see [[Old]]", &[]), false).unwrap();
        assert!(back.text.contains("see [[Old]]") && !back.text.contains("[[New]]") && back.blocks == 0, "{}", back.text);
    }

    // spec: OWN-013
    #[test]
    fn own_013_an_edit_and_a_rewrite_of_the_link_in_either_order_leave_the_edit_the_persons() {
        let n = first("see [[Old]]");
        // edit, then rewrite: the part did not match, so its entry stays whole
        let edited = n.replace("see [[Old]]", "my words, see [[Old]]");
        let r = renamed(&edited);
        assert_eq!(entry_of(&r), entry_of(&n));
        assert_eq!(merge(&r, &v("One", "see [[Old]]", &[]), false).unwrap().text, r, "the same source text again: the edit stays");
        let m = merge(&r, &v("One", "other", &[]), false).unwrap();
        assert!(m.blocks == 1 && m.text.contains("my words, see [[New]]") && m.text.contains("other"), "a real update keeps the person's version: {}", m.text);
        // rewrite, then edit
        let r = renamed(&n);
        let edited = r.replace("see [[New]]", "my words, see [[New]]");
        assert_eq!(merge(&edited, &v("One", "see [[Old]]", &[]), false).unwrap().text, edited);
        let m = merge(&edited, &v("One", "other", &[]), false).unwrap();
        assert!(m.blocks == 1 && m.text.contains("my words, see [[New]]"), "{}", m.text);
        // two renames keep the first source value, renamed back drops it
        let twice = crate::note_rules::rewritten(&r, &r.replace("[[New]]", "[[Newer]]"));
        assert_eq!(entry_of(&twice).source, entry_of(&n).source.clone().or(Some(entry_of(&n).value)));
        let back = crate::note_rules::rewritten(&twice, &twice.replace("[[Newer]]", "[[Old]]"));
        assert_eq!(entry_of(&back), entry_of(&n));
    }

    // spec: OWN-024
    mod random {
        use super::*;

        struct Rng(u64);

        impl Rng {
            fn below(&mut self, n: usize) -> usize {
                let mut x = self.0;
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                self.0 = x;
                (x.wrapping_mul(0x2545_F491_4F6C_DD1D) % n.max(1) as u64) as usize
            }
        }

        /// What the add-on sends: sometimes with lines of the shape of a marker or of the check line, and a fenced title.
        fn source(version: usize, shape: usize) -> String {
            let base = format!("source v{version}");
            match shape {
                0 => format!("{base}\n<!-- shale: mine -->\nx{version}\n<!-- /shale: mine -->"),
                1 => format!("{base}\n<!-- shale: check 2 sha256-64 note=00000000000000aa -->\ntail"),
                2 => format!("{base}\n```\n# not a title\n```"),
                _ => base,
            }
        }

        fn run(seed: u64) {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let tags0 = ["t1".to_string()];
            let front = match seed % 3 {
                0 => "---\nimported: 2026-12-15\nsource: \"zammad\"\nsource_id: \"t1\"\ntags: [t1]\n---\n".to_string(),
                1 => "---\nimported: 2026-12-15\nsource: \"zammad\"\nsource_id: \"t1\"\ntags:\n  - \"t1\" # mine\n---\n".to_string(),
                _ => "---\nimported: 2026-12-15\nsource: \"zammad\"\nsource_id: \"t1\"\ntags: t1\n---\n".to_string(),
            };
            let both = ["t1".to_string(), "t2".to_string()];
            let mut text = new_note(&front, &v("One", &source(0, 3), &tags0));
            let (mut words, mut copies, mut log): (Vec<String>, Vec<String>, Vec<String>) = (vec![], vec![], vec![]);
            let mut version = 0;
            for step in 0..25 {
                let word = format!("W{seed}x{step}z");
                let op = rng.below(12);
                log.push(format!("{op}"));
                let before = text.clone();
                match op {
                    0 => text = text.replacen("\n\nsource", &format!("\n\n{word} source"), 1),
                    // text added at the end of the part, sometimes with a line that looks like the title
                    1 => text = text.replacen("\n<!-- shale: check", &format!("\n{}{word}\n\n<!-- shale: check", if rng.below(3) == 0 { "# Pasted\n" } else { "" }), 1),
                    2 => text.push_str(&format!("{word}\n")),
                    3 => text = text.replacen("source: \"zammad\"\n", &format!("source: \"zammad\"\nkey-{step}: {word} # mine\n"), 1),
                    4 => text = text.replacen("\n# One", &format!("\n{word}\n\n# One"), 1),
                    // the block of the person's, below the text or above the title
                    5 => text = text.replacen("\n<!-- shale: check", &format!("\n\n{OPEN}\nmine {word}\n{CLOSE}\n\n<!-- shale: check"), 1),
                    6 => text = text.replacen("\n# One", &format!("\n{OPEN}\ntop {word}\n{CLOSE}\n\n# One"), 1),
                    // a fenced `# ` line above the title, the title changed, the line ends changed
                    7 => text = text.replacen("\n# One", &format!("\n```\n# F{word}\n```\n\n# One"), 1),
                    8 => text = text.replacen("# One", &format!("# One {word}"), 1),
                    9 if !text.contains('\r') => text = text.replace('\n', "\r\n"),
                    // the source gives its version again, changed or not; the line may have been taken away
                    _ => {
                        version += rng.below(2);
                        let src = source(version, rng.below(5));
                        let base = if rng.below(4) == 0 { line::take(&text, &is_start).text } else { text.clone() };
                        let tags: &[String] = if rng.below(2) == 0 { &tags0 } else { &both };
                        let m = merge(&base, &v("One", &src, tags), false).unwrap();
                        let again = merge(&m.text, &v("One", &src, tags), false).unwrap();
                        assert_eq!((again.text.as_str(), again.copy), (m.text.as_str(), false), "seed {seed}: a second run changes nothing {log:?}\n{}", m.text);
                        // the front matter is never broken: it still reads, and the person's tag is there
                        assert!(crate::markdown::front_matter_lines(&m.text) > 0 && m.text.contains("t1"), "seed {seed}: {log:?}\n{}", m.text);
                        if m.copy {
                            copies.push(base.clone());
                        }
                        text = m.text;
                        continue;
                    }
                }
                if text != before && text.contains(&word) {
                    words.push(word);
                }
                for w in &words {
                    assert!(text.contains(w.as_str()) || copies.iter().any(|c| c.contains(w.as_str())), "seed {seed}: {w} lost {log:?}\n{text}");
                }
            }
            for w in &words {
                assert!(text.contains(w.as_str()) || copies.iter().any(|c| c.contains(w.as_str())), "seed {seed}: {w} is neither in the note nor in a copy {log:?}\n{text}");
            }
        }

        #[test]
        fn own_024_the_persons_words_are_never_lost_in_a_whole_note() {
            let seeds = std::env::var("OWN_SEEDS").ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(400);
            (1..=seeds).for_each(run);
        }
    }
}
