//! Text helpers of the host's UI (EXT-073, #1044): Shale draws all UI, so the shaping of a line of
//! text for a label, a post's links and opening a web address live in the core and not in a source,
//! which would make one source use another.

use crate::theme;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Color32, Sense, Stroke, Ui};

/// A line of at most `n` characters: all white space becomes one space, and a longer text is cut
/// and ends in "…".
pub(crate) fn short(s: &str, n: usize) -> String {
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > n {
        format!("{}…", one.chars().take(n).collect::<String>().trim_end())
    } else {
        one
    }
}

/// Open a web address in the browser, only if it is http(s) (the address came from a server).
pub(crate) fn open_web(url: &str) {
    let l = url.trim().to_ascii_lowercase();
    if l.starts_with("https://") || l.starts_with("http://") {
        if let Err(e) = crate::opener::open_url(url.trim()) {
            eprintln!("could not open {url}: {e}");
        }
    }
}

/// The text of a post as pieces: plain text and `[label](address)` links (also bare addresses).
pub(crate) fn segments(md: &str) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = vec![];
    let mut plain = String::new();
    let flush = |plain: &mut String, out: &mut Vec<(String, Option<String>)>| {
        if plain.is_empty() {
            return;
        }
        // bare addresses inside the plain text become links too
        let mut word = String::new();
        let mut text = String::new();
        let push_word = |word: &mut String, text: &mut String, out: &mut Vec<(String, Option<String>)>| {
            if word.starts_with("https://") || word.starts_with("http://") {
                if !text.is_empty() {
                    out.push((std::mem::take(text), None));
                }
                let trimmed = word.trim_end_matches(['.', ',', ')', ';', '!', '?']).to_string();
                let tail = word[trimmed.len()..].to_string();
                out.push((trimmed.clone(), Some(trimmed)));
                text.push_str(&tail);
            } else {
                text.push_str(word);
            }
            word.clear();
        };
        for c in plain.chars() {
            if c.is_whitespace() {
                push_word(&mut word, &mut text, out);
                text.push(c);
            } else {
                word.push(c);
            }
        }
        push_word(&mut word, &mut text, out);
        if !text.is_empty() {
            out.push((text, None));
        }
        plain.clear();
    };
    let mut rest = md;
    while let Some(p) = rest.find('[') {
        plain.push_str(&rest[..p]);
        let after = &rest[p + 1..];
        // the first unescaped "](" of this line
        let mut close = None;
        let b = after.as_bytes();
        let mut i = 0;
        while i + 1 < b.len() && b[i] != b'\n' {
            if b[i] == b'\\' {
                i += 2;
                continue;
            }
            if b[i] == b']' && b[i + 1] == b'(' {
                close = Some(i);
                break;
            }
            i += 1;
        }
        if let Some(close) = close {
            if let Some(end) = after[close + 2..].find(')') {
                flush(&mut plain, &mut out);
                let label = after[..close].replace("\\[", "[").replace("\\]", "]");
                out.push((label, Some(after[close + 2..close + 2 + end].to_string())));
                rest = &after[close + 2 + end + 1..];
                continue;
            }
        }
        plain.push('[');
        rest = after;
    }
    plain.push_str(rest);
    flush(&mut plain, &mut out);
    out
}

/// A wrapped paragraph with clickable links. Returns the address that was clicked.
pub(crate) fn rich_text(ui: &mut Ui, md: &str, size: f32, color: Color32) -> Option<String> {
    rich_text_with(ui, md, size, color, None, false)
}

/// [`rich_text`] for a cell of a table that is not the last of its row: what is copied has a tab behind it (TXT-004).
pub(crate) fn rich_text_cell(ui: &mut Ui, md: &str, size: f32, color: Color32) -> Option<String> {
    rich_text_with(ui, md, size, color, None, true)
}

/// Like [`rich_text`], and while the pointer is on a link `hover` says where it goes (the words of a tooltip made from the address of the link).
pub(crate) fn rich_text_hover(ui: &mut Ui, md: &str, size: f32, color: Color32, hover: &dyn Fn(&str) -> String) -> Option<String> {
    rich_text_with(ui, md, size, color, Some(hover), false)
}

