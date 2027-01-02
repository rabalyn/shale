//! Text from a forge made safe to show (FRG-012, FRG-013, FRG-014): the one-line fields lose their control and direction-changing characters and are cut, a body
//! is made inert with `remote_text::neutralise` and drawn with Shale's own Markdown pieces. A picture alone on a line of a body is drawn as the setting "pictures from the
//! web" allows (`web_images`: a box to click while the setting is off, the picture when it is on); any other picture is a link. A link says where it really goes when the
//! pointer is on it.
//! Relative times ("12 s ago") are words of the language file.

use crate::theme;
use eframe::egui::{self, RichText, Ui};

/// The longest one-line field that is shown, in characters (the protocol's cap of a title, EXT-301).
pub const MAX_LINE: usize = 512;
/// The longest body that is shown, in bytes (the protocol's cap, EXT-301); a longer one is cut with a visible line.
pub const MAX_BODY: usize = 256 * 1024;
/// The most blocks of a body that are drawn.
const MAX_BLOCKS: usize = 1500;

/// A one-line field: control, zero-width and direction-changing characters are gone, white space is one blank, the length is capped. It cannot reorder the row it
/// is drawn in or look like another name.
pub fn line(text: &str) -> String {
    let clean = crate::remote_text::plain_name(text);
    if clean.chars().count() <= MAX_LINE {
        return clean;
    }
    let mut cut: String = clean.chars().take(MAX_LINE - 1).collect();
    cut.push('…');
    cut
}

/// A body part, in the order of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Heading(String),
    Para(String),
    Quote(String),
    Bullet(String),
    Code(String),
    Rule,
    /// A picture alone on its line: its text and its address (http or https), drawn as `web_images` allows.
    Image {
        alt: String,
        url: String,
    },
}

/// A body without what must not reach the screen: control characters but the line break and the tab, zero-width and direction-changing characters.
fn clean_body(text: &str) -> String {
    text.chars().filter(|c| !crate::opener::is_invisible(*c) && (!c.is_control() || matches!(c, '\n' | '\t'))).collect()
}

/// A text of several lines that is shown as it is (a commit message): cleaned like a body and cut at [`MAX_BODY`] bytes.
pub fn multiline(text: &str) -> String {
    let mut end = text.len().min(MAX_BODY);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    clean_body(&text[..end])
}

/// A line of text made inert: `[[` and `![[` stay text, a `file:` address is broken (the neutralise of remote text), and raw HTML stays visible as text (the
/// backslash that guards it in a note is dropped here, where nothing renders HTML). A picture `![alt](address)` becomes the link `[picture: alt](address)`: it
/// is never loaded on its own.
pub fn inert(line: &str) -> String {
    crate::remote_text::neutralise(line).replace("\\<", "<").replace("![", "[picture: ")
}

fn bullet_text(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if let Some(r) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")).or_else(|| t.strip_prefix("+ ")) {
        return Some(r);
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    (digits > 0 && digits < 10).then(|| t[digits..].strip_prefix(". ").or_else(|| t[digits..].strip_prefix(") "))).flatten()
}

fn is_rule(line: &str) -> bool {
    let t = line.trim();
    t.len() >= 3 && (t.chars().all(|c| c == '-') || t.chars().all(|c| c == '*') || t.chars().all(|c| c == '_'))
}

