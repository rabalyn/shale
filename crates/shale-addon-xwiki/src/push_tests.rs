//! EXT-141 (the tests of the add-on moved with its code), XWIKI-003 to XWIKI-006, XWIKI-041, XWIKI-063 to XWIKI-067, XWIKI-071, XWIKI-097 to XWIKI-099, EXT-133, EXT-137, EXT-138, EXT-142: the push of a plan against the
//! pretend XWiki, through `sink::push` as the host calls it. Everything is counted from the host's record (requests, copies, notifications), never timed.

use crate::client::Revision;
use crate::fake_host::{hex, FakeHost, RUN, SERVER};
use crate::push::{explained_by_us, State};
use crate::sink::{check, push};
use crate::status::{State as Mark, Status};
use serde_json::json;
use shale_source_protocol::doc::{Block as B, Doc, Inline as I};
use shale_source_protocol::{LineLevel, SinkCheck, SinkMode, SinkOutcome, SinkOutside, SinkPush, SinkResult};
use std::path::PathBuf;
use test_dir::TestDir;

pub(crate) struct World {
    _dir: TestDir,
    pub(crate) host: FakeHost,
    pub(crate) input: PathBuf,
    pub(crate) output: PathBuf,
    pub(crate) settings: serde_json::Value,
    /// the name of the vault's folder the host tells (EXT-134)
    pub(crate) vault_name: String,
    /// the files the host says it holds back, per note (EXT-200, XWIKI-191)
    pub(crate) held: Vec<shale_source_protocol::SinkHeld>,
}

pub(crate) fn world(tag: &str) -> World {
    let dir = TestDir::new(tag);
    let (input, output) = (dir.join("in"), dir.join("out"));
    std::fs::create_dir_all(&input).unwrap();
    std::fs::create_dir_all(&output).unwrap();
    let mut host = FakeHost::new(input.clone());
    host.output = Some(output.clone());
    World { _dir: dir, host, input, output, vault_name: "Office".into(), held: Vec::new(), settings: json!({"url": SERVER, "wiki": "", "space": "Docs", "login": "basic", "user": "shale", "password": {"stored": true}}) }
}

pub(crate) fn text_doc(title: &str, text: &str) -> Doc {
    Doc { title: Some(title.into()), blocks: vec![B::Paragraph { content: vec![I::Text { text: text.into() }] }], ..Doc::default() }
}

impl World {
    /// The params of a `sink/push` as the host sends them: the state of the last run is given back by its path.
    pub(crate) fn params(&self, dry_run: bool, mode: SinkMode) -> SinkPush {
        let state = self.output.join("state.json");
        SinkPush {
            run: RUN.into(),
            sink: "push".into(),
            vault_name: self.vault_name.clone(),
            dry_run,
            mode,
            settings: self.settings.clone(),
            input: self.input.to_string_lossy().into_owned(),
            state: if state.is_file() { state.to_string_lossy().into_owned() } else { String::new() },
            output: self.output.to_string_lossy().into_owned(),
            total: self.host.entries.len() as u64,
            only: None,
            outside: Vec::new(),
            outside_truncated: false,
            overwrite: Vec::new(),
            held_back: self.held.clone(),
            left_out: Vec::new(),
            left_out_truncated: false,
        }
    }

    pub(crate) fn go(&mut self) -> SinkResult {
        let p = self.params(false, SinkMode::Push);
        push(&mut self.host, &p)
    }

    pub(crate) fn dry(&mut self) -> SinkResult {
        let p = self.params(true, SinkMode::Push);
        push(&mut self.host, &p)
    }

    /// The state the run left for the host to keep.
    pub(crate) fn state(&self) -> State {
        serde_json::from_slice(&std::fs::read(self.output.join("state.json")).unwrap()).unwrap()
    }

    pub(crate) fn status(&self) -> Status {
        serde_json::from_slice(&std::fs::read(self.output.join("status.json")).unwrap()).unwrap()
    }

    /// How many writes were sent: a `PUT` of a page or file, and the browser's `POST` of an upload or of the save form (XWIKI-172).
    pub(crate) fn put_count(&self) -> usize {
        self.host.requests.iter().filter(|r| matches!(r.method.as_str(), "PUT" | "POST")).count()
    }
}

pub(crate) fn count(r: &SinkResult, label: &str) -> u64 {
    r.counts.iter().find(|c| c.label == label).map_or(0, |c| c.n)
}

pub(crate) fn lines(r: &SinkResult, level: LineLevel) -> Vec<String> {
    r.lines.iter().filter(|l| l.level == level).map(|l| l.text.clone()).collect()
}

// spec: XWIKI-003, XWIKI-006, XWIKI-020, EXT-137
#[test]
fn xwiki_003_a_new_page_is_made_a_changed_one_is_updated_and_an_unchanged_one_is_not_sent_again() {
    let mut w = world("xwiki-push-basic");
    w.host.note("Guide.md", &text_doc("Guide", "First"));
    let first = w.go();
    assert_eq!((first.outcome.clone(), count(&first, "created"), count(&first, "changed"), count(&first, "unchanged")), (SinkOutcome::Done, 1, 0, 0), "{first:?}");
    assert!(first.summary.starts_with("XWiki 18.4.8 at https://wiki.example.test, space Docs: 1 created, 0 changed, 0 unchanged"), "{}", first.summary);
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].content, "First");
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].title, "Guide");
    let stored = w.state();
    assert_eq!((stored.server.as_str(), stored.wiki.as_str(), stored.pages["Docs.Guide.WebHome"].version.as_str(), stored.pages["Docs.Guide.WebHome"].note.as_str()), (SERVER, "xwiki", "1.1", "Guide.md"));
    // nothing changed: asked, not sent (XWIKI-006)
    let puts = w.put_count();
    let again = w.go();
    assert_eq!((count(&again, "created"), count(&again, "changed"), count(&again, "unchanged")), (0, 0, 1), "{again:?}");
    assert_eq!(w.put_count(), puts);
    // changed note: a minor revision
    w.host.entries.clear();
    w.host.note("Guide.md", &text_doc("Guide", "Second"));
    let changed = w.go();
    assert_eq!((count(&changed, "created"), count(&changed, "changed")), (0, 1), "{changed:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].content, "Second");
    assert!(w.host.requests.last().is_some_and(|r| r.url.contains("minorRevision=true")) || w.host.requests.iter().any(|r| r.url.contains("minorRevision=true")));
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, "1.2");
}

// spec: XWIKI-003, XWIKI-005
#[test]
fn xwiki_003_a_page_changed_in_the_xwiki_is_refused_and_reported_and_the_others_go_on() {
    let mut w = world("xwiki-push-refuse");
    w.host.note("A.md", &text_doc("A", "a"));
    w.host.note("B.md", &text_doc("B", "b"));
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    // a colleague edits A in the XWiki; the note changes too
    w.host.xwiki.pages.get_mut("Docs.A").unwrap().minor += 1;
    w.host.xwiki.pages.get_mut("Docs.A").unwrap().author = "xwiki:XWiki.ada".into();
    w.host.entries.clear();
    w.host.note("A.md", &text_doc("A", "a changed"));
    w.host.note("B.md", &text_doc("B", "b changed"));
    let r = w.go();
    assert_eq!(r.outcome, SinkOutcome::Partly, "{r:?}");
    assert_eq!((count(&r, "refused"), count(&r, "changed")), (1, 1));
    assert!(lines(&r, LineLevel::Error).iter().any(|l| l.contains("refused Docs.A.WebHome") && l.contains("changed in the XWiki") && l.contains("by ada")), "{:?}", r.lines);
    assert_eq!(r.lines.iter().find(|l| l.level == LineLevel::Error).and_then(|l| l.entry.clone()), Some("A.md".into()), "the line names the note");
    assert_eq!(w.host.xwiki.pages["Docs.A"].content, "a", "never overwritten");
    assert_eq!(w.host.xwiki.pages["Docs.B"].content, "b changed");
    // the status says edited remotely for A (the stored hash stays what it was)
    let s = w.status();
    let a = s.entries.iter().find(|e| e.entry == "A.md").unwrap();
    assert_eq!(a.state, Mark::Refused);
    assert!(a.text.contains("changed in the XWiki") && a.sent.is_some(), "{a:?}");
}

// spec: XWIKI-003
#[test]
fn xwiki_003_a_page_that_is_there_and_not_made_here_and_one_deleted_in_the_xwiki_are_refused() {
    let mut w = world("xwiki-push-unknown");
    w.host.xwiki.put_page("Docs.Theirs", "T", "theirs", (3, 4), "xwiki:XWiki.bob");
    w.host.note("Theirs.md", &text_doc("Theirs", "mine"));
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "refused")), (SinkOutcome::Partly, 1), "{r:?}");
    assert!(lines(&r, LineLevel::Error)[0].contains("Shale did not make it (version 3.4, by bob"), "{:?}", r.lines);
    assert_eq!(w.host.xwiki.pages["Docs.Theirs"].content, "theirs");
    // pushed, then deleted in the XWiki: refused too, and never made again
    let mut w = world("xwiki-push-deleted");
    w.host.note("Mine.md", &text_doc("Mine", "x"));
    w.go();
    w.host.xwiki.pages.clear();
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1);
    assert!(lines(&r, LineLevel::Error)[0].contains("deleted in the XWiki"), "{:?}", r.lines);
    assert!(w.host.xwiki.pages.is_empty());
}

// spec: XWIKI-004, EXT-142
#[test]
fn xwiki_004_the_page_of_a_note_that_is_gone_is_only_reported_and_no_page_is_ever_deleted() {
    let mut w = world("xwiki-push-orphan");
    w.host.note("Keep.md", &text_doc("Keep", "k"));
    w.host.note("Gone.md", &text_doc("Gone", "g"));
    w.host.note("Old/Gone too.md", &text_doc("Gone too", "g2"));
    w.go();
    w.host.entries.clear();
    w.host.note("Keep.md", &text_doc("Keep", "k"));
    let r = w.go();
    assert_eq!(r.outcome, SinkOutcome::Done);
    assert_eq!(count(&r, "stay in the XWiki"), 2);
    let said = r.lines.iter().filter(|l| l.text.starts_with("stays in the XWiki, its note is gone")).map(|l| l.text.clone()).collect::<Vec<_>>();
    assert!(said.iter().any(|t| t.contains("Docs.Gone.WebHome (was Gone.md)")) && said.iter().any(|t| t.contains("(was Old/Gone too.md)")), "{said:?}");
    assert!(w.host.xwiki.pages.contains_key("Docs.Gone") && w.host.xwiki.pages.contains_key("Docs.Old.Gone too"), "they stay");
    // the status names them as orphans with their former vault path
    let s = w.status();
    assert!(s.entries.iter().any(|e| e.entry == "Gone.md" && e.state == Mark::Orphan && e.text.contains("Docs.Gone.WebHome")), "{:?}", s.entries);
    // and the state still lists them, so the next run says it again
    assert_eq!(w.state().pages.len(), 3);
    // no request of any run deleted a page: a `DELETE` goes only to the address of an attachment
    assert!(w.host.requests.iter().all(|r| r.method != "DELETE" || r.url.contains("/attachments/")), "{:?}", w.host.seen());
}

// spec: XWIKI-004, EXT-204
#[test]
fn xwiki_004_the_page_of_a_note_the_host_leaves_out_is_not_called_gone_has_no_orphan_entry_and_is_never_deleted() {
    let mut w = world("xwiki-push-left-out");
    for (key, text) in [("Keep.md", "k"), ("Open.md", "o"), ("Gone.md", "g")] {
        w.host.note(key, &text_doc(key, text));
    }
    w.go();
    // Open.md gets a comment that is never closed: the host leaves it out of the plan and says so; Gone.md is really gone
    w.host.entries.clear();
    w.host.note("Keep.md", &text_doc("Keep.md", "k"));
    let mut p = w.params(false, SinkMode::Push);
    p.left_out = vec!["Open.md".to_string()];
    let r = push(&mut w.host, &p);
    // the break: take the `left.contains` test out of `push::run` and the line "its note is gone" comes back for Open.md, counted as an orphan
    let (stay, kept) = (count(&r, "stay in the XWiki"), count(&r, "not sent, stay as they were"));
    assert_eq!((stay, kept), (1, 1), "{:?}", r.lines);
    let gone: Vec<&str> = r.lines.iter().map(|l| l.text.as_str()).filter(|t| t.contains("its note is gone")).collect();
    assert!(gone.len() == 1 && gone[0].contains("Gone.md") && !gone[0].contains("Open"), "{gone:?}");
    let not_sent: Vec<&shale_source_protocol::SinkLine> = r.lines.iter().filter(|l| l.text.contains("is not sent in this run")).collect();
    assert_eq!(not_sent.len(), 1, "{:?}", r.lines);
    assert_eq!((not_sent[0].text.as_str(), not_sent[0].level.clone(), not_sent[0].entry.as_deref()), ("Docs.Open.WebHome: stays in the XWiki as it was; its note Open.md is not sent in this run", LineLevel::Warn, Some("Open.md")));
    let s = w.status();
    assert!(s.entries.iter().all(|e| e.entry != "Open.md"), "no mark of an orphan: {:?}", s.entries);
    assert!(s.entries.iter().any(|e| e.entry == "Gone.md" && e.state == Mark::Orphan));
    assert_eq!(w.state().pages.len(), 3, "the state still holds the page, so the next push knows it");
    assert!(w.host.xwiki.pages.contains_key("Docs.Open") && w.host.requests.iter().all(|r| r.method != "DELETE" || r.url.contains("/attachments/")), "nothing is deleted");
    // the host's list was cut: an orphan that is not in it may be gone or may be left out, and nothing is claimed
    let mut cut = w.params(false, SinkMode::Push);
    cut.left_out_truncated = true;
    let r = push(&mut w.host, &cut);
    let told: Vec<&str> = r.lines.iter().map(|l| l.text.as_str()).filter(|t| t.starts_with("stays in the XWiki,")).collect();
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told.iter().all(|t| t.starts_with("stays in the XWiki, its note is gone or was not sent: ")), "{told:?}");
}

