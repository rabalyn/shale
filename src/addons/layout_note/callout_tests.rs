//! The articles of a ticket as callouts (ZAM-134, #1285): the form the host writes, what a refresh makes of a note of either form, the person's text in both,
//! and text of an article that tries to leave its callout.

use super::merge::{merge, Merged, Options};
use super::parse::Existing;
use super::section::{core, Resolved};
use super::zammad_fixture::{sample, section};
use super::zammad_layout;
use crate::callout::model::find;
use crate::own::line::State;
use shale_source_protocol::{BodyKind, FileRequest, HttpRequest, LayoutProposal, LayoutSection, SectionCallout};

const WORDS: [(&str, &str); 4] = [("zammad-in", "From the customer"), ("zammad-out", "To the customer"), ("zammad-internal", "Internal"), ("zammad-system", "System")];

fn called(id: &str, body: &str, kind: usize) -> LayoutSection {
    let (word, title) = WORDS[kind];
    LayoutSection { callout: Some(SectionCallout { word: word.into(), title: title.into() }), ..section(id, body) }
}

fn ticket(sections: Vec<LayoutSection>) -> LayoutProposal {
    LayoutProposal { sections, ..sample() }
}

/// The ticket as an earlier Shale was sent it: no callouts.
fn earlier(p: &LayoutProposal) -> LayoutProposal {
    ticket(p.sections.iter().map(|s| LayoutSection { callout: None, ..s.clone() }).collect())
}

fn go_with(p: &LayoutProposal, old: Option<&str>, resolved: &Resolved) -> Merged {
    let layout = zammad_layout();
    merge(&layout, p, old.and_then(|o| Existing::parse(&layout, o)).as_ref(), resolved, &Options::default())
}

fn go(p: &LayoutProposal, old: Option<&str>) -> Merged {
    go_with(p, old, &Resolved::default())
}

fn parse(t: &str) -> Existing {
    Existing::parse(&zammad_layout(), t).unwrap()
}

// spec: ZAM-134, EXT-096
#[test]
fn zam_134_each_kind_is_written_as_its_callout_below_the_block_and_a_second_run_writes_the_same_bytes() {
    let p = ticket((0..4).map(|k| called(&format!("1{k}"), "line one\n\n> quoted\nline two", k)).collect());
    let note = go(&p, None);
    for (k, (word, title)) in WORDS.iter().enumerate() {
        let want = format!("id: 1{k}\nfrom: Ann\ncallout: {word}\n```\n\n> [!{word}] {title}\n> line one\n>\n> > quoted\n> line two\n\n");
        assert!(note.text.contains(&want), "{word}: {}", note.text);
    }
    assert_eq!(parse(&note.text).section_ids(), ["10", "11", "12", "13"]);
    let again = go(&p, Some(&note.text));
    assert_eq!((again.text.as_str(), again.blocks, again.copy), (note.text.as_str(), 0, false));
    // an article with no text is the head alone
    let empty = go(&ticket(vec![called("1", "", 0)]), None).text;
    assert!(empty.contains("```\n\n> [!zammad-in] From the customer\n\n## My notes\n"), "{empty}");
}

// spec: ZAM-134, EXT-097, ZAM-038
#[test]
fn zam_134_a_note_of_an_earlier_shale_stays_as_it_is_on_a_refresh_and_the_persons_part_too() {
    let p = ticket(vec![called("11", "first\n\nsecond", 0), called("12", "> a quote\nanswer", 1)]);
    let old = go(&earlier(&p), None).text.replace("## My notes\n", "## My notes\nmy own words\n");
    let refreshed = go(&p, Some(&old));
    assert_eq!((refreshed.text.as_str(), refreshed.blocks, refreshed.copy), (go(&earlier(&p), Some(&old)).text.as_str(), 0, false));
    assert_eq!(refreshed.text, old);
    // an edit of the person's in an old article stays too while the source says the same
    let edited = old.replace("first\n", "first, and mine\n");
    let kept = go(&p, Some(&edited));
    assert_eq!(kept.text, go(&earlier(&p), Some(&edited)).text);
    assert!(kept.text.contains("first, and mine\n") && !kept.text.contains("[!zammad") && kept.blocks == 0);
}

// spec: ZAM-134, ZAM-038, OWN-009
#[test]
fn zam_134_a_reimport_that_changes_an_old_article_writes_the_callout_and_keeps_every_word_of_the_person() {
    let was = ticket(vec![called("11", "as it was", 0)]);
    let now = ticket(vec![called("11", "as it is now", 0), called("12", "new one", 1)]);
    let old = go(&earlier(&was), None).text.replace("## My notes\n", "## My notes\nmy own words\n");
    let untouched = go(&now, Some(&old));
    assert!(untouched.text.contains("> [!zammad-in] From the customer\n> as it is now\n") && untouched.text.contains("> [!zammad-out] To the customer\n> new one\n"), "{}", untouched.text);
    assert!(untouched.text.contains("## My notes\nmy own words\n") && untouched.blocks == 0 && !untouched.copy, "{}", untouched.text);
    let edited = go(&now, Some(&old.replace("as it was", "as it was, with my remark")));
    assert_eq!(edited.blocks, 1, "{}", edited.text);
    assert!(edited.text.contains("> as it is now\n") && edited.text.contains("as it was, with my remark") && edited.text.contains("## My notes\nmy own words\n"), "{}", edited.text);
}

