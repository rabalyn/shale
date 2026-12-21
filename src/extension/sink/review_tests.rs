//! EXT-328, EXT-330, XWIKI-186 (#1414, #1179): what the host makes of the add-on's review before anything is drawn: the real SHA-256, the keys that were asked,
//! a review that was not made, and a sink that does not give one.

use super::review::{check, offered, review, Review};
use super::run::RunDirs;
use super::testkit::{decl, launcher as sink, plan_of, values, Script, ADDON};
use crate::busy::Cancel;
use crate::digest::sha256_hex;
use crate::sinks::review_window::Reviewed;
use serde_json::json;
use shale_source_protocol::framing::MAX_LINE;
use shale_source_protocol::{feature, ReviewPage, ReviewState, ReviewText, SinkDecl, SinkOutcome, SinkReviewed};
use std::collections::HashSet;
use test_dir::TestDir;

fn text(t: &str) -> ReviewText {
    ReviewText { sha256: sha256_hex(t.as_bytes()), bytes: t.len() as u64, text: Some(t.to_string()), ..ReviewText::default() }
}

fn page(key: &str, new: ReviewText) -> ReviewPage {
    ReviewPage { key: key.into(), reference: format!("Main.{key}"), state: ReviewState::Changed, refusal: None, remote: None, remote_text: ReviewText::default(), new_text: new, files: vec![], files_over: false }
}

fn set(keys: &[&str]) -> HashSet<String> {
    keys.iter().map(|k| k.to_string()).collect()
}

// spec: EXT-330
#[test]
fn ext_330_the_host_checks_the_answer_with_the_real_hash_the_asked_keys_and_keeps_hidden_characters_for_the_drawing() {
    let hidden = "line\u{202E}evil\u{200B}\u{7}\nnext";
    let mut lying = page("b.md", text("what is shown"));
    lying.new_text.sha256 = sha256_hex(b"what the confirmation would cover");
    let answer = SinkReviewed { outcome: SinkOutcome::Done, summary: String::new(), pages: vec![page("a.md", text(hidden)), lying, page("not-asked.md", text("x")), page("c.md", text("c"))] };
    let c = check(answer, &set(&["a.md", "b.md", "c.md"]), &set(&["a.md", "b.md", "c.md"]));
    assert!(c.done());
    let keys: Vec<&str> = c.pages.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, ["a.md", "c.md"], "a key nobody asked for and a text that does not match its hash are dropped");
    assert_eq!(c.pages[0].new_text.text.as_deref(), Some(hidden), "nothing is removed from the text: the window draws the hidden characters as placeholders");
    assert_eq!(c.dropped.len(), 2, "{:?}", c.dropped);
    assert!(c.dropped.iter().all(|l| !l.contains("what is shown") && !l.contains("evil")), "no text of a page in a line for the log");
}

// spec: EXT-328, XWIKI-186
#[test]
fn xwiki_186_a_review_that_was_not_made_has_no_pages_and_says_why_in_one_plain_line() {
    let answer = SinkReviewed { outcome: SinkOutcome::Auth, summary: "the login\nwas refused\u{1b}[31m".into(), pages: vec![page("a.md", text("x"))] };
    let c = check(answer, &set(&["a.md"]), &set(&["a.md"]));
    assert!(!c.done() && c.pages.is_empty(), "no page of a failed review is offered, so no overwrite");
    assert_eq!(c.outcome, SinkOutcome::Auth);
    assert!(!c.summary.contains(['\n', '\u{1b}']));
}

// spec: EXT-328, XWIKI-186
#[test]
fn xwiki_186_a_sink_is_asked_for_a_review_only_when_its_manifest_says_so() {
    let decl = |extra: serde_json::Value| -> SinkDecl {
        let mut v = json!({"id": "push", "name": "T", "push_label": "P"});
        v.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        serde_json::from_value(v).unwrap()
    };
    assert!(!offered(&decl(json!({}))), "an older add-on has no review and works as today");
    assert!(offered(&decl(json!({"review": true}))));
    let failed = Reviewed::failed("no network");
    assert!(!failed.done() && failed.pages.is_empty());
}

// spec: EXT-201, EXT-328
#[test]
fn ext_201_a_review_whose_line_is_too_long_says_it_was_not_asked_and_does_not_blame_the_add_on() {
    let dir = TestDir::new("sink-review-too-long");
    let (vault, data) = (dir.join("vault"), dir.join("data"));
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    let plan = plan_of(&dir, &[("A.md", "# A")]);
    let mut settings = values("https://wiki.example.test");
    settings.insert("note".to_string(), serde_json::Value::String("x".repeat(MAX_LINE)));
    let (launcher, _) = sink(Script { features: vec![feature::SINKS, feature::SINK_REVIEW], ..Script::default() });
    let job = Review::new(ADDON, decl(), settings, vault, plan, RunDirs::new(&data, ADDON, "review"), vec!["A.md".to_string()]);
    let reviewed = review(launcher, job, &Cancel::default());
    let s = &reviewed.summary;
    // the break: take the `MESSAGE_TOO_LONG` arm out of the answer match in `run` (src/extension/sink/review.rs) and the failure says "the add-on stopped the review"
    assert!(s.starts_with("The review was not asked: what Shale has to tell the add-on about this review is too long (") && s.contains(&format!("bytes, at most {MAX_LINE}")), "{s}");
    assert!(!s.contains("stopped") && !s.contains("xxxx"), "{s}");
    assert!(!reviewed.done() && reviewed.pages.is_empty());
}
