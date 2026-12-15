use super::*;
use crate::v1::{feature, SinkDecl, SinkResult};
use serde_json::json;
use std::collections::HashSet;

/// A stand-in for the host's SHA-256: 64 lowercase hex digits that depend on the text (its length), which is all the checks of the crate need.
fn fake(bytes: &[u8]) -> String {
    format!("{:064x}", bytes.len())
}

fn text(t: &str) -> ReviewText {
    ReviewText { sha256: fake(t.as_bytes()), bytes: t.len() as u64, text: Some(t.to_string()), too_large: false }
}

fn page(key: &str, state: ReviewState) -> ReviewPage {
    ReviewPage { key: key.into(), reference: "Main.Docs.A".into(), state, refusal: None, remote: None, remote_text: ReviewText::default(), new_text: text("new"), files: Vec::new() }
}

fn set(keys: &[&str]) -> HashSet<String> {
    keys.iter().map(|k| k.to_string()).collect()
}

fn reviewed(pages: Vec<ReviewPage>) -> SinkReviewed {
    SinkReviewed { outcome: SinkOutcome::Done, summary: String::new(), pages }
}

// spec: EXT-320
#[test]
fn ext_320_the_review_is_a_method_of_its_own_with_a_feature_and_a_manifest_key_that_an_old_reader_ignores() {
    assert_eq!((SINK_REVIEW, feature::SINK_REVIEW), ("sink/review", "sink-review"));
    assert!(SINK_METHODS.contains(&SINK_REVIEW));
    let decl = |extra: serde_json::Value| -> SinkDecl {
        let mut v = json!({"id": "push", "name": "XWiki", "push_label": "Push"});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    };
    assert!(!decl(json!({})).review, "off by default");
    assert!(decl(json!({"review": true})).review);
    // a sink that does not say it has no review is never asked: the push is not changed by a flag (a review is never `mode: review`)
    assert!(serde_json::from_value::<SinkMode>(json!("review")).map(|m| matches!(m, SinkMode::Other(_))).unwrap());
}

// spec: EXT-320
#[test]
fn ext_320_the_answer_round_trips_and_a_name_this_version_does_not_know_is_kept() {
    let a: SinkReviewed = serde_json::from_value(json!({
        "outcome": "done", "future": 1,
        "pages": [{"key": "a.md", "reference": "Main.A", "state": "refused", "refusal": {"kind": "remote_changed", "why": "version 3.2 by ada"},
                   "remote": {"version": "3.2", "author": "ada", "modified": "2026-12-14T09:00:00.000Z"},
                   "remote_text": {"sha256": fake(b"old"), "bytes": 3, "text": "old"}, "new_text": {"sha256": fake(b"newer"), "bytes": 5, "too_large": true},
                   "files": [{"name": "x.png", "change": "replaced"}], "later": true},
                  {"key": "b.md", "state": "reviewed-later"}]
    }))
    .unwrap();
    assert_eq!(a.pages[0].refusal.as_ref().unwrap().kind, RefusalKind::RemoteChanged);
    assert_eq!(a.pages[0].files[0].change, FileChange::Replaced);
    assert!(a.pages[0].new_text.too_large && a.pages[0].new_text.text.is_none());
    assert_eq!(a.pages[1].state, ReviewState::Other("reviewed-later".into()));
    assert_eq!(serde_json::from_value::<SinkReviewed>(serde_json::to_value(&a).unwrap()).unwrap(), a);
}

// spec: EXT-320
#[test]
fn ext_320_the_params_are_those_of_a_push_without_the_mode_and_name_the_notes_asked_about() {
    let push: SinkPush = serde_json::from_value(json!({"run": "r1", "sink": "push", "input": "in", "dry_run": true, "mode": "push", "vault_name": "Vault"})).unwrap();
    let r = SinkReview::of(&push, vec!["a.md".into(), "b.md".into()]);
    let v = serde_json::to_value(&r).unwrap();
    assert!(v.get("dry_run").is_none() && v.get("mode").is_none(), "{v}");
    assert_eq!((v["run"].as_str(), v["only"].as_array().map(Vec::len)), (Some("r1"), Some(2)));
    assert!(r.validate().is_ok());
    let many: Vec<String> = (0..=MAX_REVIEW_PAGES).map(|i| format!("n{i}.md")).collect();
    assert!(SinkReview::of(&push, many).validate().is_err(), "more than {MAX_REVIEW_PAGES} notes are refused");
    assert!(SinkReview::of(&push, vec!["a.md".into(), "a.md".into()]).validate().is_err(), "a note twice");
}

