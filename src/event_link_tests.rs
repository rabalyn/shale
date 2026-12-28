//! The address of a calendar event and the safe writing of its texts (CAL-055, CAL-056).

use super::*;

const UIDS: [&str; 7] = ["plain@example.com", "with spaces and (brackets)", "a#b%c|d", "a/2026-01-01", "größe-日本", "[x](y)", "\\ \" ' < > ? &"];

// spec: CAL-056
#[test]
fn cal_056_the_address_of_any_uid_is_read_back_and_survives_markdown() {
    for uid in UIDS {
        for date in [None, Some((2026, 12, 26))] {
            let a = address(uid, date).unwrap();
            assert!(!a.contains([' ', '(', ')', '[', ']', '#', '|', '<', '>']), "{a}");
            assert_eq!(parse(&a), Some(Target { uid: uid.to_string(), date }), "{a}");
            let found = links(&format!("x [When]({a}) y"));
            assert_eq!(found.iter().map(|l| l.address.clone()).collect::<Vec<_>>(), vec![a]);
        }
    }
}

// spec: CAL-056
#[test]
fn cal_056_anything_else_is_no_event_address() {
    let long = "a".repeat(1001);
    assert_eq!(address("", None), None);
    assert_eq!(address("a\nb", None), None);
    assert_eq!(address(&long, None), None);
    for bad in [
        "shale://event/",
        "shale://source/abc",
        "shale://events/a",
        "shale://event/a b",
        "shale://event/a?x=1",
        "shale://event/a/2026-13-01",
        "shale://event/a/2026-02-30",
        "shale://event/a/2026-01-01/x",
        "shale://event/%zz",
        "shale://event/%0A",
        "shale://event/%ff",
        "https://event/a",
        &format!("shale://event/{}", "a".repeat(2000)),
    ] {
        assert_eq!(parse(bad), None, "{bad}");
    }
}

// spec: CAL-055, TPL-109
#[test]
fn cal_055_a_text_of_an_event_starts_nothing_in_a_note() {
    let crafted = "a\n# head\r\n---\n![[x]] [[y]] {{date}} <img src=x> `c` *b* _e_ $m$ %%hidden%% #tag [l](u)\u{202e}";
    let out = inert(crafted);
    assert!(!out.contains('\n') && !out.contains('\u{202e}'), "{out}");
    for raw in ["[[", "{{", "<img", "`c`", "$m$", "%%", " #tag", "[l]("] {
        let unescaped = out.match_indices(raw).any(|(at, _)| out[..at].chars().rev().take_while(|c| *c == '\\').count() % 2 == 0);
        assert!(!unescaped, "{raw} in {out}");
    }
    assert_eq!(inert("snake_case # 1"), "snake_case # 1");
    assert_eq!(one_line(&"x".repeat(600)).chars().count(), 501);
}

// spec: CAL-055
#[test]
fn cal_055_only_a_web_address_is_written_and_nothing_in_it_is_markdown() {
    assert_eq!(written_address(" https://x.example/a?b=1&c=%20 ").as_deref(), Some("https://x.example/a?b=1&c=%20"));
    assert_eq!(written_address("http://x.example/{{date}}[a]<b>|c*d$e%zz").as_deref(), Some("http://x.example/%7B%7Bdate%7D%7D%5Ba%5D%3Cb%3E%7Cc%2Ad%24e%25zz"));
    for bad in [
        "javascript:alert(1)",
        "shale://event/a",
        "file:///etc/passwd",
        "https://",
        "https://:80/a",
        "https://user:pw@x.example/",
        "https://x.example/a b",
        "https://x.example/\nfoo",
        "https://x.example\\@evil",
        "ftp://x.example/",
        &format!("https://x.example/{}", "a".repeat(2000)),
    ] {
        assert_eq!(written_address(bad), None, "{bad}");
    }
}

// spec: CAL-056
#[test]
fn cal_056_dropping_the_links_leaves_their_words_and_leaves_code_alone() {
    let a = address("u 1", None).unwrap();
    let text = format!("**When:** [Sat \\[x\\] · 16:00]({a}) and [two](<{a}>)\n`[c]({a})`\n```\n[f]({a})\n```\n[web](https://x.example/)\n");
    let out = drop_links(&text);
    assert_eq!(out, format!("**When:** Sat \\[x\\] · 16:00 and two\n`[c]({a})`\n```\n[f]({a})\n```\n[web](https://x.example/)\n"));
    assert!(matches!(drop_links("nothing"), std::borrow::Cow::Borrowed(_)));
}

// spec: CAL-056
#[test]
fn cal_056_each_way_out_of_shale_writes_the_words_only() {
    let note = format!("# T\n\n[Standup · today]({})\n", address("u", None).unwrap());
    let export = crate::markdown::export_prep::prepare_for_export(&note);
    assert!(export.contains("Standup · today") && !export.contains("shale://"), "{export}");
    for gated in [crate::sinks::stripped::gate(&note), crate::sinks::stripped::gate_file(&note)] {
        let text = gated.unwrap().text;
        assert!(text.contains("Standup · today") && !text.contains("shale://"), "{text}");
    }
    let (attached, _) = crate::mail::compose::att_from_note_checked("n", &note).unwrap();
    assert!(!String::from_utf8_lossy(&attached.data).contains("shale://"));
    let chat = crate::chat::composer::markdown::convert(&note).unwrap();
    assert!(chat.body.contains("Standup") && !chat.body.contains("shale://") && !chat.html.unwrap_or_default().contains("shale://"));
}

// spec: CAL-056
#[test]
fn cal_056_the_link_is_followed_by_the_editor_and_the_reading_view_and_is_no_web_link() {
    let text = format!("see [the meeting]({}) now", address("u", None).unwrap());
    let found = crate::link_preview::links_in(&text);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(&text[found[0].label_range.clone()], "the meeting");
    assert!(!crate::lists::is_web_url(&found[0].url));
    assert!(crate::lists::find_web_links(&text).is_empty(), "no web link to check or to preview");
    assert!(crate::opener::open_url(&found[0].url).is_err(), "never handed to a browser");
}
