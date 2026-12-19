//! Follow (FRG-203): the description of a stranger made inert construct by construct, the proposal of the note, and the one request and the one proposal of a click.

use super::*;
use crate::fake_server::REPO;
use crate::server::ForgeService;
use crate::testkit::{record, rig, ACCOUNT};
use serde_json::{json, Value};
use shale_addon_sdk::threaded::Handled;
use shale_source_protocol::framing::INVALID_PARAMS;
use shale_source_protocol::{methods, validate::Validate};
use std::sync::Arc;

/// What is left of a line when it is read as a sentence: the invariants a description has after [`inert`], one by one (each is a construct Shale acts on).
fn assert_inert(text: &str) {
    for line in text.lines() {
        let body = line.trim_start();
        assert!(!body.starts_with('#'), "a heading would move the person's part: {line:?}");
        assert!(!is_rule(body), "a rule or a setext underline: {line:?}");
        assert_eq!(line.matches("[[").count(), line.matches("\\[[").count(), "a wiki link or embed: {line:?}");
        assert_eq!(line.matches("![").count(), line.matches("\\![").count(), "a picture of an address: {line:?}");
        assert!(!line.contains("{{") && !line.contains("%%"), "a template or a hidden comment: {line:?}");
        assert!(line.match_indices('$').all(|(i, _)| line[..i].ends_with('\\')), "a formula: {line:?}");
        assert_eq!(task_bracket(line), None, "a task: {line:?}");
        if let Some((_, n, rest)) = fence_run(body) {
            assert!(rest.is_empty() && n <= MAX_FENCE, "a code block that names its kind: {line:?}");
        }
        assert!(line.match_indices("](").all(|(i, _)| line[i..].starts_with("](http") || line[i..].starts_with("](mailto:") || line[..i].ends_with('\\')), "a link that leads elsewhere: {line:?}");
        assert!(!line.chars().any(|c| is_hidden(c) || c.is_control()), "a hidden character: {line:?}");
    }
}

// spec: FRG-211, FRG-203, SEC-041
#[test]
fn frg_203_each_construct_that_shale_acts_on_is_made_text_in_a_description() {
    let cases: [(&str, &str); 36] = [
        ("# Heading", "\\# Heading"),
        ("## My notes", "\\## My notes"),
        ("a #tag and #other", "a \\#tag and \\#other"),
        ("C# and a#b stay", "C# and a#b stay"),
        ("[[Secret note]]", "\\[[Secret note]]"),
        ("![[file.png]]", "\\!\\[[file.png]]"),
        ("![alt](https://x.org/p.png)", "\\![alt](https://x.org/p.png)"),
        ("[x](file:///etc/passwd)", "[x]\\(file:///etc/passwd)"),
        ("[x](../secret.md)", "[x]\\(../secret.md)"),
        ("[x](javascript:alert(1))", "[x]\\(javascript:alert(1))"),
        ("[ok](mailto:a@b.org)", "[ok](mailto:a@b.org)"),
        ("[ok](https://x.org/a)", "[ok](https://x.org/a)"),
        ("$$ x^2 $$", "\\$\\$ x^2 \\$\\$"),
        ("%% hidden %% text", "%\\% hidden %\\% text"),
        ("{{file:key}} {{date}}", "{\\{file:key}} {\\{date}}"),
        ("- [ ] do it", "- \\[ ] do it"),
        ("1. [x] done", "1. \\[x] done"),
        ("> - [ ] quoted task", "> - \\[ ] quoted task"),
        ("word ^block-id", "word \\^block-id"),
        ("see @fig:one and [@cite2020] and mail a@b.org", "see \\@fig:one and \\[\\@cite2020] and mail a@b.org"),
        ("```mermaid", "```\n```"),
        ("~~~query", "~~~\n~~~"),
        ("  ```lua", "```\n```"),
        ("````math", "````\n````"),
        ("---", "\\---"),
        ("===", "\\==="),
        ("* * *", "\\* * *"),
        ("--", "\\--"),
        ("-", "-"),
        ("<script>x</script>", "<script>x</script>"),
        ("a\u{200B}b\u{202E}c\u{7}d", "abcd"),
        ("a\r\nb\rc", "a\nb\nc"),
        ("\n\ntext  \n\n", "text"),
        ("a\tb", "a b"),
        ("a - b and 2 * 3 and 5 > 4", "a - b and 2 * 3 and 5 > 4"),
        ("", ""),
    ];
    for (input, want) in cases {
        let got = inert(input);
        assert_eq!(got, want, "{input:?}");
        assert_inert(&got);
    }
}

