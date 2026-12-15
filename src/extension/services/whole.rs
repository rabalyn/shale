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
use crate::own::line::{self, attach, State};
use crate::own::parts::{decide, entries_of, needs_copy, settle, Current, Decision, Settle};

/// The id of the one part.
pub const PART: &str = "note";

/// What the add-on proposes of a note.
pub struct Version<'a> {
    pub extension: &'a str,
    pub id: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    /// The tags, already made safe.
    pub tags: &'a [String],
}

impl Version<'_> {
    /// The part: the title line and the text.
    pub fn body(&self) -> String {
        format!("# {}\n\n{}", self.title.trim(), self.text.trim_end())
    }
}

/// What a merge made.
#[derive(Debug, PartialEq, Eq)]
pub struct Made {
    pub text: String,
    /// The note is to be copied whole before it is written (OWN-017, OWN-019).
    pub copy: bool,
    /// The person's versions written as blocks.
    pub blocks: u32,
}

/// The note's line is of a newer Shale: it is left as it is.
#[derive(Debug, PartialEq, Eq)]
pub struct Foreign;

fn is_start(l: &str) -> bool {
    l.starts_with("# ")
}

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

/// The front matter as lines and the rest of the note, or no front matter and all of it.
fn split_front(text: &str) -> (Vec<String>, String) {
    let n = crate::markdown::front_matter_lines(text);
    if n == 0 {
        return (vec![], text.to_string());
    }
    let lines: Vec<&str> = text.split('\n').collect();
    (lines[1..n - 1].iter().map(|l| (*l).to_string()).collect(), lines[n.min(lines.len())..].join("\n"))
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

/// The front matter of an update: the person's keys and lines as they are, `source` and `source_id` set, the tags merged (the add-on's are added to the note's, compared without case).
fn front_of(old: &[String], v: &Version) -> String {
    let mut all = entries(old);
    let mut set = |key: &str, lines: Vec<String>| match all.iter_mut().find(|e| e.0 == key) {
        Some(e) => e.1 = lines,
        None => all.push((key.to_string(), lines)),
    };
    set("source", vec![format!("source: {}", crate::import::yaml(v.extension))]);
    set("source_id", vec![format!("source_id: {}", crate::import::yaml(v.id))]);
    let have: Vec<String> = crate::markdown::front_matter_values(&format!("---\n{}\n---\n", old.join("\n"))).into_iter().find(|(k, _)| k == "tags").map(|(_, v)| v).unwrap_or_default();
    let mut tags = have;
    for t in v.tags {
        if !tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            tags.push(t.clone());
        }
    }
    if !tags.is_empty() {
        set("tags", vec![format!("tags: [{}]", tags.join(", "))]);
    }
    let mut out = String::from("---\n");
    all.iter().flat_map(|e| e.1.iter()).for_each(|l| out.push_str(&format!("{l}\n")));
    out.push_str("---\n");
    out
}

/// The note `old` brought up to date with the add-on's version `v`. `proven`: the host kept the hash of this very text when it wrote the note, so nobody edited it.
pub fn merge(old: &str, v: &Version, proven: bool) -> Result<Made, Foreign> {
    let taken = line::take(old, &is_start);
    if taken.state == State::Foreign {
        return Err(Foreign);
    }
    let (front_lines, rest) = split_front(&taken.text);
    let (clean, found) = blocks::extract(&rest, &is_start);
    // the part: from the title line to the end; what is above it is the person's
    let lines: Vec<&str> = clean.split('\n').collect();
    let at = lines.iter().position(|l| l.starts_with("# ")).unwrap_or(0);
    let head = if at == 0 { String::new() } else { format!("{}\n", lines[..at].join("\n")) };
    let body = lines[at..].join("\n").trim_end().to_string();
    let held: Vec<String> = found.into_iter().map(|b| b.inner).collect();
    let stored = match (&taken.state, proven) {
        (_, true) => Some(value(&body)),
        (State::Entries(e), _) => e.iter().find(|e| e.id == PART).map(|e| e.value.clone()),
        _ => None,
    };
    let new = v.body();
    let cur = Current { body: &body, shown: None, heading: None, odd_heading: false };
    let d = with_rules(|r| decide(stored.as_deref(), &cur, &new, &held, r));
    let copy = needs_copy(std::slice::from_ref(&d));
    let (final_body, mut blocks_now, made) = match &d {
        Decision::Keep | Decision::Adopt { .. } => (body.clone(), held.clone(), 0),
        Decision::Replace { block, .. } => {
            let mut b = held.clone();
            b.extend(block.iter().map(|x| blocks::escape_markers(x.trim_matches('\n'))));
            (new.clone(), b, u32::from(block.is_some()))
        }
        Decision::ReplaceAfterCopy { .. } => (new.clone(), held.clone(), 0),
    };
    let known = d.value(stored.as_deref());
    let entries = settle(&[Settle { id: PART.to_string(), known, of_text: value(&final_body) }], copy);
    let mut text = front_of(&front_lines, v);
    text.push_str(&head);
    text.push_str(&final_body);
    for b in blocks_now.drain(..) {
        text.push_str(&format!("\n\n{}", blocks::wrap(&b)));
    }
    text.push('\n');
    // the text that follows the part in the note is part of it (added text, OWN-026): there is none outside
    Ok(Made { text: if entries.is_empty() { text } else { attach(&text, &entries) }, copy, blocks: made })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::own::blocks::{CLOSE, OPEN};

    fn v<'a>(title: &'a str, text: &'a str, tags: &'a [String]) -> Version<'a> {
        Version { extension: "zammad", id: "t1", title, text, tags }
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

        fn run(seed: u64) {
            let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let mut text = first("source v0");
            let (mut words, mut copies, mut log): (Vec<String>, Vec<String>, Vec<String>) = (vec![], vec![], vec![]);
            let mut version = 0;
            for step in 0..25 {
                let word = format!("W{seed}x{step}z");
                let op = rng.below(7);
                log.push(format!("{op}"));
                let before = text.clone();
                match op {
                    0 => text = text.replacen("\n\nsource", &format!("\n\n{word} source"), 1),
                    // text added at the end of the part, sometimes with a line that looks like the title
                    1 => text = text.replacen("\n<!-- shale: check", &format!("\n{}{word}\n\n<!-- shale: check", if rng.below(3) == 0 { "# Pasted\n" } else { "" }), 1),
                    2 => text.push_str(&format!("{word}\n")),
                    3 => text = text.replacen("rating", "rating", 1).replacen("source: \"zammad\"\n", &format!("source: \"zammad\"\nkey-{step}: {word}\n"), 1),
                    4 => text = text.replacen("\n# One", &format!("\n{word}\n\n# One"), 1),
                    // the block of the person's
                    5 => text = text.replacen("\n<!-- shale: check", &format!("\n\n{OPEN}\nmine {word}\n{CLOSE}\n\n<!-- shale: check"), 1),
                    // the source gives its version again, changed or not; the line may have been taken away
                    _ => {
                        version += rng.below(2);
                        let src = format!("source v{version}");
                        let base = if rng.below(4) == 0 { line::take(&text, &is_start).text } else { text.clone() };
                        let m = merge(&base, &v("One", &src, &[]), false).unwrap();
                        let again = merge(&m.text, &v("One", &src, &[]), false).unwrap();
                        assert_eq!((again.text.as_str(), again.copy), (m.text.as_str(), false), "seed {seed}: a second run changes nothing {log:?}\n{}", m.text);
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