// spec: EXT-322
#[test]
fn ext_322_a_hostile_answer_keeps_only_asked_note_entries_once_and_texts_that_match_their_hash() {
    let mut twice = page("a.md", ReviewState::Changed);
    twice.reference = "again".into();
    let mut wrong_hash = page("c.md", ReviewState::Changed);
    wrong_hash.new_text.sha256 = fake(b"something else");
    let mut unknown_state = page("d.md", ReviewState::Other("force".into()));
    unknown_state.new_text = ReviewText::default();
    let answer = reviewed(vec![page("a.md", ReviewState::New), twice, page("not-asked.md", ReviewState::New), page("a-file.png", ReviewState::New), wrong_hash, unknown_state, page("b.md", ReviewState::Same)]);
    let c = answer.checked(&set(&["a.md", "b.md", "c.md", "d.md", "a-file.png"]), &set(&["a.md", "b.md", "c.md", "d.md"]), &fake);
    let keys: Vec<&str> = c.pages.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, ["a.md", "b.md"], "a key not asked for, one that is no note of the plan, a repeat, a text that does not match its hash and an unknown state are dropped");
    assert_eq!(c.pages[0].state, ReviewState::New, "the first of a repeated key is the one that stays");
    assert_eq!(c.dropped.len(), 2, "{:?}", c.dropped);
    assert!(c.dropped.iter().all(|l| !l.contains("something else")), "no text of a page is in a line for the log");
}

// spec: EXT-322
#[test]
fn ext_322_texts_are_made_plain_and_cut_and_only_a_refused_page_has_a_refusal() {
    let mut p = page("a.md", ReviewState::Refused);
    p.reference = "Main.A\u{1b}[31m<script>".into();
    p.refusal = Some(Refusal { kind: RefusalKind::NotOurs, why: format!("<b>version 3.2</b>\n{}", "w".repeat(500)) });
    p.remote = Some(ReviewRemote { version: "3.2\u{7}".into(), author: "ada <ada@x>".into(), modified: "x".repeat(300) });
    p.remote_text = text("line one\r\nline\ttwo\u{1b}[0m\n<html> stays\u{0}");
    p.files = (0..MAX_REVIEW_FILES + 10).map(|i| ReviewFile { name: format!("f{i}\n.png"), change: FileChange::Added }).collect();
    let mut ok = page("b.md", ReviewState::Changed);
    ok.refusal = Some(Refusal { kind: RefusalKind::RemoteChanged, why: "should not be here".into() });
    // the hash covers the text as the add-on sent it; the host draws the cleaned one
    let c = reviewed(vec![p, ok]).checked(&set(&["a.md", "b.md"]), &set(&["a.md", "b.md"]), &fake);
    let (a, b) = (&c.pages[0], &c.pages[1]);
    assert_eq!(a.reference, "Main.A [31mscript");
    assert!(!a.refusal.as_ref().unwrap().why.contains(['<', '>', '\n']) && a.refusal.as_ref().unwrap().why.chars().count() <= MAX_REVIEW_LINE);
    let r = a.remote.as_ref().unwrap();
    assert!(!r.version.contains('\u{7}') && !r.author.contains(['<', '>']) && r.modified.chars().count() <= MAX_REVIEW_LINE);
    assert_eq!(a.remote_text.text.as_deref(), Some("line one\nline\ttwo[0m\n<html> stays"), "text to draw keeps its line feeds, tabs and the markup characters as plain text");
    assert_eq!(a.files.len(), MAX_REVIEW_FILES);
    assert!(a.files.iter().all(|f| !f.name.contains('\n')));
    assert!(b.refusal.is_none(), "a page that is not refused has no refusal");
}

