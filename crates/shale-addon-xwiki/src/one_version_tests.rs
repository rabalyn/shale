//! XWIKI-172 to XWIKI-178 (#1412): a page and its files are one version. The push of pages with files against the pretend XWiki, which takes the browser's calls
//! (`/bin/get/…` for an upload that is kept until the save, `/bin/save/…` for the form) as the stock 18.4.8 answers them (the probes of #1412), and the pure parts
//! (the upload body, the date of a page, the answer of the save, the address). Everything is counted from the host's record, never timed.

use crate::client::{bin_path, parse_save_answer, Saved};
use crate::fake_host::{hex, modified_ms, Stale};
use crate::moment::editing_version_date;
use crate::multipart;
use crate::names::PageRef;
use crate::push_tests::{count, guide, lines, pictures, with_picture, world, World};
use serde_json::json;
use shale_source_protocol::{HttpRequest, LineLevel, SinkOutcome};

/// The `POST`s whose address has `part`.
fn posts<'a>(w: &'a World, part: &str) -> Vec<&'a HttpRequest> {
    w.host.requests.iter().filter(|r| r.method == "POST" && r.url.contains(part)).collect()
}

/// The values the form number `n` that the server took has for `key`.
fn field(w: &World, n: usize, key: &str) -> Vec<String> {
    w.host.xwiki.saves[n].iter().filter(|(k, _)| k == key).map(|(_, v)| v.clone()).collect()
}

/// Whether the state has an entry for the page: a run that stored nothing leaves no state file at all.
fn stored_page(w: &World, key: &str) -> bool {
    w.output.join("state.json").is_file() && w.state().pages.contains_key(key)
}

/// `guide`'s picture with other bytes, as the plan has them.
pub(crate) fn new_picture(w: &mut World, bytes: &[u8]) {
    w.host.contents.insert(("img/pic.png".into(), None), bytes.to_vec());
    for e in w.host.entries.iter_mut().filter(|e| e.key == "img/pic.png") {
        e.sha256 = hex(bytes);
        e.size = bytes.len() as u64;
    }
}

/// A page `Docs.Guide` pushed once with its three files.
pub(crate) fn pushed_guide(tag: &str) -> World {
    let mut w = world(tag);
    guide(&mut w, "");
    let first = w.go();
    assert_eq!((first.outcome.clone(), count(&first, "created"), count(&first, "attachments sent")), (SinkOutcome::Done, 1, 3), "{first:?}");
    w
}

// spec: XWIKI-172, XWIKI-173, XWIKI-175, XWIKI-176, XWIKI-177
#[test]
fn xwiki_172_a_new_page_with_a_picture_a_file_and_a_diagram_is_one_version_made_by_three_uploads_and_one_form_post() {
    let mut w = world("xwiki-1412-new");
    guide(&mut w, "");
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "created"), count(&r, "attachments sent"), count(&r, "failed"), count(&r, "refused")), (SinkOutcome::Done, 1, 3, 0, 0), "{r:?}");
    let page = &w.host.xwiki.pages["Docs.Guide"];
    assert_eq!(page.history.len(), 1, "the page and its three files are one version: {:?}", page.history);
    assert_eq!(page.attachments.keys().cloned().collect::<Vec<_>>(), ["Manual.pdf", "mermaid-1.png", "pic.png"]);
    assert_eq!((page.attachments["pic.png"].bytes.as_slice(), page.attachments["mermaid-1.png"].bytes.as_slice()), (&b"PNG-BYTES"[..], &b"RENDERED"[..]));
    // no PUT: three uploads that the server keeps, one save, and no redirect followed
    assert!(w.host.requests.iter().all(|r| r.method != "PUT"), "{:?}", w.host.seen());
    let uploads = posts(&w, "/bin/get/Docs/Guide/WebHome?sheet=XWiki.WYSIWYG.FileUploader&outputSyntax=plain&form_token=tok-1&initiator=filetools");
    let saves = posts(&w, "/bin/save/Docs/Guide/WebHome");
    assert_eq!((uploads.len(), saves.len()), (3, 1), "{:?}", w.host.seen());
    assert!(uploads.iter().chain(saves.iter()).all(|r| !r.follow), "a redirect is never followed");
    let temporary = |r: &&HttpRequest| r.headers.iter().any(|h| h.name == "X-XWiki-Temporary-Attachment-Support" && h.value == "true");
    let multipart_type = |r: &&HttpRequest| r.headers.iter().any(|h| h.name == "Content-Type" && h.value.starts_with("multipart/form-data; boundary=----ShaleXWiki"));
    assert!(uploads.iter().all(|r| temporary(r) && multipart_type(r) && r.from_output.as_deref() == Some("upload.part") && r.body.is_none()), "{uploads:?}");
    assert_eq!(w.host.xwiki.parts.iter().map(|p| p.field.as_str()).collect::<Vec<_>>(), ["upload"; 3]);
    // the form of a new page: the guarded create, `isNew=true` with the version 0.1 and the time now, so the server refuses a page that is there; the three names
    assert_eq!(field(&w, 0, "isNew"), ["true"]);
    assert_eq!((field(&w, 0, "ajax"), field(&w, 0, "previousVersion")), (vec!["1".to_string()], vec!["0.1".to_string()]));
    assert!(field(&w, 0, "editingVersionDate")[0].parse::<i64>().is_ok_and(|ms| ms > 1_700_000_000_000), "{:?}", field(&w, 0, "editingVersionDate"));
    assert!(field(&w, 0, "minorEdit").is_empty());
    assert_eq!(field(&w, 0, "syntaxId"), ["xwiki/2.1"]);
    assert_eq!(field(&w, 0, "form_token"), ["tok-1"]);
    let mut named = field(&w, 0, "uploadedFiles");
    named.sort();
    assert_eq!(named, ["Manual.pdf", "mermaid-1.png", "pic.png"]);
    let comment = field(&w, 0, "comment")[0].clone();
    assert!(comment.starts_with("Shale: ") && comment.len() == "Shale: ".len() + 8, "{comment}");
    // the state is the page's one version with the hash and the version of every file
    let stored = w.state().pages["Docs.Guide.WebHome"].clone();
    assert_eq!((stored.version.as_str(), stored.attachments.len(), stored.attachment_versions.len()), ("1.1", 3, 3));
    assert_eq!(stored.attachments["pic.png"], hex(b"PNG-BYTES"));
    // the body of the upload is emptied again, and the next push sends nothing
    assert_eq!(std::fs::metadata(w.output.join("upload.part")).unwrap().len(), 0);
    let writes = w.put_count();
    let again = w.go();
    assert_eq!((count(&again, "unchanged"), count(&again, "attachments sent"), w.put_count()), (1, 0, writes), "{again:?}");
}

