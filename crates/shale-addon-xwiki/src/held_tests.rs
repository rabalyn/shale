//! XWIKI-191 (EXT-200, ADDON-044): a file that a note still shows but that the host holds back, because a private note that is not sent links it too, is never
//! deleted from the page, though the page does not name it any more. Counted from the host's record of requests, never timed.

use crate::client::MAX_ATTACHMENT;
use crate::push::is_held;
use crate::push_tests::{count, lines, with_picture, world, World};
use shale_source_protocol::doc::{Block as B, Doc, FileRef, ListItem};
use shale_source_protocol::{LineLevel, SinkHeld, SinkOutcome};

const KEPT: &str =
    "kept: the note still shows this file, but Shale does not send it now, because it is missing or cannot be read, because it may not be sent, or because a private note links it too (the result says which). The XWiki still has the version sent earlier. Bring the file back, put one there that may be sent or publish the private note too, or delete it there if nobody should see it there";

fn held(note: &str, files: &[&str]) -> Vec<SinkHeld> {
    vec![SinkHeld { note: note.into(), files: files.iter().map(|f| (*f).to_string()).collect() }]
}

fn deletes(w: &World) -> Vec<String> {
    w.host.requests.iter().filter(|r| r.method == "DELETE").map(|r| r.url.clone()).collect()
}

/// `Note.md` pushed with the pictures a, b and c, then shown with `a.png` only, the page text changed, and `b.png` held back by the host.
fn pushed_then_held(tag: &str) -> World {
    let mut w = world(tag);
    with_picture(&mut w, &["a.png", "b.png", "c.png"]);
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    with_picture(&mut w, &["a.png"]);
    w.held = held("Note.md", &["b.png"]);
    w
}

// spec: XWIKI-191, XWIKI-063, XWIKI-067
#[test]
fn xwiki_191_a_held_back_file_is_kept_in_the_xwiki_and_in_the_state_said_and_never_deleted_while_an_ordinary_unused_one_still_is() {
    let mut w = pushed_then_held("xwiki-held-kept");
    let before = w.state().pages["Docs.Note.WebHome"].clone();
    // the dry run says the same and asks for nothing about the kept file
    let dry = w.dry();
    let said = lines(&dry, LineLevel::Warn);
    assert!(said.iter().any(|l| l.contains("b.png") && l.contains(KEPT)), "{said:?}");
    assert!(dry.lines.iter().any(|l| l.text.contains("would delete the attachment c.png")), "{:?}", dry.lines);
    assert!(dry.lines.iter().all(|l| !l.text.contains("would delete the attachment b.png")), "{:?}", dry.lines);
    assert!(deletes(&w).is_empty(), "a dry run sends no DELETE");
    // the push
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments deleted"), count(&r, "refused")), (SinkOutcome::Done, 1, 0), "{r:?}");
    // the break: take the `partition` by `is_held` out of `clean_up_attachments` (every unused file is then asked for and deleted) and b.png is deleted
    assert_eq!(w.host.xwiki.pages["Docs.Note"].attachments.keys().cloned().collect::<Vec<_>>(), ["a.png", "b.png"]);
    let sent = deletes(&w);
    assert!(sent.len() == 1 && sent[0].contains("c.png"), "only the ordinary unused file is deleted: {sent:?}");
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("the attachment b.png of Docs.Note.WebHome") && l.contains(KEPT)), "{:?}", r.lines);
    assert!(r.lines.iter().all(|l| !l.text.contains("deleted the attachment b.png") && !l.text.contains("gone")), "the result never says the kept file is gone: {:?}", r.lines);
    // the state keeps it with its hash and its version, and forgets the deleted one
    let now = w.state().pages["Docs.Note.WebHome"].clone();
    assert_eq!((now.attachments.get("b.png"), now.attachment_versions.get("b.png")), (before.attachments.get("b.png"), before.attachment_versions.get("b.png")));
    assert!(now.attachments.contains_key("b.png") && !now.attachments.contains_key("c.png"));
    // the second push sends nothing, deletes nothing and says it again
    let puts = w.put_count();
    let again = w.go();
    assert_eq!((again.outcome.clone(), count(&again, "attachments sent"), count(&again, "unchanged"), count(&again, "refused")), (SinkOutcome::Done, 0, 1, 0), "{again:?}");
    assert_eq!((w.put_count(), deletes(&w).len()), (puts, 1));
    assert!(lines(&again, LineLevel::Warn).iter().any(|l| l.contains("b.png") && l.contains(KEPT)), "{:?}", again.lines);
}

