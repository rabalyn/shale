//! One owned section of a layout note (EXT-096, EXT-097 c, EXT-100): its text as the host renders it from the add-on's
//! parts, and the compare that says whether a section is the same as the note's (`core` and `without_inline_files` of
//! today's `zammad/note.rs`).

use super::LayoutExt;
use crate::html_markdown::document::{body_to_markdown, Inline};
use shale_source_protocol::{LayoutProposal, LayoutSection, NoteLayout};
use std::collections::HashMap;

/// How the link of a file that was not downloaded starts (ZAM-053, EXT-101).
pub const NOT_DOWNLOADED: &str = "Not downloaded: ";
/// The text of the link back to the source in the line of a file that was not downloaded.
pub const OPEN_IN_SOURCE: &str = "[open in Zammad]";
/// How the line of a section's block starts that says its body is a callout of this word (EXT-096). The host writes it, after the add-on's lines; a section
/// without it (a note of an earlier Shale) has its body as it is.
pub const CALLOUT_LINE: &str = "callout:";

/// What became of the files of a proposal: by key, the Markdown that stands for the file (an embed, a link, the line of a
/// `too_big` file), or `None` for a file that is left out (a repeated logo, a file the source does not give).
#[derive(Debug, Default, Clone)]
pub struct Resolved {
    pub by_key: HashMap<String, Option<String>>,
}

/// The size as the line of a file that was not downloaded shows it.
pub fn megabytes(size: u64) -> String {
    format!("{:.1} MB", size as f64 / 1_000_000.0)
}

/// The line of a file that was not downloaded: `Not downloaded: <name>, <size> MB, [open in Zammad](<address>)`.
pub fn not_downloaded(name: &str, size: u64, url: &str) -> String {
    format!("{NOT_DOWNLOADED}{name}, {}, {OPEN_IN_SOURCE}({url})", megabytes(size))
}

/// The body of a section with the two lines that would confuse the structure of the note made harmless: the person's
/// heading (it would end the add-on's part) and a line that opens an owned block.
fn harmless(layout: &NoteLayout, body: &str) -> String {
    let (person, fence) = (layout.person_heading.trim_end(), layout.fence());
    body.lines().map(|l| if l.trim_end() == person || l.starts_with(&fence) { format!("\\{l}") } else { l.to_string() }).collect::<Vec<_>>().join("\n")
}

struct FileSlot<'a> {
    key: &'a str,
    content_id: &'a str,
    url_tail: &'a str,
}

fn token(i: usize) -> String {
    format!("\u{e000}{i}\u{e001}")
}