// spec: EXT-322
#[test]
fn ext_322_a_text_over_the_limit_is_no_text_and_a_long_line_is_cut_for_the_drawing() {
    let big = "x".repeat(MAX_REVIEW_TEXT + 1);
    let mut p = page("a.md", ReviewState::Changed);
    p.new_text = ReviewText { sha256: fake(big.as_bytes()), bytes: big.len() as u64, text: Some(big), too_large: false };
    let c = reviewed(vec![p]).checked(&set(&["a.md"]), &set(&["a.md"]), &fake);
    assert!(c.pages.is_empty(), "a text over the limit that is carried anyway is a broken answer, not a diff");
    let mut q = page("b.md", ReviewState::Changed);
    q.new_text = text(&"y".repeat(MAX_REVIEW_DRAWN_LINE + 50));
    let c = reviewed(vec![q]).checked(&set(&["b.md"]), &set(&["b.md"]), &fake);
    assert_eq!(c.pages[0].new_text.text.as_ref().unwrap().chars().count(), MAX_REVIEW_DRAWN_LINE);
    let many: Vec<ReviewPage> = (0..MAX_REVIEW_PAGES + 20).map(|i| page(&format!("n{i}.md"), ReviewState::Same)).collect();
    let keys: HashSet<String> = (0..MAX_REVIEW_PAGES + 20).map(|i| format!("n{i}.md")).collect();
    assert_eq!(reviewed(many).checked(&keys, &keys, &fake).pages.len(), MAX_REVIEW_PAGES);
}

// spec: EXT-321
#[test]
fn ext_321_the_overwrite_of_a_push_is_bounded_and_names_each_note_once_with_its_hashes() {
    let one = |key: &str| SinkOverwrite { key: key.into(), version: "3.2".into(), modified: "2026-12-14T09:00:00.000Z".into(), remote_sha256: fake(b"old"), new_sha256: fake(b"new") };
    let both = vec!["a.md".to_string(), "b.md".to_string()];
    assert!(check_overwrite(&[one("a.md"), one("b.md")], Some(both.as_slice())).is_ok());
    assert!(check_overwrite(&[one("a.md")], None).is_ok(), "a full push has no `only` to hold it to");
    assert!(check_overwrite(&[one("a.md"), one("a.md")], None).is_err(), "twice");
    assert!(check_overwrite(&[one("c.md")], Some(&both[..1])).is_err(), "a note that is not one of this push");
    let mut bad = one("a.md");
    bad.new_sha256 = "NOT-HEX".into();
    assert!(check_overwrite(&[bad], None).is_err());
    let mut deleted = one("a.md");
    deleted.remote_sha256 = String::new();
    assert!(check_overwrite(&[deleted], None).is_ok(), "a page deleted on the target has no text hash");
    let many: Vec<SinkOverwrite> = (0..=MAX_OVERWRITE).map(|i| one(&format!("n{i}.md"))).collect();
    assert!(check_overwrite(&many, None).is_err());
}

// spec: EXT-321
#[test]
fn ext_321_an_old_helper_and_an_old_host_work_without_the_new_fields() {
    let p: SinkPush = serde_json::from_value(json!({"run": "r1", "sink": "push", "input": "in"})).unwrap();
    assert!(p.overwrite.is_empty(), "absent: nothing is overwritten");
    assert!(serde_json::to_value(&p).unwrap().get("overwrite").is_none(), "an empty list is not sent, so an old helper never sees the field");
    let with: SinkPush = serde_json::from_value(json!({"run": "r1", "sink": "push", "input": "in", "overwrite": [{"key": "a.md", "version": "3.2", "modified": "m", "new_sha256": fake(b"n")}]})).unwrap();
    assert_eq!(with.overwrite[0].remote_sha256, "");
    assert!(with.validate().is_ok());
    let r: SinkResult = serde_json::from_value(json!({"outcome": "done", "summary": "ok"})).unwrap();
    assert!(r.stale.is_empty());
}

// spec: EXT-321
#[test]
fn ext_321_the_stale_keys_of_a_result_are_cut_and_made_plain() {
    let r = SinkResult { outcome: SinkOutcome::Partly, counts: Vec::new(), summary: String::new(), lines: Vec::new(), stale: (0..MAX_STALE + 5).map(|i| format!("n{i}\n.md")).collect() };
    let c = r.cleaned();
    assert_eq!(c.stale.len(), MAX_STALE);
    assert!(c.stale.iter().all(|k| !k.contains('\n')));
}