// spec: XWIKI-191
#[test]
fn xwiki_191_without_the_list_or_for_another_note_the_unused_file_is_deleted_as_before() {
    // a host that does not send the field (an older Shale) is a list that is empty
    let mut w = pushed_then_held("xwiki-held-old-host");
    w.held = Vec::new();
    let r = w.go();
    assert_eq!(count(&r, "attachments deleted"), 2, "{r:?}");
    assert_eq!(w.host.xwiki.pages["Docs.Note"].attachments.keys().cloned().collect::<Vec<_>>(), ["a.png"]);
    // the list is of one note: the file of another note's list is no protection
    let mut w = pushed_then_held("xwiki-held-other-note");
    w.held = held("Other.md", &["b.png"]);
    let r = w.go();
    assert_eq!(count(&r, "attachments deleted"), 2, "{r:?}");
    assert!(!w.host.xwiki.pages["Docs.Note"].attachments.contains_key("b.png"));
}

// spec: XWIKI-191, XWIKI-166, XWIKI-172
#[test]
fn xwiki_191_the_kept_file_does_not_refuse_the_page_make_it_be_sent_again_or_stop_a_new_file_from_going_up() {
    let mut w = pushed_then_held("xwiki-held-paths");
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    // somebody saved the page without changing its text (XWIKI-166): the version is taken over, the kept file is in the state and on the server alike
    w.host.xwiki.pages.get_mut("Docs.Note").unwrap().bump("xwiki:XWiki.ada");
    let puts = w.put_count();
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "refused"), count(&r, "attachments sent"), count(&r, "unchanged")), (SinkOutcome::Done, 0, 0, 1), "{r:?}");
    assert_eq!(w.put_count(), puts, "nothing is sent");
    assert_eq!(w.state().pages["Docs.Note.WebHome"].version, w.host.xwiki.pages["Docs.Note"].version());
    // a new file goes up with the page as one version (XWIKI-172) and the kept one is neither compared nor touched
    with_picture(&mut w, &["a.png", "d.png"]);
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "refused"), count(&r, "attachments sent")), (SinkOutcome::Done, 0, 1), "{r:?}");
    let names: Vec<String> = w.host.xwiki.pages["Docs.Note"].attachments.keys().cloned().collect();
    assert_eq!(names, ["a.png", "b.png", "d.png"]);
    assert!(deletes(&w).iter().all(|d| !d.contains("b.png")), "{:?}", deletes(&w));
    assert!(w.state().pages["Docs.Note.WebHome"].attachments.contains_key("b.png"));
}

// spec: XWIKI-191
#[test]
fn xwiki_191_a_name_matches_the_file_by_its_attachment_name_with_or_without_the_hash_in_front_and_a_doubtful_match_is_kept() {
    let list = held("N.md", &["z_media/plan.pdf", "x/a:b.pdf"]);
    for name in ["plan.pdf", "0a1b2c-plan.pdf", "ffffff-plan.pdf", "a_b.pdf"] {
        assert!(is_held(&list, "N.md", name), "{name}");
    }
    for name in ["other.pdf", "plan.pdf.bak", "XY12cd-plan.pdf", "abc-plan.pdf", "0a1b2c-xplan.pdf", "0a1b2c_plan.pdf", "0a1b2c3-plan.pdf", ""] {
        assert!(!is_held(&list, "N.md", name), "{name}");
    }
    // a doubtful case: `0a1b2c-plan.pdf` may be the own name of another file of that name, but it is also what `free_name` makes of `plan.pdf`: it is kept, never deleted
    assert!(is_held(&held("N.md", &["plan.pdf"]), "N.md", "0a1b2c-plan.pdf"));
    assert!(!is_held(&list, "M.md", "plan.pdf"), "another note's page");
    assert!(!is_held(&[], "N.md", "plan.pdf"));
}

