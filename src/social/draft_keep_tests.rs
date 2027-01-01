//! The post that is being written is kept (SOC-085, #1459). The file is read and written in folders of the tests' own (never a vault); time is an
//! input of the keeper (`Instant`s the test makes), so no test waits and none depends on the speed of the machine.

use super::actions::{ActionError, InstanceInfo, Visibility};
use super::compose::{Compose, Role, Stage};
use super::draft_keep::{rescue_text, restored_visibility, should_keep, worth, Keeper, Kept, Saved, SavedRef, Status, MAX_FILE, MAX_MEDIA};
use super::poll::ComposePoll;
use super::schedule::ScheduleInput;
use super::tests::post;
use super::ui_tests::{wait_for, W};
use super::write_tests::{compose, ctrl_enter, send_it, toast_has, type_text};
use super::{demo, Account, Network, SocialAccountEntry};
use eframe::egui;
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
    (saved.map(Kept::from_file), problem)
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
    // what the answered post says is never written (it can be someone's followers-only post)
    parent.text_markdown = "SECRET words of the parent".into();
    parent.content_warning = Some("SECRET warning".into());
    parent.author.display_name = "Secret Name".into();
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
    let bytes = std::fs::read_to_string(dir.join(FILE)).unwrap();
    assert!(!bytes.contains("SECRET") && !bytes.contains("Secret Name"), "{bytes}");
    // nothing of the answered post but its reference: the keys are exactly the fields of `SavedRef`
    let json: serde_json::Value = serde_json::from_str(&bytes).unwrap();
    let mut keys: Vec<&str> = json["reply"].as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["cid", "id", "root_cid", "root_uri", "url", "visibility"]);
    // the pasted picture exists only as a temporary file: it is kept beside the file
    std::fs::remove_file(&pasted).unwrap();
    let r = restored(&dir);
    assert_eq!((r.tab, r.account.as_str(), r.feed.as_str(), r.stage), (9, "mastodon:ada@demo.social", "home", Stage::Edit));
    assert_eq!((r.text.as_str(), r.cw_on, r.cw.as_str(), r.visibility, r.language.as_str()), ("Hello @bob@m.test", true, "a warning", Visibility::Private, "de"));
    assert_eq!((r.reply.as_ref().map(|p| (p.id.clone(), p.cid.clone(), p.author.handle.clone())), r.quote.is_none()), (Some(("p1".into(), "cid-p1".into(), String::new())), true));
    assert!(r.unloaded && r.answer_id(Role::Reply) == Some("p1"), "the answered post comes back as a reference, to be loaded");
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
    let mut quoted = post("q1", "carol", 50, None);
    quoted.text_markdown = "SECRET quoted words".into();
    q.quote = Some(Box::new(quoted));
    q.poll = Some(ComposePoll { options: vec!["yes".into(), "no".into()], expires_in: 3600, multiple: true, hide_totals: true });
    assert_eq!(Keeper::at(dir.clone()).save_now(&q, &accounts(), Instant::now()), None);
    assert!(!std::fs::read_to_string(dir.join(FILE)).unwrap().contains("SECRET"));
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
        s.reply = parent.map(|v| SavedRef { id: "p".into(), visibility: v.into(), ..Default::default() });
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
    c.pictures = vec![super::actions::DraftPicture { path: PathBuf::from("beach.png"), alt: "a sunny beach".into() }];
    c.video = Some(super::video::DraftVideo { path: PathBuf::from("clip.mp4"), alt: "a short clip".into() });
    let text = rescue_text(&c);
    assert!(text.contains("the words") && text.contains("Content warning: warning") && text.contains("a | b"), "{text}");
    assert!(text.contains("a sunny beach") && text.contains("a short clip"), "the descriptions were typed too: {text}");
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

