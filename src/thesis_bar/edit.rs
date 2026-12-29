//! What the buttons of the thesis bar do to the text of a note (EDIT-131, EDIT-132, ADR-0039 §9):
//! pure functions of the text and the selection (bytes) that return the new text and the new
//! selection, as `format::apply` does for the formatting toolbar. The pickers and the label
//! dialog that ask for the key or the id are `dialogs.rs`; the buttons are `mod.rs`.

use crate::format::{block_after, Out};
use crate::markdown::citations::{self, Kind, Token};
use crate::markdown::{self, fenced_code_lines, find_math, front_matter_lines, lines_with_offsets};
use crate::note_props;
use std::ops::Range;

/// The markers of ADR-0039 §5 and §8: a comment on a line of its own that says where a list stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Bibliography,
    ListOfFigures,
    ListOfTables,
    ListOfAbbreviations,
    ListOfGlossary,
}

impl Marker {
    pub const ALL: [Marker; 5] = [Marker::Bibliography, Marker::ListOfFigures, Marker::ListOfTables, Marker::ListOfAbbreviations, Marker::ListOfGlossary];

    fn word(self) -> &'static str {
        match self {
            Marker::Bibliography => "bibliography",
            Marker::ListOfFigures => "list-of-figures",
            Marker::ListOfTables => "list-of-tables",
            Marker::ListOfAbbreviations => "list-of-abbreviations",
            Marker::ListOfGlossary => "list-of-glossary",
        }
    }

    /// The name in the Insert menu.
    pub fn label(self) -> &'static str {
        match self {
            Marker::Bibliography => "Bibliography",
            Marker::ListOfFigures => "List of figures",
            Marker::ListOfTables => "List of tables",
            Marker::ListOfAbbreviations => "List of abbreviations",
            Marker::ListOfGlossary => "List of glossary",
        }
    }

    /// The line the marker is: `<!-- shale: bibliography -->`.
    pub fn line(self) -> String {
        format!("<!-- shale: {} -->", self.word())
    }
}

/// What the Insert menu of the thesis puts into a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Insertion {
    Marker(Marker),
    Block(Block),
}

impl Insertion {
    /// The Insert menu of the thesis bar and the thesis entries of the right-click menu (EDIT-130, EDIT-328): the markers,
    /// then the blocks; `None` is the line between them.
    pub fn menu() -> Vec<Option<Insertion>> {
        Marker::ALL.into_iter().map(|m| Some(Insertion::Marker(m))).chain([None]).chain(Block::ALL.into_iter().map(|b| Some(Insertion::Block(b)))).collect()
    }

    pub fn label(self) -> &'static str {
        match self {
            Insertion::Marker(m) => m.label(),
            Insertion::Block(b) => b.label(),
        }
    }

    /// What a person types for the same thing: the first line of what it writes.
    pub fn typed(self) -> String {
        match self {
            Insertion::Marker(m) => m.line(),
            Insertion::Block(b) => format!("```{}", b.fence()),
        }
    }
}

/// Whether the note has the marker on a line of its own already.
pub fn has_marker(text: &str, m: Marker) -> bool {
    let line = m.line();
    text.lines().any(|l| l.trim() == line)
}

/// The two fenced blocks of ADR-0039 §8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    Abbreviations,
    Glossary,
}

impl Block {
    pub const ALL: [Block; 2] = [Block::Abbreviations, Block::Glossary];

    fn fence(self) -> &'static str {
        match self {
            Block::Abbreviations => "abbreviations",
            Block::Glossary => "glossary",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Block::Abbreviations => "Abbreviations",
            Block::Glossary => "Glossary",
        }
    }

    /// The example line of a new block (EDIT-129).
    fn example(self) -> &'static str {
        match self {
            Block::Abbreviations => "key: short | long",
            Block::Glossary => "key: name | description",
        }
    }
}

/// The parts of a thesis (ADR-0039 §7) a note or a heading can be marked as; `Chapter` is none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Abstract,
    Declaration,
    Preface,
    Appendix,
    Chapter,
}

impl Part {
    pub const ALL: [Part; 5] = [Part::Abstract, Part::Declaration, Part::Preface, Part::Appendix, Part::Chapter];

