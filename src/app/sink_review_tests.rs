//! The tests of the review window of a sink push (XWIKI-179, XWIKI-183, XWIKI-184, XWIKI-192).

use super::*;
use crate::sinks::links::Linked;
use shale_source_protocol::{Refusal, RefusalKind, ReviewRemote, ReviewText, SinkOutcome};

const H: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const H2: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const H3: &str = "3333333333333333333333333333333333333333333333333333333333333333";

fn linked(key: &str, standing: Standing) -> Linked {
    Linked { key: key.into(), title: key.into(), standing, private: false }
}

/// `a.md` links to the published `p.md`.
fn links(k: &str) -> Vec<Linked> {
    if k == "a.md" {
        vec![linked("p.md", Standing::Published)]
    } else {
        Vec::new()
    }
}

fn page(key: &str, state: ReviewState, new: (&str, &str)) -> ReviewPage {
    let text = |sha: &str, t: &str| ReviewText { sha256: sha.into(), bytes: t.len() as u64, text: Some(t.into()), ..ReviewText::default() };
    let refused = state == ReviewState::Refused;
    ReviewPage {
        key: key.into(),
        reference: key.into(),
        state,
        refusal: refused.then(|| Refusal { kind: RefusalKind::RemoteChanged, why: "changed".into() }),
        remote: refused.then(|| ReviewRemote { version: "3.2".into(), author: "ada".into(), modified: "m".into() }),
        remote_text: if refused { text(H, "Guide\n\nold") } else { ReviewText::default() },
        new_text: text(new.0, new.1),
        files: Vec::new(),
        files_over: false,
    }
}

fn ui(mode: Mode, roots: &[&str]) -> ReviewUi {
    let decl: SinkDecl = serde_json::from_value(serde_json::json!({"id": "push", "name": "Test sink", "push_label": "Push", "review": true})).unwrap();
    let window = Window::new(mode, roots.iter().map(|r| r.to_string()).collect(), true, BTreeSet::new());
    ReviewUi {
        addon: "x".into(),
        decl,
        window,
        finder: None,
        full: false,
        stage: Stage::Shown,
        task: None,
        go: None,
        problem: None,
        diff: None,
        memory: PathBuf::new(),
        held: BTreeSet::new(),
        world: (PathBuf::new(), String::new()),
        loading: None,
    }
}

/// The review of what the window wants now arrives, with `pages` and the hashes of their notes.
fn review(ui: &mut ReviewUi, pages: Vec<ReviewPage>, hashes: &[(&str, &str)]) {
    let keys = ui.window.want_review(&links).expect("a review is wanted");
    let reviewed = Reviewed { outcome: SinkOutcome::Done, summary: String::new(), pages, dropped: Vec::new() };
    let done = Done { keys: keys.clone(), reviewed: Some(reviewed), hashes: hashes.iter().map(|(k, h)| (k.to_string(), h.to_string())).collect(), left_out: Vec::new() };
    arrived(ui, (keys, Ok(done)), &links);
}

fn compared(ui: &mut ReviewUi, keys: Vec<String>, hashes: &[(&str, &str)]) {
    let done = Done { keys: keys.clone(), reviewed: None, hashes: hashes.iter().map(|(k, h)| (k.to_string(), h.to_string())).collect(), left_out: Vec::new() };
    arrived(ui, (keys, Ok(done)), &links);
}

fn spawned(step: Option<Step>) -> Vec<String> {
    match step {
        Some(Step::Spawn(keys, _, false)) => keys,
        _ => panic!("the comparison was not started"),
    }
}