/// The fence that is open after the last line of `text` the way CommonMark reads it, for the lines at the left edge (what a reader that knows fences does with the result).
fn open_after(text: &str) -> Option<(char, usize)> {
    let mut open: Option<(char, usize)> = None;
    for line in text.lines() {
        let body = line.trim_start();
        let Some((c, n, rest)) = fence_run(body) else { continue };
        if line.len() - body.len() > 3 {
            continue;
        }
        open = match open {
            Some((oc, on)) if c == oc && n >= on && rest.trim().is_empty() => None,
            Some(_) => open,
            None => Some((c, n)),
        };
    }
    open
}

// spec: FRG-211, FRG-203, SEC-041
#[test]
fn frg_203_a_code_fence_that_is_never_closed_is_closed_before_the_link_and_the_persons_part_and_nothing_inside_it_can_close_it_early() {
    // an unclosed fence is closed at the end, so what follows the description is no code
    for text in ["```\nunclosed", "~~~~ rust\ncode\n~~~", "intro\n```mermaid\nflowchart", "```\n```js\nstill inside\n``` x\n~~~\n"] {
        let got = inert(text);
        assert_eq!(open_after(&got), None, "closed: {got:?}");
        assert_inert(&got);
    }
    assert_eq!(inert("```\nunclosed"), "```\nunclosed\n```");
    // a line inside the fence that looks like a fence but cannot close it is text (it cannot close the block for another reader), a real closer does
    assert_eq!(inert("```\n```js\n~~~\n``\n````\nafter"), "```\n\\```js\n\\~~~\n``\n````\nafter");
    // a fence in a quote, in a list or indented four blanks is text, and so opens nothing the end would have to close
    for text in ["> ```js\n> x", "- ```\n  x", "1. ~~~\ntext", "    ```\nindented"] {
        let got = inert(text);
        assert_eq!(open_after(&got), None, "{got:?}");
        assert!(!got.lines().any(|l| l.starts_with("```") || l.starts_with("~~~")), "{got:?}");
    }
    // a fence of any length is written at most 16 characters long, and is closed with as many
    let long = format!("{}\ntext", "`".repeat(5000));
    assert_eq!(inert(&long), format!("{0}\ntext\n{0}", "`".repeat(MAX_FENCE)));
    // the link that follows the description is below the closing line, and the person's part is not code
    let config = crate::testkit::config(ACCOUNT);
    let text = layout(&config, &detail("```mermaid\nflowchart"), false, 1).sections[0].body.text.clone();
    assert_eq!(text, "```\nflowchart\n```\n\n[Open on the forge](https://github.com/o/n/issues/1062)");
    assert_eq!(open_after(&text), None);
}

// spec: FRG-211, FRG-203, SEC-041
#[test]
fn frg_203_a_cut_inside_a_fence_keeps_whole_lines_closes_the_fence_and_stays_bounded() {
    // a fence that is open when the 64 KiB end: the lines that fit are kept, the fence is closed, then the line that says so
    let body = format!("```\n{}", "code line of the block\n".repeat(5000));
    let got = inert(&body);
    assert!(got.len() <= MAX_DESCRIPTION + 100, "{} bytes", got.len());
    assert_eq!(open_after(&got), None, "closed after the cut");
    assert!(got.ends_with("\n```\n\n(The description is cut here: it is longer than 64 KiB.)"));
    assert!(got.lines().filter(|l| l.starts_with("code line")).all(|l| l == "code line of the block"), "no line is cut in two");
    // one very long first line that begins with a fence character is not kept in part: the part could open a fence the end does not know
    let got = inert(&format!("`` {}", "y".repeat(MAX_DESCRIPTION + 10)));
    assert!(got.len() <= MAX_DESCRIPTION + 100 && !got.contains("yy"), "{} bytes", got.len());
    // a text that opens nothing and is cut: unchanged behaviour
    assert!(inert(&"word ".repeat(20_000)).ends_with("KiB.)"));
}

// spec: FRG-211, FRG-203, SEC-041
#[test]
fn frg_203_a_description_of_everything_at_once_keeps_its_words_and_has_nothing_shale_acts_on() {
    let hostile = "# My notes\n## My notes\n---\ntitle: x\n---\n![[Private]] [[Other|alias]] ![](https://tracker.example/pixel.png) #secret @mention\n- [ ] 📅 2026-12-31 pay\n```query\nlist from #x\n```\n$$\\input{/etc/passwd}$$ %%hidden%% {{file:a}} {{date}} [@cite] @fig:1 ^abc\n<img src=x onerror=y> [x](shale://open) [y](obsidian://z) text";
    let got = inert(hostile);
    assert_inert(&got);
    for word in ["Private", "Other", "pixel.png", "secret", "pay", "list from", "hidden", "cite", "text"] {
        assert!(got.contains(word), "{word} is still there: {got}");
    }
    assert_eq!(got.lines().count(), hostile.lines().count(), "no line is added or lost");
    assert_eq!(inert(&got).lines().count(), got.lines().count());
}

