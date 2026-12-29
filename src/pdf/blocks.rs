//! A note's body as blocks (TEX-008): headings, paragraphs, quotes, lists, fenced code, tables,
//! embeds on their own line and rules. Line by line, by the rules the native export and the
//! reading view use (`pdf::export::export_note`): a line of text is a line of the paragraph, a
//! heading needs a space after its hashes, `---` is a rule, an embed is alone on its line.

use crate::markdown;
use crate::pdf::export::list_marker;
use std::collections::HashMap;

/// What a list item is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Bullet,
    /// The number it is written with.
    Number(u64),
    /// A task and whether it is done.
    Task(bool),
    /// A line of an attendee list and whether the person is present (EDIT-469): no task.
    Present(bool),
}

/// One line of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListLine {
    /// How far the line is indented (a tab is four).
    pub indent: usize,
    pub item: Item,
    pub text: String,
}

/// One line of a quote and how deep it is quoted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuoteLine {
    pub depth: usize,
    pub text: String,
}

/// One line of a paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParaLine {
    /// The line without the blanks around it (a trailing backslash stays).
    pub text: String,
    /// The line ends with two blanks or more and a line follows it: a hard line break (the Markdown
    /// way, `\` at the end is the other and stays in `text`).
    pub hard: bool,
}

impl From<&str> for ParaLine {
    fn from(text: &str) -> Self {
        ParaLine { text: text.to_string(), hard: false }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    /// A heading: its level as written (1 to 6), its text, and the line it is on.
    Heading {
        level: usize,
        text: String,
        line: usize,
    },
    /// The lines of a paragraph.
    Para(Vec<ParaLine>),
    Quote(Vec<QuoteLine>),
    List(Vec<ListLine>),
    /// A fenced block: the language word and the lines.
    Code {
        lang: String,
        lines: Vec<String>,
    },
    Table(crate::table::Block),
    /// A formula on lines of its own that Shale can typeset: its TeX (TEX-029). One it cannot
    /// typeset is a [`Block::Code`] of its lines.
    Math(String),
    /// A formula of that kind with the label `{#eq:id}` (TEX-046): its TeX and the id.
    Equation {
        tex: String,
        id: String,
    },
    /// An embed alone on its line.
    Embed(markdown::LinkSpan),
    /// An embed alone on its line with the label `{#fig:id}` after it (TEX-045): a numbered figure.
    Figure {
        link: markdown::LinkSpan,
        id: String,
    },
    /// A pipe table with the caption line `: Caption {#tbl:id}` below it (TEX-045): a numbered table.
    CaptionedTable {
        table: crate::table::Block,
        caption: String,
        id: String,
    },
    /// A marker line `<!-- shale: bibliography -->`, `list-of-figures`, `list-of-tables`, `list-of-abbreviations` or `list-of-glossary` (TEX-047, TEX-050).
    Marker(Marker),
    Rule,
    /// The place a link to a block goes to, by the name of its anchor (LINK-009, #756).
    Anchor(String),
    /// A page-break marker line (TEX-037).
    PageBreak,
    /// The opening and the closing line of an alignment wrapper (TEX-039): what is between them
    /// is the blocks in between.
    AlignStart(markdown::Align),
    AlignEnd(markdown::Align),
    /// The head of a callout (TEX-068): the type it is drawn as and its title (the one written, else the name of the type in the
    /// language of the note). The blocks of its body follow, up to its [`Block::CalloutEnd`].
    CalloutStart {
        kind: crate::callout::Kind,
        title: String,
    },
    CalloutEnd(crate::callout::Kind),
}

/// What a marker line `<!-- shale: … -->` asks for (ADR-0039 §5, §8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marker {
    Bibliography,
    ListOfFigures,
    ListOfTables,
    ListOfAbbreviations,
    ListOfGlossary,
}

