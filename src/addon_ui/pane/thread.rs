//! The thread of a note in the reading pane of EXT-123: what the pane shows of one note of a family with a `view`, read from the text of the
//! vault's index once per changed note. No egui here, and no file is read.
//!
//! The note is read as the host's layout services read it (`layout_note::parse::Existing`): the front matter, the lines before the owned
//! sections, the owned sections in the order of the note, and the person's part. Nothing is dropped except what the layout itself marks as
//! structure: the front matter (shown as the header), the `# ` title line, the fence and keys of an owned block (never shown as code) and
//! the person's heading. A section whose block cannot be read is kept whole as plain text, with the reason.

use crate::addon_ui::tree::item::StateType;
use crate::addons::layout_note::parse::Existing;
use crate::addons::layout_note::LayoutExt;
use crate::note_props::parse_timestamp;
use crate::properties::{segments, Segment};
use shale_source_protocol::NoteLayout;
use std::path::Path;

/// The most characters of one value of the header that are shown (a hostile value can be very long).
const MAX_VALUE: usize = 4000;

/// One line of the header: a property of the note under its readable name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The key made readable: `customer` is "Customer", `zammad-id` is "Zammad id".
    pub label: String,
    /// The values joined by `, `, a date as Shale shows dates elsewhere, cut into text and links once (EDIT-218) for the pane to draw.
    pub segments: Vec<Segment>,
    /// The type of the state when this is the state's field: it is drawn with the mark of the tree.
    pub state: Option<StateType>,
}

/// One piece of the thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// An owned section: its heading (as the note has it, without the `## `) and its body, the block taken out.
    Article { heading: String, body: String },
    /// Text of the note that is neither a section nor the person's part (between the title and the first section).
    Text(String),
    /// A section whose block cannot be read: all of it, as plain text, and why.
    Plain { text: String, why: String },
}

impl Part {
    /// The lines the part is laid out for, which the pane's first guess at its height is made from.
    pub fn lines(&self) -> usize {
        let n = |t: &str| t.lines().count().max(1);
        match self {
            Part::Article { body, .. } => n(body) + 1,
            Part::Text(t) => n(t),
            Part::Plain { text, .. } => n(text) + 1,
        }
    }
}

/// The person's part of the note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mine {
    /// The heading as the layout names it, without the `#`s ("My notes").
    pub heading: String,
    pub text: String,
}

/// What the pane shows of a note.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Thread {
    pub title: String,
    /// Why the note could not be read (nothing else is shown then).
    pub unreadable: Option<String>,
    pub header: Vec<Field>,
    pub parts: Vec<Part>,
    /// The person's part, when it has text.
    pub mine: Option<Mine>,
    /// The checked address of the item at its source, when the family names the key (EXT-125): the button of the pane.
    pub source_url: Option<String>,
}

