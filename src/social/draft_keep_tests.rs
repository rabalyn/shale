//! The post that is being written is kept (SOC-085, #1459). The file is read and written in folders of the tests' own (never a vault); time is an
//! input of the keeper (`Instant`s the test makes), so no test waits and none depends on the speed of the machine.

use super::actions::{ActionError, InstanceInfo, Visibility};
use super::compose::{Compose, Stage};
use super::draft_keep::{rescue_text, restored_visibility, should_keep, worth, Keeper, Kept, Saved, Status, MAX_FILE, MAX_MEDIA};
use super::poll::ComposePoll;
use super::schedule::ScheduleInput;
use super::tests::post;
use super::ui_tests::{wait_for, W};
use super::write_tests::{compose, ctrl_enter, send_it, toast_has, type_text};
use super::{demo, Network, SocialAccountEntry};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const FILE: &str = "draft.json";

fn accounts() -> Vec<SocialAccountEntry> {
    vec![demo::account()]
}

fn info() -> InstanceInfo {
    InstanceInfo::defaults(Network::Mastodon)
}

fn boxed(text: &str) -> Compose {
    let mut c = Compose::new(7, &demo::account().account.id, "home");
    c.text = text.into();
    c
}

/// A file that starts like a PNG picture (the box checks the first bytes only when a file is added).
fn png(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    bytes.extend_from_slice(&[0; 32]);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn mp4(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    let mut bytes = vec![0, 0, 0, 0x18];
    bytes.extend_from_slice(b"ftypmp42");
    bytes.extend_from_slice(&[0; 32]);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn read_saved(dir: &Path) -> Saved {
    serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap()
}

/// What a start finds: the file written by `k` read back by a keeper of the next run.
fn next_start(dir: &Path) -> (Option<Kept>, Option<String>) {
    let (saved, problem) = Keeper::at(dir.to_path_buf()).load();
    (saved.map(|saved| Kept { saved }), problem)
}

/// The box of a kept post as the next run restores it (the same account).
fn restored(dir: &Path) -> Compose {
    let (kept, problem) = next_start(dir);
    assert_eq!(problem, None);
    kept.expect("a post was kept").restore(&demo::account(), &info(), 9, dir, crate::time::now())
}

// spec: SOC-085
#[test]
fn soc_085_the_post_is_written_1_5_seconds_after_the_last_change_and_at_the_latest_5_after_the_first_that_is_not_saved() {
    let store = test_dir::TestDir::new("draft-timing");
    let dir = store.join("post-draft");
    let (acc, t0) = (accounts(), Instant::now());
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut k = Keeper::at(dir.clone());
    let mut c = boxed("one");
    k.tick(Some(&c), &acc, at(0));
    k.tick(Some(&c), &acc, at(1499));
    assert_eq!((k.writes, dir.join(FILE).exists()), (0, false), "the rest of 1.5 s has not passed");
    k.tick(Some(&c), &acc, at(1500));
    assert_eq!((k.writes, read_saved(&dir).text.as_str()), (1, "one"));
    k.tick(Some(&c), &acc, at(9000));
    assert_eq!(k.writes, 1, "nothing changed: nothing is written again");
    // typing without a pause: a change every second keeps the rest from passing, the limit of 5 s writes
    for (i, text) in ["a", "ab", "abc", "abcd", "abcde"].into_iter().enumerate() {
        c.text = text.into();
        k.tick(Some(&c), &acc, at(20_000 + i as u64 * 1000));
    }
    k.tick(Some(&c), &acc, at(24_999));
    assert_eq!(k.writes, 1, "4.999 s after the first change that was not saved");
    c.text = "abcdef".into();
    k.tick(Some(&c), &acc, at(25_000));
    assert_eq!((k.writes, read_saved(&dir).text.as_str()), (2, "abcdef"), "the limit of 5 s");
    // a change is a new rest of 1.5 s
    c.text = "abcdefg".into();
    k.tick(Some(&c), &acc, at(30_000));
    k.tick(Some(&c), &acc, at(31_499));
    assert_eq!(k.writes, 2);
    k.tick(Some(&c), &acc, at(31_500));
    assert_eq!(k.writes, 3);
    assert_eq!(k.due(), None, "nothing waits");
}

// spec: SOC-085
#[test]
fn soc_085_a_failing_write_backs_off_is_told_once_and_the_next_one_that_works_writes_the_file() {
    let store = test_dir::TestDir::new("draft-failing");
    // a file where the folder is to be: nothing can be written there
    std::fs::write(store.join("blocked"), b"in the way").unwrap();
    let dir = store.join("blocked").join("post-draft");
    let (acc, t0) = (accounts(), Instant::now());
    let at = |ms: u64| t0 + Duration::from_millis(ms);
    let mut k = Keeper::at(dir.clone());
    let c = boxed("keep me");
    let mut told = vec![];
    for ms in [0, 1500, 1600, 2499, 2500, 4499, 4500, 5000, 8499] {
        told.extend(k.tick(Some(&c), &acc, at(ms)));
    }
    assert_eq!(k.tries, 3, "tries at 1.5 s, 2.5 s (1 s later) and 4.5 s (2 s later), not at every pass");
    assert_eq!(told.len(), 1, "told once: {told:?}");
    assert!(told[0].contains("could not be kept on this computer"), "{told:?}");
    assert!(k.due().is_some(), "it still waits");
    std::fs::remove_file(store.join("blocked")).unwrap();
    // the next try is due 4 s after the third (4.5 s + 4 s)
    assert_eq!(k.tick(Some(&c), &acc, at(8499)), None);
    assert_eq!((k.tries, k.writes), (3, 0));
    assert_eq!(k.tick(Some(&c), &acc, at(8500)), None);
    assert_eq!((k.tries, k.writes), (4, 1));
    assert_eq!(read_saved(&dir).text, "keep me");
}

// spec: SOC-085
#[test]
fn soc_085_the_file_is_readable_by_the_user_only_and_holds_no_token() {
    let store = test_dir::TestDir::new("draft-private");
    let dir = store.join("post-draft");
    let mut entry = demo::account();
    entry.secret = crate::secret::Secret::new("tok-never-in-the-file");
    let mut k = Keeper::at(dir.clone());
    assert_eq!(k.save_now(&boxed("a post"), std::slice::from_ref(&entry), Instant::now()), None);
    let text = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert!(!text.contains("tok-never-in-the-file") && !text.contains("secret"), "{text}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&dir.join(FILE)), mode(&dir)), (0o600, 0o700));
    }
}

// spec: SOC-085
#[test]
fn soc_085_every_field_of_the_box_comes_back_through_the_file() {
    let store = test_dir::TestDir::new("draft-round-trip");
    let (dir, files) = (store.join("post-draft"), test_dir::TestDir::new("draft-round-trip-files"));
    let real = png(&files, "holiday.png");
    let pasted = png(&files, "pasted-1-0.png");
    let mut parent = post("p1", "bob", 100, None);
    parent.visibility = Some("private".into());
    parent.cid = "cid-p1".into();
    let mut c = boxed("Hello @bob@m.test");
    c.reply = Some(Box::new(parent));
    c.cw_on = true;
    c.cw = "a warning".into();
    c.visibility = Visibility::Private;
    c.language = "de".into();
    c.pictures = vec![super::actions::DraftPicture { path: real.clone(), alt: "a beach".into() }, super::actions::DraftPicture { path: pasted.clone(), alt: "a paste".into() }];
    c.pasted = vec![pasted.clone()];
    let future = crate::time::now() + 7200;
    c.schedule = Some(ScheduleInput::at(future));
    c.attempt = Some(("key-1".into(), "what".into()));
    assert_eq!(Keeper::at(dir.clone()).save_now(&c, &accounts(), Instant::now()), None);
    // the pasted picture exists only as a temporary file: it is kept beside the file
    std::fs::remove_file(&pasted).unwrap();
    let r = restored(&dir);
    assert_eq!((r.tab, r.account.as_str(), r.feed.as_str(), r.stage), (9, "mastodon:ada@demo.social", "home", Stage::Edit));
    assert_eq!((r.text.as_str(), r.cw_on, r.cw.as_str(), r.visibility, r.language.as_str()), ("Hello @bob@m.test", true, "a warning", Visibility::Private, "de"));
    assert_eq!((r.reply.as_ref().map(|p| (p.id.clone(), p.cid.clone(), p.author.handle.clone())), r.quote.is_none()), (Some(("p1".into(), "cid-p1".into(), "bob@m.test".into())), true));
    assert_eq!(r.schedule, Some(ScheduleInput::at(future)));
    assert_eq!(r.attempt, Some(("key-1".into(), "what".into())));
    assert_eq!(r.error, None, "nothing was lost");
    assert_eq!(r.pictures.len(), 2);
    assert_eq!((r.pictures[0].path.clone(), r.pictures[0].alt.as_str()), (real, "a beach"));
    assert_eq!(r.pictures[1].alt, "a paste");
    assert!(r.pictures[1].path.starts_with(dir.join("media")) && r.pictures[1].path.is_file(), "{:?}", r.pictures[1].path);
    assert_eq!(r.pasted, vec![r.pictures[1].path.clone()], "a kept copy is the box's own temporary file again: it goes with the post");
    // a quote with a poll, and a video with its description
    let mut q = boxed("quoting");
    q.quote = Some(Box::new(post("q1", "carol", 50, None)));
    q.poll = Some(ComposePoll { options: vec!["yes".into(), "no".into()], expires_in: 3600, multiple: true, hide_totals: true });
    assert_eq!(Keeper::at(dir.clone()).save_now(&q, &accounts(), Instant::now()), None);
    let r = restored(&dir);
    assert_eq!((r.quote.as_ref().map(|p| p.id.as_str()), r.reply.is_none()), (Some("q1"), true));
    assert_eq!(r.poll, q.poll);
    let mut v = boxed("a video");
    v.video = Some(super::video::DraftVideo { path: mp4(&files, "clip.mp4"), alt: "a clip".into() });
    assert_eq!(Keeper::at(dir.clone()).save_now(&v, &accounts(), Instant::now()), None);
    let r = restored(&dir);
    assert_eq!(r.video, v.video);
    assert!(!dir.join("media").exists() || std::fs::read_dir(dir.join("media")).unwrap().count() == 0, "the copies of an older post are not kept");
}

// spec: SOC-085
#[test]
fn soc_085_a_file_or_pasted_picture_that_is_gone_or_too_big_is_named_in_the_restored_box_and_the_text_stays() {
    let store = test_dir::TestDir::new("draft-missing");
    let (dir, files) = (store.join("post-draft"), test_dir::TestDir::new("draft-missing-files"));
    let (gone, big) = (png(&files, "gone.png"), png(&files, "pasted-big.png"));
    // a pasted picture over the limit is not copied
    let f = std::fs::OpenOptions::new().write(true).open(&big).unwrap();
    f.set_len(MAX_MEDIA + 1).unwrap();
    let mut c = boxed("text stays");
    c.pictures = vec![super::actions::DraftPicture { path: gone.clone(), alt: "x".into() }, super::actions::DraftPicture { path: big.clone(), alt: "y".into() }];
    c.pasted = vec![big];
    assert_eq!(Keeper::at(dir.clone()).save_now(&c, &accounts(), Instant::now()), None);
    std::fs::remove_file(&gone).unwrap();
    let r = restored(&dir);
    assert_eq!(r.text, "text stays");
    assert!(r.pictures.is_empty(), "{:?}", r.pictures);
    let said = r.error.expect("the box says what is missing");
    assert!(said.contains("gone.png") && said.contains("A pasted picture was not kept"), "{said}");
}

// spec: SOC-085
#[test]
fn soc_085_a_restored_post_is_never_more_public_than_it_was() {
    let mut s = Saved { account: "mastodon:ada@demo.social".into(), visibility: "private".into(), ..Default::default() };
    assert_eq!(restored_visibility(&s), (Visibility::Private, false));
    for (word, parent, want, unknown) in [
        ("public", None, Visibility::Public, false),
        ("unlisted", None, Visibility::Unlisted, false),
        ("direct", Some("public"), Visibility::Direct, false),
        ("public", Some("private"), Visibility::Private, false),
        ("unlisted", Some("direct"), Visibility::Direct, false),
        ("", None, Visibility::Direct, true),
        ("everyone", None, Visibility::Direct, true),
    ] {
        s.visibility = word.into();
        s.reply = parent.map(|v| crate::social::Post { visibility: Some(v.into()), ..post("p", "bob", 1, None) });
        assert_eq!(restored_visibility(&s), (want, unknown), "{word} {parent:?}");
    }
    // through the box: the visibility of the last post (public) and the default do not touch it
    let dir = test_dir::TestDir::new("draft-visibility");
    let mut c = boxed("followers only");
    c.visibility = Visibility::Private;
    assert_eq!(Keeper::at(dir.join("d")).save_now(&c, &accounts(), Instant::now()), None);
    let mut file = read_saved(&dir.join("d"));
    assert_eq!(restored(&dir.join("d")).visibility, Visibility::Private);
    file.visibility = "no such word".into();
    std::fs::write(dir.join("d").join(FILE), crate::vault_state::to_bytes(&file)).unwrap();
    let r = restored(&dir.join("d"));
    assert_eq!(r.visibility, Visibility::Direct);
    assert!(r.error.as_deref().is_some_and(|e| e.contains("most private")), "{:?}", r.error);
}

// spec: SOC-085
#[test]
fn soc_085_a_damaged_file_is_kept_aside_and_told_a_newer_one_is_used_and_never_overwritten_and_unknown_fields_are_ignored() {
    let store = test_dir::TestDir::new("draft-damaged");
    let dir = store.join("post-draft");
    std::fs::create_dir_all(&dir).unwrap();
    let broken = |dir: &Path| std::fs::read_dir(dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("draft.json.broken-")).count();
    let account = r#""account": "mastodon:ada@demo.social", "server": "https://demo.social", "handle": "ada@demo.social", "network": "mastodon""#;
    // not JSON, a field of the wrong type, no post in it, too big: kept aside, told, and nothing is offered
    let mut wanted = 0;
    for bad in ["{ not json".to_string(), format!("{{\"version\": 1, {account}, \"text\": 5}}"), "{}".to_string(), format!("{{\"version\": 1, {account}, \"text\": \"{}\"}}", "x".repeat(MAX_FILE as usize))] {
        std::fs::write(dir.join(FILE), bad).unwrap();
        let (kept, problem) = next_start(&dir);
        wanted += 1;
        assert!(kept.is_none(), "nothing is offered");
        assert!(problem.as_deref().is_some_and(|p| p.contains("could not be used") && p.contains("draft.json.broken-")), "{problem:?}");
        assert!(!dir.join(FILE).exists());
        assert_eq!(broken(&dir), wanted, "each damaged file is kept");
    }
    // unknown fields are ignored
    std::fs::write(dir.join(FILE), format!("{{\"version\": 1, {account}, \"text\": \"fine\", \"from_the_future\": [1, 2]}}")).unwrap();
    let (kept, problem) = next_start(&dir);
    assert_eq!((kept.map(|k| k.saved.text), problem), (Some("fine".into()), None));
    // a newer Shale's file is offered as far as it is understood and never overwritten
    let newer = format!("{{\"version\": 99, {account}, \"text\": \"from a newer Shale\", \"extra\": true}}");
    std::fs::write(dir.join(FILE), &newer).unwrap();
    let mut k = Keeper::at(dir.clone());
    let (saved, problem) = k.load();
    assert_eq!(saved.map(|s| s.text), Some("from a newer Shale".into()));
    assert!(problem.is_some_and(|p| p.contains("newer Shale")));
    let t0 = Instant::now();
    let c = boxed("new text");
    k.tick(Some(&c), &accounts(), t0);
    k.tick(Some(&c), &accounts(), t0 + Duration::from_secs(30));
    assert_eq!((k.writes, std::fs::read_to_string(dir.join(FILE)).unwrap()), (0, newer.clone()), "never overwritten");
    assert_eq!(k.save_now(&c, &accounts(), t0), None);
    assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), newer);
    // an explicit Discard still removes it
    assert_eq!(k.discard(), None);
    assert!(!dir.join(FILE).exists());
}

