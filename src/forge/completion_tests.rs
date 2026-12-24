//! The `[[g ` completion (FRG-204, FRG-205, FRG-207): the order of the rows, what a pick writes, that a title from a forge cannot end the link or begin another one, and the
//! words of an empty list.

use super::completion::*;
use super::index::*;
use super::index_tests::{account, global, raw};
use super::{ItemState, Kind};
use crate::link_pages::Rest;
use crate::link_prefix::Source;
use std::sync::Arc;

const HOST: &str = "https://git.example.test";

fn snap(raws: &[Raw]) -> Snapshot {
    Snapshot::build(raws, &[account("home", HOST, Kind::Forgejo, &["ada/shale"])], 7)
}

fn issue(repo: &str, id: &str, title: &str, updated: i64, state: ItemState) -> Raw {
    let mut r = raw("home", repo, Thing::Issue, id, title, &format!("{HOST}/{repo}/issues/{id}"));
    r.item.updated = updated;
    r.item.state = state;
    r
}

fn five() -> Snapshot {
    let mut no_address = issue("ada/shale", "5", "No address", 50, ItemState::Open);
    no_address.item.url = String::new();
    snap(&[
        issue("ada/shale", "1", "Alpha", 100, ItemState::Open),
        issue("ada/shale", "2", "Beta", 900, ItemState::Closed),
        issue("ada/other", "3", "Gamma", 500, ItemState::Open),
        issue("ada/shale", "4", "Delta", 300, ItemState::Open),
        no_address,
    ])
}

fn labels(rows: &[crate::link_prefix::Row]) -> Vec<&str> {
    rows.iter().map(|r| r.label.as_str()).collect()
}

// spec: FRG-204
#[test]
fn frg_204_the_rows_are_the_match_then_followed_repositories_then_what_was_viewed_then_open_then_the_newest() {
    let s = five();
    let plain = rows(&s, "", LabelStyle::Short, &[]);
    assert_eq!(labels(&plain), ["shale#4 Delta", "shale#1 Alpha", "shale#2 Beta", "other#3 Gamma"], "followed first, open before closed, the newest first; no row for an item without an address");
    assert!(plain[0].detail.ends_with("ada/shale") && plain[0].detail.contains("open"), "the state and the repository: {:?}", plain[0].detail);
    let seen = [Viewed { account: "home".into(), repo: "ada/shale".into(), thing: Thing::Issue, id: "1".into() }];
    assert_eq!(labels(&rows(&s, "", LabelStyle::Short, &seen)), ["shale#1 Alpha", "shale#4 Delta", "shale#2 Beta", "other#3 Gamma"], "what was viewed comes before the others of its kind");
    // what is typed decides first
    assert_eq!(labels(&rows(&s, "gam", LabelStyle::Short, &[])), ["other#3 Gamma"]);
    assert_eq!(labels(&rows(&s, "#2", LabelStyle::Short, &[]))[0], "shale#2 Beta", "a number typed exactly is the first, closed or not");
    assert!(rows(&s, "zzzzqq", LabelStyle::Short, &[]).is_empty());
    let many: Vec<Raw> = (1..=30).map(|i| issue("ada/shale", &i.to_string(), "same", i, ItemState::Open)).collect();
    assert_eq!(rows(&snap(&many), "same", LabelStyle::Short, &[]).len(), crate::link_prefix::MAX_ROWS);
}

// spec: FRG-205
#[test]
fn frg_205_a_pick_writes_a_plain_markdown_link_to_the_forge_address_with_the_label_of_the_setting() {
    let s = five();
    let alpha = &s.entries()[0];
    assert_eq!(link_of(alpha, LabelStyle::Short).as_deref(), Some("[shale#1](https://git.example.test/ada/shale/issues/1)"));
    assert_eq!(link_of(alpha, LabelStyle::WithTitle).as_deref(), Some("[shale#1 Alpha](https://git.example.test/ada/shale/issues/1)"));
    assert_eq!(link_of(&s.entries()[4], LabelStyle::Short), None, "an item without an address is not written into a note");
    assert_eq!((LabelStyle::parse("title"), LabelStyle::parse(" Title "), LabelStyle::parse("short"), LabelStyle::parse("")), (LabelStyle::WithTitle, LabelStyle::WithTitle, LabelStyle::Short, LabelStyle::Short));
    // the row of the list carries the same link
    assert_eq!(rows(&s, "alpha", LabelStyle::WithTitle, &[])[0].link, link_of(alpha, LabelStyle::WithTitle).unwrap());
}