// spec: SOC-085, NAV-032
// the break: in `social/compose_ui.rs::show` read the keys with `tab.keys || c.stage != Stage::Sending` again
#[test]
fn soc_085_esc_in_another_pane_keeps_the_post_and_its_kept_copy() {
    let _held = crate::ui_test_support::HeldClock::new();
    let store = test_dir::TestDir::new("draft-pane-keys");
    let file = store.join("p").join(FILE);
    let mut w = W::new("pane-keys");
    w.app.social.keep = Keeper::at(store.join("p"));
    w.click("new-post");
    type_text(&mut w, "not sent yet");
    crate::scheduler::advance(Duration::from_secs(2));
    w.frames(2);
    assert!(file.exists());
    w.app.open_in_split_right(crate::app::View::calendar());
    w.frames(3);
    let esc = || egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    ctrl_enter(&mut w);
    assert_eq!(compose(&w).stage, Stage::Edit, "no question from another pane");
    w.frame(vec![esc()]);
    w.frames(2);
    assert_eq!(compose(&w).text, "not sent yet");
    assert!(read_text(&file).contains("not sent yet"), "the kept copy stays");
    w.app.focus_pane(0);
    w.frames(3);
    ctrl_enter(&mut w);
    assert_eq!(compose(&w).stage, Stage::Confirm, "with its pane focused the keys act");
    w.frame(vec![esc()]);
    w.frames(2);
    assert_eq!(compose(&w).stage, Stage::Edit);
    w.frame(vec![esc()]);
    w.frames(2);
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

fn bluesky() -> SocialAccountEntry {
    SocialAccountEntry { account: Account::new(Network::Bluesky, "https://bsky.social", "ada.bsky.social", "Ada"), secret: Default::default() }
}

/// A box of `e` kept in `dir` and restored with `info` (the limits of the server are not known at the restore: the defaults).
fn restored_for(dir: &Path, c: &Compose, e: &SocialAccountEntry, info: &InstanceInfo) -> Compose {
    assert_eq!(Keeper::at(dir.to_path_buf()).save_now(c, std::slice::from_ref(e), Instant::now()), None);
    let (kept, problem) = next_start(dir);
    assert_eq!(problem, None);
    kept.unwrap().restore(e, info, 9, dir, crate::time::now())
}

// spec: SOC-085
#[test]
fn soc_085_what_the_server_will_allow_is_not_known_at_the_restore_so_nothing_typed_is_cut_and_send_checks_it() {
    let store = test_dir::TestDir::new("draft-limits");
    let (dir, files) = (store.join("post-draft"), test_dir::TestDir::new("draft-limits-files"));
    // a poll of six options (the default allows four), the way a server that allows more would have it
    let mut c = boxed("a poll");
    c.poll = Some(ComposePoll { options: (1..=6).map(|i| format!("option {i}")).collect(), ..Default::default() });
    let r = restored_for(&dir, &c, &demo::account(), &info());
    assert_eq!(r.poll, c.poll, "no option is cut");
    assert!(r.problem(Network::Mastodon, &info()).is_some_and(|p| p.contains("at most 4")), "Send refuses what the server does not take");
    // a video above the default size (40 MB) that this server allows, with its description
    let clip = mp4(&files, "big.mp4");
    std::fs::OpenOptions::new().write(true).open(&clip).unwrap().set_len(super::video::MASTODON_VIDEO_BYTES + 1).unwrap();
    let mut v = boxed("a video");
    v.video = Some(super::video::DraftVideo { path: clip, alt: "a long clip".into() });
    let r = restored_for(&dir, &v, &demo::account(), &info());
    assert_eq!((r.video.as_ref().map(|v| v.alt.as_str()), r.error), (Some("a long clip"), None));
    // the description of a Bluesky video is cut at the limit of its field (10 000), not at 1500
    let (e, mut b) = (bluesky(), boxed("on bluesky"));
    b.account = e.account.id.clone();
    b.video = Some(super::video::DraftVideo { path: mp4(&files, "b.mp4"), alt: "x".repeat(10_001) });
    let r = restored_for(&dir, &b, &e, &InstanceInfo::defaults(Network::Bluesky));
    assert_eq!(r.video.map(|v| v.alt.chars().count()), Some(super::compose::ALT_CHARS_BLUESKY_VIDEO));
    assert_eq!((super::compose::video_alt_limit(Network::Bluesky), super::compose::video_alt_limit(Network::Mastodon)), (10_000, 1500));
}

// spec: SOC-085
#[test]
fn soc_085_a_picture_that_cannot_be_attached_at_the_restore_is_said_with_its_description_and_its_pasted_copy_is_not_pruned_while_the_box_is_open() {
    let _held = crate::ui_test_support::HeldClock::new();
    let files = test_dir::TestDir::new("draft-refused-files");
    let pasted = png(&files, "pasted-3-0.png");
    let mut c = boxed("with a picture");
    c.pictures = vec![super::actions::DraftPicture { path: pasted.clone(), alt: "my beloved dog".into() }];
    c.pasted = vec![pasted];
    let (mut w, store) = window_with_kept("refused", c);
    let copy = std::fs::read_dir(store.join("p").join("media")).unwrap().next().unwrap().unwrap().path();
    // the copy cannot be used now (a disk that is not there, a file that is unreadable for a moment)
    std::fs::write(&copy, b"not a picture").unwrap();
    w.click("kept-post:continue");
    let said = compose(&w).error.clone().expect("the box says what was refused");
    assert!(compose(&w).pictures.is_empty() && said.contains("Its description: “my beloved dog”"), "{said}");
    // the next writes drop the picture from the file, but the copy stays while the box is open
    type_text(&mut w, " more");
    crate::scheduler::advance(Duration::from_secs(2));
    w.frames(3);
    assert!(read_saved(&store.join("p")).pictures.is_empty() && copy.exists(), "not pruned");
    w.click("compose:cancel");
    assert!(!copy.exists(), "closed on purpose: it goes with the file");
}

// spec: SOC-085
#[test]
fn soc_085_a_pasted_picture_is_copied_once_however_often_the_post_is_written_and_the_total_counts_what_is_kept() {
    let store = test_dir::TestDir::new("draft-copies");
    let (dir, files) = (store.join("post-draft"), test_dir::TestDir::new("draft-copies-files"));
    let mut c = boxed("t0");
    for i in 0..4u8 {
        let p = files.join(format!("pasted-9-{i}.png"));
        std::fs::write(&p, vec![i + 1; 7 << 20]).unwrap();
        c.pictures.push(super::actions::DraftPicture { path: p.clone(), alt: String::new() });
        c.pasted.push(p);
    }
    let mut k = Keeper::at(dir.clone());
    for n in 0..5 {
        c.text = format!("text {n}");
        assert_eq!(k.save_now(&c, &accounts(), Instant::now()), None);
    }
    assert_eq!(k.writes, 5);
    assert_eq!(k.copies(), 3, "one copy for each picture that fits, not one per write; the fourth does not fit the 24 MB");
    let kept: Vec<bool> = read_saved(&dir).pictures.iter().map(|m| m.kept.is_some()).collect();
    assert_eq!(kept, [true, true, true, false]);
}

// spec: SOC-085
#[cfg(unix)]
#[test]
fn soc_085_a_damaged_file_that_cannot_be_set_aside_is_not_overwritten_by_the_next_post() {
    use std::os::unix::fs::PermissionsExt;
    let store = test_dir::TestDir::new("draft-no-aside");
    let dir = store.join("post-draft");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(FILE), "{ not json").unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
    // (a user who may write there anyway, such as root in a container, can set it aside: nothing to look at then)
    let can_write = std::fs::File::create(dir.join("probe")).is_ok();
    let mut k = Keeper::at(dir.clone());
    let (kept, problem) = k.load();
    let t0 = Instant::now();
    let told = k.save_now(&boxed("the next post"), &accounts(), t0);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    if can_write {
        return;
    }
    assert!(kept.is_none() && problem.is_some_and(|p| p.contains("could not be set aside")));
    assert_eq!((told, k.writes, std::fs::read_to_string(dir.join(FILE)).unwrap()), (None, 0, "{ not json".to_string()), "the damaged file is still what was said to be kept");
}

