//! The abbreviations and the glossary of a thesis (ADR-0039 §8, TEX-050, PDF-041, #652): the
//! blocks ```` ```abbreviations ```` (`key: short | long`) and ```` ```glossary ```` (`key: name |
//! description`) of a note or of all the notes of a book, and the order in which `@abbr:key` is used.
//! The reading view, the built-in PDF, the site and the Word export take what a use says from here;
//! the TeX export writes the same entries as `\newabbreviation` and `\newglossaryentry`.

use crate::markdown::citations::{self, Kind, Target, Token};
use std::collections::HashMap;
use std::ops::Range;

/// One line of a block: an abbreviation (`name` is the short form, `text` the long one) or a term
/// of the glossary (`name` is the term, `text` its description).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Term {
    pub key: String,
    pub name: String,
    pub text: String,
}

/// A block of a note with its lines (the opening fence to the closing one, as a range of line numbers).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub lines: Range<usize>,
    pub terms: Vec<Term>,
}

/// The kind of block a fence's language word names.
fn kind_of(lang: &str) -> Option<Kind> {
    match lang {
        "abbreviations" => Some(Kind::Abbreviation),
        "glossary" => Some(Kind::Glossary),
        _ => None,
    }
}

/// Whether the text of a note may have such a block: a cheap test before the scan.
pub fn may_have_blocks(text: &str) -> bool {
    text.contains("abbreviations") || text.contains("glossary")
}

/// One line `key: a | b`; none for a line that is not one (a blank line, a line without `|`, a key
/// that is no key).
fn parse_line(line: &str) -> Option<Term> {
    let (key, rest) = line.split_once(':')?;
    let key = key.trim();
    if key.is_empty() || citations::key_len(key) != key.len() {
        return None;
    }
    let (name, text) = rest.split_once('|')?;
    let (name, text) = (name.trim(), text.trim());
    (!name.is_empty() && !text.is_empty()).then(|| Term { key: key.to_string(), name: name.to_string(), text: text.to_string() })
}

/// The blocks of a note, in the order of the text; a block with no usable line is left out. A
/// note whose text is somebody else's (an e-mail) has none.
pub fn blocks(text: &str) -> Vec<Block> {
    if !may_have_blocks(text) || citations::is_foreign(text) {
        return Vec::new();
    }
    let lines: Vec<&str> = crate::markdown::lines_with_offsets(text).into_iter().map(|(_, l)| l).collect();
    let front = crate::markdown::front_matter_lines(text);
    crate::syntax::fences(&lines)
        .into_iter()
        .filter(|f| f.open >= front)
        .filter_map(|f| {
            let kind = kind_of(&f.lang)?;
            let body_end = if f.closed { f.end - 1 } else { f.end };
            let terms: Vec<Term> = lines[f.open + 1..body_end.max(f.open + 1)].iter().filter_map(|l| parse_line(l)).collect();
            (!terms.is_empty()).then_some(Block { kind, lines: f.open..f.end, terms })
        })
        .collect()
}

/// The abbreviations and the glossary of a document, and where each abbreviation is first used.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Glossary {
    abbreviations: Vec<Term>,
    terms: Vec<Term>,
    /// the first use of each key of the abbreviations as `@abbr:key`: the note's index and the byte of the key's `@`
    first: HashMap<String, (usize, usize)>,
}

impl Glossary {
    /// The glossary of the notes of a document in reading order (one note when it stands alone). A
    /// key defined twice counts once, the first line; the lists are sorted by name.
    pub fn of_texts(texts: &[&str]) -> Glossary {
        let mut g = Glossary::default();
        for text in texts {
            for block in blocks(text) {
                let list = if block.kind == Kind::Abbreviation { &mut g.abbreviations } else { &mut g.terms };
                for term in block.terms {
                    if !list.iter().any(|t| t.key == term.key) {
                        list.push(term);
                    }
                }
            }
        }
        if g.abbreviations.is_empty() {
            return g;
        }
        for (index, text) in texts.iter().enumerate() {
            if !text.contains("@abbr:") {
                continue;
            }
            for token in citations::scan(text, None) {
                let Token::Group(group) = token else { continue };
                for item in group.items.iter().filter(|i| !i.suppress_author) {
                    if let Target::Reference { kind: Kind::Abbreviation, id } = &item.target {
                        if g.abbreviations.iter().any(|t| t.key == *id) {
                            g.first.entry(id.clone()).or_insert((index, item.range.start));
                        }
                    }
                }
            }
        }
        g
    }

    /// The abbreviations (`Kind::Abbreviation`) or the terms (`Kind::Glossary`), sorted by name.
    pub fn list(&self, kind: Kind) -> Vec<&Term> {
        let mut out: Vec<&Term> = match kind {
            Kind::Abbreviation => self.abbreviations.iter().collect(),
            Kind::Glossary => self.terms.iter().collect(),
            _ => Vec::new(),
        };
        out.sort_by_cached_key(|t| (t.name.to_lowercase(), t.key.clone()));
        out
    }

    /// The abbreviation or term `key` of `kind`.
    pub fn get(&self, kind: Kind, key: &str) -> Option<&Term> {
        match kind {
            Kind::Abbreviation => self.abbreviations.iter().find(|t| t.key == key),
            Kind::Glossary => self.terms.iter().find(|t| t.key == key),
            _ => None,
        }
    }