// spec: XWIKI-172, XWIKI-173
#[test]
fn xwiki_172_a_changed_page_with_a_changed_file_is_exactly_one_more_version_and_the_save_carries_the_guard() {
    let mut w = pushed_guide("xwiki-1412-update");
    guide(&mut w, " More text.");
    new_picture(&mut w, b"NEW");
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "changed"), count(&r, "attachments sent"), count(&r, "refused")), (SinkOutcome::Done, 1, 1, 0), "{r:?}");
    let page = &w.host.xwiki.pages["Docs.Guide"];
    assert_eq!(page.history.len(), 2, "one more version, not two: {:?}", page.history);
    assert_eq!(page.attachments["pic.png"].bytes, b"NEW");
    assert!(page.content.contains("More text."), "{}", page.content);
    // the form: the four fields together make the server refuse a page that changed meanwhile, and the change is a minor one
    assert_eq!(field(&w, 1, "ajax"), ["1"]);
    assert_eq!(field(&w, 1, "previousVersion"), ["1.1"]);
    assert_eq!(field(&w, 1, "isNew"), ["false"]);
    assert_eq!(field(&w, 1, "minorEdit"), ["1"]);
    assert_eq!(field(&w, 1, "editingVersionDate"), [modified_ms().to_string()], "the date of the page in milliseconds");
    assert_eq!(field(&w, 1, "uploadedFiles"), ["pic.png"], "only the file that changed");
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, page.version());
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].attachments["pic.png"], hex(b"NEW"));
}

// spec: XWIKI-172
#[test]
fn xwiki_172_a_page_whose_text_did_not_change_but_one_file_did_is_one_version_and_not_unchanged() {
    let mut w = pushed_guide("xwiki-1412-same");
    new_picture(&mut w, b"NEW");
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "changed"), count(&r, "unchanged"), count(&r, "attachments sent")), (SinkOutcome::Done, 0, 0, 1), "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].history.len(), 2);
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, "1.2");
    assert!(w.host.requests.iter().all(|r| r.method != "PUT"));
}

// spec: XWIKI-172, XWIKI-006
#[test]
fn xwiki_172_a_page_with_text_only_keeps_its_put_and_a_dry_run_sends_nothing() {
    let mut w = world("xwiki-1412-text");
    w.host.note("A.md", &crate::push_tests::text_doc("A", "a"));
    assert_eq!(count(&w.go(), "created"), 1);
    assert_eq!((w.host.requests.iter().filter(|r| r.method == "PUT").count(), posts(&w, "/bin/").len()), (1, 0));
    let mut w = world("xwiki-1412-dry");
    guide(&mut w, "");
    let dry = w.dry();
    assert_eq!((count(&dry, "created"), count(&dry, "attachments sent")), (1, 3), "{dry:?}");
    assert!(w.host.requests.iter().all(|r| r.method == "GET"), "a dry run sends nothing: {:?}", w.host.seen());
}

// spec: XWIKI-174
#[test]
fn xwiki_174_a_server_that_stores_the_first_upload_at_once_is_found_by_the_history_counted_as_ours_and_the_rest_of_the_run_goes_the_old_way() {
    let mut w = world("xwiki-1412-at-once");
    w.host.xwiki.temporary_support = false;
    pictures(&mut w, &[("A.md", &["a.png"]), ("B.md", &["b.png"])]);
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "created"), count(&r, "attachments sent"), count(&r, "failed"), count(&r, "refused")), (SinkOutcome::Done, 2, 2, 0, 0), "{r:?}");
    // one line of the result, once; one upload only: the second page does not try again
    let said: Vec<String> = lines(&r, LineLevel::Warn).into_iter().filter(|l| l.contains("stores an uploaded file at once")).collect();
    assert_eq!(said.len(), 1, "{:?}", r.lines);
    assert_eq!(posts(&w, "/bin/get/").len(), 1, "{:?}", w.host.seen());
    assert!(posts(&w, "/bin/save/").is_empty(), "no save form was sent");
    // both pages have their files, and the stored versions are the server's: the upload that was stored at once is counted as ours
    for (page, name) in [("Docs.A", "a.png"), ("Docs.B", "b.png")] {
        assert_eq!(w.host.xwiki.pages[page].attachments[name].bytes, name.as_bytes(), "{page}");
        assert_eq!(w.state().pages[&format!("{page}.WebHome")].version, w.host.xwiki.pages[page].version(), "{page}");
    }
    let next = w.go();
    assert_eq!((count(&next, "refused"), count(&next, "unchanged"), count(&next, "attachments sent")), (0, 2, 0), "{next:?}");
}

