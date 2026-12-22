//! EXT-141 (the tests of the add-on moved with its code), XWIKI-001, XWIKI-002, XWIKI-023, XWIKI-040, XWIKI-053 to XWIKI-056, XWIKI-071, EXT-142: the pages and attachments worked out from the entries of a plan, and the
//! settings they are worked out for. Pure data in, no host and no network.

use crate::client::MAX_ATTACHMENT;
use crate::config::{home_of, Config, Home, Login};
use crate::plan::{build_page, layout, Entries};
use crate::push::{Outcome, Problem};
use crate::result;
use serde_json::json;
use shale_source_protocol::doc::{Block as B, Doc, FileRef, Inline as I};
use shale_source_protocol::{EntryKind, LineLevel, SinkEntry, MAX_LINES, MAX_RESULT_BYTES};

fn entry(key: &str, kind: EntryKind, size: u64, sha: &str) -> SinkEntry {
    SinkEntry { key: key.into(), kind, size, sha256: sha.repeat(64)[..64].to_string(), title: key.into(), block: None, source_sha256: None, format: None }
}

fn render(key: &str, block: u32, format: &str) -> SinkEntry {
    SinkEntry { block: Some(block), source_sha256: Some("f".repeat(64)), format: Some(format.into()), ..entry(key, EntryKind::Render, 5, "e") }
}

fn cfg(home: &str) -> Config {
    Config { server: "https://wiki.example.test".into(), wiki: "xwiki".into(), homes: vec![Home { home: home.into(), target: vec!["Docs".into()] }], old_settings: false, login: Login::Basic }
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
    c.homes[0].target = vec!["Main".into(), "Team X".into()];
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
    let one = Home { home: "Work/Wiki".into(), target: vec!["Main".into(), "Team X".into()] };
    assert_eq!(ok, Config { server: "https://wiki.example.test/xwiki".into(), wiki: "w2".into(), homes: vec![one], old_settings: true, login: Login::Cookie });
    assert_eq!(ok.spaces(), "Main / Team X");
    let basic = settings(json!({"url": "http://localhost:8080", "space": "Docs"})).unwrap();
    assert_eq!((basic.login, basic.wiki.as_str(), basic.homes[0].home.as_str()), (Login::Basic, "xwiki", ""), "the defaults: basic, the main wiki, the top of the vault");
    // an address of a page gives the server, the wiki and the target, and the settings win where they say something
    let page = settings(json!({"url": "https://h.example.test/xwiki/bin/view/Main/Team%20X/WebHome"})).unwrap();
    assert_eq!((page.server.as_str(), page.wiki.as_str(), page.homes[0].target.clone()), ("https://h.example.test/xwiki", "xwiki", vec!["Main".to_string(), "Team X".to_string()]));
    let both = settings(json!({"url": "https://h.example.test/wiki/hr/view/A/B/", "space": "Own", "wiki": "other"})).unwrap();
    assert_eq!((both.wiki.as_str(), both.homes[0].target.clone()), ("other", vec!["Own".to_string()]));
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
    assert_eq!(office.homes[0].target, ["Office"]);
    let e = Config::from_settings(&json!({"url": "https://wiki.example.org"}), "Team.Wiki").unwrap_err();
    assert!(e.contains("vault's name") && e.contains("Team_Wiki"), "{e}");
    assert_eq!(Config::from_settings(&json!({"url": "https://wiki.example.org", "space": "Typed"}), "Office").unwrap().homes[0].target, ["Typed"], "a typed target wins");
    assert_eq!(home_of("").unwrap(), "");
    assert_eq!(home_of(" a/b ").unwrap(), "a/b");
    for bad in ["a//b", ".hidden", "a/../b", "c:d", "a\\b", "a/.git"] {
        assert!(home_of(bad).is_err(), "{bad}");
    }
}

/// Two homes, each with its own target: `Team A` into `Main / A`, `Team B/Docs` into `Main / B`.
fn two_homes() -> Config {
    let mut c = cfg("Team A");
    c.homes[0].target = vec!["Main".into(), "A".into()];
    c.homes.push(Home { home: "Team B/Docs".into(), target: vec!["Main".into(), "B".into()] });
    c
}

