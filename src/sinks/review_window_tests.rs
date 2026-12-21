use super::links::{Linked, Standing};
use super::review_window::{LinkSource, Mode, Reviewed, Window};
use shale_source_protocol::{Refusal, RefusalKind, ReviewPage, ReviewRemote, ReviewState, ReviewText, SinkOutcome, MAX_REVIEW_PAGES, MAX_REVIEW_TEXT};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const OLD: &str = "1111111111111111111111111111111111111111111111111111111111111111";
const NEW: &str = "2222222222222222222222222222222222222222222222222222222222222222";
const NEWER: &str = "3333333333333333333333333333333333333333333333333333333333333333";

fn linked(key: &str, standing: Standing) -> Linked {
    Linked { key: key.into(), title: key.trim_end_matches(".md").into(), standing, private: false }
}

/// A vault of notes by key: the links of each, with the standing of the target.
struct Vault(HashMap<&'static str, Vec<Linked>>);

impl LinkSource for Vault {
    fn links(&self, key: &str) -> Vec<Linked> {
        self.0.get(key).cloned().unwrap_or_default()
    }
}

fn vault() -> Vault {
    Vault(HashMap::from([
        ("a.md", vec![linked("b.md", Standing::Unmarked), linked("p.md", Standing::Published), linked("x.md", Standing::Cannot("it says xwiki: false".into())), linked("m.md", Standing::Unmarked)]),
        ("b.md", vec![linked("a.md", Standing::Published), linked("c.md", Standing::Unmarked)]),
        ("c.md", vec![linked("b.md", Standing::Unmarked)]),
    ]))
}

fn page(key: &str, state: ReviewState, new_sha: &str) -> ReviewPage {
    let text = |sha: &str| ReviewText { sha256: sha.into(), bytes: 3, text: Some("abc".into()), ..ReviewText::default() };
    let refused = state == ReviewState::Refused;
    ReviewPage {
        key: key.into(),
        reference: format!("Main.{key}"),
        state,
        refusal: refused.then(|| Refusal { kind: RefusalKind::RemoteChanged, why: "changed".into() }),
        remote: refused.then(|| ReviewRemote { version: "3.2".into(), author: "ada".into(), modified: "2026-12-14T09:00:00.000Z".into() }),
        remote_text: if refused { text(OLD) } else { ReviewText::default() },
        new_text: text(new_sha),
        files: Vec::new(),
        files_over: false,
    }
}

fn reviewed(pages: Vec<ReviewPage>) -> Reviewed {
    Reviewed { outcome: SinkOutcome::Done, summary: String::new(), pages, dropped: Vec::new() }
}

fn window() -> Window {
    Window::new(Mode::BeforePush, vec!["a.md".into()], true, BTreeSet::new())
}

/// Asks and answers the review for what the window wants now.
fn answer(w: &mut Window, v: &Vault, pages: Vec<ReviewPage>) {
    let keys = w.want_review(v).expect("a review is wanted");
    assert!(w.review_arrived(&keys, reviewed(pages), BTreeMap::from([("a.md".to_string(), "h-a".to_string())]), Vec::new(), v));
}

// spec: XWIKI-179
#[test]
fn xwiki_179_nothing_is_ticked_by_default_and_a_push_with_nothing_to_decide_needs_no_window() {
    let v = vault();
    let mut w = window();
    assert_eq!(w.going(&v), ["a.md"]);
    assert!(!w.is_ticked("b.md") && !w.is_ticked("p.md"));
    answer(&mut w, &v, vec![page("a.md", ReviewState::Changed, NEW), page("p.md", ReviewState::Same, NEW)]);
    let l = w.listing(&v);
    assert!(l.along.is_empty(), "a published page that is up to date is not shown");
    assert!(l.refused.is_empty());
    assert!(w.go(&v).is_none() || w.button(&v).enabled);
    // a vault whose links are all up to date and published has nothing to ask
    let quiet = Vault(HashMap::from([("a.md", vec![linked("p.md", Standing::Published)])]));
    let w2 = window();
    assert!(w2.listing(&quiet).unmarked.is_empty() && w2.listing(&quiet).plain_asked.is_empty());
}

// spec: XWIKI-180
#[test]
fn xwiki_180_a_tick_brings_the_links_of_the_note_in_an_untick_takes_them_back_and_a_cycle_is_followed_once() {
    let v = vault();
    let mut w = window();
    w.tick("b.md", true, &v).unwrap();
    assert_eq!(w.going(&v), ["a.md", "b.md"], "a cycle a -> b -> a is followed once");
    w.tick("c.md", true, &v).unwrap();
    assert_eq!(w.going(&v), ["a.md", "b.md", "c.md"], "c is linked only from b");
    w.tick("b.md", false, &v).unwrap();
    assert_eq!(w.going(&v), ["a.md"], "c was ticked but only b brought it: it is not reached any more");
    assert!(w.tick("x.md", true, &v).is_err(), "a note that cannot be marked cannot be ticked");
    assert!(w.tick("zzz.md", true, &v).is_err(), "nor one that no note that goes links to");
}

// spec: XWIKI-180
#[test]
fn xwiki_180_an_unticked_unmarked_note_is_never_asked_about_and_published_linked_notes_are() {
    let v = vault();
    let mut w = window();
    assert_eq!(w.ask_keys(&v), ["a.md", "p.md"], "b, m and x are not asked: nothing about them reaches the add-on");
    w.tick("b.md", true, &v).unwrap();
    assert_eq!(w.ask_keys(&v), ["a.md", "b.md", "p.md"]);
    let off = Window::new(Mode::BeforePush, vec!["a.md".into()], false, BTreeSet::new());
    assert!(off.ask_keys(&v).is_empty(), "a sink without a review is asked nothing");
}

// spec: XWIKI-179
#[test]
fn xwiki_179_after_a_tick_the_review_is_asked_again_until_it_is_there_the_button_is_off_and_an_older_answer_is_dropped() {
    let v = vault();
    let mut w = window();
    let first = w.want_review(&v).unwrap();
    assert!(w.pending(&v) && !w.button(&v).enabled, "checking…");
    assert!(w.want_review(&v).is_none(), "one review is on its way");
    w.tick("b.md", true, &v).unwrap();
    assert!(!w.review_arrived(&first, reviewed(vec![]), BTreeMap::new(), Vec::new(), &v), "an answer for the set before the tick is dropped");
    assert!(w.pending(&v));
    let second = w.want_review(&v).unwrap();
    assert!(second.contains(&"b.md".to_string()));
    assert!(w.review_arrived(&second, reviewed(vec![page("a.md", ReviewState::Changed, NEW)]), BTreeMap::new(), Vec::new(), &v));
    assert!(!w.pending(&v));
}

// spec: XWIKI-181
#[test]
fn xwiki_181_a_link_that_stays_unmarked_needs_the_confirmation_and_a_remembered_one_is_folded() {
    let v = vault();
    let mut w = Window::new(Mode::BeforePush, vec!["a.md".into()], false, BTreeSet::from([("a.md".to_string(), "m.md".to_string())]));
    let l = w.listing(&v);
    let asked: Vec<&str> = l.plain_asked.iter().map(|(_, t)| t.key.as_str()).collect();
    assert_eq!(asked, ["b.md", "x.md"]);
    assert_eq!(l.plain_folded.len(), 1, "confirmed once for the same note and target: listed folded");
    assert!(!w.button(&v).enabled, "off until the confirmation is ticked, with no review at all");
    w.confirm_plain(true, &v);
    assert!(w.button(&v).enabled);
    let go = w.go(&v).unwrap();
    assert_eq!(go.remember, [("a.md".to_string(), "b.md".to_string()), ("a.md".to_string(), "x.md".to_string())]);
    // ticking b brings its link to c, and b is not plain text any more
    w.tick("b.md", true, &v).unwrap();
    let asked: Vec<String> = w.listing(&v).plain_asked.iter().map(|(f, t)| format!("{f}>{}", t.key)).collect();
    assert_eq!(asked, ["a.md>x.md", "b.md>c.md"]);
}

// spec: XWIKI-179
#[test]
fn xwiki_179_the_button_names_what_happens_with_numbers_and_marks_only_ticked_unmarked_notes() {
    let v = vault();
    let mut w = Window::new(Mode::BeforePush, vec!["a.md".into()], true, BTreeSet::new());
    w.confirm_plain(true, &v);
    answer(&mut w, &v, vec![page("a.md", ReviewState::Changed, NEW), page("p.md", ReviewState::New, NEW)]);
    assert_eq!(w.button(&v).label, "Publish 1 page");
    w.tick("p.md", true, &v).unwrap();
    w.tick("b.md", true, &v).unwrap();
    assert!(!w.plain_confirmed(&v), "the tick put c on the list: the confirmation does not cover it");
    w.confirm_plain(true, &v);
    answer(&mut w, &v, vec![page("a.md", ReviewState::Changed, NEW), page("b.md", ReviewState::New, NEW), page("p.md", ReviewState::New, NEW)]);
    assert_eq!(w.button(&v).label, "Publish 3 pages");
    let go = w.go(&v).unwrap();
    assert_eq!(go.only, ["a.md", "b.md", "p.md"]);
    assert_eq!(go.mark, ["b.md"], "p.md is published already, b.md is marked");
    assert!(go.overwrite.is_empty());
}

// spec: XWIKI-183
#[test]
fn xwiki_183_an_overwrite_is_ticked_only_for_a_refused_page_with_a_review_and_the_button_says_so() {
    let v = vault();
    let mut w = window();
    w.confirm_plain(true, &v);
    assert!(w.tick_overwrite("a.md", true, &v).is_err(), "no review yet");
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Same, NEW)]);
    assert_eq!(w.listing(&v).refused, ["a.md"]);
    assert!(w.tick_overwrite("p.md", true, &v).is_err(), "a page that is not refused cannot be overwritten");
    w.tick_overwrite("a.md", true, &v).unwrap();
    assert_eq!(w.button(&v).label, "Publish 1 page, overwrite 1");
    let go = w.go(&v).unwrap();
    assert_eq!((go.overwrite.len(), go.overwrite[0].version.as_str(), go.overwrite[0].new_sha256.as_str()), (1, "3.2", NEW));
}

