//! The document tree (EXT-149, owner decision 2026-12-11): a note as the host parsed it with Shale's own Markdown dialect, handed to an add-on that only
//! writes its target's syntax. Neutral on purpose, not a sink's type: a pull (ADR-0069) reads the target into the same tree and the host writes
//! Markdown from it, so the tree must hold what the writers of both directions use. It is delivered as the content of a note entry (`note_form =
//! "blocks"`, EXT-132), JSON, versioned additively (`version`, unknown fields ignored, an unknown node is [`Block::Unknown`] / [`Inline::Unknown`]).
//! Everything that links to something else names a **plan entry by its key**; a target outside the plan is plain text, never a key (SITE-007).

use crate::validate::{fail, ValidationError};
use serde::{Deserialize, Serialize};

/// The version of the tree this crate writes; a reader takes any version and ignores what it does not know.
pub const DOC_VERSION: u32 = 1;
/// The deepest nesting of blocks, the most nodes of one document and the longest text of a node (the host keeps within them, a reader may rely on them).
pub const MAX_DEPTH: usize = 32;
pub const MAX_NODES: usize = 200_000;
pub const MAX_TEXT: usize = 4 << 20;

/// A note: its page options, its blocks, its footnotes and the files it shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    #[serde(default)]
    pub version: u32,
    /// The title of the note: its `title` property, else the text of its first level-1 heading (which stays in `blocks`: the writer decides
    /// whether to repeat it), else none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The front-matter values the sink asked for (`page_keys`, EXT-132), typed and checked by the host: no free markup.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<Property>,
    #[serde(default)]
    pub blocks: Vec<Block>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub footnotes: Vec<Footnote>,
    /// The files the note shows or links (plan entries of kind `file`), with the name each has as an attachment: what a writer lists (XWIKI-073).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileRef>,
}

/// One checked front-matter value: a switch, a whole number, or a short text (at most 200 characters, no line break).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Property {
    pub key: String,
    pub value: PropValue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PropValue {
    Bool(bool),
    Int(i64),
    Text(String),
}

/// A file a note shows: the key of its plan entry and its name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRef {
    pub key: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Footnote {
    pub id: String,
    pub blocks: Vec<Block>,
}

open_enum! {
    /// The alignment of a table column.
    Align {
        None = "none",
        Left = "left",
        Center = "center",
        Right = "right",
    }
}

/// An item of a list: a task item has `checked`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
}

/// A term and its definitions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Definition {
    pub term: Vec<Inline>,
    pub definitions: Vec<Vec<Block>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Row {
    pub cells: Vec<Cell>,
}

/// A table cell: a header cell, a cell that spans columns or rows (the core model's merged cells), and its inlines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub header: bool,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub colspan: u32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub rowspan: u32,
    pub content: Vec<Inline>,
}

fn one() -> u32 {
    1
}

fn is_one(n: &u32) -> bool {
    *n == 1
}

/// A block. `callout.kind` is a free key (`lead`, `infobox`, `summary`, `gallery`, `info`, `warning`, ...): the sink decides what it writes for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    Heading {
        level: u8,
        content: Vec<Inline>,
    },
    Paragraph {
        content: Vec<Inline>,
    },
    List {
        #[serde(default)]
        ordered: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<u32>,
        items: Vec<ListItem>,
    },
    DefinitionList {
        items: Vec<Definition>,
    },
    Table {
        #[serde(default)]
        align: Vec<Align>,
        rows: Vec<Row>,
        /// The caption line of a numbered table (`: Caption {#tbl:id}`).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        caption: Vec<Inline>,
    },
    Callout {
        kind: String,
        /// `[!x]-` is `Some(false)` (folded), `[!x]+` is `Some(true)` (open), none is not foldable; a writer may ignore it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        open: Option<bool>,
        #[serde(default)]
        title: Vec<Inline>,
        blocks: Vec<Block>,
    },
    Code {
        #[serde(default)]
        language: String,
        text: String,
    },
    /// Display math: the TeX source; the sink writes its own macro.
    Math {
        tex: String,
    },
    Quote {
        blocks: Vec<Block>,
    },
    Rule,
    /// A picture on a line of its own, with its caption lines: the plan entry `key` of the file, or `url` of a picture on the web (exactly one). The file may
    /// also be a video the host meant to be played (XWIKI-146): `alt` is then its link text, which a writer that cannot show a video writes in its place.
    Figure {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(default)]
        alt: String,
        /// The title of the picture (`![alt](src "title")`); the writer, not the host, decides what a title is worth (`xwiki-captions`, XWIKI-087).
        #[serde(default, skip_serializing_if = "String::is_empty")]
        title: String,
        #[serde(default)]
        caption: Vec<Inline>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
    },
    /// `![[note]]` resolved by the host to the target's plan entry key: a target outside the plan is plain text, not an include.
    Include {
        key: String,
    },
    /// A picture the host drew: the `render` plan entry of this note with this `block` number (EXT-134), a diagram that was a mermaid block.
    Render {
        block: u32,
        /// The alt text of the picture: the diagram's own `title:` line, else `Diagram n`.
        #[serde(default)]
        alt: String,
    },
    /// What the core could not map, kept as it was: the target's own syntax (`syntax`) and its source, so that nothing is lost and a writer for the
    /// same syntax can put it back (XWIKI-125, XWIKI-126).
    Protected {
        syntax: String,
        source: String,
    },
    #[serde(other)]
    Unknown,
}