/// A text with a quote mark before every line, a blank line too, so that nothing in it can end the quote.
fn quoted(text: &str) -> String {
    text.split('\n').map(|l| if l.trim().is_empty() { ">".to_string() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n")
}

/// The Markdown of one section: `## <n>. <heading>`, the fenced block, the body, then the lines of the files that are not
/// in the body (EXT-096). With a callout, the body and those lines are quoted below `> [!<word>] <title>`. `resolved` says what each file came to; a file not in it stands for nothing.
pub fn render(layout: &NoteLayout, n: usize, sec: &LayoutSection, proposal: &LayoutProposal, resolved: &Resolved) -> String {
    let slots: Vec<FileSlot> = proposal
        .files
        .iter()
        .filter(|f| f.section == sec.id)
        .map(|f| FileSlot { key: &f.key, content_id: f.content_id.as_deref().unwrap_or(""), url_tail: f.url_tail.as_deref().unwrap_or("") })
        .chain(proposal.too_big.iter().filter(|t| t.section == sec.id).map(|t| FileSlot { key: &t.key, content_id: "", url_tail: "" }))
        .collect();
    let md_of = |i: usize| resolved.by_key.get(slots[i].key).cloned().flatten();
    let inline: Vec<Inline> = (0..slots.len()).map(|i| Inline { content_id: slots[i].content_id.to_string(), url_tail: slots[i].url_tail.to_string(), md: md_of(i) }).collect();
    // `{{file:<key>}}` stands for the file's link: a token that passes the converter untouched, replaced afterwards
    let mut text = crate::remote_text::replace_controls(&sec.body.text).into_owned();
    for (i, slot) in slots.iter().enumerate() {
        text = text.replace(&format!("{{{{file:{}}}}}", slot.key), &token(i));
    }
    let converted = body_to_markdown(&text, &sec.body.kind, &inline);
    let mut used = converted.used;
    let mut body = converted.text;
    let mut left_out = false;
    for i in 0..slots.len() {
        let tok = token(i);
        if body.contains(&tok) {
            used.push(i);
            match md_of(i) {
                Some(md) => body = body.replace(&tok, &md),
                None => {
                    left_out = true;
                    body = drop_token(&body, &tok);
                }
            }
        }
    }
    if left_out {
        // a line that only held a file that is left out leaves nothing
        body = tidy(&body);
    }
    // control characters go before the lines are looked at, so that a form feed made into a line break is looked at too (EXT-492; a
    // character reference of HTML may have made one)
    let body = crate::remote_text::replace_controls(&body).into_owned();
    // (a lone `\r` ends a line for the reader of the note: every line end is `\n` before the lines are looked at or quoted)
    let body = harmless(layout, &if sec.callout.is_some() { crate::own::canon::unix(&body) } else { body });
    let mut block: Vec<String> = sec.block.iter().map(|l| crate::remote_text::one_line_controls(l)).collect();
    block.extend(sec.callout.as_ref().map(|c| format!("{CALLOUT_LINE} {}", c.word)));
    let mut out = format!("## {n}. {}\n\n{}\n{}\n```", super::safe::heading(&sec.heading), layout.fence(), block.join("\n"));
    let lines: Vec<String> = (0..slots.len()).filter(|i| !used.contains(i)).filter_map(|i| md_of(i).map(|md| format!("- {}", crate::remote_text::one_line_controls(&md)))).collect();
    let body = if body.trim().is_empty() { String::new() } else { body };
    let parts: Vec<String> = [body, lines.join("\n")].into_iter().filter(|p| !p.is_empty()).collect();
    match &sec.callout {
        Some(c) => {
            out.push_str(&format!("\n\n> [!{}] {}", c.word, super::safe::heading(&c.title)));
            let content = crate::own::canon::trim_blank_edges(&parts.join("\n\n"));
            if !content.is_empty() {
                out.push_str(&format!("\n{}", quoted(&content)));
            }
        }
        None => parts.iter().for_each(|p| out.push_str(&format!("\n\n{p}"))),
    }
    out
}

/// `text` without `tok`; the space that followed it goes too when it stood at the start of a line or after a space.
fn drop_token(text: &str, tok: &str) -> String {
    let mut out = text.to_string();
    while let Some(at) = out.find(tok) {
        let (before, after) = (&out[..at], &out[at + tok.len()..]);
        let after = if before.is_empty() || before.ends_with(['\n', ' ']) { after.trim_start_matches(' ') } else { after };
        out = format!("{before}{after}");
    }
    out
}

/// Blank lines that a left-out file leaves are collapsed, and a line that holds nothing but spaces is empty.
fn tidy(text: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for l in text.lines().map(str::trim_end) {
        if !(l.is_empty() && lines.last().is_none_or(|p| p.is_empty())) {
            lines.push(l);
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}

/// Whether a line is the line of a file below a section's body: a bullet that starts with a link or embed of a file of the
/// vault (not an address) or with "Not downloaded".
fn is_file_line(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("- ") else { return false };
    if rest.starts_with("![[") || rest.starts_with("[[") || rest.starts_with(NOT_DOWNLOADED) {
        return true;
    }
    markdown_file_link(rest).is_some()
}

/// The length of a Markdown link or embed (`[text](target)`, `![text](<target>)`) at the start of `s` whose target is a
/// file of the vault, not an address.
fn markdown_file_link(s: &str) -> Option<usize> {
    let s0 = s;
    let s = s.strip_prefix('!').unwrap_or(s);
    let body = s.strip_prefix('[')?;
    let close = body.find("](")?;
    if body[..close].contains(['[', ']', '\n']) {
        return None;
    }
    let after = &body[close + 2..];
    let end = if let Some(a) = after.strip_prefix('<') { a.find(">)").map(|e| e + 3)? } else { after.find(')').map(|e| e + 1)? };
    let target = after.trim_start_matches('<');
    let target = &target[..target.find(['>', ')']).unwrap_or(target.len())];
    if target.is_empty() || target.contains("://") || target.starts_with("mailto:") {
        return None;
    }
    Some(s0.len() - s.len() + 1 + close + 2 + end)
}

/// The compare form of a section written as a callout: the quote marks of the callout are taken off the lines that carry them exactly as the host writes
/// them, after a blank line, so that the files in it are found as in a section without one. The head line and whatever follows the quote stay as they are,
/// so a change of them counts. `lines` is the section without its heading; `word` is what its block says.
fn unquoted<'a>(lines: Vec<&'a str>, fence: &str, word: &str) -> Vec<&'a str> {
    let head = format!("> [!{word}]");
    let Some(open) = lines.iter().position(|l| l.starts_with(fence)) else { return lines };
    let Some(close) = lines[open + 1..].iter().position(|l| l.starts_with("```")).map(|c| open + 1 + c) else { return lines };
    let Some(at) = lines[close + 1..].iter().position(|l| !l.trim().is_empty()).map(|a| close + 1 + a).filter(|&a| lines[a].starts_with(&head)) else { return lines };
    let mut out = lines[..=at].to_vec();
    out.push("");
    let mut rest = at + 1;
    while let Some(l) = lines.get(rest).and_then(|l| l.strip_prefix("> ").or_else(|| (l.trim_end() == ">").then_some(""))) {
        out.push(l);
        rest += 1;
    }
    out.extend_from_slice(&lines[rest..]);
    out
}

/// A section without its heading, the volatile lines of its block (`attachments:`), the quote marks of its callout and the lines of the files that
/// follow the body: what says whether the section is the same (ZAM-037).
pub fn core(layout: &NoteLayout, section_text: &str) -> String {
    let fence = layout.fence();
    let (mut out, mut in_block, mut callout) = (Vec::new(), false, None);
    for (i, l) in section_text.lines().enumerate() {
        if i == 0 {
            continue;
        }
        if l.starts_with(&fence) {
            in_block = true;
        } else if in_block && l.starts_with("```") {
            in_block = false;
        } else if in_block && layout.is_volatile_line(l) {
            continue;
        } else if in_block {
            callout = callout.or_else(|| l.strip_prefix(CALLOUT_LINE).map(str::trim));
        }
        out.push(l);
    }
    if let Some(word) = callout {
        out = unquoted(out, &fence, word);
    }
    // the lines of the files follow the body after a blank line
    let run = out.iter().rev().take_while(|l| is_file_line(l)).count();
    if run > 0 && out.len() > run && out[out.len() - run - 1].is_empty() {
        out.truncate(out.len() - run - 1);
    }
    without_inline_files(&out.join("\n"))
}

/// A text without the files that stand in it (ZAM-058): the `![[...]]` and `[[...]]` embeds, the Markdown links of files
/// of the vault and the "Not downloaded" links, and the blank lines they leave collapsed. The files of a picture are not
/// compared, like the list below the body, so a body that is made without them is the same text.
pub fn without_inline_files(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((at, len)) = next_file(rest) {
        out.push_str(&rest[..at]);
        rest = &rest[at + len..];
        // (the converter puts a space before a picture that follows text, and none at the start of a line)
        if out.is_empty() || out.ends_with(['\n', ' ']) {
            rest = rest.trim_start_matches(' ');
        }
    }
    out.push_str(rest);
    tidy(&out)
}

/// The next file that stands in `text`: where it starts and how long it is.
fn next_file(text: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    while from < text.len() {
        let hit = ["![[", "[[", NOT_DOWNLOADED, "![", "["].iter().filter_map(|m| text[from..].find(m).map(|p| (from + p, *m))).min_by_key(|(p, _)| *p)?;
        let (at, marker) = hit;
        let tail = &text[at..];
        let len = match marker {
            "![[" | "[[" => tail.find("]]").map(|e| e + 2),
            NOT_DOWNLOADED => tail.find(OPEN_IN_SOURCE).and_then(|o| tail[o..].find(')').map(|c| o + c + 1)),
            _ => markdown_file_link(tail),
        };
        match len {
            Some(len) => return Some((at, len)),
            // not a file: look on after this character
            None => from = at + tail.chars().next().map_or(1, char::len_utf8),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::zammad_layout;
    use shale_source_protocol::{BodyKind, FileRequest, HttpRequest, SectionBody, TooBigFile};

    fn sec(id: &str, kind: BodyKind, text: &str) -> LayoutSection {
        LayoutSection { id: id.into(), heading: "Max, 2026-10-14 08:00, mail".into(), block: vec![format!("id: {id}"), "sender: Customer".into()], body: SectionBody { kind, text: text.into() }, callout: None }
    }

    fn file(key: &str, section: &str, content_id: Option<&str>, url_tail: Option<&str>) -> FileRequest {
        FileRequest {
            key: key.into(),
            section: section.into(),
            name: format!("{key}.png"),
            display: None,
            picture: true,
            content_id: content_id.map(str::to_string),
            url_tail: url_tail.map(str::to_string),
            size: None,
            skip_repeat_below: None,
            request: HttpRequest { account: "a".into(), method: "GET".into(), url: "https://z.example/f".into(), headers: vec![], body: None, follow: true, to_blob: true, from_input: None, from_output: None, tail_bytes: None },
        }
    }

    fn resolved(list: &[(&str, Option<&str>)]) -> Resolved {
        Resolved { by_key: list.iter().map(|(k, v)| (k.to_string(), v.map(str::to_string))).collect() }
    }

    // spec: EXT-096, EXT-100, EXT-101
    #[test]
    fn ext_096_a_section_is_a_heading_a_block_the_body_and_the_lines_of_the_files_not_in_it() {
        let layout = zammad_layout();
        let p = LayoutProposal { sections: vec![sec("11", BodyKind::Text, "Hello {{file:a}}\n## My notes\n```zammad-article\nx")], files: vec![file("a", "11", None, None), file("b", "11", None, None)], ..Default::default() };
        let r = resolved(&[("a", Some("![[dir/a.png]]")), ("b", Some("[[dir/b.png]]"))]);
        let text = render(&layout, 3, &p.sections[0], &p, &r);
        assert_eq!(text, "## 3. Max, 2026-10-14 08:00, mail\n\n```zammad-article\nid: 11\nsender: Customer\n```\n\nHello ![[dir/a.png]]\n\\## My notes\n\\```zammad-article\nx\n\n- [[dir/b.png]]");
        // a file that is left out leaves no line and no blank line behind
        let out = render(&layout, 1, &p.sections[0], &p, &resolved(&[("a", None), ("b", None)]));
        assert!(out.contains("Hello\n\\## My notes") && !out.contains("- "), "{out}");
    }

    // spec: EXT-100, ZAM-058
    #[test]
    fn ext_100_an_img_of_the_html_becomes_the_link_of_its_file_by_cid_or_url_tail_and_the_file_is_not_listed_again() {
        let layout = zammad_layout();
        let html = r#"<p>Vor</p><img src="cid:a@x"><p>Mitte</p><img src="/api/v1/ticket_attachment/1/1/3?view=inline"><p>Nach</p>"#;
        let p = LayoutProposal {
            sections: vec![sec("1", BodyKind::Html, html)],
            files: vec![file("a", "1", Some("a@x"), None), file("b", "1", None, Some("/ticket_attachment/1/1/3")), file("c", "1", Some("free@x"), None)],
            too_big: vec![TooBigFile { key: "big".into(), section: "1".into(), name: "big.csv".into(), size: 31_200_000, url: "https://z.example/#ticket/zoom/1".into() }],
            ..Default::default()
        };
        let r = resolved(&[("a", Some("![[d/a.png]]")), ("b", Some("![[d/b.png]]")), ("c", Some("![[d/c.png]]")), ("big", Some(&not_downloaded("big.csv", 31_200_000, "https://z.example/#ticket/zoom/1")))]);
        let text = render(&layout, 1, &p.sections[0], &p, &r);
        assert!(text.ends_with("\n\nVor\n\n![[d/a.png]]\n\nMitte\n\n![[d/b.png]]\n\nNach\n\n- ![[d/c.png]]\n- Not downloaded: big.csv, 31.2 MB, [open in Zammad](https://z.example/#ticket/zoom/1)"), "{text}");
    }

    // spec: EXT-097
    #[test]
    fn ext_097_the_compare_ignores_the_heading_the_volatile_block_lines_and_every_link_of_a_file() {
        let layout = zammad_layout();
        let p = LayoutProposal { sections: vec![sec("1", BodyKind::Text, "Text {{file:a}} Ende")], files: vec![file("a", "1", None, None), file("b", "1", None, None)], ..Default::default() };
        let none = render(&layout, 9, &p.sections[0], &p, &Resolved::default());
        let all = resolved(&[("a", Some("![[d/a.png]]")), ("b", Some("[b.pdf](<d/b 1.pdf>)"))]);
        let with = render(&layout, 2, &p.sections[0], &p, &all).replacen("sender: Customer", "sender: Customer\nattachments: [a.png, b.pdf]", 1).replacen("Max, 2026", "Moritz, 2026", 1);
        assert_eq!(core(&layout, &with), core(&layout, &none), "{with}");
        // another body is another section
        let other = LayoutProposal { sections: vec![sec("1", BodyKind::Text, "Anderer Text {{file:a}} Ende")], ..p.clone() };
        assert_ne!(core(&layout, &render(&layout, 2, &other.sections[0], &other, &all)), core(&layout, &none));
        // a list of addresses at the end of a body is body, not the lines of files
        let list = "x\n\n- [docs](https://x.example/a)";
        assert_eq!(core(&layout, &format!("## 1. h\n\n```zammad-article\nid: 1\n```\n\n{list}")), format!("```zammad-article\nid: 1\n```\n\n{list}"));
    }

    // spec: EXT-097, ZAM-058
    #[test]
    fn ext_097_files_that_stand_in_the_text_are_removed_for_the_compare_and_the_blank_lines_collapse() {
        assert_eq!(without_inline_files("a\n\n![[x/y.png]]\n\nb"), "a\n\nb");
        assert_eq!(without_inline_files("a ![[x/y.png]] b"), "a b");
        assert_eq!(without_inline_files("a\n\nNot downloaded: big: one.csv, 31.2 MB, [open in Zammad](https://z.example/#t/1)\n\nb"), "a\n\nb");
        assert_eq!(without_inline_files("x [see](<d/a b.pdf>) y ![p](d/p.png)"), "x y");
        assert_eq!(without_inline_files("keep [site](https://x.example/a) and [[ unclosed"), "keep [site](https://x.example/a) and [[ unclosed");
        assert_eq!(without_inline_files("end\n\n![[x/y.png]]"), "end");
    }

    // spec: EXT-116, EXT-100
    #[test]
    fn ext_116_a_text_and_a_markdown_body_are_neutralised_and_an_html_body_is_escaped_by_its_converter_and_the_file_links_stay() {
        let layout = zammad_layout();
        let body = |kind: BodyKind, text: &str| {
            let p = LayoutProposal { sections: vec![sec("1", kind, text)], files: vec![file("a", "1", None, None)], ..Default::default() };
            render(&layout, 1, &p.sections[0], &p, &resolved(&[("a", Some("![[d/a.png]]"))]))
        };
        let tail = |t: &str| t.split("```\n\n").nth(1).map(str::to_string).unwrap_or_default();
        assert_eq!(tail(&body(BodyKind::Text, "a [[Secret]] <b>x</b> file:///etc/passwd {{file:a}}")), "a \\[[Secret]] \\<b>x\\</b> file\\:///etc/passwd ![[d/a.png]]");
        assert_eq!(tail(&body(BodyKind::Markdown, "a [[Secret]] {{file:a}}")), "a \\[[Secret]] ![[d/a.png]]");
        let html = tail(&body(BodyKind::Html, "<p>a [[Secret]] ![[x]] &lt;b&gt;</p>{{file:a}}"));
        assert!(!html.replace("![[d/a.png]]", "").contains("[["), "the converter escapes a link of the vault: {html}");
        assert!(html.ends_with("![[d/a.png]]"), "the link of the file is the host's: {html}");
    }

    // spec: EXT-492
    #[test]
    fn ext_492_a_section_keeps_no_control_character_of_the_add_on_in_its_block_or_body() {
        let layout = zammad_layout();
        for (kind, body) in [(BodyKind::Text, "a\u{1b}b"), (BodyKind::Markdown, "a\0b"), (BodyKind::Html, "<p>a&#1;b</p>")] {
            let mut one = sec("1", kind.clone(), body);
            one.block.push("sender: x\u{7}y\u{c}```".into());
            let p = LayoutProposal { sections: vec![one], ..Default::default() };
            let text = render(&layout, 1, &p.sections[0], &p, &Resolved::default());
            assert!(!text.chars().any(|c| c.is_control() && c != '\n'), "{kind:?}: {text:?}");
            assert!(text.contains("sender: x\u{fffd}y ```"), "{text:?}");
        }
    }

    // spec: EXT-492
    #[test]
    fn ext_492_a_form_feed_becomes_a_line_break_that_cannot_open_the_persons_part() {
        let layout = zammad_layout();
        let body = format!("a\u{c}{}", layout.person_heading);
        let p = LayoutProposal { sections: vec![sec("1", BodyKind::Text, &body)], ..Default::default() };
        let text = render(&layout, 1, &p.sections[0], &p, &Resolved::default());
        assert!(text.ends_with(&format!("a\n\\{}", layout.person_heading.trim_end())), "{text:?}");
    }

    // spec: EXT-116, SEC-041
    #[test]
    fn ext_116_sec_041_a_text_or_markdown_body_cannot_produce_a_wiki_link_or_an_embed_whatever_it_holds() {
        let layout = zammad_layout();
        let attack = ["[[x]]", "![[x]]", "![[@Library/a.png]]", "file:///etc/passwd", "FILE:\\\\host\\share", "{{file:nope}}", "a [[b|c]] d", "[[[x]]]", "[[\n]]"];
        for kind in [BodyKind::Text, BodyKind::Markdown] {
            for a in attack {
                let p = LayoutProposal { sections: vec![sec("1", kind.clone(), a)], files: vec![file("f", "1", None, None)], ..Default::default() };
                let text = render(&layout, 1, &p.sections[0], &p, &resolved(&[("f", Some("[[addons/Z/data/f.pdf]]"))]));
                // (the heading and the block are the section's own; look at what follows the block)
                let body = text.split("```\n\n").nth(1).unwrap_or("");
                let own = body.replace("[[addons/Z/data/f.pdf]]", "");
                let bare = own.replace("\\[[", "").replace("!\\[[", "");
                assert!(!bare.contains("[["), "{kind:?} {a:?}: {body}");
                assert!(!own.to_ascii_lowercase().contains("file:/") && !own.contains("file:\\"), "{kind:?} {a:?}: {body}");
            }
        }
    }
}
