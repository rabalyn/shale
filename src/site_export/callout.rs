//! Callouts on the site (SITE-086, #730): a callout is written as the HTML Obsidian Publish makes
//! (`callout`, `data-callout`, `callout-title`, `callout-content`) around its body, which stays Markdown
//! for Hugo (blank lines around it); a callout with a fold mark is a `<details>`.

use crate::callout::model::{body, find, Callout};
use crate::callout::{icons, Fold};
use crate::markdown;
use crate::thesis::Lang;

/// `text` with every callout as HTML. A text with no callout is the same text.
pub fn expand(text: &str, lang: Lang) -> String {
    let found: Vec<Callout> = find(text).into_iter().filter(|c| c.depth == 0).collect();
    if found.is_empty() {
        return text.to_string();
    }
    let lines = markdown::lines_with_offsets(text);
    let mut out = String::with_capacity(text.len() * 2);
    let mut n = 0;
    while n < lines.len() {
        let Some(c) = found.iter().find(|c| c.lines.start == n) else {
            out.push_str(lines[n].1);
            out.push('\n');
            n += 1;
            continue;
        };
        out.push_str(&html(c, &expand(&body(text, c).text, lang), lang));
        n = c.lines.end;
    }
    // the last line of `lines_with_offsets` is the empty one after the final newline, or the last line: either way one newline too many
    if out.ends_with('\n') {
        out.pop();
    }
    out
}

/// The HTML of one callout with its body (already expanded).
fn html(c: &Callout, inner: &str, lang: Lang) -> String {
    let kind = c.drawn_kind();
    let shape = kind.shape();
    let word = esc(&c.word);
    let title = format!(
        "<div class=\"callout-icon\"><svg viewBox=\"0 0 {g} {g}\" width=\"18\" height=\"18\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"{w}\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"{d}\"/></svg></div><div class=\"callout-title-inner\">{t}</div>",
        g = icons::GRID,
        w = icons::STROKE,
        d = icons::path(shape),
        // (a tag with an address in the title would be shown as characters, with the address in them: SITE-107)
        t = esc(&super::html_addr::without_address_tags(&c.shown_title(lang))),
    );
    let mut out = match c.fold {
        None => format!("<div class=\"callout\" data-callout=\"{word}\">\n<div class=\"callout-title\">{title}</div>\n<div class=\"callout-content\">\n"),
        Some(f) => {
            let (mark, open) = if f == Fold::Open { ("+", " open") } else { ("-", "") };
            format!("<details class=\"callout\" data-callout=\"{word}\" data-callout-fold=\"{mark}\"{open}>\n<summary class=\"callout-title\">{title}</summary>\n<div class=\"callout-content\">\n")
        }
    };
    if !inner.trim().is_empty() {
        out.push('\n');
        out.push_str(inner.trim_end());
        out.push_str("\n\n");
    }
    out.push_str("</div>\n");
    out.push_str(if c.fold.is_some() { "</details>\n" } else { "</div>\n" });
    out
}

/// HTML text: the title of a callout is not Markdown on the page.
fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
