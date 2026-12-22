//! The right-click menu of the note editor (EDIT-321 to EDIT-326): what its entries do to the text. An entry is a pure
//! function of the text and the selection (bytes) that returns the new text and selection, as `format::apply` is; it is the
//! toolbar's command wherever there is one. Where a command puts a block after the cursor's line, the menu puts it at the
//! place that was clicked (EDIT-323). The popup itself is `popup.rs`.

pub(crate) mod popup;
pub(crate) mod preview;

use crate::format::{self, Cmd, Out};
use crate::lists;
use crate::markdown::{self, fenced_code_lines, front_matter_lines, heading_level, Align};
use crate::table::{self, Edit};
use crate::thesis_bar::edit::{self as thesis, Block, Marker, Op};
use std::ops::Range;
use unicode_segmentation::GraphemeCursor;

/// An entry of the menu that changes the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// a command of the formatting toolbar
    Cmd(Cmd),
    Marker(Marker),
    Block(Block),
    RowAbove,
    RowBelow,
    ColumnLeft,
    ColumnRight,
    AnotherItem,
    SubItem,
    QuoteLine,
    NestedCallout,
    HeadingSame,
    HeadingDeeper,
    Caption,
    MakeCarousel,
    AnotherSlide,
}

/// The toolbar's commands of the menu, in the order and groups it lists them (EDIT-322); headings, callouts and colours are
/// lists of their own.
pub const LINKS: [Cmd; 4] = [Cmd::WikiLink, Cmd::WebLink, Cmd::Embed, Cmd::Carousel];
pub const LISTS: [Cmd; 3] = [Cmd::Bullet, Cmd::Numbered, Cmd::Task];
pub const BLOCKS: [Cmd; 3] = [Cmd::Quote, Cmd::Table, Cmd::CodeBlock];
pub const BREAKS: [Cmd; 2] = [Cmd::Rule, Cmd::PageBreak];
pub const STYLES: [Cmd; 5] = [Cmd::Bold, Cmd::Italic, Cmd::Strike, Cmd::Highlight, Cmd::Code];
pub const ALIGNS: [Cmd; 4] = [Cmd::Align(Align::Left), Cmd::Align(Align::Center), Cmd::Align(Align::Right), Cmd::Clear];

/// The name of a command of those lists.
pub fn label(cmd: Cmd) -> String {
    use crate::i18n::tr;
    match cmd {
        Cmd::WikiLink => tr("menu-note-link"),
        Cmd::WebLink => tr("menu-web-link"),
        Cmd::Embed => tr("menu-file"),
        Cmd::Carousel => tr("menu-carousel"),
        Cmd::Bullet => tr("menu-bullet-list"),
        Cmd::Numbered => tr("menu-numbered-list"),
        Cmd::Task => tr("menu-task-list"),
        Cmd::Quote => tr("menu-quote"),
        Cmd::Table => tr("menu-table"),
        Cmd::CodeBlock => tr("menu-code-block"),
        Cmd::Rule => tr("menu-rule"),
        Cmd::PageBreak => tr("menu-page-break"),
        Cmd::Bold => tr("menu-bold"),
        Cmd::Italic => tr("menu-italic"),
        Cmd::Strike => tr("menu-strike"),
        Cmd::Highlight => tr("menu-highlight"),
        Cmd::Code => tr("menu-inline-code"),
        Cmd::Align(Align::Left) => tr("menu-align-left"),
        Cmd::Align(Align::Center) => tr("menu-align-center"),
        Cmd::Align(Align::Right) => tr("menu-align-right"),
        _ => tr("menu-clear"),
    }
}

/// Why an entry is off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    FrontMatter,
    CodeBlock,
    Formula,
    TableCell,
    Exists,
    /// the command finds nothing to do there
    Nothing,
}

/// What the place `at` is in.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Place {
    pub front: bool,
    pub code: bool,
    pub formula: bool,
    pub table: bool,
}