    pub fn label(self) -> &'static str {
        match self {
            Part::Abstract => "Abstract",
            Part::Declaration => "Declaration",
            Part::Preface => "Preface",
            Part::Appendix => "Appendix",
            Part::Chapter => "Chapter",
        }
    }

    /// The value of `thesis-part:` and the class of a heading; none for a chapter.
    fn word(self) -> Option<&'static str> {
        match self {
            Part::Abstract => Some("abstract"),
            Part::Declaration => Some("declaration"),
            Part::Preface => Some("preface"),
            Part::Appendix => Some("appendix"),
            Part::Chapter => None,
        }
    }
}

/// Where the caption of figures or tables stands: above, below, or the default (the key is taken out).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionAt {
    Above,
    Below,
    Default,
}

/// Which captions a setting of the Captions menu is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Floats {
    Tables,
    Figures,
}

impl Floats {
    fn key(self) -> &'static str {
        match self {
            Floats::Tables => "table-caption",
            Floats::Figures => "figure-caption",
        }
    }
}

/// What a button or a menu entry of the thesis bar does to the text (the parts that need no question).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// `[@key]`, or `; @key` in the group the cursor is in
    Cite {
        key: String,
    },
    /// `@fig:x`, or `[-@fig:x]` for the number only
    Reference {
        kind: Kind,
        id: String,
        number_only: bool,
    },
    /// `{#fig:id}` at the place of the thing under the cursor (ADR-0039 §2)
    Label {
        kind: Kind,
        id: String,
    },
    Marker(Marker),
    Block(Block),
    /// `in_book`: the note of a book, whose property `thesis-part:` is set; else the class of the heading under the cursor
    Part {
        part: Part,
        in_book: bool,
    },
    Captions {
        floats: Floats,
        at: CaptionAt,
    },
}

/// Do `op` to `text` with the selection `sel`. `None`: nothing to do.
pub fn apply(op: &Op, text: &str, sel: Range<usize>) -> Option<Out> {
    let sel = clamp(text, sel);
    match op {
        Op::Cite { key } => cite(text, sel, key),
        Op::Reference { kind, id, number_only } => Some(reference(text, sel, *kind, id, *number_only)),
        Op::Label { kind, id } => label(text, sel, *kind, id),
        Op::Marker(m) => (!has_marker(text, *m)).then(|| block_after(text, sel.end, &format!("{}\n", m.line()), None)),
        Op::Block(b) => Some(block(text, sel, *b)),
        Op::Part { part, in_book: true } => Some(book_part(text, sel, *part)),
        Op::Part { part, in_book: false } => heading_part(text, sel, *part),
        Op::Captions { floats, at } => Some(captions(text, sel, *floats, *at)),
    }
}

fn clamp(text: &str, sel: Range<usize>) -> Range<usize> {
    let fix = |mut i: usize| {
        i = i.min(text.len());
        while !text.is_char_boundary(i) {
            i -= 1;
        }
        i
    };
    let (a, b) = (fix(sel.start), fix(sel.end));
    a.min(b)..a.max(b)
}

/// `text` with `ins` put at `at`, and the cursor after it.
fn put(text: &str, at: usize, ins: &str) -> Out {
    let mut out = String::with_capacity(text.len() + ins.len());
    out.push_str(&text[..at]);
    out.push_str(ins);
    out.push_str(&text[at..]);
    (out, at + ins.len()..at + ins.len())
}

/// A selection that reads like the place in a source: `p. 12`, `pp. 12-14`, `ch. 3`, `§ 4`, `fig. 2`.
pub fn looks_like_locator(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() || t.len() > 40 || t.contains('\n') {
        return false;
    }
    let Some(digit) = t.find(|c: char| c.is_ascii_digit()) else { return false };
    let word = t[..digit].trim().trim_end_matches('.').to_lowercase();
    let known = ["p", "pp", "s", "ch", "chap", "sec", "§", "§§", "fig", "tab", "tbl", "eq", "vol", "no", "nr", "seite", "kap"];
    known.contains(&word.as_str()) && t[digit..].chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '–' | ',' | '.' | ' ' | 'f'))
}

