//! A note as XWiki 2.1 syntax (XWIKI-030 to XWIKI-037, ADR-0062, EXT-149): the document tree the host parsed (`shale_source_protocol::doc::Doc`),
//! written as the syntax a stock XWiki shows without an extension. The crate carries **no Markdown parser**: the host parses Shale's own dialect
//! with its readers and hands over blocks and inlines, so what is left here is the syntax of the target. Pure data in, text out: what a link or
//! an embed points to is asked of a [`Resolver`], which the plan of the push implements.
//!
//! The writer reads the page options of the tree's `properties` (`xwiki-layout`, `toc`, `toc-start`, `xwiki-children`, `xwiki-attachments`,
//! `xwiki-grid`, `xwiki-captions`, XWIKI-073 and following) and decides itself what a title of a picture is worth (XWIKI-087). It may ignore the
//! anchor of a link, writes a highlight as its content and ignores whether a callout is folded (EXT-149).

use crate::layout::{self, Layout};
use shale_source_protocol::doc::{Align, Block, Cell, Definition, Doc, Footnote, Inline, ListItem, PropValue};
use std::collections::HashMap;

/// What the writer asks of the push about the targets of links, embeds and diagrams.
pub trait Resolver {
    /// The reference (`Space.Folder.Note.WebHome`) of the page of the plan note `key`, or `None` when that note is not pushed (the link is
    /// then its shown text, XWIKI-001, EXT-142).
    fn page(&mut self, key: &str) -> Option<String>;
    /// The file of the plan `key` as an attachment of this page, or `None` (not a file the push may send).
    fn attachment(&mut self, key: &str) -> Option<Attachment>;
    /// The picture the host drew for the `block`-th diagram of the note, as an attachment of this page, or `None` when there is none (the host
    /// then left the block as a code block and the writer is not asked).
    fn render(&mut self, block: u32) -> Option<Attachment>;
    /// The path a browser downloads the attachment `name` of this page from, root-relative and already percent-encoded (`/ctx/bin/download/Space/WebHome/clip.mp4`),
    /// or `None` when there is none to give (the wiki is not the main one, XWIKI-146): a video is then a link.
    fn download_path(&mut self, name: &str) -> Option<String>;
}

/// A file attached to the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    /// the name it has in the XWiki
    pub name: String,
    pub image: bool,
}

/// The page and what went wrong without stopping it.
#[derive(Debug, Default, PartialEq)]
pub struct Output {
    pub text: String,
    /// the title: the `title` property, else the first `#` heading (which is then not repeated), else none
    pub title: Option<String>,
    /// what was written plainly because XWiki 2.1 has no form for it (XWIKI-037)
    pub warnings: Vec<String>,
}

/// A callout taken out of the flow of the note to the place a layout has for it (XWIKI-075).
struct Placed {
    word: String,
    title: Vec<Inline>,
    body: Vec<Block>,
}

/// The text of a page option as the person wrote it: a switch is `true` or `false`, a number its digits.
fn prop_text(doc: &Doc, key: &str) -> Option<String> {
    let p = doc.properties.iter().find(|p| p.key == key)?;
    Some(match &p.value {
        PropValue::Bool(b) => b.to_string(),
        PropValue::Int(n) => n.to_string(),
        PropValue::Text(t) => t.trim().to_string(),
    })
}

/// Whether a page option says `true`.
fn flag(doc: &Doc, key: &str) -> bool {
    prop_text(doc, key).is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

/// The first callout of each of `words` on the top level, taken out of the blocks with its body (a second one stays where it is, XWIKI-075).
fn take_placed(blocks: Vec<Block>, words: &[&str]) -> (Vec<Block>, Vec<Placed>) {
    let mut rest = Vec::new();
    let mut taken: Vec<Placed> = Vec::new();
    for b in blocks {
        match b {
            Block::Callout { kind, title, blocks, .. } if words.contains(&kind.as_str()) && !taken.iter().any(|t| t.word == kind) => taken.push(Placed { word: kind, title, body: blocks }),
            other => rest.push(other),
        }
    }
    (rest, taken)
}

/// A value of an image parameter (`alt="…"`): no quote, bracket or bar that would end it.
fn param(s: &str) -> String {
    s.replace('"', "'").replace(['|', '[', ']', '\n', '\r'], " ").trim().to_string()
}

/// A picture as `[[image:name||alt="…" title="…" width="…"]]` (XWIKI-036, XWIKI-087).
fn image(name: &str, alt: &str, title: &str, width: Option<u32>) -> String {
    let mut params: Vec<String> = Vec::new();
    let alt = param(alt);
    if !alt.is_empty() {
        params.push(format!("alt=\"{alt}\""));
    }
    let title = param(title);
    if !title.is_empty() {
        params.push(format!("title=\"{title}\""));
    }
    if let Some(w) = width.filter(|w| *w > 0) {
        params.push(format!("width=\"{w}\""));
    }
    if params.is_empty() {
        format!("[[image:{name}]]")
    } else {
        format!("[[image:{name}||{}]]", params.join(" "))
    }
}

/// The `type` a browser is told for a video file by the extension of its name (case does not matter), or `None` when the file is no video to play (XWIKI-146):
/// `mp4` and `m4v`, `webm`, `ogv`; a `mov` has an empty one, since browsers refuse `video/quicktime` but often play the file. `mkv`, `avi` and the sounds stay links.
fn video_type(name: &str) -> Option<&'static str> {
    match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
        "mp4" | "m4v" => Some("video/mp4"),
        "webm" => Some("video/webm"),
        "ogv" => Some("video/ogg"),
        "mov" => Some(""),
        _ => None,
    }
}