/// The Mastodon post that is answered, as the server would give it.
fn parent(visibility: &str) -> super::Post {
    let mut p = post("p9", "dora", 100, None);
    p.visibility = Some(visibility.into());
    p
}

// spec: SOC-085
#[test]
fn soc_085_the_answered_post_fills_the_box_when_it_arrives_and_changes_neither_who_may_see_it_nor_the_key_of_the_draft() {
    let (store, mut c) = (test_dir::TestDir::new("draft-fill"), boxed("@dora@m.test hello"));
    c.reply = Some(Box::new(parent("private")));
    c.visibility = Visibility::Private;
    let mut r = restored_for(&store.join("d"), &c, &demo::account(), &info());
    assert!(r.unloaded && r.reply.as_ref().is_some_and(|p| p.author.name().is_empty() && p.text_markdown.is_empty()), "only the reference");
    let before = r.draft(Network::Mastodon, &info()).key;
    for loaded in ["private", "public", "unlisted", "direct"] {
        let mut b = r.clone();
        b.fill_answer(Role::Reply, parent(loaded));
        assert_eq!((b.visibility, b.unloaded, b.text.as_str()), (Visibility::Private, false, "@dora@m.test hello"), "{loaded}: who may see it does not change");
        assert_eq!(b.reply.as_ref().map(|p| p.author.handle.as_str()), Some("dora@m.test"));
        assert_eq!(b.draft(Network::Mastodon, &info()).key, before, "the same draft has the same key before and after the load: {loaded}");
    }
    // a quote that an older server carries as a web address in the text: the address stays, so the key stays
    let mut q = boxed("see this");
    q.quote = Some(Box::new(parent("public")));
    let mut r = restored_for(&store.join("d"), &q, &demo::account(), &info());
    let before = r.draft(Network::Mastodon, &info()).key;
    r.fill_answer(Role::Quote, parent("public"));
    assert_eq!(r.draft(Network::Mastodon, &info()).key, before);
}

