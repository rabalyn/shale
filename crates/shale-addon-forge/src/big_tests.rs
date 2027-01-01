//! The tests of big answers (FRG-280, #1567): a commit of many files, a long list and a long thread, on the pretend GitHub. They count requests and bytes.

use crate::engine::MAX_ANSWER_BODIES;
use crate::error::ForgeError;
use crate::fake_server::{HEAD_SHA, REPO};
use crate::parse::MAX_BODY;
use crate::testkit::{issues_target, item_params, list_params, rig, Rig};
use serde_json::{json, Value};
use shale_source_protocol::framing::MAX_LINE;
use shale_source_protocol::{feature, ForgeItemKind, ANSWER_TOO_BIG, MAX_READ_CHUNK};

/// GitHub's answer for an issue list or a thread: `count` rows, each with a body of `body` bytes.
fn rows(count: usize, body: usize) -> String {
    let row = |i: usize| {
        json!({"id": i, "number": i, "title": format!("Row {i}"), "state": "open", "comments": 0, "body": "x".repeat(body), "user": {"login": "labowner"},
            "html_url": format!("https://github.com/{REPO}/issues/{i}"), "created_at": "2026-12-14T15:00:00Z", "updated_at": "2026-12-14T15:00:00Z"})
    };
    Value::Array((1..=count).map(row).collect()).to_string()
}

fn overridden(target: &str, body: String) -> Rig {
    let r = rig();
    r.fake.server(|s| s.overrides.insert(target.to_string(), body));
    r
}

#[test]
fn frg_280_a_commit_of_many_files_is_one_small_request_and_its_number_of_files_is_the_last_page() {
    for files in [127, 400] {
        let r = rig();
        r.fake.server(|s| s.commit_files = Some(files));
        let commit = r.engine.item(&r.net, item_params(ForgeItemKind::Commit, HEAD_SHA)).unwrap();
        assert_eq!(commit.detail.commit.as_ref().unwrap().files_changed, Some(files as u32), "above 300 too, where the plain answer stops");
        assert_eq!(r.fake.requests(), [format!("GET /repos/{REPO}/commits/{HEAD_SHA}?per_page=1")]);
        assert!(r.fake.reads().is_empty(), "the answer is under 512 KiB: nothing is read in chunks");
    }
}

#[test]
fn frg_280_an_answer_over_512_kib_is_read_in_chunks_and_arrives_whole() {
    let body = rows(30, 30_000);
    let size = body.len();
    assert!(size > MAX_READ_CHUNK);
    let r = overridden(&issues_target(1), body);
    let list = r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap();
    assert_eq!(list.items.len(), 30);
    assert_eq!(r.fake.count(), 1);
    assert_eq!(r.fake.reads(), (0..size.div_ceil(MAX_READ_CHUNK)).map(|i| (i * MAX_READ_CHUNK) as u64).collect::<Vec<_>>());
    assert!(crate::server::hello().features.iter().any(|f| f == feature::HTTP_READ), "the host keeps big answers only for an add-on that asks for it");
}

#[test]
fn frg_280_an_answer_that_is_too_big_is_said_so_and_not_asked_again() {
    // over the limit with `http-read`, and over 512 KiB with a host that has not got it
    for (size, large) in [(MAX_BODY / 30 + 1, true), (30_000, false)] {
        let body = rows(30, size);
        let last = body.len() as u64 - 1;
        let r = overridden(&issues_target(1), body);
        if !large {
            r.fake.without_large_answers();
        }
        let error = r.engine.list(&r.net, list_params(ForgeItemKind::Issue, 1)).unwrap_err();
        assert_eq!(error, ForgeError::TooLarge);
        // (the last byte only, so that the host drops what it kept)
        assert_eq!((r.fake.count(), r.fake.reads()), (1, if large { vec![last] } else { Vec::new() }), "one request, no retry, and nothing of it is taken");
        let said = error.rpc();
        assert_eq!((said.code, said.message.as_str()), (ANSWER_TOO_BIG, "The forge's answer is too big for Shale to show."));
    }
}

#[test]
fn frg_280_the_texts_of_an_item_and_its_comments_fit_one_line_and_the_longest_are_cut() {
    let mut thread: Vec<Value> = serde_json::from_str(&rows(30, 100_000)).unwrap();
    thread[0]["body"] = json!("short");
    let r = overridden(&format!("/repos/{REPO}/issues/20/comments"), Value::Array(thread).to_string());
    let item = r.engine.item(&r.net, item_params(ForgeItemKind::Issue, "20")).unwrap();
    let page = r.engine.comments(&r.net, shale_source_protocol::ForgeCommentsParams { account: crate::testkit::ACCOUNT.into(), repo: REPO.into(), kind: ForgeItemKind::Issue, id: "20".into(), page: 1 }).unwrap();
    for (what, line, comments) in [("item", serde_json::to_vec(&item).unwrap(), &item.comments), ("comments", serde_json::to_vec(&page).unwrap(), &page.comments)] {
        assert!(line.len() < MAX_LINE, "{what}: {} bytes", line.len());
        assert_eq!((comments[0].body_markdown.as_str(), comments[0].body_truncated), ("short", false), "{what}");
        assert!(comments[1..].iter().all(|c| c.body_truncated && !c.body_markdown.is_empty()), "{what}");
        assert!(comments.iter().map(|c| c.body_markdown.len()).sum::<usize>() <= MAX_ANSWER_BODIES, "{what}");
    }
}