// spec: XWIKI-174, XWIKI-172
#[test]
fn xwiki_174_a_colleagues_edit_after_the_first_upload_is_no_stored_upload_and_the_page_is_refused_without_a_save() {
    for hook in ["before", "after"] {
        let mut w = pushed_guide(&format!("xwiki-1412-first-{hook}"));
        guide(&mut w, " More text.");
        if hook == "before" {
            w.host.xwiki.colleague_before_upload = Some("Docs.Guide".into());
        } else {
            w.host.xwiki.colleague_after_upload = Some("Docs.Guide".into());
        }
        new_picture(&mut w, b"NEW");
        let saves = w.host.xwiki.saves.len();
        let r = w.go();
        assert_eq!(count(&r, "refused"), 1, "{hook}: {r:?}");
        assert!(r.lines.iter().any(|l| l.level == LineLevel::Error && l.text.contains("while Shale was sending its files")), "{hook}: {:?}", r.lines);
        assert_eq!(w.host.xwiki.saves.len(), saves, "{hook}: no save was sent");
        assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, "1.1", "{hook}: the stored version stays");
        assert_eq!(w.host.xwiki.pages["Docs.Guide"].attachments["pic.png"].bytes, b"PNG-BYTES", "{hook}: the temporary upload is not in the page");
    }
}

// spec: XWIKI-172, XWIKI-173
#[test]
fn xwiki_172_a_colleague_who_edits_the_page_while_the_files_go_up_is_found_right_before_the_save() {
    let mut w = world("xwiki-1412-guard");
    with_picture(&mut w, &["a.png", "b.png"]);
    assert_eq!(count(&w.go(), "created"), 1);
    with_picture(&mut w, &["a.png", "b.png", "c.png"]);
    // the files to send are a.png (changed) and c.png (new); the colleague edits just after the upload of c.png (or of a.png, whichever comes first), before the page
    // is read for the guard
    w.host.xwiki.colleague_after_file = Some(("Docs.Note".into(), "c.png".into()));
    w.host.contents.insert(("a.png".into(), None), b"A2".to_vec());
    for e in w.host.entries.iter_mut().filter(|e| e.key == "a.png") {
        e.sha256 = hex(b"A2");
        e.size = 2;
    }
    let saves = w.host.xwiki.saves.len();
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "{r:?}");
    assert!(r.lines.iter().any(|l| l.text.contains("while Shale was sending its files")), "{:?}", r.lines);
    assert_eq!(w.host.xwiki.saves.len(), saves, "no save was sent");
}

// spec: XWIKI-172
#[test]
fn xwiki_172_a_file_a_colleague_replaced_or_a_file_of_that_name_that_shale_did_not_send_means_refuse_before_anything_is_sent() {
    // replaced: the file has another version than the one Shale stored, the page's own version is still the stored one
    let mut w = pushed_guide("xwiki-1412-replaced");
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().attachments.get_mut("pic.png").unwrap().minor += 1;
    new_picture(&mut w, b"NEW");
    let posts_before = posts(&w, "/bin/").len();
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "{r:?}");
    assert!(r.lines.iter().any(|l| l.text.contains("the file pic.png was replaced in the XWiki")), "{:?}", r.lines);
    assert_eq!(posts(&w, "/bin/").len(), posts_before, "nothing was uploaded or saved");
    // not sent by Shale: the colleague attached b.png, the note now shows one too
    let mut w = world("xwiki-1412-not-ours");
    with_picture(&mut w, &["a.png"]);
    w.go();
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().attachments.insert("b.png".into(), Default::default());
    with_picture(&mut w, &["a.png", "b.png"]);
    let posts_before = posts(&w, "/bin/").len();
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "{r:?}");
    assert!(r.lines.iter().any(|l| l.text.contains("b.png") && l.text.contains("Shale did not send it")), "{:?}", r.lines);
    assert_eq!((posts(&w, "/bin/").len(), w.host.xwiki.pages["Docs.Note"].content.contains("b.png")), (posts_before, false), "nothing was written");
}

// spec: XWIKI-173
#[test]
fn xwiki_173_a_409_is_a_refusal_in_the_words_of_the_old_rule_and_nothing_is_written() {
    let mut w = pushed_guide("xwiki-1412-409");
    guide(&mut w, " More text.");
    new_picture(&mut w, b"NEW");
    w.host.xwiki.colleague_before_save = Some("Docs.Guide".into());
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "refused"), count(&r, "changed")), (SinkOutcome::Partly, 1, 0), "{r:?}");
    assert!(r.lines.iter().any(|l| l.level == LineLevel::Error && l.text.contains("changed in the XWiki since Shale's last push (version 1.2 instead of 1.1")), "{:?}", r.lines);
    let page = &w.host.xwiki.pages["Docs.Guide"];
    assert_eq!((page.attachments["pic.png"].bytes.as_slice(), page.history.len()), (&b"PNG-BYTES"[..], 2), "the colleague's version only");
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, "1.1");
    assert!(w.host.requests.iter().all(|r| r.method != "PUT"), "no second try with the old way");
}

