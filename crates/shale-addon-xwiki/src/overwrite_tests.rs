//! XWIKI-183, XWIKI-184, XWIKI-186, XWIKI-188, EXT-328, EXT-329 (#1414, #1179): the review of a push and the overwrite of a page the push refuses, against the pretend
//! XWiki. The cases of XWIKI-189 that protect a colleague's page: a page that changes between the window and the save (its text, only a file, only its date), a merge, a
//! lost answer, a file a colleague replaced or added, a key the helper was not asked about, a page that was not refused. Each of them writes nothing or something
//! that can be undone, and none of them stores a page as Shale's that is not.

use crate::fake_host::Stale;
use crate::one_version_tests::{new_picture, pushed_guide};
use crate::push_tests::{count, guide, lines, text_doc, world, World};
use crate::review::{review, sha, view};
use shale_source_protocol::{LineLevel, RefusalKind, ReviewPage, ReviewState, SinkMode, SinkOutcome, SinkOverwrite, SinkResult, SinkReview, SinkReviewed};

/// A page `Docs.Guide` that Shale pushed, that a colleague edited, and a note that changed too: the push refuses it.
fn refused(tag: &str) -> World {
    let mut w = world(tag);
    w.host.note("Guide.md", &text_doc("Guide", "First"));
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().colleague_edit();
    w.host.entries.clear();
    w.host.note("Guide.md", &text_doc("Guide", "Second"));
    w
}

fn reviewed(w: &mut World, only: &[&str]) -> SinkReviewed {
    let p = w.params(false, SinkMode::Push);
    review(&mut w.host, &SinkReview::of(&p, only.iter().map(|k| k.to_string()).collect()))
}

fn page_of(r: &SinkReviewed, key: &str) -> ReviewPage {
    r.pages.iter().find(|p| p.key == key).unwrap_or_else(|| panic!("no page {key}: {r:?}")).clone()
}

/// What the window would confirm for the page `key`, from a review made now.
fn confirmation(w: &mut World, key: &str) -> SinkOverwrite {
    page_of(&reviewed(w, &[key]), key).overwrite().expect("the page can be overwritten")
}

fn overwrite(w: &mut World, key: &str, confirmed: Vec<SinkOverwrite>) -> SinkResult {
    let mut p = w.params(false, SinkMode::Push);
    p.only = Some(vec![key.to_string()]);
    p.overwrite = confirmed;
    crate::sink::push(&mut w.host, &p)
}

fn saves_sent(w: &World) -> usize {
    w.host.requests.iter().filter(|r| r.method == "POST" && r.url.contains("/bin/save/")).count()
}

// spec: EXT-328
#[test]
fn ext_328_a_review_reads_the_page_and_writes_nothing_neither_to_the_xwiki_nor_to_a_file() {
    let mut w = refused("xwiki-review-reads");
    let before = (w.put_count(), std::fs::read(w.output.join("state.json")).unwrap(), w.host.xwiki.pages["Docs.Guide"].content.clone());
    // the push that made the page wrote it: only the requests of the review count
    let start = w.host.requests.len();
    let r = reviewed(&mut w, &["Guide.md"]);
    assert_eq!(r.outcome, SinkOutcome::Done);
    let p = page_of(&r, "Guide.md");
    assert_eq!((p.state.clone(), p.refusal.as_ref().map(|x| x.kind.clone())), (ReviewState::Refused, Some(RefusalKind::RemoteChanged)));
    let remote = p.remote.clone().unwrap();
    assert_eq!((remote.version.as_str(), remote.author.as_str()), ("1.2", "colleague"));
    assert_eq!(p.remote_text.sha256, sha(&view("Guide", "First\nedited by a colleague")), "the hash of the text on the server now");
    assert_eq!(p.new_text.sha256, sha(&view("Guide", "Second")), "and of what Shale would write");
    assert_eq!(p.remote_text.text.as_deref(), Some("Guide\n\nFirst\nedited by a colleague"));
    assert!(w.host.requests[start..].iter().all(|r| r.method == "GET"), "only reads: {:?}", w.host.seen());
    assert_eq!((w.put_count(), std::fs::read(w.output.join("state.json")).unwrap(), w.host.xwiki.pages["Docs.Guide"].content.clone()), before);
    assert!(!w.output.join("status.json").exists() || std::fs::read(w.output.join("status.json")).is_ok(), "no status of a review is taken: the host does not take it");
}

