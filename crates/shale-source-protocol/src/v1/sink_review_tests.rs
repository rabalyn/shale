use super::*;
use crate::v1::{feature, SinkDecl, SinkMode, SinkResult, MAX_RESULT_BYTES, SINK_METHODS, SINK_REVIEW};
use serde_json::json;
use std::collections::HashSet;

/// A stand-in for the host's SHA-256: 64 lowercase hex digits that depend on the text (its length), which is all the checks of the crate need.
fn fake(bytes: &[u8]) -> String {
    format!("{:064x}", bytes.len())
}

fn text(t: &str) -> ReviewText {
    ReviewText { sha256: fake(t.as_bytes()), bytes: t.len() as u64, text: Some(t.to_string()), ..ReviewText::default() }
}

fn page(key: &str, state: ReviewState) -> ReviewPage {
    ReviewPage { key: key.into(), reference: "Main.Docs.A".into(), state, refusal: None, remote: None, remote_text: ReviewText::default(), new_text: text("new"), files: Vec::new(), files_over: false }
}

fn set(keys: &[&str]) -> HashSet<String> {
    keys.iter().map(|k| k.to_string()).collect()
}

fn reviewed(pages: Vec<ReviewPage>) -> SinkReviewed {
    SinkReviewed { outcome: SinkOutcome::Done, summary: String::new(), pages }
}