/// `[@key]` at the cursor; a selection that reads like a locator is written after the key (`[@key, p. 12]`) and replaced;
/// inside a bracketed group `; @key` is added at its end.
fn cite(text: &str, sel: Range<usize>, key: &str) -> Option<Out> {
    let group = citations::scan(text, Some(&|_: &str| true)).into_iter().find_map(|t| match t {
        Token::Group(g) if g.bracketed && g.range.start < sel.end && sel.end < g.range.end => Some(g),
        _ => None,
    });
    if let Some(g) = group {
        return Some(put(text, g.range.end - 1, &format!("; @{key}")));
    }
    if looks_like_locator(&text[sel.clone()]) {
        let loc = text[sel.clone()].trim();
        let written = format!("[@{key}, {loc}]");
        let mut out = String::with_capacity(text.len() + written.len());
        out.push_str(&text[..sel.start]);
        out.push_str(&written);
        out.push_str(&text[sel.end..]);
        let end = sel.start + written.len();
        return Some((out, end..end));
    }
    Some(put(text, sel.end, &format!("[@{key}]")))
}

/// Whether an `@` after this character would start nothing (`ada@host.org`, EDIT-122).
fn blocks_at(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '-' | '+' | '/')
}

/// `@fig:x` at the cursor, or `[-@fig:x]` for the number only; a space is added where the neighbouring text would run into it.
fn reference(text: &str, sel: Range<usize>, kind: Kind, id: &str, number_only: bool) -> Out {
    let written = if number_only { format!("[-@{}:{id}]", kind.prefix()) } else { format!("@{}:{id}", kind.prefix()) };
    let before = text[..sel.end].chars().next_back().is_some_and(blocks_at);
    let after = text[sel.end..].chars().next().is_some_and(|c| c.is_alphanumeric());
    put(text, sel.end, &format!("{}{written}{}", if before { " " } else { "" }, if after && !number_only { " " } else { "" }))
}

// ---------------------------------------------------------------- labels

/// What the cursor is on that a label can be given to (ADR-0039 §2), and what is said about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub kind: Kind,
    /// the id to suggest: the caption or the heading as a slug, without the kind
    pub suggestion: String,
    /// the thing has a label already
    pub labelled: bool,
    place: Place,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Place {
    /// the label goes at this byte, after `lead`
    Append { at: usize, lead: &'static str },
    /// a table with no caption line: a line `: Caption {#tbl:id}` goes after this byte
    CaptionLine { at: usize },
}

/// The id of a label made of a text: lower case, the other characters of a word as `-`.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(40).collect()
}

/// Why `id` cannot be the id of a label of this kind, or `None`; `used` says whether the document has it.
pub fn check_id(id: &str, used: &dyn Fn(&str) -> bool, kind: Kind) -> Option<String> {
    if id.is_empty() {
        return Some("The id is empty.".into());
    }
    if !id.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':')) {
        return Some("An id has letters, digits, _ - . and : only.".into());
    }
    used(id).then(|| format!("The label {{#{}:{id}}} is already used.", kind.prefix()))
}

/// `base`, or `base-2`, `base-3` … when the document has it already.
pub fn unique_id(base: &str, used: &dyn Fn(&str) -> bool) -> String {
    let base = if base.is_empty() { "label".to_string() } else { base.to_string() };
    if !used(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|c| !used(c)).unwrap_or(base)
}

fn has_label(s: &str) -> bool {
    s.match_indices("{#").any(|(i, _)| citations::parse_label(&s[i..]).is_some())
}