// spec: EXT-142
#[test]
fn ext_142_a_page_outside_the_space_is_never_requested_and_a_link_to_an_unchosen_note_is_its_text() {
    let mut w = world("xwiki-push-space");
    w.settings["home"] = json!("Wiki");
    let doc = Doc {
        blocks: vec![B::Paragraph {
            content: vec![
                I::Link { key: Some("Wiki/Other.md".into()), url: None, colour: None, anchor: None, content: vec![I::Text { text: "in".into() }] },
                I::Text { text: " and ".into() },
                I::Link { key: Some("Secret/Private.md".into()), url: None, colour: None, anchor: None, content: vec![I::Text { text: "unchosen".into() }] },
                I::Text { text: " and ".into() },
                I::Link { key: Some("Outside.md".into()), url: None, colour: None, anchor: None, content: vec![I::Text { text: "outside".into() }] },
            ],
        }],
        ..Doc::default()
    };
    w.host.note("Wiki/Page.md", &doc);
    w.host.note("Wiki/Other.md", &text_doc("Other", "o"));
    // a chosen note that is not in the home folder is not pushed, and a key that is no note of the plan (the host never offers one) is plain text
    w.host.note("Outside.md", &text_doc("Outside", "x"));
    let r = w.go();
    assert_eq!(r.outcome, SinkOutcome::Done, "{r:?}");
    let page = &w.host.xwiki.pages["Docs.Page"].content;
    assert_eq!(page, "[[in>>doc:Docs.Other.WebHome]] and unchosen and outside");
    // every request goes below the one space of the settings, except the version of the server
    for r in &w.host.requests {
        let path = r.url.strip_prefix(SERVER).unwrap();
        assert!(path == "/rest/" || path == "/rest/wikis" || path.starts_with("/rest/wikis/xwiki/spaces/Docs/spaces/"), "{path}");
    }
    assert!(!w.host.seen().iter().any(|s| s.contains("Outside")), "{:?}", w.host.seen());
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("outside the XWiki home folder") && l.contains("Outside.md")), "{:?}", r.lines);
    // only pages derived from entries of the plan were asked for
    let asked: Vec<String> = w.host.seen().into_iter().filter(|s| s.starts_with("GET /rest/wikis/xwiki/spaces")).collect();
    assert_eq!(asked.len(), 2, "{asked:?}");
}

// spec: XWIKI-041, EXT-133
#[test]
fn xwiki_041_a_dry_run_asks_the_server_and_changes_nothing_here_or_there() {
    let mut w = world("xwiki-push-dry");
    w.host.note("A.md", &text_doc("A", "a"));
    w.host.file("pic.png", b"PNG");
    let r = w.dry();
    assert_eq!((r.outcome.clone(), count(&r, "created")), (SinkOutcome::Done, 1), "{r:?}");
    assert!(r.summary.contains("1 would be created"), "{}", r.summary);
    assert_eq!(w.host.seen(), ["GET /rest/", "GET /rest/wikis", "GET /rest/wikis/xwiki/spaces/Docs/spaces/A/pages/WebHome?attachments=true"]);
    assert!(w.host.xwiki.pages.is_empty());
    assert!(!w.output.join("state.json").exists(), "a dry run keeps no state");
    assert!(w.output.join("status.json").exists(), "but it says what it saw, for the file list (XWIKI-098)");
    // after a real push a dry run keeps the state of the push and lists a change
    w.go();
    let state = std::fs::read(w.output.join("state.json")).unwrap();
    w.host.entries.clear();
    w.host.note("A.md", &text_doc("A", "a2"));
    let r = w.dry();
    assert_eq!(count(&r, "changed"), 1);
    assert_eq!(std::fs::read(w.output.join("state.json")).unwrap(), state);
    assert_eq!(w.host.xwiki.pages["Docs.A"].content, "a");
}

// spec: XWIKI-003, XWIKI-011, EXT-138
#[test]
fn xwiki_003_the_state_is_about_one_server_and_a_wiki_and_holds_no_secret() {
    let mut w = world("xwiki-push-state");
    w.host.note("A.md", &text_doc("A", "a"));
    w.go();
    let text = std::fs::read_to_string(w.output.join("state.json")).unwrap();
    for secret in ["password", "cookie", "token", "stored"] {
        assert!(!text.to_lowercase().contains(secret), "{secret} in {text}");
    }
    // another wiki: nothing stored is about it, so the page that is there is not ours
    w.settings["wiki"] = json!("other");
    w.host.xwiki.wikis.push("other".into());
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "failed"), count(&r, "created")), (SinkOutcome::Partly, 1, 0), "the pretend server serves the main wiki only, so the page cannot be made there: {r:?}");
    // the same wiki under another server name starts a state of its own
    let mut w = world("xwiki-push-state-reset");
    w.host.note("A.md", &text_doc("A", "a"));
    w.go();
    let mut old = w.state();
    old.server = "https://old.example.test".into();
    std::fs::write(w.output.join("state.json"), serde_json::to_vec(&old).unwrap()).unwrap();
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "the page is there and no state of this server says it is ours: {r:?}");
}

// spec: XWIKI-097, XWIKI-098, EXT-138
#[test]
fn xwiki_097_a_push_writes_the_status_with_the_hash_of_every_plan_entry_as_it_was_sent() {
    let mut w = world("xwiki-push-status");
    w.host.note("A.md", &text_doc("A", "a"));
    w.host.note("B.md", &text_doc("B", "b"));
    w.go();
    let hashes: Vec<(String, String)> = w.host.entries.iter().map(|e| (e.key.clone(), e.sha256.clone())).collect();
    let s = w.status();
    assert!(s.at > 0);
    for (key, hash) in hashes {
        let e = s.entries.iter().find(|e| e.entry == key).unwrap();
        assert_eq!((e.state, e.sent.as_deref()), (Mark::InSync, Some(hash.as_str())), "the hash the host computes of its entry, not the add-on's own");
    }
    // a note that failed has the reason, cut to 80 characters and plain
    w.host.entries.clear();
    w.host.note("A.md", &text_doc("A", "a"));
    w.host.note("C.md", &text_doc("C", &"x".repeat(MAX_TEXT_FOR_TEST)));
    w.host.xwiki.pages.get_mut("Docs.A").unwrap().minor += 1;
    let r = w.go();
    assert_eq!(count(&r, "failed"), 1, "{r:?}");
    let s = w.status();
    let c = s.entries.iter().find(|e| e.entry == "C.md").unwrap();
    assert_eq!(c.state, Mark::Failed);
    assert!(c.text.chars().count() <= 80 && c.text.contains("larger than 1 MB"), "{c:?}");
    // a note that was never sent and has no problem has no entry (N): a dry run sends nothing
    w.host.note("D.md", &text_doc("D", "d"));
    w.dry();
    assert!(w.status().entries.iter().all(|e| e.entry != "D.md"));
}

const MAX_TEXT_FOR_TEST: usize = (1 << 20) + 10;