// spec: XWIKI-179
#[test]
fn xwiki_179_a_later_tick_that_changes_the_text_takes_the_overwrite_tick_back_and_says_why() {
    let v = vault();
    let mut w = window();
    w.confirm_plain(true, &v);
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Same, NEW)]);
    w.tick_overwrite("a.md", true, &v).unwrap();
    w.tick("b.md", true, &v).unwrap();
    assert!(w.is_overwrite_ticked("a.md"), "until the new review is there");
    assert!(!w.button(&v).enabled, "the button is off while it is");
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEWER), page("b.md", ReviewState::New, NEW), page("p.md", ReviewState::Same, NEW)]);
    assert!(!w.is_overwrite_ticked("a.md"));
    assert_eq!(w.taken_back.len(), 1);
    assert!(w.taken_back[0].1.contains("changed after you ticked"));
}

// spec: XWIKI-186
#[test]
fn xwiki_186_a_failed_review_offers_the_plain_push_and_no_overwrite() {
    let v = vault();
    let mut w = window();
    w.confirm_plain(true, &v);
    let keys = w.want_review(&v).unwrap();
    let failed = Reviewed { outcome: SinkOutcome::Failed, summary: "no network".into(), pages: Vec::new(), dropped: Vec::new() };
    assert!(w.review_arrived(&keys, failed, BTreeMap::new(), Vec::new(), &v));
    assert_eq!(w.failure(), Some("no network"));
    assert!(w.want_review(&v).is_none(), "it is not asked again in a loop");
    assert!(w.button(&v).enabled, "the plain push stays possible");
    assert!(w.tick_overwrite("a.md", true, &v).is_err());
    assert!(w.go(&v).unwrap().overwrite.is_empty());
}