// spec: SOC-085
#[test]
fn soc_085_a_box_that_is_empty_again_or_holds_only_the_mention_of_a_reply_keeps_nothing_and_a_run_that_does_not_keep_writes_nothing() {
    let store = test_dir::TestDir::new("draft-empty");
    let dir = store.join("post-draft");
    let (acc, t0) = (accounts(), Instant::now());
    let mut k = Keeper::at(dir.clone());
    let mut c = boxed("something");
    k.tick(Some(&c), &acc, t0);
    k.tick(Some(&c), &acc, t0 + Duration::from_secs(2));
    assert!(dir.join(FILE).exists());
    c.text.clear();
    assert_eq!(k.tick(Some(&c), &acc, t0 + Duration::from_secs(3)), None);
    assert!(!dir.join(FILE).exists(), "the person emptied the box: nothing is kept");
    let mut reply = boxed("@bob@m.test ");
    reply.reply = Some(Box::new(post("p1", "bob", 1, None)));
    assert!(!worth(&reply), "the mention a reply starts with is no post");
    reply.text.push_str("thanks");
    assert!(worth(&reply));
    // a script or picture run, a second instance: it keeps nothing
    let mut off = Keeper::off();
    off.tick(Some(&boxed("typed")), &acc, t0);
    off.tick(Some(&boxed("typed")), &acc, t0 + Duration::from_secs(60));
    assert_eq!((off.tries, off.due(), off.flush(Some(&boxed("typed")), &acc, t0), off.save_now(&boxed("typed"), &acc, t0)), (0, None, Ok(()), None));
    assert!(should_keep(true, true) && !should_keep(true, false) && !should_keep(false, true) && !should_keep(false, false));
}