// spec: FRG-205
#[test]
fn frg_205_a_hostile_title_or_address_can_neither_end_the_link_nor_begin_another_construct() {
    let evil = "x](https://evil.example.test/) [y | a\\b `c` <d> $$ ![e](f)\nnext line";
    let mut hostile = issue("ada/shale", "1", evil, 1, ItemState::Open);
    hostile.item.url = format!("{HOST}/ada/shale/issues/1?q=a)b(c");
    let s = snap(&[hostile]);
    let link = link_of(&s.entries()[0], LabelStyle::WithTitle).expect("an address on the origin");
    assert!(!link.contains('\n') && !link.contains("](https://evil"), "{link}");
    let found = crate::lists::find_web_links(&link);
    assert_eq!(found.len(), 1, "one link and nothing else: {link}");
    assert!(found[0].url.starts_with("https://git.example.test/ada/shale/issues/1?q=a%29b%28c"), "the address is encoded: {}", found[0].url);
    assert_eq!(found[0].range, 0..link.len(), "the link is the whole text written");
    assert!(crate::markdown::find_links(&link).is_empty(), "no wiki link, no link to a note");
    assert!(!link.contains(['|', '`', '<', '>', '\\', '$']), "{link}");
}

// spec: FRG-205
#[test]
fn frg_205_a_title_can_make_no_tag_comment_task_date_citation_or_address_of_its_own_in_the_note() {
    use crate::markdown;
    let evil = "bug #secret %% hidden ==hl== **b** __u__ ~~s~~ {{date}} [^1] ^blockid @ada @a@b.social @doe2020 📅 2026-01-01 ✅ 2026-02-02 due:2026-03-03 @due(2026-04-04) https://evil.example.test/x mailto:a@b.test key:: value";
    let s = snap(&[issue("ada/shale", "1", evil, 1, ItemState::Open)]);
    let link = link_of(&s.entries()[0], LabelStyle::WithTitle).expect("an address on the origin");
    assert!(link.contains("bug ＃secret") && link.contains("％％ hidden"), "the words stay readable: {link}");
    // the link stands in a line of text, in a task line, in a quote and at the end of the note, each with text around it, and a tag of the person's own stands beside it
    let note = format!("before {link} after\n- [ ] task {link} tail\n> quote {link} #realtag\nlast {link}");
    let tags: Vec<String> = markdown::find_tags(&note).into_iter().map(|(_, t)| t).collect();
    assert_eq!(tags, ["realtag"], "the title made no tag of the vault: {note}");
    assert!(markdown::comments::find(&note).is_empty(), "no `%%` comment that swallows the note");
    assert!(matches!(markdown::comments::mask(&note), std::borrow::Cow::Borrowed(_)));
    let tasks = markdown::find_tasks(&note);
    assert_eq!(tasks.len(), 1);
    assert!(tasks[0].due.is_none() && !tasks[0].done && markdown::done_stamp(&tasks[0].text).is_none(), "no date and no done stamp from a title: {:?}", tasks[0]);
    let has = |_: &str| true;
    assert!(markdown::citations::scan(&note, Some(&has)).is_empty(), "no citation, reference, label or mention");
    let notes = markdown::find_footnotes(&note);
    assert!(notes.refs.is_empty() && notes.defs.is_empty() && notes.inline.is_empty(), "no footnote");
    assert!(markdown::find_math(&note).is_empty() && markdown::find_links(&note).is_empty(), "no formula and no link of the vault");
    let found = crate::lists::find_web_links(&note);
    assert_eq!(found.len(), 4, "only the four links themselves, no address of the title: {note}");
    assert!(found.iter().all(|w| w.url == "https://git.example.test/ada/shale/issues/1"));
    assert!(!note.contains("{{") && !note.contains("[^") && !note.contains("=="), "{note}");
}