/// A key as a label: separators are blanks and the first letter is a capital.
pub fn label_of(key: &str) -> String {
    let blanked: String = key.chars().map(|c| if c == '-' || c == '_' { ' ' } else { c }).collect();
    let blanked = blanked.trim();
    let mut chars = blanked.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A value that is a date with a time (`2026-11-01T10:00:00Z`) as `2026-11-01 11:00` in the computer's time zone, as the views of add-ons
/// show times; a date alone, and any other value, as it is.
pub fn shown_value(value: &str) -> String {
    let v = value.trim();
    let b = v.as_bytes();
    let dated = b.len() >= 10 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[5..7].iter().all(u8::is_ascii_digit) && b[7] == b'-' && b[8..10].iter().all(u8::is_ascii_digit);
    match (dated, b.len()) {
        (true, 10) | (false, _) => v.to_string(),
        (true, _) => parse_timestamp(v).map(|secs| crate::extension::services::panels::when(secs * 1000)).unwrap_or_else(|| v.to_string()),
    }
}

fn is_blank(line: &&str) -> bool {
    line.trim().is_empty()
}

/// The lines without the blank ones at both ends, joined; none when nothing but blanks is left.
fn trimmed(lines: &[&str]) -> Option<String> {
    let start = lines.iter().position(|l| !is_blank(l))?;
    let end = lines.iter().rposition(|l| !is_blank(l))?;
    Some(lines[start..=end].join("\n"))
}

/// One owned section (its heading line to its last line) as an article, or as plain text when its block cannot be read: no opening fence
/// where the layout puts one, or no closing fence.
fn section(layout: &NoteLayout, text: &str) -> Part {
    let fence = layout.fence();
    let mut lines = text.lines();
    let heading_line = lines.next().unwrap_or("");
    let heading = heading_line.strip_prefix("## ").unwrap_or(heading_line).trim().to_string();
    let rest: Vec<&str> = lines.collect();
    let plain = |why: &str| Part::Plain { text: text.to_string(), why: why.to_string() };
    let Some(open) = rest.iter().position(|l| l.starts_with(&fence)) else { return plain("Its block is missing, so it is shown as text.") };
    let Some(close) = rest[open + 1..].iter().position(|l| l.starts_with("```")) else { return plain("Its block is not closed, so it is shown as text.") };
    // what stands between the heading and the block, and what follows the block, are the body: nothing is dropped
    let before = trimmed(&rest[..open]);
    let after = trimmed(&rest[open + 1 + close + 1..]);
    let body = [before, after].into_iter().flatten().collect::<Vec<_>>().join("\n\n");
    Part::Article { heading, body }
}

/// The header: the `header_keys` of the family's view in their order, with readable labels; a key the note lacks or has empty is left out.
fn header(layout: &NoteLayout, note: &Existing) -> Vec<Field> {
    let Some(view) = &layout.view else { return Vec::new() };
    let state_type = view.state_type_key.as_deref().and_then(|k| note.values(k).into_iter().next()).map(|v| StateType::parse(&v));
    view.header_keys
        .iter()
        .filter_map(|key| {
            let items: Vec<String> = note.values(key).into_iter().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect();
            if items.is_empty() {
                return None;
            }
            let shown: Vec<String> = items.iter().map(|v| shown_value(v)).collect();
            let value: String = shown.join(", ").chars().take(MAX_VALUE).collect();
            let is_state = view.state_key.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(key));
            Some(Field { label: label_of(key), segments: segments(&value), state: is_state.then_some(state_type.unwrap_or_default()) })
        })
        .collect()
}

impl Thread {
    /// The thread of the note `rel` with this `text`, read by the rules of `layout`. `unreadable` is the reason the vault could not read the
    /// file (its text is empty then).
    pub fn of(layout: &NoteLayout, rel: &Path, text: &str, unreadable: Option<&str>) -> Thread {
        let stem = rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(why) = unreadable {
            return Thread { title: stem, unreadable: Some(why.to_string()), ..Thread::default() };
        }
        let Some(note) = Existing::parse(layout, text) else {
            // no front matter: the whole text is shown
            let body = trimmed(&text.lines().collect::<Vec<_>>());
            return Thread { title: stem, parts: body.map(Part::Text).into_iter().collect(), ..Thread::default() };
        };
        let title = note.title.strip_prefix("# ").map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).unwrap_or(stem);
        let mut parts: Vec<Part> = Vec::new();
        for lines in [&note.head, &note.intro] {
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            parts.extend(trimmed(&lines).map(Part::Text));
        }
        parts.extend(note.sections.iter().map(|s| section(layout, &s.text)));
        let person = layout.person_heading.trim_end();
        let tail: Vec<&str> = note.tail.iter().map(String::as_str).collect();
        let (heading, rest): (String, &[&str]) = match tail.split_first() {
            Some((first, rest)) if first.trim_end() == person => (person.trim_start_matches('#').trim().to_string(), rest),
            _ => (String::new(), &tail[..]),
        };
        let mine = trimmed(rest).map(|text| Mine { heading: if heading.is_empty() { "Notes".to_string() } else { heading }, text });
        let source_url = layout.source_url_key.as_deref().and_then(|k| note.values(k).into_iter().find(|v| !v.trim().is_empty())).and_then(|v| crate::addon_ui::source_link::address(&v));
        Thread { title, unreadable: None, header: header(layout, &note), parts, mine, source_url }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addons::layout_note::{contact_layout, zammad_layout};
    use std::path::PathBuf;

    fn layout() -> NoteLayout {
        let mut l = zammad_layout();
        l.view = Some(shale_source_protocol::ViewDecl {
            group_key: "group".into(),
            date_key: Some("created".into()),
            state_key: Some("state".into()),
            state_type_key: Some("zammad-state-type".into()),
            header_keys: ["state", "priority", "customer", "owner", "created", "closed", "organization"].map(String::from).to_vec(),
            ..Default::default()
        });
        l
    }