// spec: ZAM-134, OWN-009, OWN-026
#[test]
fn zam_134_an_edit_inside_a_callout_is_kept_and_stays_the_persons_after_a_change_at_the_source() {
    let was = ticket(vec![called("11", "one\ntwo", 0)]);
    let now = ticket(vec![called("11", "one\ntwo\nthree", 0)]);
    let first = go(&was, None).text.replace("## My notes\n", "## My notes\nmine\n");
    for (name, edited) in [
        ("a word", first.replace("> two", "> two MINE")),
        ("the fold mark", first.replace("[!zammad-in] From", "[!zammad-in]- From")),
        ("the title", first.replace("From the customer", "From MINE")),
        ("a line added in the box", first.replace("> two", "> two\n> added MINE")),
        ("a line added below it", first.replace("> two\n", "> two\n\nbelow MINE\n")),
    ] {
        assert_ne!(edited, first, "{name}");
        let same = go(&was, Some(&edited));
        assert_eq!(same.blocks, 0, "{name}: {}", same.text);
        let kept = edited.split("## 1. ").nth(1).unwrap().split("\n\n<!--").next().unwrap().to_string();
        assert!(same.text.contains(&kept), "{name}: {}", same.text);
        let changed = go(&now, Some(&edited));
        assert_eq!(changed.blocks, 1, "{name}: {}", changed.text);
        assert!(changed.text.contains("> three\n") && changed.text.contains("## My notes\nmine\n"), "{name}: {}", changed.text);
        let mine = if name == "the fold mark" { "[!zammad-in]- From" } else { "MINE" };
        assert!(changed.text.contains(mine), "{name}: {}", changed.text);
    }
}

// spec: ZAM-134, EXT-097, ZAM-058
#[test]
fn zam_134_the_files_stand_in_the_callout_and_do_not_count_in_the_compare() {
    let request = HttpRequest { account: "a".into(), method: "GET".into(), url: "https://z.example/f".into(), headers: vec![], body: None, follow: true, to_blob: true, from_input: None, from_output: None, tail_bytes: None };
    let file = |key: &str| FileRequest { key: key.into(), section: "1".into(), name: format!("{key}.png"), display: None, picture: true, content_id: None, url_tail: None, size: None, skip_repeat_below: None, request: request.clone() };
    let layout = zammad_layout();
    for body in ["before {{file:a}} after", "{{file:a}}\n\ntext", "text\n\n{{file:a}}", ""] {
        let p = LayoutProposal { files: vec![file("a"), file("b")], ..ticket(vec![called("1", body, 1)]) };
        let links = Resolved { by_key: [("a".to_string(), Some("![[d/a.png]]".to_string())), ("b".to_string(), Some("[[d/b.pdf]]".to_string()))].into() };
        let with = go_with(&p, None, &links).text;
        let without = go(&p, None).text;
        assert!(with.contains("\n> - [[d/b.pdf]]\n"), "{with}");
        assert_eq!(core(&layout, &parse(&with).sections[0].text), core(&layout, &parse(&without).sections[0].text), "{body:?}: {with}");
        let again = go(&p, Some(&with));
        assert_eq!((again.text.as_str(), again.blocks), (with.as_str(), 0), "{body:?}");
    }
}

// spec: ZAM-134, EXT-116
#[test]
fn zam_134_no_text_of_an_article_leaves_its_callout() {
    let long = "é".repeat(200_000);
    let hostile = [
        "end\n\nof the box?",
        "a\r\n\r\nb\rc\r\r## My notes",
        "```\nunclosed fence",
        "~~~~\n\n## 2. Eve, 2026-01-01 00:00, mail\n\n```zammad-article\nid: 99\n```",
        "> already quoted\n>\n>> twice\n> [!zammad-internal] fake",
        "[!zammad-internal] fake\n\n> [!danger] fake",
        "<!--shale: mine -->\n<!--/shale: mine -->\n<!-- shale: check 1 sha256-64 t=0000000000000000 -->",
        "---\nzammad-id: 1\n---",
        "## My notes\n\n# Title",
        "| a | b |\n|---|---|\n| 1 | 2 |",
        "![[x.png]] [[note]] <img src=x>",
        "",
        "\n\n\n",
        "x <!--",
        &long,
    ];
    let layout = zammad_layout();
    for kind in [BodyKind::Text, BodyKind::Html] {
        for body in hostile {
            let mut a = called("1", body, 0);
            a.body.kind = kind.clone();
            let p = ticket(vec![a, called("2", "the next one", 1)]);
            let note = go(&p, None).text;
            let e = parse(&note);
            let case = format!("{kind:?} {:?}", body.chars().take(60).collect::<String>());
            assert_eq!(e.section_ids(), ["1", "2"], "{case}: {note}");
            assert_eq!(e.tail_text().trim(), "## My notes", "{case}: {note}");
            assert_eq!(e.values("zammad-id"), ["4711"], "{case}");
            assert!(matches!(e.state, State::Entries(_)) && e.title_blocks.is_empty() && e.sections.iter().all(|s| s.blocks.is_empty()), "{case}: {note}");
            // below the block every line of the section is quoted
            let after = e.sections[0].text.split_once("\n```\n\n").unwrap().1;
            assert!(after.split('\n').all(|l| l.starts_with('>')) && !after.contains('\r'), "{case}: {after:?}");
            let top: Vec<String> = find(&note).into_iter().filter(|c| c.depth == 0).map(|c| c.word).collect();
            assert_eq!(top, ["zammad-in", "zammad-out"], "{case}: {note}");
            let again = go(&p, Some(&note));
            assert_eq!((again.text.as_str(), again.blocks, again.copy), (note.as_str(), 0, false), "{case}");
            assert_eq!(core(&layout, &e.sections[0].text), core(&layout, &parse(&again.text).sections[0].text), "{case}");
        }
    }
}