fn attached(w: &World) -> Vec<String> {
    w.host.xwiki.pages["Docs.Note"].attachments.keys().cloned().collect()
}

// spec: XWIKI-193
#[test]
fn xwiki_193_a_held_name_in_another_letter_case_keeps_the_attachment() {
    for key in ["Pic.PNG", "z_media/Pic.PNG"] {
        let mut w = world("xwiki-held-case");
        with_picture(&mut w, &["a.png", "gone.png", "pic.png"]);
        assert_eq!(w.go().outcome, SinkOutcome::Done);
        with_picture(&mut w, &["a.png"]);
        w.held = held("Note.md", &[key]);
        let dry = w.dry();
        assert!(lines(&dry, LineLevel::Warn).iter().any(|l| l.contains("the attachment pic.png") && l.contains(KEPT)), "{key}: {:?}", dry.lines);
        assert!(dry.lines.iter().all(|l| !l.text.contains("would delete the attachment pic.png")), "{key}: {:?}", dry.lines);
        assert!(deletes(&w).is_empty(), "a dry run sends no DELETE");
        let r = w.go();
        // the control: the file whose link was taken out is deleted in the same push
        assert_eq!((r.outcome.clone(), count(&r, "attachments deleted")), (SinkOutcome::Done, 1), "{key}: {r:?}");
        assert_eq!(attached(&w), ["a.png", "pic.png"], "{key}");
        assert!(deletes(&w).iter().all(|d| !d.contains("pic.png")), "{key}: {:?}", deletes(&w));
        assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("the attachment pic.png") && l.contains(KEPT)), "{key}: {:?}", r.lines);
        assert!(w.state().pages["Docs.Note.WebHome"].attachments.contains_key("pic.png"), "{key}");
    }
}

// spec: XWIKI-193
#[test]
fn xwiki_193_a_held_name_in_another_unicode_form_keeps_the_attachment() {
    // é as one character and as e with a combining mark, each way round
    for (sent, linked) in [("caf\u{e9}.png", "cafe\u{301}.png"), ("cafe\u{301}.png", "caf\u{e9}.png")] {
        let mut w = world("xwiki-held-form");
        with_picture(&mut w, &["a.png", "gone.png", sent]);
        assert_eq!(w.go().outcome, SinkOutcome::Done);
        with_picture(&mut w, &["a.png"]);
        w.held = held("Note.md", &[linked]);
        let dry = w.dry();
        assert!(lines(&dry, LineLevel::Warn).iter().any(|l| l.contains(sent) && l.contains(KEPT)), "{sent:?}: {:?}", dry.lines);
        assert!(deletes(&w).is_empty(), "a dry run sends no DELETE");
        let r = w.go();
        assert_eq!((r.outcome.clone(), count(&r, "attachments deleted")), (SinkOutcome::Done, 1), "{sent:?}: {r:?}");
        assert!(attached(&w).iter().any(|n| n == sent) && !attached(&w).iter().any(|n| n == "gone.png"), "{sent:?}: {:?}", attached(&w));
        assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains(sent) && l.contains(KEPT)), "{sent:?}: {:?}", r.lines);
        assert!(w.state().pages["Docs.Note.WebHome"].attachments.contains_key(sent), "{sent:?}");
    }
}

// spec: XWIKI-193, XWIKI-191
#[test]
fn xwiki_193_six_hexadecimal_digits_in_front_are_compared_the_same_way_and_other_fronts_are_not_held() {
    let mut w = world("xwiki-held-front");
    with_picture(&mut w, &["0a1b2c-pic.png", "0a1b2c3-pic.png", "xy12cd-pic.png", "a.png"]);
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    with_picture(&mut w, &["a.png"]);
    w.held = held("Note.md", &["Pic.PNG"]);
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments deleted")), (SinkOutcome::Done, 2), "{r:?}");
    assert_eq!(attached(&w), ["0a1b2c-pic.png", "a.png"]);
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains("0a1b2c-pic.png") && l.contains(KEPT)), "{:?}", r.lines);
}