impl Place {
    pub fn of(text: &str, at: usize) -> Place {
        let line = text[..at].matches('\n').count();
        Place {
            front: line < front_matter_lines(text),
            code: fenced_code_lines(text).get(line).copied().unwrap_or(false),
            formula: markdown::find_math(text).iter().any(|m| m.range.start < at && at < m.range.end),
            table: table::find_tables(text).iter().any(|b| b.lines.contains(&line)),
        }
    }

    /// Why nothing at all can be put here.
    pub fn closed(self) -> Option<Why> {
        if self.front {
            Some(Why::FrontMatter)
        } else if self.code {
            Some(Why::CodeBlock)
        } else if self.formula {
            Some(Why::Formula)
        } else {
            None
        }
    }
}

/// The place of the character under the pointer: never inside a character of several code points, nor between `\r` and `\n`.
pub fn snap(text: &str, at: usize) -> usize {
    let mut at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    if cursor.is_boundary(text, 0) == Ok(true) {
        at
    } else {
        cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0)
    }
}

/// Behind the link or embed that `at` is inside of: what is inserted never cuts one apart.
pub fn outside_links(text: &str, at: usize) -> usize {
    markdown::find_links(text).into_iter().find(|l| l.range.start < at && at < l.range.end).map_or(at, |l| l.range.end)
}

/// Why `entry` is off at the selection `sel`.
pub fn off(entry: Entry, text: &str, sel: Range<usize>) -> Option<Why> {
    let (a, b) = (Place::of(text, sel.start), Place::of(text, sel.end));
    if let Some(why) = a.closed().or_else(|| b.closed()) {
        return Some(why);
    }
    let in_table = a.table || b.table;
    match entry {
        Entry::Cmd(cmd) if !crate::format_bar::enabled_in(cmd, in_table) => return Some(Why::TableCell),
        Entry::Marker(_) | Entry::Block(_) if in_table => return Some(Why::TableCell),
        Entry::Marker(m) if thesis::has_marker(text, m) => return Some(Why::Exists),
        _ => {}
    }
    apply_open(entry, text, sel).is_none().then_some(Why::Nothing)
}

/// What `entry` makes of `text` with the selection `sel`; `None` when it is off there.
pub fn apply(entry: Entry, text: &str, sel: Range<usize>) -> Option<Out> {
    if off(entry, text, sel.clone()).is_some() {
        return None;
    }
    apply_open(entry, text, sel)
}

/// [`apply`] without the rules of [`off`]. A note whose lines all end in `\r\n` is worked on with `\n` and gets its ends back,
/// so that the commands, which write `\n`, change nothing outside what they add.
fn apply_open(entry: Entry, text: &str, sel: Range<usize>) -> Option<Out> {
    let ends = text.matches("\r\n").count();
    if ends == 0 || ends != text.matches('\n').count() || ends != text.matches('\r').count() {
        return apply_lf(entry, text, sel);
    }
    let down = |i: usize| {
        // between `\r` and `\n` is the end of the line
        let i = if text[..i].ends_with('\r') { i - 1 } else { i };
        i - text[..i].matches("\r\n").count()
    };
    let lf = text.replace("\r\n", "\n");
    let (new, r) = apply_lf(entry, &lf, down(sel.start)..down(sel.end))?;
    let up = |i: usize| i + new[..i].matches('\n').count();
    let r = up(r.start)..up(r.end);
    Some((new.replace('\n', "\r\n"), r))
}