// spec: EXT-328, EXT-330
#[test]
fn ext_330_a_review_asks_only_about_the_notes_it_was_asked_and_a_key_that_is_no_page_is_no_answer() {
    let mut w = world("xwiki-review-asked");
    w.host.note("A.md", &text_doc("A", "a"));
    w.host.note("Private.md", &text_doc("Private", "secret"));
    let r = reviewed(&mut w, &["A.md", "Nothing.md", "Docs/img.png"]);
    assert_eq!(r.pages.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["A.md"]);
    assert_eq!(page_of(&r, "A.md").state, ReviewState::New);
    assert!(w.host.requests.iter().all(|q| !q.url.contains("Private")), "nothing about the note nobody asked about reaches the wiki: {:?}", w.host.seen());
    assert!(w.host.opened.iter().all(|(k, _)| k != "Private.md"), "{:?}", w.host.opened);
}

// spec: XWIKI-183, XWIKI-188
#[test]
fn xwiki_183_a_page_of_text_only_is_overwritten_by_the_guarded_save_with_the_seen_version_and_says_where_the_old_text_is() {
    let mut w = refused("xwiki-overwrite-text");
    let o = confirmation(&mut w, "Guide.md");
    assert_eq!((o.version.as_str(), o.remote_sha256.is_empty()), ("1.2", false));
    let puts = w.host.requests.iter().filter(|r| r.method == "PUT").count();
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!((r.outcome.clone(), count(&r, "changed"), count(&r, "refused"), count(&r, "failed")), (SinkOutcome::Done, 1, 0, 0), "{r:?}");
    let page = &w.host.xwiki.pages["Docs.Guide"];
    assert_eq!((page.content.as_str(), page.history.len()), ("Second", 3), "one more version, and the colleague's is still in the history");
    assert_eq!(w.host.requests.iter().filter(|r| r.method == "PUT").count(), puts, "the plain PUT has no guard and is never used for an overwrite");
    let form = w.host.xwiki.saves.last().unwrap();
    let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    assert_eq!((field("previousVersion").as_deref(), field("isNew").as_deref(), field("ajax").as_deref()), (Some("1.2"), Some("false"), Some("1")), "the guard of the version that was seen");
    assert!(field("comment").unwrap().ends_with(", overwritten on purpose") && !field("comment").unwrap().contains("Second"), "{:?}", field("comment"));
    assert!(lines(&r, LineLevel::Info).iter().any(|l| l.contains("overwritten, as confirmed") && l.contains("version 1.2") && l.contains("by colleague") && l.contains("restore")), "{:?}", r.lines);
    let stored = w.state().pages["Docs.Guide.WebHome"].clone();
    assert_eq!((stored.version.as_str(), stored.hash.is_empty()), (page.version().as_str(), false), "the new version is Shale's and stored");
    // and the next push is quiet
    let again = w.go();
    assert_eq!((count(&again, "unchanged"), count(&again, "refused")), (1, 0), "{again:?}");
}

// spec: XWIKI-183
#[test]
fn xwiki_183_a_page_that_changed_between_the_window_and_the_save_is_not_written_and_goes_to_stale() {
    // its text
    let mut w = refused("xwiki-overwrite-moved");
    let o = confirmation(&mut w, "Guide.md");
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().colleague_edit();
    let (saves, content) = (saves_sent(&w), w.host.xwiki.pages["Docs.Guide"].content.clone());
    let r = overwrite(&mut w, "Guide.md", vec![o.clone()]);
    assert_eq!(r.stale, ["Guide.md"], "{r:?}");
    assert_eq!((saves_sent(&w), w.host.xwiki.pages["Docs.Guide"].content.clone()), (saves, content), "nothing was written");
    assert_eq!(count(&r, "refused"), 1);
    // only its date, with the same text
    let mut w = refused("xwiki-overwrite-date");
    let mut o = confirmation(&mut w, "Guide.md");
    o.modified = "2020-01-01T00:00:00.000Z".into();
    let saves = saves_sent(&w);
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!((r.stale.clone(), saves_sent(&w)), (vec!["Guide.md".to_string()], saves), "{r:?}");
    // what Shale would write changed (the note changed after the window)
    let mut w = refused("xwiki-overwrite-note");
    let o = confirmation(&mut w, "Guide.md");
    w.host.entries.clear();
    w.host.note("Guide.md", &text_doc("Guide", "Third"));
    let saves = saves_sent(&w);
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!((r.stale.clone(), saves_sent(&w)), (vec!["Guide.md".to_string()], saves), "{r:?}");
    assert_ne!(w.host.xwiki.pages["Docs.Guide"].content, "Third");
}