// spec: XWIKI-193, XWIKI-063
#[test]
fn xwiki_193_a_file_renamed_only_in_letter_case_or_form_keeps_the_old_attachment_and_sends_the_new_one() {
    const TWIN: &str = "kept: the page now shows a file whose name differs from this one only in letter case or in how its characters are written. Some XWiki databases take both for one file, so deleting this one could take the other. If the XWiki shows both and nobody needs this one, delete it there";
    for (old, new) in [("pic.png", "Pic.PNG"), ("caf\u{e9}.png", "cafe\u{301}.png")] {
        let mut w = world("xwiki-held-renamed");
        with_picture(&mut w, &["a.png", "gone.png", old]);
        assert_eq!(w.go().outcome, SinkOutcome::Done);
        with_picture(&mut w, &["a.png", new]);
        let dry = w.dry();
        assert!(lines(&dry, LineLevel::Warn).iter().any(|l| l.contains(old) && l.contains(TWIN)), "{new:?}: {:?}", dry.lines);
        assert!(dry.lines.iter().all(|l| !l.text.contains(&format!("would delete the attachment {old}"))), "{new:?}: {:?}", dry.lines);
        assert!(deletes(&w).is_empty(), "a dry run sends no DELETE");
        let r = w.go();
        // the control: the file whose link was taken out is deleted in the same push
        assert_eq!((r.outcome.clone(), count(&r, "attachments sent"), count(&r, "attachments deleted")), (SinkOutcome::Done, 1, 1), "{new:?}: {r:?}");
        let there = attached(&w);
        assert!(there.iter().any(|n| n == old) && there.iter().any(|n| n == new) && !there.iter().any(|n| n == "gone.png"), "{new:?}: {there:?}");
        assert!(deletes(&w).iter().all(|d| d.contains("gone.png")), "{new:?}: {:?}", deletes(&w));
        assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains(old) && l.contains(TWIN) && !l.contains(KEPT)), "{new:?}: {:?}", r.lines);
        let now = w.state().pages["Docs.Note.WebHome"].clone();
        assert!(now.attachments.contains_key(old) && now.attachments.contains_key(new), "{new:?}: {:?}", now.attachments);
    }
}

const LEFT_OUT: &str = "kept: the note still shows this file or diagram, or may show it, but this push leaves it out (the result says why, or the page as written has no place for it). The XWiki still has the version sent earlier. Make the file smaller or mend the diagram or the note and push again, or delete it there if nobody should see it there";

/// `Note.md` as a tree of `blocks` that lists `files`, with the entries of the files and of the pictures of the diagrams `pictures`.
fn note(w: &mut World, blocks: Vec<B>, files: &[&str], pictures: &[u32]) {
    let refs = files.iter().map(|f| FileRef { key: (*f).into(), name: (*f).into() }).collect();
    w.host.entries.clear();
    w.host.note("Note.md", &Doc { blocks, files: refs, ..Doc::default() });
    for f in files {
        w.host.file(f, f.as_bytes());
    }
    for n in pictures {
        w.host.render("Note.md", *n, &format!("graph {n}"), format!("picture {n}").as_bytes());
    }
}

fn shows(file: &str) -> B {
    B::Figure { key: file.into(), url: None, alt: String::new(), title: String::new(), caption: vec![], width: None }
}

fn drawn(block: u32) -> B {
    B::Render { block, alt: String::new() }
}

fn undrawn() -> B {
    B::Code { language: "mermaid".into(), text: "graph 1".into() }
}