/// An inline span.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Inline {
    Text {
        text: String,
    },
    Emphasis {
        content: Vec<Inline>,
    },
    Strong {
        content: Vec<Inline>,
    },
    Strike {
        content: Vec<Inline>,
    },
    Underline {
        content: Vec<Inline>,
    },
    Sub {
        content: Vec<Inline>,
    },
    Sup {
        content: Vec<Inline>,
    },
    /// `==text==`; a writer without a form for it writes the content plainly.
    Highlight {
        content: Vec<Inline>,
    },
    Code {
        text: String,
    },
    Math {
        tex: String,
    },
    /// A link to another plan entry (`key`) or to an address (`url`: https, http or mailto), never both. `colour` is `#rrggbb` from Shale's fixed
    /// palette, set by the host only (a person link, PPL-021), never from note data.
    Link {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        colour: Option<String>,
        /// The heading of the target (`[[note#Heading]]`; with neither `key` nor `url`, `[[#Heading]]` of the note itself is not expressed: it is the
        /// shown text). A writer may ignore it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        anchor: Option<String>,
        content: Vec<Inline>,
    },
    /// An embed of a file entry by key, or of a picture on the web by `url` (exactly one). A file that is a video the host meant to be played is an embed
    /// too (XWIKI-146); its `alt` is the text of the link it was before, so a writer that cannot show a video writes that text.
    Embed {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        key: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(default)]
        alt: String,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
    },
    FootnoteRef {
        id: String,
    },
    /// A hard line break (two spaces or a backslash at the end of a line).
    LineBreak,
    SoftBreak,
    Protected {
        syntax: String,
        source: String,
    },
    #[serde(other)]
    Unknown,
}

/// What a walk counts: the nodes and the deepest nesting.
struct Walk {
    nodes: usize,
}

fn key_ok(key: &str) -> bool {
    !key.is_empty() && key.len() <= 1024 && !key.starts_with('/') && !key.contains(['\\', '\0']) && !key.split('/').any(|s| s.is_empty() || s == "..")
}

fn text_ok(field: &str, text: &str) -> Result<(), ValidationError> {
    if text.len() > MAX_TEXT {
        return Err(fail(field, "is too long"));
    }
    Ok(())
}

/// A picture names exactly one of a plan key and an https or http address.
fn picture_ok(what: &str, key: &str, url: &Option<String>) -> Result<(), ValidationError> {
    match (key.is_empty(), url) {
        (false, None) if key_ok(key) => Ok(()),
        (true, Some(u)) if url_ok(u) && !u.to_ascii_lowercase().starts_with("mailto:") => Ok(()),
        _ => Err(fail(&format!("{what}.key"), "needs exactly one of a plan key and an https or http address")),
    }
}