// spec: XWIKI-097, XWIKI-099
#[test]
fn xwiki_099_at_most_2000_orphans_are_written_and_a_key_that_is_no_vault_path_never_is() {
    let mut w = world("xwiki-push-orphans");
    w.host.note("Only.md", &text_doc("Only", "o"));
    let mut state = State { version: 1, server: SERVER.into(), wiki: "xwiki".into(), ..State::default() };
    for n in 0..2100 {
        state.pages.insert(format!("Docs.G{n:04}"), crate::push::Stored { note: format!("Gone/G{n:04}.md"), ..Default::default() });
    }
    state.pages.insert("Docs.Bad".into(), crate::push::Stored { note: "../escape.md".into(), ..Default::default() });
    state.pages.insert("Docs.NoNote".into(), crate::push::Stored::default());
    std::fs::write(w.output.join("state.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    w.go();
    let s = w.status();
    let orphans: Vec<_> = s.entries.iter().filter(|e| e.state == Mark::Orphan).collect();
    assert_eq!(orphans.len(), 2000);
    assert!(s.entries.iter().all(|e| !e.entry.contains("..") && !e.entry.is_empty()), "{}", s.entries.len());
}

// spec: XWIKI-097
#[test]
fn xwiki_097_a_cancelled_push_stops_at_the_next_page_and_writes_the_status_and_the_state_of_what_it_did() {
    let mut w = world("xwiki-push-cancel");
    for k in ["A.md", "B.md", "C.md"] {
        w.host.note(k, &text_doc(k, k));
    }
    w.host.cancel_after = Some(("progress".into(), 1));
    let r = w.go();
    assert_eq!(r.outcome, SinkOutcome::Partly);
    assert!(r.summary.contains("Cancelled"), "{}", r.summary);
    assert_eq!(w.host.xwiki.pages.len(), 1, "one page was done when the first progress notification had come");
    assert_eq!(w.state().pages.len(), 1);
    assert_eq!(w.status().entries.len(), 1);
    assert!(w.host.progress.iter().all(|p| p.key == "xwiki/push-push" && p.cancellable));
}

/// A server that has none of the browser's calls (`/bin/get/…`, `/bin/save/…`), as a server behind a proxy that blocks them: every page goes the old way, a `PUT` of
/// the text and one `PUT` for each file (XWIKI-172: the fallback).
pub(crate) fn old_way(w: &mut World) {
    w.host.xwiki.browser_calls = false;
}

/// The note `Guide.md` that shows a picture, a PDF it links to and a mermaid diagram: three files of the plan (`tail` is more text at the end of its first paragraph).
pub(crate) fn guide(w: &mut World, tail: &str) {
    let mut content = vec![
        I::Embed { key: "img/pic.png".into(), url: None, alt: "a sea".into(), title: String::new(), width: None },
        I::Link { key: Some("docs/Manual.pdf".into()), url: None, colour: None, anchor: None, content: vec![I::Text { text: "Manual".into() }] },
    ];
    if !tail.is_empty() {
        content.push(I::Text { text: tail.into() });
    }
    let doc = Doc {
        blocks: vec![B::Paragraph { content }, B::Render { block: 1, alt: "Diagram 1".into() }],
        files: vec![shale_source_protocol::doc::FileRef { key: "img/pic.png".into(), name: "pic.png".into() }, shale_source_protocol::doc::FileRef { key: "docs/Manual.pdf".into(), name: "Manual.pdf".into() }],
        ..Doc::default()
    };
    w.host.entries.clear();
    w.host.note("Guide.md", &doc);
    w.host.file("img/pic.png", b"PNG-BYTES");
    w.host.file("docs/Manual.pdf", b"PDF-BYTES");
    w.host.render("Guide.md", 1, "A-->B", b"RENDERED");
}

// spec: XWIKI-023, XWIKI-020, EXT-134
#[test]
fn xwiki_023_the_files_a_note_shows_are_its_attachments_sent_by_the_copy_and_again_only_when_they_changed() {
    let mut w = world("xwiki-push-files");
    // the old way: one `PUT` of each file from its copy (the one-version save has its own tests, XWIKI-172)
    old_way(&mut w);
    guide(&mut w, "");
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments sent")), (SinkOutcome::Done, 3), "{r:?}");
    let p = &w.host.xwiki.pages["Docs.Guide"];
    assert_eq!(p.content, "[[image:pic.png||alt=\"a sea\"]][[Manual>>attach:Manual.pdf]]\n\n[[image:mermaid-1.png||alt=\"Diagram 1\"]]");
    assert_eq!(p.attachments["pic.png"].bytes, b"PNG-BYTES");
    assert_eq!(p.attachments["Manual.pdf"].bytes, b"PDF-BYTES");
    assert_eq!(p.attachments["mermaid-1.png"].bytes, b"RENDERED");
    // each came by `from_input` of its copy: no request carries bytes in a body but the page's text
    assert!(w.host.requests.iter().filter(|r| r.url.contains("/attachments/")).all(|r| r.method != "PUT" || (r.body.is_none() && r.from_input.is_some())));
    // the state keeps the hash and the version of each
    let kept = w.state();
    let stored = &kept.pages["Docs.Guide.WebHome"];
    assert_eq!(stored.attachments["pic.png"], hex(b"PNG-BYTES"));
    assert_eq!(stored.attachments["mermaid-1.png"], hex(b"A-->B"), "the hash of a diagram is of its source (XWIKI-071)");
    assert_eq!(stored.attachment_versions.len(), 3);
    // the next push sends none again and opens only the note
    let before = w.host.opened.len();
    let again = w.go();
    assert_eq!((count(&again, "attachments sent"), count(&again, "unchanged")), (0, 1), "{again:?}");
    assert_eq!(w.host.opened.len() - before, 1);
    // the stored version of the page is the one the server has now: the uploads were not taken for an edit of somebody else (XWIKI-006)
    assert_eq!(stored.version, w.host.xwiki.pages["Docs.Guide"].version());
    // a changed file is sent again, and a diagram whose source changed too
    w.host.contents.insert(("img/pic.png".into(), None), b"NEW".to_vec());
    for e in &mut w.host.entries {
        if e.key == "img/pic.png" {
            e.sha256 = hex(b"NEW");
            e.size = 3;
        }
    }
    let third = w.go();
    assert_eq!(count(&third, "attachments sent"), 1, "{third:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].attachments["pic.png"].bytes, b"NEW");
}

pub(crate) fn with_picture(w: &mut World, files: &[&str]) {
    let blocks: Vec<B> = files.iter().map(|f| B::Figure { key: (*f).into(), url: None, alt: String::new(), title: String::new(), caption: vec![], width: None }).collect();
    let doc = Doc { blocks, files: files.iter().map(|f| shale_source_protocol::doc::FileRef { key: (*f).into(), name: (*f).into() }).collect(), ..Doc::default() };
    w.host.entries.clear();
    w.host.note("Note.md", &doc);
    for f in files {
        w.host.file(f, f.as_bytes());
    }
}

// spec: XWIKI-063, XWIKI-065, XWIKI-067
#[test]
fn xwiki_063_a_picture_the_note_no_longer_uses_is_deleted_after_the_text_and_a_colleagues_file_is_never_touched() {
    let mut w = world("xwiki-push-cleanup");
    with_picture(&mut w, &["a.png", "b.png"]);
    w.go();
    // a colleague attaches a file of his own
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.insert("theirs.pdf".into(), Default::default());
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().minor += 1;
    // that is an edit of the page: refused, and so nothing is deleted (XWIKI-064)
    with_picture(&mut w, &["a.png"]);
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1);
    assert!(w.host.xwiki.pages["Docs.Note"].attachments.contains_key("b.png"), "a refused page deletes nothing");
    // after the colleague's change was taken in (the stored version follows the server), the unused one goes and his file stays
    let mut state = w.state();
    state.pages.get_mut("Docs.Note.WebHome").unwrap().version = w.host.xwiki.pages["Docs.Note"].version();
    std::fs::write(w.output.join("state.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    let r = w.go();
    assert_eq!(count(&r, "attachments deleted"), 1, "{r:?}");
    let attachments: Vec<&String> = w.host.xwiki.pages["Docs.Note"].attachments.keys().collect();
    assert_eq!(attachments, ["a.png", "theirs.pdf"]);
    assert!(r.lines.iter().any(|l| l.level == LineLevel::Info && l.text.contains("deleted the attachment b.png of Docs.Note.WebHome")), "{:?}", r.lines);
    // the next push does not take the delete for an edit
    let again = w.go();
    assert_eq!((again.outcome.clone(), count(&again, "refused")), (SinkOutcome::Done, 0));
    assert!(!w.state().pages["Docs.Note.WebHome"].attachments.contains_key("b.png"));
}

// spec: XWIKI-064, XWIKI-066, XWIKI-067
#[test]
fn xwiki_066_an_attachment_another_page_shows_one_somebody_replaced_and_one_the_server_refuses_to_delete_are_kept_and_said() {
    let mut w = world("xwiki-push-kept");
    with_picture(&mut w, &["shown.png", "replaced.png", "refused.png", "gone.png"]);
    w.go();
    with_picture(&mut w, &["gone.png"]);
    // shown elsewhere
    w.host.xwiki.shown_elsewhere.insert("shown.png".into(), "Docs.Other".into());
    // replaced in the XWiki since it was sent: the page's own version moves with it, which is the case the state of an attachment tells apart
    {
        let page = w.host.xwiki.pages.get_mut("Docs.Note").unwrap();
        page.attachments.get_mut("replaced.png").unwrap().minor += 1;
    }
    w.host.xwiki.deny_delete = true;
    let mut state = w.state();
    state.pages.get_mut("Docs.Note.WebHome").unwrap().version = w.host.xwiki.pages["Docs.Note"].version();
    std::fs::write(w.output.join("state.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    let r = w.go();
    let said = lines(&r, LineLevel::Warn);
    assert!(said.iter().any(|l| l.contains("shown.png") && l.contains("another page shows it (Docs.Other.WebHome)")), "{said:?}");
    assert!(said.iter().any(|l| l.contains("replaced.png") && l.contains("replaced in the XWiki")), "{said:?}");
    assert!(said.iter().any(|l| l.contains("refused.png") && l.contains("may not delete")), "{said:?}");
    assert_eq!(r.outcome, SinkOutcome::Done, "a refused delete is a line of the report and the push goes on: {r:?}");
    assert_eq!(count(&r, "attachments deleted"), 0);
    // a search that fails keeps it too, and the state still has it so the next push asks again
    let mut w = world("xwiki-push-kept-search");
    with_picture(&mut w, &["a.png", "b.png"]);
    w.go();
    with_picture(&mut w, &["a.png"]);
    w.host.xwiki.search_fails = true;
    let r = w.go();
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("b.png") && l.contains("could not ask")), "{:?}", r.lines);
    assert!(w.state().pages["Docs.Note.WebHome"].attachments.contains_key("b.png"));
}

// spec: XWIKI-067
#[test]
fn xwiki_067_the_dry_run_lists_what_would_be_deleted_and_changes_nothing_here_or_there() {
    let mut w = world("xwiki-push-cleanup-dry");
    with_picture(&mut w, &["a.png", "b.png"]);
    w.go();
    with_picture(&mut w, &["a.png"]);
    let state = std::fs::read(w.output.join("state.json")).unwrap();
    let puts = w.put_count();
    let r = w.dry();
    assert!(r.lines.iter().any(|l| l.text.contains("would delete the attachment b.png")), "{:?}", r.lines);
    assert_eq!(w.put_count(), puts);
    assert!(w.host.requests.iter().all(|r| r.method != "DELETE"));
    assert!(w.host.xwiki.pages["Docs.Note"].attachments.contains_key("b.png"));
    assert_eq!(std::fs::read(w.output.join("state.json")).unwrap(), state);
}

// spec: XWIKI-050, XWIKI-012, EXT-137
#[test]
fn xwiki_050_a_login_the_server_does_not_take_is_the_outcome_auth_before_any_write() {
    let mut w = world("xwiki-push-auth");
    w.host.note("A.md", &text_doc("A", "a"));
    w.host.xwiki.user = None;
    let r = w.go();
    assert_eq!(r.outcome, SinkOutcome::Auth);
    assert!(r.summary.contains("did not sign the user in"), "{}", r.summary);
    assert_eq!(w.host.seen(), ["GET /rest/"]);
    // a cookie login whose session is over
    let mut w = world("xwiki-push-auth-cookie");
    w.settings["login"] = json!("cookie");
    w.host.note("A.md", &text_doc("A", "a"));
    w.host.xwiki.user = None;
    let r = w.go();
    assert_eq!((r.outcome, r.summary.as_str()), (SinkOutcome::Auth, crate::client::EXPIRED));
    assert!(w.host.xwiki.pages.is_empty());
    // a server that cannot be used is a failure, and no state is kept
    let mut w = world("xwiki-push-down");
    w.host.note("A.md", &text_doc("A", "a"));
    w.host.xwiki.busy.push_back((500, None));
    assert_eq!(w.go().outcome, SinkOutcome::Failed);
    assert!(!w.output.join("state.json").exists());
}

// spec: XWIKI-040, XWIKI-002, XWIKI-054
#[test]
fn xwiki_040_settings_that_cannot_be_used_are_a_failure_that_says_what_to_set() {
    let mut w = world("xwiki-push-settings");
    w.host.note("A.md", &text_doc("A", "a"));
    for (key, value, words) in [("url", json!(""), "no address"), ("space", json!("A.B"), "part 1 of the target"), ("login", json!("token"), "neither"), ("home", json!("../x"), "home folder"), ("wiki", json!("a b"), "wiki")] {
        let mut v = world("xwiki-push-settings-x");
        v.host.note("A.md", &text_doc("A", "a"));
        v.settings[key] = value;
        let r = v.go();
        assert_eq!(r.outcome, SinkOutcome::Failed, "{key}");
        assert!(r.summary.contains(words), "{key}: {}", r.summary);
        assert!(v.host.requests.is_empty());
    }
    // no target typed: the name of the vault's folder, as before the move (XWIKI-002); a name that is no page name is said
    let mut v = world("xwiki-push-settings-default");
    v.host.note("A.md", &text_doc("A", "a"));
    v.settings["space"] = json!("");
    assert_eq!(v.go().outcome, SinkOutcome::Done);
    assert!(v.host.xwiki.pages.contains_key("Office.A"), "{:?}", v.host.xwiki.pages.keys().collect::<Vec<_>>());
    let mut v = world("xwiki-push-settings-nodefault");
    v.host.note("A.md", &text_doc("A", "a"));
    v.settings["space"] = json!("");
    v.vault_name = "Team.Wiki".into();
    let r = v.go();
    assert_eq!(r.outcome, SinkOutcome::Failed);
    assert!(r.summary.contains("vault's name") && v.host.requests.is_empty(), "{}", r.summary);
    // a pasted page address sets the server, the wiki and the target when the settings name none
    w.settings["url"] = json!("https://wiki.example.test/bin/view/Main/Team/");
    w.settings["space"] = json!("");
    let r = w.go();
    assert_eq!(r.outcome, SinkOutcome::Done, "{r:?}");
    assert!(w.host.xwiki.pages.contains_key("Main.Team.A"), "{:?}", w.host.xwiki.pages.keys().collect::<Vec<_>>());
}

// spec: XWIKI-012, XWIKI-058, EXT-140
#[test]
fn xwiki_058_the_check_says_the_version_the_user_and_whether_the_target_exists_and_may_be_edited() {
    let mut w = world("xwiki-check");
    let c = SinkCheck { sink: "push".into(), vault_name: "Office".into(), settings: w.settings.clone() };
    let said = check(&mut w.host, &c);
    assert!(said.ok && said.text == "XWiki 18.4.8 answers at https://wiki.example.test, signed in as XWiki.shale. The target Docs does not exist yet: its pages are made on the way", "{said:?}");
    w.host.xwiki.put_page("Docs", "T", "x", (1, 1), "a");
    let said = check(&mut w.host, &c);
    assert!(said.ok && said.text.ends_with("The target Docs exists and you may edit it"), "{said:?}");
    // no login, no address
    w.host.xwiki.user = None;
    let said = check(&mut w.host, &c);
    assert!(!said.ok && said.text.contains("did not sign the user in"), "{said:?}");
    let none = SinkCheck { sink: "push".into(), vault_name: String::new(), settings: json!({}) };
    assert!(!check(&mut w.host, &none).ok);
    assert!(w.host.requests.iter().all(|r| r.method == "GET"), "a check writes nothing");
}

// spec: XWIKI-041, EXT-133
#[test]
fn xwiki_041_the_mode_files_writes_the_pages_and_their_attachments_into_the_output_folder_and_reads_no_network() {
    let mut w = world("xwiki-push-files-mode");
    let doc = Doc {
        blocks: vec![B::Figure { key: "pic.png".into(), url: None, alt: String::new(), title: String::new(), caption: vec![], width: None }, B::Render { block: 1, alt: "Diagram 1".into() }],
        files: vec![shale_source_protocol::doc::FileRef { key: "pic.png".into(), name: "pic.png".into() }],
        ..Doc::default()
    };
    w.host.note("Sub/Page.md", &doc);
    w.host.file("pic.png", b"PNG");
    w.host.render("Sub/Page.md", 1, "A-->B", b"RENDERED");
    let p = w.params(false, SinkMode::Files);
    let r = push(&mut w.host, &p);
    assert_eq!(r.outcome, SinkOutcome::Done, "{r:?}");
    assert!(r.summary.contains("1 page(s), 2 attachment(s) written."), "{}", r.summary);
    assert!(w.host.requests.is_empty(), "no network");
    let dir = w.output.join("Docs").join("Sub").join("Page");
    let page = std::fs::read_to_string(dir.join("WebHome.xwiki")).unwrap();
    assert_eq!(page, "Page\n\n[[image:pic.png]]\n\n[[image:mermaid-1.png||alt=\"Diagram 1\"]]\n");
    assert_eq!(std::fs::read(dir.join("pic.png")).unwrap(), b"PNG");
    assert_eq!(std::fs::read(dir.join("mermaid-1.png")).unwrap(), b"RENDERED");
    assert!(!w.output.join("state.json").exists() && !w.output.join("status.json").exists(), "an export keeps no state");
    // never into a file that is there
    let again = push(&mut w.host, &p);
    assert_eq!(again.outcome, SinkOutcome::Partly, "{again:?}");
    // a dry run lists and writes nothing
    let mut d = world("xwiki-push-files-dry");
    d.host.note("A.md", &text_doc("A", "a"));
    let p = d.params(true, SinkMode::Files);
    let r = push(&mut d.host, &p);
    assert!(r.summary.contains("would be written") && r.lines.iter().any(|l| l.text == "would write Docs.A.WebHome"), "{r:?}");
    assert_eq!(std::fs::read_dir(&d.output).unwrap().count(), 0);
}

// spec: EXT-203, EXT-133
#[test]
fn ext_203_the_answer_of_sink_push_is_cleaned_before_the_helper_gives_it_so_a_long_export_list_fits() {
    let mut w = world("xwiki-push-fits");
    for i in 0..2100 {
        w.host.note(&format!("N{i}.md"), &text_doc("T", "t"));
    }
    let p = w.params(true, SinkMode::Files);
    // the break: give `sink::push` the result of `export::run` and `result::of` without `.cleaned()`: the list then has 2100 lines
    let r = push(&mut w.host, &p);
    assert_eq!(r.lines.len(), shale_source_protocol::MAX_LINES);
    assert_eq!(r.lines[0].text, "101 more lines are not shown: 101 others");
    assert!(r.summary.starts_with("2100 page(s)"), "{}", r.summary);
    assert_eq!(count(&r, "pages"), 2100);
}

// spec: XWIKI-049, EXT-135
#[test]
fn xwiki_049_with_a_cookie_login_the_writes_carry_the_form_token_and_the_helper_never_sets_a_login_header_itself() {
    let mut w = world("xwiki-push-cookie");
    w.settings["login"] = json!("cookie");
    w.host.note("A.md", &text_doc("A", "a"));
    let r = w.go();
    assert_eq!(r.outcome, SinkOutcome::Done, "{r:?}");
    assert!(w.host.requests.iter().filter(|r| r.method == "PUT").all(|r| r.headers.iter().any(|h| h.name == "XWiki-Form-Token")));
    assert!(w.host.requests.iter().all(|r| r.headers.iter().all(|h| !["authorization", "cookie"].contains(&h.name.to_ascii_lowercase().as_str()))));
}

// spec: EXT-134
#[test]
fn ext_134_a_note_whose_copy_cannot_be_read_is_a_failed_page_and_the_others_go_on() {
    let mut w = world("xwiki-push-bad-copy");
    w.host.note("Good.md", &text_doc("Good", "g"));
    w.host.note("Bad.md", &text_doc("Bad", "b"));
    w.host.contents.insert(("Bad.md".into(), None), b"{ not json".to_vec());
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "failed"), count(&r, "created")), (SinkOutcome::Partly, 1, 1));
    assert!(lines(&r, LineLevel::Error)[0].contains("could not be read"), "{:?}", r.lines);
    // a plan that cannot be read is a failure with its reason
    let mut w = world("xwiki-push-no-plan");
    w.host.refuse.insert("sink/entries".into(), shale_source_protocol::framing::RpcError::new(shale_source_protocol::framing::INVALID_PARAMS, "run: is not the run of this push"));
    let r = w.go();
    assert_eq!(r.outcome, SinkOutcome::Failed);
    assert!(r.summary.contains("the plan could not be read"), "{}", r.summary);
}

// spec: XWIKI-003, EXT-138
#[test]
fn xwiki_003_the_state_is_written_every_50_pages_and_at_the_end_also_after_a_cancel() {
    use crate::client::Client;
    use crate::config::Config;
    use crate::plan::{layout, Entries};
    use crate::push::{self, Run, SAVE_EVERY};
    assert_eq!(SAVE_EVERY, 50);
    let drive = |w: &mut World| {
        let p = w.params(false, SinkMode::Push);
        let cfg = Config::from_settings(&p.settings, &p.vault_name).unwrap();
        let entries = crate::sink::read_plan(&mut w.host, &p.run).unwrap();
        let by = Entries::of(&entries);
        let lay = layout(&cfg, &Entries::note_keys(&entries));
        let run = Run {
            run: &p.run,
            input: &p.input,
            output: &p.output,
            dry_run: false,
            cfg: &cfg,
            entries: &by,
            layout: &lay,
            task: "xwiki/push-push",
            now: 1,
            only: None,
            outside: &[],
            overwrite: &[],
            held: &[],
            left_out: &[],
            left_out_truncated: false,
        };
        let mut client = Client::new("push", &cfg);
        push::run(&mut w.host, &mut client, &run, State::default())
    };
    // 120 pages: after the 50th, the 100th and at the end (the last 20): three writes, not 120
    let mut w = world("xwiki-push-save-every");
    for n in 0..120 {
        w.host.note(&format!("N{n:03}.md"), &text_doc("N", "n"));
    }
    let (out, error) = drive(&mut w);
    assert!(error.is_none(), "{error:?}");
    assert_eq!((out.created.len(), out.state_writes, out.unsaved), (120, 3, 0));
    assert_eq!(w.state().pages.len(), 120, "the last write has every page");
    // a run cancelled after 5 pages writes the state once, at the end
    let mut w = world("xwiki-push-save-cancel");
    for n in 0..20 {
        w.host.note(&format!("N{n:03}.md"), &text_doc("N", "n"));
    }
    w.host.cancel_after = Some(("progress".into(), 5));
    let (out, _) = drive(&mut w);
    assert!(out.cancelled);
    assert_eq!((out.state_writes, out.created.len()), (1, 5));
    assert_eq!(w.state().pages.len(), 5);
}

// spec: XWIKI-013, EXT-110, EXT-134
#[test]
fn xwiki_013_a_page_of_1_mb_is_sent_as_a_file_of_the_output_folder_and_its_answer_is_read_in_chunks_through_the_host() {
    let mut w = world("xwiki-push-big-page");
    let big = "x".repeat(crate::client::MAX_PAGE);
    w.host.note("Big.md", &text_doc("Big", &big));
    let first = w.go();
    assert_eq!((first.outcome.clone(), count(&first, "created")), (SinkOutcome::Done, 1), "{first:?}");
    let put = w.host.requests.iter().find(|r| r.method == "PUT").unwrap();
    assert!(put.body.is_none() && put.from_input.is_none() && put.from_output.as_deref().is_some_and(|n| n.starts_with("body-") && n.ends_with(".xml")), "the page went as a file of the output folder: {put:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Big"].content.len(), crate::client::MAX_PAGE, "the whole text arrived, with no line end at its end (XWIKI-165)");
    // the next push reads the page back: an answer over one line, kept by the host and read in chunks
    let reads = w.host.reads;
    let again = w.go();
    assert_eq!((again.outcome.clone(), count(&again, "unchanged"), count(&again, "refused")), (SinkOutcome::Done, 1, 0), "{again:?}");
    assert!(w.host.reads - reads >= 2, "a megabyte is more than one chunk of the host: {}", w.host.reads - reads);
    // a page over the limit of 1 MB is the page's own failure and nothing is sent
    let mut w = world("xwiki-push-too-big");
    w.host.note("Huge.md", &text_doc("Huge", &"y".repeat(1_100_000)));
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "failed")), (SinkOutcome::Partly, 1), "{r:?}");
    assert!(w.host.requests.iter().all(|r| r.method != "PUT"));
}