// spec: XWIKI-184, XWIKI-189
#[test]
fn xwiki_184_pressing_with_a_published_linked_note_that_does_not_go_compares_what_is_sent_and_goes_on() {
    let mut u = ui(Mode::BeforePush, &["a.md"]);
    review(&mut u, vec![page("a.md", ReviewState::Changed, (H2, "Guide\n\nnew")), page("p.md", ReviewState::Same, (H2, "x"))], &[("a.md", "h-a"), ("p.md", "h-p")]);
    u.window.confirm_plain(true, &links);
    let keys = spawned(press(&mut u, &links));
    assert_eq!(keys, ["a.md"], "p is linked and published and does not go: its hash is not compared");
    assert!(u.stage == Stage::Comparing && u.go.is_some());
    compared(&mut u, keys.clone(), &[("a.md", "h-a")]);
    assert!(u.stage == Stage::Comparing && u.go.is_some(), "nothing moved: the push goes on");
    // the same press, and a note that is sent changed meanwhile: the window is back at its start, nothing was written
    let mut u = ui(Mode::BeforePush, &["a.md"]);
    review(&mut u, vec![page("a.md", ReviewState::Changed, (H2, "x")), page("p.md", ReviewState::Same, (H2, "x"))], &[("a.md", "h-a"), ("p.md", "h-p")]);
    u.window.confirm_plain(true, &links);
    let keys = spawned(press(&mut u, &links));
    compared(&mut u, keys, &[("a.md", "h-other")]);
    assert!(u.stage == Stage::Shown && u.go.is_none() && u.problem.as_deref().is_some_and(|p| p.contains("a.md changed")), "{:?}", u.problem);
}

// spec: XWIKI-184, XWIKI-189
#[test]
fn xwiki_184_the_window_of_a_report_compares_the_ticked_pages_and_the_push_gets_their_hashes() {
    let mut u = ui(Mode::OverwriteOnly, &["a.md", "p.md"]);
    review(&mut u, vec![page("a.md", ReviewState::Refused, (H2, "x")), page("p.md", ReviewState::Refused, (H2, "x"))], &[("a.md", "h-a"), ("p.md", "h-p")]);
    u.window.tick_overwrite("a.md", true, &links).unwrap();
    let keys = spawned(press(&mut u, &links));
    assert_eq!(keys, ["a.md"], "the pages to overwrite are what is sent, though no note goes");
    assert_eq!(u.go.as_ref().unwrap().hashes.keys().collect::<Vec<_>>(), ["a.md"], "the push has a note hash to compare");
    compared(&mut u, keys, &[("a.md", "h-a")]);
    assert!(u.stage == Stage::Comparing && u.go.is_some(), "it goes on");
}

// spec: XWIKI-179
#[test]
fn xwiki_179_a_page_that_cannot_be_loaded_does_not_stay_loading_and_is_shown_anew() {
    let mut u = ui(Mode::OverwriteOnly, &["a.md"]);
    review(&mut u, vec![page("a.md", ReviewState::Refused, (H2, "x"))], &[("a.md", "h-a")]);
    u.window.tick_overwrite("a.md", true, &links).unwrap();
    u.loading = Some("a.md".into());
    // the load ended with nothing: `loading` is gone, the page is shown anew and its tick is taken back
    arrived(&mut u, (vec!["a.md".into()], Err(Failed::Task("no".into()))), &links);
    assert!(u.loading.is_none() && !u.window.is_overwrite_ticked("a.md"));
    review(&mut u, vec![page("a.md", ReviewState::Refused, (H2, "x"))], &[("a.md", "h-a")]);
    u.window.tick_overwrite("a.md", true, &links).unwrap();
    let keys = spawned(press(&mut u, &links));
    assert!(u.loading.is_none() && keys == ["a.md"], "a comparison starts with no page marked as loading");
}