// spec: XWIKI-173
#[test]
fn xwiki_173_a_merge_keeps_both_changes_is_reported_and_is_not_stored_so_the_next_push_refuses() {
    let mut w = pushed_guide("xwiki-1412-merged");
    guide(&mut w, " More text.");
    new_picture(&mut w, b"NEW");
    w.host.xwiki.stale = Stale::Merge;
    w.host.xwiki.colleague_before_save = Some("Docs.Guide".into());
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "failed"), count(&r, "changed")), (SinkOutcome::Partly, 1, 0), "{r:?}");
    let said = lines(&r, LineLevel::Error).join("\n");
    assert!(said.contains("merged both changes") && said.contains("1.3") && said.contains("next push refuses"), "{said}");
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, "1.1", "not stored as Shale's");
    let next = w.go();
    assert_eq!(count(&next, "refused"), 1, "{next:?}");
}

// spec: XWIKI-173, XWIKI-178
#[test]
fn xwiki_178_a_form_the_server_sends_back_to_resubmit_and_a_sign_in_redirect_write_nothing_and_the_page_goes_the_old_way() {
    for (case, login) in [("limit", "basic"), ("limit-cookie", "cookie"), ("sign-in", "basic")] {
        let mut w = world(&format!("xwiki-1412-{case}"));
        w.settings["login"] = json!(login);
        if case.starts_with("limit") {
            w.host.xwiki.form_limit = 0;
        } else {
            w.host.xwiki.login_redirect_on_save = true;
        }
        guide(&mut w, "");
        let r = w.go();
        assert_eq!((r.outcome.clone(), count(&r, "created"), count(&r, "attachments sent"), count(&r, "failed")), (SinkOutcome::Done, 1, 3, 0), "{case}: {r:?}");
        let said = lines(&r, LineLevel::Warn).join("\n");
        assert!(if case.starts_with("limit") { said.contains("send the form again") } else { said.contains("to sign in") }, "{case}: {said}");
        assert_eq!(posts(&w, "/bin/save/").len(), 1, "{case}: the form was sent once, not again");
        assert_eq!(w.host.xwiki.pages["Docs.Guide"].attachments.len(), 3, "{case}");
        assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, w.host.xwiki.pages["Docs.Guide"].version(), "{case}");
    }
}

// spec: XWIKI-178, XWIKI-177
#[test]
fn xwiki_178_a_save_whose_answer_was_lost_is_read_back_and_never_sent_twice() {
    let mut w = pushed_guide("xwiki-1412-lost");
    guide(&mut w, " More text.");
    new_picture(&mut w, b"NEW");
    w.host.xwiki.lose_answer_of_save = true;
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "changed"), count(&r, "attachments sent"), count(&r, "failed")), (SinkOutcome::Done, 1, 1, 0), "{r:?}");
    assert_eq!(w.host.xwiki.saves.len(), 2, "the create and this one: the lost one was not sent again");
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].history.len(), 2);
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, "1.2", "what the read back found is Shale's own version");
}

// spec: XWIKI-177
#[test]
fn xwiki_177_a_session_lost_between_the_upload_and_the_save_saves_the_text_without_its_files_and_they_are_sent_the_old_way_and_said() {
    let mut w = world("xwiki-1412-session");
    w.host.xwiki.lose_session_before_save = true;
    guide(&mut w, "");
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "created"), count(&r, "attachments sent"), count(&r, "failed")), (SinkOutcome::Done, 1, 3, 0), "{r:?}");
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("did not arrive with the save") && l.contains("pic.png")), "{:?}", r.lines);
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].attachments.len(), 3, "every file is there in the end");
    assert_eq!(w.host.requests.iter().filter(|r| r.method == "PUT").count(), 3, "each file by the old way");
    let stored = w.state().pages["Docs.Guide.WebHome"].clone();
    assert_eq!((stored.version, stored.attachments.len()), (w.host.xwiki.pages["Docs.Guide"].version(), 3));
}

// spec: XWIKI-176
#[test]
fn xwiki_176_a_page_that_was_made_meanwhile_is_refused_by_the_guarded_create_and_nothing_of_it_is_overwritten() {
    let mut w = world("xwiki-1412-made");
    with_picture(&mut w, &["a.png"]);
    w.host.xwiki.page_made_before_save = Some("Docs.Note".into());
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "refused"), count(&r, "failed"), count(&r, "created")), (SinkOutcome::Partly, 1, 0, 0), "{r:?}");
    assert!(lines(&r, LineLevel::Error).join("\n").contains("made in the XWiki while Shale was sending it"), "{:?}", r.lines);
    let page = &w.host.xwiki.pages["Docs.Note"];
    assert_eq!((page.content.as_str(), page.history.len(), page.attachments.len()), ("their text", 1, 0), "the other page is as it was: nothing was written");
    assert!(!stored_page(&w, "Docs.Note.WebHome"), "not stored as Shale's");
    let next = w.go();
    assert_eq!(count(&next, "refused"), 1, "the next push refuses it: it is there and Shale did not make it: {next:?}");
    // the server that overwrites (a save of the version 1.1 over a page that is there, as measured) is still read back and reported with where the other text is
    let mut w = world("xwiki-1412-made-overwritten");
    with_picture(&mut w, &["a.png"]);
    w.host.xwiki.page_made_before_save = Some("Docs.Note".into());
    w.host.xwiki.overwrites_a_new_page = true;
    let r = w.go();
    assert_eq!((count(&r, "failed"), count(&r, "created")), (1, 0), "{r:?}");
    let said = lines(&r, LineLevel::Error).join("\n");
    assert!(said.contains("1.2 by shale, 1.1 by ada") && said.contains("other versions than Shale's own save"), "{said}");
    assert!(!stored_page(&w, "Docs.Note.WebHome"));
}

