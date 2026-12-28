//! Callouts for the exports (PDF-044, SITE-086, DOCX-021, TEX-068): a note read as the exports lay
//! it out, with the quote marks of the callouts' bodies taken off. Every line stays where it was
//! (the thesis syntax counts lines), so the head of a callout becomes an empty line and the callouts
//! are told by [`super::model::find`] on the note as it was.

use super::model::{marks_len, Callout};
use super::{palette, Kind};
use crate::markdown;

/// The rules of the default stylesheet of the site for callouts (SITE-086): the print palette, light, for each type and each of its
/// words (`tldr` as well as `abstract`), and the dark scheme of the site under `prefers-color-scheme: dark`.
pub fn site_css() -> String {
    let rules = |tokens: fn(Kind) -> palette::Tokens| -> String {
        let one = |sel: String, t: palette::Tokens| format!("{sel} {{ --callout-bar: {}; --callout-tint: {}; --callout-title: {}; }}\n", palette::hex(t.bar), palette::hex(t.tint), palette::hex(t.title));
        let mut out = one(".callout".to_string(), tokens(Kind::Note));
        for (kind, words) in super::WORDS.iter().chain([&(Kind::Group, &["group"][..])]) {
            let sel = words.iter().map(|w| format!(".callout[data-callout=\"{w}\"]")).collect::<Vec<_>>().join(", ");
            out.push_str(&one(sel, tokens(*kind)));
        }
        out
    };
    let mut css = String::from(
        "/* callouts */\n.callout { margin: 1em 0; border-left: 4px solid var(--callout-bar); border-radius: 6px; background: var(--callout-tint); }\n\
         .callout-title { display: flex; align-items: center; gap: 0.5em; padding: 0.5em 0.8em; font-weight: 600; color: var(--callout-title); }\n\
         summary.callout-title { cursor: pointer; }\n\
         .callout-icon { display: flex; flex: none; color: var(--callout-bar); }\n\
         .callout-content { padding: 0 0.8em 0.5em; }\n\
         .callout-content > :first-child { margin-top: 0; }\n\
         .callout-content > :last-child { margin-bottom: 0; }\n",
    );
    css.push_str(&rules(palette::print));
    css.push_str("@media (prefers-color-scheme: dark) {\n");
    css.push_str(&rules(palette::site_dark).lines().map(|l| format!("  {l}\n")).collect::<String>());
    css.push_str("}\n");
    css
}

/// `text` with every callout as a div of pandoc (DOCX-021): the paragraph style `Shale callout BAR on TINT level N` (the print
/// palette, N the depth from 1) holds the title in bold, then the body, a nested callout as a div inside. The word `[!type]` and
/// the fold mark are not in it, a folded callout is as open as any.
pub fn pandoc_divs(text: &str, lang: crate::thesis::Lang) -> String {
    divs(text, lang, 1)
}

fn divs(text: &str, lang: crate::thesis::Lang, level: usize) -> String {
    let found: Vec<Callout> = super::model::find(text).into_iter().filter(|c| c.depth == 0).collect();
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
        let t = palette::print(c.drawn_kind());
        let style = format!("Shale callout {} on {} level {level}", palette::hex(t.bar).trim_start_matches('#'), palette::hex(t.tint).trim_start_matches('#'));
        let inner = divs(&body_to_show(text, c), lang, level + 1);
        // a div has a blank line before it and after it
        out.push_str(&format!("\n::: {{custom-style=\"{style}\"}}\n**{}**\n\n{}\n:::\n\n", super::attendees::export_title(text, c, lang), inner.trim_end()));
        n = c.lines.end;
    }
    // the last line of `lines_with_offsets` is the empty one after the final newline, or the last line: either way one newline too many
    if out.ends_with('\n') {
        out.pop();
    }
    out
}

/// The body of `c` as an export without boxes of its own shows it: the ticks of an attendee list are marks, not tasks (EDIT-469).
pub(crate) fn body_to_show(text: &str, c: &Callout) -> String {
    let body = super::model::body(text, c).text;
    // a group block inside an attendee list is part of it
    let in_box = || super::model::find(text).iter().any(|b| b.kind == Kind::Attendees && b.lines.contains(&c.lines.start));
    let attends = c.kind == Kind::Attendees || (c.word.eq_ignore_ascii_case("group") && in_box());
    if attends {
        super::attendees::readable(&body)
    } else {
        body
    }
}

/// `text` with the marks of the callouts taken off: a line of a body loses one `>` for each callout
/// whose body holds it, the head line `> [!type] Title` of every callout is empty. A text with no
/// callout is the same text.
pub fn unquoted(text: &str, found: &[Callout]) -> String {
    if found.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for (n, (_, line)) in markdown::lines_with_offsets(text).into_iter().enumerate() {
        if found.iter().any(|c| c.lines.start == n) {
            // the head: the box is drawn from the callout, not from this line
        } else {
            let depth = found.iter().filter(|c| c.body.contains(&n)).count();
            out.push_str(&line[marks_len(line, depth)..]);
        }
        out.push('\n');
    }
    // the last line of `lines_with_offsets` is the empty one after the final newline, or the last line: either way one newline too many
    if out.ends_with('\n') {
        out.pop();
    }
    out
}