pub(crate) fn downloads(w: &World) -> usize {
    w.host.requests.iter().filter(|r| r.method == "GET" && r.url.contains("/bin/download/")).count()
}

fn attachment_lists(w: &World) -> usize {
    w.host.requests.iter().filter(|r| r.method == "GET" && r.url.ends_with("/attachments")).count()
}

// spec: XWIKI-141, #1192
#[test]
fn xwiki_141_an_attachment_the_server_does_not_list_is_sent_again_although_its_hash_is_the_stored_one() {
    let mut w = world("xwiki-push-missing");
    with_picture(&mut w, &["a.png", "b.png"]);
    let first = w.go();
    assert_eq!(count(&first, "attachments sent"), 2, "{first:?}");
    assert_eq!(downloads(&w), 2, "each sent attachment is downloaded once to check it (XWIKI-143)");
    // nothing is missing: the next push sends nothing and downloads nothing, and needs no listing: the files come with the page (XWIKI-171)
    let (lists, got) = (attachment_lists(&w), downloads(&w));
    let quiet = w.go();
    assert_eq!((count(&quiet, "attachments sent"), count(&quiet, "unchanged")), (0, 1), "{quiet:?}");
    assert_eq!((attachment_lists(&w) - lists, downloads(&w) - got), (0, 0));
    // the server loses b.png (the page keeps its version here: the push must not need a refusal to notice)
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.remove("b.png");
    let (puts, got) = (w.put_count(), downloads(&w));
    let again = w.go();
    assert_eq!((again.outcome.clone(), count(&again, "attachments sent"), count(&again, "refused")), (SinkOutcome::Done, 1, 0), "{again:?}");
    assert_eq!((w.put_count() - puts, downloads(&w) - got), (2, 1), "b.png alone is sent (one upload and one save of the page, XWIKI-172), and checked once after the save");
    assert_eq!(w.host.xwiki.pages["Docs.Note"].attachments["b.png"].bytes, b"b.png");
    assert!(w.state().pages["Docs.Note.WebHome"].attachments.contains_key("b.png"));
    // and the push after that is quiet again
    let last = w.go();
    assert_eq!((count(&last, "attachments sent"), count(&last, "refused")), (0, 0), "{last:?}");
}

// spec: XWIKI-141, #1192
#[test]
fn xwiki_141_the_dry_run_names_a_missing_attachment() {
    let mut w = world("xwiki-push-missing-dry");
    with_picture(&mut w, &["a.png"]);
    w.go();
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.remove("a.png");
    let puts = w.put_count();
    let r = w.dry();
    assert_eq!(w.put_count(), puts, "a dry run sends nothing");
    assert!(r.lines.iter().any(|l| l.text.contains("a.png") && l.text.contains("missing in the XWiki")), "{:?}", r.lines);
}

// spec: XWIKI-142, #1192
#[test]
fn xwiki_142_a_page_refused_after_a_deleted_attachment_says_which_one() {
    let mut w = world("xwiki-push-refused-says");
    with_picture(&mut w, &["a.png", "b.png"]);
    w.go();
    // somebody deletes b.png in the XWiki: that makes a new version of the page
    let page = w.host.xwiki.pages.get_mut("Docs.Note").unwrap();
    page.attachments.remove("b.png");
    page.minor += 1;
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "{r:?}");
    let says = r.lines.iter().find(|l| l.text.contains("changed in the XWiki since")).map(|l| l.text.clone()).unwrap_or_default();
    assert!(says.contains("b.png was deleted in the XWiki") && !says.contains("a.png"), "{:?}", r.lines);
    assert!(!w.host.xwiki.pages["Docs.Note"].attachments.contains_key("b.png"), "the refusal sends nothing");
}

// spec: XWIKI-143, #1192
#[test]
fn xwiki_143_a_failed_check_stores_no_hash_so_the_next_push_sends_it_again() {
    for (tag, wrong) in [("xwiki-push-verify-none", false), ("xwiki-push-verify-bytes", true)] {
        let mut w = world(tag);
        with_picture(&mut w, &["a.png"]);
        // the server takes the upload and lists the file but has no content for it (the 18.10 case), or other bytes
        if wrong {
            w.host.xwiki.other_content.insert("a.png".into());
        } else {
            w.host.xwiki.no_content.insert("a.png".into());
        }
        let r = w.go();
        assert_eq!((r.outcome.clone(), count(&r, "failed"), count(&r, "attachments sent")), (SinkOutcome::Partly, 1, 0), "{r:?}");
        assert!(r.lines.iter().any(|l| l.text.contains("without its content")), "{:?}", r.lines);
        // after the save (the file is not there) and once more after the old way's upload of it; no further try
        assert_eq!(downloads(&w), 2, "one download after the save and one after the old way's upload");
        let kept = w.state();
        // (XWIKI-177: the server took the upload, so the file stays ours with the hash "" that no file has: no hash of the file is stored, and it is sent again)
        assert!(kept.pages["Docs.Note.WebHome"].attachments.get("a.png").is_none_or(String::is_empty), "no hash is stored for a file that did not arrive");
        assert_eq!(kept.pages["Docs.Note.WebHome"].version, w.host.xwiki.pages["Docs.Note"].version(), "the version the upload made is the stored one: no refusal next time");
        // the server is right again: the next push sends it again and it is checked well
        w.host.xwiki.no_content.clear();
        w.host.xwiki.other_content.clear();
        let again = w.go();
        assert_eq!((again.outcome.clone(), count(&again, "attachments sent"), count(&again, "refused")), (SinkOutcome::Done, 1, 0), "{again:?}");
        assert!(w.state().pages["Docs.Note.WebHome"].attachments.contains_key("a.png"));
    }
}

const REPORTED: [&str; 7] = ["created", "changed", "unchanged", "refused", "failed", "attachments sent", "stay in the XWiki"];

fn report(r: &SinkResult) -> Vec<u64> {
    REPORTED.iter().map(|l| count(r, l)).collect()
}

fn refusals(r: &SinkResult) -> Vec<String> {
    lines(r, LineLevel::Error)
}

// spec: XWIKI-144, #1192
#[test]
fn xwiki_144_a_dry_run_and_the_push_after_it_report_the_same_pages_and_refusals() {
    let mut w = world("xwiki-push-dry-same");
    with_picture(&mut w, &["a.png", "b.png"]);
    w.host.note("Other.md", &text_doc("Other", "o"));
    w.host.note("Third.md", &text_doc("Third", "t"));
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    // changes: Other is edited in the XWiki and here (refused), Third changes here, Note loses b.png in the XWiki without a new version
    w.host.xwiki.pages.get_mut("Docs.Other").unwrap().minor += 1;
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.remove("b.png");
    for (key, text) in [("Other.md", "o changed"), ("Third.md", "t changed")] {
        w.host.entries.retain(|e| e.key != key);
        w.host.note(key, &text_doc(key, text));
    }
    let dry = w.dry();
    let (puts, got) = (w.put_count(), downloads(&w));
    let real = w.go();
    assert!(w.put_count() > puts && downloads(&w) > got, "the real push writes and checks what the dry run only listed");
    assert_eq!(report(&dry), report(&real), "{dry:?} / {real:?}");
    assert_eq!(refusals(&dry), refusals(&real));
    assert_eq!((count(&real, "refused"), count(&real, "changed"), count(&real, "attachments sent")), (1, 1, 1), "{real:?}");
}

// spec: XWIKI-144, #1192
#[test]
fn xwiki_144_a_page_changed_in_the_wiki_is_refused_in_the_dry_run_too() {
    let mut w = world("xwiki-push-dry-refuse");
    w.host.note("A.md", &text_doc("A", "a"));
    w.go();
    w.host.xwiki.pages.get_mut("Docs.A").unwrap().minor += 1;
    w.host.xwiki.pages.get_mut("Docs.A").unwrap().content = "a, edited".into();
    w.host.xwiki.pages.get_mut("Docs.A").unwrap().author = "xwiki:XWiki.ada".into();
    let puts = w.put_count();
    let dry = w.dry();
    assert_eq!(w.put_count(), puts);
    assert_eq!((count(&dry, "refused"), count(&dry, "unchanged")), (1, 0), "{dry:?}");
    assert!(refusals(&dry).iter().any(|l| l.contains("changed in the XWiki") && l.contains("by ada")), "{:?}", dry.lines);
}

// spec: XWIKI-144, #1192
#[test]
fn xwiki_144_a_missing_attachment_is_never_unchanged_in_the_dry_run() {
    let mut w = world("xwiki-push-dry-missing");
    with_picture(&mut w, &["a.png"]);
    w.go();
    let quiet = w.dry();
    assert_eq!((count(&quiet, "unchanged"), count(&quiet, "attachments sent")), (1, 0), "{quiet:?}");
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.remove("a.png");
    let dry = w.dry();
    assert_eq!((count(&dry, "unchanged"), count(&dry, "attachments sent")), (0, 1), "{dry:?}");
    let real = w.go();
    assert_eq!(report(&dry), report(&real), "{dry:?} / {real:?}");
}

fn wiki_lists(w: &World) -> usize {
    w.host.requests.iter().filter(|r| r.method == "GET" && r.url.ends_with("/rest/wikis")).count()
}