    fn article(n: usize, who: &str, id: u32, body: &str) -> String {
        format!("## {n}. {who}, 2026-11-0{n} 10:00, mail\n\n```zammad-article\nid: {id}\nsender: Customer\ntype: email\n```\n\n{body}\n\n")
    }

    fn note(front: &str, sections: &str, mine: &str) -> String {
        format!("---\ntype: zammad-ticket\nzammad-account: Work\nzammad-id: 1\n{front}---\n\n# Printer broken\n\n{sections}## My notes\n{mine}")
    }

    fn of(text: &str) -> Thread {
        Thread::of(&layout(), Path::new("Zammad/2026/11/1 Printer broken.md"), text, None)
    }

    // spec: EXT-123
    #[test]
    fn ext_123_the_articles_come_in_the_order_of_the_note_with_the_block_taken_out() {
        let t = of(&note("", &format!("{}{}", article(1, "Ann", 100, "Hello\n\nit does not print"), article(2, "Bob", 101, "Try the cable")), ""));
        assert_eq!(t.title, "Printer broken");
        assert_eq!(
            t.parts,
            vec![Part::Article { heading: "1. Ann, 2026-11-01 10:00, mail".into(), body: "Hello\n\nit does not print".into() }, Part::Article { heading: "2. Bob, 2026-11-02 10:00, mail".into(), body: "Try the cable".into() },]
        );
        let all = format!("{:?}", t.parts);
        assert!(!all.contains("zammad-article") && !all.contains("sender:"), "the block is not shown as code: {all}");
    }

    // spec: EXT-123
    #[test]
    fn ext_123_a_section_whose_block_cannot_be_read_is_plain_text_and_nothing_is_hidden() {
        let broken = "## 2. Bob, 2026-11-02 10:00, mail\n\n```zammad-article\nid: 101\nthis block never ends\n\nBody of the broken one\n\n";
        let t = of(&note("", &format!("{}{broken}", article(1, "Ann", 100, "Fine")), ""));
        assert_eq!(t.parts.len(), 2);
        let Part::Plain { text, why } = &t.parts[1] else { panic!("{:?}", t.parts) };
        assert!(text.contains("Body of the broken one") && text.contains("this block never ends") && text.contains("## 2. Bob"), "{text}");
        assert!(!why.is_empty());
        // the first one is still an article, and the person's part is still found
        assert!(matches!(&t.parts[0], Part::Article { body, .. } if body == "Fine"));
    }

    // spec: EXT-123
    #[test]
    fn ext_123_a_ticket_without_articles_has_the_header_and_the_persons_part_only() {
        let t = of(&note("state: open\n", "", "call back tomorrow\n"));
        assert!(t.parts.is_empty());
        assert_eq!(t.mine, Some(Mine { heading: "My notes".into(), text: "call back tomorrow".into() }));
        assert_eq!(t.header.len(), 1);
        let empty = of(&note("", "", ""));
        assert_eq!(empty.mine, None, "an empty part of the person is not shown");
        assert!(empty.header.is_empty() && empty.parts.is_empty());
    }

    // spec: EXT-123
    #[test]
    fn ext_123_the_persons_part_is_what_follows_the_heading_as_it_is() {
        let t = of(&note("", &article(1, "Ann", 100, "Hi"), "- [ ] call\n\nsecond paragraph\n\n\n"));
        let mine = t.mine.expect("the person wrote something");
        assert_eq!(mine.text, "- [ ] call\n\nsecond paragraph");
    }

