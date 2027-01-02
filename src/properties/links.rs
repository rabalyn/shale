//! Links in the value of a property (EDIT-218): a value is cut into text and links, so that a card
//! (and the reading pane of an add-on) can draw a `[[Note]]`, a `[label](<Note.md>)` or a web address
//! as a link. Pure: no egui; `properties_ui::links` draws the segments.

use crate::{lists, markdown};
use std::collections::HashSet;
use std::ops::Range;

/// The most bytes of a value that are read for links; what follows is plain text. Front matter comes
/// from imported notes, so the work for a value has a bound.
pub const MAX_VALUE_BYTES: usize = 2000;

/// A piece of a property value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    Text(String),
    /// `[[target#heading|label]]` or `[label](<target.md#heading>)`: what is shown, and the note it names
    Note {
        label: String,
        target: String,
        heading: Option<String>,
    },
    /// `[label](https://…)` or a bare `https://…`: only `http` and `https` (anything else, `mailto:`
    /// and `www.` included, stays text)
    Url {
        label: String,
        url: String,
    },
}

/// The segments of `value`, in order, the text between the links kept as it is. An embed (`![[x]]`), a
/// link without a target (`[[#Heading]]`), a link inside inline code and a scheme other than `http(s)`
/// are text.
pub fn segments(value: &str) -> Vec<Segment> {
    let mut cut = value.len().min(MAX_VALUE_BYTES);
    while !value.is_char_boundary(cut) {
        cut -= 1;
    }
    let head = &value[..cut];
    let mut found: Vec<(Range<usize>, Segment)> = markdown::find_links(head)
        .into_iter()
        .filter(|l| !l.embed && !l.target.is_empty())
        .map(|l| {
            let label = l.display();
            (l.range, Segment::Note { label, target: l.target, heading: l.heading })
        })
        .collect();
    found.extend(
        lists::find_web_links(head).into_iter().filter(|w| is_http(&w.url) && (head[w.range.clone()].starts_with(['[', 'h', 'H']) || w.label_range.len() + 2 == w.range.len())).map(|w| (w.range, Segment::Url { label: w.label, url: w.url })),
    );
    found.sort_by_key(|(r, _)| r.start);
    let (mut out, mut at) = (Vec::new(), 0);
    for (range, seg) in found {
        if range.start < at {
            continue;
        }
        if range.start > at {
            out.push(Segment::Text(head[at..range.start].to_string()));
        }
        out.push(seg);
        at = range.end;
    }
    if at < value.len() {
        out.push(Segment::Text(value[at..].to_string()));
    }
    out
}

/// A web or mail address a note links to (LINK-095).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExternalLink {
    /// what is shown: the label of the link, or the address itself
    pub label: String,
    pub url: String,
}

/// The `http`, `https` and `mailto` addresses the note `text` links to, each once, in the order it first stands: those of the properties at the top as
/// their card links them ([`segments`]), then those of the body as the editor finds them ([`lists::find_web_links`]). Code and comments are left out,
/// and so is a picture (`![…](…)`).
pub fn external_links(text: &str) -> Vec<ExternalLink> {
    let top = markdown::front_matter_lines(text);
    let body_at: usize = text.split_inclusive('\n').take(top).map(str::len).sum();
    let mut found = Vec::new();
    for line in text[..body_at].lines() {
        found.extend(segments(line).into_iter().filter_map(|s| match s {
            Segment::Url { label, url } => Some(ExternalLink { label, url }),
            _ => None,
        }));
    }
    let masked = markdown::comments::mask(text);
    let body = &masked[body_at..];
    let listed = lists::find_web_links(body).into_iter().filter(|w| !body[w.range.clone()].starts_with('!') && (is_http(&w.url) || is_mail(&w.url)));
    found.extend(listed.map(|w| ExternalLink { label: w.label, url: w.url }));
    let mut seen = HashSet::new();
    found.retain(|l| seen.insert(l.url.clone()));
    found
}

fn is_mail(url: &str) -> bool {
    url.trim().to_ascii_lowercase().starts_with("mailto:")
}