// spec: XWIKI-192
#[test]
fn xwiki_192_a_note_the_plan_leaves_out_is_said_in_the_window_and_the_push_is_not_started_behind_it() {
    let mut u = ui(Mode::BeforePush, &["a.md", "big.md"]);
    let keys = u.window.want_review(&links).unwrap();
    assert_eq!(keys, ["a.md", "big.md", "p.md"]);
    let reviewed = Reviewed { outcome: SinkOutcome::Done, summary: String::new(), pages: vec![page("a.md", ReviewState::Same, (H2, "x")), page("p.md", ReviewState::Same, (H2, "x"))], dropped: Vec::new() };
    let done = Done { keys: keys.clone(), reviewed: Some(reviewed), hashes: BTreeMap::new(), left_out: vec![("big.md".to_string(), "too big: 11 MB is over the limit of 10 MB".to_string())] };
    arrived(&mut u, (keys, Ok(done)), &links);
    // the break: pass `Vec::new()` instead of `d.left_out` to `review_arrived` in `arrived_in` and the note is not said, and it goes
    let l = u.window.listing(&links);
    assert_eq!(l.left_out, [("big.md".to_string(), "too big: 11 MB is over the limit of 10 MB".to_string())]);
    assert!(!nothing_to_decide(&l, false), "this alone opens the window: nothing else is to decide");
    assert!(nothing_to_decide(&Listing::default(), false) && !nothing_to_decide(&Listing::default(), true));
    // the review of the smaller set follows (it is the only one more), and then the window is stable
    review(&mut u, vec![page("a.md", ReviewState::Same, (H2, "x")), page("p.md", ReviewState::Same, (H2, "x"))], &[("a.md", "h-a")]);
    assert!(u.window.want_review(&links).is_none());
    assert_eq!(u.window.going(&links), ["a.md"]);
    assert!(!nothing_to_decide(&u.window.listing(&links), false), "still said: the list is sticky until a note changes");
    // every note that goes is left out: nothing goes, the button is off and says 0
    let mut none = ui(Mode::BeforePush, &["big.md"]);
    let keys = none.window.want_review(&links).unwrap();
    let done = Done {
        keys: keys.clone(),
        reviewed: Some(Reviewed { outcome: SinkOutcome::Done, summary: String::new(), pages: Vec::new(), dropped: Vec::new() }),
        hashes: BTreeMap::new(),
        left_out: vec![("big.md".to_string(), "too big".to_string())],
    };
    arrived(&mut none, (keys, Ok(done)), &links);
    assert!(none.window.want_review(&links).is_none(), "nothing is asked about: no review");
    let b = none.window.button(&links);
    assert!(!b.enabled && b.label == "Publish 0 pages" && press(&mut none, &links).is_none());
}

// spec: XWIKI-183
#[test]
fn xwiki_183_the_words_for_a_text_too_large_to_show_give_the_limit_of_the_protocol_and_what_to_do() {
    let words = too_large_words();
    assert!(words.contains(&format!("{} KB", shale_source_protocol::MAX_REVIEW_TEXT / 1024)) && words.contains("cannot be overwritten from here"), "{words}");
    assert!(words.contains("by hand") && words.contains("smaller"), "{words}");
}

// spec: XWIKI-183
#[test]
fn xwiki_183_the_open_diff_is_made_again_after_a_new_review_and_closed_when_the_page_is_gone() {
    let mut u = ui(Mode::OverwriteOnly, &["a.md"]);
    review(&mut u, vec![page("a.md", ReviewState::Refused, (H2, "Guide\n\nnew"))], &[("a.md", "h-a")]);
    u.diff = diff_of(&u.window, "a.md");
    let shows = |u: &ReviewUi, text: &str| u.diff.as_ref().is_some_and(|d| d.rows.iter().any(|r| r.right.as_ref().is_some_and(|(_, spans)| spans.iter().any(|s| s.text.contains(text)))));
    assert!(shows(&u, "new"));
    // a second review: Shale would write other text now
    u.window.changed(&[]);
    review(&mut u, vec![page("a.md", ReviewState::Refused, (H3, "Guide\n\nnewer"))], &[("a.md", "h-a")]);
    assert!(shows(&u, "newer") && u.diff.as_ref().unwrap().from.1 == H3, "what is on screen is the text the box beside it stands for");
    // changed(): the page is not there until the next review, and the picture goes
    u.window.changed(&["a.md".to_string()]);
    refresh_diff(&mut u);
    assert!(u.diff.is_none());
}