    // spec: EXT-123
    #[test]
    fn ext_123_the_header_has_the_keys_of_the_view_in_their_order_with_labels_and_leaves_out_empty_ones() {
        let front = "owner: \"[[Julia Agent]]\"\nstate: open\nzammad-state-type: open\npriority: \ncustomer: \"[[Max Mustermann]]\"\ncreated: 2026-11-01T10:00:00Z\nclosed: 2026-11-09\ntags: [a]\n";
        let t = of(&note(front, "", ""));
        let labels: Vec<&str> = t.header.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["State", "Customer", "Owner", "Created", "Closed"], "the order of the view; `priority` is empty and `organization` is missing");
        assert_eq!(t.header[0].state, Some(StateType::Open), "the state carries its type for the mark");
        assert_eq!(t.header[1].state, None);
        assert_eq!(t.header[1].segments, vec![Segment::Note { label: "Max Mustermann".into(), target: "Max Mustermann".into(), heading: None }], "a link is a link");
        assert_eq!(t.header[4].segments, vec![Segment::Text("2026-11-09".into())], "a date alone is as it is");
        let [Segment::Text(time)] = &t.header[3].segments[..] else { panic!("{:?}", t.header[3].segments) };
        assert_eq!(time.len(), 16, "a time is `2026-11-01 11:00` in the local time zone: {time}");
        assert!(!time.contains('T') && !time.contains('Z'));
    }

    /// The layout of the tickets as the manifest of the Zammad add-on declares it.
    fn zammad_manifest_layout() -> NoteLayout {
        let m: shale_source_protocol::Manifest = toml::from_str(shale_addon_zammad::MANIFEST).expect("the manifest of the Zammad add-on");
        m.note_layout.expect("the ticket layout")
    }

    // spec: EXT-123
    #[test]
    fn ext_123_a_note_as_the_zammad_layout_writes_it_is_a_header_two_articles_and_no_persons_part() {
        let text = include_str!("../../addon_zammad/golden/links/01/addons/Zammad-Tickets/2026/11/10001 Ticket 1 about printers.md");
        let t = Thread::of(&zammad_manifest_layout(), Path::new("addons/Zammad-Tickets/2026/11/10001 Ticket 1 about printers.md"), text, None);
        assert_eq!(t.title, "Ticket 1 about printers");
        let labels: Vec<&str> = t.header.iter().map(|f| f.label.as_str()).collect();
        assert_eq!(labels, ["State", "Group", "Customer", "Owner", "People", "Created", "Updated"], "the keys of the manifest's view in its order; the ones the note lacks are left out");
        assert_eq!(t.header[0].state, Some(StateType::Open));
        let owner = &t.header[3];
        assert!(owner.segments.iter().any(|s| matches!(s, Segment::Note { label, .. } if label == "Julia Agent")), "a person is a link: {:?}", owner.segments);
        assert_eq!(t.parts.len(), 2);
        assert!(matches!(&t.parts[0], Part::Article { heading, body } if heading == "1. Max Mustermann, 2026-11-01 10:00, mail" && body == "Hello from ticket 1"));
        assert!(matches!(&t.parts[1], Part::Article { body, .. } if body == "hi"));
        assert_eq!(t.mine, None, "the person wrote nothing");
        for dir in ["seed", "update", "files", "people", "moved", "change"] {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/addon_zammad/golden").join(dir);
            let mut seen = 0;
            let mut stack = vec![root];
            while let Some(d) = stack.pop() {
                for e in std::fs::read_dir(&d).unwrap().flatten() {
                    let path = e.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else if path.extension().is_some_and(|x| x == "md") && path.to_string_lossy().contains("Zammad-Tickets") {
                        let text = std::fs::read_to_string(&path).unwrap();
                        let t = Thread::of(&zammad_manifest_layout(), &path, &text, None);
                        let fences = text.matches("\n```zammad-article\n").count();
                        assert_eq!(t.parts.iter().filter(|p| matches!(p, Part::Article { .. })).count(), fences, "{}", path.display());
                        assert!(!t.parts.iter().any(|p| matches!(p, Part::Plain { .. })), "{}", path.display());
                        seen += 1;
                    }
                }
            }
            assert!(seen > 0, "{dir}");
        }
    }

    // spec: EXT-123
    #[test]
    fn ext_123_text_between_a_heading_and_its_block_is_not_dropped() {
        // the layout reads such a heading as no section (the block must follow it): the lines are text of the note and are shown as such
        let text = "## 1. Ann, 2026-11-01 10:00, mail\n\nWritten by hand\n\n```zammad-article\nid: 100\n```\n\nThe article\n\n";
        let t = of(&note("", text, ""));
        let all = format!("{:?}", t.parts);
        for needle in ["Written by hand", "The article", "Ann, 2026-11-01"] {
            assert!(all.contains(needle), "{needle} is shown: {all}");
        }
        // and the pane's own reading of a section keeps lines before its block at the start of the body
        let direct = section(&layout(), "## 1. Ann\n\n```zammad-article\nid: 1\n```\nBody");
        assert_eq!(direct, Part::Article { heading: "1. Ann".into(), body: "Body".into() });
        let early = section(&layout(), "## 1. Ann\nbefore the block\n```zammad-article\nid: 1\n```\nBody");
        assert_eq!(early, Part::Article { heading: "1. Ann".into(), body: "before the block\n\nBody".into() });
    }

    // spec: EXT-123
    #[test]
    fn ext_123_labels_are_made_from_the_key() {
        assert_eq!(label_of("customer"), "Customer");
        assert_eq!(label_of("zammad-state-type"), "Zammad state type");
        assert_eq!(label_of("org_user_id"), "Org user id");
        assert_eq!(label_of("éclair"), "Éclair");
        assert_eq!(label_of(""), "");
        assert_eq!(label_of("-"), "");
    }

    // spec: EXT-123
    #[test]
    fn ext_123_a_value_that_is_no_date_is_left_as_it_is() {
        for odd in ["2026-13-45T99:99:99Z", "2026-11-0x", "soon", "", "12345-01-01", "2026-11-01T"] {
            assert_eq!(shown_value(odd), odd.trim(), "{odd:?}");
        }
        assert_eq!(shown_value(" 2026-11-01 "), "2026-11-01");
    }

    // spec: EXT-123
    #[test]
    fn ext_123_odd_input_is_a_thread_and_never_a_panic() {
        let l = layout();
        let rel = Path::new("x.md");
        let long = "é".repeat(100_000);
        for text in [
            "",
            "---",
            "---\n---\n",
            "no front matter at all\n\n## 1. Ann\n```zammad-article\n",
            "---\nstate: open\n---\n",
            "---\nstate: open\n---\n# \n## My notes",
            "---\nstate: open\n---\n## 1. x\n```zammad-article",
            "---\nstate: open\n---\n## 1. x\n\n```zammad-article\n```",
            "---\ncustomer: [[unclosed\n---\n# T\n## My notes\n## My notes\n",
            &format!("---\ncustomer: {long}\n---\n# {long}\n"),
            "---\n---\n# T\n\u{0}\u{1b}[31m\u{202e}\n",
        ] {
            let t = Thread::of(&l, rel, text, None);
            assert!(!t.title.is_empty(), "{text:?}");
            let shown = |f: &Field| {
                f.segments
                    .iter()
                    .map(|s| match s {
                        Segment::Text(t) => t.chars().count(),
                        Segment::Note { label, .. } | Segment::Url { label, .. } => label.chars().count(),
                    })
                    .sum::<usize>()
            };
            assert!(t.header.iter().all(|f| shown(f) <= MAX_VALUE));
        }
        // a family without sections and without a view
        let c = Thread::of(&contact_layout(), rel, "---\nname: Ann\n---\n# Ann\n\nsome text\n\n## My notes\nmine\n", None);
        assert!(c.header.is_empty());
        assert_eq!(c.parts, vec![Part::Text("some text".into())]);
        assert_eq!(c.mine.map(|m| m.text), Some("mine".into()));
    }

    // spec: EXT-123
    #[test]
    fn ext_123_a_note_without_a_title_line_is_named_by_its_file_and_a_note_the_vault_could_not_read_says_so() {
        let t = Thread::of(&layout(), &PathBuf::from("Zammad/7 Printer.md"), "---\nstate: open\n---\nloose text\n", None);
        assert_eq!(t.title, "7 Printer");
        assert_eq!(t.parts, vec![Part::Text("loose text".into())]);
        let u = Thread::of(&layout(), Path::new("a/b.md"), "", Some("not UTF-8"));
        assert_eq!((u.title.as_str(), u.unreadable.as_deref()), ("b", Some("not UTF-8")));
        assert!(u.parts.is_empty() && u.mine.is_none());
    }

    // spec: EXT-123
    #[test]
    fn ext_123_text_between_the_title_and_the_first_article_is_kept() {
        let t = of(&note("", &format!("Before the thread.\n\n{}", article(1, "Ann", 100, "Hi")), ""));
        assert_eq!(t.parts[0], Part::Text("Before the thread.".into()));
        assert!(matches!(t.parts[1], Part::Article { .. }));
    }
}