// spec: XWIKI-177
#[test]
fn xwiki_177_a_colleague_who_edits_right_after_the_save_makes_it_no_version_of_shales_and_nothing_is_stored() {
    let mut w = pushed_guide("xwiki-1412-after-save");
    guide(&mut w, " More text.");
    new_picture(&mut w, b"NEW");
    w.host.xwiki.colleague_after_save = Some("Docs.Guide".into());
    let r = w.go();
    assert_eq!((count(&r, "failed"), count(&r, "changed")), (1, 0), "{r:?}");
    let said = lines(&r, LineLevel::Error).join("\n");
    assert!(said.contains("1.3 by"), "{said}");
    // Shale's own save took pic.png from 1.1 to 1.3 (measured) and nobody replaced it: no file is named, and nobody is blamed for the files
    assert!(!said.contains("pic.png") && !said.contains("their content") && !said.contains("may hold"), "{said}");
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, "1.1");
}

// spec: XWIKI-177
#[test]
fn xwiki_177_when_the_history_of_a_file_cannot_be_read_the_words_only_say_that_it_may_hold_earlier_content() {
    let mut w = pushed_guide("xwiki-1412-history-unread");
    guide(&mut w, " More text.");
    new_picture(&mut w, b"NEW");
    w.host.xwiki.colleague_after_save = Some("Docs.Guide".into());
    w.host.xwiki.attachment_history_status = Some(500);
    let r = w.go();
    let said = lines(&r, LineLevel::Error).join("\n");
    assert_eq!(count(&r, "failed"), 1, "{r:?}");
    assert!(said.contains("may hold earlier content") && !said.contains("pic.png"), "{said}");
}

// spec: XWIKI-175
#[test]
fn xwiki_175_a_file_name_with_spaces_signs_and_non_ascii_letters_goes_as_it_is_and_arrives_whole() {
    let mut w = world("xwiki-1412-odd-name");
    let name = "Bild ü + & 1.png";
    with_picture(&mut w, &[name]);
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments sent")), (SinkOutcome::Done, 1), "{r:?}");
    let part = &w.host.xwiki.parts[0];
    assert_eq!((part.raw_filename.as_str(), part.name.as_str(), part.content.as_slice()), (name, name, name.as_bytes()));
    assert_eq!(field(&w, 0, "uploadedFiles"), [name]);
    assert_eq!(w.host.xwiki.pages["Docs.Note"].attachments[name].bytes, name.as_bytes());
}

// spec: XWIKI-175
#[test]
fn xwiki_175_a_file_too_near_the_size_limit_to_have_a_multipart_body_goes_the_old_way_with_a_line() {
    let mut w = world("xwiki-1412-big");
    with_picture(&mut w, &["a.png"]);
    for e in w.host.entries.iter_mut().filter(|e| e.key == "a.png") {
        e.size = crate::client::MAX_ATTACHMENT - 10;
    }
    let r = w.go();
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("too big to be sent with the page in one body")), "{:?}", r.lines);
    assert!(posts(&w, "/bin/").is_empty(), "no upload and no save: {:?}", w.host.seen());
}

// spec: XWIKI-175
#[test]
fn xwiki_175_the_boundary_is_in_neither_the_file_nor_its_name_and_a_name_cannot_leave_its_quotes() {
    // the first candidate is in the file: the next one is taken
    let (seed, name) = (7, "pic.png");
    let (first, second) = (multipart::candidate(seed, 0, name), multipart::candidate(seed, 1, name));
    assert_ne!(first, second);
    let content = format!("before\r\n--{first}\r\nafter").into_bytes();
    assert_eq!(multipart::boundary(name, &content, seed), second);
    assert_eq!(multipart::boundary(name, b"plain", seed), first);
    // the body parses back to exactly the file, also when the file holds line breaks and dashes
    let body = multipart::body(&second, name, &content);
    assert!(body.starts_with(format!("--{second}\r\nContent-Disposition: form-data; name=\"upload\"; filename=\"pic.png\"\r\n").as_bytes()));
    assert!(body.ends_with(format!("\r\n--{second}--\r\n").as_bytes()));
    // quotes, line breaks and control characters of a name are written as a browser writes them; the letters are UTF-8 as they are
    assert_eq!(multipart::quoted_name("a\"b\r\nc\u{7}d ü 日"), "a%22b%0D%0Ac%07d ü 日");
    let body = multipart::body(&second, "x\"\r\nX-Evil: 1\r\n\r\ny", b"z");
    assert_eq!(String::from_utf8_lossy(&body).matches("\r\n").count(), 6, "no line was added: {:?}", String::from_utf8_lossy(&body));
}

