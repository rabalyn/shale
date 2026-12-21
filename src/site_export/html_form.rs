//! A link or a picture of a note, written for the place it stands in (SITE-104, #1462). Goldmark reads Markdown in a paragraph
//! and **none** in an HTML block, so the same link is `[text](/n/)` in the one and an `<a>` in the other. The `<a>` and the
//! `<img>` of a block are written by the theme (the shortcode `shale-html`, which uses the partials of the render hooks, so the
//! address check, the base path of the site, the sizes, the players, the formulas and the drawings are written once); here the
//! shortcode is built, from one argument that no text of a note can break out of: the base64 of the JSON of what to show.

use super::body::{embed, escape};
use crate::markdown::html_raw::Raw;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

/// What stands for one link, where it is not yet known which way it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    /// a link to a page or a file: its address and its text; `markdown` says the text is Markdown (the label of `[text](note.md)`), not plain;
    /// `mark` is what the exporter tells the partial `shale-link.html` in the title (the colours of a person, PPL-020), empty for no mark
    Link { dest: String, text: String, markdown: bool, mark: String },
    /// an embed: its alt text (plain), its address and the parts of how it is shown (`width=300`, `player=audio`; see the partial `shale-embed.html`)
    Embed { alt: String, url: String, parts: Vec<String> },
    /// the text of a link that is not written; `markdown` as above
    Text { text: String, markdown: bool },
    /// a media file that cannot be had on this computer
    Missing { name: String },
}

/// What a piece is in an HTML block.
#[derive(Debug, PartialEq, Eq)]
pub enum Html {
    /// HTML text, ready
    Text(String),
    /// a shortcode of the theme, to be put in after the text is made safe against shortcodes
    Short(String),
}

/// `s` as the text of an HTML element or an attribute value, in quotes of either kind.
pub fn html_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The shortcode of the theme that writes `what`: its one argument is base64, which has no quote, no brace and no `>`.
fn shortcode(what: &Value) -> String {
    named_shortcode("shale-html", what)
}

fn named_shortcode(name: &str, what: &Value) -> String {
    format!("{{{{< {name} \"{}\" >}}}}", crate::encoding::base64_encode(what.to_string().as_bytes()))
}

/// The shortcode of the theme that writes the address of the site `dest` (a path that starts with `/`) for an attribute of a raw tag, below the path the site is
/// served from (SITE-107): `{{< shale-url "BASE64" >}}`, the base64 of the JSON `{"dest": …}`, which has no quote, no brace and no `>`.
pub(super) fn url_shortcode(dest: &str) -> String {
    named_shortcode("shale-url", &json!({"dest": dest}))
}

impl Piece {
    /// The Markdown that stands for the piece in a paragraph.
    pub fn markdown(&self) -> String {
        let label = |text: &str, markdown: bool| if markdown { text.to_string() } else { escape(text) };
        match self {
            Piece::Link { dest, text, markdown, mark } if mark.is_empty() => format!("[{}]({dest})", label(text, *markdown)),
            Piece::Link { dest, text, markdown, mark } => format!("[{}]({dest} \"{mark}\")", label(text, *markdown)),
            Piece::Embed { alt, url, parts } => embed(alt, url, parts),
            Piece::Text { text, markdown } => label(text, *markdown),
            Piece::Missing { name } => format!("*(media not available: {})*", escape(name)),
        }
    }