// spec: FRG-204
#[test]
fn frg_204_an_empty_index_and_a_text_that_finds_nothing_say_what_to_do() {
    let empty = listing(None, "x", LabelStyle::Short, &[]);
    assert!(empty.rows.is_empty() && empty.hint.as_deref().is_some_and(|h| !h.is_empty()) && !empty.header.is_empty());
    let none_yet = snap(&[]);
    assert_eq!(listing(Some(&none_yet), "", LabelStyle::Short, &[]), empty, "a snapshot with nothing in it is the same list");
    let s = five();
    let nothing = listing(Some(&s), "zzzzqq", LabelStyle::Short, &[]);
    assert!(nothing.rows.is_empty() && nothing.hint.is_some() && nothing.hint != empty.hint, "another line: the index is not empty");
    let some = listing(Some(&s), "alpha", LabelStyle::Short, &[]);
    assert_eq!((some.rows.len(), some.hint), (1, None));
}

// spec: FRG-204, FRG-207
#[test]
fn frg_207_the_source_reads_the_snapshot_of_the_window_only_and_its_revision_moves_with_the_snapshot_the_views_and_the_style() {
    let _g = global();
    let source: Arc<dyn Source> = Arc::new(Links::default());
    install(None);
    set_style(LabelStyle::Short);
    assert!(source.list("alpha").rows.is_empty(), "no snapshot: nothing is listed and nothing is asked of anybody");
    let a = source.revision();
    install(Some(Arc::new(five())));
    assert_eq!(labels(&source.list("alpha").rows), ["shale#1 Alpha"]);
    let b = source.revision();
    assert_ne!(a, b, "a new snapshot makes an open list again");
    set_style(LabelStyle::WithTitle);
    assert_eq!(style(), LabelStyle::WithTitle);
    assert_ne!(source.revision(), b);
    assert!(source.list("alpha").rows[0].link.contains("Alpha"));
    set_style(LabelStyle::Short);
    let r = super::ForgeRef::new("home", "ada/shale", super::ItemKind::Issue);
    let before = source.revision();
    viewed(&r, "1234567");
    assert_ne!(source.revision(), before, "a view moves it too");
    install(None);
}

// spec: FRG-238, EXT-464
#[test]
fn frg_238_the_list_grows_a_page_at_a_time_to_every_match_and_the_rows_shown_stay() {
    let _g = global();
    let source = Links::default();
    let many: Vec<Raw> = (1..=100).map(|i| issue("ada/shale", &i.to_string(), "same", i, ItemState::Open)).collect();
    install(Some(Arc::new(snap(&many))));
    let mut shown = source.list("same").rows;
    assert_eq!((shown.len(), source.rest()), (crate::link_prefix::MAX_ROWS, Rest::More));
    for _ in 0..10 {
        if source.rest() != Rest::More {
            break;
        }
        let before = source.revision();
        source.more();
        source.more();
        assert_ne!(source.revision(), before, "an open list is made again");
        let next = source.list("same").rows;
        assert_eq!(next[..shown.len()], shown[..], "the rows shown stay where they are");
        assert!(next.len() <= shown.len() + PAGE, "one page for one step, also when asked twice");
        shown = next;
    }
    assert_eq!((shown.len(), source.rest()), (100, Rest::All));
    assert_eq!(source.list("shale#7").rows[0].label.split(' ').next(), Some("shale#7"), "another text starts again");
    source.closed();
    assert_eq!(source.list("same").rows.len(), crate::link_prefix::MAX_ROWS, "a list opened again starts at its first rows");
    install(None);
}