// spec: XWIKI-173
#[test]
fn xwiki_173_the_answers_of_the_save_form_are_told_apart_and_a_redirect_is_never_a_success() {
    assert_eq!(parse_save_answer(200, None, r#"{"newVersion":"3.1"}"#), Saved::Version("3.1".into()));
    assert_eq!(parse_save_answer(200, None, r#"{"mergedDocument":"true","newVersion":"3.2"}"#), Saved::Merged(Some("3.2".into())));
    assert_eq!(parse_save_answer(200, None, r#"{"mergedDocument":true}"#), Saved::Merged(None));
    assert_eq!(parse_save_answer(200, None, r#"{"mergedDocument":"false","newVersion":"3.3"}"#), Saved::Version("3.3".into()));
    assert_eq!(parse_save_answer(409, None, r#"{"latestVersion":"3.4"}"#), Saved::Conflict(Some("3.4".into())));
    assert_eq!(parse_save_answer(409, None, "no json"), Saved::Conflict(None));
    let unclear = |s: Saved| matches!(s, Saved::Unclear(_));
    for (status, location, body) in [
        (302, Some("https://x/bin/view/A/WebHome"), ""),
        (302, Some("https://x/bin/view/A/WebHome?xpage=resubmit&a=b"), ""),
        (302, Some("https://x/bin/login/XWiki/XWikiLogin"), ""),
        (303, None, ""),
        (200, None, "<html>login</html>"),
        (200, None, r#"{"x":1}"#),
        (200, None, r#"["newVersion"]"#),
        (200, None, ""),
        (500, None, r#"{"newVersion":"9.9"}"#),
        (404, None, ""),
        (401, None, ""),
        (204, None, ""),
    ] {
        assert!(unclear(parse_save_answer(status, location, body)), "{status} {location:?} {body}");
    }
    let Saved::Unclear(resubmit) = parse_save_answer(302, Some("https://x/bin/view/A/WebHome?xpage=resubmit&a=b"), "") else { panic!() };
    assert!(resubmit.contains("send the form again") && !resubmit.contains("xpage"), "{resubmit}");
    let Saved::Unclear(login) = parse_save_answer(302, Some("https://x/bin/login/XWiki/XWikiLogin"), "") else { panic!() };
    assert!(login.contains("to sign in"), "{login}");
}

// spec: XWIKI-173
#[test]
fn xwiki_173_the_date_of_a_page_is_read_exactly_as_milliseconds_and_anything_else_is_no_date() {
    assert_eq!(editing_version_date("2026-12-15T10:11:12.345Z"), Some(1_797_329_472_345));
    assert_eq!(editing_version_date("2026-12-15T11:11:12.345+01:00"), Some(1_797_329_472_345));
    assert_eq!(editing_version_date("2026-12-15T05:11:12.345-05:00"), Some(1_797_329_472_345));
    assert_eq!(editing_version_date("2026-12-15T10:11:12Z"), Some(1_797_329_472_000));
    assert_eq!(editing_version_date("2026-12-15T10:11:12.3Z"), Some(1_797_329_472_300));
    assert_eq!(editing_version_date("2026-12-15T10:11:12.345000Z"), Some(1_797_329_472_345));
    assert_eq!(editing_version_date(" 2026-12-15T10:11:12.345Z "), Some(1_797_329_472_345));
    assert_eq!(editing_version_date("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(editing_version_date("2024-02-29T23:59:59.999Z"), Some(1_709_251_199_999));
    for no in [
        "",
        "1797329472345",
        "2026-12-15T10:11:12.3456Z",
        "2026-12-15T10:11:12",
        "2026-12-15 10:11:12Z",
        "2026-13-15T10:11:12Z",
        "2023-02-29T00:00:00Z",
        "2026-12-15T10:11:12.345+0100",
        "2026-12-15T24:00:00Z",
        "2026-12-15T10:61:00Z",
        "26-12-15T10:11:12Z",
        "2026-12-15T10:11Z",
    ] {
        assert_eq!(editing_version_date(no), None, "{no:?}");
    }
    assert_eq!(editing_version_date(crate::fake_host::MODIFIED), Some(modified_ms()));
}

// spec: XWIKI-173, XWIKI-175
#[test]
fn xwiki_173_a_name_that_the_address_of_a_save_cannot_carry_has_no_path_and_a_dot_a_colon_or_a_backslash_is_one_segment() {
    let path = |names: &[&str]| bin_path(&PageRef(names.iter().map(|n| (*n).to_string()).collect()));
    assert_eq!(path(&["Docs", "Note"]).as_deref(), Some("Docs/Note"));
    assert_eq!(path(&["Docs", "Näme x"]).as_deref(), Some("Docs/N%C3%A4me%20x"));
    // a dot, a colon and a backslash are one percent-encoded segment and work (measured); a slash, an empty name, `.` and `..` do not
    assert_eq!(path(&["Docs", "v1.2 notes"]).as_deref(), Some("Docs/v1.2%20notes"));
    assert_eq!(path(&["a:b", "a\\b"]).as_deref(), Some("a%3Ab/a%5Cb"));
    for odd in [&["a/b"][..], &["Docs", ""], &["."], &["Docs", ".."], &[]] {
        assert_eq!(path(odd), None, "{odd:?}");
    }
}

// spec: XWIKI-177
#[test]
fn xwiki_177_a_file_that_was_missing_and_does_not_arrive_with_the_save_is_sent_the_old_way_and_the_state_does_not_claim_it() {
    let mut w = pushed_guide("xwiki-1412-missing-lost");
    // pic.png is gone from the server although its stored hash is the one of the file now, and the session is lost between the upload and the save
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().attachments.remove("pic.png");
    w.host.xwiki.lose_session_before_save = true;
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments sent"), count(&r, "failed"), count(&r, "refused")), (SinkOutcome::Done, 1, 0, 0), "{r:?}");
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("did not arrive with the save") && l.contains("pic.png")), "{:?}", r.lines);
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].attachments["pic.png"].bytes, b"PNG-BYTES", "it was sent the old way and is there");
    let puts: Vec<&str> = w.host.requests.iter().filter(|r| r.method == "PUT").map(|r| r.url.rsplit('/').next().unwrap_or("")).collect();
    assert_eq!(puts, ["pic.png"]);
    let stored = w.state().pages["Docs.Guide.WebHome"].clone();
    assert_eq!((stored.version, stored.attachments.contains_key("pic.png")), (w.host.xwiki.pages["Docs.Guide"].version(), true));
    // when the old way fails too, the state does not claim the file either
    let mut w = pushed_guide("xwiki-1412-missing-lost-failed");
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().attachments.remove("pic.png");
    w.host.xwiki.lose_session_before_save = true;
    w.host.xwiki.no_content.insert("pic.png".into());
    let r = w.go();
    assert_eq!(count(&r, "failed"), 1, "{r:?}");
    let stored = w.state().pages["Docs.Guide.WebHome"].clone();
    // it is there on the server (the upload was taken, its content did not check out): it stays ours and is sent again, so its hash is one no file has
    assert_eq!(stored.attachments.get("pic.png").map(String::as_str), Some(""), "{stored:?}");
}

// spec: XWIKI-174, XWIKI-177
#[test]
fn xwiki_174_missing_files_on_a_server_that_stores_at_once_are_counted_by_what_arrived_and_the_others_are_sent_the_old_way() {
    let mut w = pushed_guide("xwiki-1412-missing-at-once");
    let page = w.host.xwiki.pages.get_mut("Docs.Guide").unwrap();
    page.attachments.remove("pic.png");
    page.attachments.remove("Manual.pdf");
    w.host.xwiki.temporary_support = false;
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments sent"), count(&r, "failed"), count(&r, "refused")), (SinkOutcome::Done, 2, 0, 0), "{r:?}");
    let page = &w.host.xwiki.pages["Docs.Guide"];
    assert_eq!((page.attachments["pic.png"].bytes.as_slice(), page.attachments["Manual.pdf"].bytes.as_slice()), (&b"PNG-BYTES"[..], &b"PDF-BYTES"[..]), "both are there, one stored at once and one sent the old way");
    assert_eq!(w.host.requests.iter().filter(|r| r.method == "PUT").count(), 1, "the file that the first upload did not make is the only one sent the old way");
    assert_eq!(lines(&r, LineLevel::Warn).iter().filter(|l| l.contains("stores an uploaded file at once")).count(), 1);
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, w.host.xwiki.pages["Docs.Guide"].version());
}

// spec: XWIKI-172, XWIKI-173, XWIKI-171
#[test]
fn xwiki_172_a_file_that_is_replaced_between_the_start_and_the_save_without_a_new_version_of_the_page_is_found_by_the_check_right_before_the_save() {
    let mut w = pushed_guide("xwiki-1412-quiet");
    guide(&mut w, " More text.");
    new_picture(&mut w, b"NEW");
    w.host.xwiki.quiet_file_after_upload = Some(("Docs.Guide".into(), "pic.png".into()));
    let saves = w.host.xwiki.saves.len();
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "{r:?}");
    assert!(r.lines.iter().any(|l| l.text.contains("the file pic.png was replaced in the XWiki") && l.text.contains("while Shale was sending its files")), "{:?}", r.lines);
    assert_eq!(w.host.xwiki.saves.len(), saves, "no save was sent");
}

// spec: XWIKI-177
#[test]
fn xwiki_177_when_a_colleague_replaced_a_file_in_the_moment_of_the_save_the_words_name_the_file_and_the_version_that_holds_their_content() {
    let mut w = pushed_guide("xwiki-1412-file-moment");
    guide(&mut w, " More text.");
    new_picture(&mut w, b"NEW");
    w.host.xwiki.colleague_file_before_save = Some(("Docs.Guide".into(), "pic.png".into()));
    let r = w.go();
    assert_eq!((count(&r, "failed"), count(&r, "changed")), (1, 0), "{r:?}");
    let said = lines(&r, LineLevel::Error).join("\n");
    // measured: 1.1 (before), 1.2 (theirs), 1.4 (ours): the version that holds their content is named
    assert!(said.contains("pic.png (their content is in version 1.2)") && said.contains("history of each such file"), "{said}");
    assert!(!said.contains("Manual.pdf"), "only the file that was replaced: {said}");
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].version, "1.1", "not stored as Shale's");
}

// spec: XWIKI-175
#[test]
fn xwiki_175_a_failed_upload_never_says_the_address_with_the_form_token_in_it() {
    let mut w = world("xwiki-1412-secret");
    guide(&mut w, "");
    w.host.xwiki.fail_upload_with_url = true;
    let r = w.go();
    let all: Vec<String> = std::iter::once(r.summary.clone()).chain(r.lines.iter().map(|l| l.text.clone())).collect();
    assert!(all.iter().any(|t| t.contains("could not be sent")), "{all:?}");
    assert!(all.iter().all(|t| !t.contains("tok-1") && !t.contains("form_token") && !t.contains("/bin/get/")), "{all:?}");
}

/// A page pushed once with `guide`, whose picture then changes, in a run where the session is lost and the old way fails too (the server takes the upload and its
/// content does not check out).
fn failed_twice(tag: &str) -> World {
    let mut w = pushed_guide(tag);
    new_picture(&mut w, b"NEW");
    w.host.xwiki.lose_session_before_save = true;
    w.host.xwiki.no_content.insert("pic.png".into());
    let r = w.go();
    assert_eq!((count(&r, "failed"), count(&r, "refused")), (1, 0), "{r:?}");
    let stored = w.state().pages["Docs.Guide.WebHome"].clone();
    assert_eq!(stored.attachments.get("pic.png").map(String::as_str), Some(""), "it stays ours and is sent again: {stored:?}");
    assert_eq!(stored.version, w.host.xwiki.pages["Docs.Guide"].version(), "the versions are Shale's own");
    w
}

// spec: XWIKI-177
#[test]
fn xwiki_177_a_changed_file_that_did_not_arrive_keeps_its_claim_and_the_next_push_sends_it_and_is_not_refused() {
    let mut w = failed_twice("xwiki-1412-claim-next");
    w.host.xwiki.lose_session_before_save = false;
    w.host.xwiki.no_content.clear();
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments sent"), count(&r, "refused"), count(&r, "failed")), (SinkOutcome::Done, 1, 0, 0), "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].attachments["pic.png"].bytes, b"NEW");
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].attachments["pic.png"], hex(b"NEW"));
    let quiet = w.go();
    assert_eq!((count(&quiet, "unchanged"), count(&quiet, "refused")), (1, 0), "{quiet:?}");
}

// spec: XWIKI-177
#[test]
fn xwiki_177_a_file_that_a_colleague_replaces_between_the_two_pushes_is_not_overwritten_and_the_page_is_refused() {
    let mut w = failed_twice("xwiki-1412-claim-colleague");
    w.host.xwiki.lose_session_before_save = false;
    w.host.xwiki.no_content.clear();
    let page = w.host.xwiki.pages.get_mut("Docs.Guide").unwrap();
    let theirs = page.attachments.get_mut("pic.png").unwrap();
    theirs.minor += 1;
    theirs.bytes = b"THEIRS".to_vec();
    page.bump("xwiki:XWiki.ada");
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Guide"].attachments["pic.png"].bytes, b"THEIRS", "their file was not overwritten");
    // and without a new version of the page too
    let mut w = failed_twice("xwiki-1412-claim-colleague-quiet");
    w.host.xwiki.lose_session_before_save = false;
    w.host.xwiki.no_content.clear();
    w.host.xwiki.pages.get_mut("Docs.Guide").unwrap().attachments.get_mut("pic.png").unwrap().minor += 1;
    let r = w.go();
    assert_eq!(count(&r, "refused"), 1, "{r:?}");
    assert!(r.lines.iter().any(|l| l.text.contains("pic.png was replaced")), "{:?}", r.lines);
}

// spec: XWIKI-177
#[test]
fn xwiki_177_an_unreadable_file_stays_ours_and_is_sent_again_until_it_arrives() {
    let mut w = pushed_guide("xwiki-1412-unreadable");
    // the server holds pic.png with other bytes than were sent: the next push sees it as unreadable (the wiki written in another case, XWIKI-145)
    let mut state = w.state();
    state.wiki = "xWiki".into();
    std::fs::write(w.output.join("state.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    w.settings["wiki"] = json!("xWiki");
    w.host.xwiki.other_content.insert("pic.png".into());
    for round in 0..2 {
        let r = w.go();
        assert_eq!((count(&r, "failed"), count(&r, "refused")), (1, 0), "round {round}: {r:?}");
        let stored = w.state().pages["Docs.Guide.WebHome"].clone();
        assert_eq!(stored.attachments.get("pic.png").map(String::as_str), Some(""), "round {round}: {stored:?}");
        assert_eq!(stored.version, w.host.xwiki.pages["Docs.Guide"].version(), "round {round}");
    }
    w.host.xwiki.other_content.clear();
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments sent"), count(&r, "refused"), count(&r, "failed")), (SinkOutcome::Done, 1, 0, 0), "{r:?}");
    assert_eq!(w.state().pages["Docs.Guide.WebHome"].attachments["pic.png"], hex(b"PNG-BYTES"));
}

// spec: XWIKI-178
#[test]
fn xwiki_178_a_save_that_the_server_finishes_later_moves_the_version_and_the_next_push_refuses_loudly() {
    let mut w = pushed_guide("xwiki-1412-late");
    // the late save is Shale's own: the text is the same, the file has a version of Shale's making (1.1 to 1.3), the page a new version
    let page = w.host.xwiki.pages.get_mut("Docs.Guide").unwrap();
    page.bump("xwiki:XWiki.shale");
    let pic = page.attachments.get_mut("pic.png").unwrap();
    pic.skipped.push(pic.minor + 1);
    pic.minor += 2;
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "refused"), count(&r, "unchanged")), (SinkOutcome::Partly, 1, 0), "not silent: {r:?}");
    assert!(r.lines.iter().any(|l| l.level == LineLevel::Error && l.text.contains("changed in the XWiki") && l.text.contains("pic.png was changed in the XWiki")), "{:?}", r.lines);
}