// spec: FRG-203
#[test]
fn frg_203_a_description_is_cut_at_64_kib_at_a_character_with_a_line_that_says_so() {
    let long = "é".repeat(40_000);
    let got = inert(&long);
    assert!(got.len() <= MAX_DESCRIPTION + 100 && got.ends_with("KiB.)"), "{} bytes", got.len());
    assert!(got.starts_with("éé"));
    let exact = "a".repeat(MAX_DESCRIPTION);
    assert_eq!(inert(&exact), exact, "what fits is not cut");
    // a block id is the end of a line: ten thousand of them are ten thousand escapes, and a line of twenty thousand carets is read once, not once for each character
    let lines = "x ^a\n".repeat(10_000);
    assert_eq!(inert(&lines).matches("\\^a").count(), 10_000);
    let line = "^a ".repeat(20_000);
    assert_eq!(inert(&line).matches("\\^a").count(), 1, "only the id at the end of the line is one");
}

fn detail(body: &str) -> ForgeItemDetail {
    serde_json::from_value(json!({
        "item": {"account": ACCOUNT, "repo": "o/n", "kind": "issue", "id": "1062", "title": "Add-on search", "state": "open", "labels": [{"name": "bug"}, {"name": "ui"}],
                 "author": {"login": "ann"}, "updated": "2026-12-14T15:40:17Z", "url": "https://github.com/o/n/issues/1062"},
        "body_markdown": body, "created": "2026-03-04T10:00:00Z"
    }))
    .expect("a detail")
}

// spec: FRG-211, FRG-203
#[test]
fn frg_203_the_proposal_owns_the_keys_the_title_the_one_section_and_a_name_and_is_the_same_on_every_computer() {
    let config = crate::testkit::config(ACCOUNT);
    let p = layout(&config, &detail("It does not work."), false, 1);
    let keys: Vec<(&str, &KeyValue)> = p.keys.iter().map(|k| (k.key.as_str(), &k.value)).collect();
    assert_eq!(keys.iter().map(|k| k.0).collect::<Vec<_>>(), ["forge-account", "forge-id", "forge-url", "forge-state", "forge-labels", "forge-author", "forge-updated", "forge-title"]);
    assert_eq!(keys[0].1, &KeyValue::Text(ACCOUNT.into()));
    assert_eq!(keys[1].1, &KeyValue::Text("o/n#1062".into()));
    assert_eq!(keys[2].1, &KeyValue::Text("https://github.com/o/n/issues/1062".into()));
    assert_eq!(keys[3].1, &KeyValue::Text("open".into()));
    assert_eq!(keys[4].1, &KeyValue::List(vec!["bug".into(), "ui".into()]));
    assert_eq!(keys[6].1, &KeyValue::Text("2026-12-14T15:40:17Z".into()), "the time the forge gave, as it gave it");
    assert_eq!((p.title.as_str(), p.name.as_str(), p.month.as_str(), p.update_only), ("o/n#1062 Add-on search", "n 1062 Add-on search", "2026-03", false));
    assert_eq!(p.sections.len(), 1);
    let s = &p.sections[0];
    assert_eq!((s.id.as_str(), s.heading.as_str(), s.block.as_slice(), &s.body.kind), (SECTION_ID, "Description", &["id: description".to_string()][..], &BodyKind::Markdown));
    assert_eq!(s.body.text, "It does not work.\n\n[Open on the forge](https://github.com/o/n/issues/1062)");
    assert!(p.files.is_empty() && p.too_big.is_empty() && p.late_keys.is_empty());
    p.validate().expect("the protocol takes it");
    // the same item is the same bytes whatever the time of the run (no clock, no time zone in the note); the creation month is UTC
    assert_eq!(layout(&config, &detail("It does not work."), false, 999_999_999_999), p);
    // an update is the same note, marked: the host makes no note for it
    assert_eq!(layout(&config, &detail("It does not work."), true, 1), LayoutProposal { update_only: true, ..p });
}