/// The blocks of a Markdown body: the text is cleaned and every line is made inert first, then headings, quotes, list items, code fences and rules are told
/// apart; the rest is paragraphs. At most [`MAX_BLOCKS`] blocks; the flag says that a part was left out (too many blocks or a body over [`MAX_BODY`] bytes).
pub fn blocks(body: &str) -> (Vec<Block>, bool) {
    let (body, mut cut) = if body.len() > MAX_BODY {
        let mut end = MAX_BODY;
        while !body.is_char_boundary(end) {
            end -= 1;
        }
        (&body[..end], true)
    } else {
        (body, false)
    };
    let text = clean_body(body);
    let mut out: Vec<Block> = Vec::new();
    let mut code: Option<Vec<String>> = None;
    let mut para: Vec<String> = Vec::new();
    let flush = |para: &mut Vec<String>, out: &mut Vec<Block>| {
        if !para.is_empty() {
            out.push(Block::Para(para.join("\n")));
            para.clear();
        }
    };
    for raw in text.lines() {
        if out.len() >= MAX_BLOCKS {
            cut = true;
            break;
        }
        if raw.trim_start().starts_with("```") {
            match code.take() {
                Some(lines) => out.push(Block::Code(lines.join("\n"))),
                None => {
                    flush(&mut para, &mut out);
                    code = Some(Vec::new());
                }
            }
            continue;
        }
        if let Some(lines) = code.as_mut() {
            lines.push(crate::remote_text::neutralise(raw).replace("\\<", "<"));
            continue;
        }
        if let Some(found) = crate::web_images::alone(raw) {
            flush(&mut para, &mut out);
            out.push(Block::Image { alt: line(&found.alt), url: found.url });
            continue;
        }
        let l = inert(raw);
        let t = l.trim();
        if t.is_empty() {
            flush(&mut para, &mut out);
        } else if t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') {
            flush(&mut para, &mut out);
            out.push(Block::Heading(t.trim_start_matches('#').trim().to_string()));
        } else if let Some(q) = t.strip_prefix('>') {
            flush(&mut para, &mut out);
            out.push(Block::Quote(q.trim().to_string()));
        } else if is_rule(t) {
            flush(&mut para, &mut out);
            out.push(Block::Rule);
        } else if let Some(item) = bullet_text(&l) {
            flush(&mut para, &mut out);
            out.push(Block::Bullet(item.trim().to_string()));
        } else {
            para.push(l);
        }
    }
    if let Some(lines) = code {
        out.push(Block::Code(lines.join("\n")));
    }
    flush(&mut para, &mut out);
    (out, cut)
}

/// Draws a body with Shale's Markdown pieces (links, emphasis, code). Returns the address that was clicked: the caller opens it only through `check_url`.
pub fn draw_body(ui: &mut Ui, body: &str, truncated: bool) -> Option<String> {
    let pal = theme::palette();
    let (parts, cut) = blocks(body);
    let mut clicked = None;
    for block in &parts {
        let hit = match block {
            Block::Heading(t) => {
                crate::text_select::label(ui, egui::Label::new(RichText::new(strip_marks(t)).strong().size(theme::subheading_size()).color(pal.heading)).wrap());
                None
            }
            Block::Para(t) => crate::ui_text::rich_text_hover(ui, t, 14.0, pal.text, &link_hover),
            Block::Quote(t) => hanging(ui, Marker::Bar, t, pal.quote),
            Block::Bullet(t) => hanging(ui, Marker::Bullet, t, pal.text),
            Block::Image { alt, url } => {
                draw_picture(ui, alt, url);
                None
            }
            Block::Code(t) => {
                egui::Frame::new().fill(pal.code_bg).inner_margin(egui::Margin::same(6)).show(ui, |ui| crate::text_select::label(ui, egui::Label::new(RichText::new(t).monospace().color(pal.code)).wrap()));
                None
            }
            Block::Rule => {
                ui.separator();
                None
            }
        };
        clicked = clicked.or(hit);
        ui.add_space(2.0);
    }
    if truncated || cut {
        crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr("forge-shortened")).italics().color(pal.warn)));
    }
    clicked
}

/// What stands before a block that hangs: the bar of a quote or the bullet of a list item.
enum Marker {
    Bar,
    Bullet,
}