/// What the cursor is on, if a label can be given to it: an embed on a line of its own, a table, a `$$` display or a `math` block, a heading.
pub fn site(text: &str, sel: Range<usize>) -> Option<Site> {
    let sel = clamp(text, sel);
    let lines = lines_with_offsets(text);
    let li = text[..sel.start].matches('\n').count();
    let (off, line) = *lines.get(li)?;
    let front = front_matter_lines(text);
    if li < front {
        return None;
    }
    let code = fenced_code_lines(text);
    let line_end = off + line.len();
    // a formula that takes the cursor's place
    if let Some(m) = find_math(text).into_iter().find(|m| m.display && (m.lines.contains(&li) || m.range.contains(&sel.start))) {
        let first_end = lines.get(m.lines.start).map_or(m.range.end, |(o, l)| o + l.len());
        return Some(if text[m.range.clone()].starts_with("```") {
            Site { kind: Kind::Equation, suggestion: String::new(), labelled: has_label(&text[m.range.start..first_end]), place: Place::Append { at: first_end, lead: " " } }
        } else {
            let end_of_line = lines.get(m.lines.end.saturating_sub(1)).map_or(m.range.end, |(o, l)| o + l.len());
            Site { kind: Kind::Equation, suggestion: String::new(), labelled: has_label(&text[m.range.end..end_of_line.max(m.range.end)]), place: Place::Append { at: m.range.end, lead: " " } }
        });
    }
    if code.get(li).copied().unwrap_or(false) {
        return None;
    }
    if let Some(b) = crate::table::find_tables(text).into_iter().find(|b| b.lines.contains(&li)) {
        let last = lines.get(b.lines.end.saturating_sub(1)).map_or(line_end, |(o, l)| o + l.len());
        let caption = lines.get(b.lines.end).filter(|(_, l)| l.trim_start().starts_with(':') && !l.trim_start().starts_with("::"));
        let text_of = caption.map(|(_, l)| markdown::labels::without_labels(l.trim_start().trim_start_matches(':'))).unwrap_or_default();
        return Some(match caption {
            Some((o, l)) => Site { kind: Kind::Table, suggestion: slug(&text_of), labelled: has_label(l), place: Place::Append { at: o + l.trim_end().len(), lead: " " } },
            None => Site { kind: Kind::Table, suggestion: String::new(), labelled: false, place: Place::CaptionLine { at: last } },
        });
    }
    let t = line.trim_start();
    if let Some(inner) = t.strip_prefix("![[") {
        if let Some(j) = inner.find("]]") {
            let rest = &inner[j + 2..];
            if rest.is_empty() || rest.starts_with("{#") {
                let (target, alias) = markdown::wiki_split(&inner[..j]);
                let alias = alias.unwrap_or("");
                let stem = target.rsplit('/').next().unwrap_or(target);
                let stem = stem.rsplit_once('.').map_or(stem, |(s, _)| s);
                let at = off + (line.len() - t.len()) + 3 + j + 2;
                return Some(Site { kind: Kind::Figure, suggestion: slug(if alias.trim().is_empty() { stem } else { alias }), labelled: has_label(rest), place: Place::Append { at, lead: "" } });
            }
        }
    }
    if let Some(level) = markdown::heading_level(line) {
        let title = markdown::labels::without_labels(line[level..].trim());
        let title = title.split(" {.").next().unwrap_or(&title).to_string();
        return Some(Site { kind: Kind::Section, suggestion: slug(&title), labelled: has_label(line), place: Place::Append { at: off + line.trim_end().len(), lead: " " } });
    }
    None
}

/// `{#kind:id}` for the thing under the cursor; a table without a caption line gets `: Caption {#tbl:id}` below it, with "Caption" selected.
fn label(text: &str, sel: Range<usize>, kind: Kind, id: &str) -> Option<Out> {
    let site = site(text, sel).filter(|s| s.kind == kind && !s.labelled)?;
    let tag = format!("{{#{}:{id}}}", kind.prefix());
    Some(match site.place {
        Place::Append { at, lead } => put(text, at, &format!("{lead}{tag}")),
        Place::CaptionLine { at } => {
            let ins = format!("\n: Caption {tag}");
            let (out, _) = put(text, at, &ins);
            (out, at + 3..at + 3 + "Caption".len())
        }
    })
}

// ---------------------------------------------------------------- blocks and markers

/// A fenced block of the kind after the cursor's line, with the example line selected; where the note has one already the selection goes to its first line.
fn block(text: &str, sel: Range<usize>, b: Block) -> Out {
    let open = format!("```{}", b.fence());
    let lines = lines_with_offsets(text);
    if let Some(i) = lines.iter().position(|(_, l)| l.trim_end() == open) {
        let (o, l) = lines.get(i + 1).copied().unwrap_or((text.len(), ""));
        let l = if l.trim_start().starts_with("```") { "" } else { l };
        return (text.to_string(), o..o + l.len());
    }
    let ins = format!("{open}\n{}\n```\n", b.example());
    block_after(text, sel.end, &ins, Some(open.len() + 1..open.len() + 1 + b.example().len()))
}