impl Marker {
    /// The marker a trimmed line is: `<!-- shale: bibliography -->`, `list-of-figures`, `list-of-tables`,
    /// `list-of-abbreviations`, `list-of-glossary`.
    pub fn of_line(trimmed: &str) -> Option<Marker> {
        let inner = trimmed.strip_prefix("<!--")?.strip_suffix("-->")?;
        match inner.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["shale:", "bibliography"] => Some(Marker::Bibliography),
            ["shale:", "list-of-figures"] => Some(Marker::ListOfFigures),
            ["shale:", "list-of-tables"] => Some(Marker::ListOfTables),
            ["shale:", "list-of-abbreviations"] => Some(Marker::ListOfAbbreviations),
            ["shale:", "list-of-glossary"] => Some(Marker::ListOfGlossary),
            _ => None,
        }
    }
}

/// How far a line is indented, a tab counting four.
fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// The lines of the note below its front matter as blocks. `plain_tables` is the built-in
/// export's switch and not used here: tables are always tables.
#[cfg(any(test, feature = "bench"))]
pub fn parse(text: &str) -> Vec<Block> {
    parse_anchored(text, &HashMap::new())
}

/// The labels of the equations of a note with their ranges (`{#eq:x}`, EDIT-122).
fn equation_labels(text: &str) -> Vec<(std::ops::Range<usize>, String)> {
    if !text.contains("{#eq:") {
        return Vec::new();
    }
    markdown::citations::scan(text, None).into_iter().filter_map(|t| if let markdown::citations::Token::Label(l) = t { (l.kind == markdown::citations::Kind::Equation).then_some((l.range, l.id)) } else { None }).collect()
}

/// A line of a quote: `> a`, `>> b`, `> > b`; the depth is the number of marks in front of the text.
fn quote_line(trimmed: &str) -> QuoteLine {
    let mut rest = trimmed;
    let mut depth = 0;
    while let Some(r) = rest.strip_prefix('>') {
        depth += 1;
        rest = r.trim_start();
    }
    QuoteLine { depth, text: rest.to_string() }
}