// spec: XWIKI-184
#[test]
fn xwiki_184_a_note_that_is_not_the_one_reviewed_is_found_and_its_review_and_tick_are_dropped() {
    let v = vault();
    let mut w = window();
    w.confirm_plain(true, &v);
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Same, NEW)]);
    w.tick_overwrite("a.md", true, &v).unwrap();
    assert!(w.moved(&["a.md".to_string()], &BTreeMap::from([("a.md".to_string(), "h-a".to_string())])).is_empty());
    assert_eq!(w.moved(&["a.md".to_string()], &BTreeMap::from([("a.md".to_string(), "h-other".to_string())])), ["a.md"]);
    w.changed(&["a.md".to_string()]);
    assert!(!w.is_overwrite_ticked("a.md") && w.changed_meanwhile.contains("a.md"));
    assert!(w.pending(&v), "shown again: a new review is asked");
}

// spec: XWIKI-179
#[test]
fn xwiki_179_the_window_of_a_report_lists_only_the_refused_pages_and_the_button_is_off_until_one_is_ticked() {
    let v = vault();
    let mut w = Window::new(Mode::OverwriteOnly, vec!["a.md".into(), "p.md".into()], true, BTreeSet::new());
    assert!(w.going(&v).is_empty() && w.listing(&v).unmarked.is_empty());
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Refused, NEW)]);
    assert_eq!(w.listing(&v).refused, ["a.md", "p.md"]);
    assert!(!w.button(&v).enabled && w.button(&v).label == "Overwrite 0 pages");
    w.tick_overwrite("p.md", true, &v).unwrap();
    assert!(w.button(&v).enabled && w.button(&v).label == "Overwrite 1 page");
    assert!(w.go(&v).unwrap().only.is_empty(), "nothing else is pushed");
}

// spec: EXT-328, XWIKI-183
#[test]
fn xwiki_183_a_page_whose_texts_were_left_out_cannot_be_ticked_until_it_is_loaded_and_only_the_same_page_replaces_it() {
    let v = vault();
    let mut w = window();
    w.confirm_plain(true, &v);
    let mut omitted = page("a.md", ReviewState::Refused, NEW);
    omitted.remote_text.text = None;
    omitted.remote_text.text_omitted = true;
    omitted.new_text.text = None;
    omitted.new_text.text_omitted = true;
    answer(&mut w, &v, vec![omitted, page("p.md", ReviewState::Same, NEW)]);
    assert!(w.tick_overwrite("a.md", true, &v).is_err(), "not before its texts are there");
    // another page (its text changed since) does not replace it
    let mut other = page("a.md", ReviewState::Refused, NEWER);
    other.remote_text.sha256 = OLD.into();
    assert!(!w.loaded(other));
    assert!(w.tick_overwrite("a.md", true, &v).is_err());
    // the same page with its texts does
    assert!(w.loaded(page("a.md", ReviewState::Refused, NEW)));
    w.tick_overwrite("a.md", true, &v).unwrap();
    assert_eq!(w.go(&v).unwrap().overwrite.len(), 1);
}