// spec: EXT-328
#[test]
fn ext_328_the_review_is_a_method_of_its_own_with_a_feature_and_a_manifest_key_that_an_old_reader_ignores() {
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

// spec: EXT-328
#[test]
fn ext_328_the_answer_round_trips_and_a_name_this_version_does_not_know_is_kept() {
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

// spec: EXT-328
#[test]
fn ext_328_the_params_are_those_of_a_push_without_the_mode_and_name_the_notes_asked_about() {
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

// spec: EXT-330
#[test]
fn ext_330_a_hostile_answer_keeps_only_asked_note_entries_once_and_texts_that_match_their_hash() {
    let mut twice = page("a.md", ReviewState::Changed);
    twice.reference = "again".into();
    let mut wrong_hash = page("c.md", ReviewState::Changed);
    wrong_hash.new_text.sha256 = fake(b"something else");
    let mut unknown_state = page("d.md", ReviewState::Other("force".into()));
    unknown_state.new_text = ReviewText::default();
    let answer = reviewed(vec![page("a.md", ReviewState::New), twice, page("not-asked.md", ReviewState::New), page("a-file.png", ReviewState::New), wrong_hash, unknown_state, page("b.md", ReviewState::Same)]);
    let c = answer.checked(&set(&["a.md", "b.md", "c.md", "d.md", "a-file.png"]), &set(&["a.md", "b.md", "c.md", "d.md"]), &fake);
    let keys: Vec<&str> = c.pages.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, ["a.md", "d.md", "b.md"], "a key not asked for, one that is no note of the plan, a repeat and a text that does not match its hash are dropped; the others keep the order of the answer");
    assert_eq!(c.pages[0].state, ReviewState::New, "the first of a repeated key is the one that stays");
    assert_eq!(c.dropped.len(), 2, "{:?}", c.dropped);
    assert!(c.dropped.iter().all(|l| !l.contains("something else")), "no text of a page is in a line for the log");
    assert!(c.pages[1].overwrite().is_none(), "a state this version does not know cannot be ticked");
}

// spec: EXT-330
#[test]
fn ext_330_a_refused_page_that_exists_without_a_version_or_a_hash_is_dropped_and_an_unknown_kind_cannot_be_ticked() {
    let refused = |key: &str, kind: RefusalKind, remote: bool, hash: bool| {
        let mut p = page(key, ReviewState::Refused);
        p.refusal = Some(Refusal { kind, why: "why".into() });
        p.remote = remote.then(|| ReviewRemote { version: "3.2".into(), author: "ada".into(), modified: "2026-12-14T09:00:00.000Z".into() });
        p.remote_text = if hash { text("old") } else { ReviewText::default() };
        p
    };
    let all = ["ok.md", "no-remote.md", "no-hash.md", "future.md", "gone.md", "gone-with-text.md"];
    let answer = reviewed(vec![
        refused("ok.md", RefusalKind::RemoteChanged, true, true),
        refused("no-remote.md", RefusalKind::NotOurs, false, true),
        refused("no-hash.md", RefusalKind::RemoteChanged, true, false),
        refused("future.md", RefusalKind::Other("later".into()), true, true),
        refused("gone.md", RefusalKind::RemoteDeleted, false, false),
        refused("gone-with-text.md", RefusalKind::RemoteDeleted, false, true),
    ]);
    let c = answer.checked(&set(&all), &set(&all), &fake);
    let keys: Vec<&str> = c.pages.iter().map(|p| p.key.as_str()).collect();
    assert_eq!(keys, ["ok.md", "future.md", "gone.md", "gone-with-text.md"]);
    let tickable: Vec<bool> = c.pages.iter().map(|p| p.overwrite().is_some()).collect();
    assert_eq!(tickable, [true, false, true, false], "an empty hash of the old text is valid only for a page that does not exist");
    let o = c.pages[2].overwrite().unwrap();
    assert_eq!((o.version.as_str(), o.modified.as_str(), o.remote_sha256.as_str()), ("", "", ""));
}

// spec: EXT-330
#[test]
fn ext_330_a_version_or_a_date_that_would_have_to_be_repaired_drops_the_page() {
    let with = |version: &str, modified: &str| {
        let mut p = page("a.md", ReviewState::Same);
        p.remote = Some(ReviewRemote { version: version.into(), author: "ada".into(), modified: modified.into() });
        p
    };
    let long = "9".repeat(MAX_REVIEW_LINE + 1);
    let answer = reviewed(vec![with("3.2", "2026-12-14T09:00:00.000Z"), with("3.2\u{7}", "m"), with("3.2", "a\nb"), with(&long, "m")]);
    let keys = set(&["a.md"]);
    let c = answer.checked(&keys, &keys, &fake);
    assert_eq!(c.pages.len(), 1, "only the first page has values that can be handed back as they are");
    let c2 = reviewed(vec![with("3.2\u{7}", "m")]).checked(&keys, &keys, &fake);
    assert!(c2.pages.is_empty());
    assert_eq!(c.pages[0].remote.as_ref().unwrap().version, "3.2", "a value that is fine is never changed");
}

// spec: EXT-330
#[test]
fn ext_330_what_is_drawn_hides_nothing_hidden_characters_and_cut_lines_are_marked() {
    let s = visible("line\tone\r\nbidi \u{202E}evil\u{202C} zero\u{200B}width \u{1b}[0m\n<html> stays", 2000);
    assert_eq!(s.text, "line\tone⟦U+000D⟧\nbidi ⟦U+202E⟧evil⟦U+202C⟧ zero⟦U+200B⟧width ⟦U+001B⟧[0m\n<html> stays");
    assert!(s.replaced && !s.cut);
    let long = visible(&"y".repeat(2050), MAX_REVIEW_DRAWN_LINE);
    assert!(long.cut && long.text.ends_with("… line cut, 50 more characters"), "{}", &long.text[long.text.len() - 40..]);
    assert_eq!(long.text.chars().filter(|c| *c == 'y').count(), MAX_REVIEW_DRAWN_LINE);
    let plain = visible("nothing to hide\nhere", 2000);
    assert!(!plain.cut && !plain.replaced && plain.text == "nothing to hide\nhere");
}

// spec: EXT-330
#[test]
fn ext_330_a_text_over_the_limit_is_a_broken_answer_pages_over_the_budget_keep_their_hashes_and_many_files_close_the_page() {
    let big = "x".repeat(MAX_REVIEW_TEXT + 1);
    let mut p = page("a.md", ReviewState::Changed);
    p.new_text = ReviewText { sha256: fake(big.as_bytes()), bytes: big.len() as u64, text: Some(big), ..ReviewText::default() };
    let keys = set(&["a.md"]);
    assert!(reviewed(vec![p]).checked(&keys, &keys, &fake).pages.is_empty(), "a text over the limit that is carried anyway is a broken answer, not a diff");
    // the budget of an answer: pages after it have their hashes and no text
    let chunk = "z".repeat(MAX_REVIEW_TEXT);
    let n = MAX_REVIEW_ANSWER_TEXT / MAX_REVIEW_TEXT + 2;
    let names: Vec<String> = (0..n).map(|i| format!("n{i}.md")).collect();
    let pages: Vec<ReviewPage> = names
        .iter()
        .map(|k| {
            let mut p = page(k, ReviewState::Changed);
            p.new_text = text(&chunk);
            p
        })
        .collect();
    let all: HashSet<String> = names.iter().cloned().collect();
    let c = reviewed(pages).checked(&all, &all, &fake);
    let omitted = c.pages.iter().filter(|p| p.new_text.text_omitted).count();
    assert!(omitted >= 1 && omitted < n, "{omitted}");
    assert!(c.pages.iter().all(|p| p.new_text.sha256 == fake(chunk.as_bytes()) && p.new_text.text.is_some() != p.new_text.text_omitted));
    let text_bytes: usize = c.pages.iter().filter_map(|p| p.new_text.text.as_ref()).map(String::len).sum();
    assert!(text_bytes <= MAX_REVIEW_ANSWER_TEXT);
    // more file changes than are named: no silent cut, and the page cannot be overwritten in the window
    let mut q = page("f.md", ReviewState::Refused);
    q.refusal = Some(Refusal { kind: RefusalKind::RemoteDeleted, why: "w".into() });
    q.files = (0..MAX_REVIEW_FILES + 3).map(|i| ReviewFile { name: format!("f{i}"), change: FileChange::Added, server: String::new(), sent_sha256: String::new() }).collect();
    let k = set(&["f.md"]);
    let c = reviewed(vec![q]).checked(&k, &k, &fake);
    assert!(c.pages[0].files_over && c.pages[0].files.len() == MAX_REVIEW_FILES);
    assert!(c.pages[0].overwrite().is_none());
}

// spec: EXT-329
#[test]
fn ext_329_the_overwrite_of_a_push_is_bounded_and_names_each_note_once_with_its_hashes() {
    let one = |key: &str| SinkOverwrite { key: key.into(), version: "3.2".into(), modified: "2026-12-14T09:00:00.000Z".into(), remote_sha256: fake(b"old"), new_sha256: fake(b"new"), files: Vec::new() };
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
    assert!(check_overwrite(&[deleted.clone()], None).is_err(), "an empty hash with a version is no page that does not exist");
    deleted.version = String::new();
    deleted.modified = String::new();
    assert!(check_overwrite(&[deleted], None).is_ok(), "a page deleted on the target has no text hash, version or date");
    let mut files = one("a.md");
    files.files = (0..=MAX_REVIEW_FILES).map(|i| OverwriteFile { name: format!("f{i}"), change: FileChange::Replaced, server: "1.1".into(), sent_sha256: fake(b"f") }).collect();
    assert!(check_overwrite(&[files], None).is_err(), "more file changes than the window names");
    let many: Vec<SinkOverwrite> = (0..=MAX_OVERWRITE).map(|i| one(&format!("n{i}.md"))).collect();
    assert!(check_overwrite(&many, None).is_err());
}

// spec: EXT-329
#[test]
fn ext_329_an_old_helper_and_an_old_host_work_without_the_new_fields() {
    let p: SinkPush = serde_json::from_value(json!({"run": "r1", "sink": "push", "input": "in"})).unwrap();
    assert!(p.overwrite.is_empty(), "absent: nothing is overwritten");
    assert!(serde_json::to_value(&p).unwrap().get("overwrite").is_none(), "an empty list is not sent, so an old helper never sees the field");
    let with: SinkPush = serde_json::from_value(json!({"run": "r1", "sink": "push", "input": "in", "overwrite": [{"key": "a.md", "version": "3.2", "modified": "m", "remote_sha256": fake(b"o"), "new_sha256": fake(b"n")}]})).unwrap();
    assert!(with.overwrite[0].files.is_empty());
    assert!(with.validate().is_ok());
    let r: SinkResult = serde_json::from_value(json!({"outcome": "done", "summary": "ok"})).unwrap();
    assert!(r.stale.is_empty());
}

// spec: EXT-329
#[test]
fn ext_329_the_stale_keys_of_a_result_are_cut_and_made_plain() {
    let r = SinkResult { outcome: SinkOutcome::Partly, counts: Vec::new(), summary: String::new(), lines: Vec::new(), stale: (0..MAX_STALE + 5).map(|i| format!("n{i}\n.md")).collect() };
    let c = r.cleaned();
    assert_eq!(c.stale.len(), MAX_STALE);
    assert!(c.stale.iter().all(|k| !k.contains('\n')));
}

// spec: EXT-328, XWIKI-183
#[test]
fn ext_328_a_page_whose_text_was_left_out_of_the_answer_cannot_be_ticked_and_the_two_new_kinds_of_file_are_read() {
    let mut p = page("a.md", ReviewState::Refused);
    p.refusal = Some(Refusal { kind: RefusalKind::RemoteChanged, why: "w".into() });
    p.remote = Some(ReviewRemote { version: "3.2".into(), author: "ada".into(), modified: "m".into() });
    p.remote_text = text("old");
    assert!(p.overwrite().is_some());
    p.remote_text = ReviewText { sha256: fake(b"old"), bytes: 3, text: None, text_omitted: true, ..ReviewText::default() };
    assert!(p.overwrite().is_none(), "left out: loaded first");
    for (name, kind) in [("changed", FileChange::Changed), ("unknown", FileChange::Unknown)] {
        let f: ReviewFile = serde_json::from_value(json!({"name": "x.png", "change": name, "server": "present", "sent_sha256": fake(b"x")})).unwrap();
        assert_eq!(f.change, kind);
    }
}

// spec: EXT-328, XWIKI-183
#[test]
fn ext_328_a_page_with_a_text_too_large_to_show_has_no_overwrite_and_a_text_of_exactly_the_limit_has() {
    let refused = |remote: ReviewText, new: ReviewText| {
        let mut p = page("a.md", ReviewState::Refused);
        p.refusal = Some(Refusal { kind: RefusalKind::RemoteChanged, why: "w".into() });
        p.remote = Some(ReviewRemote { version: "3.2".into(), author: "ada".into(), modified: "m".into() });
        p.remote_text = remote;
        p.new_text = new;
        p
    };
    let big = "x".repeat(MAX_REVIEW_TEXT);
    assert!(refused(text(&big), text("new")).overwrite().is_some(), "exactly the limit is shown and may be ticked");
    let too_large = |t: &str| ReviewText { sha256: fake(t.as_bytes()), bytes: (MAX_REVIEW_TEXT + 1) as u64, text: None, too_large: true, ..ReviewText::default() };
    assert!(refused(too_large("old"), text("new")).overwrite().is_none(), "the text on the server is too large");
    assert!(refused(text("old"), too_large("new")).overwrite().is_none(), "the text to write is too large");
}

fn json_bytes<T: Serialize>(v: &T) -> usize {
    serde_json::to_vec(v).unwrap().len()
}

fn with_texts(key: &str, remote: &str, new: &str) -> ReviewPage {
    let mut p = page(key, ReviewState::Changed);
    p.remote_text = text(remote);
    p.new_text = text(new);
    p
}

// spec: EXT-328
#[test]
fn ext_328_a_text_is_measured_as_json_with_its_escapes_not_as_raw_bytes() {
    // `"`, a line feed and a control character: 1 + 1 + 2 + 1 + 2 + 6 + 1 bytes
    assert_eq!(review_text_json_len("a\"b\n\u{1}"), 14);
    // the break: measure `text.len()` in `review_text_json_len` and this is 6
    let quotes = "\"".repeat(200_000);
    assert!(quotes.len() <= MAX_REVIEW_TEXT && !review_text_fits(&quotes), "raw within the limit, as JSON 400 KB: too large");
    let controls = "\u{1}".repeat(60_000);
    assert!(controls.len() <= MAX_REVIEW_TEXT && !review_text_fits(&controls), "six bytes each: 360 KB");
    assert!(review_text_fits(&"\"".repeat(163_839)), "exactly 320 KiB as JSON fits");
    assert!(!review_text_fits(&"\"".repeat(163_840)), "two bytes more does not");
    assert!(review_text_fits(&"x".repeat(MAX_REVIEW_TEXT)) && !review_text_fits(&"x".repeat(MAX_REVIEW_TEXT + 1)), "the raw limit stays");
    // the host takes a page whose text does not fit as broken, so a text is never carried that the add-on would have called too large
    let mut p = page("a.md", ReviewState::Changed);
    p.new_text = text(&quotes);
    let keys = set(&["a.md"]);
    assert!(reviewed(vec![p]).checked(&keys, &keys, &fake).pages.is_empty());
}

// spec: EXT-328
#[test]
fn ext_328_the_budget_of_an_answer_counts_the_texts_as_json() {
    // four texts of 100 000 `"`: 100 KB raw each (400 KB in all, under the budget as raw bytes), 200 KB each as JSON (800 KB, over it)
    let q = "\"".repeat(100_000);
    let names: Vec<String> = (0..4).map(|i| format!("n{i}.md")).collect();
    let pages: Vec<ReviewPage> = names.iter().map(|k| with_texts(k, "", &q)).collect();
    let all: HashSet<String> = names.iter().cloned().collect();
    // the break: add `x.len()` instead of the JSON length to the budget in `checked` and the fourth page keeps its text
    let c = reviewed(pages).checked(&all, &all, &fake);
    let omitted: Vec<bool> = c.pages.iter().map(|p| p.new_text.text_omitted).collect();
    assert_eq!(omitted, [false, false, false, true]);
}

// spec: EXT-328, EXT-203
#[test]
fn ext_328_many_big_pages_fit_one_line_the_later_ones_say_text_omitted_and_nothing_else_changes() {
    let big = "a".repeat(200 * 1024);
    let pages: Vec<ReviewPage> = (0..20).map(|i| with_texts(&format!("n{i}.md"), &big, &big)).collect();
    let before = reviewed(pages);
    assert!(json_bytes(&before) > MAX_RESULT_BYTES);
    let f = before.clone().fitted();
    assert!(json_bytes(&f) <= MAX_RESULT_BYTES, "{}", json_bytes(&f));
    assert_eq!(f.pages.len(), 20, "no page is dropped");
    assert!(f.summary.is_empty());
    // the break: take `Cut::Texts` out of the steps in `fitted` and the answer stays too big and pages are left off
    assert!(f.pages[0].new_text.text.is_some() && f.pages[0].remote_text.text.is_some(), "the first page keeps its texts");
    let last = &f.pages[19];
    assert!(last.new_text.text.is_none() && last.new_text.text_omitted && last.remote_text.text_omitted);
    for (a, b) in before.pages.iter().zip(&f.pages) {
        assert_eq!((&a.new_text.sha256, a.new_text.bytes, &a.key), (&b.new_text.sha256, b.new_text.bytes, &b.key), "hash and size stay");
        assert!(b.new_text.text.is_some() != b.new_text.text_omitted);
    }
    assert_eq!(f.clone().fitted(), f, "doing it again changes nothing");
}

// spec: EXT-328
#[test]
fn ext_328_one_page_alone_with_two_texts_at_the_limit_keeps_both_even_with_the_most_files() {
    let at_the_limit = "\"".repeat(163_839);
    assert_eq!(review_text_json_len(&at_the_limit) * 2, MAX_REVIEW_ANSWER_TEXT);
    let plain = reviewed(vec![with_texts("a.md", &at_the_limit, &at_the_limit)]);
    assert!(json_bytes(&plain) <= MAX_RESULT_BYTES);
    assert_eq!(plain.clone().fitted(), plain, "it fits as it is");
    // fifty files with long names: the files go first, so the texts stay and the page cannot be overwritten
    let mut heavy = plain.clone();
    heavy.pages[0].files = (0..MAX_REVIEW_FILES).map(|i| ReviewFile { name: format!("{i}{}", "n".repeat(3000)), change: FileChange::Added, server: String::new(), sent_sha256: String::new() }).collect();
    assert!(json_bytes(&heavy) > MAX_RESULT_BYTES);
    let f = heavy.fitted();
    // the break: take `Cut::Files` out of the steps in `fitted` and the texts of the only page are set aside, "Load the texts" would never end
    assert!(f.pages[0].new_text.text.is_some() && f.pages[0].remote_text.text.is_some());
    assert!(f.pages[0].files.is_empty() && f.pages[0].files_over && f.pages[0].overwrite().is_none());
    assert!(json_bytes(&f) <= MAX_RESULT_BYTES);
}

// spec: EXT-328
#[test]
fn ext_328_pages_that_cannot_fit_even_bare_are_left_off_the_end_and_the_summary_says_how_many() {
    let pages: Vec<ReviewPage> = (0..MAX_REVIEW_PAGES).map(|i| ReviewPage { new_text: ReviewText::default(), ..page(&format!("{i:03}{}", "k".repeat(4000)), ReviewState::Changed) }).collect();
    let before = reviewed(pages);
    assert!(json_bytes(&before) > MAX_RESULT_BYTES);
    let f = before.clone().fitted();
    assert!(json_bytes(&f) <= MAX_RESULT_BYTES);
    let kept = f.pages.len();
    assert!(kept > 0 && kept < MAX_REVIEW_PAGES);
    // the break: take the `summary` note out of `fitted` and pages vanish without a word
    assert!(f.summary.starts_with(&format!("{} of {MAX_REVIEW_PAGES} pages are left out", MAX_REVIEW_PAGES - kept)), "{}", f.summary);
    assert_eq!(f.pages, before.pages[..kept], "the first pages, unchanged");
    assert_eq!(f.clone().fitted(), f);
}

// spec: EXT-328, EXT-330
#[test]
fn ext_328_fitted_cuts_the_one_line_texts_and_never_touches_a_hash_a_version_or_a_date() {
    let long = "é".repeat(300);
    let mut p = page("a.md", ReviewState::Refused);
    p.reference = long.clone();
    p.refusal = Some(Refusal { kind: RefusalKind::RemoteChanged, why: long.clone() });
    p.remote = Some(ReviewRemote { version: "3.2".into(), author: long.clone(), modified: "2026-12-14T09:00:00.000Z".into() });
    p.remote_text = text("old");
    let mut a = reviewed(vec![p.clone()]);
    a.summary = long.clone();
    let f = a.fitted();
    let q = &f.pages[0];
    // the break: take the `reference` line out of `fitted` and it stays 300 characters
    assert_eq!((f.summary.chars().count(), q.reference.chars().count()), (MAX_REVIEW_LINE, MAX_REVIEW_LINE));
    assert_eq!((q.refusal.as_ref().unwrap().why.chars().count(), q.remote.as_ref().unwrap().author.chars().count()), (MAX_REVIEW_LINE, MAX_REVIEW_LINE));
    assert_eq!((&q.remote.as_ref().unwrap().version, &q.remote.as_ref().unwrap().modified), (&"3.2".to_string(), &"2026-12-14T09:00:00.000Z".to_string()));
    assert_eq!((&q.remote_text, &q.new_text), (&p.remote_text, &p.new_text));
}

// spec: EXT-329, EXT-203
#[test]
fn ext_329_the_stale_keys_are_bounded_by_their_json_bytes_whole_keys_only_and_a_long_key_is_dropped_not_cut() {
    // the worst case: 200 keys of 500 four-byte characters are 400 KB without a bound
    let key = |i: usize| format!("{i:03}{}", "😀".repeat(497));
    let r = SinkResult { outcome: SinkOutcome::Partly, counts: Vec::new(), summary: String::new(), lines: Vec::new(), stale: (0..MAX_STALE).map(key).collect() };
    let c = r.cleaned();
    // the break: take the `MAX_STALE_BYTES` test out of `cut_stale` and all 200 are kept
    assert!(c.stale.len() < MAX_STALE && !c.stale.is_empty());
    assert!(json_bytes(&c.stale) <= MAX_STALE_BYTES && json_bytes(&c) <= MAX_RESULT_BYTES);
    assert!(c.stale.iter().enumerate().all(|(i, k)| *k == key(i)), "whole keys, in order");
    assert_eq!(c.clone().cleaned(), c, "cleaning it again changes nothing");
    // a key over the limit names nothing when it is cut: it is dropped
    let r = SinkResult { outcome: SinkOutcome::Partly, counts: Vec::new(), summary: String::new(), lines: Vec::new(), stale: vec!["a".repeat(crate::v1::MAX_LINE + 1), "ok.md".into(), "b".repeat(crate::v1::MAX_LINE)] };
    assert_eq!(r.cleaned().stale, ["ok.md".to_string(), "b".repeat(crate::v1::MAX_LINE)]);
}