// spec: XWIKI-160
#[test]
fn xwiki_160_each_home_lands_below_its_own_target_and_a_note_outside_every_home_is_listed_as_outside() {
    let notes: Vec<String> = ["Team A/One.md", "Team B/Docs/Sub/Two.md", "Team B/Other.md", "Team A/Sub/Three.md", "Loose.md"].iter().map(|s| s.to_string()).collect();
    let l = layout(&two_homes(), &notes);
    assert_eq!(l.inside, ["Team A/One.md", "Team A/Sub/Three.md", "Team B/Docs/Sub/Two.md"], "home by home");
    assert_eq!(l.outside, ["Team B/Other.md", "Loose.md"], "outside every home, also beside a home's folder");
    assert_eq!(l.refs["Team A/One.md"].reference(), "Main.A.One.WebHome");
    assert_eq!(l.refs["Team A/Sub/Three.md"].reference(), "Main.A.Sub.Three.WebHome");
    assert_eq!(l.refs["Team B/Docs/Sub/Two.md"].reference(), "Main.B.Sub.Two.WebHome", "its own home's target and the path below that home");
    assert!(!l.refs.contains_key("Loose.md") && !l.refs.contains_key("Team B/Other.md"));
    let groups: Vec<(&str, usize)> = l.groups.iter().map(|g| (g.home.home.as_str(), g.notes.len())).collect();
    assert_eq!(groups, [("Team A", 2), ("Team B/Docs", 1)]);
}

// spec: XWIKI-160
#[test]
fn xwiki_160_nested_or_equal_targets_are_refused_naming_both_rows_before_any_request() {
    let settings = |rows: serde_json::Value| Config::from_settings(&json!({"url": "https://wiki.example.test", "homes": rows}), "Office");
    let ok = settings(json!([{"home": "A", "space": "Main / A"}, {"home": "B", "space": "Main / B"}])).unwrap();
    assert!(!ok.old_settings && ok.homes.len() == 2, "{ok:?}");
    for (rows, words) in [
        (json!([{"home": "A", "space": "Main / A"}, {"home": "B", "space": "main / a"}]), "Row 1 and row 2 have the same target"),
        (json!([{"home": "A", "space": "Main"}, {"home": "B", "space": "X"}, {"home": "C", "space": "Main / Team"}]), "Row 1 and row 3 have the same target"),
        (json!([{"home": "A", "space": "X"}, {"home": "a/Sub", "space": "Y"}]), "Row 1 and row 2 name the same home folder"),
        (json!([{"home": "", "space": "X"}, {"home": "B", "space": "Y"}]), "Row 1 and row 2 name the same home folder"),
    ] {
        let e = settings(rows).unwrap_err();
        assert!(e.contains(words), "{words}: {e}");
    }
    // a row that cannot be used is named by its number, and what was typed is not repeated
    let e = settings(json!([{"home": "A", "space": "Main"}, {"home": "../secret", "space": "Y"}])).unwrap_err();
    assert!(e.starts_with("Row 2: ") && !e.contains("secret"), "{e}");
}

// spec: XWIKI-160
#[test]
fn xwiki_160_the_old_single_home_is_read_as_one_row_and_the_dry_run_says_so() {
    let url = "https://wiki.example.test";
    let old = Config::from_settings(&json!({"url": url, "home": "Work", "space": "Main / Old"}), "Office").unwrap();
    assert!(old.old_settings);
    assert_eq!(old.homes, [Home { home: "Work".into(), target: vec!["Main".into(), "Old".into()] }]);
    let said = |c: &Config, dry_run: bool| -> Vec<String> { result::of(c, &layout(c, &[]), &Outcome::default(), None, dry_run, &[], false).lines.into_iter().map(|l| l.text).collect() };
    let note = "One home from the old settings: add it as a row on Settings → Add-ons → Publishing";
    assert!(said(&old, true).iter().any(|l| l == note), "{:?}", said(&old, true));
    assert!(!said(&old, false).iter().any(|l| l == note), "only the dry run says it");
    // the rows win as soon as there is one, an empty list is the old settings
    let rows = Config::from_settings(&json!({"url": url, "home": "Work", "space": "Main / Old", "homes": [{"home": "New", "space": "Main / New"}]}), "Office").unwrap();
    assert!(!rows.old_settings && rows.homes.len() == 1 && rows.homes[0].home == "New", "{rows:?}");
    assert!(!said(&rows, true).iter().any(|l| l == note));
    let empty = Config::from_settings(&json!({"url": url, "home": "Work", "space": "Main / Old", "homes": []}), "Office").unwrap();
    assert!(empty.old_settings && empty.homes[0].home == "Work");
}