// spec: XWIKI-180, XWIKI-182, XWIKI-184
#[test]
fn xwiki_182_ticking_an_unmarked_note_and_overwriting_a_page_that_links_to_it_goes_through_in_one_go() {
    let v = vault();
    let mut w = window();
    w.confirm_plain(true, &v);
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Same, NEW)]);
    w.tick_overwrite("a.md", true, &v).unwrap();
    // the tick changes the text a.md would get (the link to b is a link now): the review comes again, the tick is taken back and made again
    w.tick("b.md", true, &v).unwrap();
    assert!(!w.button(&v).enabled);
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEWER), page("b.md", ReviewState::New, NEW), page("p.md", ReviewState::Same, NEW)]);
    assert!(w.taken_back.iter().any(|(k, _)| k == "a.md"));
    w.tick_overwrite("a.md", true, &v).unwrap();
    w.confirm_plain(true, &v);
    let go = w.go(&v).unwrap();
    assert_eq!((go.only.as_slice(), go.mark.as_slice()), (["a.md".to_string(), "b.md".to_string()].as_slice(), ["b.md".to_string()].as_slice()));
    assert_eq!((go.overwrite[0].key.as_str(), go.overwrite[0].new_sha256.as_str(), go.overwrite[0].version.as_str()), ("a.md", NEWER, "3.2"), "the confirmation carries the text of the second review");
}

// spec: XWIKI-180
#[test]
fn xwiki_180_a_private_note_that_nobody_ticked_is_not_asked_about_and_ticked_it_is_labelled_private() {
    let mut private = linked("m.md", Standing::Unmarked);
    private.private = true;
    let v = Vault(HashMap::from([("a.md", vec![private, linked("p.md", Standing::Published)])]));
    let mut w = window();
    assert_eq!(w.ask_keys(&v), ["a.md", "p.md"], "no key or name of the private note goes to the add-on");
    assert!(w.listing(&v).unmarked[0].linked.private);
    w.tick("m.md", true, &v).unwrap();
    assert!(w.ask_keys(&v).contains(&"m.md".to_string()));
}

/// Asks and answers the review for what the window wants now, with the hashes `hashes`.
fn answer_with(w: &mut Window, v: &Vault, pages: Vec<ReviewPage>, hashes: &[(&str, &str)]) {
    let keys = w.want_review(v).expect("a review is wanted");
    assert!(w.review_arrived(&keys, reviewed(pages), hashes.iter().map(|(k, h)| (k.to_string(), h.to_string())).collect(), Vec::new(), v));
}