/// `text` for HTML, in an attribute or between tags, **and** safe in a `{{html}}` macro and a table cell: `&`, `<`, `>`, quotes, braces, the bar and control
/// characters are numeric or named entities, so a name can neither end the macro, end a cell nor add an element (XWIKI-146).
fn html_escape(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' | '{' | '}' | '|' => out.push_str(&format!("&#{};", c as u32)),
            c if c.is_control() => out.push_str(&format!("&#{};", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// A video as the one `{{html}}` the writer ever makes (XWIKI-146, XWIKI-037): a fixed template on one line, with nothing of the note's text but the
/// escaped file name and the encoded `path`; the link inside is what a browser without the player shows. The sanitizer of the html macro keeps these
/// elements and attributes for a person without the script right.
fn video(name: &str, path: &str, kind: &str, width: Option<u32>) -> String {
    let path = html_escape(path);
    let width = width.filter(|w| *w > 0).map(|w| format!(" width=\"{w}\"")).unwrap_or_default();
    let kind = if kind.is_empty() { String::new() } else { format!(" type=\"{kind}\"") };
    let name = html_escape(name);
    format!("{{{{html}}}}<video controls preload=\"metadata\" style=\"max-width:100%\"{width}><source src=\"{path}\"{kind}><a href=\"{path}\">{name}</a></video>{{{{/html}}}}")
}

/// A video that stands as a block of its own (a paragraph of nothing else, a figure, a callout's body) in the form the editor keeps (XWIKI-165): the macro and
/// its content on lines of their own. In a line of text, a cell or a list item the one-line form of [`video`] stays.
fn video_block(player: String) -> String {
    match player.strip_prefix("{{html}}").and_then(|rest| rest.strip_suffix("{{/html}}")) {
        Some(inner) => format!("{{{{html}}}}\n{inner}\n{{{{/html}}}}"),
        None => player,
    }
}

/// The macro of a callout kind (XWIKI-034): the four boxes of the stock XWiki. The words are the ones Shale's callouts know; any other is an info.
fn macro_of(kind: &str) -> &'static str {
    match kind.to_ascii_lowercase().as_str() {
        "tip" | "hint" | "important" | "success" | "check" | "done" => "success",
        "warning" | "caution" | "attention" => "warning",
        "failure" | "fail" | "missing" | "danger" | "error" | "bug" => "error",
        _ => "info",
    }
}

/// The title of a callout that has none, as Shale itself shows it (EDIT-158, EDIT-162): the name of the built-in type in the language of the note (`kind` is
/// the word as written, in lower case, one of the words of the type or an alias), and for any other word, which can be a type of the vault's own, the word
/// with a capital.
fn callout_label(kind: &str, german: bool) -> String {
    let word = kind.trim().to_lowercase();
    let (en, de) = match word.as_str() {
        "note" | "carousel" => ("Note", "Hinweis"),
        "abstract" | "summary" | "tldr" => ("Abstract", "Zusammenfassung"),
        "info" => ("Info", "Info"),
        "todo" => ("Todo", "Aufgabe"),
        "tip" | "hint" | "important" => ("Tip", "Tipp"),
        "success" | "check" | "done" => ("Success", "Erfolg"),
        "question" | "help" | "faq" => ("Question", "Frage"),
        "warning" | "caution" | "attention" => ("Warning", "Warnung"),
        "failure" | "fail" | "missing" => ("Failure", "Fehlschlag"),
        "danger" | "error" => ("Danger", "Gefahr"),
        "bug" => ("Bug", "Fehler"),
        "example" => ("Example", "Beispiel"),
        "quote" | "cite" => ("Quote", "Zitat"),
        _ => {
            let mut c = word.chars();
            return c.next().map_or_else(|| "Note".to_string(), |f| f.to_uppercase().chain(c).collect());
        }
    };
    (if german { de } else { en }).to_string()
}

/// `text` with its white space folded to single spaces (a label is one line, XWIKI-146).
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` as `words` and in lower case, to tell whether two captions say the same words (XWIKI-146).
fn fold(text: &str) -> String {
    words(text).to_lowercase()
}

/// The text of inlines with no markup at all.
fn plain(list: &[Inline]) -> String {
    let mut out = String::new();
    for i in list {
        match i {
            Inline::Text { text } | Inline::Code { text } => out.push_str(text),
            Inline::Math { tex } => out.push_str(tex),
            Inline::Emphasis { content }
            | Inline::Strong { content }
            | Inline::Strike { content }
            | Inline::Underline { content }
            | Inline::Sub { content }
            | Inline::Sup { content }
            | Inline::Highlight { content }
            | Inline::Link { content, .. } => out.push_str(&plain(content)),
            Inline::Embed { alt, .. } => out.push_str(alt),
            Inline::SoftBreak | Inline::LineBreak => out.push(' '),
            Inline::Protected { source, .. } => out.push_str(source),
            Inline::FootnoteRef { .. } | Inline::Unknown => {}
        }
    }
    out
}

/// Write the note `doc`.
pub fn write(doc: &Doc, res: &mut dyn Resolver) -> Output {
    let mut blocks = doc.blocks.clone();
    let mut warnings: Vec<String> = Vec::new();
    // the layout (XWIKI-073): an unknown value is said and the page is plain
    let chosen = prop_text(doc, "xwiki-layout").filter(|w| !w.is_empty()).and_then(|w| {
        let l = Layout::parse(&w);
        if l.is_none() {
            warnings.push(format!("the layout “{w}” is not known ({}): the page is written plain", layout::NAMES));
        }
        l
    });
    let toc_start = prop_text(doc, "toc-start").filter(|v| !v.is_empty()).and_then(|v| {
        let n = v.parse::<u8>().ok().filter(|n| (1..=6).contains(n));
        if n.is_none() {
            warnings.push("toc-start must be a heading level from 1 to 6: the table of contents starts at the first level".to_string());
        }
        n
    });
    let first_heading = blocks.iter().position(|b| matches!(b, Block::Heading { .. })).filter(|i| matches!(blocks[*i], Block::Heading { level: 1, .. }));
    let mut title = doc.title.clone().filter(|t| !t.trim().is_empty());
    if let Some(i) = first_heading {
        let heading = if let Block::Heading { content, .. } = &blocks[i] { plain(content).trim().to_string() } else { String::new() };
        let repeats = title.as_ref().is_none_or(|t| heading.to_lowercase() == t.to_lowercase());
        if title.is_none() {
            title = Some(heading);
        }
        if repeats && !chosen.is_some_and(Layout::keeps_title_heading) {
            blocks.remove(i);
        }
    }
    let mut w = Writer {
        res,
        notes: doc.footnotes.iter().map(|f| (f.id.as_str(), f)).collect(),
        in_note: false,
        warnings,
        out: String::new(),
        grid: flag(doc, "xwiki-grid"),
        captions: flag(doc, "xwiki-captions"),
        side_figures: None,
        attached: Vec::new(),
        german: prop_text(doc, "language").is_some_and(|l| l.eq_ignore_ascii_case("de")),
        footnotes: false,
        in_cell: false,
        flat: 0,
    };
    let mut page = match chosen {
        None => {
            let body = w.render(&blocks);
            let toc = if flag(doc, "toc") { format!("{}\n\n", layout::toc(toc_start)) } else { String::new() };
            format!("{toc}{body}")
        }
        Some(l) => {
            let mut words: Vec<&str> = Vec::new();
            if l.has_lead_and_infobox() {
                words.extend(["lead", "infobox"]);
            }
            if l.has_summary() {
                words.push("summary");
            }
            let (blocks, placed) = take_placed(blocks, &words);
            let written_title = title.as_deref().map(|t| escape(t, false)).filter(|t| !t.is_empty());
            let mut parts = layout::Parts { toc_start, title: written_title, ..Default::default() };
            for p in placed {
                let text = w.render(&p.body);
                match p.word.as_str() {
                    "lead" => parts.lead = Some(text),
                    "infobox" => parts.infobox = Some(text),
                    _ => parts.summary = Some((Some(w.inline(&p.title)).filter(|t| !t.is_empty()), text)),
                }
            }
            if l.moves_figures_aside() {
                w.side_figures = Some(Vec::new());
            }
            parts.body = w.render(&blocks);
            parts.figures = w.side_figures.take().unwrap_or_default();
            if l == Layout::Techdoc {
                parts.properties = layout::PROPERTIES.iter().map(|(key, _)| prop_text(doc, key).map(|v| escape(&v, true)).unwrap_or_default()).collect();
            }
            layout::wrap(l, &parts)
        }
    };
    // what goes at the end of the page: the children macro (XWIKI-089), the plain list of the page's attachments (XWIKI-090)
    if flag(doc, "xwiki-children") {
        // with the list of attachments, the tree must not show its own Attachments node (XWIKI-102)
        let tree = if flag(doc, "xwiki-attachments") { layout::CHILDREN_WITHOUT_ATTACHMENTS } else { layout::CHILDREN };
        page = format!("{}\n\n{tree}", page.trim_end_matches('\n'));
    }
    if flag(doc, "xwiki-attachments") {
        let mut names = std::mem::take(&mut w.attached);
        names.sort();
        let links: Vec<String> = names.iter().map(|n| format!("[[{}>>attach:{n}]]", escape_label(n))).collect();
        if let Some(list) = layout::attachment_list(&links) {
            page = format!("{}\n\n{list}", page.trim_end_matches('\n'));
        }
    }
    // XWIKI-165: the footnotes of the page are put where the XWiki editor puts them, at the end
    if w.footnotes {
        page = format!("{}\n\n{{{{putFootnotes/}}}}", page.trim_end_matches('\n'));
    }
    // XWIKI-165: the text has no line end at its end (the editor drops it); a space at the end stays, it can be the empty last cell of a table
    let text = page.trim_start().trim_end_matches('\n').to_string();
    Output { text, title, warnings: w.warnings }
}

struct Writer<'a> {
    res: &'a mut dyn Resolver,
    notes: HashMap<&'a str, &'a Footnote>,
    /// a footnote is being written: one in it is left out, so a note that names itself ends
    in_note: bool,
    warnings: Vec<String>,
    out: String,
    /// `xwiki-grid: true` (XWIKI-092)
    grid: bool,
    /// `xwiki-captions: true`: the title of a picture is its caption (XWIKI-087)
    captions: bool,
    /// the pictures with a caption are collected here, for the side column of the article (XWIKI-080)
    side_figures: Option<Vec<String>>,
    /// the names of the files this page attaches, as the resolver gave them, in the order they were first used (XWIKI-090)
    attached: Vec<String>,
    /// the note says `language: de`: the name of a callout kind as its title is German (as Shale shows it, EDIT-158)
    german: bool,
    /// a footnote was written: the page ends with `{{putFootnotes/}}` (XWIKI-165)
    footnotes: bool,
    /// a table cell is being written: a bar in plain text is escaped (XWIKI-033, XWIKI-165)
    in_cell: bool,
    /// above 0 while text is written that must stay on one line (a cell, a list item, a heading): a line break is `\\\\` alone and a soft break a space
    flat: usize,
}

impl Writer<'_> {
    /// The resolver's attachment for a plan key, remembering its name for the list of attachments (XWIKI-090).
    fn attachment(&mut self, key: &str) -> Option<Attachment> {
        let a = self.res.attachment(key)?;
        self.note_attached(&a.name);
        Some(a)
    }

    fn note_attached(&mut self, name: &str) {
        if !self.attached.iter().any(|n| n == name) {
            self.attached.push(name.to_string());
        }
    }

    fn warn(&mut self, m: &str) {
        if !self.warnings.iter().any(|w| w == m) {
            self.warnings.push(m.to_string());
        }
    }

    /// The text of `blocks`, apart from what has been written so far.
    fn render(&mut self, blocks: &[Block]) -> String {
        let saved = std::mem::take(&mut self.out);
        self.blocks(blocks);
        std::mem::replace(&mut self.out, saved).trim_end_matches('\n').to_string()
    }

    /// The text of inlines on one line (XWIKI-165).
    fn line(&mut self, list: &[Inline]) -> String {
        self.flat += 1;
        let text = self.inline(list);
        self.flat -= 1;
        text
    }

    /// Plain text escaped as the continuation of `before`; in a table cell its bars are escaped too. Only plain text goes through here: the bars of an
    /// image or of a link are the markup's own and are never escaped (XWIKI-165).
    fn esc(&self, text: &str, before: &str) -> String {
        let out = escape_after(text, before);
        if self.in_cell {
            out.replace('|', "~|")
        } else {
            out
        }
    }

    fn blocks(&mut self, blocks: &[Block]) {
        for b in blocks {
            match b {
                Block::Heading { level, content } => {
                    let marks = "=".repeat(usize::from(*level).clamp(1, 6));
                    let line = self.line(content);
                    self.out.push_str(&format!("{marks} {line} {marks}\n\n"));
                }
                Block::Paragraph { content } => self.para(content),
                Block::Quote { blocks } => {
                    self.quote(blocks, 1);
                    self.out.push('\n');
                }
                Block::List { ordered, items, .. } => {
                    self.list(*ordered, items, "");
                    self.out.push('\n');
                }
                Block::DefinitionList { items } => self.definitions(items),
                Block::Code { language, text } => self.code(language, text),
                Block::Table { align, rows, caption } => self.table(align, rows, caption),
                Block::Math { tex } => {
                    self.warn("formulas are written as their TeX in a code block: the stock XWiki has no formula macro");
                    self.code("latex", tex);
                }
                Block::Figure { key, url, alt, title, caption, width } => self.figure_block(key, url.as_deref(), alt, title, caption, *width),
                Block::Include { key } => self.include(key),
                Block::Render { block, alt } => self.render_block(*block, alt),
                Block::Rule => self.out.push_str("----\n\n"),
                Block::Callout { kind, title, blocks, .. } => self.callout(kind, title, blocks),
                Block::Protected { source, .. } => {
                    self.warn("a block that has no form in XWiki 2.1 is written as its text");
                    let t = escape(source.trim(), false);
                    self.out.push_str(&format!("{t}\n\n"));
                }
                Block::Unknown => self.warn("a block this version does not know is left out"),
            }
        }
    }

    fn callout(&mut self, kind: &str, title: &[Inline], blocks: &[Block]) {
        // a gallery of pictures only is the gallery macro (XWIKI-091)
        if kind == "gallery" {
            if let Some(pictures) = self.gallery(blocks) {
                self.out.push_str(&format!("{{{{gallery}}}}\n{}\n{{{{/gallery}}}}\n\n", pictures.join("\n\n")));
                return;
            }
        }
        let m = macro_of(kind);
        let mut head = self.inline(title);
        let body = self.render(blocks);
        if head.is_empty() && body.is_empty() {
            // XWIKI-165: a macro with no content shows an error box in the XWiki ("The required content is missing"): an empty gallery is left out, any
            // other callout shows the name of its kind as its title, as Shale itself shows it (EDIT-158)
            if kind == "gallery" {
                return;
            }
            head = escape(&callout_label(kind, self.german), false);
        }
        // the form the XWiki editor keeps: the title in bold, a blank line, the body, and no blank line before the end of the macro
        let mut inner = if head.is_empty() { String::new() } else { format!("**{head}**") };
        if !body.is_empty() {
            if !inner.is_empty() {
                inner.push_str("\n\n");
            }
            inner.push_str(&body);
        }
        self.out.push_str(&format!("{{{{{m}}}}}\n{inner}\n{{{{/{m}}}}}\n\n"));
    }

    /// The pictures of a `[!gallery]` callout, or `None` when it holds anything else (it is then an ordinary callout, XWIKI-091).
    fn gallery(&mut self, inner: &[Block]) -> Option<Vec<String>> {
        let mut pictures = Vec::new();
        for b in inner {
            match b {
                Block::Figure { key, url, alt, title, width, .. } => pictures.push(self.picture(key, url.as_deref(), alt, title, *width)?),
                Block::Paragraph { content } => {
                    for i in content {
                        match i {
                            Inline::Embed { key, url, alt, title, width } => pictures.push(self.picture(key, url.as_deref(), alt, title, *width)?),
                            Inline::SoftBreak | Inline::LineBreak => {}
                            Inline::Text { text } if text.trim().is_empty() => {}
                            _ => return None,
                        }
                    }
                }
                _ => return None,
            }
        }
        (!pictures.is_empty()).then_some(pictures)
    }

    /// A picture as `[[image:name||alt="…" title="…" width="…"]]`: an address on the web or a file of the plan that is an image (XWIKI-036,
    /// XWIKI-087); `None` when it is neither (the caller writes its text).
    fn picture(&mut self, key: &str, url: Option<&str>, alt: &str, title: &str, width: Option<u32>) -> Option<String> {
        let name = match url {
            Some(u) => {
                if u.contains(['|', '[', ']', '"']) {
                    return None;
                }
                u.to_string()
            }
            None => self.attachment(key).filter(|a| a.image)?.name,
        };
        Some(image(&name, alt, title, width))
    }

    /// What an embed shows: a picture, or a video file as its player (XWIKI-146); `None` when it is neither. For a player the second part is the label of
    /// the embed (`![[clip.mp4|A clip]]`) as plain text on one line, when it is neither empty nor the file name: the player has no place for it, so the
    /// caller writes it as a caption or in italics after the player, and it never goes into the `{{html}}`.
    fn embed(&mut self, key: &str, url: Option<&str>, alt: &str, title: &str, width: Option<u32>) -> Option<(String, Option<String>)> {
        if url.is_some() {
            return self.picture(key, url, alt, title, width).map(|p| (p, None));
        }
        let a = self.attachment(key)?;
        if a.image {
            return Some((image(&a.name, alt, title, width), None));
        }
        let kind = video_type(&a.name)?;
        Some(match self.res.download_path(&a.name) {
            Some(path) => {
                // the host sends the file name as `alt` when there is no label
                let (shown, file) = (words(alt), key.rsplit('/').next().unwrap_or(key));
                let label = Some(shown).filter(|t| !t.is_empty() && *t != a.name && t != file);
                (video(&a.name, &path, kind, width), label)
            }
            // no path to play it from (a sub-wiki, XWIKI-146): the link the video was, with the label as its text and no caption
            None => {
                let label = Some(alt.trim()).filter(|t| !t.is_empty()).unwrap_or(&a.name);
                (format!("[[{}>>attach:{}]]", self.label(label), a.name), None)
            }
        })
    }

    /// The label of a video as one piece of italic text, escaped like any text of the note: no bar of a cell, no `//`, `]]` or `{{/html}}` can break out
    /// of it. A slash at its end is escaped too, so that it cannot join the closing `//` (XWIKI-146).
    fn label_text(&self, label: &str) -> String {
        let (body, last) = match label.strip_suffix('/') {
            Some(body) => (body, "~/"),
            None => (label, ""),
        };
        format!("{}{last}", self.esc(body, "//"))
    }

    /// The caption of a picture or a video: the label of a video (plain text) first, then `other`, the caption or title written as `(plain text, written
    /// form)`; when both say the same words (whitespace folded, case ignored) the written one is shown once. Two lines are each their own `//…//` with a plain line end between them, which the XWiki 18.4 renders as one `<br/>` and the editor keeps as it is (a line end and `\\`
    /// would be two `<br/>`, a blank line), since `layout::figure` wraps the whole caption in one pair (XWIKI-146, XWIKI-087). Empty when there is nothing.
    fn caption_text(&self, label: Option<&str>, other: Option<(String, String)>) -> String {
        match (label, other) {
            (None, None) => String::new(),
            (None, Some((_, written))) => written,
            (Some(l), None) => self.label_text(l),
            (Some(l), Some((plain, written))) => {
                if fold(l) == fold(&plain) {
                    written
                } else {
                    format!("{}//\n//{written}", self.label_text(l))
                }
            }
        }
    }

    /// A picture alone on its line: with caption lines it is a figure (XWIKI-087); a video with a label has the label as its caption (XWIKI-146).
    fn figure_block(&mut self, key: &str, url: Option<&str>, alt: &str, title: &str, caption: &[Inline], width: Option<u32>) {
        let Some((image, label)) = self.embed(key, url, alt, title, width) else {
            self.warn("an embed of something that is not pushed is written as its text");
            let t = escape(alt, false);
            self.out.push_str(&format!("{t}\n\n"));
            return;
        };
        let image = video_block(image);
        let written = self.inline(caption);
        // with `xwiki-captions: true` the title of a picture is its caption, where no caption line is written
        let other = if !written.is_empty() {
            Some((plain(caption), written))
        } else if self.captions && !title.trim().is_empty() {
            Some((title.trim().to_string(), escape(title.trim(), false)))
        } else {
            None
        };
        let caption = self.caption_text(label.as_deref(), other);
        if caption.is_empty() {
            self.out.push_str(&format!("{image}\n\n"));
        } else {
            self.figure(&image, &caption);
        }
    }

    /// A picture with its caption (XWIKI-087). In the article the captioned pictures go to the side column.
    fn figure(&mut self, image: &str, caption: &str) {
        let text = format!("{}\n\n", layout::figure(image, caption));
        match self.side_figures.as_mut() {
            Some(figures) => figures.push(text),
            None => self.out.push_str(&text),
        }
    }

    /// The note of the plan `key` shown whole (XWIKI-088); a note that is not pushed is its text (XWIKI-001, EXT-142).
    fn include(&mut self, key: &str) {
        match self.res.page(key).filter(|r| !r.contains(['"', '}'])) {
            Some(reference) => self.out.push_str(&format!("{{{{include reference=\"{reference}\"/}}}}\n\n")),
            None => {
                self.warn("an embed of something that is not pushed is written as its text");
                let name = key.rsplit('/').next().unwrap_or(key);
                let name = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
                let t = escape(name, false);
                self.out.push_str(&format!("{t}\n\n"));
            }
        }
    }

    /// A diagram the host drew: its picture at its normal size and with an alt text (XWIKI-069, XWIKI-072).
    fn render_block(&mut self, block: u32, alt: &str) {
        let alt = Some(param(alt)).filter(|a| !a.is_empty()).unwrap_or_else(|| format!("Diagram {block}"));
        match self.res.render(block) {
            Some(a) => {
                self.note_attached(&a.name);
                self.out.push_str(&format!("[[image:{}||alt=\"{alt}\"]]\n\n", a.name));
            }
            None => {
                self.warn("a diagram has no picture in the plan: it is written as its title");
                let t = escape(&alt, false);
                self.out.push_str(&format!("{t}\n\n"));
            }
        }
    }

    /// A paragraph: its hard line breaks are `\\` (XWIKI-086), a picture alone on its line with a title is a figure when the page says so
    /// (XWIKI-087).
    fn para(&mut self, content: &[Inline]) {
        let mut text: Vec<&Inline> = Vec::new();
        let mut line: Vec<&Inline> = Vec::new();
        let mut lines: Vec<Vec<&Inline>> = Vec::new();
        let mut breaks: Vec<&Inline> = Vec::new();
        for i in content {
            if matches!(i, Inline::SoftBreak | Inline::LineBreak) {
                lines.push(std::mem::take(&mut line));
                breaks.push(i);
            } else {
                line.push(i);
            }
        }
        lines.push(line);
        for (k, l) in lines.iter().enumerate() {
            let lone = self.lone_picture(l);
            if let Some(picture) = lone {
                self.flush(&mut text);
                self.figure(&picture.0, &picture.1);
                continue;
            }
            text.extend(l.iter().copied());
            if let Some(b) = breaks.get(k) {
                text.push(b);
            }
        }
        self.flush(&mut text);
    }

    /// The picture and caption of a line that is one picture with a title when the page's captions are on, or one video with a label (XWIKI-087, XWIKI-146).
    fn lone_picture(&mut self, line: &[&Inline]) -> Option<(String, String)> {
        let mut shown = line.iter().filter(|i| !matches!(i, Inline::Text { text } if text.trim().is_empty()));
        let Some(Inline::Embed { key, url, alt, title, width }) = shown.next() else { return None };
        if shown.next().is_some() {
            return None;
        }
        let (image, label) = self.embed(key, url.as_deref(), alt, title, *width)?;
        let image = video_block(image);
        let other = (self.captions && !title.trim().is_empty()).then(|| (title.trim().to_string(), escape(title.trim(), false)));
        let caption = self.caption_text(label.as_deref(), other);
        (!caption.is_empty()).then_some((image, caption))
    }

    /// The inlines of a paragraph as one paragraph.
    fn flush(&mut self, text: &mut Vec<&Inline>) {
        if text.is_empty() {
            return;
        }
        let owned: Vec<Inline> = text.drain(..).cloned().collect();
        let mut t = self.inline(&owned);
        // a paragraph of one video and nothing else (no label: that is a line of text) is the block form of the player (XWIKI-165)
        let mut shown = owned.iter().filter(|i| !matches!(i, Inline::Text { text } if text.trim().is_empty()));
        if self.flat == 0 && matches!((shown.next(), shown.next()), (Some(Inline::Embed { .. }), None)) {
            t = video_block(t);
        }
        if !t.is_empty() {
            self.out.push_str(&format!("{t}\n\n"));
        }
    }

    /// `; Term` and `: definition` (XWIKI-085).
    fn definitions(&mut self, items: &[Definition]) {
        for d in items {
            let term = self.inline(&d.term);
            self.out.push_str(&format!("; {term}\n"));
            for blocks in &d.definitions {
                let text = self.render(blocks);
                let text = text.lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join(" ");
                self.out.push_str(&format!(": {text}\n"));
            }
        }
        self.out.push('\n');
    }

    /// The lines of a quote, `>` for each level (XWIKI-031): a paragraph is lines, a nested quote one level more, a blank quote line between
    /// two paragraphs.
    fn quote(&mut self, blocks: &[Block], depth: usize) {
        let marks = ">".repeat(depth);
        let mut after_text = false;
        for b in blocks {
            match b {
                Block::Quote { blocks } => {
                    self.quote(blocks, depth + 1);
                    after_text = false;
                }
                other => {
                    let text = match other {
                        Block::Paragraph { content } => self.inline(content),
                        _ => {
                            self.warn("a block in a quote is written as plain text");
                            self.render(std::slice::from_ref(other))
                        }
                    };
                    if after_text {
                        self.out.push_str(&format!("{marks}\n"));
                    }
                    for l in text.lines() {
                        self.out.push_str(&format!("{marks} {l}\n"));
                    }
                    after_text = true;
                }
            }
        }
        // XWIKI-165: the editor puts an empty line after a nested quote that ends the quote
        if matches!(blocks.last(), Some(Block::Quote { .. })) {
            self.out.push_str(&format!("{marks} \n"));
        }
    }

    /// Nested lists: `*` bullets and `1.` numbers, a level more is a character more (`**`, `11.`, `1*`, `*1.`) (XWIKI-031).
    fn list(&mut self, ordered: bool, items: &[ListItem], prefix: &str) {
        let chars = format!("{prefix}{}", if ordered { '1' } else { '*' });
        let marker = if ordered { format!("{chars}.") } else { chars.clone() };
        for item in items {
            let mut first = true;
            for b in &item.blocks {
                match b {
                    Block::Paragraph { content } if first => {
                        first = false;
                        let text = self.line(content);
                        let task = match item.checked {
                            Some(true) => "☑ ",
                            Some(false) => "☐ ",
                            None => "",
                        };
                        self.out.push_str(&format!("{marker} {task}{text}\n"));
                    }
                    Block::List { ordered, items, .. } => self.list(*ordered, items, &chars),
                    other => {
                        self.warn("a block in a list item is written as plain text");
                        let text = match other {
                            Block::Paragraph { content } => self.inline(content),
                            _ => self.render(std::slice::from_ref(other)),
                        };
                        for l in text.lines().filter(|l| !l.trim().is_empty()) {
                            self.out.push_str(&format!("{marker} {l}\n"));
                        }
                    }
                }
            }
        }
    }

    fn code(&mut self, lang: &str, text: &str) {
        let lang: String = lang.split_whitespace().next().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '#')).collect();
        let attr = if lang.is_empty() { String::new() } else { format!(" language=\"{lang}\"") };
        // the text may hold the end of the macro: a zero width space keeps it from ending the block
        let body = text.replace("{{/code}}", "{{/\u{200b}code}}");
        if body.is_empty() {
            // XWIKI-165: the editor keeps an empty code block on one line
            self.out.push_str(&format!("{{{{code{attr}}}}}{{{{/code}}}}\n\n"));
        } else {
            self.out.push_str(&format!("{{{{code{attr}}}}}\n{body}\n{{{{/code}}}}\n\n"));
        }
    }

    /// A table: `|=Head|=Head`, then `|cell|cell`; a cell that spans is written with the parameters of XWiki 2.1 (XWIKI-033).
    fn table(&mut self, align: &[Align], rows: &[shale_source_protocol::doc::Row], caption: &[Inline]) {
        if align.iter().any(|a| matches!(a, Align::Center | Align::Right)) {
            self.warn("the alignment of table columns is not kept");
        }
        if self.grid {
            self.out.push_str("(% class=\"grid\" %)\n");
        }
        for row in rows {
            let mut line = String::new();
            for cell in &row.cells {
                line.push_str(&self.cell(cell));
            }
            self.out.push_str(&format!("{line}\n"));
        }
        self.out.push('\n');
        let c = self.inline(caption);
        if !c.is_empty() {
            self.out.push_str(&format!("//{c}//\n\n"));
        }
    }

    fn cell(&mut self, cell: &Cell) -> String {
        self.in_cell = true;
        let text = self.line(&cell.content);
        self.in_cell = false;
        // XWIKI-165: the editor writes an empty cell as one space, in a header row too
        let text = if text.is_empty() { " ".to_string() } else { text };
        let mut span = Vec::new();
        if cell.colspan > 1 {
            span.push(format!("colspan=\"{}\"", cell.colspan));
        }
        if cell.rowspan > 1 {
            span.push(format!("rowspan=\"{}\"", cell.rowspan));
        }
        let params = if span.is_empty() { String::new() } else { format!("(% {} %)", span.join(" ")) };
        format!("|{}{params}{text}", if cell.header { "=" } else { "" })
    }

    // ------------------------------------------------------------ inline

    /// The inlines as one piece of text with its markup, without the white space at its ends. What is plain text is escaped (XWIKI-030).
    fn inline(&mut self, list: &[Inline]) -> String {
        let mut out = String::new();
        for i in list {
            let piece = self.span(i, &out);
            out.push_str(&piece);
        }
        out.trim().to_string()
    }

    /// One inline; `before` is what is written of the piece so far (the escaping depends on the character before and the start of a line).
    fn span(&mut self, i: &Inline, before: &str) -> String {
        match i {
            Inline::Text { text } => self.esc(text, before),
            Inline::Code { text } => {
                if text.contains("}}}") {
                    format!("##{}##", self.esc(text, ""))
                } else if self.in_cell {
                    format!("{{{{{{{}}}}}}}", text.replace('|', "~|"))
                } else {
                    format!("{{{{{{{text}}}}}}}")
                }
            }
            Inline::Math { tex } => {
                self.warn("formulas are written as their TeX in a code block: the stock XWiki has no formula macro");
                let tex = tex.trim();
                if tex.contains("}}}") {
                    format!("##{}##", self.esc(tex, ""))
                } else {
                    format!("{{{{{{${tex}$}}}}}}")
                }
            }
            Inline::Emphasis { content } => format!("//{}//", self.inline(content)),
            Inline::Strong { content } => format!("**{}**", self.inline(content)),
            Inline::Strike { content } => format!("--{}--", self.inline(content)),
            Inline::Underline { content } => format!("__{}__", self.inline(content)),
            Inline::Sub { content } => format!(",,{},,", self.inline(content)),
            Inline::Sup { content } => format!("^^{}^^", self.inline(content)),
            // `==text==` has no form in XWiki 2.1: its content (EXT-149)
            Inline::Highlight { content } => self.inline(content),
            Inline::Link { key, url, content, .. } => self.link(key.as_deref(), url.as_deref(), content),
            Inline::Embed { key, url, alt, title, width } => match self.embed(key, url.as_deref(), alt, title, *width) {
                // a video with a label: the player, a space and the label in italics, no group (XWIKI-146)
                Some((p, Some(label))) => format!("{p} //{}//", self.label_text(&label)),
                Some((p, None)) => p,
                None => {
                    self.warn("an embed of something that is not pushed is written as its text");
                    self.esc(alt, "")
                }
            },
            Inline::FootnoteRef { id } => self.footnote(id),
            // XWIKI-086, XWIKI-165: a hard break is a line end and `\\` at the start of the next line, as the editor keeps it; on one line (a cell, a list
            // item, a heading) it is `\\` alone, and a soft break a space
            Inline::LineBreak if self.flat > 0 => "\\\\".to_string(),
            Inline::LineBreak => "\n\\\\".to_string(),
            Inline::SoftBreak if self.flat > 0 => " ".to_string(),
            Inline::SoftBreak => "\n".to_string(),
            Inline::Protected { source, .. } => {
                self.warn("what has no form in XWiki 2.1 is written as its text");
                self.esc(source, "")
            }
            Inline::Unknown => {
                self.warn("a span this version does not know is left out");
                String::new()
            }
        }
    }

    /// A link to a note of the plan (`[[label>>doc:Ref]]`), a file of the plan (`[[label>>attach:name]]`) or an address; anything else is its
    /// shown text (XWIKI-035, XWIKI-001).
    fn link(&mut self, key: Option<&str>, url: Option<&str>, content: &[Inline]) -> String {
        if let Some(url) = url {
            let shown = self.inline(content);
            return format!("[[{}>>{url}]]", shown.replace("]]", "~]~]").replace(">>", "~>~>"));
        }
        let label = plain(content);
        let key = key.unwrap_or_default();
        if let Some(reference) = self.res.page(key) {
            return format!("[[{}>>doc:{reference}]]", self.label(&label));
        }
        if let Some(a) = self.attachment(key) {
            return format!("[[{}>>attach:{}]]", self.label(&label), a.name);
        }
        self.esc(&label, "")
    }

    /// The label of a link `[[label>>target]]`: what would end it is escaped, and in a cell its bars (they are text).
    fn label(&self, s: &str) -> String {
        self.esc(s, "").replace(">>", "~>~>")
    }

    fn footnote(&mut self, id: &str) -> String {
        if self.in_note {
            return String::new();
        }
        let Some(note) = self.notes.get(id).copied() else { return String::new() };
        self.in_note = true;
        let text = self.render(&note.blocks).lines().collect::<Vec<_>>().join(" ");
        self.in_note = false;
        self.footnotes = true;
        format!("{{{{footnote}}}}{text}{{{{/footnote}}}}")
    }
}