fn apply_lf(entry: Entry, text: &str, sel: Range<usize>) -> Option<Out> {
    let at = sel.start;
    let out = match entry {
        Entry::Cmd(cmd) => command(cmd, text, sel.clone())?,
        Entry::Marker(m) => block(text, outside_links(text, sel.end), |t, s| thesis::apply(&Op::Marker(m), t, s))?,
        Entry::Block(b) => {
            // a block that is there already is jumped to, as the thesis bar does
            let there = thesis::apply(&Op::Block(b), text, sel.clone())?;
            if there.0 == text {
                there
            } else {
                block(text, outside_links(text, sel.end), |t, s| thesis::apply(&Op::Block(b), t, s))?
            }
        }
        Entry::RowAbove | Entry::RowBelow | Entry::ColumnLeft | Entry::ColumnRight => table_change(entry, text, at)?,
        Entry::AnotherItem | Entry::SubItem => {
            let (_, end) = line(text, at);
            let (new, cursor) = lists::continue_list(text, end).filter(|(new, _)| new.len() > text.len())?;
            if entry == Entry::SubItem {
                lists::indent(&new, cursor..cursor, false)?
            } else {
                (new, cursor..cursor)
            }
        }
        Entry::QuoteLine | Entry::NestedCallout => {
            let (start, end) = line(text, at);
            let quote = quote_prefix(&text[start..end])?;
            let add = if entry == Entry::QuoteLine { format!("\n{quote} ") } else { format!("\n{quote}\n{quote} > [!{}] ", format::callout_word(crate::callout::Kind::Note)) };
            let cursor = end + add.len();
            (format!("{}{add}{}", &text[..end], &text[end..]), cursor..cursor)
        }
        Entry::HeadingSame | Entry::HeadingDeeper => {
            let (start, end) = line(text, at);
            let level = heading_level(&text[start..end])? + usize::from(entry == Entry::HeadingDeeper);
            if level > 6 {
                return None;
            }
            let head = format!("{} ", "#".repeat(level));
            placed(text, end..end, "\n\n", &head, head.len()..head.len())
        }
        Entry::Caption => {
            let picture = picture_at(text, at).filter(|p| !p.markdown_style)?;
            if crate::caption::text(&picture) != (markdown::LinkSpan { alias: None, ..picture.clone() }).display() {
                return None;
            }
            // `![[picture|]]`, in front of the width when the embed has one
            let written = &text[picture.range.clone()];
            let bar = picture.range.start + written.find('|').unwrap_or(written.len() - 2);
            let cursor = bar + 1;
            (format!("{}|{}", &text[..bar], &text[bar..]), cursor..cursor)
        }
        Entry::MakeCarousel => {
            let picture = picture_at(text, at)?;
            let (start, end) = line(text, at);
            if text[start..end].trim() != &text[picture.range.clone()] {
                return None;
            }
            let body = format!("> [!carousel]\n> {}", &text[picture.range]);
            let gap = gap_before(&text[..start]);
            placed(text, start..end, gap, &body, body.len()..body.len())
        }
        Entry::AnotherSlide => {
            let (_, end) = line(text, at);
            let (new, cursor) = crate::carousel::continue_slide(text, end).filter(|(new, _)| new.len() > text.len())?;
            (new, cursor..cursor)
        }
    };
    Some(out)
}

/// A toolbar command at the selection. A command that makes a block, given a cursor, makes it at the cursor.
fn command(cmd: Cmd, text: &str, sel: Range<usize>) -> Option<Out> {
    let insert = matches!(cmd, Cmd::WikiLink | Cmd::WebLink | Cmd::Embed);
    let is_block = matches!(cmd, Cmd::Table | Cmd::Rule | Cmd::PageBreak | Cmd::Carousel | Cmd::Callout(_) | Cmd::CodeBlock);
    if sel.is_empty() && is_block {
        return block(text, outside_links(text, sel.start), |t, s| format::apply(cmd, t, s));
    }
    let sel = if sel.is_empty() && insert { outside_links(text, sel.start)..outside_links(text, sel.start) } else { sel };
    format::apply(cmd, text, sel)
}

/// The line holding `at`, without its line break.
fn line(text: &str, at: usize) -> (usize, usize) {
    let start = text[..at].rfind('\n').map_or(0, |p| p + 1);
    (start, text[at..].find('\n').map_or(text.len(), |p| at + p))
}

/// The bytes of the markers a line starts with: quote, list, task and heading.
fn markers(line: &str) -> usize {
    let quote = quote_prefix(line).map_or(0, |q| q.len() + usize::from(line[q.len()..].starts_with(' ')));
    let rest = &line[quote..];
    let hashes = heading_level(rest).map_or(0, |n| (n + 1).min(rest.len()));
    quote + lists::list_prefix(rest).map_or(hashes, |p| p.len.min(rest.len()))
}