// spec: SOC-085
#[test]
fn soc_085_a_reference_that_is_not_enough_for_the_network_blocks_send_and_never_becomes_a_new_post_by_itself() {
    let mut c = boxed("an answer");
    c.unloaded = true;
    c.reply = Some(Box::new(SavedRef { id: "p9".into(), ..Default::default() }.stub(Network::Bluesky)));
    assert!(c.problem(Network::Bluesky, &InstanceInfo::defaults(Network::Bluesky)).is_some_and(|p| p.contains("content id")), "Bluesky needs the content id too");
    c.reply.as_mut().unwrap().cid = "cid".into();
    assert_eq!(c.answer_problem(Network::Bluesky, &InstanceInfo::defaults(Network::Bluesky)), None);
    c.reply = Some(Box::new(SavedRef::default().stub(Network::Mastodon)));
    assert!(c.answer_problem(Network::Mastodon, &info()).is_some(), "no id: not an answer that can be sent");
    c.make_new_post();
    assert_eq!((c.reply.is_none(), c.unloaded, c.answer_problem(Network::Mastodon, &info())), (true, false, None));
    // a quote for a server that cannot quote needs the web address, which is put into the text
    c.unloaded = true;
    c.quote = Some(Box::new(SavedRef { id: "q".into(), ..Default::default() }.stub(Network::Mastodon)));
    assert!(c.answer_problem(Network::Mastodon, &info()).is_some_and(|p| p.contains("web address")));
    assert_eq!(c.answer_problem(Network::Mastodon, &InstanceInfo { quotes: true, ..info() }), None);
}

// spec: SOC-085
#[test]
fn soc_085_nothing_is_fetched_before_continue_then_the_answered_post_is_loaded_or_the_box_says_it_could_not_be_and_still_sends_as_an_answer() {
    let mut c = boxed("@dora@m.test my answer");
    c.reply = Some(Box::new(parent("private")));
    c.visibility = Visibility::Private;
    let (mut w, store) = window_with_kept("answer", c.clone());
    w.frames(5);
    assert!(w.script.post_calls.lock().unwrap().is_empty(), "no network at the start");
    assert!(!std::fs::read_to_string(store.join("p").join(FILE)).unwrap().contains("DORA"), "no name of the author in the file");
    w.script.posts.lock().unwrap().push(parent("direct"));
    w.click("kept-post:continue");
    wait_for(&mut w, |w| w.app.social.compose.as_ref().is_some_and(|c| !c.unloaded));
    let c = compose(&w);
    assert_eq!((c.reply.as_ref().map(|p| p.author.handle.as_str()), c.visibility, c.text.as_str()), (Some("dora@m.test"), Visibility::Private, "@dora@m.test my answer"), "loaded; the loaded post is more private, the box is not changed");
    assert_eq!(*w.script.post_calls.lock().unwrap(), ["p9".to_string()]);
    // the next writes hold the reference only
    crate::scheduler::advance(Duration::from_secs(2));
    w.frames(3);
    let file = std::fs::read_to_string(store.join("p").join(FILE)).unwrap();
    assert!(!file.contains("DORA") && !file.contains("text of p9"), "{file}");
    w.click("compose:cancel");
    // not loadable (deleted, no right, offline): the text is there, Send answers with the stored id
    w.script.posts.lock().unwrap().clear();
    assert_eq!(Keeper::at(store.join("q")).save_now(&c_with_reply(), &w.app.cfg.social_accounts, Instant::now()), None);
    w.app.social.start_keeping(store.join("q"));
    w.frames(3);
    w.click("kept-post:continue");
    wait_for(&mut w, |w| w.app.social.compose.as_ref().is_some_and(|c| c.answer_error.is_some()));
    assert!(compose(&w).answer_error.as_deref().is_some_and(|e| e.contains("could not be loaded")));
    w.rect("compose:answer-retry");
    assert_eq!((compose(&w).problem(Network::Mastodon, &info()), compose(&w).text.as_str()), (None, "@dora@m.test my answer"));
    send_it(&mut w);
    wait_for(&mut w, |w| w.app.social.compose.is_none());
    let sent = w.script.sends.lock().unwrap()[0].clone();
    assert_eq!((sent.reply_to.map(|p| p.id), sent.visibility), (Some("p9".to_string()), Visibility::Private), "an answer to the stored id, not more public");
}