// spec: SOC-085, USE-004
#[test]
fn soc_085_the_kept_post_is_a_line_of_the_saved_data_outside_the_vault() {
    let store = test_dir::TestDir::new("draft-usage");
    let places = crate::data_usage::Places::in_folder(store.path());
    let line = |places: &crate::data_usage::Places| crate::data_usage::scan::outside(places).into_iter().find(|l| l.label == "Unsent post").expect("a line for the kept post");
    assert_eq!((line(&places).files, line(&places).path), (0, Some(places.post_draft.clone())));
    assert_eq!(Keeper::at(places.post_draft.clone()).save_now(&boxed("counted"), &accounts(), Instant::now()), None);
    assert_eq!(line(&places).files, 1);
}

// spec: SOC-085
#[test]
fn soc_085_the_text_of_a_box_that_could_not_be_kept_is_rescued_as_plain_text() {
    let mut c = boxed("the words");
    c.cw_on = true;
    c.cw = "warning".into();
    c.poll = Some(ComposePoll { options: vec!["a".into(), "b".into()], ..Default::default() });
    let text = rescue_text(&c);
    assert!(text.contains("the words") && text.contains("Content warning: warning") && text.contains("a | b"), "{text}");
}

/// A window with a kept post from an earlier run: the file is written by a keeper of its own, the window starts keeping in the same folder.
fn window_with_kept(tag: &str, mut c: Compose) -> (W, test_dir::TestDir) {
    let store = test_dir::TestDir::new(&format!("draft-ui-{tag}"));
    let mut w = W::new(tag);
    c.account = w.app.cfg.social_accounts[0].account.id.clone();
    assert_eq!(Keeper::at(store.join("p")).save_now(&c, &w.app.cfg.social_accounts, Instant::now()), None);
    w.app.social.start_keeping(store.join("p"));
    w.frames(3);
    (w, store)
}

