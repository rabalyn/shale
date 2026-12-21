//! Text from a forge made safe, relative times and the time of the protocol (FRG-012, FRG-013, FRG-014, FRG-134).

use super::detail::{markdown_link, open_checked};
use super::state::ForgeState;
use super::text::{ago, blocks, inert, line, link_hover, multiline, Block, MAX_BODY, MAX_LINE};
use super::*;

// spec: FRG-012
#[test]
fn frg_012_one_line_fields_lose_control_and_direction_characters_and_are_cut() {
    assert_eq!(line("Evil\u{202E}gnp.exe\u{7}\nnext\u{200B}line"), "Evilgnp.exe nextline", "bidi, zero width and control characters are gone, a line break is a blank");
    assert_eq!(line("  a \t b  "), "a b");
    assert_eq!(line("\u{202E}\u{2066}"), "", "nothing but format characters is nothing");
    let long = "x".repeat(MAX_LINE * 2);
    let cut = line(&long);
    assert_eq!(cut.chars().count(), MAX_LINE, "cut to the cap, with an ellipsis");
    assert!(cut.ends_with('…'));
    assert_eq!(line("plain Ünïcode 日本"), "plain Ünïcode 日本", "ordinary text is kept");
}

// spec: FRG-012
#[test]
fn frg_012_what_comes_in_is_cleaned_at_the_door_so_no_view_can_forget_it() {
    let mut st = ForgeState::new();
    let r = ForgeRef::new("a", "o/n", ItemKind::Issue);
    let key = ListKey { r: r.clone(), filter: Filter::default(), page: 1 };
    let item = Item {
        id: "1".into(),
        title: "Evil\u{202E}gnp.exe\u{7}".into(),
        state: ItemState::Open,
        labels: vec![Label { name: "urgent\u{202E}!".into(), colour: None }],
        author: "adm\u{200B}in".into(),
        assignees: vec!["x\u{202E}y".into()],
        updated: 0,
        comments: 0,
        ci: Ci::None,
        url: String::new(),
        head: "main\u{7}".into(),
        sha: String::new(),
        duration_s: None,
    };
    let src = testkit::Scripted { inner: fake::FakeSource::new(st.waker()), extra: Default::default() };
    src.extra.lock().unwrap().push(ForgeUpdate::List { key: key.clone(), items: vec![item], next_page: None, total: None, approximate: false, stale: false, fetched: 0 });
    st.set_source(Box::new(src));
    st.tick();
    st.tick();
    let got = &st.lists[&key].items[0];
    assert_eq!((got.title.as_str(), got.author.as_str(), got.labels[0].name.as_str(), got.assignees[0].as_str(), got.head.as_str()), ("Evilgnp.exe", "admin", "urgent!", "xy", "main"));
}

// spec: FRG-013
#[test]
fn frg_013_a_body_is_made_inert_and_raw_html_stays_text() {
    let (parts, cut) = blocks("<script>alert(1)</script> and <details>\n\n[[Private note]] ![[@Library/a.png]] file:///etc/passwd\n\n```\n<b>code</b> [[x]]\n```");
    assert!(!cut);
    let all: String = parts.iter().map(|b| format!("{b:?}\n")).collect();
    assert!(all.contains("<script>alert(1)</script>") && all.contains("<details>"), "raw HTML is text, never dropped or rendered: {all}");
    assert!(all.contains("\\\\[[Private note]]") || all.contains("\\[[Private note]]"), "a vault link stays text: {all}");
    assert!(all.contains("file\\\\://"), "a file address is broken: {all}");
    assert!(matches!(parts.last(), Some(Block::Code(c)) if c.contains("<b>code</b>")), "a code block keeps its text: {parts:?}");
    assert_eq!(inert("a [[b]]"), "a \\[[b]]");
}

// spec: FRG-013
#[test]
fn frg_013_headings_quotes_lists_rules_and_paragraphs_are_told_apart() {
    let (parts, _) = blocks("# Title\n\nfirst line\nsecond line\n\n> quoted\n\n- one\n* two\n3. three\n\n---\n\nend");
    assert_eq!(
        parts,
        [
            Block::Heading("Title".into()),
            Block::Para("first line\nsecond line".into()),
            Block::Quote("quoted".into()),
            Block::Bullet("one".into()),
            Block::Bullet("two".into()),
            Block::Bullet("three".into()),
            Block::Rule,
            Block::Para("end".into())
        ]
    );
}

// spec: FRG-013
#[test]
fn frg_013_control_and_direction_characters_of_a_body_are_removed_and_a_long_body_is_cut_with_a_flag() {
    let (parts, cut) = blocks("text \u{202E}reversed\u{7} \u{200B}end");
    assert!(!cut);
    assert_eq!(parts, [Block::Para("text reversed end".into())]);
    let big = format!("{}\n", "word ".repeat(MAX_BODY / 4));
    let (parts, cut) = blocks(&big);
    assert!(cut, "a body over the cap is cut and says so");
    assert!(parts.iter().map(|b| format!("{b:?}").len()).sum::<usize>() < MAX_BODY * 2);
    let many = "a\n\n".repeat(5000);
    assert!(blocks(&many).1, "too many blocks are cut as well");
    assert!(multiline(&"y".repeat(MAX_BODY + 10)).len() <= MAX_BODY);
    assert_eq!(multiline("a\u{202E}b\nc\u{7}"), "ab\nc");
}