    /// The HTML that stands for the piece in an HTML block. `tag` is what the note wrote when the piece is an `<img>` tag: its
    /// alt text, title, sizes and the few attributes that cannot run or load anything are kept.
    pub fn html(&self, tag: Option<&ImgAttrs>) -> Html {
        match self {
            Piece::Link { dest, text, mark, .. } if mark.is_empty() => Html::Short(shortcode(&json!({"k": "a", "dest": dest, "text": text}))),
            Piece::Link { dest, text, mark, .. } => Html::Short(shortcode(&json!({"k": "a", "dest": dest, "text": text, "title": mark}))),
            Piece::Embed { alt, url, parts } => {
                let mut what = Map::new();
                what.insert("k".into(), json!("img"));
                what.insert("dest".into(), json!(url));
                what.insert("parts".into(), json!(parts.join(";")));
                what.insert("alt".into(), json!(tag.and_then(|t| t.alt.as_deref()).unwrap_or(alt)));
                if let Some(t) = tag {
                    what.extend(t.title.iter().map(|v| ("title".to_string(), json!(v))));
                    let kept = t.kept();
                    if !kept.is_empty() {
                        what.insert("attrs".into(), Value::Object(kept));
                    }
                }
                Html::Short(shortcode(&Value::Object(what)))
            }
            Piece::Text { text, .. } => Html::Text(html_text(text)),
            Piece::Missing { name } => Html::Text(format!("<em>(media not available: {})</em>", html_text(name))),
        }
    }
}

/// What an `<img>` tag of a note says that a page keeps. The tag is replaced by the theme's picture (the address is the site's
/// own), so an attribute stays only when it can neither run nor load anything: the text of `alt` and `title`, the sizes, a class
/// (names only), `align` (one of its words) and a `style` of plain declarations (no function, no escape, no quote). Everything
/// else (`onerror` and the other `on…`, `src`, `srcset`, `sizes`, `loading`, `id`, `data-…`) is dropped, as it always was.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImgAttrs {
    pub alt: Option<String>,
    pub title: Option<String>,
    pub width: Option<String>,
    pub height: Option<String>,
    pub class: Option<String>,
    pub align: Option<String>,
    pub style: Option<String>,
}

fn attr_text(tag: &str, name: &str) -> Option<String> {
    crate::markdown::html_attr(tag, name).map(|(_, v)| crate::html_markdown::decode_entities(v.trim())).filter(|v| !v.is_empty())
}

/// A size as a person writes it in HTML: digits, and `px` or `%`.
fn size(v: &str) -> Option<String> {
    let digits = v.trim_end_matches("px").trim_end_matches('%');
    let ok = !digits.is_empty() && digits.len() <= 5 && digits.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| if v.ends_with('%') { v.to_string() } else { digits.to_string() })
}

/// The attributes of the `<img>` tag `tag` that a page keeps.
pub fn img_attrs(tag: &str) -> ImgAttrs {
    let plain = |v: String, ok: &dyn Fn(char) -> bool| v.chars().all(ok).then_some(v);
    ImgAttrs {
        alt: attr_text(tag, "alt"),
        title: attr_text(tag, "title"),
        width: attr_text(tag, "width").and_then(|v| size(&v)),
        height: attr_text(tag, "height").and_then(|v| size(&v)),
        class: attr_text(tag, "class").and_then(|v| plain(v, &|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '-'))),
        align: attr_text(tag, "align").map(|v| v.to_ascii_lowercase()).filter(|v| ["left", "right", "center", "middle", "top", "bottom"].contains(&v.as_str())),
        style: attr_text(tag, "style").filter(|v| v.len() <= 200).and_then(|v| plain(v, &|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | ':' | ';' | '.' | ',' | '%' | '#' | '-'))),
    }
}

impl ImgAttrs {
    /// The attributes that go to the theme besides `alt` and `title`.
    fn kept(&self) -> Map<String, Value> {
        let all = [("width", &self.width), ("height", &self.height), ("class", &self.class), ("align", &self.align), ("style", &self.style)];
        all.into_iter().filter_map(|(k, v)| v.as_ref().map(|v| (k.to_string(), json!(v)))).collect()
    }
}

/// What a note's text holds that is put in after the text is made safe against shortcodes: a shortcode of the theme, or the
/// Markdown of an embed whose place is not known until the HTML blocks are. A marker stands for it in the text, a character that
/// Unicode keeps out of all text (a noncharacter, U+FDD0 and up) and that is not in the note, with the number of the item between two
/// of them. What is written into the text from elsewhere (the title of another note) goes through [`Late::clean`] first.
pub struct Late {
    mark: char,
    items: Vec<Item>,
}

enum Item {
    Done(String),
    Embed(Piece),
}