// spec: SOC-051, SOC-085
#[test]
fn soc_085_at_the_next_start_a_notice_offers_the_post_and_nothing_pops_up_and_the_post_stays_until_it_is_answered() {
    let (mut w, store) = window_with_kept("notice", boxed("my unsent post"));
    assert!(w.app.social.kept.is_some() && w.app.social.compose.is_none(), "no box over the person's work");
    let (cont, discard) = (w.rect("kept-post:continue"), w.rect("kept-post:discard"));
    assert!(cont.max.x <= discard.min.x + 0.5, "two buttons side by side");
    assert!(!w.app.social.rects.iter().any(|r| r.0 == "kept-post:copy"));
    // time passes and frames run: the file is not touched while it waits
    let before = std::fs::read(store.join("p").join(FILE)).unwrap();
    crate::scheduler::advance(Duration::from_secs(60));
    w.frames(5);
    assert_eq!(std::fs::read(store.join("p").join(FILE)).unwrap(), before);
    // New post behaves like a box with something written (SOC-051): it asks to continue or discard first
    w.click("new-post");
    assert!(w.app.social.compose.is_none() && toast_has(&w, "discard the kept post first"));
    // over several starts: the next run finds it as it was
    assert_eq!(next_start(&store.join("p")).0.map(|k| k.saved.text), Some("my unsent post".into()));
    // Continue writing: the box opens in the Feeds tab with the text; nothing was sent
    w.click("kept-post:continue");
    let c = compose(&w);
    assert_eq!((c.text.as_str(), c.stage, c.error.clone(), c.tab), ("my unsent post", Stage::Edit, None, w.app.tabbar.tabs[w.app.tabbar.active].id));
    assert!(w.app.social.kept.is_none() && !w.app.social.rects.iter().any(|r| r.0.starts_with("kept-post:")), "the notice is gone");
    assert!(w.script.sends.lock().unwrap().is_empty());
    assert!(store.join("p").join(FILE).exists(), "the file stays until the post is out or the box is closed on purpose");
    // Cancel closes it on purpose: the file goes
    w.click("compose:cancel");
    assert!(w.app.social.compose.is_none() && !store.join("p").join(FILE).exists());
}