// spec: FRG-014
#[test]
fn frg_014_a_picture_inside_a_line_is_a_link_and_one_alone_on_its_line_is_left_to_the_setting_for_pictures_from_the_web() {
    assert_eq!(inert("![tracking](https://t.example/p.png)"), "[picture: tracking](https://t.example/p.png)");
    let (parts, _) = blocks("see ![x](https://t.example/p.png) here");
    assert_eq!(parts, [Block::Para("see [picture: x](https://t.example/p.png) here".into())], "inside a line it is a link and nothing loads");
    let (parts, _) = blocks("before\n![x\u{202E}y](https://t.example/p.png)\nafter");
    assert_eq!(parts, [Block::Para("before".into()), Block::Image { alt: "xy".into(), url: "https://t.example/p.png".into() }, Block::Para("after".into())], "alone on its line it is a picture, which `web_images` loads or not");
    let (parts, _) = blocks("![x](file:///etc/passwd)\n![y](javascript:alert(1))\n![z](ftp://h.example/p.png)");
    assert!(parts.iter().all(|b| !matches!(b, Block::Image { .. })), "an address that is no http or https address is never a picture to load: {parts:?}");
}

// spec: FRG-014
#[test]
fn frg_014_the_pointer_on_a_link_says_the_real_host_and_a_refused_address_says_it_is_not_opened() {
    assert_eq!(link_hover("https://github.com/ada/shale/issues/1"), "Opens github.com");
    assert_eq!(link_hover("https://evil.example/login"), "Opens evil.example", "the words of the link do not matter, the address does");
    assert_eq!(link_hover("javascript:alert(1)"), "Shale does not open this address: javascript:alert(1)");
    assert!(link_hover("https://good.example@evil.example/").starts_with("Shale does not open this address"), "an address with a user name is refused");
    assert!(link_hover(&format!("file:///{}", "a".repeat(500))).chars().count() < 200, "a long address is cut");
}

// spec: FRG-014
#[test]
fn frg_014_at_user_and_a_number_sign_stay_plain_text_and_a_vault_link_is_broken() {
    let (parts, _) = blocks("thanks @ada, see #12 and [[ada]] or #tag");
    assert_eq!(parts, [Block::Para("thanks @ada, see #12 and \\[[ada]] or #tag".into())], "no `@user` or `#12` becomes a link; `[[` is guarded");
}

// spec: FRG-014
#[test]
fn frg_014_a_link_opens_only_through_check_url_and_a_refusal_is_said_in_words() {
    let mut st = ForgeState::new();
    let mut asks = vec![];
    open_checked(&mut st, &mut asks, "https://example.test/ok");
    open_checked(&mut st, &mut asks, "javascript:alert(1)");
    open_checked(&mut st, &mut asks, "https://good.example@evil.example/");
    open_checked(&mut st, &mut asks, "file:///etc/passwd");
    assert_eq!(asks, [view::Ask::OpenUrl("https://example.test/ok".into())], "only the address that passed is opened");
    assert_eq!(st.messages.len(), 3, "every refusal is said: {:?}", st.messages);
}

// spec: FRG-135
#[test]
fn frg_135_a_markdown_link_escapes_the_label_and_cannot_end_early() {
    assert_eq!(markdown_link("ada/shale#1 Fix [x] \u{202E}now", "https://e.test/a(b)"), "[ada/shale#1 Fix \\[x\\] now](https://e.test/a%28b%29)");
}

// spec: FRG-134
#[test]
fn frg_134_how_long_ago_is_said_in_words_of_the_language_from_the_counted_time() {
    assert_eq!(ago(100, 0), "", "no time is not a time");
    assert_eq!(ago(1000, 998), "just now");
    assert_eq!(ago(1012, 1000), "12 seconds ago");
    assert_eq!(ago(1001, 1000 - 1), "just now");
    assert_eq!(ago(10_000, 10_000 - 60), "1 minute ago");
    assert_eq!(ago(100_000, 100_000 - 7200), "2 hours ago");
    assert_eq!(ago(1_000_000, 1_000_000 - 86_400 * 3), "3 days ago");
    assert_eq!(ago(5, 10), "just now", "a time in the future is now");
}

// spec: FRG-134
#[test]
fn frg_134_the_time_of_the_protocol_becomes_seconds() {
    assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(parse_time("2026-12-10T10:00:00Z"), Some(1_796_896_800));
    assert_eq!(parse_time("2026-12-10T12:00:00+02:00"), Some(1_796_896_800), "an offset is taken off");
    assert_eq!(parse_time("2026-12-10T10:00:00.123Z"), Some(1_796_896_800), "fractions are dropped");
    assert_eq!(parse_time("2026-12-10"), None);
    assert_eq!(parse_time("not a time at all!!"), None);
    assert_eq!(parse_time("2026-13-10T10:00:00Z"), None);
}