// spec: XWIKI-145, #1192
#[test]
fn xwiki_145_the_wiki_id_is_taken_from_the_server_ignoring_case() {
    let mut w = world("xwiki-push-wiki-case");
    w.settings["wiki"] = json!("xWiki");
    w.host.note("A.md", &text_doc("A", "a"));
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "created")), (SinkOutcome::Done, 1), "{r:?}");
    assert_eq!(wiki_lists(&w), 1, "the wikis are listed once per run");
    let named: Vec<&String> = w.host.requests.iter().map(|r| &r.url).filter(|u| u.contains("/rest/wikis/")).collect();
    assert!(!named.is_empty() && named.iter().all(|u| u.contains("/rest/wikis/xwiki/")), "every URL uses the server's id: {named:?}");
    assert_eq!(w.state().wiki, "xwiki", "the state keeps the server's id");
    // the first request that names the wiki comes after the list
    let first = w.host.requests.iter().position(|r| r.url.contains("/rest/wikis/")).unwrap();
    let list = w.host.requests.iter().position(|r| r.url.ends_with("/rest/wikis")).unwrap();
    assert!(list < first);
}

// spec: XWIKI-145, #1192
#[test]
fn xwiki_145_a_wiki_the_server_does_not_have_is_refused_before_any_write() {
    let mut w = world("xwiki-push-wiki-none");
    w.settings["wiki"] = json!("other");
    w.host.xwiki.wikis = vec!["xwiki".into(), "sales".into()];
    w.host.note("A.md", &text_doc("A", "a"));
    let r = w.go();
    assert!(r.summary.contains("has no wiki \"other\"") && r.summary.contains("xwiki, sales"), "{r:?}");
    assert_eq!(r.outcome, SinkOutcome::Failed, "{r:?}");
    assert_eq!(w.put_count(), 0, "nothing was written");
    assert!(w.host.requests.iter().all(|r| !r.url.contains("/rest/wikis/")), "no request named the wiki");
}

// spec: XWIKI-145, #1192
#[test]
fn xwiki_145_the_check_names_the_canonical_wiki() {
    let mut w = world("xwiki-check-wiki");
    w.settings["wiki"] = json!("xWiki");
    let c = SinkCheck { sink: "push".into(), vault_name: "Office".into(), settings: w.settings.clone() };
    let said = check(&mut w.host, &c);
    assert!(said.ok && said.text.contains("The wiki is called \"xwiki\"; Shale uses that"), "{said:?}");
    w.settings["wiki"] = json!("xwiki");
    let c = SinkCheck { sink: "push".into(), vault_name: "Office".into(), settings: w.settings.clone() };
    assert!(!check(&mut w.host, &c).text.contains("The wiki is called"));
}

// spec: XWIKI-145, #1192
#[test]
fn xwiki_145_a_state_written_with_another_case_is_kept_and_its_attachments_are_checked_once() {
    let mut w = world("xwiki-push-wiki-repair");
    with_picture(&mut w, &["a.png", "b.png"]);
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    // a vault pushed when the wiki was typed "xWiki": its state says so, and the server holds a.png without its content
    let mut state = w.state();
    state.wiki = "xWiki".into();
    std::fs::write(w.output.join("state.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.get_mut("a.png").unwrap().bytes = b"junk".to_vec();
    w.settings["wiki"] = json!("xWiki");
    let (puts, got) = (w.put_count(), downloads(&w));
    let dry = w.dry();
    assert_eq!((count(&dry, "refused"), count(&dry, "attachments sent"), count(&dry, "unchanged")), (0, 1, 0), "{dry:?}");
    assert!(dry.lines.iter().any(|l| l.text.contains("a.png") && l.text.contains("unreadable in the XWiki")), "{:?}", dry.lines);
    assert_eq!(w.put_count(), puts, "a dry run sends nothing");
    let real = w.go();
    assert_eq!((real.outcome.clone(), count(&real, "refused"), count(&real, "attachments sent")), (SinkOutcome::Done, 0, 1), "{real:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Note"].attachments["a.png"].bytes, b"a.png", "what did not come back was sent again");
    assert_eq!(w.state().wiki, "xwiki");
    assert!(w.state().pages.contains_key("Docs.Note.WebHome"), "the state was not started again");
    // dry run: 2 checks (a.png, b.png); push: 2 checks and the check of the upload
    assert_eq!(downloads(&w) - got, 5);
    // the state is the server's spelling now: the next push checks nothing and sends nothing
    let got = downloads(&w);
    let after = w.go();
    assert_eq!((count(&after, "attachments sent"), count(&after, "unchanged"), downloads(&w) - got), (0, 1, 0), "{after:?}");
}

impl World {
    /// A push of only the notes `keys` (EXT-151), as the host sends it: the plan is the whole one.
    fn only(&mut self, dry_run: bool, keys: &[&str]) -> SinkResult {
        let mut p = self.params(dry_run, SinkMode::Push);
        p.only = Some(keys.iter().map(|k| (*k).to_string()).collect());
        push(&mut self.host, &p)
    }
}

/// The plan of notes that each link to `B.md` and show the pictures named with them.
pub(crate) fn pictures(w: &mut World, notes: &[(&str, &[&str])]) {
    w.host.entries.clear();
    for (key, files) in notes {
        let mut blocks: Vec<B> = vec![B::Paragraph { content: vec![I::Link { key: Some("B.md".into()), url: None, colour: None, anchor: None, content: vec![I::Text { text: "see B".into() }] }] }];
        blocks.extend(files.iter().map(|f| B::Figure { key: (*f).into(), url: None, alt: String::new(), title: String::new(), caption: vec![], width: None }));
        let doc = Doc { blocks, files: files.iter().map(|f| shale_source_protocol::doc::FileRef { key: (*f).into(), name: (*f).into() }).collect(), ..Doc::default() };
        w.host.note(key, &doc);
        for f in *files {
            w.host.file(f, f.as_bytes());
        }
    }
}

// spec: EXT-151
#[test]
fn ext_151_a_full_push_then_an_only_push_of_one_note_then_a_full_dry_run_finds_the_others_unchanged() {
    let mut w = world("xwiki-only-dry");
    w.host.note("A.md", &text_doc("A", "a"));
    w.host.note("B.md", &text_doc("B", "b"));
    w.host.note("C.md", &text_doc("C", "c"));
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    let before = w.state();
    // A and B change in the plan; only A is pushed
    w.host.entries.clear();
    w.host.note("A.md", &text_doc("A", "a changed"));
    w.host.note("B.md", &text_doc("B", "b changed"));
    w.host.note("C.md", &text_doc("C", "c"));
    let r = w.only(false, &["A.md"]);
    assert_eq!((r.outcome.clone(), count(&r, "created"), count(&r, "changed"), count(&r, "unchanged")), (SinkOutcome::Done, 0, 1, 0), "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.A"].content, "a changed");
    assert_eq!(w.host.xwiki.pages["Docs.B"].content, "b", "B was not written");
    // the state keeps the entry of every other page as it was, and A's is new
    let after = w.state();
    assert_eq!(after.pages["Docs.B.WebHome"], before.pages["Docs.B.WebHome"]);
    assert_eq!(after.pages["Docs.C.WebHome"], before.pages["Docs.C.WebHome"]);
    assert_ne!(after.pages["Docs.A.WebHome"], before.pages["Docs.A.WebHome"]);
    // the status of the run names the chosen note only
    let keys: Vec<String> = w.status().entries.into_iter().map(|e| e.entry).collect();
    assert_eq!(keys, ["A.md"]);
    // a full dry run: A and C are unchanged, B is what it was left as (changed in the plan, not pushed)
    let dry = w.dry();
    assert_eq!((count(&dry, "created"), count(&dry, "changed"), count(&dry, "unchanged")), (0, 1, 2), "{dry:?}");
}

// spec: EXT-151
#[test]
fn ext_151_a_link_to_another_note_of_the_plan_renders_as_in_a_full_push() {
    let mut full = world("xwiki-only-link-full");
    pictures(&mut full, &[("A.md", &[]), ("B.md", &[])]);
    assert_eq!(full.go().outcome, SinkOutcome::Done);
    let mut one = world("xwiki-only-link-one");
    pictures(&mut one, &[("A.md", &[]), ("B.md", &[])]);
    assert_eq!(one.only(false, &["A.md"]).outcome, SinkOutcome::Done);
    assert_eq!(one.host.xwiki.pages["Docs.A"].content, full.host.xwiki.pages["Docs.A"].content);
    assert!(one.host.xwiki.pages["Docs.A"].content.contains("[[see B>>doc:Docs.B.WebHome]]"), "{}", one.host.xwiki.pages["Docs.A"].content);
    assert!(!one.host.xwiki.pages.contains_key("Docs.B"), "B was not written");
    // B is not even opened: the helper opened the chosen note only
    assert_eq!(one.host.opened, [("A.md".to_string(), None)]);
}

// spec: EXT-151
#[test]
fn ext_151_only_the_chosen_page_and_its_attachments_get_requests() {
    let mut w = world("xwiki-only-requests");
    pictures(&mut w, &[("A.md", &["a1.png"]), ("B.md", &["b1.png"])]);
    let r = w.only(false, &["A.md"]);
    assert_eq!((r.outcome.clone(), count(&r, "created"), count(&r, "attachments sent")), (SinkOutcome::Done, 1, 1), "{r:?}");
    let seen = w.host.seen();
    for s in &seen {
        let path = s.split_once(' ').map_or(s.as_str(), |(_, p)| p);
        assert!(path == "/rest/" || path == "/rest/wikis" || path.contains("/spaces/A/") || path.contains("/Docs/A/"), "{s}");
    }
    assert!(seen.iter().any(|s| s.starts_with("POST /bin/get/Docs/A/WebHome")) && seen.iter().any(|s| s.starts_with("POST /bin/save/Docs/A/WebHome")), "{seen:?}");
    assert_eq!(w.host.opened, [("A.md".to_string(), None), ("a1.png".to_string(), None)], "the note and the file it shows, nothing of B");
    assert!(!w.host.xwiki.pages.contains_key("Docs.B"));
}

// spec: EXT-151, XWIKI-063
#[test]
fn ext_151_the_attachment_clean_up_touches_no_other_page() {
    let mut w = world("xwiki-only-cleanup");
    pictures(&mut w, &[("A.md", &["a1.png", "a2.png"]), ("B.md", &["b1.png", "b2.png"])]);
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    // both notes drop their second picture; only A is pushed
    pictures(&mut w, &[("A.md", &["a1.png"]), ("B.md", &["b1.png"])]);
    let r = w.only(false, &["A.md"]);
    assert_eq!((r.outcome.clone(), count(&r, "attachments deleted")), (SinkOutcome::Done, 1), "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.A"].attachments.keys().collect::<Vec<_>>(), ["a1.png"]);
    assert_eq!(w.host.xwiki.pages["Docs.B"].attachments.keys().collect::<Vec<_>>(), ["b1.png", "b2.png"], "B keeps what it had");
    let deletes: Vec<String> = w.host.seen().into_iter().filter(|s| s.starts_with("DELETE ")).collect();
    assert_eq!(deletes.len(), 1, "{deletes:?}");
    assert!(deletes[0].contains("/spaces/A/") && deletes[0].contains("a2.png"), "{deletes:?}");
}

/// The settings of the world with two homes: `Team A` into `Docs / A` and `Team B` into `Docs / B`.
fn two_homes(w: &mut World) {
    w.settings = json!({"url": SERVER, "wiki": "", "login": "basic", "user": "shale", "password": {"stored": true}, "homes": [{"home": "Team A", "space": "Docs / A"}, {"home": "Team B", "space": "Docs / B"}]});
    w.host.note("Team A/One.md", &text_doc("One", "1"));
    w.host.note("Team B/Two.md", &text_doc("Two", "2"));
    w.host.note("Loose.md", &text_doc("Loose", "3"));
}

// spec: XWIKI-161
#[test]
fn xwiki_161_the_dry_run_lists_the_notes_by_home() {
    let mut w = world("xwiki-push-homes-dry");
    two_homes(&mut w);
    let r = w.dry();
    assert_eq!(r.outcome, SinkOutcome::Done, "{r:?}");
    assert_eq!(
        lines(&r, LineLevel::Info),
        [
            "Home Team A into Docs / A: 1 would be created, 0 would be changed, 0 refused, 0 failed",
            "would be created: Docs.A.One.WebHome",
            "Home Team B into Docs / B: 1 would be created, 0 would be changed, 0 refused, 0 failed",
            "would be created: Docs.B.Two.WebHome",
        ],
        "a heading with the folder and the target for each home, then its pages"
    );
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("outside the XWiki home folder") && l.contains("Loose.md")), "{:?}", r.lines);
    assert!(w.host.xwiki.pages.is_empty(), "a dry run changes nothing");
    // one home gets no headings: the report of today
    let mut one = world("xwiki-push-homes-one");
    one.host.note("A.md", &text_doc("A", "a"));
    let one_home = lines(&one.dry(), LineLevel::Info);
    assert!(!one_home.iter().any(|l| l.starts_with("Home ")), "{one_home:?}");
}

// spec: XWIKI-161
#[test]
fn xwiki_161_two_homes_are_pushed_into_two_trees_and_a_one_note_push_uses_the_notes_home() {
    let mut w = world("xwiki-push-homes");
    two_homes(&mut w);
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "created")), (SinkOutcome::Done, 2), "{r:?}");
    let mut pages: Vec<&String> = w.host.xwiki.pages.keys().collect();
    pages.sort();
    assert_eq!(pages, ["Docs.A.One", "Docs.B.Two"], "each home below its own target, nothing for the note in no home");
    assert!(r.summary.contains("space Docs / A; Docs / B"), "{}", r.summary);
    // both notes changed, only the one of home B is sent: the page of home A keeps its text
    w.host.entries.clear();
    w.host.note("Team A/One.md", &text_doc("One", "1 again"));
    w.host.note("Team B/Two.md", &text_doc("Two", "2 again"));
    let mut p = w.params(false, SinkMode::Push);
    p.only = Some(vec!["Team B/Two.md".to_string()]);
    let r = push(&mut w.host, &p);
    assert_eq!((count(&r, "created"), count(&r, "changed")), (0, 1), "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.B.Two"].content, "2 again");
    assert_eq!(w.host.xwiki.pages["Docs.A.One"].content, "1");
}