// spec: XWIKI-183
#[test]
fn xwiki_183_a_page_whose_note_is_unticked_or_falls_out_is_not_overwritten_and_ticking_it_again_does_not_bring_the_tick_back() {
    let v = vault();
    let mut w = window();
    w.tick("p.md", true, &v).unwrap();
    answer(&mut w, &v, vec![page("a.md", ReviewState::Changed, NEW), page("p.md", ReviewState::Refused, NEW)]);
    w.tick_overwrite("p.md", true, &v).unwrap();
    w.confirm_plain(true, &v);
    assert_eq!(w.button(&v).label, "Publish 2 pages, overwrite 1");
    // the note is unticked: its page is not listed any more and is not overwritten
    w.tick("p.md", false, &v).unwrap();
    assert!(!w.is_overwrite_ticked("p.md") && w.taken_back.iter().any(|(k, _)| k == "p.md"));
    let go = w.go(&v).expect("the review still holds: p stays in the set asked, as a published note a note links to");
    assert!(go.overwrite.is_empty() && !go.sent.contains(&"p.md".to_string()) && !go.only.contains(&"p.md".to_string()), "{go:?}");
    // ticked again: the old tick does not come back
    w.tick("p.md", true, &v).unwrap();
    assert!(!w.is_overwrite_ticked("p.md") && w.go(&v).unwrap().overwrite.is_empty());
    // a page that falls out because the note that brought it was unticked
    let mut w = window();
    w.tick("b.md", true, &v).unwrap();
    w.tick("c.md", true, &v).unwrap();
    answer(&mut w, &v, vec![page("a.md", ReviewState::Changed, NEW), page("b.md", ReviewState::New, NEW), page("c.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Same, NEW)]);
    w.tick_overwrite("c.md", true, &v).unwrap();
    w.tick("b.md", false, &v).unwrap();
    assert!(!w.is_overwrite_ticked("c.md"), "c is reached only through b");
    w.tick("b.md", true, &v).unwrap();
    assert!(!w.is_overwrite_ticked("c.md"), "and b ticked again does not bring the tick back");
}

// spec: XWIKI-181
#[test]
fn xwiki_181_the_confirmation_is_for_the_links_that_were_on_the_list_and_not_for_one_a_later_tick_brought() {
    let v = vault();
    let mut w = Window::new(Mode::BeforePush, vec!["a.md".into()], false, BTreeSet::new());
    w.confirm_plain(true, &v);
    assert!(w.plain_confirmed(&v) && w.button(&v).enabled);
    w.tick("b.md", true, &v).unwrap();
    assert!(!w.plain_confirmed(&v), "b brought c onto the list, which nobody confirmed");
    assert!(!w.button(&v).enabled && w.go(&v).is_none(), "so nothing is published or remembered");
    w.confirm_plain(true, &v);
    assert!(w.go(&v).unwrap().remember.iter().any(|(f, t)| (f.as_str(), t.as_str()) == ("b.md", "c.md")), "now c was confirmed, as shown");
    w.tick("b.md", false, &v).unwrap();
    assert!(!w.plain_confirmed(&v), "b is on the list again, and was not in what was confirmed");
    w.confirm_plain(false, &v);
    assert!(!w.button(&v).enabled);
}

// spec: XWIKI-184
#[test]
fn xwiki_184_the_comparison_is_for_exactly_the_keys_that_are_sent_in_both_modes() {
    let v = vault();
    // a note that goes, and a published note it links to that does not go: its hash is in the review and not in the comparison
    let mut w = window();
    w.confirm_plain(true, &v);
    answer_with(&mut w, &v, vec![page("a.md", ReviewState::Changed, NEW), page("p.md", ReviewState::Same, NEW)], &[("a.md", "h-a"), ("p.md", "h-p")]);
    let go = w.go(&v).unwrap();
    assert_eq!(go.sent, ["a.md"]);
    assert_eq!(go.hashes, BTreeMap::from([("a.md".to_string(), "h-a".to_string())]), "the push compares what it sends");
    let now = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> { pairs.iter().map(|(k, h)| (k.to_string(), h.to_string())).collect() };
    assert!(w.moved(&go.sent, &now(&[("a.md", "h-a")])).is_empty(), "p does not go: its hash is not asked and not compared");
    assert_eq!(w.moved(&go.sent, &now(&[("a.md", "h-a2"), ("p.md", "h-p")])), ["a.md"]);
    assert_eq!(w.moved(&go.sent, &now(&[])), ["a.md"], "a note that is not in the plan now counts as moved");
    // the window of a report: nothing goes, the ticked pages are sent and compared
    let mut o = Window::new(Mode::OverwriteOnly, vec!["a.md".into(), "p.md".into()], true, BTreeSet::new());
    answer_with(&mut o, &v, vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Refused, NEW)], &[("a.md", "h-a"), ("p.md", "h-p")]);
    o.tick_overwrite("a.md", true, &v).unwrap();
    let go = o.go(&v).unwrap();
    assert_eq!((go.only.is_empty(), go.sent.as_slice()), (true, ["a.md".to_string()].as_slice()));
    assert_eq!(go.hashes, BTreeMap::from([("a.md".to_string(), "h-a".to_string())]), "the push has a note hash to compare");
    assert!(o.moved(&go.sent, &now(&[("a.md", "h-a")])).is_empty(), "p is not sent, so it is not compared");
    assert_eq!(o.moved(&go.sent, &now(&[("a.md", "other")])), ["a.md"]);
}

// spec: XWIKI-179
#[test]
fn xwiki_179_pages_beyond_the_review_are_said_to_be_not_checked_and_never_offered_for_overwriting() {
    let v = vault();
    let roots: Vec<String> = (0..MAX_REVIEW_PAGES).map(|i| format!("n{i}.md")).chain(std::iter::once("a.md".to_string())).collect();
    let mut w = Window::new(Mode::BeforePush, roots, true, BTreeSet::new());
    assert_eq!(w.ask_keys(&v).len(), MAX_REVIEW_PAGES);
    assert_eq!(w.unchecked(&v), BTreeSet::from(["a.md".to_string(), "p.md".to_string()]), "the note beyond the 200 and the published note it links to");
    w.tick("p.md", true, &v).unwrap();
    let keys = w.ask_keys(&v);
    let pages = keys.iter().map(|k| page(k, ReviewState::Refused, NEW)).collect();
    w.confirm_plain(true, &v);
    answer_with(&mut w, &v, pages, &[]);
    assert!(w.listing(&v).along.iter().any(|r| r.linked.key == "p.md" && r.unchecked && r.state.is_none()), "{:?}", w.listing(&v).along);
    assert!(w.tick_overwrite("p.md", true, &v).is_err() && w.tick_overwrite("a.md", true, &v).is_err(), "no page of what was not checked can be overwritten");
    w.tick_overwrite("n0.md", true, &v).unwrap();
    assert!(Window::new(Mode::BeforePush, vec!["a.md".into()], true, BTreeSet::new()).unchecked(&v).is_empty());
}

// spec: XWIKI-183, XWIKI-184
#[test]
fn xwiki_183_a_tick_is_for_the_page_as_it_was_shown_and_a_review_that_shows_the_page_of_the_wiki_otherwise_takes_it_back() {
    let v = vault();
    let mut w = window();
    w.confirm_plain(true, &v);
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Same, NEW)]);
    w.tick_overwrite("a.md", true, &v).unwrap();
    // another review comes (a tick of a note that does not change this page's text); the wiki's page was edited meanwhile: same text to write, other text there
    w.tick("b.md", true, &v).unwrap();
    let mut moved = page("a.md", ReviewState::Refused, NEW);
    moved.remote_text.sha256 = NEWER.into();
    moved.remote = Some(ReviewRemote { version: "3.3".into(), author: "bob".into(), modified: "later".into() });
    answer(&mut w, &v, vec![moved, page("b.md", ReviewState::New, NEW), page("p.md", ReviewState::Same, NEW)]);
    assert!(!w.is_overwrite_ticked("a.md") && w.taken_back.iter().any(|(k, why)| k == "a.md" && why.contains("not what it was when you ticked")), "{:?}", w.taken_back);
    // a page shown the same stays ticked, and what is sent is what was shown at the tick
    let mut w = window();
    w.confirm_plain(true, &v);
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Same, NEW)]);
    w.tick_overwrite("a.md", true, &v).unwrap();
    w.tick("b.md", true, &v).unwrap();
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEW), page("b.md", ReviewState::New, NEW), page("p.md", ReviewState::Same, NEW)]);
    w.confirm_plain(true, &v);
    assert!(w.is_overwrite_ticked("a.md"));
    assert_eq!(w.go(&v).unwrap().overwrite[0].version, "3.2");
}