fn c_with_reply() -> Compose {
    let mut c = boxed("@dora@m.test my answer");
    c.reply = Some(Box::new(parent("private")));
    c.visibility = Visibility::Private;
    c
}

// spec: SOC-085
#[test]
fn soc_085_a_box_whose_reference_is_missing_stays_an_answer_that_cannot_be_sent_until_the_person_makes_it_a_new_post() {
    let (mut w, store) = window_with_kept("no-reference", c_with_reply());
    // the file lost the reference
    let mut file = read_saved(&store.join("p"));
    file.reply = None;
    std::fs::write(store.join("p").join(FILE), crate::vault_state::to_bytes(&file)).unwrap();
    w.app.social.start_keeping(store.join("p"));
    w.frames(3);
    w.click("kept-post:continue");
    w.frames(3);
    assert!(compose(&w).unloaded && compose(&w).problem(Network::Mastodon, &info()).is_some());
    ctrl_enter(&mut w);
    assert_eq!(compose(&w).stage, Stage::Edit, "no question, no send");
    assert!(w.script.sends.lock().unwrap().is_empty() && w.script.post_calls.lock().unwrap().is_empty());
    w.click("compose:answer-new");
    let c = compose(&w);
    assert_eq!((c.reply.is_none(), c.unloaded, c.visibility, c.problem(Network::Mastodon, &info())), (true, false, Visibility::Private, None), "who may see it did not change");
}

// spec: SOC-085
#[test]
fn soc_085_continue_on_a_file_of_a_newer_shale_sets_it_aside_and_keeps_the_post_in_a_fresh_file_so_a_confirmed_post_is_not_offered_again() {
    let _held = crate::ui_test_support::HeldClock::new();
    let store = test_dir::TestDir::new("draft-newer-continue");
    let dir = store.join("p");
    std::fs::create_dir_all(&dir).unwrap();
    let newer = r#"{"version": 99, "account": "mastodon:ada@demo.social", "server": "https://demo.social", "handle": "ada@demo.social", "network": "mastodon", "text": "from a newer Shale", "visibility": "public", "extra": true}"#;
    std::fs::write(dir.join(FILE), newer).unwrap();
    let mut w = W::new("newer-continue");
    w.app.social.start_keeping(dir.clone());
    w.frames(3);
    assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), newer, "untouched before the answer");
    w.click("kept-post:continue");
    assert_eq!(compose(&w).text, "from a newer Shale");
    let aside: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("draft.json.newer-")).collect();
    assert_eq!(aside.len(), 1, "set aside under its own name");
    assert_eq!(std::fs::read_to_string(&aside[0]).unwrap(), newer);
    // the send is marked in a fresh file, and goes when the server has answered
    let (tx, rx) = std::sync::mpsc::channel();
    *w.script.send_gate.lock().unwrap() = Some(rx);
    send_it(&mut w);
    wait_for(&mut w, |w| w.script.sends.lock().unwrap().len() == 1);
    assert!(read_saved(&dir).maybe_out, "marked: may be out already");
    tx.send(()).unwrap();
    wait_for(&mut w, |w| w.app.social.compose.is_none());
    assert!(!dir.join(FILE).exists() && next_start(&dir).0.is_none(), "the next start offers nothing");
    assert_eq!(std::fs::read_to_string(&aside[0]).unwrap(), newer, "the newer Shale's file is still there");
}