// spec: XWIKI-160
#[test]
fn xwiki_160_a_run_with_nested_targets_fails_before_any_request_and_says_both_rows() {
    let mut w = world("xwiki-push-homes-nested");
    two_homes(&mut w);
    w.settings["homes"] = json!([{"home": "Team A", "space": "Docs"}, {"home": "Team B", "space": "Docs / Sub"}]);
    let r = w.go();
    assert_eq!(r.outcome, SinkOutcome::Failed);
    assert!(r.summary.contains("Row 1 and row 2 have the same target or one below the other"), "{}", r.summary);
    assert!(w.host.requests.is_empty() && w.host.opened.is_empty(), "nothing was asked or read: {:?}", w.host.seen());
    assert_eq!(w.dry().outcome, SinkOutcome::Failed);
    let c = SinkCheck { sink: "push".into(), vault_name: "Office".into(), settings: w.settings.clone() };
    let said = check(&mut w.host, &c);
    assert!(!said.ok && said.text.contains("Row 1 and row 2") && w.host.requests.is_empty(), "{said:?}");
}

// spec: XWIKI-159, XWIKI-067
#[test]
fn xwiki_159_the_page_of_a_note_that_left_the_home_folder_says_so_and_a_gone_note_still_says_gone() {
    let mut w = world("xwiki-push-moved-out");
    w.settings["home"] = json!("Wiki");
    w.host.note("Wiki/Left.md", &text_doc("Left", "l"));
    w.host.note("Wiki/Gone.md", &text_doc("Gone", "g"));
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    // `Left` is outside the home folder now but still a chosen note (the home is another folder of the vault); `Gone` is deleted
    w.settings["home"] = json!("Other");
    w.host.entries.clear();
    w.host.note("Wiki/Left.md", &text_doc("Left", "l"));
    w.host.note("Other/New.md", &text_doc("New", "n"));
    let r = w.go();
    let said = lines(&r, LineLevel::Info);
    assert!(said.iter().any(|t| t.starts_with("stays in the XWiki, its note moved out of the home folder") && t.contains("Docs.Left.WebHome")), "{said:?}");
    assert!(said.iter().any(|t| t.starts_with("stays in the XWiki, its note is gone") && t.contains("Docs.Gone.WebHome")), "{said:?}");
    assert!(w.host.xwiki.pages.contains_key("Docs.Left") && w.host.xwiki.pages.contains_key("Docs.Gone"), "no page is deleted");
    assert!(w.host.requests.iter().all(|r| r.method != "DELETE" || r.url.contains("/attachments/")), "{:?}", w.host.seen());
}

/// The second run of the XWIKI-159 tests: the home is `Other` now and the plan holds only `Other/New.md`; the host says what lies outside (EXT-156).
/// `Wiki/Left.md`, `Wiki/Moved.md` and `Wiki/Gone.md` were pushed first. Returns the result and the world afterwards.
fn xwiki_159_second_run(tag: &str, dry_run: bool, outside: impl Fn(&str) -> Vec<(String, String)>, truncated: bool) -> (SinkResult, World) {
    let mut w = world(tag);
    w.settings["home"] = json!("Wiki");
    for name in ["Left", "Moved", "Gone"] {
        w.host.note(&format!("Wiki/{name}.md"), &text_doc(name, name));
    }
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    let moved_hash = w.host.entries.iter().find(|e| e.key == "Wiki/Moved.md").unwrap().sha256.clone();
    w.settings["home"] = json!("Other");
    w.host.entries.clear();
    w.host.note("Other/New.md", &text_doc("New", "n"));
    let mut p = w.params(dry_run, SinkMode::Push);
    p.outside = outside(&moved_hash).into_iter().map(|(key, sha256)| SinkOutside { key, sha256 }).collect();
    p.outside_truncated = truncated;
    let r = push(&mut w.host, &p);
    (r, w)
}

// spec: XWIKI-159, XWIKI-067
#[test]
fn xwiki_159_a_note_the_host_lists_outside_by_its_key_moved_out_and_the_others_are_gone() {
    let (r, w) = xwiki_159_second_run("xwiki-moved-out-key", false, |_| vec![("Wiki/Left.md".into(), "no matching hash".into())], false);
    let said = lines(&r, LineLevel::Info);
    assert!(said.iter().any(|t| t.starts_with("stays in the XWiki, its note moved out of the home folder") && t.contains("Docs.Left.WebHome")), "{said:?}");
    for gone in ["Docs.Gone.WebHome", "Docs.Moved.WebHome"] {
        assert!(said.iter().any(|t| t.starts_with("stays in the XWiki, its note is gone") && t.contains(gone)), "{gone}: {said:?}");
    }
    assert!(w.host.xwiki.pages.contains_key("Docs.Left") && w.host.xwiki.pages.contains_key("Docs.Moved") && w.host.xwiki.pages.contains_key("Docs.Gone"), "no page is deleted");
    assert!(lines(&r, LineLevel::Warn).iter().any(|t| t.contains("outside the XWiki home folder") && t.contains("Wiki/Left.md")), "{:?}", r.lines);
}

// spec: XWIKI-159, XWIKI-067
#[test]
fn xwiki_159_a_moved_note_with_a_new_key_is_found_by_the_hash_that_was_pushed() {
    let (r, w) = xwiki_159_second_run("xwiki-moved-out-hash", false, |hash| vec![("Elsewhere/Moved Here.md".into(), hash.to_string())], false);
    let said = lines(&r, LineLevel::Info);
    assert!(said.iter().any(|t| t.starts_with("stays in the XWiki, its note moved out of the home folder") && t.contains("Docs.Moved.WebHome")), "{said:?}");
    for gone in ["Docs.Gone.WebHome", "Docs.Left.WebHome"] {
        assert!(said.iter().any(|t| t.starts_with("stays in the XWiki, its note is gone") && t.contains(gone)), "{gone}: {said:?}");
    }
    assert!(w.host.xwiki.pages.contains_key("Docs.Moved"), "the page is not deleted");
}

// spec: XWIKI-159
#[test]
fn xwiki_159_a_note_that_matches_by_neither_key_nor_hash_stays_gone() {
    let (r, _w) = xwiki_159_second_run("xwiki-moved-out-none", false, |_| vec![("Elsewhere/Other.md".into(), "0".repeat(64)), ("Elsewhere/Empty.md".into(), String::new())], false);
    let said = lines(&r, LineLevel::Info);
    assert!(!said.iter().any(|t| t.contains("moved out of the home folder")), "{said:?}");
    assert_eq!(said.iter().filter(|t| t.starts_with("stays in the XWiki, its note is gone")).count(), 3, "{said:?}");
}

// spec: XWIKI-159, XWIKI-053
#[test]
fn xwiki_159_the_dry_run_lists_the_outside_notes_and_says_when_the_list_is_cut() {
    let (r, _w) = xwiki_159_second_run("xwiki-moved-out-dry", true, |_| vec![("Wiki/Left.md".into(), String::new())], true);
    let warned = lines(&r, LineLevel::Warn);
    assert!(warned.iter().any(|t| t.contains("outside the XWiki home folder") && t.contains("Wiki/Left.md")), "{warned:?}");
    assert!(warned.iter().any(|t| t.contains("cut at 1000")), "{warned:?}");
    let (r, _w) = xwiki_159_second_run("xwiki-moved-out-whole", true, |_| vec![("Wiki/Left.md".into(), String::new())], false);
    assert!(!lines(&r, LineLevel::Warn).iter().any(|t| t.contains("cut at")), "{:?}", r.lines);
}

/// The export to a folder (XWIKI-159, #1208): the plan holds `Wiki/A.md` inside the home and `Other/X.md` outside it; the host lists `outside`.
fn xwiki_159_export(tag: &str, dry_run: bool, outside: &[&str], truncated: bool) -> (SinkResult, World) {
    let mut w = world(tag);
    w.settings["home"] = json!("Wiki");
    w.host.note("Wiki/A.md", &text_doc("A", "a"));
    w.host.note("Other/X.md", &text_doc("X", "x"));
    let mut p = w.params(dry_run, SinkMode::Files);
    p.outside = outside.iter().map(|key| SinkOutside { key: (*key).to_string(), sha256: String::new() }).collect();
    p.outside_truncated = truncated;
    let r = push(&mut w.host, &p);
    (r, w)
}

// spec: XWIKI-159
#[test]
fn xwiki_159_the_export_names_the_notes_the_host_lists_outside_and_a_note_of_both_lists_once() {
    let (r, _w) = xwiki_159_export("xwiki-export-outside", false, &["Other/X.md", "Left/Y.md"], false);
    let warned = lines(&r, LineLevel::Warn);
    let said: Vec<&String> = warned.iter().filter(|t| t.contains("outside the XWiki home folder")).collect();
    assert_eq!(said.len(), 1, "{warned:?}");
    assert!(said[0].starts_with("2 chosen note(s)") && said[0].contains("not written: Other/X.md, Left/Y.md"), "{said:?}");
    assert_eq!(said[0].matches("Other/X.md").count(), 1, "named once: {said:?}");
    assert!(!warned.iter().any(|t| t.contains("cut at")), "{warned:?}");
    assert_eq!(r.outcome, SinkOutcome::Done, "{r:?}");
    assert!(r.summary.contains("1 page(s), 0 attachment(s) written."), "{}", r.summary);
    assert!(r.counts.iter().any(|c| c.label == "pages" && c.n == 1), "the counts are the pages of the home only: {:?}", r.counts);
    assert!(r.counts.iter().any(|c| c.label == "failed" && c.n == 0), "{:?}", r.counts);
}

// spec: XWIKI-159
#[test]
fn xwiki_159_the_export_says_when_the_list_is_cut_and_only_then_and_the_outcome_stays_done() {
    let (r, _w) = xwiki_159_export("xwiki-export-cut", false, &["Left/Y.md"], true);
    let warned = lines(&r, LineLevel::Warn);
    assert!(warned.iter().any(|t| t.contains("cut at 1000")), "{warned:?}");
    assert_eq!(r.outcome, SinkOutcome::Done, "{r:?}");
    let (r, _w) = xwiki_159_export("xwiki-export-whole", false, &["Left/Y.md"], false);
    assert!(!lines(&r, LineLevel::Warn).iter().any(|t| t.contains("cut at")), "{:?}", r.lines);
}

// spec: XWIKI-159
#[test]
fn xwiki_159_the_dry_run_of_the_export_names_them_too_and_writes_nothing() {
    let (r, w) = xwiki_159_export("xwiki-export-dry", true, &["Left/Y.md"], true);
    let warned = lines(&r, LineLevel::Warn);
    assert!(warned.iter().any(|t| t.contains("not written") && t.contains("Left/Y.md") && t.contains("Other/X.md")), "{warned:?}");
    assert!(warned.iter().any(|t| t.contains("cut at 1000")), "{warned:?}");
    assert_eq!(r.outcome, SinkOutcome::Done, "{r:?}");
    assert!(r.summary.contains("would be written"), "{}", r.summary);
    assert_eq!(std::fs::read_dir(&w.output).unwrap().count(), 0);
}

/// The first push of a note with one picture, then the note with a second picture (an update of the text, which sends the new picture).
fn pushed_then_changed(tag: &str) -> World {
    let mut w = world(tag);
    with_picture(&mut w, &["a.png"]);
    w.go();
    with_picture(&mut w, &["a.png", "b.png"]);
    w
}

// spec: XWIKI-003, XWIKI-164
#[test]
fn xwiki_003_a_page_whose_new_versions_are_only_shales_own_uploads_is_not_refused_at_the_next_push() {
    let mut w = pushed_then_changed("xwiki-003-own");
    let r = w.go();
    assert_eq!((count(&r, "refused"), count(&r, "attachments sent")), (0, 1), "{r:?}");
    assert_eq!(w.state().pages["Docs.Note.WebHome"].version, w.host.xwiki.pages["Docs.Note"].version(), "the uploads explain the new version");
    let again = w.go();
    assert_eq!((again.outcome.clone(), count(&again, "refused")), (SinkOutcome::Done, 0), "{again:?}");
}

// spec: XWIKI-003
#[test]
fn xwiki_003_an_edit_of_a_colleague_between_the_put_and_the_upload_is_refused_at_the_next_push() {
    let mut w = pushed_then_changed("xwiki-003-before");
    old_way(&mut w);
    w.host.xwiki.colleague_before_upload = Some("Docs.Note".into());
    let r = w.go();
    assert!(r.lines.iter().any(|l| l.text.contains("do not explain")), "{:?}", r.lines);
    assert_ne!(w.state().pages["Docs.Note.WebHome"].version, w.host.xwiki.pages["Docs.Note"].version(), "the old version stays");
    let next = w.go();
    assert_eq!(count(&next, "refused"), 1, "{next:?}");
}

// spec: XWIKI-003
#[test]
fn xwiki_003_an_edit_of_a_colleague_between_the_upload_and_the_read_is_refused_at_the_next_push() {
    let mut w = pushed_then_changed("xwiki-003-after");
    old_way(&mut w);
    w.host.xwiki.colleague_after_upload = Some("Docs.Note".into());
    w.go();
    assert_ne!(w.state().pages["Docs.Note.WebHome"].version, w.host.xwiki.pages["Docs.Note"].version());
    let next = w.go();
    assert_eq!(count(&next, "refused"), 1, "{next:?}");
}