// spec: SOC-085
#[test]
fn soc_085_discard_removes_the_kept_post_and_its_copies() {
    let files = test_dir::TestDir::new("draft-discard-files");
    let pasted = png(&files, "pasted-2-0.png");
    let mut c = boxed("to discard");
    c.pictures = vec![super::actions::DraftPicture { path: pasted.clone(), alt: String::new() }];
    c.pasted = vec![pasted];
    let (mut w, store) = window_with_kept("discard", c);
    assert_eq!(std::fs::read_dir(store.join("p").join("media")).unwrap().count(), 1);
    w.click("kept-post:discard");
    assert!(w.app.social.kept.is_none() && w.app.social.compose.is_none());
    assert!(!store.join("p").join(FILE).exists() && !store.join("p").join("media").exists());
    assert!(!w.app.social.rects.iter().any(|r| r.0.starts_with("kept-post:")));
    w.click("new-post");
    assert!(w.app.social.compose.is_some(), "a new post can be written now");
}

// spec: SOC-085
#[test]
fn soc_085_a_post_whose_account_is_gone_or_changed_is_not_put_in_a_box_but_its_text_can_be_copied() {
    for (tag, change) in [("gone", 0), ("changed", 1)] {
        let (mut w, store) = window_with_kept(tag, boxed("words to keep"));
        match change {
            0 => w.app.cfg.social_accounts.clear(),
            _ => w.app.cfg.social_accounts[0].account.handle = "other@demo.social".into(),
        }
        w.frames(3);
        let (kept, accounts) = (w.app.social.kept.clone().unwrap(), w.app.cfg.social_accounts.clone());
        assert!(matches!(kept.status(&accounts), Status::TextOnly(_)), "{tag}");
        assert!(!w.app.social.rects.iter().any(|r| r.0 == "kept-post:continue"), "{tag}: no way to put it in a box by itself");
        w.click("kept-post:copy");
        assert!(w.app.social.compose.is_none() && w.app.social.kept.is_some(), "{tag}: copying keeps it");
        wait_for(&mut w, |w| toast_has(w, "The text of the post is copied"));
        w.click("kept-post:discard");
        assert!(w.app.social.kept.is_none() && !store.join("p").join(FILE).exists(), "{tag}");
    }
}