/// The `>` marks a line starts with, without the space after the last.
fn quote_prefix(line: &str) -> Option<&str> {
    let end = line.len() - line.trim_start_matches([' ', '>']).len();
    let quote = line[..end].trim_end();
    quote.contains('>').then_some(quote)
}

fn gap_before(head: &str) -> &'static str {
    if head.is_empty() || head.ends_with("\n\n") {
        ""
    } else {
        "\n"
    }
}

/// `body` in place of the bytes `over` (whole-line rest), with `gap` in front, and a blank line between it and what follows.
fn placed(text: &str, over: Range<usize>, gap: &str, body: &str, select: Range<usize>) -> Out {
    let tail = &text[over.end..];
    let after = match tail.strip_prefix('\n') {
        None => "\n",
        Some(rest) if rest.split('\n').next().is_none_or(|l| l.trim().is_empty()) => "",
        Some(_) => "\n",
    };
    let head = format!("{}{gap}", &text[..over.start]);
    let base = head.len();
    (format!("{head}{body}{after}{tail}"), base + select.start..base + select.end)
}

/// The block that `make` puts into an empty note, put at `at` (EDIT-323): a place inside a line splits it, one at the start of
/// its text goes in front of the line, one at its end behind it, a blank line is replaced.
fn block(text: &str, at: usize, make: impl Fn(&str, Range<usize>) -> Option<Out>) -> Option<Out> {
    let (made, select) = make("", 0..0)?;
    let body = made.trim_end_matches('\n');
    let select = select.start.min(body.len())..select.end.min(body.len());
    let (start, end) = line(text, at);
    let content = start + markers(&text[start..end]);
    let (left, right) = (text[content..at.max(content)].trim(), text[at.max(content)..end].trim());
    // a quote, callout or list item is not split: the block goes behind it, or in front of it when its first line
    // was clicked at the start (EDIT-323)
    if let Some((first, last)) = container(text, start) {
        if !(start == first && left.is_empty() && !right.is_empty()) {
            return Some(placed(text, last..last, "\n\n", body, select));
        }
    }
    Some(if !left.is_empty() && !right.is_empty() {
        let head = format!("{}\n\n", &text[..at]);
        let base = head.len();
        (format!("{head}{body}\n\n{}", &text[at..]), base + select.start..base + select.end)
    } else if !right.is_empty() {
        let head = format!("{}{}", &text[..start], gap_before(&text[..start]));
        let base = head.len();
        (format!("{head}{body}\n\n{}", &text[start..]), base + select.start..base + select.end)
    } else if text[start..end].trim().is_empty() {
        placed(text, start..end, gap_before(&text[..start]), body, select)
    } else {
        placed(text, end..end, "\n\n", body, select)
    })
}

/// The quote, callout or list item that holds the line starting at `at`: the start of its first line and the end of its
/// last, with the lines that continue it without their mark.
fn container(text: &str, at: usize) -> Option<(usize, usize)> {
    let lines = markdown::lines_with_offsets(text);
    let here = lines.iter().rposition(|(start, _)| *start <= at)?;
    let line = |i: usize| lines[i].1;
    let blank = |i: usize| line(i).trim().is_empty();
    let indent = |i: usize| line(i).len() - line(i).trim_start().len();
    let quoted = |i: usize| quote_prefix(line(i)).is_some();
    let item = |i: usize| lists::list_prefix(line(i)).is_some();
    // a line that goes on with the paragraph above without saying so
    let lazy = |i: usize| {
        let l = line(i).trim_start();
        !blank(i) && !item(i) && heading_level(l).is_none() && !["```", "~~~", "|", "---", "$$"].iter().any(|m| l.starts_with(m))
    };
    let mut last = here;
    let first = if quoted(here) {
        let first = (0..here).rev().take_while(|&i| quoted(i)).last().unwrap_or(here);
        while last + 1 < lines.len() && (quoted(last + 1) || lazy(last + 1)) {
            last += 1;
        }
        first
    } else {
        let first = if item(here) {
            here
        } else if !blank(here) && indent(here) > 0 {
            (0..here).rev().find(|&i| !blank(i) && (item(i) && indent(i) < indent(here) || indent(i) == 0)).filter(|&i| item(i))?
        } else {
            return None;
        };
        let deeper = |i: usize| !blank(i) && indent(i) > indent(first);
        let mut next = last + 1;
        while next < lines.len() {
            if blank(next) {
                next += 1;
                continue;
            }
            // after a blank line only what is indented belongs to the item still
            if !(deeper(next) || next == last + 1 && lazy(next)) {
                break;
            }
            last = next;
            next += 1;
        }
        first
    };
    Some((lines[first].0, lines[last].0 + line(last).len()))
}

