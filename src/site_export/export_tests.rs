//! The rules of docs/spec/site-export.md, one test each: what is published, how links and media are
//! written, and what the data files hold. They look at the tree an export would write
//! (`plan::build`), which `cli_tests.rs` writes and `hugo_tests.rs` builds.

use super::plan::Content;
use super::slug;
use super::test_support::{everything, has, page, paths, snapshot, text, Fixture};
use crate::media::outside::Library;
use crate::vault_state::{parse, VaultSettings, Versioned};
use serde_json::Value;

/// The front matter of a page, read back.
fn front(page: &str) -> Value {
    let json = page.strip_prefix("---\n").and_then(|p| p.split("\n---\n").next()).expect("a page starts with front matter");
    serde_json::from_str(json).unwrap()
}

/// The text of a page below its front matter.
fn body(page: &str) -> String {
    page.strip_prefix("---\n").and_then(|p| p.split_once("\n---\n")).map(|(_, b)| b.to_string()).expect("a page has front matter")
}

fn written_notes(e: &super::plan::Export) -> Vec<&str> {
    e.notes.iter().map(|(n, _)| n.as_str()).collect()
}

// spec: SITE-001
#[test]
fn site_001_a_vault_with_no_chosen_note_writes_the_hello_world_page_and_nothing_of_the_vault() {
    let f = Fixture::with("s001", "\"include_tags\": [\"public\"]", &[("Plan.md", "Nothing is tagged.\n")]);
    let e = f.export();
    assert!(e.notes.is_empty() && e.media.is_empty());
    assert!(e.empty_because.as_deref().is_some_and(|w| w.contains("No note is chosen")), "{:?}", e.empty_because);
    assert_eq!(paths(&e).into_iter().filter(|p| p.starts_with("content/")).collect::<Vec<_>>(), ["content/_index.md"], "one page, the index");
    assert!(has(&e, "hugo.toml") && has(&e, "data/backlinks.json"), "still a complete site");
    let page = text(&e, "content/_index.md");
    assert!(page.contains("Hello from Shale") && page.contains("published with Shale") && page.contains("No notes are chosen for publishing yet.") && page.contains(" UTC."), "{page}");
    assert!(page.contains("open Settings → Add-ons → Publishing in Shale") && page.contains("`publish: true` in a note") && page.contains(&format!("]({})", super::plan::HELLO_GUIDE)), "{page}");
    // the link names a note of the guide that exists
    let file = super::plan::HELLO_GUIDE.rsplit('/').next().unwrap().replace("%20", " ");
    assert!(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/userguide").join(&file).is_file(), "{file} is not in the user guide");
    assert!(super::plan::HELLO_GUIDE.starts_with("https://github.com/rabalyn/shale/blob/main/docs/userguide/") && !super::plan::HELLO_GUIDE.contains(' '));
    // nothing of the vault, its notes or this computer is in any file of the tree (SITE-010)
    let all = everything(&e);
    for secret in ["Plan", "Nothing is tagged", f.root.to_str().unwrap(), &crate::git::host_name(), "shale-site-s001"] {
        assert!(!all.contains(secret), "{secret:?} is in the site");
    }
    assert!(text(&e, "hugo.toml").starts_with("title = \"Shale site\""));
    // with a chosen note there is no hello-world page
    f.file("Plan.md", "#public Now chosen.\n");
    let e = f.export();
    assert_eq!(written_notes(&e), ["Plan.md"]);
    assert!(!everything(&e).contains("Hello from Shale"));
}

// spec: SITE-002, SITE-051
#[test]
fn site_051_publishing_is_off_by_default_and_says_so() {
    let f = Fixture::new("s051");
    f.file("Plan.md", "Hello\n");
    // no settings file at all
    let e = f.export();
    assert!(e.notes.is_empty());
    assert!(e.empty_because.as_deref().is_some_and(|w| w.contains("Publishing is off for this vault")));
    // rules that would choose everything, but the switch is off
    f.file(".shale/settings.json", r#"{"version": 1, "publish": {"enabled": false, "all_notes": true}}"#);
    let e = f.export();
    assert!(e.notes.is_empty() && e.empty_because.as_deref().is_some_and(|w| w.contains("off")));
    // on: the rule chooses it
    f.publish("\"all_notes\": true");
    assert_eq!(written_notes(&f.export()), ["Plan.md"]);
}

// spec: SITE-052
#[test]
fn site_052_the_rules_are_in_the_vault_settings_and_a_vault_that_never_published_has_none() {
    let json = br#"{"version": 1, "publish": {"enabled": true, "all_notes": true, "include_folders": ["Blog"], "include_tags": ["pub"], "exclude_folders": ["Blog/Drafts"], "exclude_tags": ["secret"], "private_types": ["email"], "url": "https://git.example.org/me/site.git", "branch": "main", "later": 1}}"#;
    let (s, newer) = parse::<VaultSettings>(json).unwrap();
    assert!(!newer);
    let p = &s.publish;
    assert!(p.enabled && p.all_notes);
    assert_eq!((p.include_folders.as_slice(), p.include_tags.as_slice()), (&["Blog".to_string()][..], &["pub".to_string()][..]));
    assert_eq!((p.exclude_folders.as_slice(), p.exclude_tags.as_slice(), p.private_types.as_slice()), (&["Blog/Drafts".to_string()][..], &["secret".to_string()][..], &["email".to_string()][..]));
    assert_eq!((p.url.as_str(), p.branch.as_str()), ("https://git.example.org/me/site.git", "main"));
    // a key of a newer Shale stays when the file is written again (CFG-007)
    assert_eq!(serde_json::to_value(&s).unwrap()["publish"]["later"], 1);
    // the defaults: off, and no `publish` key in the file
    let (old, _) = parse::<VaultSettings>(br#"{"version": 1}"#).unwrap();
    assert!(!old.publish.enabled && !old.publish.all_notes);
    assert!(serde_json::to_value(&old).unwrap().get("publish").is_none(), "an old vault's file does not change");
    assert_eq!(VaultSettings::CURRENT, 1, "a new field with a default is no new file version");
}

// spec: SITE-002, SITE-053
#[test]
fn site_053_include_rules_combine_and_any_one_chooses_a_note() {
    let files = [("Blog/Post.md", "x\n"), ("Blog/Deep/Post2.md", "x\n"), ("Tagged.md", "Has #pub in it\n"), ("Front.md", "---\ntags: [pub]\n---\nx\n"), ("Other.md", "x\n")];
    let only = |rules: &str| {
        let f = Fixture::with("s053", rules, &files);
        let mut n: Vec<String> = f.export().notes.into_iter().map(|n| n.0).collect();
        n.sort();
        n
    };
    assert_eq!(only("\"include_folders\": [\"Blog\"]"), ["Blog/Deep/Post2.md", "Blog/Post.md"], "a folder and its subfolders");
    assert_eq!(only("\"include_tags\": [\"pub\"]"), ["Front.md", "Tagged.md"], "inline and front matter tags");
    assert_eq!(only("\"include_folders\": [\"Blog\"], \"include_tags\": [\"pub\"]"), ["Blog/Deep/Post2.md", "Blog/Post.md", "Front.md", "Tagged.md"]);
    assert_eq!(only("\"all_notes\": true").len(), 5);
}

// spec: SITE-054
#[test]
fn site_054_a_nested_tag_matches_the_rule_of_its_parent() {
    let f = Fixture::with("s054", "\"include_tags\": [\"#a\"]", &[("Child.md", "text #a/b\n"), ("Same.md", "text #a\n"), ("Near.md", "text #ab\n"), ("Up.md", "text #x/a\n")]);
    let mut n = written_notes(&f.export()).into_iter().map(String::from).collect::<Vec<_>>();
    n.sort();
    assert_eq!(n, ["Child.md", "Same.md"], "`a/b` is below `a`, `ab` and `x/a` are not");
    let f = Fixture::with("s054b", "\"include_tags\": [\"a/b\"]", &[("Parent.md", "text #a\n"), ("Child.md", "text #a/b\n")]);
    assert_eq!(written_notes(&f.export()), ["Child.md"], "a rule for the child does not take the parent");
}

// spec: SITE-055
#[test]
fn site_055_exclude_rules_win_over_include_rules() {
    let f = Fixture::with(
        "s055",
        "\"all_notes\": true, \"include_tags\": [\"pub\"], \"exclude_folders\": [\"Private\"], \"exclude_tags\": [\"hold\"]",
        &[("Private/A.md", "#pub\n"), ("Private/Sub/B.md", "x\n"), ("Held.md", "#pub #hold/x\n"), ("Fine.md", "#pub\n"), ("PrivateNot.md", "x\n")],
    );
    let mut n = written_notes(&f.export()).into_iter().map(String::from).collect::<Vec<_>>();
    n.sort();
    assert_eq!(n, ["Fine.md", "PrivateNot.md"]);
}

// spec: SITE-056
#[test]
fn site_056_all_notes_leaves_out_the_private_types_unless_they_are_ticked() {
    let files = [
        ("Mail.md", "---\ntype: email\n---\nsecret mail\n"),
        ("Event.md", "---\ntype: Event\n---\nx\n"),
        ("Post.md", "---\ntype: post\n---\nx\n"),
        ("Adressbuch/Ada.md", "no type here\n"),
        ("Person.md", "---\ntype: person\n---\nx\n"),
        ("Note.md", "---\ntype: recipe\n---\nx\n"),
    ];
    let f = Fixture::with("s056", "\"all_notes\": true", &files);
    assert_eq!(written_notes(&f.export()), ["Note.md"]);
    let f = Fixture::with("s056b", "\"all_notes\": true, \"private_types\": [\"email\", \"person\"]", &files);
    let mut n = written_notes(&f.export()).into_iter().map(String::from).collect::<Vec<_>>();
    n.sort();
    assert_eq!(n, ["Adressbuch/Ada.md", "Mail.md", "Note.md", "Person.md"], "ticked types come in, the others stay out");
}

// spec: SITE-056, ZAM-080, SITE-095
#[test]
fn site_056_a_folder_or_tag_rule_never_chooses_a_private_note_only_publish_true_or_the_tick_does() {
    let files = [
        ("Inbox/Mail.md", "---\ntype: email\n---\nx\n"),
        ("Inbox/Plain.md", "x\n"),
        ("Adressbuch/Ada.md", "no type here\n"),
        ("Zammad-Tickets/1 Help.md", "no type here\n"),
        ("Tagged.md", "---\ntype: person\n---\n#pub\n"),
        ("Own.md", "---\ntype: email\npublish: true\n---\nx\n"),
        ("Ticket.md", "---\ntype: zammad-ticket\n---\n#pub\n"),
    ];
    let sorted = |e: &super::plan::Export| {
        let mut n = written_notes(e).into_iter().map(String::from).collect::<Vec<_>>();
        n.sort();
        n
    };
    let rules = "\"include_folders\": [\"Inbox\", \"Adressbuch\", \"Zammad-Tickets\"], \"include_tags\": [\"pub\"]";
    let f = Fixture::with("s056c", rules, &files);
    assert_eq!(sorted(&f.export()), ["Inbox/Plain.md", "Own.md"], "only the plain note and the one that says publish: true");
    // ticking the kind lets the rules choose that kind (the folder and the tag rules too)
    let f = Fixture::with("s056d", &format!("{rules}, \"private_types\": [\"email\", \"person\"]"), &files);
    assert_eq!(sorted(&f.export()), ["Adressbuch/Ada.md", "Inbox/Mail.md", "Inbox/Plain.md", "Own.md", "Tagged.md"]);
}

// spec: SITE-058, ZAM-081
#[test]
fn site_058_the_private_notes_the_rules_would_choose_are_counted_as_held_back() {
    let f = Fixture::with(
        "s058h",
        "\"all_notes\": true, \"exclude_folders\": [\"Out\"]",
        &[
            ("Mail.md", "---\ntype: email\n---\nx\n"),
            ("Adressbuch/Ada.md", "x\n"),
            ("Own.md", "---\ntype: email\npublish: true\n---\nx\n"),
            ("Off.md", "---\ntype: email\npublish: false\n---\nx\n"),
            ("Out/Mail.md", "---\ntype: email\n---\nx\n"),
            ("Plain.md", "x\n"),
        ],
    );
    let vault = f.vault();
    let c = super::plan::choice(&vault, &f.settings());
    let names = |v: &[std::path::PathBuf]| v.iter().map(|p| crate::vault::rel_to_string(p)).collect::<Vec<_>>();
    assert_eq!(names(&c.chosen), ["Own.md", "Plain.md"]);
    assert_eq!(names(&c.held_back), ["Adressbuch/Ada.md", "Mail.md"], "no note with its own publish property, none excluded");
}

// spec: SITE-056, CHAT-416
#[test]
fn chat_416_saved_and_archived_chats_are_private_unless_the_chat_kind_is_ticked() {
    let files = [("A.md", "---\ntype: chat-messages\n---\nx\n"), ("B.md", "---\ntype: chat-thread\n---\nx\n"), ("C.md", "---\ntype: Chat-Archive\n---\nx\n"), ("Note.md", "---\ntype: recipe\n---\nx\n")];
    let f = Fixture::with("c416", "\"all_notes\": true", &files);
    assert_eq!(written_notes(&f.export()), ["Note.md"]);
    let f = Fixture::with("c416b", "\"all_notes\": true, \"private_types\": [\"chat\"]", &files);
    let mut n = written_notes(&f.export()).into_iter().map(String::from).collect::<Vec<_>>();
    n.sort();
    assert_eq!(n, ["A.md", "B.md", "C.md", "Note.md"], "one tick covers the three types");
}

// spec: SITE-057
#[test]
fn site_057_a_notes_own_publish_property_wins_over_every_rule() {
    let f = Fixture::with(
        "s057",
        "\"all_notes\": true, \"exclude_tags\": [\"hold\"]",
        &[("Off.md", "---\npublish: false\n---\nx\n"), ("On.md", "---\npublish: true\n---\n#hold\n"), ("Rule.md", "x\n"), ("Odd.md", "---\npublish: maybe\n---\nx\n")],
    );
    let mut n = written_notes(&f.export()).into_iter().map(String::from).collect::<Vec<_>>();
    n.sort();
    assert_eq!(n, ["Odd.md", "On.md", "Rule.md"]);
    // still subject to the file rules: a conflict copy with publish: true is never a page
    f.file("On (conflict 2026-11-20 1005).md", "---\npublish: true\n---\nx\n");
    assert!(!written_notes(&f.export()).iter().any(|n| n.contains("conflict")));
    assert!(!page(&f.export(), "on.md").contains("publish"), "the property itself is not written");
}

// spec: SITE-016, SITE-059
#[test]
fn site_016_the_export_changes_nothing_of_the_vault() {
    let f = Fixture::with("s016", "\"all_notes\": true", &[("A.md", "see [[B]] and ![[p.png]]\n"), ("B.md", "b\n"), ("Folder/C.md", "c\n")]);
    f.bytes("p.png", b"\x89PNG not really");
    let before = snapshot(&f.dir);
    let e = f.export();
    assert_eq!(e.notes.len(), 3);
    assert_eq!(before, snapshot(&f.dir), "no note, no .shale file and no timestamp changed; none was added");
    assert!(!f.dir.join(".shale/state.json").exists());
}

// spec: SITE-003
#[test]
fn site_003_hidden_files_and_folders_are_never_written() {
    let f = Fixture::with("s003", "\"all_notes\": true", &[("Open.md", "[[Hidden]] ![[.pic.png]] ![[.trash/x.png]] [[.shale/settings]]\n"), (".trash/Hidden.md", "trashed words\n"), (".git/Hidden2.md", "x\n")]);
    f.bytes(".pic.png", b"png");
    f.bytes(".trash/x.png", b"png");
    let e = f.export();
    assert_eq!(written_notes(&e), ["Open.md"]);
    let all = everything(&e);
    for needle in ["trashed words", "\"publish\""] {
        assert!(!all.contains(needle), "{needle} is in the tree");
    }
    assert!(e.media.is_empty());
    assert!(!paths(&e).iter().any(|p| p.contains(".trash") || p.contains(".pic") || p.contains(".shale") || p.contains(".git")), "{:?}", paths(&e));
}

// spec: SITE-004
#[test]
fn site_004_conflict_copies_are_never_written_also_when_a_published_note_links_them() {
    let f = Fixture::with("s004", "\"all_notes\": true", &[("Plan.md", "![[pic (conflict 2026-11-20 1005).png]] [[Plan (conflict 2026-11-20 1005)]] ![[pic.png]]\n"), ("Plan (conflict 2026-11-20 1005).md", "conflicting words\n")]);
    f.bytes("pic.png", b"png");
    f.bytes("pic (conflict 2026-11-20 1005).png", b"png");
    let e = f.export();
    assert_eq!(written_notes(&e), ["Plan.md"]);
    assert!(e.media.iter().all(|m| !m.contains("conflict")) && e.media.len() == 1, "{:?}", e.media);
    assert!(!everything(&e).contains("conflicting words"));
    assert!(!paths(&e).iter().any(|p| p.contains("conflict")));
}

// spec: SITE-005
#[test]
fn site_005_temp_and_sync_debris_is_never_written() {
    let f = Fixture::with("s005", "\"all_notes\": true", &[("Plan.md", "[a](big.pdf.part) [b](x.tmp) [c](.shale-tmp-1) ![[ok.png]]\n")]);
    for n in ["big.pdf.part", "x.tmp", ".shale-tmp-1"] {
        f.bytes(n, b"junk");
    }
    f.bytes("ok.png", b"png");
    let e = f.export();
    assert_eq!(e.media, ["static/media/files/ok.png"]);
    let all = everything(&e);
    assert!(!all.contains("junk") && !all.contains("big.pdf.part"));
}

// spec: SYNC-099
#[test]
fn sync_099_a_picture_or_pdf_that_is_an_lfs_pointer_is_not_written_to_the_site_and_the_export_warns() {
    let f = Fixture::with("s099", "\"all_notes\": true", &[("Plan.md", "![[ptr.png]] [the file](ptr.pdf) ![[ok.png]]\n")]);
    f.bytes("ptr.png", crate::git::lfs::test_pointer(4_000_000).as_bytes());
    f.bytes("ptr.pdf", crate::git::lfs::test_pointer(2_000_000).as_bytes());
    f.bytes("ok.png", b"png");
    let e = f.export();
    assert_eq!(e.media, ["static/media/files/ok.png"], "only the real file is written");
    assert!(!everything(&e).contains("oid sha256"), "the pointer's text is nowhere in the site");
    for name in ["ptr.png", "ptr.pdf"] {
        assert_eq!(e.warnings.iter().filter(|w| w.contains(name) && w.contains("is not downloaded") && w.contains("left out of the site")).count(), 1, "{:?}", e.warnings);
    }
}

// spec: SITE-006
#[test]
fn site_006_a_media_file_is_written_only_when_a_published_note_names_it() {
    let f = Fixture::with("s006", "\"include_tags\": [\"pub\"]", &[("Shown.md", "#pub\n![[used.png]] [the file](docs/spec.pdf) ![](folder/inner.jpg)\n"), ("Hidden.md", "![[private.png]] [x](secret.pdf)\n")]);
    for n in ["used.png", "docs/spec.pdf", "folder/inner.jpg", "unused.png", "private.png", "secret.pdf"] {
        f.bytes(n, b"data");
    }
    let e = f.export();
    let mut media = e.media.clone();
    media.sort();
    assert_eq!(media, ["static/media/files/docs/spec.pdf", "static/media/files/folder/inner.jpg", "static/media/files/used.png"]);
    assert!(!paths(&e).iter().any(|p| p.contains("private") || p.contains("unused") || p.contains("secret")));
}

// spec: SITE-007
#[test]
fn site_007_a_link_to_a_note_that_is_not_published_is_written_as_its_shown_text() {
    let f = Fixture::with(
        "s007",
        "\"include_tags\": [\"pub\"]",
        &[
            ("Open.md", "#pub\nA [[Closed|shown]], [[Closed2]], [[Closed#Heading]], [md](Closed.md), [[Nowhere]] and [[Nowhere|alias]], [[Closed3|a *b*]].\n"),
            ("Closed.md", "closed\n"),
            ("Closed2.md", "closed\n"),
            ("Closed3.md", "closed\n"),
        ],
    );
    let e = f.export();
    let b = body(&page(&e, "open.md"));
    assert!(b.contains("A shown, Closed2, Closed > Heading, md, Nowhere and alias, a \\*b\\*."), "{b}");
    assert!(!b.contains("](") && !b.contains("/closed"), "no URL: {b}");
    assert_eq!(e.plain, 7);
    assert_eq!(e.links, 0);
}

// spec: SITE-008
#[test]
fn site_008_mail_originals_are_never_written() {
    let f = Fixture::with("s008", "\"all_notes\": true", &[("Mail note.md", "[[Re hello.eml]] [meeting](cal/Meeting.ics) [x](Report.pdf)\n")]);
    f.bytes("Re hello.eml", b"From: secret@example.org\n");
    f.bytes("cal/Meeting.ics", b"BEGIN:VCALENDAR secret-event");
    f.bytes("Report.pdf", b"%PDF");
    let e = f.export();
    assert_eq!(e.media, ["static/media/files/Report.pdf"]);
    let all = everything(&e);
    assert!(!all.contains("secret@example.org") && !all.contains("secret-event"));
    assert!(!paths(&e).iter().any(|p| p.ends_with(".eml") || p.ends_with(".ics")), "{:?}", paths(&e));
}

// spec: SITE-010
#[test]
fn site_010_the_output_holds_nothing_of_an_unpublished_note() {
    let f = Fixture::with(
        "s010",
        "\"include_tags\": [\"pub\"]",
        &[
            ("Open.md", "---\nrelated: \"[[Zebra Plan]]\"\nalso: [[Zebra Plan|a friend]]\n---\n#pub\nSee [[Zebra Plan|more]] and [[Zebra Plan#Kiwi heading|more]] and [[Open]].\n"),
            ("Zebra Plan.md", "---\ntags: [zebratag]\n---\n# Kiwi heading\nZebra words #zebrainline and [[Open]] and [[Zebra Other]]\n"),
            ("Zebra Other.md", "Linked from the plan [[Zebra Plan]]\n"),
        ],
    );
    let e = f.export();
    assert_eq!(written_notes(&e), ["Open.md"]);
    let all = everything(&e).to_lowercase();
    for needle in ["zebra", "kiwi", "zebratag", "zebrainline"] {
        assert!(!all.contains(needle), "{needle} is in the tree:\n{all}");
    }
    assert_eq!(text(&e, "data/backlinks.json").trim(), "{}", "no backlink from an unpublished note");
    assert!(!text(&e, "data/graph.json").contains("Zebra") && text(&e, "data/graph.json").contains("\"links\": []"));
    let fm = front(&page(&e, "open.md"));
    assert_eq!(fm["related"], "", "a link to an unpublished note is nothing in a property");
    assert_eq!(fm["also"], "a friend");
}

// spec: SITE-017
#[test]
fn site_017_wiki_links_resolve_as_in_the_editor() {
    let f = Fixture::with(
        "s017",
        "\"all_notes\": true",
        &[("Start.md", "[[Target]] [[Target|the alias]] [[Target#Second part]] [[#Own heading]] [[Folder/Deep]] [[../Start]] [[deep]]\n\n## Own heading\n"), ("Target.md", "# First\n\n## Second part\n"), ("Folder/Deep.md", "x\n")],
    );
    let e = f.export();
    let b = body(&page(&e, "start.md"));
    assert!(b.contains("[Target](/target/)"), "{b}");
    assert!(b.contains("[the alias](/target/)"));
    assert!(b.contains("[Target > Second part](/target/#second-part)"));
    assert!(b.contains("[Own heading](/start/#own-heading)"));
    assert!(b.contains("[Deep](/folder/deep/)"), "a path link, and the name `deep` finds the same note");
    assert_eq!(b.matches("[Deep](/folder/deep/)").count(), 2);
    assert!(!b.contains("[[") && !b.contains("](../"), "{b}");
}

// spec: SITE-017
#[test]
fn site_017_a_name_that_two_notes_share_counts_as_not_published() {
    let f = Fixture::with("s017b", "\"all_notes\": true", &[("Start.md", "[[Twin]] [[A/Twin]]\n"), ("A/Twin.md", "x\n"), ("B/Twin.md", "x\n")]);
    let e = f.export();
    let b = body(&page(&e, "start.md"));
    assert!(b.starts_with("Twin [Twin](/a/twin/)"), "the shared name is text, the path is a link: {b}");
}

// spec: SITE-018
#[test]
fn site_018_markdown_links_to_notes_resolve_the_same_way_and_web_links_stay() {
    let f = Fixture::with(
        "s018",
        "\"all_notes\": true",
        &[("Folder/Start.md", "[x](Note.md) [y](Folder/Note2.md#Part Two) [z](../Note.md) [w](https://example.org/a?b=1) [m](mailto:a@b.org) [t](#top)\n"), ("Note.md", "x\n"), ("Folder/Note2.md", "## Part Two\n")],
    );
    let e = f.export();
    let b = body(&page(&e, "folder/start.md"));
    assert!(b.contains("[x](/note/)"), "{b}");
    assert!(b.contains("[y](/folder/note2/#part-two)"));
    assert!(b.contains("[z](/note/)"));
    assert!(b.contains("[w](https://example.org/a?b=1) [m](mailto:a@b.org) [t](#top)"), "{b}");
}

// spec: SITE-019
#[test]
fn site_019_a_resolved_link_is_a_standard_markdown_link_with_the_alias_or_the_title_as_text() {
    let f = Fixture::with(
        "s019",
        "\"all_notes\": true",
        &[("Start.md", "[[261117_Plan]] [[261117_Plan|go]] [[Titled]] [[Möller & Söhne]]\n"), ("261117_Plan.md", "x\n"), ("Titled.md", "---\ntitle: A better title\n---\nx\n"), ("Möller & Söhne.md", "x\n")],
    );
    let e = f.export();
    let b = body(&page(&e, "start.md"));
    assert!(b.contains("[Plan](/261117-plan/) [go](/261117-plan/) [A better title](/titled/) [Möller & Söhne](/m%C3%B6ller-s%C3%B6hne/)"), "{b}");
}

// spec: LINK-024
#[test]
fn link_024_an_alias_link_shows_the_alias_in_the_site() {
    let f = Fixture::with("l023", "\"all_notes\": true", &[("Start.md", "[[Roadmap]] [[roadmap#Goals]] [[Roadmap|go]] [[261117_Plan]]\n"), ("261117_Plan.md", "---\naliases: Roadmap, Q4\n---\n## Goals\n")]);
    let e = f.export();
    let b = body(&page(&e, "start.md"));
    assert!(b.contains("[Roadmap](/261117-plan/) [roadmap > Goals](/261117-plan/#goals) [go](/261117-plan/) [Plan](/261117-plan/)"), "{b}");
}

// spec: SITE-020
#[test]
fn site_020_a_heading_link_points_to_the_anchor_hugo_makes() {
    use super::anchor::anchors;
    let text = "## Plan **v2** (draft)? Ünï: a_b\n\n## Same\n\n## Same\n\n## Same-1\n\n## Same\n\n## A  B\n\n## C++ & D\n\n## 1. First\n\n## [[Link]] and `code`\n\n## ½ ² ٣\n\n## [t](http://x.y) &amp; z\n\n## \n\n## ???\n";
    let ids: Vec<String> = anchors(text).into_iter().map(|a| a.id).collect();
    // what Hugo 0.170 makes of these headings (checked by hugo_tests.rs against a real build)
    assert_eq!(ids, ["plan-v2-draft-ünï-a_b", "same", "same-1", "same-1-1", "same-2", "a--b", "c--d", "1-first", "link-and-code", "--٣", "t--z", "heading"], "{ids:?}");
}

// spec: SITE-021, SITE-026
#[test]
fn site_021_the_title_is_the_title_line_without_its_date_prefix_and_a_title_property_wins() {
    let f = Fixture::with("s021", "\"all_notes\": true", &[("261117_Plan.md", "x\n"), ("12345_Plan.md", "x\n"), ("Own.md", "---\ntitle: \"Written: title\"\n---\nx\n")]);
    let e = f.export();
    assert_eq!(front(&page(&e, "261117-plan.md"))["title"], "Plan");
    assert_eq!(front(&page(&e, "12345-plan.md"))["title"], "12345_Plan", "five digits are no date prefix");
    assert_eq!(front(&page(&e, "own.md"))["title"], "Written: title");
    assert!(f.dir.join("261117_Plan.md").is_file(), "the file keeps its name");
}

// spec: SITE-022
#[test]
fn site_022_urls_are_stable_lower_case_and_two_paths_never_give_one() {
    assert_eq!(slug::slug("Garden Plan (2026)"), "garden-plan-2026");
    assert_eq!(slug::slug("日本語 Notiz"), "日本語-notiz");
    assert_eq!(slug::slug("---"), "note");
    let files = [("Garden Plan.md", "x\n"), ("garden-plan.md", "x\n"), ("Tags.md", "x\n"), ("Blog.md", "x\n"), ("Blog/Post.md", "x\n"), ("A b/C.md", "x\n"), ("a-b/C.md", "x\n")];
    let f = Fixture::with("s022", "\"all_notes\": true", &files);
    let (one, two) = (f.export(), f.export());
    let urls = |e: &super::plan::Export| {
        let mut u: Vec<String> = e.files.iter().filter(|p| p.path.starts_with("content/")).map(|p| p.path.clone()).collect();
        u.sort();
        u
    };
    assert_eq!(urls(&one), urls(&two), "the same on every export");
    let list = urls(&one);
    let mut unique = list.clone();
    unique.dedup();
    assert_eq!(list, unique, "no two paths give one page");
    assert!(list.iter().all(|p| *p == p.to_lowercase()), "lower case: {list:?}");
    assert!(list.contains(&"content/blog/post.md".to_string()) && list.contains(&"content/blog/_index.md".to_string()), "a folder keeps its slug against a note of its name: {list:?}");
    assert!(list.iter().filter(|p| p.starts_with("content/garden-plan")).count() == 2 && !list.contains(&"content/garden-plan.md".to_string()), "a clash gives both a suffix: {list:?}");
    assert!(!list.contains(&"content/tags.md".to_string()), "`tags` is the site's own: {list:?}");
    // the folder note of Blog: no, `Blog.md` is next to the folder; it is a note of its own, with a suffix
    assert_eq!(list.iter().filter(|p| p.starts_with("content/blog-")).count(), 1, "{list:?}");
}

// spec: SITE-023
#[test]
fn site_023_the_tags_of_the_front_matter_and_the_text_are_written_once_each_as_tags() {
    let f = Fixture::with("s023", "\"all_notes\": true", &[("T.md", "---\ntags: [alpha, beta]\n---\nText #beta #gamma/sub and `#code` here\n"), ("None.md", "no tags\n")]);
    let e = f.export();
    assert_eq!(front(&page(&e, "t.md"))["tags"], serde_json::json!(["alpha", "beta", "gamma/sub"]));
    assert!(front(&page(&e, "none.md")).get("tags").is_none());
}

// spec: SITE-024, SITE-025
#[test]
fn site_024_keys_hugo_reserves_move_under_shale_and_the_type_goes_to_shale_type() {
    let f = Fixture::with("s024", "\"all_notes\": true", &[("N.md", "---\ndate: 2099-01-01\ndraft: true\ntype: recipe\nlayout: wide\nurl: /elsewhere/\nslug: other\nweight: 3\naliases: [old]\nstatus: open\nrelated: [one, two]\n---\nx\n")]);
    let fm = front(&page(&f.export(), "n.md"));
    for key in ["date", "draft", "type", "layout", "url", "slug", "weight", "aliases"] {
        assert!(fm.get(key).is_none(), "{key} is at the top: {fm}");
    }
    assert_eq!(fm["shale"]["type"], "recipe");
    assert_eq!(fm["shale"]["date"], "2099-01-01");
    assert_eq!(fm["shale"]["aliases"], "old", "a list of one is its one value");
    assert_eq!(
        (fm["shale"]["draft"].as_str(), fm["shale"]["url"].as_str(), fm["shale"]["slug"].as_str(), fm["shale"]["weight"].as_str(), fm["shale"]["layout"].as_str()),
        (Some("true"), Some("/elsewhere/"), Some("other"), Some("3"), Some("wide"))
    );
    assert_eq!((fm["status"].as_str(), fm["related"].clone()), (Some("open"), serde_json::json!(["one", "two"])), "other properties stay as they are");
}

// spec: SITE-027, SITE-031, SITE-032
#[test]
fn site_027_marks_spans_and_aligned_blocks_survive_and_page_breaks_do_not() {
    let note = "==plain== <mark style=\"background: #FFFF00;\">yellow</mark> <span style=\"color: #FF0000;\">red</span> <u>u</u> H<sub>2</sub>O x<sup>2</sup>\n\n<div style=\"page-break-after: always;\"></div>\n\n<div align=\"center\">\nCentred **text**\n</div>\n\n```\n<div style=\"page-break-after: always;\"></div>\n```\n";
    let f = Fixture::with("s027", "\"all_notes\": true", &[("N.md", note)]);
    let b = body(&page(&f.export(), "n.md"));
    for kept in ["==plain==", "<mark style=\"background: #FFFF00;\">yellow</mark>", "<span style=\"color: #FF0000;\">red</span>", "<u>u</u>", "H<sub>2</sub>O", "x<sup>2</sup>"] {
        assert!(b.contains(kept), "{kept} is lost: {b}");
    }
    assert_eq!(b.matches("page-break").count(), 1, "only the one in the code block stays: {b}");
    assert!(b.contains("<div align=\"center\">\n\nCentred **text**\n\n</div>"), "kept, with blank lines for the Markdown inside: {b}");
}

// spec: SITE-028
#[test]
fn site_028_only_what_shale_reads_as_math_is_math_and_a_lone_dollar_is_text() {
    let note = "It costs $5 and $10.\n\nMath $x^2$ and $$y$$ and\n\n$$\nz\n$$\n\n```math\nw\n```\n\n`$a$` and \\$kept and [[N|$5 alias]].\n\n```\n$code$ $\n```\n";
    let f = Fixture::with("s028", "\"all_notes\": true", &[("N.md", note)]);
    let b = body(&page(&f.export(), "n.md"));
    assert!(b.contains("It costs \\$5 and \\$10.\n\nMath $x^2$ and $$y$$ and\n\n$$\nz\n$$\n\n```math\nw\n```"), "{b}");
    assert!(b.contains("`$a$` and \\$kept and [\\$5 alias](/n/)."), "{b}");
    assert!(b.contains("```\n$code$ $\n```"), "code is as written: {b}");
}

// spec: EDIT-189
#[test]
fn edit_189_the_site_export_leaves_everything_in_a_long_fence_alone() {
    let note = "````md\n```\n$a$ and %%KEPT%% and \\$b\n```\n%%KEPTTOO%%\n````\n\nOutside %%GONE%% text $c$\n";
    let f = Fixture::with("e189", "\"all_notes\": true", &[("N.md", note)]);
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    assert!(b.contains("````md\n```\n$a$ and %%KEPT%% and \\$b\n```\n%%KEPTTOO%%\n````"), "the long fence is as written: {b}");
    assert!(!b.contains("GONE") && b.contains("Outside") && b.contains("text $c$"), "after the long fence the text is read again: {b}");
}

// spec: SITE-070
#[test]
fn site_070_text_hugo_would_read_as_a_shortcode_is_kept_as_text() {
    let f = Fixture::with("s070", "\"all_notes\": true", &[("N.md", "Use {{< youtube abc >}} and {{% note %}}x{{% /note %}} and\n\n```\n{{< in code >}}\n```\n\n{{< broken")]);
    let b = body(&page(&f.export(), "n.md"));
    assert!(b.contains("{{</* youtube abc */>}}") && b.contains("{{%/* note */%}}x{{%/* /note */%}}") && b.contains("{{</* in code */>}}"), "{b}");
    assert!(!b.contains("{{< broken") && b.contains("&#123;&#123;< broken"), "an unfinished one is written as characters: {b}");
}

// spec: SITE-033, SITE-034, EDIT-165
#[test]
fn site_033_a_picture_embed_shows_its_picture_with_its_width_and_alias() {
    let f = Fixture::with("s033", "\"all_notes\": true", &[("N.md", "![[x.png]] ![[x.png|300]] ![[x.png|Sea at dusk|450]] ![[x.png|Only alt]] ![](x.png) ![Alt text](img/y.png) ![[X.PNG|300x200]] ![Sea|450](x.png)\n")]);
    f.bytes("x.png", b"png");
    f.bytes("img/y.png", b"png");
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    assert!(b.starts_with("![](/media/files/x.png) ![](/media/files/x.png \"shale:width=300\") ![Sea at dusk](/media/files/x.png \"shale:width=450\") ![Only alt](/media/files/x.png) ![](/media/files/x.png) ![Alt text](/media/files/img/y.png) ![](/media/files/x.png \"shale:width=300;height=200\") ![Sea](/media/files/x.png \"shale:width=450\")"), "{b}");
    assert_eq!(e.media, ["static/media/files/img/y.png", "static/media/files/x.png"]);
    assert!(matches!(&e.files.iter().find(|f| f.path == "static/media/files/x.png").unwrap().content, Content::Copy(p) if p.ends_with("x.png")));
}

/// The size a page is told for a formula SVG: its descent and its height in em, as the exporter writes them.
fn formula_size(svg: &[u8]) -> String {
    let f = crate::math::svg::read(svg).unwrap();
    let em = |v: f32| format!("{v:.4}").trim_end_matches('0').trim_end_matches('.').to_string();
    format!("{}x{}", em(f.descent), em(f.height))
}

// spec: SITE-084, SITE-033
#[test]
fn site_084_a_formula_svg_is_copied_as_a_picture_inline_on_the_baseline_and_alone_as_a_block() {
    let f = Fixture::with("s084", "\"all_notes\": true", &[("N.md", "In a line ![[f.svg]] and ![[f.svg|Alt text]] here.\n\n![[g.svg]]\n\nA plain ![[plain.svg]] and a link [[f.svg]].\n")]);
    let (fsvg, gsvg) = (crate::math::svg::write("x^2", false, "N.md").unwrap(), crate::math::svg::write(r"\frac{a}{b}", true, "N.md").unwrap());
    f.bytes("f.svg", &fsvg);
    f.bytes("g.svg", &gsvg);
    f.bytes("plain.svg", b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"4\" height=\"4\"/>");
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    let (fs, gs) = (formula_size(&fsvg), formula_size(&gsvg));
    assert!(b.starts_with(&format!("In a line ![x^2](/media/files/f.svg \"shale:formula={fs};place=inline\") and ![Alt text](/media/files/f.svg \"shale:formula={fs};place=inline\") here.")), "alt text from the TeX, the alias wins: {b}");
    assert!(b.contains(&format!("\n\n![\\\\frac{{a}}{{b}}](/media/files/g.svg \"shale:formula={gs};place=block\")\n\n")), "alone on its line it is a block: {b}");
    let height = |s: &str| s.split('x').nth(1).unwrap().parse::<f32>().unwrap();
    assert!(height(&gs) > height(&fs), "the fraction is taller: {gs} {fs}");
    // an SVG that is no formula SVG is a link as before, and so is a link to a formula SVG
    assert!(b.contains("A plain [plain.svg](/media/files/plain.svg) and a link [f.svg](/media/files/f.svg)."), "{b}");
    // the file is copied as it is, with its metadata, and its TeX is not typeset again
    assert_eq!(e.media, ["static/media/files/f.svg", "static/media/files/g.svg", "static/media/files/plain.svg"]);
    assert!(matches!(&e.files.iter().find(|x| x.path == "static/media/files/f.svg").unwrap().content, Content::Copy(p) if p.ends_with("f.svg")));
    assert!(!b.contains("<math") && !b.contains("$"), "no math is made of it: {b}");
}

// spec: SITE-083
#[test]
fn site_083_a_carousel_is_every_image_in_order_with_its_caption() {
    let f = Fixture::with("s083", "\"all_notes\": true", &[("N.md", "> [!carousel] Layers\n> ![[x.png|First|300]]\n> ![[y.png|Second]]\n> ![Third](img/z.png)\n\nAfter\n")]);
    for p in ["x.png", "y.png", "img/z.png"] {
        f.bytes(p, b"png");
    }
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    let want = "**Layers**\n\n![](/media/files/x.png \"shale:width=300\")\n\n*First*\n\n![](/media/files/y.png)\n\n*Second*\n\n![](/media/files/img/z.png)\n\n*Third*\n\nAfter";
    assert!(b.trim().starts_with(want), "{b}");
    assert_eq!(e.media, ["static/media/files/img/z.png", "static/media/files/x.png", "static/media/files/y.png"]);
}

// spec: SITE-086
#[test]
fn site_086_a_callout_is_the_html_of_obsidian_publish_with_its_body_as_markdown_and_a_fold_is_a_details() {
    let text = "---\nlanguage: de\n---\nBefore\n\n> [!TLDR] My *title*\n> Body with **bold** and a list:\n> - one\n>\n> > [!warning]-\n> > folded **inner**\n\n> [!info]+ Open one\n\nAfter\n";
    let f = Fixture::with("s086", "\"all_notes\": true", &[("N.md", text)]);
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    assert!(b.contains("<div class=\"callout\" data-callout=\"tldr\">\n<div class=\"callout-title\"><div class=\"callout-icon\"><svg"), "{b}");
    assert!(b.contains("<div class=\"callout-title-inner\">My *title*</div>"), "the title as written, escaped: {b}");
    assert!(
        b.contains("<div class=\"callout-content\">\n\nBody with **bold** and a list:\n- one\n\n<details class=\"callout\" data-callout=\"warning\" data-callout-fold=\"-\">\n"),
        "the body stays Markdown between blank lines, with the inner callout: {b}"
    );
    assert!(b.contains("<div class=\"callout-title-inner\">Warnung</div>"), "no title is the name of the type in the language of the note: {b}");
    assert!(b.contains("<details class=\"callout\" data-callout=\"info\" data-callout-fold=\"+\" open>\n<summary class=\"callout-title\">") && b.contains("Open one</div></summary>"), "{b}");
    assert!(b.contains("</details>") && !b.contains("[!") && b.trim_end().ends_with("After"), "{b}");
    let css = super::theme::files("Site", None).into_iter().find(|(p, _)| p.ends_with("shale-site.css")).map(|(_, t)| t).unwrap_or_default();
    assert!(css.contains("data-callout=\"tldr\"") && css.contains("--callout-bar") && css.contains("prefers-color-scheme: dark"), "the default stylesheet colours each type and word");
}

// spec: LINK-019
#[test]
fn link_019_a_page_has_the_text_of_the_notes_it_embeds_and_not_the_embed_line() {
    let f = Fixture::with("l019", "\"all_notes\": true", &[("N.md", "Intro\n\n![[Other#Part B]]\n\nTarget ^tp\n"), ("Other.md", "# Top\n\n## Part B\nbeta **bold**\n")]);
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    assert!(b.contains("## Part B\nbeta **bold**") && !b.contains("![[") && b.contains("Intro"), "{b}");
    assert!(b.contains("<a id=\"") && b.find("beta").unwrap() < b.find("<a id=\"").unwrap(), "the block anchor stands after the embedded lines: {b}");
}

// spec: SITE-035, SITE-034
#[test]
fn site_035_audio_video_and_pdf_embeds_show_a_player_and_a_link_is_a_link() {
    let f = Fixture::with("s035", "\"all_notes\": true", &[("N.md", "![[song.mp3]] ![[clip.mp4|The clip|480]] ![[doc.pdf]] ![](doc.pdf) ![[doc.pdf|300]] ![[data.csv]] [[song.mp3]] [spoken](clip.mp4)\n")]);
    for n in ["song.mp3", "clip.mp4", "doc.pdf", "data.csv"] {
        f.bytes(n, b"data");
    }
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    assert_eq!(
        b.trim(),
        "![](/media/files/song.mp3 \"shale:player=audio\") ![The clip](/media/files/clip.mp4 \"shale:player=video;width=480\") ![](/media/files/doc.pdf \"shale:player=pdf\") ![](/media/files/doc.pdf \"shale:player=pdf\") ![](/media/files/doc.pdf \"shale:player=pdf;width=300\") [data.csv](/media/files/data.csv) [song.mp3](/media/files/song.mp3) [spoken](/media/files/clip.mp4)",
        "a player for a sound, a video and a PDF, with the width of SITE-034; any other file and any plain link is a link"
    );
    assert_eq!(e.media, ["static/media/files/clip.mp4", "static/media/files/data.csv", "static/media/files/doc.pdf", "static/media/files/song.mp3"], "only the files a note names are written (SITE-006), once each");
    assert_eq!(e.links, 3, "a player is not a link");
}

// spec: SITE-087
#[test]
fn site_087_an_embed_keeps_its_height_and_a_pdf_its_page() {
    let f = Fixture::with(
        "s087",
        "\"all_notes\": true",
        &[("N.md", "![[x.png|300x200]] ![[x.png|Sea|300X150]] ![[x.png#height=90]] ![[clip.mp4|320x180]] ![[song.mp3|300x50]] ![[doc.pdf#page=3]] ![[doc.pdf#height=400]] ![[doc.pdf#height=400&page=2|500]] ![[doc.pdf#page=0]]\n")],
    );
    for n in ["x.png", "clip.mp4", "song.mp3", "doc.pdf"] {
        f.bytes(n, b"data");
    }
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    let want = [
        "![](/media/files/x.png \"shale:width=300;height=200\")",
        "![Sea](/media/files/x.png \"shale:width=300;height=150\")",
        "![](/media/files/x.png)",
        "![](/media/files/clip.mp4 \"shale:player=video;width=320;height=180\")",
        "![](/media/files/song.mp3 \"shale:player=audio;width=300\")",
        "![](/media/files/doc.pdf \"shale:player=pdf;page=3\")",
        "![](/media/files/doc.pdf \"shale:player=pdf;height=400\")",
        "![](/media/files/doc.pdf \"shale:player=pdf;width=500;height=400;page=2\")",
        "![](/media/files/doc.pdf \"shale:player=pdf\")",
    ];
    assert_eq!(b.trim(), want.join(" "), "a picture and a video: the height only with a width; a PDF: its page and height; a sound has none; a page of 0 is no page");
}

// spec: SITE-036, SEC-040
#[test]
fn site_036_off_vault_media_are_copied_when_they_resolve_here_and_a_placeholder_when_not() {
    let f = Fixture::with(
        "s036",
        "\"all_notes\": true, \"outside_media\": true",
        &[("N.md", "![[@Media/a/pic.png|200]] ![[@Media/a/song.mp3]] ![[@Gone/x.png]] ![[@Media/missing.png]] ![Local](<file:///tmp/shale-site-nowhere/My Photo.png>) ![](<FILE_LINK>)\n")],
    );
    let own = f.root.join("elsewhere");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("My Own.png"), b"a file link").unwrap();
    let n = std::fs::read_to_string(f.dir.join("N.md")).unwrap().replace("FILE_LINK", &crate::media::testdata::file_address(&own.join("My Own.png")));
    f.file("N.md", &n);
    let lib = f.root.join("library");
    std::fs::create_dir_all(lib.join("a")).unwrap();
    std::fs::write(lib.join("a/pic.png"), b"outside picture").unwrap();
    std::fs::write(lib.join("a/song.mp3"), b"outside song").unwrap();
    let e = f.export_with(&[Library { name: "Media".into(), path: lib.clone() }]);
    let b = body(&page(&e, "n.md"));
    let pic = e.media.iter().find(|m| m.ends_with("/pic.png")).expect("the picture is copied");
    assert!(pic.starts_with("static/media/outside/") && !pic.contains("library"), "a stable path that says nothing of this computer: {pic}");
    assert!(b.contains(&format!("![]({} \"shale:width=200\")", pic.replacen("static", "", 1))), "{b}");
    assert!(b.contains("/song.mp3 \"shale:player=audio\")"), "{b}");
    assert_eq!(e.media.len(), 3, "{:?}", e.media);
    assert!(e.media.iter().any(|m| m.ends_with("/My Own.png")), "a file link that resolves here is copied too: {:?}", e.media);
    assert_eq!(b.matches("*(media not available: ").count(), 3, "{b}");
    assert!(b.contains("media not available: x.png") && b.contains("media not available: missing.png") && b.contains("media not available: My Photo.png"));
    assert_eq!(e.warnings.len(), 3, "{:?}", e.warnings);
    assert!(e.warnings.iter().any(|w| w.contains("@Gone/x.png") && w.contains("not set up")));
    let all = everything(&e);
    assert!(!all.contains(lib.to_str().unwrap()) && !all.contains("shale-site-nowhere") && !all.contains("elsewhere"), "no path of this computer is written");
    // the same links on another device with the same library name give the same paths
    let other = f.export_with(&[Library { name: "media".into(), path: lib.clone() }]);
    assert_eq!(e.media, other.media);
}

// spec: SITE-036, SITE-096, SITE-106, SEC-040
#[test]
fn sec_040_files_from_outside_the_vault_are_not_published_unless_the_setting_says_so() {
    let f = Fixture::with("s040", "\"all_notes\": true", &[("N.md", "![[@Media/a/pic.png|200]] ![](<FILE_LINK>)\n")]);
    let own = f.root.join("elsewhere");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("Own.png"), b"a file link").unwrap();
    let n = std::fs::read_to_string(f.dir.join("N.md")).unwrap().replace("FILE_LINK", &crate::media::testdata::file_address(&own.join("Own.png")));
    f.file("N.md", &n);
    let lib = f.root.join("library");
    std::fs::create_dir_all(lib.join("a")).unwrap();
    std::fs::write(lib.join("a/pic.png"), b"outside picture").unwrap();
    let libraries = [Library { name: "Media".into(), path: lib }];
    let e = f.export_with(&libraries);
    assert!(e.media.is_empty(), "nothing from outside the vault is copied: {:?}", e.media);
    let b = body(&page(&e, "n.md"));
    assert_eq!(b.matches("*(media not available: ").count(), 2, "{b}");
    // turned off, an outside file keeps the placeholder that names it, not the words of an embed that is not written (SITE-106, SITE-096)
    assert!(b.contains("media not available: pic.png") && b.contains("media not available: Own.png"), "{b}");
    assert!(!b.contains("Embedded file not available"), "{b}");
    assert_eq!(e.warnings.len(), 2, "{:?}", e.warnings);
    assert!(e.warnings.iter().all(|w| w.contains("not published") && w.contains("outside the vault")), "{:?}", e.warnings);
    // with the setting on they are copied (SITE-036)
    f.publish("\"all_notes\": true, \"outside_media\": true");
    assert_eq!(f.export_with(&libraries).media.len(), 2);
}

// spec: SITE-096, SEC-039
#[test]
fn site_096_a_web_page_and_a_picture_with_script_are_not_copied_and_a_plain_picture_is() {
    let f = Fixture::with("s088", "\"all_notes\": true", &[("N.md", "[page](page.html) [other](Other.HTM) ![[bad.svg]] ![[onclick.svg]] ![[good.svg]]\n")]);
    f.file("page.html", "<script>alert(1)</script>");
    f.file("Other.HTM", "<p>x</p>");
    f.file("bad.svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>");
    f.file("onclick.svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"1\" height=\"1\" onload=\"x()\"/></svg>");
    f.file("good.svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect width=\"1\" height=\"1\" fill=\"red\"/></svg>");
    let e = f.export();
    assert_eq!(e.media.iter().map(|m| m.rsplit('/').next().unwrap()).collect::<Vec<_>>(), ["good.svg"], "{:?}", e.media);
    assert_eq!(e.warnings.len(), 4, "{:?}", e.warnings);
    assert!(e.warnings.iter().all(|w| w.contains("is not published")), "{:?}", e.warnings);
}

// spec: SITE-022, SEC-039
#[test]
fn site_022_a_name_that_windows_keeps_for_itself_is_no_slug_and_its_like_stay() {
    for (name, slug) in [("CON", "con-note"), ("aux", "aux-note"), ("Nul", "nul-note"), ("PRN", "prn-note"), ("com1", "com1-note"), ("LPT9", "lpt9-note"), ("con.", "con-note")] {
        assert_eq!(slug::slug(name), slug, "{name}");
    }
    for (name, slug) in [("console", "console"), ("com0", "com0"), ("com10", "com10"), ("con 2", "con-2"), ("Plan", "plan")] {
        assert_eq!(slug::slug(name), slug, "{name}");
    }
}

// spec: SITE-024, SEC-039
#[test]
fn site_024_the_other_names_hugo_reads_from_a_page_are_moved_under_shale_too() {
    let f = Fixture::with("s024b", "\"all_notes\": true", &[("N.md", "---\nunpublishdate: 2000-01-01\n_build: x\nsummary: s\nkeywords: k\nlinktitle: l\ncategories: c\n---\nText\n")]);
    let fm = front(&page(&f.export(), "n.md"));
    for key in ["unpublishdate", "_build", "summary", "keywords", "linktitle", "categories"] {
        assert!(fm.get(key).is_none(), "{key} is at the top: {fm}");
        assert!(fm["shale"].get(key).is_some(), "{key} is kept under shale: {fm}");
    }
}

// spec: EDIT-186
#[test]
fn edit_186_a_web_image_is_published_with_the_site_when_the_setting_is_on_and_stays_a_link_when_it_fails_or_is_off() {
    let (hit, miss) = ("https://example.invalid/hit.png", "https://example.invalid/miss.png");
    let note = format!("![Sea]({hit})\n\n![Gone]({miss})\n");
    let f = Fixture::with("e186", "\"all_notes\": true, \"web_images\": true", &[("N.md", &note)]);
    let cache = f.root.join("web-cache");
    let _web_dir = crate::web_images::testing::set_job_dir(&cache);
    crate::web_images::testing::cache_picture(&cache, hit);
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    assert!(e.media.iter().any(|m| m.starts_with("static/media/outside/") && m.ends_with(".png")), "the picture is published with the site: {:?}", e.media);
    assert!(b.contains(&format!("[Gone]({miss})")) && !b.contains("![Gone]"), "the failed image is its link: {b}");
    assert!(!everything(&e).contains(cache.to_str().unwrap()), "no path of this computer is written");
    assert_eq!(e.warnings.iter().filter(|w| w.contains(miss)).count(), 1, "{:?}", e.warnings);
    // off (the default): nothing is fetched, the images stay as they were
    let off = Fixture::with("e186-off", "\"all_notes\": true", &[("N.md", &note)]).export();
    assert!(off.media.is_empty() && !off.warnings.iter().any(|w| w.contains("could not be included")), "{:?} {:?}", off.media, off.warnings);
}

// spec: SITE-038
#[test]
fn site_038_a_plugin_drawing_is_never_a_note_and_has_no_page_backlink_or_graph_entry() {
    let f =
        Fixture::with("s038", "\"all_notes\": true", &[("N.md", "![[Sketch.excalidraw]] [[Sketch.excalidraw.md]]\n"), ("Sketch.excalidraw.md", "---\nexcalidraw-plugin: parsed\n---\ndrawing words\n"), ("Board.canvas", "{\"nodes\":[]}")]);
    let e = f.export();
    assert_eq!(written_notes(&e), ["N.md"]);
    assert!(!paths(&e).iter().any(|p| p.to_lowercase().contains("sketch")));
    assert!(!everything(&e).contains("drawing words"));
    assert!(!text(&e, "data/graph.json").to_lowercase().contains("sketch"));
}

// spec: SITE-039, SITE-040
#[test]
fn site_039_backlinks_and_the_graph_hold_the_published_notes_only() {
    let f = Fixture::with("s039", "\"include_tags\": [\"pub\"]", &[("A.md", "#pub\n[[B]] [[B]] [[Hidden]]\n"), ("B.md", "#pub\n[[A]] [[B]] [[#x]]\n"), ("C.md", "#pub\n[[B|see]]\n"), ("Hidden.md", "[[B]] [[A]]\n")]);
    let e = f.export();
    let back: Value = serde_json::from_str(&text(&e, "data/backlinks.json")).unwrap();
    assert_eq!(back["b.md"], serde_json::json!([{"title": "A", "url": "/a/"}, {"title": "C", "url": "/c/"}]), "titles and URLs, every linker once, never the note itself");
    assert_eq!(back["a.md"], serde_json::json!([{"title": "B", "url": "/b/"}]));
    assert!(back.get("c.md").is_none() && back.get("hidden.md").is_none());
    let graph: Value = serde_json::from_str(&text(&e, "data/graph.json")).unwrap();
    let nodes: Vec<&str> = graph["nodes"].as_array().unwrap().iter().map(|n| n["url"].as_str().unwrap()).collect();
    assert_eq!(nodes, ["/a/", "/b/", "/c/"]);
    let links: Vec<(&str, &str)> = graph["links"].as_array().unwrap().iter().map(|l| (l["source"].as_str().unwrap(), l["target"].as_str().unwrap())).collect();
    assert_eq!(links, [("/a/", "/b/"), ("/b/", "/a/"), ("/c/", "/b/")]);
}

// spec: SITE-041, SITE-043
#[test]
fn site_041_folders_become_sections_and_a_folder_note_is_the_sections_text() {
    let f = Fixture::with(
        "s041",
        "\"all_notes\": true",
        &[
            ("Blog/index.md", "Welcome to the blog.\n"),
            ("Blog/First.md", "x\n"),
            ("Blog/Deep/Second.md", "x\n"),
            ("Wiki/Wiki.md", "---\ntitle: The wiki\n---\nWiki text\n"),
            ("Wiki/Page.md", "x\n"),
            ("Loose/One.md", "x\n"),
            ("index.md", "Home text\n"),
            ("Empty/Nothing.txt", "no notes\n"),
        ],
    );
    let e = f.export();
    let blog = page(&e, "blog/_index.md");
    assert_eq!(front(&blog)["title"], "Blog");
    assert!(body(&blog).contains("Welcome to the blog.") && !has(&e, "content/blog/index.md"), "the folder note is the text of the section, not a page");
    assert_eq!(front(&page(&e, "wiki/_index.md"))["title"], "The wiki", "its own title wins");
    assert_eq!(body(&page(&e, "loose/_index.md")).trim(), "", "a folder without a folder note is a section with no text");
    assert_eq!(front(&page(&e, "loose/_index.md"))["title"], "Loose");
    assert!(has(&e, "content/blog/deep/_index.md") && has(&e, "content/blog/deep/second.md"));
    assert!(!paths(&e).iter().any(|p| p.contains("empty") || p.contains("nothing")), "a folder with no published note is no section");
    let home = page(&e, "_index.md");
    assert!(body(&home).contains("Home text"), "the index page is the root folder note and the theme lists the sections and the latest notes");
    assert_eq!(front(&home)["title"], f.dir.file_name().unwrap().to_str().unwrap());
    // a link to a folder note is a link to its section
    f.file("Other.md", "[[/index]] [[Wiki]]\n");
    assert_eq!(body(&page(&f.export(), "other.md")).trim(), "[vault](/) [The wiki](/wiki/)");
}

// spec: SITE-046, SITE-047, SITE-070
#[test]
fn site_046_every_tree_has_the_config_and_the_vendored_theme_of_a_complete_site() {
    let f = Fixture::with("s046", "\"all_notes\": true", &[("N.md", "x\n")]);
    let e = f.export();
    let toml: toml::Table = text(&e, "hugo.toml").parse().unwrap();
    assert_eq!(toml["theme"].as_str(), Some("shale"));
    assert_eq!(toml["title"].as_str(), Some("vault"));
    let gm = &toml["markup"]["goldmark"];
    assert_eq!(gm["renderer"]["unsafe"].as_bool(), Some(true), "unsafe HTML is on");
    assert_eq!(gm["extensions"]["extras"]["subscript"]["enable"].as_bool(), Some(false), "`~~` is strike-through");
    assert_eq!(gm["extensions"]["extras"]["mark"]["enable"].as_bool(), Some(true));
    assert_eq!(gm["extensions"]["extras"]["superscript"]["enable"].as_bool(), Some(true));
    assert_eq!(gm["extensions"]["passthrough"]["enable"].as_bool(), Some(true), "math passes through");
    for path in super::theme::paths() {
        assert!(has(&e, path), "{path} is not in the tree");
    }
    assert!(text(&e, "themes/shale/layouts/_default/_markup/render-passthrough.html").contains("transform.ToMath"));
    assert!(text(&e, "themes/shale/layouts/partials/search.html").contains("pagefind-ui.js"));
    assert!(text(&e, "themes/shale/layouts/partials/backlinks.html").contains("hugo.Data.backlinks"));
    // every file below assets/site is in the tree
    fn files(dir: &std::path::Path, out: &mut Vec<String>, base: &std::path::Path) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                files(&p, out, base);
            } else {
                out.push(p.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/site");
    let mut sources = Vec::new();
    files(&base, &mut sources, &base);
    let mut tree: Vec<String> = super::theme::paths().into_iter().map(|p| p.strip_prefix("themes/shale/").map_or(p.to_string(), |r| format!("theme/{r}"))).collect();
    sources.sort();
    tree.sort();
    assert_eq!(sources, tree, "the files below assets/site/ and the theme the program carries are the same");
}

// spec: SITE-085
#[test]
fn site_085_a_comment_is_in_no_file_of_the_site_but_a_percent_sign_in_code_is() {
    let f =
        Fixture::with("s085", "\"all_notes\": true", &[("N.md", "Visible %%INLINESECRET%% text\n\n%%\nBLOCKSECRET\n\nmore BLOCKSECRET\n%%\n\n- item %%LISTSECRET%% kept\n\n`%%CODESPAN%%`\n\n```\n%%CODEFENCE%%\n```\n\nTail %% UNCLOSED\n")]);
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    let all = everything(&e);
    for gone in ["INLINESECRET", "BLOCKSECRET", "LISTSECRET"] {
        assert!(!all.contains(gone), "{gone} is in the site");
    }
    for kept in ["Visible", "kept", "`%%CODESPAN%%`", "%%CODEFENCE%%", "Tail %% UNCLOSED"] {
        assert!(b.contains(kept), "{kept} is not in the page: {b}");
    }
}

// spec: EDIT-317
#[test]
fn edit_317_the_site_says_the_doubtful_comments_of_a_note() {
    // the `<!--` of line 3 is never closed: it is text, so the comment below it is a comment, and the site says so (once, with no text of the note)
    let f = Fixture::with("e317", "\"all_notes\": true", &[("N.md", "# N\n\nTail <!-- never closed\n\n%%SITESECRET%% shown?\n")]);
    let e = f.export();
    assert!(!everything(&e).contains("SITESECRET"), "the comment under an opener that is text is a comment");
    let said: Vec<&String> = e.warnings.iter().filter(|w| w.contains(", line ")).collect();
    assert_eq!(said.len(), 1, "{:?}", e.warnings);
    assert!(said[0].starts_with("“N.md”, line 3") && said[0].contains("never closed") && !said[0].contains("SITESECRET"), "{said:?}");
}

// spec: EDIT-316
#[test]
fn edit_316_no_comment_mark_pairs_across_the_notes_of_the_site() {
    use crate::block_cuts_tests::cross_note::*;
    let f = Fixture::with("e316", "\"all_notes\": true", &[("E.md", E), ("E2.md", E2), ("H1.md", HOST_ONE), ("H2.md", HOST_TWO)]);
    let e = f.export();
    let (one, two) = (body(&page(&e, "h1.md")), body(&page(&e, "h2.md")));
    check("the site", &|w| one.contains(w), &|w| two.contains(w));
}

// spec: LINK-009
#[test]
fn link_009_a_block_with_an_id_gets_an_anchor_and_a_link_to_it_goes_there() {
    let f = Fixture::with("l009", "\"all_notes\": true", &[("A.md", "Claim text ^abc12\n\n- item ^it1\n- other\n\nSee [[B#^xyz|there]] and [[#^abc12]] and [[#^none]].\n"), ("B.md", "Other ^xyz\n")]);
    let e = f.export();
    let a = body(&page(&e, "a.md"));
    assert!(a.contains("Claim text <a id=\"blk-abc12\"></a>"), "{a}");
    assert!(a.contains("- item <a id=\"blk-it1\"></a>"), "{a}");
    assert!(!a.contains("text ^abc12") && !a.contains("item ^it1"), "the markers are not in the page: {a}");
    assert!(a.contains("#blk-xyz)") && a.contains("#blk-abc12)"), "{a}");
    assert!(!a.contains("blk-none"), "a block that is not there is a link to the page: {a}");
    assert!(body(&page(&e, "b.md")).contains("Other <a id=\"blk-xyz\"></a>"));
}

// spec: SITE-088
#[test]
fn site_088_the_theme_carries_the_switcher_and_its_script() {
    let f = Fixture::with("s088", "\"all_notes\": true", &[("N.md", "x\n")]);
    let e = f.export();
    let partial = text(&e, "themes/shale/layouts/partials/versions.html");
    // opt-in: nothing is written unless the parameter is set
    assert!(partial.contains("with site.Params.versionindex"), "{partial}");
    // the plain links that stay without a script
    assert!(partial.contains("latest/") && partial.contains("versions.html"));
    assert!(text(&e, "themes/shale/layouts/_default/baseof.html").contains(r#"partial "versions.html""#));
    let js = text(&e, "themes/shale/static/shale-versions.js");
    assert!(js.contains("versions.json") && js.contains("method: \"HEAD\"") && js.contains("catch"), "the script reads the list, tries the same note and leaves the links on a failure");
}

// spec: SITE-098
#[test]
fn site_098_the_theme_marks_a_preview() {
    let f = Fixture::with("s098", "\"all_notes\": true", &[("N.md", "x\n")]);
    let e = f.export();
    let base = text(&e, "themes/shale/layouts/_default/baseof.html");
    // opt-in like the switcher: the robots line and the note are only written with the parameter `preview`
    assert!(base.contains("with site.Params.preview") && base.contains("<meta name=\"robots\" content=\"noindex\">"), "{base}");
    assert!(base.contains("unreleased development version"), "{base}");
    assert!(text(&e, "themes/shale/layouts/partials/versions.html").contains("Development version"));
    assert!(text(&e, "themes/shale/static/shale-versions.js").contains("unreleased"));
}

// spec: SITE-056, ZAM-080
#[test]
fn site_056_every_address_book_folder_is_private_not_only_the_people_folder() {
    let f = Fixture::new("s056books");
    f.file(
        ".shale/settings.json",
        "{\"version\": 1, \"address_books\": [{\"name\": \"Own\", \"folder\": \"Kontakte\"}, {\"name\": \"Work\", \"folder\": \"Firma/Leute/\"}], \"publish\": {\"enabled\": true, \"all_notes\": true, \"include_folders\": [\"Firma\"]}}",
    );
    for (path, text) in [("Kontakte/Ada.md", "x\n"), ("Firma/Leute/Bob.md", "x\n"), ("Firma/Plan.md", "x\n"), ("Plain.md", "x\n")] {
        f.file(path, text);
    }
    let mut n = written_notes(&f.export()).into_iter().map(String::from).collect::<Vec<_>>();
    n.sort();
    assert_eq!(n, ["Firma/Plan.md", "Plain.md"], "the notes of both books are held back");
    let c = super::plan::choice(&f.vault(), &f.settings());
    assert_eq!(c.held_back.iter().map(|p| crate::vault::rel_to_string(p)).collect::<Vec<_>>(), ["Firma/Leute/Bob.md", "Kontakte/Ada.md"]);
}

// spec: DMS-062
#[test]
fn dms_062_a_paperless_link_is_published_as_the_ordinary_web_link_it_is() {
    let f = Fixture::with("dms062", "\"all_notes\": true", &[("Start.md", "See [Rechnung](https://paperless.example/documents/7/details) and [Brief](https://paperless.lan/documents/8) and [x](https://example.org/documents/7/details).\n")]);
    let e = f.export();
    let b = body(&page(&e, "start.md"));
    assert!(b.contains("[Rechnung](https://paperless.example/documents/7/details) and [Brief](https://paperless.lan/documents/8) and [x](https://example.org/documents/7/details)"), "{b}");
}

// spec: SITE-056, SITE-095, ZAM-080, ADDON-019, ADDON-025
#[test]
fn addon_019_everything_below_the_addons_folder_is_private_and_a_note_taken_out_keeps_its_type() {
    let f = Fixture::new("s056addons");
    f.file(".shale/settings.json", "{\"version\": 1, \"publish\": {\"enabled\": true, \"all_notes\": true}}");
    for (path, text) in [
        ("addons/Clips/2026/12/Clip.md", "A clip with no private type.\n"),
        ("addons/Zammad-Tickets/2026/12/T.md", "No front matter.\n"),
        ("Moved out.md", "---\ntype: email\n---\nA mail the person dragged out of addons/.\n"),
        ("Moved ticket.md", "---\ntype: zammad-ticket\n---\nA ticket dragged out.\n"),
        ("Plain.md", "x\n"),
        ("Zammad-Tickets/Old.md", "an old ticket folder, not moved yet\n"),
    ] {
        f.file(path, text);
    }
    let mut n = written_notes(&f.export()).into_iter().map(String::from).collect::<Vec<_>>();
    n.sort();
    assert_eq!(n, ["Plain.md"], "the folder holds back its notes, the type holds back the ones taken out");
    let folders: Vec<(String, &str)> = crate::publish_rules::rules::private_folders(&f.settings());
    assert_eq!(folders[0], ("addons".to_string(), crate::publish_rules::rules::ADDON_KIND), "the addons folder first, then the people folder and the old ticket folder: {folders:?}");
    assert!(folders.iter().any(|(d, k)| d == "Zammad-Tickets" && *k == "zammad-ticket"));
    // another addons folder from the setting is the private one
    f.file(".shale/settings.json", "{\"version\": 1, \"addons_folder\": \"Quellen\", \"publish\": {\"enabled\": true, \"all_notes\": true}}");
    f.file("Quellen/Mail/M.md", "x\n");
    let mut n = written_notes(&f.export()).into_iter().map(String::from).collect::<Vec<_>>();
    n.sort();
    assert_eq!(n, ["Plain.md", "addons/Clips/2026/12/Clip.md", "addons/Zammad-Tickets/2026/12/T.md"], "`addons/` is an ordinary folder now");
    // a note below the addons folder is published when it says so
    f.file("Quellen/Mail/Ok.md", "---\npublish: true\n---\nx\n");
    assert!(written_notes(&f.export()).contains(&"Quellen/Mail/Ok.md"));
}

// spec: ADDON-036, SITE-056
#[test]
fn addon_036_a_file_that_a_private_note_links_is_not_published_with_a_public_note_unless_the_private_note_is_too() {
    let files = [("Note.md", "see [the spec](z_media/spec.pdf) and ![[z_media/public.pdf]]\n"), ("addons/Zammad/Ticket 1.md", "---\ntype: zammad-ticket\n---\nattached ![[z_media/spec.pdf]]\n")];
    let f = Fixture::with("a036", "\"all_notes\": true", &files);
    f.bytes("z_media/spec.pdf", b"ticket attachment");
    f.bytes("z_media/public.pdf", b"public file");
    let e = f.export();
    assert_eq!(written_notes(&e), ["Note.md"]);
    assert_eq!(e.media, ["static/media/files/z_media/public.pdf"], "the shared file is private, wherever it lies");
    assert!(!everything(&e).contains("ticket attachment") && !everything(&e).contains("spec.pdf)"), "no copy and no link to it");
    assert!(e.warnings.iter().any(|w| w.contains("z_media/spec.pdf") && w.contains("a private note links it")), "{:?}", e.warnings);
    // a file that no private note links is published as before, and ticking the kind publishes the ticket with its file
    let f = Fixture::with("a036b", "\"all_notes\": true, \"private_types\": [\"zammad-ticket\"]", &files);
    f.bytes("z_media/spec.pdf", b"ticket attachment");
    f.bytes("z_media/public.pdf", b"public file");
    let e = f.export();
    let mut media = e.media.clone();
    media.sort();
    assert_eq!(media, ["static/media/files/z_media/public.pdf", "static/media/files/z_media/spec.pdf"]);
}

// spec: SITE-097
#[test]
fn site_097_publishing_copies_the_files_a_note_links_also_when_they_lie_outside_its_folder() {
    let f = Fixture::with("s097", "\"all_notes\": true", &[("Docs/Note.md", "![[z_media/2026/12/a.pdf]] [[addons/shared/b.png]] [c](../Other/files/c.pdf)\n"), ("Other/Elsewhere.md", "![[addons/shared/b.png]]\n")]);
    for n in ["z_media/2026/12/a.pdf", "addons/shared/b.png", "Other/files/c.pdf", "z_media/unlinked.pdf"] {
        f.bytes(n, b"data");
    }
    let e = f.export();
    let mut media = e.media.clone();
    media.sort();
    assert_eq!(media, ["static/media/files/Other/files/c.pdf", "static/media/files/addons/shared/b.png", "static/media/files/z_media/2026/12/a.pdf"], "each file once, the unlinked one not at all");
}

// spec: OWN-020, SITE-001
#[test]
fn own_020_no_file_of_the_site_holds_a_version_of_the_person_not_even_in_an_embedding_note_and_a_marker_without_a_partner_leaves_the_note_out_and_says_so() {
    let f = Fixture::with(
        "own020",
        "\"all_notes\": true",
        &[
            ("A.md", "# A\n\ntext of a\n\n<!-- shale: mine -->\n## h\nSECRET ![[pic.png]]\n<!-- /shale: mine -->\n\n<!-- shale: check 1 sha256-64 a=0123456789abcdef -->\n"),
            ("B.md", "# B\n\nbefore\n\n![[A#h]]\n\n![[A]]\n"),
            ("C.md", "# C\n\n<!-- shale: mine -->\nSECRET\n"),
            ("pic.png", "png"),
        ],
    );
    let e = f.export();
    let all = everything(&e);
    assert!(!all.contains("SECRET") && !all.contains("shale: check") && !all.contains("shale: mine"), "a version of the person's is in the site");
    assert!(all.contains("text of a"), "the rest of the note is");
    assert!(e.warnings.iter().any(|w| w.contains("1 of your versions was not exported")), "{:?}", e.warnings);
    assert!(e.warnings.iter().any(|w| w.contains("“C.md” is left out") && w.contains("line 3")), "the note is named: {:?}", e.warnings);
    assert!(!e.notes.iter().any(|(n, _)| n == "C.md"), "and it is not in the site");
}

// spec: DATA-034, SITE-003
#[test]
fn data_034_a_note_that_could_not_be_read_is_not_a_page_and_the_result_says_so() {
    let f = Fixture::with("data034", "\"all_notes\": true", &[("Good.md", "# Good\n"), ("Bad.md", &format!("{}\n", crate::vault::PANIC_MARKER))]);
    let e = f.export();
    assert_eq!(written_notes(&e), ["Good.md"]);
    let said: Vec<&String> = e.warnings.iter().filter(|w| w.contains("Bad.md")).collect();
    assert_eq!(said.len(), 1, "named once: {:?}", e.warnings);
    assert!(said[0].contains("is not published") && said[0].contains(crate::vault::READ_FAILED_WHY), "{said:?}");
}

// spec: SITE-002, #1488
#[test]
fn site_002_notes_that_cannot_be_read_are_not_published_and_the_result_says_so_in_one_line() {
    let f = Fixture::with("s1488", "\"all_notes\": true", &[("Plan.md", "# Plan\n\nwords\n")]);
    f.bytes("Bad.md", crate::markdown::export_unreadable_tests::DAMAGED);
    let one = super::plan::build(&f.vault()).unwrap();
    assert_eq!(written_notes(&one), ["Plan.md"]);
    // (removing `chosen.unreadable_words` in `plan::build_with` leaves the note out without a word)
    let said: Vec<&String> = one.warnings.iter().filter(|w| w.contains("“Bad.md”")).collect();
    assert_eq!(said.len(), 1, "{:?}", one.warnings);
    assert!(said[0].contains(&f.vault().notes[std::path::Path::new("Bad.md")].unreadable.clone().unwrap()), "{said:?}");
    // many: one line, and not all of them by name
    for n in ["B2", "B3", "B4", "B5"] {
        f.bytes(&format!("{n}.md"), crate::markdown::export_unreadable_tests::DAMAGED);
    }
    let many = super::plan::build(&f.vault()).unwrap();
    let lines: Vec<&String> = many.warnings.iter().filter(|w| w.contains("could not be read")).collect();
    assert_eq!(lines.len(), 1, "{:?}", many.warnings);
    assert!(lines[0].starts_with("5 notes") && lines[0].contains("and 2 more"), "{lines:?}");
}

// spec: SITE-002, #1488
#[test]
fn site_002_a_vault_whose_chosen_notes_are_all_unreadable_gives_an_empty_site_that_still_says_why() {
    let f = Fixture::with("s1488-all", "\"all_notes\": true", &[]);
    f.bytes("Bad.md", crate::markdown::export_unreadable_tests::DAMAGED);
    let e = super::plan::build(&f.vault()).unwrap();
    assert!(e.notes.is_empty() && e.empty_because.is_some());
    // (removing `refused` from the `empty_site` call in `plan::build_with` drops the words)
    assert_eq!(e.warnings.iter().filter(|w| w.contains("“Bad.md”")).count(), 1, "{:?}", e.warnings);
}

// spec: EXT-393
#[test]
fn ext_393_a_publish_that_is_stopped_does_not_wait_for_a_diagram() {
    use crate::diagram_embed::{test_source::FakeSource, use_service, Bounds, Limits, Service};
    use std::sync::atomic::Ordering;
    let f = Fixture::with("s393stop", "\"all_notes\": true", &[("Plan.fake", "page"), ("Note.md", "![[Plan.fake]]\n")]);
    let source = FakeSource::new();
    source.hold.store(true, Ordering::SeqCst);
    let service = Service::new(Bounds::STANDARD, Limits::STANDARD);
    service.set_source(Some(source.clone()));
    let _own = use_service(service);
    let cancel = crate::busy::Cancel::default();
    cancel.cancel();
    let (hold, done) = (source.clone(), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let finished = done.clone();
    // (lets a fetch go that nothing ends, so that the test fails instead of hanging: counted turns, no time)
    let watcher = std::thread::spawn(move || {
        let mut turns = 0;
        while !finished.load(Ordering::SeqCst) && turns < 2_000_000 {
            if hold.fetched() > 0 {
                turns += 1;
            }
            std::thread::yield_now();
        }
        hold.hold.store(false, Ordering::SeqCst);
    });
    let export = super::plan::build_with(&f.vault(), false, &crate::shapes::makers::Lookup::new(Default::default(), Vec::new()), &cancel);
    done.store(true, Ordering::SeqCst);
    watcher.join().unwrap();
    // break: no `refuse_stopped` in `build_with` (the site without the diagram would count as made)
    assert!(export.is_err(), "a stopped export makes no site");
    // break: `env.cancel` in `diagram_target`
    assert!(source.fetched() == 0 || source.saw_cancel.load(Ordering::SeqCst) == 1, "the fetch was not told to stop: {}", source.fetched());
}

// spec: EDIT-469, EDIT-472
#[test]
fn edit_469_an_attendee_list_on_the_site_has_its_count_and_no_task() {
    let f = Fixture::with("att", "\"all_notes\": true", &[("N.md", "> [!attendees]\n> - [x] Ada\n> - [ ] Ben\n")]);
    let e = f.export();
    let b = body(&page(&e, "n.md"));
    assert!(b.contains("data-callout=\"attendees\"") && b.contains("1 of 2 present"), "{b}");
    assert!(b.contains("\u{2705} Ada") && b.contains("\u{2b1c} Ben"), "{b}");
    assert!(!b.contains("[x]") && !b.contains("[ ]") && !b.contains("~~"), "{b}");
}

// spec: ADDON-036, SITE-056
#[test]
fn addon_036_a_file_that_a_note_which_cannot_be_read_may_link_is_not_published() {
    let public = "![[z_media/spec.pdf]] ![[z_media/Wide.pdf]] ![[z_media/My Plan.pdf]] ![[z_media/Case.pdf]] ![[z_media/half.pdf]] ![[z_media/open.pdf]]\n";
    let f = Fixture::with("a036unread", "\"all_notes\": true", &[("Note.md", public)]);
    for name in ["spec", "Wide", "My Plan", "Case", "half", "open"] {
        f.bytes(&format!("z_media/{name}.pdf"), name.as_bytes());
    }
    // damaged (a byte that is not UTF-8), with a damaged byte inside a second target
    f.bytes("Damaged.md", b"# B\xc3\xa4d \xc3\xbc\xc3\xb6\xc3\xa4\n\n![[z_media/spec.pdf]] ![[z_media/ha\xfflf.pdf]]\n");
    // UTF-16 with its mark
    let wide: Vec<u8> = [0xff, 0xfe].into_iter().chain("![[z_media/WIDE.PDF]]\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
    f.bytes("Wide.md", &wide);
    // Shale's own reading fails on it: only the names in its bytes count, in another case and percent-encoded
    f.file("Fails.md", &format!("{}\n[x](z_media/my%20plan.pdf) [[CASE.PDF]]\n", crate::vault::PANIC_MARKER));
    let vault = f.vault();
    for note in ["Damaged.md", "Wide.md", "Fails.md"] {
        assert!(vault.notes[std::path::Path::new(note)].unreadable.is_some(), "{note}");
    }
    let e = super::plan::build(&vault).unwrap();
    assert_eq!(written_notes(&e), ["Note.md"]);
    // the breaks: take the `add_may_link` call out of `private_linked_files` (all six are published); read UTF-8 only in `readings` (Wide.pdf); leave `percent_decode` out of
    // `add_named` (My Plan.pdf); leave `name_key` off the texts there (Case.pdf); leave the replacement character branch out of `add_linked` (half.pdf)
    assert_eq!(e.media, ["static/media/files/z_media/open.pdf"]);
    assert!(e.warnings.iter().any(|w| w.contains("z_media/spec.pdf") && w.contains("a note that cannot be read")), "{:?}", e.warnings);

    // a note that cannot be read from disk (a folder of its name stands there now): no site
    std::fs::remove_file(f.dir.join("Damaged.md")).unwrap();
    std::fs::create_dir(f.dir.join("Damaged.md")).unwrap();
    // the break: answer the error of `fsutil::read` in `add_may_link` with `continue`: there is a site
    let err = super::plan::build(&vault).err().unwrap();
    assert!(err.contains("Damaged.md") && err.contains("nothing is published"), "{err}");
    // one that is gone meanwhile links nothing
    std::fs::remove_dir(f.dir.join("Damaged.md")).unwrap();
    let e = super::plan::build(&vault).unwrap();
    assert!(e.media.contains(&"static/media/files/z_media/spec.pdf".to_string()), "{:?}", e.media);
}

// spec: DATA-063
// the break: take `unread_folders::refuse` out of `build_with` (plan.rs): the site is made without the page of `Team/B.md`
#[test]
fn data_063_no_site_is_made_while_a_folder_of_the_vault_cannot_be_read() {
    let f = Fixture::with("unread-folder", "\"all_notes\": true", &[("A.md", "a\n"), ("Team/B.md", "b\n")]);
    let vault = f.vault();
    crate::vault::unread_folders::testing::fail(Some((&f.dir.join("Team"), std::io::ErrorKind::TimedOut)));
    let stopped = super::plan::build(&vault).err();
    crate::vault::unread_folders::testing::fail(None);
    assert!(stopped.unwrap().contains("the folder \"Team\" cannot be read now"));
    super::plan::build(&vault).unwrap();
}

// spec: SYNC-264
// the break: take `drives::check` out of `build_with` (plan.rs): the site is made without the page of `Media/B.md`
#[test]
fn sync_264_a_site_is_not_made_while_a_drive_with_notes_is_away() {
    use crate::git::drives::{self, testing};
    let f = Fixture::with("drive-away", "\"all_notes\": true", &[("A.md", "a\n"), ("Media/B.md", "b\n")]);
    let media = f.dir.join("Media");
    testing::mount(&media);
    drives::note_listed(&f.dir, || Ok(b"A.md\0Media/B.md\0".to_vec())).unwrap();
    let there = super::plan::build(&f.vault()).map(|_| ());
    testing::unmount(&media);
    let away = super::plan::build(&f.vault()).err();
    there.unwrap();
    assert!(away.unwrap().contains("the folder \"Media\""));
}