fn is_http(url: &str) -> bool {
    let l = url.trim().to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Segment {
        Segment::Text(s.into())
    }
    fn note(label: &str, target: &str, heading: Option<&str>) -> Segment {
        Segment::Note { label: label.into(), target: target.into(), heading: heading.map(Into::into) }
    }
    fn url(label: &str, url: &str) -> Segment {
        Segment::Url { label: label.into(), url: url.into() }
    }

    // spec: LINK-095
    #[test]
    fn link_095_the_addresses_of_a_note_are_listed_once_each_in_the_order_they_stand() {
        let note = "---\nsite: https://top.example\n---\n[Anna](https://a.example) then <mailto:ben@example.org>\nhttps://bare.example and [again](https://a.example) https://top.example\n![pic](https://pic.example/p.png) [note](Other.md) [[Wiki]]\n";
        let got: Vec<(String, String)> = external_links(note).into_iter().map(|l| (l.label, l.url)).collect();
        // the break: leave out the `retain` (an address comes twice), the loop over the top lines, or the `starts_with('!')` filter
        let pairs = [("https://top.example", "https://top.example"), ("Anna", "https://a.example"), ("mailto:ben@example.org", "mailto:ben@example.org"), ("https://bare.example", "https://bare.example")];
        assert_eq!(got, pairs.map(|(a, b)| (a.to_string(), b.to_string())));
    }

    // spec: LINK-095
    #[test]
    fn link_095_addresses_in_code_and_comments_are_not_listed() {
        let note = "`https://inline.example`\n\n```\nhttps://fenced.example\n```\n%% https://comment.example %%\n<!-- https://html.example -->\nhttps://kept.example\n";
        // the break: give `find_web_links` the body without `comments::mask`
        assert_eq!(external_links(note).iter().map(|l| l.url.as_str()).collect::<Vec<_>>(), ["https://kept.example"]);
    }

    // spec: EDIT-476
    #[test]
    fn edit_476_an_address_in_angle_brackets_is_a_web_link_of_a_value() {
        assert_eq!(segments("see <https://a.org/x>"), vec![text("see "), url("https://a.org/x", "https://a.org/x")]);
    }

    // spec: EDIT-218
    #[test]
    fn edit_218_a_plain_value_is_one_text_and_an_empty_one_nothing() {
        assert_eq!(segments("open"), vec![text("open")]);
        assert_eq!(segments(""), vec![]);
        assert_eq!(segments("a, b"), vec![text("a, b")]);
    }

    // spec: EDIT-218
    #[test]
    fn edit_218_a_wiki_link_is_a_note_with_its_label_alias_or_name() {
        assert_eq!(segments("[[Julia Agent]]"), vec![note("Julia Agent", "Julia Agent", None)]);
        assert_eq!(segments("[[Contacts/Zammad/Julia Agent|Julia Agent]]"), vec![note("Julia Agent", "Contacts/Zammad/Julia Agent", None)]);
        assert_eq!(segments("[[Plan.md]]"), vec![note("Plan", "Plan", None)]);
    }

    // spec: EDIT-218
    #[test]
    fn edit_218_a_heading_is_kept_for_the_click_and_shown_when_there_is_no_alias() {
        assert_eq!(segments("[[Plan#Goals]]"), vec![note("Plan > Goals", "Plan", Some("Goals"))]);
        assert_eq!(segments("[[Plan#Goals|the goals]]"), vec![note("the goals", "Plan", Some("Goals"))]);
        assert_eq!(segments("[[#Goals]]"), vec![text("[[#Goals]]")], "no note named: text");
    }

    // spec: EDIT-218
    #[test]
    fn edit_218_a_markdown_link_with_a_note_path_is_a_note() {
        assert_eq!(segments("[Mail #12](<Mail/Mail%2312.md>)"), vec![note("Mail #12", "Mail/Mail#12", None)]);
        assert_eq!(segments("[Plan](Plan.md#Goals)"), vec![note("Plan", "Plan", Some("Goals"))]);
    }

    // spec: EDIT-218
    #[test]
    fn edit_218_a_list_joined_by_commas_gives_a_link_per_item() {
        assert_eq!(segments("[[A]], [[B|Bee]]"), vec![note("A", "A", None), text(", "), note("Bee", "B", None)]);
    }

    // spec: EDIT-218
    #[test]
    fn edit_218_a_link_inside_other_text_is_a_link_and_the_rest_text() {
        assert_eq!(segments("with [[Anna]] and more"), vec![text("with "), note("Anna", "Anna", None), text(" and more")]);
        assert_eq!(segments("see https://example.org/x."), vec![text("see "), url("https://example.org/x", "https://example.org/x"), text(".")]);
    }

    // spec: EDIT-218
    #[test]
    fn edit_218_broken_syntax_stays_text() {
        for broken in ["[[open", "[[]]", "[[ ]]", "open]]", "[x](", "[x](<a.md", "[[a]", "]] [["] {
            assert_eq!(segments(broken), vec![text(broken)], "{broken:?}");
        }
    }

    // spec: EDIT-218
    #[test]
    fn edit_218_unicode_labels_and_names_are_kept() {
        assert_eq!(segments("[[Müller, Jörg|Jörg Müller 日本語]] ✓"), vec![note("Jörg Müller 日本語", "Müller, Jörg", None), text(" ✓")]);
    }

    // spec: EDIT-218
    #[test]
    fn edit_218_http_and_https_addresses_are_links_and_other_schemes_are_text() {
        assert_eq!(segments("https://example.org/a?b=1"), vec![url("https://example.org/a?b=1", "https://example.org/a?b=1")]);
        assert_eq!(segments("[the site](http://example.org)"), vec![url("the site", "http://example.org")]);
        for refused in [
            "javascript:alert(1)",
            "[x](javascript:alert(1))",
            "file:///etc/passwd",
            "[x](file:///etc/passwd)",
            "mailto:a@x.org",
            "www.example.org",
            "[x](ftp://example.org)",
            "![x](https://example.org/p.png)",
            "<iframe src=\"https://example.org\"></iframe>",
        ] {
            assert!(segments(refused).iter().all(|s| !matches!(s, Segment::Url { .. })), "{refused:?}: {:?}", segments(refused));
        }
    }

    // spec: EDIT-218, ZAM-126
    #[test]
    fn edit_218_the_address_of_a_zammad_ticket_keeps_its_hash() {
        let address = "https://zammad.example/#ticket/zoom/4711";
        assert_eq!(segments(address), vec![url(address, address)], "the fragment is part of the address");
        assert_eq!(segments(&format!("[Ticket 4711]({address})")), vec![url("Ticket 4711", address)]);
    }

    // spec: EDIT-218
    #[test]
    fn edit_218_an_embed_and_a_link_in_inline_code_are_text() {
        assert_eq!(segments("![[pic.png]]"), vec![text("![[pic.png]]")]);
        assert_eq!(segments("`[[A]]`"), vec![text("`[[A]]`")]);
    }

    // spec: EDIT-218
    #[test]
    fn edit_218_a_huge_or_odd_value_is_bounded_and_does_not_panic() {
        let long = format!("{}[[A]]", "ä".repeat(MAX_VALUE_BYTES));
        assert!(segments(&long).iter().all(|s| matches!(s, Segment::Text(_))), "a link past the bound is text, cut at a character");
        assert_eq!(segments(&long).iter().map(|s| if let Segment::Text(t) = s { t.as_str() } else { "" }).collect::<String>(), long, "nothing is lost");
        let many = "[[A]]".repeat(10_000);
        let s = segments(&many);
        assert_eq!(s.iter().filter(|x| matches!(x, Segment::Note { .. })).count(), MAX_VALUE_BYTES / 5);
        for odd in ["\u{0}[[a\u{0}]]", "[[[[[[]]]]]]", "[](", "[]()", "[[a|]]", "\n[[A]]\n", "[[a]]]]", "]]]][[[["] {
            let _ = segments(odd);
        }
        let _ = segments(&"<iframe ".repeat(500));
    }
}