fn colour_ok(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn url_ok(u: &str) -> bool {
    u.len() <= 4096 && !u.chars().any(|c| c.is_control() || c == ' ') && ["https://", "http://", "mailto:"].iter().any(|p| u.len() > p.len() && u[..p.len()].eq_ignore_ascii_case(p))
}

impl Walk {
    fn tick(&mut self) -> Result<(), ValidationError> {
        self.nodes += 1;
        if self.nodes > MAX_NODES {
            return Err(fail("doc", format!("has more than {MAX_NODES} nodes")));
        }
        Ok(())
    }

    fn inlines(&mut self, list: &[Inline], depth: usize) -> Result<(), ValidationError> {
        if depth > MAX_DEPTH {
            return Err(fail("doc", "is nested too deeply"));
        }
        for i in list {
            self.tick()?;
            match i {
                Inline::Text { text } | Inline::Code { text } => text_ok("inline.text", text)?,
                Inline::Math { tex } => text_ok("inline.tex", tex)?,
                Inline::Emphasis { content } | Inline::Strong { content } | Inline::Strike { content } | Inline::Underline { content } | Inline::Sub { content } | Inline::Sup { content } | Inline::Highlight { content } => {
                    self.inlines(content, depth + 1)?
                }
                Inline::Link { key, url, colour, content, .. } => {
                    match (key, url) {
                        (Some(k), None) if key_ok(k) => {}
                        (None, Some(u)) if url_ok(u) => {}
                        _ => return Err(fail("link", "needs exactly one of a plan key and an https, http or mailto address")),
                    }
                    if colour.as_deref().is_some_and(|c| !colour_ok(c)) {
                        return Err(fail("link.colour", "is not #rrggbb"));
                    }
                    self.inlines(content, depth + 1)?;
                }
                Inline::Embed { key, url, .. } => picture_ok("embed", key, url)?,
                Inline::Protected { source, .. } => text_ok("protected.source", source)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn blocks(&mut self, list: &[Block], depth: usize) -> Result<(), ValidationError> {
        if depth > MAX_DEPTH {
            return Err(fail("doc", "is nested too deeply"));
        }
        for b in list {
            self.tick()?;
            match b {
                Block::Heading { level, content } => {
                    if !(1..=6).contains(level) {
                        return Err(fail("heading.level", "is not 1 to 6"));
                    }
                    self.inlines(content, depth + 1)?;
                }
                Block::Paragraph { content } => self.inlines(content, depth + 1)?,
                Block::List { items, .. } => items.iter().try_for_each(|i| self.blocks(&i.blocks, depth + 1))?,
                Block::DefinitionList { items } => {
                    for d in items {
                        self.inlines(&d.term, depth + 1)?;
                        d.definitions.iter().try_for_each(|b| self.blocks(b, depth + 1))?;
                    }
                }
                Block::Table { rows, caption, .. } => {
                    self.inlines(caption, depth + 1)?;
                    for cell in rows.iter().flat_map(|r| &r.cells) {
                        if cell.colspan == 0 || cell.rowspan == 0 || cell.colspan > 1000 || cell.rowspan > 1000 {
                            return Err(fail("table.cell", "spans 0 or more than 1000 cells"));
                        }
                        self.inlines(&cell.content, depth + 1)?;
                    }
                }
                Block::Callout { kind, title, blocks, .. } => {
                    if kind.is_empty() || kind.len() > 64 || kind.chars().any(char::is_control) {
                        return Err(fail("callout.kind", "is empty, long or has a control character"));
                    }
                    self.inlines(title, depth + 1)?;
                    self.blocks(blocks, depth + 1)?;
                }
                Block::Code { text, .. } => text_ok("code.text", text)?,
                Block::Math { tex } => text_ok("math.tex", tex)?,
                Block::Quote { blocks } => self.blocks(blocks, depth + 1)?,
                Block::Figure { key, url, caption, .. } => {
                    picture_ok("figure", key, url)?;
                    self.inlines(caption, depth + 1)?;
                }
                Block::Include { key } if !key_ok(key) => return Err(fail("include.key", "is not a plan key")),
                Block::Protected { source, .. } => text_ok("protected.source", source)?,
                _ => {}
            }
        }
        Ok(())
    }
}

impl Doc {
    /// Checks the tree: the nesting, the number of nodes, every key and address, the colour of a link, the levels of headings. A reader that gets a tree
    /// from the host may rely on it; the host builds only trees that pass.
    pub fn validate(&self) -> Result<(), ValidationError> {
        let mut walk = Walk { nodes: 0 };
        walk.blocks(&self.blocks, 0)?;
        for f in &self.footnotes {
            walk.blocks(&f.blocks, 0)?;
        }
        if let Some(f) = self.files.iter().find(|f| !key_ok(&f.key) || f.name.is_empty() || f.name.chars().any(char::is_control)) {
            return Err(fail("files", format!("{:?} is not a plan key with a name", f.key)));
        }
        for p in &self.properties {
            if p.key.is_empty() || p.key.len() > 64 {
                return Err(fail("properties.key", "is empty or long"));
            }
            if let PropValue::Text(t) = &p.value {
                if t.chars().count() > 200 || t.chars().any(char::is_control) {
                    return Err(fail("properties.value", "is a text of more than 200 characters or with a control character"));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "doc_tests.rs"]
mod tests;