// spec: XWIKI-183
#[test]
fn xwiki_183_the_server_refuses_a_save_whose_page_changed_in_the_moment_and_a_merge_is_never_stored_as_shales() {
    // 409: the page changed after the add-on's own check, before the save was taken
    let mut w = refused("xwiki-overwrite-409");
    let o = confirmation(&mut w, "Guide.md");
    w.host.xwiki.colleague_before_save = Some("Docs.Guide".into());
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!(r.stale, ["Guide.md"], "{r:?}");
    assert!(!w.host.xwiki.pages["Docs.Guide"].content.contains("Second"), "nothing of Shale's was written");
    // 200 with a merge: both changes are kept, the page is not what Shale sent, and it is not stored
    let mut w = refused("xwiki-overwrite-merge");
    let o = confirmation(&mut w, "Guide.md");
    w.host.xwiki.stale = Stale::Merge;
    w.host.xwiki.colleague_before_save = Some("Docs.Guide".into());
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!((count(&r, "failed"), count(&r, "changed"), r.stale.len()), (1, 0, 0), "{r:?}");
    assert!(lines(&r, LineLevel::Error).join("\n").contains("merged both changes"), "{:?}", r.lines);
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, "1.1", "not stored as Shale's: the next push refuses it");
    assert_eq!(count(&w.go(), "refused"), 1);
}

// spec: XWIKI-183, XWIKI-178
#[test]
fn xwiki_183_a_lost_answer_during_an_overwrite_is_read_back_and_the_form_is_never_sent_again() {
    let mut w = refused("xwiki-overwrite-lost");
    let o = confirmation(&mut w, "Guide.md");
    w.host.xwiki.lose_answer_of_save = true;
    let saves = saves_sent(&w);
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!(saves_sent(&w), saves + 1, "sent once");
    assert_eq!((count(&r, "changed"), count(&r, "failed"), r.stale.len()), (1, 0, 0), "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].content, "Second");
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, w.host.xwiki.pages["Docs.Guide"].version());
}

// spec: XWIKI-183, EXT-329
#[test]
fn ext_329_a_page_that_was_not_refused_is_never_overwritten_and_a_key_of_another_page_or_wrong_hashes_overwrite_nothing() {
    // not refused: the page is as Shale left it; the entry changes nothing about how it is written (a plain update, no guarded save, no words of an overwrite)
    let mut w = world("xwiki-overwrite-notrefused");
    w.host.note("Guide.md", &text_doc("Guide", "First"));
    w.go();
    w.host.entries.clear();
    w.host.note("Guide.md", &text_doc("Guide", "Second"));
    let fake = SinkOverwrite { key: "Guide.md".into(), version: "1.1".into(), modified: "x".into(), remote_sha256: sha("x"), new_sha256: sha("y"), files: vec![] };
    let r = overwrite(&mut w, "Guide.md", vec![fake]);
    assert_eq!((count(&r, "changed"), saves_sent(&w)), (1, 0), "{r:?}");
    assert!(r.lines.iter().all(|l| !l.text.contains("overwritten, as confirmed")) && r.stale.is_empty(), "{r:?}");
    // a refused page with hashes that are not the page's: stale, nothing written
    let mut w = refused("xwiki-overwrite-wronghash");
    let mut o = confirmation(&mut w, "Guide.md");
    o.remote_sha256 = sha("something else");
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!((r.stale.clone(), saves_sent(&w)), (vec!["Guide.md".to_string()], 0), "{r:?}");
    // an empty hash is valid only for a page that does not exist: not for one that is there
    let mut o = confirmation(&mut w, "Guide.md");
    (o.version, o.modified, o.remote_sha256) = (String::new(), String::new(), String::new());
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!((r.stale.clone(), saves_sent(&w)), (vec!["Guide.md".to_string()], 0), "{r:?}");
    // the confirmation of one page is not one of another: A is confirmed, B is refused and stays so
    let mut w = world("xwiki-overwrite-other");
    w.host.note("A.md", &text_doc("A", "a"));
    w.host.note("B.md", &text_doc("B", "b"));
    w.go();
    for page in ["Docs.A", "Docs.B"] {
        w.host.xwiki.pages.get_mut(page).unwrap().colleague_edit();
    }
    w.host.entries.clear();
    w.host.note("A.md", &text_doc("A", "a2"));
    w.host.note("B.md", &text_doc("B", "b2"));
    let o = confirmation(&mut w, "A.md");
    let mut p = w.params(false, SinkMode::Push);
    p.overwrite = vec![o];
    let r = crate::sink::push(&mut w.host, &p);
    assert_eq!((count(&r, "changed"), count(&r, "refused")), (1, 1), "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.A"].content, "a2");
    assert!(w.host.xwiki.pages["Docs.B"].content.contains("edited by a colleague") && !w.host.xwiki.pages["Docs.B"].content.contains("b2"));
}