// spec: XWIKI-161
#[test]
fn xwiki_161_a_link_to_a_note_of_another_home_points_at_that_homes_page() {
    let entries = vec![entry("Team A/One.md", EntryKind::Note, 10, "a"), entry("Team B/Docs/Two.md", EntryKind::Note, 10, "b"), entry("Loose.md", EntryKind::Note, 10, "c")];
    let by = Entries::of(&entries);
    let l = layout(&two_homes(), &Entries::note_keys(&entries));
    let link = |key: &str, label: &str| I::Link { key: Some(key.into()), url: None, colour: None, anchor: None, content: vec![I::Text { text: label.into() }] };
    let doc = Doc { blocks: vec![B::Paragraph { content: vec![link("Team B/Docs/Two.md", "b"), I::Text { text: " and ".into() }, link("Loose.md", "l")] }], ..Doc::default() };
    let page = build_page("Team A/One.md", &entries[0], &doc, &l, &by).unwrap();
    assert_eq!(page.page.reference(), "Main.A.One.WebHome");
    assert_eq!(page.content, "[[b>>doc:Main.B.Two.WebHome]] and l", "the other home's page; a note in no home is its text");
}

fn video_page(c: &Config) -> String {
    let entries = vec![entry("Folder/Note.md", EntryKind::Note, 10, "a"), entry("media/clip.mp4", EntryKind::File, 3, "b")];
    let by = Entries::of(&entries);
    let l = layout(c, &Entries::note_keys(&entries));
    let doc = Doc { blocks: vec![figure("media/clip.mp4")], files: vec![FileRef { key: "media/clip.mp4".into(), name: "clip.mp4".into() }], ..Doc::default() };
    let page = build_page("Folder/Note.md", &entries[0], &doc, &l, &by).unwrap();
    assert_eq!(page.attachments.len(), 1, "the video is still an attachment of the page");
    page.content
}

// spec: XWIKI-146
#[test]
fn xwiki_146_the_player_of_a_video_has_a_path_with_the_context_path_of_the_server_and_no_host_name() {
    let none = video_page(&cfg(""));
    assert!(none.contains("<source src=\"/bin/download/Docs/Folder/Note/WebHome/clip.mp4\" type=\"video/mp4\">"), "{none}");
    assert!(!none.contains("wiki.example.test") && !none.contains("http"), "no host name in the page: {none}");
    let mut c = cfg("");
    c.server = "https://wiki.example.test/ctx/xwiki".into();
    let nested = video_page(&c);
    assert!(nested.contains("<source src=\"/ctx/xwiki/bin/download/Docs/Folder/Note/WebHome/clip.mp4\""), "{nested}");
    assert!(nested.contains("<a href=\"/ctx/xwiki/bin/download/Docs/Folder/Note/WebHome/clip.mp4\">clip.mp4</a>"), "{nested}");
    // the main wiki is `xwiki` in any case; the address with a port and a trailing slash of the settings is no path
    c.server = "http://127.0.0.1:8080".into();
    c.wiki = "XWiki".into();
    assert!(video_page(&c).contains("<source src=\"/bin/download/"));
}

// spec: XWIKI-146
#[test]
fn xwiki_146_a_video_in_a_sub_wiki_is_the_link_to_the_attachment() {
    let mut c = cfg("");
    c.wiki = "team".into();
    assert_eq!(c.download_base(), None);
    assert_eq!(video_page(&c), "[[clip.mp4>>attach:clip.mp4]]");
}