// spec: XWIKI-184
#[test]
fn xwiki_184_more_than_200_notes_that_go_are_compared_as_far_as_the_review_was_asked_and_the_push_is_not_blocked() {
    let v = vault();
    let roots: Vec<String> = (0..=MAX_REVIEW_PAGES).map(|i| format!("n{i}.md")).collect();
    let mut w = Window::new(Mode::BeforePush, roots.clone(), true, BTreeSet::new());
    let pages: Vec<ReviewPage> = roots.iter().take(MAX_REVIEW_PAGES).map(|k| page(k, ReviewState::Changed, NEW)).collect();
    let hashes: Vec<(String, String)> = roots.iter().take(MAX_REVIEW_PAGES).map(|k| (k.clone(), format!("h-{k}"))).collect();
    let keys = w.want_review(&v).unwrap();
    assert_eq!(keys.len(), MAX_REVIEW_PAGES);
    assert!(w.review_arrived(&keys, reviewed(pages), hashes.iter().cloned().collect(), Vec::new(), &v));
    let go = w.go(&v).expect("a push of 201 notes is possible");
    assert_eq!(go.sent.len(), MAX_REVIEW_PAGES + 1);
    // the plan has a hash for every note, the 201st too: unchanged, nothing moved
    let mut now: BTreeMap<String, String> = roots.iter().map(|k| (k.clone(), format!("h-{k}"))).collect();
    assert!(w.moved(&go.sent, &now).is_empty(), "the note beyond the limit has no hash from the review and is not compared");
    // one of the first 200 changed, or is gone: moved
    now.insert("n5.md".into(), "other".into());
    assert_eq!(w.moved(&go.sent, &now), ["n5.md"]);
    now.remove("n7.md");
    assert_eq!(w.moved(&go.sent, &now), ["n5.md", "n7.md"]);
}

// spec: XWIKI-183
#[test]
fn xwiki_183_a_page_with_a_text_too_large_to_show_has_no_tick_a_tick_that_was_is_taken_back_and_the_push_carries_none() {
    let v = vault();
    let large = |key: &str| {
        let mut p = page(key, ReviewState::Refused, NEW);
        p.new_text = ReviewText { sha256: NEW.into(), bytes: (MAX_REVIEW_TEXT + 1) as u64, text: None, too_large: true, ..ReviewText::default() };
        p
    };
    let mut w = window();
    w.confirm_plain(true, &v);
    answer(&mut w, &v, vec![large("a.md"), page("p.md", ReviewState::Same, NEW)]);
    assert!(w.tick_overwrite("a.md", true, &v).is_err(), "no tick for it");
    assert!(w.go(&v).unwrap().overwrite.is_empty());
    // a tick that existed: a new review shows the page too large (the note grew): the tick is taken back with the words
    let mut w = window();
    w.confirm_plain(true, &v);
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Same, NEW)]);
    w.tick_overwrite("a.md", true, &v).unwrap();
    w.tick("b.md", true, &v).unwrap();
    w.confirm_plain(true, &v);
    answer(&mut w, &v, vec![large("a.md"), page("b.md", ReviewState::New, NEW), page("p.md", ReviewState::Same, NEW)]);
    assert!(!w.is_overwrite_ticked("a.md") && w.taken_back.iter().any(|(k, why)| k == "a.md" && why.contains("too large")), "{:?}", w.taken_back);
    assert!(w.go(&v).unwrap().overwrite.is_empty(), "the push carries no overwrite for it");
}