impl Late {
    /// A store for the text `text`: the marker is a character `text` does not have.
    pub fn new(text: &str) -> Late {
        let used: BTreeSet<char> = text.chars().filter(|c| *c >= '\u{E000}').collect();
        let mark = ('\u{FDD0}'..='\u{FDEF}').chain('\u{E000}'..='\u{F8FF}').find(|c| !used.contains(c)).unwrap_or('\u{FDD0}');
        Late { mark, items: Vec::new() }
    }

    /// `text` without the marker character, for text that is not of the note: one marker too many would shift all that follow.
    pub fn clean(&self, text: String) -> String {
        if text.contains(self.mark) {
            text.replace(self.mark, "")
        } else {
            text
        }
    }

    /// Whether `text` holds a marker: what an edit of the store wrote is in it.
    pub fn marks(&self, text: &str) -> bool {
        text.contains(self.mark)
    }

    fn put(&mut self, item: Item) -> String {
        self.items.push(item);
        format!("{m}{}{m}", self.items.len() - 1, m = self.mark)
    }

    /// The marker for text that is put in as it is.
    pub fn done(&mut self, text: String) -> String {
        self.put(Item::Done(text))
    }

    /// The marker for an embed that is written as Markdown or as HTML where the marker stands (see [`Late::resolve`]).
    pub fn embed(&mut self, piece: Piece) -> String {
        self.put(Item::Embed(piece))
    }

    /// Say, for every embed marker of `text`, how it is written: as HTML where `in_block` says the place is in an HTML block, else as Markdown.
    pub fn resolve(&mut self, text: &str, in_block: &dyn Fn(usize) -> bool) {
        let step = self.mark.len_utf8();
        let mut at = 0;
        while let Some(rel) = text[at..].find(self.mark) {
            let start = at + rel;
            let Some(len) = text[start + step..].find(self.mark) else { break };
            let number = text[start + step..start + step + len].parse::<usize>().ok();
            at = start + step + len + step;
            let Some(item) = number.and_then(|n| self.items.get_mut(n)) else { continue };
            let done = match &*item {
                Item::Embed(piece) => Some(match piece.html(None) {
                    Html::Short(code) if in_block(start) => code,
                    _ => super::body::neutralize_shortcodes(&piece.markdown()),
                }),
                Item::Done(_) => None,
            };
            if let Some(done) = done {
                *item = Item::Done(done);
            }
        }
    }

    /// `text` with every marker written out; what is between them is made safe against shortcodes.
    pub fn assemble(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for (i, part) in text.split(self.mark).enumerate() {
            if i % 2 == 0 {
                out.push_str(&super::body::neutralize_shortcodes(part));
            } else if let Some(Item::Done(done)) = part.parse::<usize>().ok().and_then(|n| self.items.get(n)) {
                out.push_str(done);
            }
        }
        out
    }
}

/// Where in a text a link is written which way (SITE-104).
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Form {
    /// Markdown: a paragraph
    Markdown,
    /// HTML: Goldmark reads no Markdown here
    Html,
    /// the words of the link alone (its alias, else its target), where nothing can be a link: in a tag, a comment, the text of
    /// `<script>`, `<style>` or `<textarea>`. Never the link as typed: the target of `[[Private/Plan|the plan]]` is not to be published.
    Words,
    /// as it is: a picture tag in such a place
    Leave,
}

/// The form a link at `at` is written in. A picture tag (`img_tag`) is replaced as a whole wherever it is a tag of its own, in
/// the form of the place; any other link is its words inside a tag or a text-only place (a title, a script).
pub fn form_at(raw: &Raw, at: usize, img_tag: bool) -> Form {
    if raw.in_literal(at) {
        return if img_tag { Form::Leave } else { Form::Words };
    }
    let in_block = raw.block_at(at).is_some();
    if img_tag {
        return match raw.tag_at(at) {
            Some(tag) if tag.start != at => Form::Leave,
            _ if in_block => Form::Html,
            _ => Form::Markdown,
        };
    }
    if raw.tag_at(at).is_some() {
        Form::Words
    } else if in_block {
        Form::Html
    } else {
        Form::Markdown
    }
}