// ---------------------------------------------------------------- parts and captions

/// Move the selection along with a change of the front matter, which stands before everything it holds.
fn shifted(old: &str, new: String, sel: Range<usize>) -> Out {
    let delta = new.len() as isize - old.len() as isize;
    let fm_end = old.split_inclusive('\n').take(front_matter_lines(old)).map(str::len).sum::<usize>();
    let at = |i: usize| if i >= fm_end { (i as isize + delta).max(0) as usize } else { i.min(new.len()) };
    let r = at(sel.start)..at(sel.end);
    (new, r)
}

fn book_part(text: &str, sel: Range<usize>, part: Part) -> Out {
    let new = match part.word() {
        Some(w) => note_props::set_property(text, "thesis-part", w),
        None => note_props::remove_property(text, "thesis-part"),
    };
    shifted(text, new, sel)
}

/// The class of the heading under the cursor (`{.abstract}`), instead of the property: another one is replaced, Chapter takes it off.
fn heading_part(text: &str, sel: Range<usize>, part: Part) -> Option<Out> {
    let lines = lines_with_offsets(text);
    let li = text[..sel.start].matches('\n').count();
    let (off, line) = *lines.get(li)?;
    let code = fenced_code_lines(text);
    if li < front_matter_lines(text) || code.get(li).copied().unwrap_or(false) || markdown::heading_level(line).is_none() {
        return None;
    }
    // the classes already on the line come out, wherever they stand
    let mut kept = String::new();
    let mut rest = line;
    while let Some(i) = rest.find("{.") {
        kept.push_str(&rest[..i]);
        match rest[i..].find('}') {
            Some(j) if ["abstract", "declaration", "preface", "appendix"].contains(&&rest[i + 2..i + j]) => rest = &rest[i + j + 1..],
            _ => {
                kept.push_str("{.");
                rest = &rest[i + 2..];
            }
        }
    }
    kept.push_str(rest);
    let kept = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    // a label stays last: `# Title {.abstract} {#sec:x}`
    let new_line = match (part.word(), kept.find("{#")) {
        (None, _) => kept,
        (Some(w), Some(i)) => format!("{} {{.{w}}} {}", kept[..i].trim_end(), &kept[i..]),
        (Some(w), None) => format!("{kept} {{.{w}}}"),
    };
    let mut out = String::with_capacity(text.len() + 16);
    out.push_str(&text[..off]);
    out.push_str(&new_line);
    out.push_str(&text[off + line.len()..]);
    let delta = new_line.len() as isize - line.len() as isize;
    let at = |i: usize| if i >= off + line.len() { (i as isize + delta).max(0) as usize } else { i.min(off + new_line.len()) };
    Some((out, at(sel.start)..at(sel.end)))
}

fn captions(text: &str, sel: Range<usize>, floats: Floats, at: CaptionAt) -> Out {
    let new = match at {
        CaptionAt::Above => note_props::set_property(text, floats.key(), "above"),
        CaptionAt::Below => note_props::set_property(text, floats.key(), "below"),
        CaptionAt::Default => note_props::remove_property(text, floats.key()),
    };
    shifted(text, new, sel)
}

/// The caption position a note has set, for the check mark of the Captions menu.
pub fn caption_at(text: &str, floats: Floats) -> CaptionAt {
    match markdown::front_matter_values(text).into_iter().find(|(k, _)| k == floats.key()).and_then(|(_, v)| v.first().map(|s| s.trim().to_lowercase())).as_deref() {
        Some("above" | "top") => CaptionAt::Above,
        Some("below" | "bottom") => CaptionAt::Below,
        _ => CaptionAt::Default,
    }
}