// spec: XWIKI-003
#[test]
fn xwiki_003_a_history_entry_that_does_not_parse_explains_nothing_and_is_never_left_out() {
    let rev = |version: &str, modifier: &str| Revision { version: version.into(), modifier: modifier.into() };
    let ours = [rev("1.1", "XWiki.me"), rev("2.1", "xwiki:XWiki.me")];
    assert!(explained_by_us("1.1", Some(&ours[..]), 1, Some("XWiki.me")), "the opposite: only our own version above the known one");
    // an entry that cannot be read could be an edit of another: before, it was dropped from the list and the rest explained the version
    for odd in ["", "x.y", "3", "3.", ".4"] {
        let history = [rev("1.1", "XWiki.me"), rev(odd, "XWiki.colleague"), rev("2.1", "XWiki.me")];
        assert!(!explained_by_us("1.1", Some(&history[..]), 3, Some("XWiki.me")), "{odd:?}");
    }
    // more versions than Shale made operations are not explained, also when all of them name Shale's own user: the person edited the page in the browser
    // with the same account, or the server makes more versions than one for an upload; the next push refuses the page, it never overwrites it
    let one_more = [rev("1.1", "XWiki.me"), rev("2.1", "XWiki.me"), rev("2.2", "XWiki.me")];
    assert!(!explained_by_us("1.1", Some(&one_more[..]), 1, Some("XWiki.me")) && explained_by_us("1.1", Some(&one_more[..]), 2, Some("XWiki.me")));
    // versions are numbers: 1.10 is newer than 1.9, so a colleague's 1.10 is never overlooked
    assert!(!explained_by_us("1.9", Some(&[rev("1.9", "XWiki.me"), rev("1.10", "XWiki.colleague")]), 1, Some("XWiki.me")));
    assert!(!explained_by_us("1.1", None, 1, Some("XWiki.me")) && !explained_by_us("1.1", Some(&ours[..]), 1, None));
}

// spec: XWIKI-003, XWIKI-114, EXT-288
#[test]
fn xwiki_114_a_state_that_is_not_one_or_cannot_be_read_stops_the_push_and_nothing_is_renamed() {
    let mut w = world("xwiki-114-damaged-state");
    with_picture(&mut w, &["a.png"]);
    w.go();
    let state = w.output.join("state.json");
    std::fs::write(&state, b"{ not json").unwrap();
    let before = w.host.requests.len();
    let r = w.go();
    assert_eq!(r.outcome, SinkOutcome::Failed, "{r:?}");
    assert!(r.summary.contains("nothing was pushed"), "{r:?}");
    assert_eq!((std::fs::read(&state).unwrap(), w.host.requests.len()), (b"{ not json".to_vec(), before), "left as it is, no request");
    let folder = w.output.join("unreadable.json");
    std::fs::create_dir_all(&folder).unwrap();
    let err = crate::files::read_state(&folder.to_string_lossy()).map(|_| ()).unwrap_err();
    assert!(err.contains("cannot be read") && err.contains("nothing was pushed") && folder.is_dir(), "{err}");
    assert!(crate::files::read_state(&w.output.join("missing.json").to_string_lossy()).is_ok_and(|s| s.pages.is_empty()), "a missing file is the first push");
}

/// A page pushed once, then a new version of it on the server by somebody that changed nothing of the title and the text (`bump`, as the editor's "Done" or a
/// change of an object or a tag does).
fn pushed_then_bumped(tag: &str) -> World {
    let mut w = world(tag);
    w.host.note("A.md", &text_doc("A", "a"));
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    w.host.xwiki.pages.get_mut("Docs.A").unwrap().bump("xwiki:XWiki.ada");
    w
}

// spec: XWIKI-003, XWIKI-166
#[test]
fn xwiki_166_a_page_with_a_new_version_but_the_very_text_shale_sends_is_taken_over_and_nothing_is_sent() {
    let mut w = pushed_then_bumped("xwiki-166-take");
    let (puts, version) = (w.put_count(), w.host.xwiki.pages["Docs.A"].version());
    assert_ne!(w.state().pages["Docs.A.WebHome"].version, version);
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "refused"), count(&r, "changed"), count(&r, "unchanged")), (SinkOutcome::Done, 0, 0, 1), "{r:?}");
    assert_eq!(w.put_count(), puts, "no PUT");
    assert_eq!(w.state().pages["Docs.A.WebHome"].version, version, "the state has the server's version");
    // the next push finds it as it is
    let again = w.go();
    assert_eq!((count(&again, "refused"), count(&again, "unchanged")), (0, 1), "{again:?}");
    // a dry run says the same
    let mut w = pushed_then_bumped("xwiki-166-dry");
    let dry = w.dry();
    assert_eq!((count(&dry, "refused"), count(&dry, "unchanged")), (0, 1), "{dry:?}");
}

// spec: XWIKI-003, XWIKI-166
#[test]
fn xwiki_166_the_note_changed_too_and_the_server_has_the_new_text_already_is_taken_over() {
    let mut w = pushed_then_bumped("xwiki-166-new-text");
    w.host.xwiki.pages.get_mut("Docs.A").unwrap().content = "a changed".into();
    w.host.entries.clear();
    w.host.note("A.md", &text_doc("A", "a changed"));
    let puts = w.put_count();
    let r = w.go();
    assert_eq!((count(&r, "refused"), count(&r, "unchanged"), w.put_count()), (0, 1, puts), "{r:?}");
}

// spec: XWIKI-003, XWIKI-166
#[test]
fn xwiki_166_any_difference_at_all_is_still_a_refusal() {
    // the text by one space at the end, one line end, the title, the syntax
    for (n, change) in ["trailing space", "line end", "title", "syntax", "case"].iter().enumerate() {
        let mut w = pushed_then_bumped(&format!("xwiki-166-diff-{n}"));
        let page = w.host.xwiki.pages.get_mut("Docs.A").unwrap();
        match *change {
            "trailing space" => page.content.push(' '),
            "line end" => page.content.push('\n'),
            "title" => page.title = "A ".into(),
            "syntax" => page.syntax = Some("markdown/1.2".into()),
            _ => page.content = "A".into(),
        }
        let before = page.content.clone();
        let r = w.go();
        assert_eq!((count(&r, "refused"), count(&r, "unchanged")), (1, 0), "{change}: {r:?}");
        assert_eq!(w.host.xwiki.pages["Docs.A"].content, before, "{change}: never overwritten");
        assert_ne!(w.state().pages["Docs.A.WebHome"].version, w.host.xwiki.pages["Docs.A"].version(), "{change}: the old version stays");
    }
}

// spec: XWIKI-003, XWIKI-166
#[test]
fn xwiki_166_a_page_without_a_stored_entry_is_refused_although_its_text_is_the_same() {
    let mut w = world("xwiki-166-no-entry");
    w.host.xwiki.put_page("Docs.A", "A", "a", (3, 4), "xwiki:XWiki.bob");
    w.host.note("A.md", &text_doc("A", "a"));
    let r = w.go();
    assert_eq!((count(&r, "refused"), count(&r, "unchanged")), (1, 0), "{r:?}");
    // a state of another server or wiki is no entry either
    let mut w = pushed_then_bumped("xwiki-166-other-server");
    let mut state = w.state();
    state.server = "https://other.example.test".into();
    std::fs::write(w.output.join("state.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "{r:?}");
}

// spec: XWIKI-064, XWIKI-142, XWIKI-166, #1388
#[test]
fn xwiki_166_a_file_a_colleague_replaced_added_or_deleted_keeps_the_page_refused_and_is_never_overwritten_or_deleted() {
    for case in ["replaced", "added", "deleted"] {
        let mut w = world(&format!("xwiki-166-files-{case}"));
        with_picture(&mut w, &["a.png", "b.png"]);
        w.go();
        let stored = w.state().pages["Docs.Note.WebHome"].clone();
        {
            let page = w.host.xwiki.pages.get_mut("Docs.Note").unwrap();
            match case {
                "replaced" => {
                    let a = page.attachments.get_mut("a.png").unwrap();
                    a.minor += 1;
                    a.bytes = b"theirs".to_vec();
                }
                "added" => {
                    page.attachments.insert("theirs.pdf".into(), Default::default());
                }
                _ => {
                    page.attachments.remove("b.png");
                }
            }
            page.bump("xwiki:XWiki.ada");
        }
        // the note's own file changed too, and the note stops using b.png: both would touch the colleague's change
        w.host.entries.clear();
        w.host.file("a.png", b"our new bytes");
        let doc = Doc {
            blocks: vec![B::Figure { key: "a.png".into(), url: None, alt: String::new(), title: String::new(), caption: vec![], width: None }],
            files: vec![shale_source_protocol::doc::FileRef { key: "a.png".into(), name: "a.png".into() }],
            ..Doc::default()
        };
        w.host.note("Note.md", &doc);
        let attachments_before: Vec<(String, Vec<u8>)> = w.host.xwiki.pages["Docs.Note"].attachments.iter().map(|(n, a)| (n.clone(), a.bytes.clone())).collect();
        // the text of the server is what Shale would send now: the case is the files alone
        w.host.xwiki.pages.get_mut("Docs.Note").unwrap().content = "[[image:a.png]]".into();
        let puts = w.put_count();
        let r = w.go();
        assert_eq!((count(&r, "refused"), count(&r, "unchanged"), count(&r, "attachments sent"), count(&r, "attachments deleted")), (1, 0, 0, 0), "{case}: {r:?}");
        let attachments_after: Vec<(String, Vec<u8>)> = w.host.xwiki.pages["Docs.Note"].attachments.iter().map(|(n, a)| (n.clone(), a.bytes.clone())).collect();
        assert_eq!(attachments_before, attachments_after, "{case}: no attachment was written or deleted");
        assert_eq!(w.put_count(), puts, "{case}: nothing was sent");
        assert_eq!(w.state().pages["Docs.Note.WebHome"], stored, "{case}: the stored entry is as it was");
    }
}

// spec: XWIKI-166
#[test]
fn xwiki_166_a_state_with_no_attachment_versions_cannot_tell_and_refuses() {
    let mut w = world("xwiki-166-old-state");
    with_picture(&mut w, &["a.png"]);
    w.go();
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().bump("xwiki:XWiki.ada");
    let mut state = w.state();
    state.pages.get_mut("Docs.Note.WebHome").unwrap().attachment_versions.clear();
    std::fs::write(w.output.join("state.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "{r:?}");
    // with the versions it is taken over
    let mut w = world("xwiki-166-new-state");
    with_picture(&mut w, &["a.png"]);
    w.go();
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().bump("xwiki:XWiki.ada");
    let r = w.go();
    assert_eq!((count(&r, "refused"), count(&r, "unchanged"), count(&r, "attachments sent")), (0, 1, 0), "{r:?}");
}

/// A page pushed with the pictures `files`, and then hidden in the XWiki: the listing of its attachments is empty although every file is there (#1413).
fn pushed_then_hidden(tag: &str, files: &[&str]) -> World {
    let mut w = world(tag);
    with_picture(&mut w, files);
    let first = w.go();
    assert_eq!(count(&first, "attachments sent"), files.len() as u64, "{first:?}");
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().hidden = true;
    w
}

/// The same, on a server that does not know `?attachments=true` (an older XWiki): the page comes without its files and a hidden page lists none (XWIKI-171).
fn pushed_then_hidden_on_an_old_server(tag: &str, files: &[&str]) -> World {
    let mut w = pushed_then_hidden(tag, files);
    w.host.xwiki.no_attachments_param = true;
    w
}

/// The requests for a single file of the page, as `GET …/attachments/{name}`.
fn single_asks(w: &World) -> Vec<String> {
    w.host.seen().into_iter().filter(|r| r.starts_with("GET ") && r.contains("/pages/WebHome/attachments/")).collect()
}

// spec: XWIKI-141, XWIKI-171, #1413
#[test]
fn xwiki_141_a_hidden_page_that_lists_no_file_is_not_sent_its_files_again_while_they_are_there() {
    let mut w = pushed_then_hidden("xwiki-1413-same", &["a.png", "b.png"]);
    let (puts, version) = (w.put_count(), w.host.xwiki.pages["Docs.Note"].version());
    let again = w.go();
    assert_eq!((again.outcome.clone(), count(&again, "attachments sent"), count(&again, "unchanged"), count(&again, "refused"), count(&again, "failed")), (SinkOutcome::Done, 0, 1, 0, 0), "{again:?}");
    assert_eq!((w.put_count(), w.host.xwiki.pages["Docs.Note"].version()), (puts, version), "nothing was sent and no version was made");
    assert!(single_asks(&w).is_empty(), "the files of the answer that has the version are trusted: {:?}", single_asks(&w));
    // an older server answers the page alone and lists nothing of a hidden page: each file is asked for itself, and still nothing is sent
    w.host.xwiki.no_attachments_param = true;
    let (puts, before) = (w.put_count(), single_asks(&w).len());
    let old = w.go();
    assert_eq!((count(&old, "attachments sent"), count(&old, "unchanged"), w.put_count(), single_asks(&w).len() - before), (0, 1, puts, 2), "{old:?}");
    w.host.xwiki.no_attachments_param = false;
    // a dry run sends nothing either and calls nothing missing
    let dry = w.dry();
    assert_eq!((count(&dry, "unchanged"), count(&dry, "attachments sent")), (1, 0), "{dry:?}");
    assert!(!dry.lines.iter().any(|l| l.text.contains("missing in the XWiki")), "{:?}", dry.lines);
}

// spec: XWIKI-141, XWIKI-171, #1413
#[test]
fn xwiki_141_on_a_hidden_page_only_a_file_that_is_answered_404_is_sent_again() {
    let mut w = pushed_then_hidden("xwiki-1413-gone", &["a.png", "b.png"]);
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.remove("b.png");
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments sent"), count(&r, "refused")), (SinkOutcome::Done, 1, 0), "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Note"].attachments["b.png"].bytes, b"b.png");
    let sent: Vec<&String> = w.host.opened.iter().skip(3).map(|(k, _)| k).collect();
    assert!(sent.iter().any(|k| *k == "b.png") && !sent.iter().any(|k| *k == "a.png"), "{:?}", w.host.opened);
    // the dry run says the missing one
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.remove("a.png");
    let dry = w.dry();
    assert!(dry.lines.iter().any(|l| l.text.contains("a.png") && l.text.contains("missing in the XWiki")), "{:?}", dry.lines);
}

// spec: XWIKI-141, XWIKI-171, #1413
#[test]
fn xwiki_141_an_answer_that_is_neither_200_nor_404_for_a_file_proves_nothing_and_sends_nothing() {
    let mut w = pushed_then_hidden_on_an_old_server("xwiki-1413-unclear", &["a.png"]);
    w.host.xwiki.attachment_get_status = Some(500);
    let puts = w.put_count();
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments sent")), (SinkOutcome::Done, 0), "{r:?}");
    assert_eq!(w.put_count(), puts);
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("a.png") && l.contains("could not be asked for")), "{:?}", r.lines);
}

// spec: XWIKI-063, XWIKI-064, XWIKI-171, #1413
#[test]
fn xwiki_063_a_file_a_hidden_page_does_not_list_is_never_deleted_and_stays_in_the_state() {
    let mut w = pushed_then_hidden_on_an_old_server("xwiki-1413-delete", &["a.png", "b.png"]);
    // the note stops using b.png, which is there but not listed
    with_picture(&mut w, &["a.png"]);
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments deleted"), count(&r, "failed")), (SinkOutcome::Done, 0, 0), "{r:?}");
    assert!(w.host.xwiki.pages["Docs.Note"].attachments.contains_key("b.png"), "not deleted");
    assert!(w.host.requests.iter().all(|r| r.method != "DELETE"), "no DELETE was sent");
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("not deleted") && l.contains("b.png") && l.contains("does not list it")), "{:?}", r.lines);
    assert!(w.state().pages["Docs.Note.WebHome"].attachments.contains_key("b.png"), "it is still the add-on's: the next push asks again");
    // unhidden, the same push deletes it: the file is the one that was sent
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().hidden = false;
    let after = w.go();
    assert_eq!((count(&after, "attachments deleted"), count(&after, "refused")), (1, 0), "{after:?}");
    assert!(!w.host.xwiki.pages["Docs.Note"].attachments.contains_key("b.png"));
}