/// The label of a link `[[label>>target]]`: what would end it is escaped.
fn escape_label(s: &str) -> String {
    escape(s, false).replace(">>", "~>~>")
}

/// Plain text with what XWiki 2.1 would read as markup escaped with `~`.
pub fn escape(text: &str, cell: bool) -> String {
    let mut out = escape_after(text, "");
    if cell {
        out = out.replace('|', "~|");
    }
    out
}

/// `text` escaped as the continuation of `before`: it starts a line when `before` is empty or ends a line.
fn escape_after(text: &str, before: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        let (start, prev) = if i == 0 { (before.is_empty() || before.ends_with('\n'), before.chars().next_back()) } else { (out.is_empty() || out.ends_with('\n'), out.chars().next_back()) };
        out.push_str(&escape_char(*c, start, chars.get(i + 1).copied(), prev));
    }
    out
}

/// One character: escaped when it is the mark of a syntax by itself (`~`, a `\`, a bracket) or one of a pair (`**`, `//`, `__`, `--`, `##`,
/// `^^`, `,,`, `[[`, `{{`, `((`), or when it is the first of a line and would start a block (`=`, `*`, `>`, `|`, `;`, `:`, a number and a dot).
fn escape_char(c: char, line_start: bool, next: Option<char>, prev: Option<char>) -> String {
    let pair = matches!(c, '*' | '/' | '_' | '-' | '#' | '^' | ',' | '[' | ']' | '{' | '}' | '(' | ')') && (next == Some(c) || prev == Some(c));
    // `(%` starts the parameters of a group or of a span: only a layout writes one (XWIKI-074)
    let params = c == '(' && next == Some('%');
    let alone = matches!(c, '~' | '\\');
    let start = line_start && (matches!(c, '=' | '*' | '>' | '|' | ';' | ':' | '#') || (c.is_ascii_digit() && next == Some('.')) || (c == '-' && next == Some('-')));
    if pair || params || alone || start {
        format!("~{c}")
    } else {
        c.to_string()
    }
}