/// Whether the Part menu has anything to act on: the property of a note of a book, or a heading under the cursor.
pub fn part_applies(text: &str, sel: Range<usize>, in_book: bool) -> bool {
    in_book || heading_part(text, clamp(text, sel), Part::Chapter).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, marker: &str) -> Range<usize> {
        let i = text.find(marker).expect("marker in the text");
        i..i
    }

    // spec: EDIT-131
    #[test]
    fn edit_131_a_citation_is_written_at_the_cursor_or_added_to_the_group_the_cursor_is_in() {
        let (out, sel) = apply(&Op::Cite { key: "knuth1984".into() }, "See .", 4..4).unwrap();
        assert_eq!(out, "See [@knuth1984].");
        assert_eq!(sel, 16..16, "the cursor goes after it");
        let text = "As [@a, p. 3] says.";
        let (out, _) = apply(&Op::Cite { key: "b".into() }, text, at(text, "p. 3")).unwrap();
        assert_eq!(out, "As [@a, p. 3; @b] says.", "added inside the group");
        let text = "As [@a] says.";
        let (out, _) = apply(&Op::Cite { key: "b".into() }, text, text.len()..text.len()).unwrap();
        assert_eq!(out, "As [@a] says.[@b]", "the cursor behind the group starts a new one");
    }

    // spec: EDIT-131
    #[test]
    fn edit_131_a_selection_that_reads_like_a_locator_is_written_after_the_key() {
        let text = "See p. 12 here.";
        let (out, sel) = apply(&Op::Cite { key: "k".into() }, text, 4..9).unwrap();
        assert_eq!(out, "See [@k, p. 12] here.");
        assert_eq!(sel, 15..15);
        let (out, _) = apply(&Op::Cite { key: "k".into() }, text, 10..14).unwrap();
        assert_eq!(out, "See p. 12 here[@k].", "a selection that is no locator stays, the citation goes after it");
        for yes in ["p. 12", "pp. 12-14", "ch. 3", "§ 4", "S. 5", "fig. 2", "p.12f"] {
            assert!(looks_like_locator(yes), "{yes}");
        }
        for no in ["", "12", "hello", "page", "p. x", "p. 12\nmore"] {
            assert!(!looks_like_locator(no), "{no}");
        }
    }

    // spec: EDIT-131
    #[test]
    fn edit_131_a_reference_is_written_bare_or_as_the_number_only_with_a_space_where_it_would_run_into_a_word() {
        let r = |text: &str, sel: usize, number_only| apply(&Op::Reference { kind: Kind::Figure, id: "x".into(), number_only }, text, sel..sel).unwrap().0;
        assert_eq!(r("See ", 4, false), "See @fig:x");
        assert_eq!(r("See ", 4, true), "See [-@fig:x]");
        assert_eq!(r("ada", 3, false), "ada @fig:x", "an @ after a letter starts nothing");
        assert_eq!(r("a b", 2, false), "a @fig:x b");
        assert_eq!(r("a b", 2, false).matches("@fig:x").count(), 1);
    }

    // spec: EDIT-131
    #[test]
    fn edit_131_a_label_goes_where_adr_0039_puts_it() {
        let lab = |text: &str, sel: usize, kind: Kind, id: &str| apply(&Op::Label { kind, id: id.into() }, text, sel..sel).map(|o| o.0);
        assert_eq!(lab("![[plot.png|Results]]\n", 3, Kind::Figure, "results").unwrap(), "![[plot.png|Results]]{#fig:results}\n", "directly after the embed");
        assert_eq!(lab("# Method\n", 2, Kind::Section, "method").unwrap(), "# Method {#sec:method}\n");
        assert_eq!(lab("| a |\n|---|\n| 1 |\n\nafter\n", 2, Kind::Table, "t").unwrap(), "| a |\n|---|\n| 1 |\n: Caption {#tbl:t}\n\nafter\n");
        assert_eq!(lab("| a |\n|---|\n| 1 |\n: Runs\n", 2, Kind::Table, "t").unwrap(), "| a |\n|---|\n| 1 |\n: Runs {#tbl:t}\n", "an existing caption line takes it");
        assert_eq!(lab("$$ E = mc^2 $$\n", 4, Kind::Equation, "e").unwrap(), "$$ E = mc^2 $$ {#eq:e}\n");
        assert_eq!(lab("$$\nE = mc^2\n$$\n", 5, Kind::Equation, "e").unwrap(), "$$\nE = mc^2\n$$ {#eq:e}\n", "after the closing $$");
        assert_eq!(lab("```math\nE = mc^2\n```\n", 3, Kind::Equation, "e").unwrap(), "```math {#eq:e}\nE = mc^2\n```\n", "in the info string");
        let (out, sel) = apply(&Op::Label { kind: Kind::Table, id: "t".into() }, "| a |\n|---|\n| 1 |", 2..2).unwrap();
        assert_eq!(&out[sel], "Caption", "the placeholder is selected to be typed over");
        assert!(lab("Just text\n", 3, Kind::Figure, "x").is_none(), "nothing to label");
        assert!(lab("# Method {#sec:m}\n", 2, Kind::Section, "again").is_none(), "no second label");
    }

    // spec: EDIT-131
    #[test]
    fn edit_131_the_site_says_what_is_labelled_and_suggests_an_id() {
        let s = |text: &str, at: usize| site(text, at..at);
        assert_eq!(s("![[img/plot one.png|Results of run 2]]\n", 3).map(|s| (s.kind, s.suggestion)), Some((Kind::Figure, "results-of-run-2".into())));
        assert_eq!(s("![[img/plot.png]]\n", 3).map(|s| s.suggestion), Some("plot".into()), "the file name when there is no alias");
        assert_eq!(s("## Related Work {#sec:rw}\n", 3).map(|s| (s.suggestion, s.labelled)), Some(("related-work".into(), true)));
        assert_eq!(s("| a |\n|---|\n| 1 |\n: The runs\n", 8).map(|s| s.suggestion), Some("the-runs".into()));
        assert!(s("```\n# not a heading\n```\n", 8).is_none(), "fenced code holds no label");
        assert!(s("---\ntitle: x\n---\n", 4).is_none());
        assert_eq!(slug("  Über  die Größe! "), "über-die-größe");
        let used = |id: &str| id == "a" || id == "a-2";
        assert_eq!(unique_id("a", &used), "a-3");
        assert_eq!(unique_id("", &used), "label");
        assert!(check_id("a", &used, Kind::Figure).unwrap().contains("{#fig:a}"));
        assert!(check_id("a b", &used, Kind::Figure).is_some());
        assert!(check_id("", &used, Kind::Figure).is_some());
        assert!(check_id("fresh", &used, Kind::Figure).is_none());
    }

    // spec: EDIT-132
    #[test]
    fn edit_132_a_marker_is_a_line_of_its_own_after_the_cursors_line_once() {
        let text = "Intro text\nmore\n";
        let (out, _) = apply(&Op::Marker(Marker::Bibliography), text, 2..2).unwrap();
        assert_eq!(out, "Intro text\n\n<!-- shale: bibliography -->\nmore\n");
        assert!(has_marker(&out, Marker::Bibliography) && !has_marker(&out, Marker::ListOfFigures));
        assert!(apply(&Op::Marker(Marker::Bibliography), &out, 2..2).is_none(), "a second use does nothing");
        for m in Marker::ALL {
            let (o, _) = apply(&Op::Marker(m), "x\n", 0..0).unwrap();
            assert!(has_marker(&o, m), "{m:?}");
        }
        assert_eq!(Marker::ListOfAbbreviations.line(), "<!-- shale: list-of-abbreviations -->");
    }

    // spec: EDIT-132
    #[test]
    fn edit_132_the_blocks_have_one_example_line_selected_and_an_existing_block_is_jumped_to() {
        let (out, sel) = apply(&Op::Block(Block::Abbreviations), "Text\n", 1..1).unwrap();
        assert_eq!(out, "Text\n\n```abbreviations\nkey: short | long\n```\n");
        assert_eq!(&out[sel], "key: short | long");
        let (out, sel) = apply(&Op::Block(Block::Glossary), "Text\n", 1..1).unwrap();
        assert_eq!(&out[sel], "key: name | description");
        let text = "A\n\n```abbreviations\ncpu: CPU | Central Processing Unit\n```\n\nB\n";
        let (again, sel) = apply(&Op::Block(Block::Abbreviations), text, text.len()..text.len()).unwrap();
        assert_eq!(again, text, "the text does not change");
        assert_eq!(&again[sel], "cpu: CPU | Central Processing Unit", "the cursor goes to the block");
    }

    // spec: EDIT-132
    #[test]
    fn edit_132_a_part_sets_the_property_of_a_note_of_a_book_and_chapter_takes_it_off() {
        let text = "---\ntitle: T\n---\n\nBody\n";
        let at = text.find("Body").unwrap();
        let (out, sel) = apply(&Op::Part { part: Part::Abstract, in_book: true }, text, at..at).unwrap();
        assert_eq!(out, "---\ntitle: T\nthesis-part: abstract\n---\n\nBody\n");
        assert_eq!(&out[sel.start..sel.start + 4], "Body", "the cursor stays with its text");
        let (out, _) = apply(&Op::Part { part: Part::Appendix, in_book: true }, &out, 0..0).unwrap();
        assert!(out.contains("thesis-part: appendix") && !out.contains("abstract"), "replaced, not doubled");
        let (out, _) = apply(&Op::Part { part: Part::Chapter, in_book: true }, &out, 0..0).unwrap();
        assert_eq!(out, text, "taken off again");
        let (out, _) = apply(&Op::Part { part: Part::Preface, in_book: true }, "Just text\n", 0..0).unwrap();
        assert_eq!(out, "---\nthesis-part: preface\n---\nJust text\n", "a note with no front matter gets one");
    }

    // spec: EDIT-132
    #[test]
    fn edit_132_in_a_single_note_a_part_is_the_class_of_the_heading_under_the_cursor() {
        let text = "# Abstract\n\nText\n";
        let (out, _) = apply(&Op::Part { part: Part::Abstract, in_book: false }, text, 2..2).unwrap();
        assert_eq!(out, "# Abstract {.abstract}\n\nText\n");
        let (out, _) = apply(&Op::Part { part: Part::Declaration, in_book: false }, &out, 2..2).unwrap();
        assert_eq!(out, "# Abstract {.declaration}\n\nText\n", "another class replaces it");
        let (out, _) = apply(&Op::Part { part: Part::Chapter, in_book: false }, &out, 2..2).unwrap();
        assert_eq!(out, text);
        let (out, _) = apply(&Op::Part { part: Part::Appendix, in_book: false }, "# Extra {#sec:x}\n", 2..2).unwrap();
        assert_eq!(out, "# Extra {.appendix} {#sec:x}\n", "a label stays last");
        assert!(apply(&Op::Part { part: Part::Abstract, in_book: false }, "plain\n", 1..1).is_none(), "not on a heading");
        assert!(part_applies("# H\n", 1..1, false) && !part_applies("plain\n", 1..1, false) && part_applies("plain\n", 1..1, true));
    }

    // spec: EDIT-132
    #[test]
    fn edit_132_the_captions_menu_sets_the_position_in_the_front_matter_and_default_takes_the_key_out() {
        let text = "---\ntitle: T\n---\nBody\n";
        let (out, _) = apply(&Op::Captions { floats: Floats::Tables, at: CaptionAt::Below }, text, 0..0).unwrap();
        assert!(out.contains("table-caption: below"));
        assert_eq!(caption_at(&out, Floats::Tables), CaptionAt::Below);
        assert_eq!(caption_at(&out, Floats::Figures), CaptionAt::Default);
        let (out, _) = apply(&Op::Captions { floats: Floats::Tables, at: CaptionAt::Above }, &out, 0..0).unwrap();
        assert_eq!(out.matches("table-caption").count(), 1, "the line is replaced");
        assert_eq!(caption_at(&out, Floats::Tables), CaptionAt::Above);
        let (out, _) = apply(&Op::Captions { floats: Floats::Figures, at: CaptionAt::Above }, &out, 0..0).unwrap();
        assert!(out.contains("figure-caption: above"));
        let (out, _) = apply(&Op::Captions { floats: Floats::Tables, at: CaptionAt::Default }, &out, 0..0).unwrap();
        assert!(!out.contains("table-caption") && out.contains("figure-caption"));
    }
}
