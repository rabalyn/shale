//! EXT-141 (the tests of the add-on moved with its code), XWIKI-001, XWIKI-002, XWIKI-023, XWIKI-040, XWIKI-053 to XWIKI-056, XWIKI-071, EXT-142: the pages and attachments worked out from the entries of a plan, and the
//! settings they are worked out for. Pure data in, no host and no network.

use crate::client::MAX_ATTACHMENT;
use crate::config::{home_of, Config, Login};
use crate::plan::{build_page, layout, Entries};
use serde_json::json;
use shale_source_protocol::doc::{Block as B, Doc, FileRef, Inline as I};
use shale_source_protocol::{EntryKind, SinkEntry};

fn entry(key: &str, kind: EntryKind, size: u64, sha: &str) -> SinkEntry {
    SinkEntry { key: key.into(), kind, size, sha256: sha.repeat(64)[..64].to_string(), title: key.into(), block: None, source_sha256: None, format: None }
}

fn render(key: &str, block: u32, format: &str) -> SinkEntry {
    SinkEntry { block: Some(block), source_sha256: Some("f".repeat(64)), format: Some(format.into()), ..entry(key, EntryKind::Render, 5, "e") }
}

fn cfg(home: &str) -> Config {
    Config { server: "https://wiki.example.test".into(), wiki: "xwiki".into(), target: vec!["Docs".into()], home: home.into(), login: Login::Basic }
}

fn figure(key: &str) -> B {
    B::Figure { key: key.into(), url: None, alt: String::new(), title: String::new(), caption: vec![], width: None }
}

fn text(s: &str) -> B {
    B::Paragraph { content: vec![I::Text { text: s.into() }] }
}

// spec: XWIKI-053, XWIKI-054, XWIKI-061
#[test]
fn xwiki_053_only_notes_in_the_home_folder_are_pushed_and_land_below_a_nested_target() {
    let mut c = cfg("Work/Wiki");
    c.target = vec!["Main".into(), "Team X".into()];
    let notes: Vec<String> = ["Work/Wiki/Guide.md", "Work/Wiki/Infra/Net.md", "Other/Out.md", "Work/Wikis/Near.md"].iter().map(|s| s.to_string()).collect();
    let l = layout(&c, &notes);
    assert_eq!(l.inside, ["Work/Wiki/Guide.md", "Work/Wiki/Infra/Net.md"]);
    assert_eq!(l.outside, ["Other/Out.md", "Work/Wikis/Near.md"]);
    assert_eq!(l.refs["Work/Wiki/Infra/Net.md"].reference(), "Main.Team X.Infra.Net.WebHome");
    assert!(!l.refs.contains_key("Other/Out.md"), "a note outside the home folder has no page");
    // the whole vault when there is no home folder
    assert_eq!(layout(&cfg(""), &notes).inside.len(), 4);
}

// spec: XWIKI-023, XWIKI-071, EXT-134
#[test]
fn xwiki_023_the_files_and_diagrams_a_note_shows_are_its_attachments_with_stable_names_and_the_title_comes_from_the_note() {
    let entries = vec![
        entry("Folder/Note.md", EntryKind::Note, 10, "a"),
        entry("img/pic.png", EntryKind::File, 3, "b"),
        entry("other/pic.png", EntryKind::File, 3, "c"),
        entry("docs/Manual.pdf", EntryKind::File, 3, "d"),
        render("Folder/Note.md", 1, "png"),
        render("Folder/Note.md", 2, "svg"),
    ];
    let by = Entries::of(&entries);
    let l = layout(&cfg(""), &Entries::note_keys(&entries));
    let doc = Doc {
        blocks: vec![
            figure("img/pic.png"),
            figure("other/pic.png"),
            figure("img/pic.png"),
            B::Render { block: 1, alt: String::new() },
            B::Render { block: 2, alt: "Formula".into() },
            B::Paragraph { content: vec![I::Link { key: Some("docs/Manual.pdf".into()), url: None, colour: None, anchor: None, content: vec![I::Text { text: "m".into() }] }] },
        ],
        files: vec![FileRef { key: "img/pic.png".into(), name: "pic.png".into() }, FileRef { key: "other/pic.png".into(), name: "pic.png".into() }, FileRef { key: "docs/Manual.pdf".into(), name: "Manual.pdf".into() }],
        ..Doc::default()
    };
    let page = build_page("Folder/Note.md", &entries[0], &doc, &l, &by).unwrap();
    assert_eq!(page.title, "Note", "no title: the file name");
    assert_eq!(page.page.reference(), "Docs.Folder.Note.WebHome");
    // two files of one name: the second gets a piece of its hash; the same file twice is one attachment
    let names: Vec<&str> = page.attachments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["pic.png", &format!("{}-pic.png", "c".repeat(6)), "mermaid-1.png", "mermaid-2.svg", "Manual.pdf"]);
    assert!(page.content.contains(&format!("[[image:{}-pic.png]]", "c".repeat(6))), "{}", page.content);
    let diagram = page.attachments.iter().find(|a| a.name == "mermaid-1.png").unwrap();
    assert_eq!((diagram.key.as_str(), diagram.block, diagram.hash.as_str()), ("Folder/Note.md", Some(1), "f".repeat(64).as_str()), "the hash of a diagram is of its source");
    assert_eq!(page.entry_hash, entries[0].sha256);
    assert!(page.warnings.is_empty(), "{:?}", page.warnings);
}