/// The dry run and then the push keep `kept`, say why with `why`, send no request about it and delete only `gone`.
fn left_out_stays(w: &mut World, kept: &str, gone: &str, why: &str) {
    let before = w.state().pages["Docs.Note.WebHome"].clone();
    let asked = deletes(w).len();
    let dry = w.dry();
    assert!(lines(&dry, LineLevel::Warn).iter().any(|l| l.contains(&format!("the attachment {kept} of ")) && l.contains(LEFT_OUT)), "{:?}", dry.lines);
    assert!(dry.lines.iter().all(|l| !l.text.contains(&format!("would delete the attachment {kept}"))), "{:?}", dry.lines);
    assert!(dry.lines.iter().any(|l| l.text.contains(&format!("would delete the attachment {gone}"))), "{:?}", dry.lines);
    assert!(dry.lines.iter().any(|l| l.text.contains(why)), "the result says why: {:?}", dry.lines);
    assert_eq!(deletes(w).len(), asked, "a dry run sends no DELETE");
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments deleted")), (SinkOutcome::Done, 1), "{r:?}");
    assert!(lines(&r, LineLevel::Warn).iter().any(|l| l.contains(&format!("the attachment {kept} of ")) && l.contains(LEFT_OUT)), "{:?}", r.lines);
    assert!(r.lines.iter().any(|l| l.text.contains(why)), "the result says why: {:?}", r.lines);
    assert!(attached(w).iter().any(|n| n == kept) && !attached(w).iter().any(|n| n == gone), "{:?}", attached(w));
    assert!(deletes(w).iter().skip(asked).all(|d| d.contains(gone)), "{:?}", deletes(w));
    let now = w.state().pages["Docs.Note.WebHome"].clone();
    assert_eq!((now.attachments.get(kept), now.attachment_versions.get(kept)), (before.attachments.get(kept), before.attachment_versions.get(kept)));
    assert!(now.attachments.contains_key(kept) && !now.attachments.contains_key(gone));
}

// spec: XWIKI-194, XWIKI-013
// the break: in `left_out` (plan.rs) push no name for a file of `doc.files` that is no attachment
#[test]
fn xwiki_194_a_file_over_the_limit_stays_and_is_not_sent_again_when_it_is_small_once_more() {
    let mut w = world("xwiki-left-big");
    with_picture(&mut w, &["a.png", "b.png", "c.png"]);
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    with_picture(&mut w, &["a.png", "b.png"]);
    w.host.entries.iter_mut().filter(|e| e.key == "b.png").for_each(|e| e.size = MAX_ATTACHMENT + 1);
    left_out_stays(&mut w, "b.png", "c.png", "b.png is not pushed: it is larger than");
    with_picture(&mut w, &["a.png", "b.png"]);
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments sent"), count(&r, "attachments deleted")), (SinkOutcome::Done, 0, 0), "{r:?}");
    assert!(w.host.xwiki.pages["Docs.Note"].content.contains("b.png"), "{}", w.host.xwiki.pages["Docs.Note"].content);
}

// spec: XWIKI-194
// the break: as above: a file without an entry in the plan, and one that the writer never asks for, are deleted
#[test]
fn xwiki_194_a_file_without_an_entry_or_without_a_place_on_the_page_stays() {
    let mut w = world("xwiki-left-no-entry");
    with_picture(&mut w, &["a.png", "b.png", "c.png"]);
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    with_picture(&mut w, &["a.png", "b.png"]);
    w.host.entries.retain(|e| e.key != "b.png");
    left_out_stays(&mut w, "b.png", "c.png", "b.png is not pushed: Shale handed over no copy of it");
    let mut w = world("xwiki-left-not-asked");
    with_picture(&mut w, &["a.png", "b.png", "c.png"]);
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    note(&mut w, vec![shows("a.png")], &["a.png", "b.png"], &[]);
    left_out_stays(&mut w, "b.png", "c.png", "the page as written has no place for it");
}

// spec: XWIKI-194, XWIKI-071
// the break: make `diagrams` of `left_out` (plan.rs) always false, or drop its search for the code block (the case of the list item) or `unpictured`
#[test]
fn xwiki_194_the_picture_of_a_diagram_that_is_not_drawn_stays_wherever_the_diagram_is() {
    let in_a_list = B::List { ordered: false, start: None, items: vec![ListItem { checked: None, blocks: vec![undrawn()] }] };
    // as a code block, as one in a list, and as a picture that the plan does not have
    for (tag, first, why) in [("xwiki-left-code", undrawn(), ""), ("xwiki-left-list", in_a_list, "a block in a list item"), ("xwiki-left-render", drawn(1), "a diagram has no picture in the plan")] {
        let mut w = world(tag);
        note(&mut w, vec![drawn(1), drawn(2), shows("c.png")], &["c.png"], &[1, 2]);
        assert_eq!(w.go().outcome, SinkOutcome::Done);
        note(&mut w, vec![first, drawn(2)], &[], &[2]);
        left_out_stays(&mut w, "mermaid-1.png", "c.png", why);
        note(&mut w, vec![drawn(1), drawn(2)], &[], &[1, 2]);
        let r = w.go();
        assert_eq!((r.outcome.clone(), count(&r, "attachments sent"), count(&r, "attachments deleted")), (SinkOutcome::Done, 0, 0), "{tag}: {r:?}");
        assert!(w.host.xwiki.pages["Docs.Note"].content.contains("mermaid-1.png"), "{tag}");
    }
}