/// A row or column more in the table at `at`, as the buttons of the grid make it (EDIT-025).
fn table_change(entry: Entry, text: &str, at: usize) -> Option<Out> {
    let number = text[..at].matches('\n').count();
    let found = table::find_tables(text).into_iter().find(|b| b.lines.contains(&number))?;
    let index = number.checked_sub(found.table_lines().start)?;
    let (start, end) = line(text, at);
    let cells = table::cell_ranges(&text[start..end]);
    let col = cells.iter().position(|c| at - start <= c.end).unwrap_or(cells.len().saturating_sub(1));
    let change = match entry {
        // the delimiter row is line 1, so data row r is line r + 2
        Entry::RowAbove => Edit::InsertRow((index.checked_sub(2)?).checked_sub(1)),
        Entry::RowBelow => Edit::InsertRow(index.checked_sub(2)),
        Entry::ColumnLeft => col.checked_sub(1).map_or(Edit::InsertColumnFirst, Edit::InsertColumn),
        _ => Edit::InsertColumn(col),
    };
    let range = table::byte_range(text, &found.lines);
    let new = table::change_block(&text[range.clone()], found.has_meta, &found.meta, &table::Change::Edit(change))?;
    let out = format!("{}{new}{}", &text[..range.start], &text[range.end..]);
    let cursor = snap(&out, start);
    Some((out, cursor..cursor))
}

/// The picture embed at `at` (its ends count).
fn picture_at(text: &str, at: usize) -> Option<markdown::LinkSpan> {
    markdown::find_links(text).into_iter().find(|l| l.embed && l.range.start <= at && at <= l.range.end && crate::media::is_image(std::path::Path::new(&l.target)))
}

/// The entries that fit what is at `at` (EDIT-324), those that would do nothing left out.
pub fn context(text: &str, at: usize) -> Vec<Entry> {
    let place = Place::of(text, at);
    if place.closed().is_some() {
        return Vec::new();
    }
    let (start, end) = line(text, at);
    let current = text[start..end].trim_end_matches('\r');
    let mut wanted: Vec<Entry> = if place.table {
        vec![Entry::RowAbove, Entry::RowBelow, Entry::ColumnLeft, Entry::ColumnRight]
    } else if off(Entry::AnotherSlide, text, at..at).is_none() {
        vec![Entry::AnotherSlide]
    } else if lists::list_prefix(current).is_some() {
        vec![Entry::AnotherItem, Entry::SubItem]
    } else if quote_prefix(current).is_some() {
        vec![Entry::QuoteLine, Entry::NestedCallout]
    } else {
        vec![Entry::HeadingSame, Entry::HeadingDeeper]
    };
    wanted.extend([Entry::Caption, Entry::MakeCarousel]);
    wanted.retain(|e| off(*e, text, at..at).is_none());
    wanted
}

/// The level of the heading the line of `at` is, and of the heading whose section it is in (EDIT-325).
pub fn heading_levels(text: &str, at: usize) -> (Option<u8>, Option<u8>) {
    let number = text[..at].matches('\n').count();
    let (fenced, front) = (fenced_code_lines(text), front_matter_lines(text));
    let level = |i: usize, l: &str| if i < front || fenced.get(i).copied().unwrap_or(false) { None } else { heading_level(l.trim_end_matches('\r')).map(|n| n as u8) };
    let lines: Vec<&str> = text.split('\n').collect();
    let own = lines.get(number).and_then(|l| level(number, l));
    let section = (0..=number.min(lines.len() - 1)).rev().find_map(|i| level(i, lines[i]));
    (own, section)
}

#[cfg(test)]
mod tests;