    /// Whether the use of the abbreviation `key` at byte `at` of the note `index` is its first, which
    /// writes the long form.
    pub fn is_first_use(&self, key: &str, index: usize, at: usize) -> bool {
        self.first.get(key) == Some(&(index, at))
    }

    /// What a use of `kind` and `key` writes: "Long (Short)" at the first use of an abbreviation,
    /// else its short form (`short` asks for it always), or the name of a term; with the text that
    /// explains it (the long form, the description). None for a key the blocks do not define.
    pub fn written(&self, kind: Kind, key: &str, short: bool, index: usize, at: usize) -> Option<(String, String)> {
        let term = self.get(kind, key)?;
        let shown = if kind == Kind::Abbreviation && !short && self.is_first_use(key, index, at) { format!("{} ({})", term.text, term.name) } else { term.name.clone() };
        Some((shown, term.text.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &str = "---\ntitle: X\n---\n# Terms\n\n```abbreviations\ncpu: CPU | Central Processing Unit\nml: ML | Machine Learning\nbad line\n: x | y\nnobar: only\n```\n\n```glossary\nentropy: Entropy | A measure of disorder\n```\n\n```rust\nlet x = 1;\n```\n";

    // spec: PDF-041
    #[test]
    fn pdf_041_the_blocks_are_read_by_line_and_a_line_that_is_none_is_left_out() {
        let found = blocks(NOTE);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].kind, Kind::Abbreviation);
        assert_eq!(found[0].lines, 5..12, "the fence lines, the closing one included");
        assert_eq!(found[0].terms, [Term { key: "cpu".into(), name: "CPU".into(), text: "Central Processing Unit".into() }, Term { key: "ml".into(), name: "ML".into(), text: "Machine Learning".into() }]);
        assert_eq!(found[1].kind, Kind::Glossary);
        assert_eq!(found[1].terms[0].text, "A measure of disorder");
        // a block with nothing usable, a block of front matter and an e-mail are no blocks
        assert!(blocks("```abbreviations\nnothing\n```\n").is_empty());
        assert!(blocks("---\ntype: email\n---\n```glossary\na: A | b\n```\n").is_empty());
    }

    // spec: EDIT-189
    #[test]
    fn edit_189_a_glossary_block_in_a_long_fence_is_read_to_its_end() {
        let found = blocks("````glossary\na: A | first\n```\nb: B | second\n````\n");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].lines, 0..5, "the long fence closes it");
        assert_eq!(found[0].terms.len(), 2);
        assert!(blocks("````md\n```glossary\na: A | b\n```\n````\n").is_empty(), "a glossary written as an example in a long fence is code");
    }

    // spec: PDF-041
    #[test]
    fn pdf_041_the_long_form_stands_at_the_first_use_in_the_reading_order_and_the_short_form_after() {
        let defs = "```abbreviations\nml: ML | Machine Learning\ncpu: CPU | Central Processing Unit\n```\n";
        let one = "# One\n\nWe use [-@abbr:ml] and then @abbr:ml and @abbr:ml again.\n";
        let two = "# Two\n\n@abbr:ml and @abbr:cpu and @abbr:nope.\n";
        let g = Glossary::of_texts(&[defs, one, two]);
        let at = |text: &str, pat: &str| text.find(pat).unwrap();
        // the suppressed use is short and is no first use
        assert_eq!(g.written(Kind::Abbreviation, "ml", true, 1, at(one, "[-@abbr:ml]") + 1).unwrap().0, "ML");
        let first = at(one, "then @abbr:ml") + 5;
        assert_eq!(g.written(Kind::Abbreviation, "ml", false, 1, first).unwrap(), ("Machine Learning (ML)".to_string(), "Machine Learning".to_string()));
        let second = at(one, "and @abbr:ml again") + 4;
        assert_eq!(g.written(Kind::Abbreviation, "ml", false, 1, second).unwrap().0, "ML");
        assert_eq!(g.written(Kind::Abbreviation, "ml", false, 2, 0).unwrap().0, "ML", "another note of the book: not first any more");
        assert_eq!(g.written(Kind::Abbreviation, "cpu", false, 2, at(two, "@abbr:cpu")).unwrap().0, "Central Processing Unit (CPU)");
        assert!(g.written(Kind::Abbreviation, "nope", false, 2, 0).is_none());
    }

    // spec: PDF-041
    #[test]
    fn pdf_041_the_lists_are_sorted_by_name_and_a_key_defined_twice_counts_once() {
        let a = "```abbreviations\nzz: ZZ | Last\naa: aa | First\n```\n";
        let b = "```abbreviations\nzz: Zed | Again\n```\n\n```glossary\nt: Term | Words\n```\n";
        let g = Glossary::of_texts(&[a, b]);
        assert_eq!(g.list(Kind::Abbreviation).iter().map(|t| t.key.as_str()).collect::<Vec<_>>(), ["aa", "zz"]);
        assert_eq!(g.get(Kind::Abbreviation, "zz").unwrap().text, "Last");
        assert_eq!(g.list(Kind::Glossary).len(), 1);
        assert!(Glossary::of_texts(&["plain"]).list(Kind::Abbreviation).is_empty());
    }
}