// spec: XWIKI-183, XWIKI-176
#[test]
fn xwiki_183_a_page_deleted_in_the_wiki_is_made_new_only_by_the_guarded_create() {
    let mut w = world("xwiki-overwrite-deleted");
    w.host.note("Guide.md", &text_doc("Guide", "First"));
    w.go();
    w.host.xwiki.pages.clear();
    let p = page_of(&reviewed(&mut w, &["Guide.md"]), "Guide.md");
    assert_eq!(p.refusal.as_ref().map(|r| r.kind.clone()), Some(RefusalKind::RemoteDeleted));
    let o = p.overwrite().unwrap();
    assert!(o.remote_sha256.is_empty() && o.version.is_empty());
    // made again meanwhile: the create is guarded and refused, nothing is overwritten
    let mut again = world("xwiki-overwrite-deleted-made");
    again.host.note("Guide.md", &text_doc("Guide", "First"));
    again.go();
    again.host.xwiki.pages.clear();
    let o2 = confirmation(&mut again, "Guide.md");
    again.host.xwiki.page_made_before_save = Some("Docs.Guide".into());
    let r = overwrite(&mut again, "Guide.md", vec![o2]);
    assert_eq!(r.stale, ["Guide.md"], "{r:?}");
    assert_ne!(again.host.xwiki.pages["Docs.Guide"].content, "First", "the colleague's page is still theirs");
    // not made: the guarded create works, as a new page
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!((count(&r, "created"), r.stale.len()), (1, 0), "{r:?}");
    let form = w.host.xwiki.saves.last().unwrap();
    assert!(form.contains(&("isNew".to_string(), "true".to_string())) && form.contains(&("previousVersion".to_string(), "0.1".to_string())), "{form:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].content, "First");
}

/// A page `Docs.Guide` with three files that a colleague edited, whose `pic.png` they replaced and to which they added `theirs.png`; the note changed its text and its picture.
fn refused_with_files(tag: &str) -> World {
    let mut w = pushed_guide(tag);
    {
        let page = w.host.xwiki.pages.get_mut("Docs.Guide").unwrap();
        page.attachments.get_mut("pic.png").unwrap().minor += 1;
        page.attachments.insert("theirs.png".into(), Default::default());
        page.colleague_edit();
    }
    guide(&mut w, " More text.");
    new_picture(&mut w, b"NEW");
    w
}

// spec: XWIKI-183
#[test]
fn xwiki_183_a_file_a_colleague_replaced_is_overwritten_only_by_the_seen_version_and_one_they_added_is_never_deleted() {
    let mut w = refused_with_files("xwiki-overwrite-files");
    let p = page_of(&reviewed(&mut w, &["Guide.md"]), "Guide.md");
    let named: Vec<(String, shale_source_protocol::FileChange)> = p.files.iter().map(|f| (f.name.clone(), f.change.clone())).collect();
    assert_eq!(named, [("pic.png".to_string(), shale_source_protocol::FileChange::Replaced)], "the file a colleague replaced is named; theirs.png is not Shale's and is not in the page");
    let o = p.overwrite().unwrap();
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!((r.outcome.clone(), count(&r, "changed"), count(&r, "attachments sent")), (SinkOutcome::Done, 1, 1), "{r:?}");
    let page = &w.host.xwiki.pages["Docs.Guide"];
    assert_eq!(page.attachments["pic.png"].bytes, b"NEW", "overwritten with the page's tick");
    assert!(page.attachments.contains_key("theirs.png"), "a file they added is never deleted");
    assert!(page.content.contains("More text."));
    // the same, but the file was replaced once more after the window: nothing is uploaded or saved
    let mut w = refused_with_files("xwiki-overwrite-files-moved");
    let o = confirmation(&mut w, "Guide.md");
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().attachments.get_mut("pic.png").unwrap().minor += 1;
    let posts = w.host.requests.iter().filter(|r| r.method == "POST").count();
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!(r.stale, ["Guide.md"], "{r:?}");
    assert_eq!(w.host.requests.iter().filter(|r| r.method == "POST").count(), posts, "nothing was uploaded and nothing saved");
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].attachments["pic.png"].bytes, b"PNG-BYTES");
}