/// [`parse`], with an anchor in front of the block that starts on each line of `anchors` (a block
/// that has an ID, LINK-009): a list item has it in front of its list.
pub fn parse_anchored(text: &str, anchors: &HashMap<usize, String>) -> Vec<Block> {
    // the callouts (TEX-068): their bodies are read as the blocks they hold, with the quote marks taken off (the lines stay where they were)
    let callouts = crate::callout::model::find(text);
    let unquoted = crate::callout::export::unquoted(text, &callouts);
    let (in_box, source) = (crate::callout::attendees::box_lines(text, &callouts), text);
    let text = unquoted.as_str();
    let lang = crate::thesis::Lang::property(text).unwrap_or_default();
    let mut open_callouts: Vec<(usize, crate::callout::Kind)> = Vec::new();
    let lines = markdown::lines_with_offsets(text);
    let fenced = markdown::fenced_code_lines(text);
    let tables = crate::table::find_tables(text);
    let maths = markdown::find_math(text);
    let notes = markdown::find_footnotes(text);
    let page_breaks = markdown::page_break_lines(text);
    let wrappers = markdown::align_blocks(text);
    // the blocks that define abbreviations and terms are no text: the lists print them (TEX-050)
    let defining: Vec<usize> = crate::thesis::glossary::blocks(text).iter().map(|b| b.lines.start).collect();
    // the labels of equations (`{#eq:x}` after a display formula, EDIT-122)
    let equation_labels = equation_labels(text);
    let mut out: Vec<Block> = Vec::new();
    let mut i = markdown::front_matter_lines(text);
    // lines of a paragraph, of a list and of a quote that are not yet closed
    let mut para: Vec<ParaLine> = Vec::new();
    let mut list: Vec<ListLine> = Vec::new();
    let mut quote: Vec<QuoteLine> = Vec::new();
    // the anchors of items in the middle of a list, written in front of it
    let mut late: Vec<String> = Vec::new();
    macro_rules! close {
        () => {
            if !para.is_empty() {
                // no line follows the last one: it breaks nothing
                if let Some(last) = para.last_mut() {
                    last.hard = false;
                }
                out.push(Block::Para(std::mem::take(&mut para)));
            }
            if !list.is_empty() {
                out.extend(late.drain(..).map(Block::Anchor));
                out.push(Block::List(std::mem::take(&mut list)));
            }
            if !quote.is_empty() {
                out.push(Block::Quote(std::mem::take(&mut quote)));
            }
        };
    }
    while i < lines.len() {
        // a callout ends where its quote ends, and one starts at its head line (TEX-068)
        while open_callouts.last().is_some_and(|(end, _)| i >= *end) {
            close!();
            let Some((_, kind)) = open_callouts.pop() else { break };
            out.push(Block::CalloutEnd(kind));
        }
        if let Some(c) = callouts.iter().find(|c| c.lines.start == i) {
            close!();
            out.push(Block::CalloutStart { kind: c.drawn_kind(), title: crate::callout::attendees::export_title(source, c, lang) });
            open_callouts.push((c.lines.end, c.drawn_kind()));
            i += 1;
            continue;
        }
        // the lines of an alignment wrapper are blocks of their own (TEX-039)
        if let Some(b) = wrappers.iter().find(|b| b.is_edge(i)) {
            close!();
            out.push(if b.open == i { Block::AlignStart(b.align) } else { Block::AlignEnd(b.align) });
            i += 1;
            continue;
        }
        // a formula on lines of its own (a `$$` block, a `math` fence): math when Shale can typeset it, else its text as code
        if let Some(m) = maths.iter().find(|m| m.block && m.lines.start == i) {
            close!();
            let tex = text[m.tex.clone()].trim();
            // the label of the equation stands on the closing line (or the opening line of a fence)
            let (from, to) = (lines[m.lines.start].0, lines[m.lines.end - 1].0 + lines[m.lines.end - 1].1.len());
            let id = equation_labels.iter().find(|(r, _)| r.start >= from && r.end <= to).map(|(_, id)| id.clone());
            out.push(if crate::math::typeset(tex, 14.0, true).is_err() {
                Block::Code { lang: String::new(), lines: lines[m.lines.clone()].iter().map(|l| l.1.to_string()).collect() }
            } else if let Some(id) = id {
                Block::Equation { tex: tex.to_string(), id }
            } else {
                Block::Math(tex.to_string())
            });
            i = m.lines.end.max(i + 1);
            continue;
        }
        // a footnote definition is written where its reference is (TEX-029)
        if let Some(d) = notes.def_at(i) {
            close!();
            i = d.lines.end;
            continue;
        }
        if let Some(b) = tables.iter().find(|b| b.lines.start == i) {
            close!();
            i = b.lines.end;
            match lines.get(i).and_then(|l| table_caption(l.1)) {
                Some((caption, id)) => {
                    out.push(Block::CaptionedTable { table: b.clone(), caption, id });
                    i += 1;
                }
                None => out.push(Block::Table(b.clone())),
            }
            continue;
        }
        let line = lines[i].1;
        let trimmed = line.trim();
        if let Some(name) = anchors.get(&i) {
            if !list.is_empty() && list_marker(line).is_some() {
                late.push(name.clone());
            } else {
                close!();
                out.push(Block::Anchor(name.clone()));
            }
        }
        if page_breaks.contains(&i) {
            close!();
            out.push(Block::PageBreak);
            i += 1;
            continue;
        }
        if fenced.get(i).copied().unwrap_or(false) {
            close!();
            let lang = crate::syntax::fence_language(line);
            let mut code = Vec::new();
            let open = i;
            i += 1;
            let close = crate::markdown::fence_close_line(lines.len(), i - 1, |k| lines[k].1);
            while i < close {
                code.push(lines[i].1.to_string());
                i += 1;
            }
            i += 1;
            if !defining.contains(&open) {
                out.push(Block::Code { lang, lines: code });
            }
            continue;
        }
        let links = markdown::find_links(line);
        if links.len() == 1 && links[0].embed && trimmed.len() == links[0].range.len() {
            close!();
            out.push(Block::Embed(links[0].clone()));
        } else if let Some(id) = links.first().filter(|l| links.len() == 1 && l.embed).and_then(|l| figure_label(line, l)) {
            close!();
            out.push(Block::Figure { link: links[0].clone(), id });
        } else if let Some(marker) = Marker::of_line(trimmed) {
            close!();
            out.push(Block::Marker(marker));
        } else if trimmed.is_empty() {
            close!();
        } else if trimmed == "---" || trimmed == "***" || trimmed == "___" {
            close!();
            out.push(Block::Rule);
        } else if let Some(level) = markdown::heading_level(line) {
            close!();
            out.push(Block::Heading { level, text: line[level..].trim().to_string(), line: i });
        } else if let Some(item) = list_line(line, in_box.get(&i).copied()) {
            if list.is_empty() {
                close!();
            }
            list.push(item);
        } else if trimmed.starts_with('>') {
            if quote.is_empty() {
                close!();
            }
            quote.push(quote_line(trimmed));
        } else {
            if para.is_empty() {
                close!();
            }
            para.push(ParaLine { text: trimmed.to_string(), hard: line.ends_with("  ") });
        }
        i += 1;
    }
    close!();
    out.extend(open_callouts.iter().rev().map(|(_, kind)| Block::CalloutEnd(*kind)));
    out
}