/// Place the marker beside a vertical layout so the text wraps within the remaining width.
fn hanging(ui: &mut Ui, marker: Marker, text: &str, color: egui::Color32) -> Option<String> {
    ui.horizontal_top(|ui| {
        // (the bar of a quote is a drawing; a bullet is text of the list and is copied with it)
        match marker {
            Marker::Bar => drop(ui.add(egui::Label::new(RichText::new("▎").color(color)).selectable(false))),
            Marker::Bullet => drop(crate::text_select::label(ui, egui::Label::new("•"))),
        }
        ui.vertical(|ui| crate::ui_text::rich_text_hover(ui, text, 14.0, color, &link_hover)).inner
    })
    .inner
}

/// What the pointer on a link of a forge text says: the real host it goes to, so that a label cannot pass for another address; an address that `check_url` refuses (and
/// that is therefore never opened) says so.
pub fn link_hover(url: &str) -> String {
    match crate::opener::check_url(url) {
        Ok(checked) => crate::i18n::tr_args("forge-link-host", &[("host", crate::http_curl::host_of(&checked).as_str())]),
        Err(_) => crate::i18n::tr_args("forge-link-refused", &[("address", line(url).chars().take(80).collect::<String>().as_str())]),
    }
}

/// A picture alone on a line of a body, as the setting "pictures from the web" allows (CFG-089, `web_images`): with the setting off it is a box that says where the picture
/// would come from and a click loads that one; with it on the picture loads when it is shown. The window never waits for it.
fn draw_picture(ui: &mut Ui, alt: &str, url: &str) {
    let pal = theme::palette();
    let host = crate::web_images::host_of(url);
    match crate::web_images::look(ui.ctx(), url) {
        crate::web_images::Web::Click => {
            let words = if alt.is_empty() { crate::i18n::tr_args("forge-picture-click", &[("host", host.as_str())]) } else { crate::i18n::tr_args("forge-picture-click-alt", &[("host", host.as_str()), ("alt", alt)]) };
            if crate::clickable::pointer(ui.button(words).on_hover_text(link_hover(url))).clicked() {
                crate::web_images::allow(ui.ctx(), url);
            }
        }
        crate::web_images::Web::Loading => {
            crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr_args("forge-picture-loading", &[("host", host.as_str())])).color(pal.muted)));
        }
        crate::web_images::Web::Failed(why) => {
            crate::text_select::label(ui, egui::Label::new(RichText::new(why).color(pal.warn)));
        }
        crate::web_images::Web::Ready(file) => match crate::media::picture(ui.ctx(), &file) {
            crate::media::look::Pic::Ready(tex) => {
                let size = crate::embed_size::picture_asked(tex.size_vec2(), None, None, ui.available_width());
                ui.add(egui::Image::new((tex.id(), size)));
            }
            crate::media::look::Pic::Loading(_) => {
                crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr_args("forge-picture-loading", &[("host", host.as_str())])).color(pal.muted)));
            }
            crate::media::look::Pic::Broken => {
                crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr("forge-picture-broken")).color(pal.warn)));
            }
        },
    }
}

/// A heading's text without the emphasis marks of its own (the heading is drawn strong already).
fn strip_marks(text: &str) -> String {
    text.replace("**", "").replace("__", "")
}

/// How long ago `then` was at `now` (seconds since 1970), in words of the language: "12 seconds ago". A time that is not known (0) or is in the future reads "just now".
pub fn ago(now: i64, then: i64) -> String {
    if then <= 0 {
        return String::new();
    }
    let s = (now - then).max(0);
    match s {
        0..=4 => crate::i18n::tr("forge-ago-now"),
        5..=59 => crate::i18n::tr_count("forge-ago-seconds", s as usize),
        60..=3599 => crate::i18n::tr_count("forge-ago-minutes", (s / 60) as usize),
        3600..=86_399 => crate::i18n::tr_count("forge-ago-hours", (s / 3600) as usize),
        _ => crate::i18n::tr_count("forge-ago-days", (s / 86_400) as usize),
    }
}