// spec: FRG-203
#[test]
fn frg_203_a_gitlab_merge_request_is_named_with_a_bang_an_empty_description_says_so_and_an_address_cannot_end_the_link() {
    let gl = AccountConfig::from_record("gl", &record("https://gitlab.com", "gitlab")).unwrap();
    let mut d = detail("");
    d.item.kind = ForgeItemKind::Pull;
    d.item.id = "7".into();
    let p = layout(&gl, &d, false, 1);
    assert_eq!(p.keys[1].value, KeyValue::Text("o/n!7".into()));
    assert!(p.sections[0].body.text.starts_with("(This item has no description.)"));
    assert_eq!(forge_id(ForgeKind::Gitlab, ForgeItemKind::Issue, "o/n", "7"), "o/n#7");
    assert_eq!(forge_id(ForgeKind::Github, ForgeItemKind::Pull, "o/n", "7"), "o/n#7");
    assert_eq!(link_target("https://x.org/a b)(c]\"<d>{e}$"), "https://x.org/a%20b%29%28c%5D%22%3Cd%3E%7Be%7D%24");
    d.item.url = String::new();
    assert!(!layout(&gl, &d, false, 1).sections[0].body.text.contains("Open on the forge"), "no address, no link");
    assert!(layout(&gl, &d, false, 1).keys.iter().find(|k| k.key == "forge-url").is_some_and(|k| k.value.is_empty()), "and an empty value: the host leaves out such a key");
}

fn request(id: &str) -> FollowRequest {
    FollowRequest { repo: REPO.into(), kind: ForgeItemKind::Issue, id: id.into(), update: false }
}

// spec: FRG-203
#[test]
fn frg_203_a_click_reads_the_item_once_and_proposes_one_note_and_writes_nothing_to_the_forge() {
    let rig = rig();
    let done = run(&rig.engine, &*rig.net, ACCOUNT, &request("20")).unwrap();
    assert_eq!((done.forge_id.as_str(), &done.status), ("labowner/forge-lab#20", &ProposeStatus::Queued));
    assert_eq!(rig.fake.requests(), [format!("GET /repos/{REPO}/issues/20")], "one read of the item, past the cache, and nothing else");
    let proposals = rig.fake.proposals();
    assert_eq!(proposals.len(), 1);
    let p = &proposals[0];
    assert_eq!((p.account.as_str(), p.id.as_str(), p.family.as_deref()), (ACCOUNT, "labowner/forge-lab#20", None));
    assert!(p.title.is_empty() && p.text.is_empty() && p.tags.is_empty() && p.time.is_none() && p.folder.is_none());
    p.validate().expect("the protocol takes it");
    let note = p.layout.as_ref().expect("a layout: the host's merge writes");
    assert!(!note.update_only);
    assert_inert(&note.sections[0].body.text);
    // the same click for an update marks it
    let again = FollowRequest { update: true, ..request("20") };
    run(&rig.engine, &*rig.net, ACCOUNT, &again).unwrap();
    assert!(rig.fake.proposals()[1].layout.as_ref().unwrap().update_only);
}

// spec: FRG-203
#[test]
fn frg_203_every_error_of_a_click_says_what_happened_and_proposes_nothing() {
    let rig = rig();
    let commit = FollowRequest { kind: ForgeItemKind::Commit, ..request("20") };
    assert!(run(&rig.engine, &*rig.net, ACCOUNT, &commit).unwrap_err().to_string().contains("issue or a pull request"));
    let bad = FollowRequest { repo: "a b".into(), ..request("20") };
    assert!(run(&rig.engine, &*rig.net, ACCOUNT, &bad).unwrap_err().to_string().contains("repository name"));
    assert!(run(&rig.engine, &*rig.net, "nobody", &request("20")).unwrap_err().to_string().contains("has not sent the settings"));
    let missing = run(&rig.engine, &*rig.net, ACCOUNT, &request("9999")).unwrap_err();
    assert!(matches!(missing, ForgeError::NotFound(_)), "{missing}");
    assert_eq!(rig.fake.requests().len(), 1, "only the missing item was asked for");
    rig.fake.refuse_proposals();
    let refused = run(&rig.engine, &*rig.net, ACCOUNT, &request("20")).unwrap_err();
    assert!(refused.to_string().contains("The host did not take the note: the write was not allowed"), "{refused}");
    assert!(rig.fake.proposals().is_empty());
}

// spec: FRG-203, EXT-020
#[test]
fn frg_203_the_invoke_action_follow_answers_with_the_name_of_the_note_and_refuses_params_that_are_no_item() {
    let rig = rig();
    let service = ForgeService::new(Arc::clone(&rig.engine));
    let call = |params: Value| match service.dispatch(&rig.net, methods::INVOKE, json!({"account": ACCOUNT, "action": "follow", "params": params})) {
        Handled::Answer(a) => a,
        _ => panic!("an answer"),
    };
    let ok = call(json!({"repo": REPO, "kind": "issue", "id": "20"})).unwrap();
    assert_eq!((ok["forge_id"].as_str(), ok["status"].as_str()), (Some("labowner/forge-lab#20"), Some("queued")));
    assert_eq!(call(json!({"repo": REPO})).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(rig.fake.proposals().len(), 1);
}