// spec: XWIKI-013, XWIKI-023
#[test]
fn xwiki_013_a_file_over_the_limit_is_not_attached_and_said_with_the_note_it_is_in() {
    let entries = vec![entry("A.md", EntryKind::Note, 10, "a"), entry("big.png", EntryKind::File, MAX_ATTACHMENT + 1, "b")];
    let by = Entries::of(&entries);
    let l = layout(&cfg(""), &Entries::note_keys(&entries));
    let doc = Doc { blocks: vec![figure("big.png"), text("x")], files: vec![FileRef { key: "big.png".into(), name: "big.png".into() }], ..Doc::default() };
    let page = build_page("A.md", &entries[0], &doc, &l, &by).unwrap();
    assert!(page.attachments.is_empty());
    assert!(page.warnings.iter().any(|w| w.starts_with("A.md: ") && w.contains("big.png is not pushed") && w.contains("50 MB")), "{:?}", page.warnings);
}

// spec: XWIKI-071
#[test]
fn xwiki_071_a_diagram_whose_name_a_file_has_is_not_attached_twice_and_a_note_without_a_page_is_none() {
    let entries = vec![entry("A.md", EntryKind::Note, 10, "a"), entry("mermaid-1.png", EntryKind::File, 3, "b"), render("A.md", 1, "png")];
    let by = Entries::of(&entries);
    let l = layout(&cfg(""), &Entries::note_keys(&entries));
    let doc = Doc { blocks: vec![figure("mermaid-1.png"), B::Render { block: 1, alt: "d".into() }], files: vec![FileRef { key: "mermaid-1.png".into(), name: "mermaid-1.png".into() }], ..Doc::default() };
    let page = build_page("A.md", &entries[0], &doc, &l, &by).unwrap();
    assert_eq!(page.attachments.len(), 1);
    assert!(page.warnings.iter().any(|w| w.contains("already attached")), "{:?}", page.warnings);
    // a note that has no page (outside the home folder) is no page
    let l = layout(&cfg("Sub"), &Entries::note_keys(&entries));
    assert!(build_page("A.md", &entries[0], &doc, &l, &by).is_none());
}

// spec: XWIKI-002, XWIKI-040, XWIKI-047, XWIKI-054, XWIKI-055, XWIKI-056
#[test]
fn xwiki_040_the_settings_are_read_checked_and_a_pasted_page_address_sets_what_the_settings_leave_empty() {
    let settings = |v: serde_json::Value| Config::from_settings(&v, "");
    let ok = settings(json!({"url": "https://wiki.example.test/xwiki/", "space": "Main / Team X", "home": "/Work/Wiki/", "login": "cookie", "wiki": "w2", "password": {"stored": true}})).unwrap();
    assert_eq!(ok, Config { server: "https://wiki.example.test/xwiki".into(), wiki: "w2".into(), target: vec!["Main".into(), "Team X".into()], home: "Work/Wiki".into(), login: Login::Cookie });
    assert_eq!(ok.space(), "Main / Team X");
    let basic = settings(json!({"url": "http://localhost:8080", "space": "Docs"})).unwrap();
    assert_eq!((basic.login, basic.wiki.as_str(), basic.home.as_str()), (Login::Basic, "xwiki", ""), "the defaults: basic, the main wiki, the top of the vault");
    // an address of a page gives the server, the wiki and the target, and the settings win where they say something
    let page = settings(json!({"url": "https://h.example.test/xwiki/bin/view/Main/Team%20X/WebHome"})).unwrap();
    assert_eq!((page.server.as_str(), page.wiki.as_str(), page.target.clone()), ("https://h.example.test/xwiki", "xwiki", vec!["Main".to_string(), "Team X".to_string()]));
    let both = settings(json!({"url": "https://h.example.test/wiki/hr/view/A/B/", "space": "Own", "wiki": "other"})).unwrap();
    assert_eq!((both.wiki.as_str(), both.target.clone()), ("other", vec!["Own".to_string()]));
    // what is not usable is said without repeating the address
    for (v, words) in [
        (json!({"space": "A"}), "no address"),
        (json!({"url": "http://wiki.example.org", "space": "A"}), "https"),
        (json!({"url": "https://u:secret@wiki.example.org", "space": "A"}), "user name or a password"),
        (json!({"url": "ftp://wiki.example.org", "space": "A"}), "https"),
        (json!({"url": "https://wiki.example.org/x?q=1", "space": "A"}), "query"),
        (json!({"url": "https://wiki.example.org"}), "no target"),
        (json!({"url": "https://wiki.example.org", "space": "A / / B"}), "part 2"),
        (json!({"url": "https://wiki.example.org", "space": "A", "login": "sso"}), "neither"),
    ] {
        let e = settings(v).unwrap_err();
        assert!(e.contains(words) && !e.contains("secret"), "{words}: {e}");
    }
    // with nothing typed the target is the vault's name when that is a clean name of a page (XWIKI-002)
    let office = Config::from_settings(&json!({"url": "https://wiki.example.org"}), "Office").unwrap();
    assert_eq!(office.target, ["Office"]);
    let e = Config::from_settings(&json!({"url": "https://wiki.example.org"}), "Team.Wiki").unwrap_err();
    assert!(e.contains("vault's name") && e.contains("Team_Wiki"), "{e}");
    assert_eq!(Config::from_settings(&json!({"url": "https://wiki.example.org", "space": "Typed"}), "Office").unwrap().target, ["Typed"], "a typed target wins");
    assert_eq!(home_of("").unwrap(), "");
    assert_eq!(home_of(" a/b ").unwrap(), "a/b");
    for bad in ["a//b", ".hidden", "a/../b", "c:d", "a\\b", "a/.git"] {
        assert!(home_of(bad).is_err(), "{bad}");
    }
}