fn rich_text_with(ui: &mut Ui, md: &str, size: f32, color: Color32, hover: Option<&dyn Fn(&str) -> String>, cell: bool) -> Option<String> {
    let parts = segments(md);
    let pal = theme::palette();
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    let mut ranges: Vec<(usize, usize, String)> = vec![];
    let mut at = 0;
    for (text, link) in &parts {
        // emphasis inside a piece (SOC-080); the markers are not drawn, so the link ranges count the drawn text
        let mut drawn = 0;
        for (run, style) in crate::html_markdown::styled(text) {
            let mut fmt = match link {
                Some(_) => TextFormat { font_id: crate::fonts::font(size), color: pal.link, underline: Stroke::new(1.0, pal.link.gamma_multiply(0.6)), ..Default::default() },
                None => TextFormat { font_id: crate::fonts::font(size), color, ..Default::default() },
            };
            fmt.italics = style.italic;
            if style.bold {
                let bold = crate::fonts::styled(true, style.italic);
                // code stays monospace, so only the colour can say that it is bold
                if link.is_none() && (style.code || !crate::fonts::is_shale_bold(&bold.family)) {
                    fmt.color = pal.text_strong;
                }
                fmt.italics = bold.fake_italic;
                fmt.font_id.family = bold.family;
            }
            if style.strike {
                fmt.strikethrough = Stroke::new(1.0, fmt.color);
            }
            if style.code {
                fmt.font_id = egui::FontId::monospace(size * 0.95);
                fmt.italics = style.italic;
                fmt.background = pal.code_bg;
            }
            drawn += run.chars().count();
            job.append(&run, 0.0, fmt);
        }
        if let Some(u) = link {
            ranges.push((at, at + drawn, u.clone()));
        }
        at += drawn;
    }
    let sense = crate::text_select::sense(ui, Sense::click());
    let (pos, galley, resp) = egui::Label::new(job).sense(sense).layout_in_ui(ui);
    let shown = if cell { crate::text_select::cell_tail(&galley, ui.ctx()) } else { galley.clone() };
    crate::text_select::paint(ui, &resp, pos, shown.clone(), color);
    crate::text_select::spots(ui.ctx(), &shown, pos, || ranges.iter().map(|r| r.0));
    let hit = |p: egui::Pos2| {
        let i = galley.cursor_from_pos(p - pos).index.0;
        ranges.iter().find(|(a, b, _)| i >= *a && i < *b).map(|r| r.2.clone())
    };
    if let Some(url) = resp.hover_pos().and_then(&hit) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if let Some(words) = hover {
            let _tip = resp.clone().on_hover_text(words(&url));
        }
    }
    if resp.clicked() {
        return resp.interact_pointer_pos().and_then(hit);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{segments, short};

    // spec: SOC-008, EXT-073
    #[test]
    fn post_text_becomes_pieces_with_links() {
        let s = segments("Hi [@ada](https://x.org/@ada), see https://e.com/a. [docs \\[v2\\]](https://d.org/) and [not a link");
        let text: String = s.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(text, "Hi @ada, see https://e.com/a. docs [v2] and [not a link");
        let links: Vec<(&str, &str)> = s.iter().filter_map(|(t, u)| u.as_deref().map(|u| (t.as_str(), u))).collect();
        assert_eq!(links, [("@ada", "https://x.org/@ada"), ("https://e.com/a", "https://e.com/a"), ("docs [v2]", "https://d.org/")]);
        assert_eq!(segments("plain\nlines"), [("plain\nlines".to_string(), None)]);
        assert!(segments("").is_empty());
    }

    // spec: EXT-073
    #[test]
    fn short_joins_white_space_and_cuts_with_an_ellipsis() {
        assert_eq!(short("a  b\n c", 10), "a b c");
        assert_eq!(short("abcdef ghi", 6), "abcdef…");
        assert_eq!(short("abc def", 4), "abc…");
    }
}