// spec: SOC-085
#[test]
fn soc_085_the_post_is_written_while_it_is_typed_and_goes_when_it_is_out_or_the_box_is_cancelled() {
    let _held = crate::ui_test_support::HeldClock::new();
    let store = test_dir::TestDir::new("draft-lifecycle");
    let file = store.join("p").join(FILE);
    let mut w = W::new("lifecycle");
    w.app.social.keep = Keeper::at(store.join("p"));
    w.click("new-post");
    type_text(&mut w, "an unfinished thought");
    assert!(!file.exists(), "not before the rest of 1.5 s");
    crate::scheduler::advance(Duration::from_secs(2));
    w.frames(2);
    assert!(read_text(&file).contains("an unfinished thought"));
    // sent: the file goes when the server has confirmed
    send_it(&mut w);
    wait_for(&mut w, |w| w.app.social.compose.is_none());
    assert!(!file.exists(), "the post is out");
    // cancelled
    w.click("new-post");
    type_text(&mut w, "second try");
    crate::scheduler::advance(Duration::from_secs(2));
    w.frames(2);
    assert!(file.exists());
    w.click("compose:cancel");
    assert!(w.app.social.compose.is_none() && !file.exists(), "closed on purpose");
}

fn read_text(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap_or_default()
}

// spec: SOC-085, SOC-057
#[test]
fn soc_085_a_send_that_has_begun_is_marked_may_be_out_until_the_server_has_answered_and_a_restart_does_not_post_it_twice_without_a_warning() {
    let _held = crate::ui_test_support::HeldClock::new();
    let store = test_dir::TestDir::new("draft-sending");
    let (dir, file) = (store.join("p"), store.join("p").join(FILE));
    let mut w = W::new("sending");
    w.app.social.keep = Keeper::at(dir.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    *w.script.send_gate.lock().unwrap() = Some(rx);
    w.click("new-post");
    type_text(&mut w, "on its way");
    // the send begins at once: nothing waits for the 1.5 s
    send_it(&mut w);
    wait_for(&mut w, |w| w.script.sends.lock().unwrap().len() == 1);
    assert_eq!(compose(&w).stage, Stage::Sending);
    let saved = read_saved(&dir);
    assert_eq!((saved.text.as_str(), saved.maybe_out), ("on its way", true), "the file says: it may be out already");
    let key = w.script.sends.lock().unwrap()[0].key.clone();
    // a crash now: the next start offers it with the warning, and the same draft carries the same key, so the server does not post it twice
    let (kept, _) = next_start(&dir);
    let kept = kept.unwrap();
    assert!(kept.saved.maybe_out);
    let mut back = kept.restore(&demo::account(), &info(), 3, &dir, crate::time::now());
    assert!(back.maybe_out && back.stage == Stage::Edit, "never sent by itself");
    assert_eq!(back.draft(Network::Mastodon, &info()).key, key);
    // the answer comes: the file goes
    tx.send(()).unwrap();
    wait_for(&mut w, |w| w.app.social.compose.is_none());
    assert!(!file.exists());
}

// spec: SOC-085
#[test]
fn soc_085_a_send_that_failed_is_not_marked_and_the_box_that_comes_back_says_nothing_of_it() {
    let _held = crate::ui_test_support::HeldClock::new();
    let store = test_dir::TestDir::new("draft-failed-send");
    let dir = store.join("p");
    let mut w = W::new("failed-send");
    w.app.social.keep = Keeper::at(dir.clone());
    w.script.send_answers.lock().unwrap().push(Err(ActionError::Failed("the server is down".into())));
    w.click("new-post");
    type_text(&mut w, "will fail");
    send_it(&mut w);
    wait_for(&mut w, |w| w.app.social.compose.as_ref().is_some_and(|c| c.stage == Stage::Edit && c.error.is_some()));
    crate::scheduler::advance(Duration::from_secs(2));
    w.frames(3);
    let saved = read_saved(&dir);
    assert_eq!((saved.text.as_str(), saved.maybe_out), ("will fail", false), "the server said it failed");
    assert!(!compose(&w).maybe_out);
}

// spec: SOC-063, SOC-085
#[test]
fn soc_085_a_scheduled_time_that_has_passed_does_not_send_the_restored_post_at_once() {
    let mut c = boxed("for 2020");
    c.schedule = Some(ScheduleInput { date: "2020-01-01".into(), time: "10:00".into() });
    let (mut w, _store) = window_with_kept("past", c);
    w.click("kept-post:continue");
    let c = compose(&w);
    assert!(c.error.as_deref().is_some_and(|e| e.contains("Send now instead")), "{:?}", c.error);
    assert!(c.problem(Network::Mastodon, &info()).is_some(), "Send waits until the time is good");
    ctrl_enter(&mut w);
    assert_eq!(compose(&w).stage, Stage::Edit, "no question, no send");
    assert!(w.script.sends.lock().unwrap().is_empty());
}