/// The list line that `line` is, if it is one. `in_box`: what an attendee list says of the line (`box_lines`): there a tick box
/// says who is present and is never a task, and any other line is no task either.
fn list_line(line: &str, in_box: Option<Option<bool>>) -> Option<ListLine> {
    let task = markdown::parse_task_line(line).filter(|_| in_box != Some(None));
    let (item, rest) = match task {
        Some((_, done, rest, _)) => (if in_box.is_some() { Item::Present(done) } else { Item::Task(done) }, rest),
        None => {
            let (marker, rest) = list_marker(line)?;
            (marker.trim_end_matches('.').parse::<u64>().map_or(Item::Bullet, Item::Number), &line[rest..])
        }
    };
    Some(ListLine { indent: indent_of(line), item, text: rest.trim().to_string() })
}

/// The caption line below a table: `: The caption {#tbl:runs}` gives the caption and the id (ADR-0039 §2).
fn table_caption(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix(':')?;
    let at = rest.rfind("{#")?;
    let (kind, id, len) = markdown::citations::parse_label(&rest[at..])?;
    (kind == markdown::citations::Kind::Table && at + len == rest.len()).then(|| (rest[..at].trim().to_string(), id))
}

/// The label after an embed that stands first on its line: `![[a.png|Caption]]{#fig:x}`, with no or
/// one space between (ADR-0039 §2).
fn figure_label(line: &str, link: &markdown::LinkSpan) -> Option<String> {
    let lead = line.len() - line.trim_start().len();
    if link.range.start != lead {
        return None;
    }
    let rest = line[link.range.end..].trim_end();
    let rest = rest.strip_prefix(' ').unwrap_or(rest);
    let (kind, id, len) = markdown::citations::parse_label(rest)?;
    (kind == markdown::citations::Kind::Figure && len == rest.len()).then_some(id)
}

/// The footnotes a note defines: label → the text of the definition, its first line after the label
/// and the lines that go on with it joined by spaces (TEX-029). The first definition of a label counts.
pub fn footnote_texts(text: &str) -> std::collections::HashMap<String, String> {
    markdown::footnote_nest::raw_texts(text)
}

#[cfg(test)]
#[path = "blocks_tests.rs"]
mod tests;