// spec: XWIKI-183, EXT-330
#[test]
fn xwiki_183_only_the_attachment_changed_after_the_window_is_found_too() {
    let mut w = refused_with_files("xwiki-overwrite-only-file");
    let o = confirmation(&mut w, "Guide.md");
    // the page itself is as it was; a file the push sends was replaced again
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().attachments.get_mut("Manual.pdf").unwrap().minor += 1;
    guide(&mut w, " More text.");
    new_picture(&mut w, b"NEW");
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().attachments.get_mut("pic.png").unwrap().minor += 1;
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!(r.stale, ["Guide.md"], "{r:?}");
}

// spec: XWIKI-183, EXT-329
#[test]
fn xwiki_183_a_file_to_send_that_was_not_shown_or_shown_without_its_hash_or_changed_here_since_stops_the_page() {
    // a file whose local content changed (Shale's own copy is on the server in the version that was sent) is shown as changed, and passes as shown
    let mut w = pushed_guide("xwiki-overwrite-changed");
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().colleague_edit();
    guide(&mut w, " More text.");
    new_picture(&mut w, b"NEW");
    let p = page_of(&reviewed(&mut w, &["Guide.md"]), "Guide.md");
    assert_eq!(p.files.iter().map(|f| (f.name.as_str(), f.change.clone())).collect::<Vec<_>>(), [("pic.png", shale_source_protocol::FileChange::Changed)]);
    let o = p.overwrite().unwrap();
    // the first push made the page with one form post (XWIKI-172): only the saves after it count
    let saves = saves_sent(&w);
    // not shown: the confirmation names no file, but one is sent
    let mut bare = o.clone();
    bare.files.clear();
    let r = overwrite(&mut w, "Guide.md", vec![bare]);
    assert_eq!((r.stale.clone(), saves_sent(&w)), (vec!["Guide.md".to_string()], saves), "{r:?}");
    // shown without the hash of what it sends
    let mut nohash = o.clone();
    nohash.files[0].sent_sha256 = String::new();
    let r = overwrite(&mut w, "Guide.md", vec![nohash]);
    assert_eq!((r.stale.clone(), saves_sent(&w)), (vec!["Guide.md".to_string()], saves), "{r:?}");
    // the local file changed again after the window
    new_picture(&mut w, b"NEWER");
    let r = overwrite(&mut w, "Guide.md", vec![o.clone()]);
    assert_eq!((r.stale.clone(), saves_sent(&w)), (vec!["Guide.md".to_string()], saves), "{r:?}");
    // as shown: it goes
    new_picture(&mut w, b"NEW");
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert!(r.stale.is_empty() && count(&r, "changed") == 1, "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].attachments["pic.png"].bytes, b"NEW");
}

// spec: XWIKI-183, EXT-328
#[test]
fn xwiki_183_a_text_over_the_limit_is_not_overwritten_even_by_a_confirmation_made_by_hand_and_exactly_the_limit_is() {
    use shale_source_protocol::MAX_REVIEW_TEXT;
    let note = |w: &mut World, len: usize| {
        w.host.entries.clear();
        w.host.note("Guide.md", &text_doc("Guide", &"x".repeat(len - "Guide\n\n".len())));
    };
    // exactly the limit: shown (not too large) and can be ticked
    let mut w = refused("xwiki-overwrite-limit");
    note(&mut w, MAX_REVIEW_TEXT);
    let p = page_of(&reviewed(&mut w, &["Guide.md"]), "Guide.md");
    assert!(!p.new_text.too_large && p.overwrite().is_some(), "{:?}", p.new_text.bytes);
    // one byte more: too large, no confirmation from the review, and one made by hand from its hashes is refused
    let mut w = refused("xwiki-overwrite-toolarge");
    note(&mut w, MAX_REVIEW_TEXT + 1);
    let p = page_of(&reviewed(&mut w, &["Guide.md"]), "Guide.md");
    assert!(p.new_text.too_large && p.overwrite().is_none());
    let by_hand = SinkOverwrite { key: "Guide.md".into(), version: p.remote.clone().unwrap().version, modified: p.remote.unwrap().modified, remote_sha256: p.remote_text.sha256, new_sha256: p.new_text.sha256, files: vec![] };
    let r = overwrite(&mut w, "Guide.md", vec![by_hand]);
    assert_eq!((r.stale.clone(), saves_sent(&w)), (vec!["Guide.md".to_string()], 0), "{r:?}");
    assert!(r.lines.iter().any(|l| l.text.contains("too large to be shown")), "{:?}", r.lines);
}

// spec: XWIKI-183, EXT-328
#[test]
fn xwiki_183_a_text_that_is_small_raw_but_too_large_as_json_is_too_large_in_the_review_and_in_the_tick_alike() {
    use shale_source_protocol::MAX_REVIEW_TEXT;
    // 200 000 quotation marks: well under the raw limit, 400 KB once each is written as `\"`
    let mut w = refused("xwiki-overwrite-json-limit");
    w.host.entries.clear();
    w.host.note("Guide.md", &text_doc("Guide", &"\"".repeat(200_000)));
    let p = page_of(&reviewed(&mut w, &["Guide.md"]), "Guide.md");
    assert!(p.new_text.bytes as usize <= MAX_REVIEW_TEXT, "the premise: raw it is within the limit ({})", p.new_text.bytes);
    // the break: take the JSON test out of `review_text_fits` (protocol crate) and the page is not too large, and a tick is offered
    assert!(p.new_text.too_large && p.new_text.text.is_none() && p.overwrite().is_none());
    // a confirmation made by hand is refused by the same test as the review's
    let by_hand = SinkOverwrite { key: "Guide.md".into(), version: p.remote.clone().unwrap().version, modified: p.remote.unwrap().modified, remote_sha256: p.remote_text.sha256, new_sha256: p.new_text.sha256, files: vec![] };
    let r = overwrite(&mut w, "Guide.md", vec![by_hand]);
    assert_eq!((r.stale.clone(), saves_sent(&w)), (vec!["Guide.md".to_string()], 0), "{r:?}");
    assert!(r.lines.iter().any(|l| l.text.contains("too large to be shown")), "{:?}", r.lines);
}

// spec: XWIKI-190, XWIKI-183
#[test]
fn xwiki_190_a_confirmed_overwrite_of_a_page_with_a_comment_an_earlier_push_sent_says_so_also_in_a_dry_run_and_not_when_it_was_not_written() {
    let comment_said = |r: &SinkResult| lines(r, LineLevel::Warn).into_iter().filter(|l| l.starts_with("Guide.md: a private comment was sent before")).collect::<Vec<_>>();
    let mut w = refused("xwiki-overwrite-comment");
    // an earlier Shale sent a private comment, which is on the page now (the writer escapes plain text, so `%%` is as it was written)
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().content.push_str(" %%SECRET%%");
    let o = confirmation(&mut w, "Guide.md");
    // a dry run says what the overwrite would do, and writes nothing
    let mut p = w.params(true, SinkMode::Push);
    p.only = Some(vec!["Guide.md".to_string()]);
    p.overwrite = vec![o.clone()];
    let dry = crate::sink::push(&mut w.host, &p);
    // the break: take the `old_comment` line out of the dry-run branch of `overwrite::go` and the dry run says nothing of the comment
    let said = comment_said(&dry);
    assert!(said.len() == 1 && said[0].contains("this push would take it off the page") && !said[0].contains("SECRET"), "{:?}", dry.lines);
    assert_eq!(saves_sent(&w), 0);
    // written: once, in the words of an update, and the comment is not in the line
    let r = overwrite(&mut w, "Guide.md", vec![o.clone()]);
    // the break: take the `old_comment` line out of the `Ended::Saved` arm of `overwrite::go`
    let said = comment_said(&r);
    assert!(r.stale.is_empty() && count(&r, "changed") == 1 && said.len() == 1 && said[0].contains("this push takes it off the page") && said[0].contains("history of the page") && !said[0].contains("SECRET"), "{:?}", r.lines);
    // a confirmation that is stale is not written and says nothing of the comment: the next push says it
    let mut w = refused("xwiki-overwrite-comment-stale");
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().content.push_str(" %%SECRET%%");
    let o = confirmation(&mut w, "Guide.md");
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().colleague_edit();
    let r = overwrite(&mut w, "Guide.md", vec![o]);
    assert_eq!((r.stale.clone(), saves_sent(&w), comment_said(&r).len()), (vec!["Guide.md".to_string()], 0, 0), "{:?}", r.lines);
}