/// Answers the reviews the window wants until it wants none, as the app does: `left` is what the first one says is left out (the plan's list does not change with the
/// set that is asked, so a later review has none of the keys it is no longer asked about). Returns how many reviews were asked, and fails when it does not end.
fn settle(w: &mut Window, v: &Vault, left: Vec<(String, String)>) -> usize {
    let mut asked = 0;
    let mut left = Some(left);
    while let Some(keys) = w.want_review(v) {
        asked += 1;
        assert!(asked <= 4, "the reviews do not end");
        let pages = keys.iter().map(|k| page(k, ReviewState::Changed, NEW)).collect();
        let now: Vec<(String, String)> = left.take().unwrap_or_default().into_iter().filter(|(k, _)| keys.contains(k)).collect();
        assert!(w.review_arrived(&keys, reviewed(pages), BTreeMap::new(), now, v));
    }
    asked
}

// spec: XWIKI-192, XWIKI-181
#[test]
fn xwiki_192_a_ticked_note_the_plan_leaves_out_loses_its_tick_stays_out_of_the_push_and_its_link_is_plain_text() {
    let v = vault();
    let mut w = window();
    w.tick("b.md", true, &v).unwrap();
    assert_eq!(w.going(&v), ["a.md", "b.md"]);
    let why = "has a marker that never closes".to_string();
    let asked = settle(&mut w, &v, vec![("b.md".into(), why.clone())]);
    // the first review answered [a, b, p]; the set without b is one more review, and then it is stable
    assert_eq!(asked, 2, "one more review, then no more");
    assert!(w.want_review(&v).is_none());
    // the break: take the call of `leave_out` out of `review_arrived` and b goes
    assert_eq!(w.going(&v), ["a.md"]);
    assert!(!w.is_ticked("b.md") && w.ask_keys(&v) == ["a.md", "p.md"]);
    assert!(w.tick("b.md", true, &v).unwrap_err().contains(&why), "refused with the reason");
    let l = w.listing(&v);
    assert_eq!(l.left_out, [("b.md".to_string(), why.clone())]);
    // the break: take `as_left_out` out of `walk` and b is listed as a note that can be marked
    assert!(l.unmarked.iter().all(|r| r.linked.key != "b.md") && l.cannot.iter().all(|c| c.key != "b.md"), "it is in its own section only");
    assert!(l.plain_asked.iter().any(|(from, to)| from == "a.md" && to.key == "b.md" && to.standing == Standing::Cannot(why.clone())), "the link to it is plain text, and asked");
    assert!(!w.plain_confirmed(&v), "so it needs the confirmation of the plain-text links");
    w.confirm_plain(true, &v);
    let (b, go) = (w.button(&v), w.go(&v).unwrap());
    assert_eq!(b.label, "Publish 1 page");
    assert_eq!((go.only, go.sent, go.mark), (vec!["a.md".to_string()], vec!["a.md".to_string()], Vec::<String>::new()));
    // sticky until a note changes: a later review that does not name it does not bring it back; `changed` clears it
    assert_eq!(w.listing(&v).left_out.len(), 1);
    w.changed(&[]);
    // the break: take `self.left_out.clear()` out of `changed`
    assert!(w.listing(&v).left_out.is_empty() && w.tick("b.md", true, &v).is_ok());
}

// spec: XWIKI-192
#[test]
fn xwiki_192_a_root_the_plan_leaves_out_does_not_go_and_when_nothing_goes_the_button_is_off() {
    let v = Vault(HashMap::from([("a.md", vec![linked("p.md", Standing::Published)])]));
    let mut w = Window::new(Mode::BeforePush, vec!["a.md".into(), "big.md".into()], true, BTreeSet::new());
    assert_eq!(w.ask_keys(&v), ["a.md", "big.md", "p.md"]);
    let left = vec![("big.md".to_string(), "too big: 11 MB is over the limit of 10 MB".to_string()), ("elsewhere.md".to_string(), "not asked".to_string())];
    assert_eq!(settle(&mut w, &v, left), 2);
    // the break: let `walk` take `self.roots` in place of `self.live_roots()` and big.md goes
    assert_eq!(w.going(&v), ["a.md"]);
    assert_eq!(w.listing(&v).left_out.len(), 1, "a key that was not asked about is not in the window");
    assert_eq!(w.go(&v).unwrap().only, ["a.md"]);
    let mut none = Window::new(Mode::BeforePush, vec!["big.md".into()], true, BTreeSet::new());
    assert_eq!(settle(&mut none, &v, vec![("big.md".into(), "too big".into())]), 1);
    let b = none.button(&v);
    assert!(!b.enabled && b.label == "Publish 0 pages" && none.go(&v).is_none());
    assert_eq!(none.listing(&v).left_out.len(), 1, "it is there to be said");
}