// spec: XWIKI-194
// the break: take the renders of the plan that are on no block (`unshown`) out of `left_out` (plan.rs)
#[test]
fn xwiki_194_a_drawn_diagram_that_the_page_has_no_place_for_keeps_its_picture() {
    let mut w = world("xwiki-left-unshown");
    note(&mut w, vec![drawn(1), shows("c.png")], &["c.png"], &[1]);
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    note(&mut w, vec![B::Rule], &[], &[1]);
    left_out_stays(&mut w, "mermaid-1.png", "c.png", "a picture of a diagram of the note has no place on the page");
}

// spec: XWIKI-194, XWIKI-071, XWIKI-063
#[test]
fn xwiki_194_a_diagram_and_a_file_that_the_person_took_out_are_deleted() {
    let mut w = world("xwiki-left-removed");
    note(&mut w, vec![drawn(1), drawn(2), shows("c.png")], &["c.png"], &[1, 2]);
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    note(&mut w, vec![drawn(1)], &[], &[1]);
    let r = w.go();
    assert_eq!((r.outcome.clone(), count(&r, "attachments deleted")), (SinkOutcome::Done, 2), "{r:?}");
    assert_eq!(attached(&w), ["mermaid-1.png"]);
}

// spec: XWIKI-194
// the break: make `all` of `left_out` (plan.rs) always false: every attachment of the page is deleted
#[test]
fn xwiki_194_a_note_that_goes_as_one_block_of_its_markdown_deletes_nothing() {
    let mut w = world("xwiki-left-protected");
    note(&mut w, vec![drawn(1), shows("a.png")], &["a.png"], &[1]);
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    note(&mut w, vec![B::Protected { syntax: "markdown".into(), source: "![[a.png]]".into() }], &[], &[]);
    let dry = w.dry();
    let r = w.go();
    for result in [&dry, &r] {
        for kept in ["a.png", "mermaid-1.png"] {
            assert!(lines(result, LineLevel::Warn).iter().any(|l| l.contains(&format!("the attachment {kept} of ")) && l.contains(LEFT_OUT)), "{:?}", result.lines);
        }
        assert!(result.lines.iter().any(|l| l.text.contains("a block that has no form in XWiki 2.1")), "{:?}", result.lines);
    }
    assert!(deletes(&w).is_empty(), "{:?}", deletes(&w));
    assert_eq!(attached(&w), ["a.png", "mermaid-1.png"]);
    assert_eq!(w.state().pages["Docs.Note.WebHome"].attachments.len(), 2);
}

// spec: XWIKI-194, XWIKI-065
// a guard: this was safe before (the page still names the file, and a page with a failed upload deletes nothing)
#[test]
fn xwiki_194_a_file_that_goes_away_while_the_push_runs_is_not_deleted() {
    let mut w = world("xwiki-left-goes-away");
    with_picture(&mut w, &["a.png", "c.png"]);
    assert_eq!(w.go().outcome, SinkOutcome::Done);
    with_picture(&mut w, &["a.png"]);
    w.host.entries.retain(|e| e.key != "a.png");
    w.host.file("a.png", b"changed");
    w.host.contents.remove(&("a.png".to_string(), None));
    let r = w.go();
    assert!(r.lines.iter().any(|l| l.text.contains("a.png")), "{:?}", r.lines);
    assert!(deletes(&w).is_empty(), "{:?}", deletes(&w));
    assert_eq!(attached(&w), ["a.png", "c.png"]);
    assert!(w.state().pages["Docs.Note.WebHome"].attachments.contains_key("a.png"));
}