// spec: EXT-203, XWIKI-161
#[test]
fn ext_203_thousands_of_refused_notes_over_several_homes_make_a_result_that_fits_with_the_full_counts_and_says_what_is_left_out() {
    let cfg = two_homes();
    let notes: Vec<String> = (0..1500).flat_map(|i| [format!("Team A/Note {i}.md"), format!("Team B/Docs/Note {i}.md")]).collect();
    let lay = layout(&cfg, &notes);
    let refused: Vec<Problem> = notes.iter().map(|n| Problem { note: n.clone(), reference: lay.refs[n].reference(), why: "the page was changed in the XWiki since the last push, so it is not overwritten".into() }).collect();
    let out = Outcome { refused, ..Outcome::default() };
    let r = result::of(&cfg, &lay, &out, None, false, &[], false);
    assert_eq!(r.lines.len(), 3000 + 2, "two headings, one for each home, and one line for each refused note");
    // the break: leave `self.fit_lines()` out of `cleaned` in the protocol crate: the lines stay 3002 and the answer is no longer cut
    let c = r.cleaned();
    assert_eq!(c.lines.len(), MAX_LINES);
    assert!(serde_json::to_vec(&c).unwrap().len() <= MAX_RESULT_BYTES);
    assert_eq!(c.lines[0].level, LineLevel::Error);
    assert_eq!(c.lines[0].text, "1003 more lines are not shown: 1001 errors, 2 others", "the refused notes are counted, none is cut without a word");
    assert!(c.lines[1..].iter().all(|l| l.level == LineLevel::Error), "the errors come before the headings of the homes");
    assert_eq!(c.counts.iter().find(|n| n.label == "refused").map(|n| n.n), Some(3000), "the counts are the whole run's");
    assert_eq!(c.outcome, shale_source_protocol::SinkOutcome::Partly);
}

// spec: EXT-203
#[test]
fn ext_203_a_run_that_stops_on_the_way_says_what_it_did_before_in_its_summary_and_one_that_sent_nothing_has_the_message_alone() {
    use crate::client::{Error, Kind};
    let cfg = cfg("");
    let lay = layout(&cfg, &[]);
    let stop = Error { kind: Kind::Server, message: "the server could not be reached".into() };
    let said = |out: &Outcome, error: &Error, dry_run: bool| result::of(&cfg, &lay, out, Some(error), dry_run, &[], false);
    let sent = Outcome { created: (0..400).map(|i| format!("Docs.N{i}")).collect(), changed: (0..3).map(|i| format!("Docs.C{i}")).collect(), ..Outcome::default() };
    // the break: leave `stopped_words` out of the two error arms of `of`: the summary is the message alone, as if nothing had gone
    let r = said(&sent, &stop, false);
    assert_eq!((r.outcome, r.summary.as_str()), (shale_source_protocol::SinkOutcome::Failed, "the server could not be reached. Before it stopped: 400 created, 3 changed. The next push leaves them alone."));
    let login = Error { kind: Kind::Login, message: "the XWiki did not sign the user in.".into() };
    let r = said(&Outcome { changed: vec!["Docs.C".into()], ..Outcome::default() }, &login, false);
    assert_eq!((r.outcome, r.summary.as_str()), (shale_source_protocol::SinkOutcome::Auth, "the XWiki did not sign the user in. Before it stopped: 1 changed. The next push leaves them alone."));
    // nothing sent, or a dry run: the message alone
    // the break: drop the `parts.is_empty()` test: the summary then ends with "Before it stopped: ."
    assert_eq!(said(&Outcome::default(), &stop, false).summary, "the server could not be reached");
    assert_eq!(said(&sent, &stop, true).summary, "the server could not be reached");
    // the state could not be saved: the next push does not leave them alone, so the sentence is left out
    let lost = Error { kind: Kind::Server, message: "the server went away; and what was already pushed could not be recorded: disk full".into() };
    assert_eq!(said(&sent, &lost, false).summary, "the server went away; and what was already pushed could not be recorded: disk full. Before it stopped: 400 created, 3 changed.");
    // the break: look for the words in the cut message (`said`) and not in the whole one: they are behind the cut here, and the sentence is wrongly there
    let lost_late = Error { kind: Kind::Server, message: format!("{}; and what was already pushed could not be recorded: disk full", "x".repeat(450)) };
    assert!(!said(&sent, &lost_late, false).summary.contains("leaves them alone"));
    let warned = Outcome { warnings: vec!["the state of the pages could not be recorded: disk full".into()], ..Outcome::default() };
    assert!(!said(&Outcome { created: sent.created.clone(), ..warned }, &stop, false).summary.contains("leaves them alone"));
    // a long message is cut and the whole stays under the 500 characters of a summary
    let long = Error { kind: Kind::Server, message: "x".repeat(900) };
    let summary = said(&sent, &long, false).summary;
    assert!(summary.chars().count() < 500 && summary.ends_with("The next push leaves them alone."), "{}", summary.chars().count());
}