// spec: SOC-085
#[test]
fn soc_085_continue_does_nothing_while_a_box_is_open() {
    let (mut w, store) = window_with_kept("busy", boxed("kept words"));
    let entry = w.app.cfg.social_accounts[0].clone();
    w.app.social.compose = Some(boxed("a box that is open"));
    let ctx = w.ctx.clone();
    w.app.social.continue_kept(&ctx, &entry, 1);
    assert!(w.app.social.kept.is_some() && w.app.social.compose.as_ref().map(|c| c.text.as_str()) == Some("a box that is open"));
    assert_eq!(read_saved(&store.join("p")).text, "kept words");
}

// spec: SOC-085, CRASH-006
#[test]
fn soc_085_the_notice_of_a_kept_post_stands_with_the_other_notices_and_covers_none() {
    let (mut w, _store) = window_with_kept("stack", boxed("my unsent post"));
    let tmp = test_dir::TestDir::new("draft-ui-stack");
    w.app.recovery.notice = vec![tmp.join("recovered")];
    w.app.crash_notice = Some(tmp.join("crash-000000000001-1.txt"));
    w.frames(4);
    let area = |name: &str| w.ctx.memory(|m| m.area_rect(crate::notice_stack::area_id(name))).unwrap_or_else(|| panic!("the notice {name} is drawn"));
    let rects = [area("recovery"), area("crash"), area("kept-post")];
    for (i, a) in rects.iter().enumerate() {
        for b in &rects[i + 1..] {
            assert!(!a.intersects(*b), "the notices cover each other: {rects:?}");
        }
    }
    assert!(rects[0].max.y > rects[1].max.y && rects[1].max.y > rects[2].max.y, "each stands above the one before: {rects:?}");
    // and its buttons are where the notice is
    assert!(rects[2].contains_rect(w.rect("kept-post:continue")) || rects[2].intersects(w.rect("kept-post:continue")));
}

/// How many times the line "this post is not saved" is drawn in the box in the last frame.
fn not_saved_lines(w: &W) -> usize {
    w.app.social.rects.iter().filter(|r| r.0 == "compose:not-saved").count()
}

/// Nothing the line may say has gone to the messages or the toasts.
fn not_told_elsewhere(w: &W) -> bool {
    !w.app.social.messages.iter().any(|m| m.contains("not saved")) && !toast_has(w, "not saved")
}

/// A window whose kept file cannot be read: a folder is where `draft.json` should be (reading it fails on Linux, macOS and Windows alike, and nothing is set aside).
fn window_with_file_in_the_way(tag: &str) -> (W, test_dir::TestDir, PathBuf) {
    let store = test_dir::TestDir::new(&format!("draft-way-{tag}"));
    let dir = store.join("post-draft");
    std::fs::create_dir_all(dir.join(FILE).join("inside")).unwrap();
    let mut w = W::new(tag);
    w.app.social.start_keeping(dir.clone());
    (w, store, dir)
}

// spec: SOC-085, #1529
#[test]
fn soc_085_a_post_that_cannot_be_kept_says_so_in_the_box_once_in_both_steps_with_the_path_and_changes_nothing() {
    let (mut w, _store, dir) = window_with_file_in_the_way("shown");
    // to see it fail: in `Keeper::load` do not clear `writable` for a file that cannot be read (the `Err(e)` arm)
    assert!(w.app.social.keep.unsaved_line(&boxed("x")).is_some(), "the keeper may not write");
    w.click("new-post");
    assert_eq!(not_saved_lines(&w), 0, "nothing is written yet");
    type_text(&mut w, "my words");
    let expected = format!("This post is not saved while you write. Copy it before you close Shale. The file in the way: {}", dir.join(FILE).display());
    // to see it fail: in `Keeper::unsaved_line` return None
    assert_eq!(w.app.social.keep.unsaved_line(compose(&w)), Some(expected.clone()));
    assert!(expected.contains(&dir.join(FILE).display().to_string()), "the full path is in it");
    for _ in 0..3 {
        w.frames(1);
        // to see it fail: take out the call of `unsaved_note` in `edit` (or draw it twice)
        assert_eq!(not_saved_lines(&w), 1, "once in the window, frame after frame");
    }
    ctrl_enter(&mut w);
    w.frames(2);
    assert_eq!(compose(&w).stage, Stage::Confirm);
    // to see it fail: take out the call of `unsaved_note` in `confirm`
    assert_eq!(not_saved_lines(&w), 1, "also in the question");
    w.click("compose:confirm-cancel");
    w.frames(2);
    assert_eq!((compose(&w).stage, not_saved_lines(&w)), (Stage::Edit, 1));
    // to see it fail: push the line into `messages` in `unsaved_note` / `show`
    assert!(not_told_elsewhere(&w));
    // words only: the folder in the way is as it was, nothing was written, set aside or removed
    assert!(dir.join(FILE).is_dir() && dir.join(FILE).join("inside").is_dir());
    let names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names, vec![FILE.to_string()]);
    assert_eq!(compose(&w).text, "my words");
    assert!(w.script.sends.lock().unwrap().is_empty());
}