// spec: XWIKI-192, XWIKI-183
#[test]
fn xwiki_192_in_the_window_of_a_report_a_page_whose_note_is_left_out_is_not_asked_and_its_overwrite_tick_is_taken_back_with_words() {
    let v = vault();
    let mut w = Window::new(Mode::OverwriteOnly, vec!["a.md".into(), "p.md".into()], true, BTreeSet::new());
    let keys = w.want_review(&v).unwrap();
    assert!(w.review_arrived(&keys, reviewed(vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Refused, NEW)]), BTreeMap::new(), Vec::new(), &v));
    w.tick_overwrite("a.md", true, &v).unwrap();
    w.tick_overwrite("p.md", true, &v).unwrap();
    // the notes changed; the review for the same set is asked again, and now the plan leaves p out
    w.changed(&[]);
    let keys = w.want_review(&v).unwrap();
    assert!(w.review_arrived(&keys, reviewed(vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Refused, NEW)]), BTreeMap::new(), vec![("p.md".into(), "too big".into())], &v));
    // the break: take the removal of the overwrite tick out of `leave_out` and the words are the general ones of `drop_unlisted_overwrites`
    assert_eq!(w.taken_back, [("p.md".to_string(), "its note is not sent: too big".to_string())]);
    assert!(w.is_overwrite_ticked("a.md") && !w.is_overwrite_ticked("p.md"));
    assert_eq!(w.ask_keys(&v), ["a.md"], "it is left out of the asked keys too");
    let keys = w.want_review(&v).unwrap();
    assert_eq!(keys, ["a.md"]);
    assert!(w.review_arrived(&keys, reviewed(vec![page("a.md", ReviewState::Refused, NEW)]), BTreeMap::new(), Vec::new(), &v));
    assert!(w.want_review(&v).is_none(), "and then it is stable");
    assert_eq!(w.listing(&v).refused, ["a.md"]);
    assert_eq!(w.listing(&v).left_out, [("p.md".to_string(), "too big".to_string())]);
    assert_eq!(w.button(&v).label, "Overwrite 1 page");
    assert!(w.tick_overwrite("p.md", true, &v).is_err());
}

// spec: XWIKI-186
#[test]
fn xwiki_186_a_plan_that_could_not_be_built_says_nothing_can_be_published_and_the_next_change_clears_it() {
    let v = vault();
    let mut w = window();
    answer(&mut w, &v, vec![page("a.md", ReviewState::Refused, NEW), page("p.md", ReviewState::Same, NEW)]);
    w.tick_overwrite("a.md", true, &v).unwrap();
    // (the links of a.md to unmarked notes stay plain text: confirmed, so only the plan decides the button)
    w.confirm_plain(true, &v);
    assert!(w.button(&v).enabled && w.go(&v).is_some());
    w.plan_failed("“Bad.md” could not be read".to_string());
    assert_eq!((w.no_plan(), w.failure()), (Some("“Bad.md” could not be read"), None), "it is no review that failed");
    // the break: take `self.no_plan.is_none() &&` out of `button` and the button is on again (and `go` gives a push)
    assert!(!w.button(&v).enabled && w.go(&v).is_none());
    assert!(!w.pending(&v) && w.want_review(&v).is_none(), "nothing is asked again, and nothing says checking");
    assert!(!w.is_overwrite_ticked("a.md") && w.tick_overwrite("a.md", true, &v).is_err(), "no overwrite is offered");
    let l = w.listing(&v);
    assert!(l.left_out.is_empty() && l.refused.is_empty(), "no note is counted as left out or gone");
    // a change clears it, and a review that is made does too
    w.changed(&[]);
    // the break: take `self.no_plan = None;` out of `changed`
    let keys = w.want_review(&v);
    assert!(w.no_plan().is_none() && keys.is_some(), "a review is asked again");
    // a review that is made after it (one that was on its way) takes it away too
    let keys = keys.unwrap();
    w.plan_failed("late".to_string());
    assert!(w.review_arrived(&keys, reviewed(vec![page("a.md", ReviewState::Changed, NEW)]), BTreeMap::new(), Vec::new(), &v));
    // the break: take `self.no_plan = None;` out of `review_arrived`
    assert!(w.no_plan().is_none());
}