// spec: XWIKI-063, XWIKI-171
#[test]
fn xwiki_063_on_a_hidden_page_whose_answer_has_the_files_a_file_no_note_shows_is_deleted_when_it_is_the_one_that_was_sent() {
    let mut w = pushed_then_hidden("xwiki-1413-delete-known", &["a.png", "b.png"]);
    with_picture(&mut w, &["a.png"]);
    let r = w.go();
    assert_eq!((count(&r, "attachments deleted"), count(&r, "failed"), count(&r, "refused")), (1, 0, 0), "{r:?}");
    assert!(!w.host.xwiki.pages["Docs.Note"].attachments.contains_key("b.png"));
    // one that somebody replaced is kept, as on a page that is not hidden
    let mut w = pushed_then_hidden("xwiki-1413-replaced-known", &["a.png", "b.png"]);
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.get_mut("b.png").unwrap().minor += 1;
    with_picture(&mut w, &["a.png"]);
    let r = w.go();
    assert_eq!(count(&r, "attachments deleted"), 0, "{r:?}");
    assert!(w.host.xwiki.pages["Docs.Note"].attachments.contains_key("b.png"));
}

// spec: XWIKI-063, XWIKI-141, XWIKI-171, #1413
#[test]
fn xwiki_063_a_file_a_hidden_page_answers_404_for_is_forgotten_and_one_that_cannot_be_asked_for_is_kept() {
    let mut w = pushed_then_hidden("xwiki-1413-forget", &["a.png", "b.png"]);
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.remove("b.png");
    with_picture(&mut w, &["a.png"]);
    let r = w.go();
    assert_eq!((count(&r, "attachments deleted"), count(&r, "failed")), (0, 0), "{r:?}");
    assert!(!w.state().pages["Docs.Note.WebHome"].attachments.contains_key("b.png"), "gone: forgotten");
    // another file: the server (an older one) answers 500 for it, so nothing is known and nothing is deleted
    let mut w = pushed_then_hidden_on_an_old_server("xwiki-1413-kept", &["a.png", "b.png"]);
    w.host.xwiki.attachment_get_status = Some(500);
    with_picture(&mut w, &["a.png"]);
    let r = w.go();
    assert_eq!(count(&r, "attachments deleted"), 0, "{r:?}");
    assert!(w.host.xwiki.pages["Docs.Note"].attachments.contains_key("b.png"));
    assert!(w.state().pages["Docs.Note.WebHome"].attachments.contains_key("b.png"));
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("not deleted") && l.contains("could not be asked")), "{:?}", r.lines);
}

// spec: XWIKI-142, XWIKI-171, #1413
#[test]
fn xwiki_142_a_refusal_on_a_hidden_page_does_not_say_its_files_were_deleted() {
    let mut w = pushed_then_hidden("xwiki-1413-refusal", &["a.png", "b.png"]);
    let page = w.host.xwiki.pages.get_mut("Docs.Note").unwrap();
    page.minor += 1;
    page.content = "another text".into();
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "{r:?}");
    assert!(!r.lines.iter().any(|l| l.text.contains("was deleted in the XWiki")), "{:?}", r.lines);
    // a file that really is gone is still said
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.remove("b.png");
    let r = w.go();
    assert!(r.lines.iter().any(|l| l.text.contains("b.png was deleted in the XWiki") && !l.text.contains("a.png")), "{:?}", r.lines);
}

// spec: XWIKI-166, XWIKI-171, #1413
#[test]
fn xwiki_166_a_hidden_page_whose_only_change_is_a_version_is_taken_over_when_the_answer_has_its_files_and_refused_when_it_has_not() {
    // hiding a page is a version of it: with the files of the answer that has the version, the page is untouched and nothing is sent
    let mut w = pushed_then_hidden("xwiki-1413-takeover", &["a.png"]);
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().bump("xwiki:XWiki.ada");
    let puts = w.put_count();
    let r = w.go();
    assert_eq!((count(&r, "refused"), count(&r, "unchanged")), (0, 1), "{r:?}");
    assert_eq!(w.put_count(), puts);
    assert_eq!(w.state().pages["Docs.Note.WebHome"].version, w.host.xwiki.pages["Docs.Note"].version());
    // a file that a colleague added is seen there too
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.insert("theirs.pdf".into(), Default::default());
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().bump("xwiki:XWiki.ada");
    assert_eq!(count(&w.go(), "refused"), 1);
    // an older server lists nothing of a hidden page: what it does not list cannot be told, so the page is refused
    let mut w = pushed_then_hidden_on_an_old_server("xwiki-1413-takeover-old", &["a.png"]);
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().bump("xwiki:XWiki.ada");
    let puts = w.put_count();
    let r = w.go();
    assert_eq!((count(&r, "refused"), count(&r, "unchanged")), (1, 0), "{r:?}");
    assert_eq!(w.put_count(), puts);
}

// spec: XWIKI-064, XWIKI-171, #1413
#[test]
fn xwiki_064_the_version_of_a_file_of_a_hidden_page_is_stored_from_the_answer_and_an_old_one_is_dropped_when_the_server_does_not_list_it() {
    for old_server in [false, true] {
        let mut w = world(&format!("xwiki-1413-versions-{old_server}"));
        with_picture(&mut w, &["a.png"]);
        w.go();
        assert!(w.state().pages["Docs.Note.WebHome"].attachment_versions.contains_key("a.png"));
        // hidden now, and the file changes: it is sent again
        w.host.xwiki.pages.get_mut("Docs.Note").unwrap().hidden = true;
        w.host.xwiki.no_attachments_param = old_server;
        w.host.contents.insert(("a.png".into(), None), b"NEW".to_vec());
        for e in w.host.entries.iter_mut().filter(|e| e.key == "a.png") {
            e.sha256 = hex(b"NEW");
            e.size = 3;
        }
        let r = w.go();
        assert_eq!(count(&r, "attachments sent"), 1, "{r:?}");
        let stored = w.state().pages["Docs.Note.WebHome"].attachment_versions.get("a.png").cloned();
        if old_server {
            assert_eq!(stored, None, "an old version must not stand for the new file when the server does not list it");
        } else {
            assert_eq!(stored, Some(format!("1.{}", w.host.xwiki.pages["Docs.Note"].attachments["a.png"].minor)), "the version of the answer that lists the files of a hidden page");
        }
    }
}

/// What 0.9.0 sent for a note with a comment: the comment as text of the page (a `%%` one over two lines, an HTML one over two lines).
fn commented_doc(title: &str) -> Doc {
    let text = |t: &str| I::Text { text: t.into() };
    let content = vec![text("keep %%SECRET"), I::SoftBreak, text("SECRET%% mid <!-- SECRET"), I::SoftBreak, text("SECRET --> end")];
    Doc { title: Some(title.into()), blocks: vec![B::Paragraph { content }], ..Doc::default() }
}

fn said_before(r: &SinkResult) -> Vec<String> {
    lines(r, LineLevel::Warn).into_iter().filter(|l| l.contains("private comment")).collect()
}

// spec: XWIKI-190
#[test]
fn xwiki_190_a_page_that_holds_a_comment_sent_before_is_updated_and_the_line_names_the_note_never_the_text() {
    let mut w = world("xwiki-push-comment-before");
    w.host.note("Guide.md", &text_doc("Guide", "same"));
    w.host.note("Clean.md", &commented_doc("Clean"));
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    assert!(w.host.xwiki.pages["Docs.Clean"].content.contains("%%SECRET") && w.host.xwiki.pages["Docs.Clean"].content.contains("<!~-~- SECRET"), "{}", w.host.xwiki.pages["Docs.Clean"].content);
    // after the fix the same notes give these trees: the comments are gone, so the text of the page changed although the note did not
    w.host.entries.clear();
    w.host.note("Guide.md", &text_doc("Guide", "same"));
    w.host.note("Clean.md", &text_doc("Clean", "keep mid end"));
    let dry = w.dry();
    let before = said_before(&dry);
    assert_eq!(before.len(), 1, "{:?}", dry.lines);
    assert!(before[0].starts_with("Clean.md: a private comment was sent before: this push would take it off the page") && before[0].contains("history"), "{}", before[0]);
    let real = w.go();
    assert_eq!((count(&real, "changed"), count(&real, "unchanged")), (1, 1), "an unchanged note is an update when its page text changed: {real:?}");
    let said = said_before(&real);
    assert_eq!(said.len(), 1, "{:?}", real.lines);
    assert!(said[0].starts_with("Clean.md: a private comment was sent before: this push takes it off the page") && said[0].contains("keeps it in the history"), "{}", said[0]);
    assert_eq!(w.host.xwiki.pages["Docs.Clean"].content, "keep mid end");
    for r in [&dry, &real] {
        assert!(r.lines.iter().all(|l| !l.text.contains("SECRET")) && !r.summary.contains("SECRET"), "{r:?}");
    }
    // the page no longer shows a comment: the next push says nothing
    assert!(said_before(&w.go()).is_empty());
}

// spec: XWIKI-190
#[test]
fn xwiki_190_a_refused_page_says_its_text_looks_like_a_comment_that_an_earlier_push_may_have_sent() {
    let mut w = world("xwiki-push-comment-refused");
    w.host.note("A.md", &commented_doc("A"));
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    w.host.xwiki.pages.get_mut("Docs.A").unwrap().minor += 1;
    w.host.xwiki.pages.get_mut("Docs.A").unwrap().author = "xwiki:XWiki.ada".into();
    w.host.entries.clear();
    w.host.note("A.md", &text_doc("A", "keep mid end"));
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "{r:?}");
    let said = said_before(&r);
    assert_eq!(said.len(), 1, "{:?}", r.lines);
    assert!(said[0].starts_with("A.md: ") && said[0].contains("looks like a private comment") && said[0].contains("if an earlier push sent it") && !said[0].contains("SECRET"), "{}", said[0]);
}

// spec: XWIKI-190
#[test]
fn xwiki_190_a_percent_sign_in_code_and_a_clean_page_say_nothing() {
    let mut w = world("xwiki-push-comment-none");
    let code = Doc { title: Some("Code".into()), blocks: vec![B::Code { language: String::new(), text: "a %% b %% c\n<!-- d -->".into() }, B::Paragraph { content: vec![I::Code { text: "%%x%% <!-- y -->".into() }] }], ..Doc::default() };
    w.host.note("Code.md", &code);
    w.host.note("Clean.md", &text_doc("Clean", "plain"));
    assert!(said_before(&w.go()).is_empty());
    w.host.entries.clear();
    w.host.note("Code.md", &Doc { title: Some("Code".into()), blocks: vec![B::Paragraph { content: vec![I::Text { text: "now text".into() }] }], ..Doc::default() });
    w.host.note("Clean.md", &text_doc("Clean", "plain changed"));
    let r = w.go();
    assert_eq!(count(&r, "changed"), 2, "{r:?}");
    assert!(said_before(&r).is_empty(), "{:?}", r.lines);
}

// spec: XWIKI-190
#[test]
fn xwiki_190_a_comment_only_in_the_title_of_a_page_is_told_and_the_page_is_updated() {
    let mut w = world("xwiki-push-comment-title");
    w.host.note("T.md", &text_doc("Head %%SECRET%% and <!-- SECRET -->", "same body"));
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    assert!(w.host.xwiki.pages["Docs.T"].title.contains("%%SECRET%%"), "{}", w.host.xwiki.pages["Docs.T"].title);
    w.host.entries.clear();
    w.host.note("T.md", &text_doc("Head and", "same body"));
    let r = w.go();
    assert_eq!(count(&r, "changed"), 1, "{r:?}");
    let said = said_before(&r);
    assert_eq!(said.len(), 1, "{:?}", r.lines);
    assert!(said[0].starts_with("T.md: a private comment was sent before: this push takes it off the page"), "{}", said[0]);
    assert!(r.lines.iter().all(|l| !l.text.contains("SECRET")), "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.T"].title, "Head and");
}