// spec: SOC-085, #1529
#[test]
fn soc_085_an_empty_box_says_nothing_of_it_and_the_line_goes_when_the_text_is_deleted() {
    let (mut w, _store, _dir) = window_with_file_in_the_way("empty");
    w.click("new-post");
    w.frames(3);
    // to see it fail: take out `worth(c)` in `Keeper::unsaved_line`
    assert_eq!(not_saved_lines(&w), 0, "an empty box has nothing to keep");
    type_text(&mut w, "words");
    assert_eq!(not_saved_lines(&w), 1);
    w.app.social.compose.as_mut().unwrap().text.clear();
    w.frames(3);
    assert_eq!(not_saved_lines(&w), 0, "the line goes with the text");
    assert!(not_told_elsewhere(&w));
}

// spec: SOC-085, #1529
#[test]
fn soc_085_a_keeper_that_may_write_and_one_that_keeps_nothing_say_nothing() {
    // a keeper with a folder that may be written
    let store = test_dir::TestDir::new("draft-way-normal");
    let mut w = W::new("way-normal");
    w.app.social.keep = Keeper::at(store.join("p"));
    w.click("new-post");
    type_text(&mut w, "words");
    w.frames(3);
    // to see it fail: make `unsaved_line` ignore `writable`
    assert_eq!(not_saved_lines(&w), 0);
    ctrl_enter(&mut w);
    w.frames(2);
    assert_eq!((compose(&w).stage, not_saved_lines(&w)), (Stage::Confirm, 0));
    // a run that keeps nothing
    let mut off = W::new("way-off");
    assert!(off.app.social.keep.dir().is_none());
    off.click("new-post");
    type_text(&mut off, "words");
    off.frames(3);
    // to see it fail: take out the `dir` check (the `?` on `self.dir`) in `unsaved_line`
    assert_eq!(not_saved_lines(&off), 0);
    assert_eq!(Keeper::off().unsaved_line(&boxed("words")), None);
}

// spec: SOC-085, #1529
#[test]
fn soc_085_the_line_goes_when_a_post_of_a_newer_shale_is_continued_and_the_file_may_be_written() {
    let _held = crate::ui_test_support::HeldClock::new();
    let store = test_dir::TestDir::new("draft-way-newer");
    let dir = store.join("p");
    std::fs::create_dir_all(&dir).unwrap();
    let newer = r#"{"version": 99, "account": "mastodon:ada@demo.social", "server": "https://demo.social", "handle": "ada@demo.social", "network": "mastodon", "text": "from a newer Shale", "visibility": "public"}"#;
    std::fs::write(dir.join(FILE), newer).unwrap();
    let mut w = W::new("way-newer");
    w.app.social.start_keeping(dir.clone());
    w.frames(3);
    assert!(w.app.social.keep.unsaved_line(&boxed("x")).is_some(), "while the file of the newer Shale waits it may not be written");
    w.click("kept-post:continue");
    w.frames(3);
    assert_eq!(compose(&w).text, "from a newer Shale");
    // to see it fail: take out `self.writable = true;` in `Keeper::release_newer`
    assert_eq!(not_saved_lines(&w), 0);
    assert_eq!(w.app.social.keep.unsaved_line(compose(&w)), None);
    ctrl_enter(&mut w);
    w.frames(2);
    assert_eq!((compose(&w).stage, not_saved_lines(&w)), (Stage::Confirm, 0), "nor in the question");
}
