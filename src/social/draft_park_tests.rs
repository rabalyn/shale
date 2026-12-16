//! A box that lost its account or its tab is parked as a kept post (SOC-085, #1511, #1525). The window runs headless; the clock is held, and time is moved with
//! `scheduler::advance`, so no test waits and none depends on the speed of the machine. Every test says which line to take out to make it fail.

use super::actions::{ActionError, DraftPicture, Visibility};
use super::compose::{Compose, Role, Stage};
use super::draft_keep::{Keeper, Kept, Saved, SavedRef, Status, Why};
use super::draft_keep_ui::head;
use super::poll::ComposePoll;
use super::tests::post;
use super::ui_tests::{list, wait_for, W};
use super::write_tests::{compose, ctrl_enter, send_it, toast_has, type_text};
use super::{demo, Account, Network, SocialAccountEntry};
use crate::ui_test_support::HeldClock;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const FILE: &str = "draft.json";

/// A window that keeps the post in a folder of its own.
fn window(tag: &str) -> (W, test_dir::TestDir) {
    let store = test_dir::TestDir::new(&format!("park-{tag}"));
    let mut w = W::new(tag);
    w.app.social.keep = Keeper::at(store.join("p"));
    (w, store)
}

/// A file that starts like a PNG picture.
fn png(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    bytes.extend_from_slice(&[0; 32]);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn read_saved(dir: &Path) -> Saved {
    serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).unwrap()).unwrap()
}

fn kept(w: &W) -> &Kept {
    w.app.social.kept.as_ref().expect("a kept post waits")
}

/// The box that waits in memory beside the file.
fn live(w: &W) -> &Compose {
    &kept(w).parked.as_ref().expect("the kept post is a parked box").live
}

/// What the box holds that Continue must bring back, as one line.
fn look(c: &Compose) -> String {
    format!("{:?}", (&c.text, c.cw_on, &c.cw, c.visibility, &c.pictures, &c.pasted, &c.poll, c.reply.as_ref().map(|r| (&r.id, &r.cid)), c.maybe_out, &c.attempt, &c.language, c.unloaded))
}

fn active_tab(w: &W) -> u64 {
    w.app.tabbar.tabs[w.app.tabbar.active].id
}

/// How the box loses its place.
#[derive(Clone, Copy, Debug)]
enum Lose {
    /// the account drops out of the settings
    Account,
    /// the box's tab is closed (another Feeds tab stays)
    Tab,
}

fn lose(w: &mut W, how: Lose) {
    match how {
        Lose::Account => w.app.cfg.social_accounts.clear(),
        Lose::Tab => {
            w.app.open_feed(list(), true);
            w.app.close_tab(0);
        }
    }
    w.frames(3);
}

fn bluesky() -> SocialAccountEntry {
    SocialAccountEntry { account: Account::new(Network::Bluesky, "https://bsky.social", "ada.bsky.social", "Ada"), secret: Default::default() }
}

// spec: SOC-085, #1511
#[test]
fn soc_085_an_account_that_drops_out_while_a_post_is_written_parks_the_post_at_once_with_the_whole_text_and_a_new_post_waits_for_discard() {
    let _held = HeldClock::new();
    let (mut w, store) = window("gone");
    let account = demo::account();
    w.click("new-post");
    type_text(&mut w, "words that must not be lost");
    // to see it fail: take out the call of `park_lost` in `social_tick` (app/social.rs): the box stays in `compose`, drawn nowhere, and the notice never comes
    w.app.cfg.social_accounts.clear();
    w.frames(3);
    assert!(w.app.social.compose.is_none(), "a box and a kept post are never both there");
    assert_eq!((kept(&w).saved.text.as_str(), kept(&w).saved.account.as_str()), ("words that must not be lost", account.account.id.as_str()));
    assert_eq!(kept(&w).parked.as_ref().map(|p| p.why), Some(Why::Account));
    assert!(w.app.social.rects.iter().any(|r| r.0 == "kept-post:copy") && !w.app.social.rects.iter().any(|r| r.0 == "kept-post:continue"), "the text can be copied, nothing else while the account is gone");
    let said = head(kept(&w), &kept(&w).status(&w.app.cfg.social_accounts));
    // to see it fail: put the words of a kept post of an earlier run ("when Shale closed") into `head` for a parked post
    assert!(said.contains("not in Shale's settings any more") && !said.contains("Shale closed"), "{said}");
    w.click("kept-post:copy");
    wait_for(&mut w, |w| toast_has(w, "The text of the post is copied"));
    // the account is back: a new post still waits for the kept one, and says so
    w.app.cfg.social_accounts = vec![account.clone()];
    w.frames(3);
    w.click("new-post");
    // to see it fail: take out the `kept` check of `open_compose`
    assert!(w.app.social.compose.is_none() && toast_has(&w, "Continue writing or discard the kept post first") && !toast_has(&w, "Finish or cancel"));
    w.click("kept-post:discard");
    assert!(w.app.social.kept.is_none() && !store.join("p").join(FILE).exists());
    w.click("new-post");
    assert!(w.app.social.compose.is_some(), "a new post can be written now");
}

// spec: SOC-085, #1511
#[test]
fn soc_085_the_parked_box_comes_back_exactly_when_its_account_is_back_also_in_a_run_that_keeps_nothing_and_nothing_was_sent() {
    let files = test_dir::TestDir::new("park-back-files");
    for with_poll in [false, true] {
        let mut w = W::new(&format!("park-back-{with_poll}"));
        assert!(w.app.social.keep.dir().is_none(), "a run that keeps nothing on disk");
        w.click("new-post");
        type_text(&mut w, "the words of the post");
        let pic = png(&files, &format!("pasted-{with_poll}.png"));
        {
            let c = w.app.social.compose.as_mut().unwrap();
            c.cw_on = true;
            c.cw = "a warning".into();
            c.visibility = Visibility::Unlisted;
            c.reply = Some(Box::new(post("r1", "dora", 1000, None)));
            c.maybe_out = true;
            c.attempt = Some(("a-key".into(), "what was sent".into()));
            if with_poll {
                c.poll = Some(ComposePoll { options: vec!["yes".into(), "no".into()], expires_in: 3600, multiple: false, hide_totals: true });
            } else {
                c.pictures.push(DraftPicture { path: pic.clone(), alt: "a sunny beach".into() });
                c.pasted.push(pic.clone());
            }
        }
        w.frames(2);
        let was = look(compose(&w));
        w.app.cfg.social_accounts.clear();
        w.frames(3);
        assert!(w.app.social.compose.is_none());
        assert_eq!(look(live(&w)), was, "the box waits as it was");
        w.app.cfg.social_accounts = vec![demo::account()];
        w.frames(3);
        // to see it fail: in `continue_kept` build the box with `restore` from the file's fields instead of taking the live box (the pasted file, the key of the draft and "may be out" are lost)
        w.click("kept-post:continue");
        assert_eq!(look(compose(&w)), was, "with_poll {with_poll}: the same box");
        let c = compose(&w);
        assert_eq!((c.tab, c.stage), (active_tab(&w), Stage::Edit));
        assert!(w.app.social.kept.is_none() && w.script.sends.lock().unwrap().is_empty(), "nothing was sent");
        assert!(pic.exists(), "the pasted file is still used by the box");
    }
}

// spec: SOC-085, #1511
#[test]
fn soc_085_a_box_that_is_being_sent_is_not_parked_until_the_answer_is_in_then_a_posted_one_is_gone_and_a_failed_one_is_parked() {
    let _held = HeldClock::new();
    for ok in [true, false] {
        let (mut w, store) = window(&format!("sending-{ok}"));
        let (dir, file) = (store.join("p"), store.join("p").join(FILE));
        let (tx, rx) = std::sync::mpsc::channel();
        *w.script.send_gate.lock().unwrap() = Some(rx);
        if !ok {
            w.script.send_answers.lock().unwrap().push(Err(ActionError::Failed("the server is down".into())));
        }
        w.click("new-post");
        type_text(&mut w, "on its way");
        send_it(&mut w);
        wait_for(&mut w, |w| w.script.sends.lock().unwrap().len() == 1);
        w.app.cfg.social_accounts.clear();
        w.frames(4);
        // to see it fail: take out the `Stage::Sending` check of `park_lost`
        assert!(w.app.social.kept.is_none() && w.app.social.compose.as_ref().is_some_and(|c| c.stage == Stage::Sending), "ok {ok}: not parked while the job runs");
        assert!(read_saved(&dir).maybe_out, "the file says: it may be out already");
        tx.send(()).unwrap();
        if ok {
            wait_for(&mut w, |w| w.app.social.compose.is_none());
            w.frames(3);
            assert!(w.app.social.kept.is_none() && !file.exists(), "posted: nothing is kept");
        } else {
            wait_for(&mut w, |w| w.app.social.kept.is_some());
            assert!(w.app.social.compose.is_none());
            let c = live(&w);
            assert_eq!((c.stage, c.error.is_some(), c.text.as_str()), (Stage::Edit, true, "on its way"));
            assert!(!kept(&w).saved.maybe_out && !read_saved(&dir).maybe_out, "the server said it failed");
            assert_eq!(read_saved(&dir).text, "on its way");
        }
    }
}

// spec: SOC-085, #1511
#[test]
fn soc_085_the_file_keeps_network_server_and_handle_after_the_account_is_gone_and_a_new_run_with_the_account_back_offers_continue() {
    let _held = HeldClock::new();
    let (mut w, store) = window("identity");
    let dir = store.join("p");
    let who = demo::account().account;
    w.click("new-post");
    type_text(&mut w, "kept for its account");
    w.app.cfg.social_accounts.clear();
    w.frames(3);
    // to see it fail: in `Saved::of` take the identity from the settings only (`unwrap_or_default()` in place of the box's own identity)
    let saved = read_saved(&dir);
    assert_eq!((saved.network.as_str(), saved.server.as_str(), saved.handle.as_str()), ("mastodon", who.server.as_str(), who.handle.as_str()));
    // later passes and the end of the program do not lose it
    crate::scheduler::advance(Duration::from_secs(60));
    w.frames(3);
    assert_eq!(w.app.social.keep_flush(&[]), Ok(()));
    let saved = read_saved(&dir);
    assert_eq!((saved.network.as_str(), saved.server.as_str(), saved.handle.as_str()), ("mastodon", who.server.as_str(), who.handle.as_str()));
    // the next run, the account is back: Continue is offered and brings the text
    let mut next = W::new("park-identity-next");
    next.app.social.start_keeping(dir.clone());
    next.frames(3);
    next.click("kept-post:continue");
    assert_eq!(compose(&next).text, "kept for its account");
}

// spec: SOC-085, #1511
#[test]
fn soc_085_typing_just_before_the_account_goes_is_written_at_once_and_a_failing_write_is_retried_and_written_at_the_end() {
    let _held = HeldClock::new();
    let store = test_dir::TestDir::new("park-retry");
    let mut w = W::new("park-retry");
    // a file where the folder is to be: nothing can be written there
    std::fs::write(store.join("blocked"), b"in the way").unwrap();
    w.app.social.keep = Keeper::at(store.join("blocked").join("post-draft"));
    w.click("new-post");
    type_text(&mut w, "keep me");
    // the rest of 1.5 s has not passed: nothing was written yet
    assert_eq!(w.app.social.keep.tries, 0);
    w.app.cfg.social_accounts.clear();
    w.frames(3);
    // to see it fail: take out the call of `self.keep.park(...)` in `park_lost`
    assert_eq!((w.app.social.keep.tries, w.app.social.keep.writes), (1, 0), "written at once, and it failed");
    assert!(toast_has(&w, "could not be kept on this computer"), "told");
    // retried when it is due (a parked post is not left alone like one of an earlier run)
    crate::scheduler::advance(Duration::from_secs(60));
    w.frames(3);
    // to see it fail: in `keep_tick` leave the parked box alone (`Some(_) => None` for every kept post)
    assert!(w.app.social.keep.tries >= 2, "tries: {}", w.app.social.keep.tries);
    assert!(w.app.social.keep_due().is_some(), "the window wakes for the next try");
    // at the end it is tried once more, and when that fails the text is there to rescue
    // to see it fail: take out the `parked` arm of `keep_flush`
    assert!(w.app.social.keep_flush(&[]).is_err());
    assert!(w.app.social.unsent_text().contains("keep me"));
    // the place is free again: the end writes what was not written
    std::fs::remove_file(store.join("blocked")).unwrap();
    assert_eq!(w.app.social.keep_flush(&[]), Ok(()));
    assert_eq!(w.app.social.keep.writes, 1);
    assert_eq!(read_saved(&store.join("blocked").join("post-draft")).text, "keep me");
}

// spec: SOC-085, #1511
#[test]
fn soc_085_typing_just_before_the_account_goes_is_on_disk_after_the_next_pass() {
    let _held = HeldClock::new();
    let (mut w, store) = window("typing");
    let file = store.join("p").join(FILE);
    w.click("new-post");
    type_text(&mut w, "typed a moment ago");
    assert!(!file.exists(), "not before the rest of 1.5 s");
    w.app.cfg.social_accounts.clear();
    w.frames(3);
    // to see it fail: take out the call of `self.keep.park(...)` in `park_lost`
    assert_eq!(read_saved(&store.join("p")).text, "typed a moment ago");
}

// spec: SOC-085, #1511, #1525
#[test]
fn soc_085_a_closed_tab_parks_the_box_and_continue_puts_it_into_another_tab_and_a_tab_that_only_switched_feed_keeps_its_box() {
    let _held = HeldClock::new();
    let (mut w, store) = window("tab");
    w.click("new-post");
    type_text(&mut w, "written in the first tab");
    let first = compose(&w).tab;
    // a tab that only shows another feed now still is its tab: the box stays
    w.app.open_feed(list(), false);
    w.frames(3);
    // to see it fail: in `social_tick` list only the tabs that show the box's own feed
    assert!(w.app.social.kept.is_none() && w.app.social.compose.as_ref().is_some_and(|c| c.tab == first), "switching the feed keeps the box");
    // a second tab, then the first is closed
    w.app.open_feed(super::ui_tests::home(), true);
    w.app.close_tab(0);
    w.frames(3);
    // to see it fail: take out the `tab_gone` part of the test in `park_lost` (#1525)
    assert!(w.app.social.compose.is_none(), "the box is not left in memory, drawn nowhere");
    assert_eq!(kept(&w).parked.as_ref().map(|p| p.why), Some(Why::Tab));
    let said = head(kept(&w), &Status::Ready);
    assert!(said.contains("tab") && said.contains("closed") && !said.contains("Shale closed"), "{said}");
    assert_eq!(read_saved(&store.join("p")).text, "written in the first tab");
    w.click("new-post");
    assert!(w.app.social.compose.is_none() && toast_has(&w, "Continue writing or discard the kept post first"));
    w.click("kept-post:continue");
    let c = compose(&w);
    assert_eq!((c.text.as_str(), c.stage, c.tab), ("written in the first tab", Stage::Edit, active_tab(&w)));
    assert_ne!(c.tab, first, "another tab");
    assert!(w.script.sends.lock().unwrap().is_empty());
}

// spec: SOC-085, #1511, #1525
#[test]
fn soc_085_an_empty_box_is_dropped_when_its_account_or_tab_is_gone_so_it_blocks_nothing() {
    for how in [Lose::Account, Lose::Tab] {
        let _held = HeldClock::new();
        let (mut w, store) = window(&format!("empty-{how:?}"));
        w.click("new-post");
        assert!(w.app.social.compose.as_ref().is_some_and(|c| c.text.is_empty()));
        lose(&mut w, how);
        // to see it fail: take out the `worth` check of `park_lost` (an empty box would be parked, with a notice for nothing)
        assert!(w.app.social.compose.is_none() && w.app.social.kept.is_none(), "{how:?}: nothing is kept");
        assert!(!store.join("p").join(FILE).exists());
        w.app.cfg.social_accounts = vec![demo::account()];
        w.frames(3);
        w.click("new-post");
        assert!(w.app.social.compose.is_some(), "{how:?}: a new post is possible at once");
    }
}

// spec: SOC-085, #1511
#[test]
fn soc_085_a_box_in_the_question_comes_back_in_the_first_step_and_is_never_sent_by_itself() {
    let _held = HeldClock::new();
    let (mut w, _store) = window("confirm");
    w.click("new-post");
    type_text(&mut w, "about to be asked");
    ctrl_enter(&mut w);
    assert_eq!(compose(&w).stage, Stage::Confirm);
    lose(&mut w, Lose::Account);
    // to see it fail: take out `c.stage = Stage::Edit` in `park_lost`
    assert_eq!(live(&w).stage, Stage::Edit, "the question is not shown to the person again by itself");
    w.app.cfg.social_accounts = vec![demo::account()];
    w.frames(3);
    w.click("kept-post:continue");
    assert_eq!(compose(&w).stage, Stage::Edit);
    assert!(w.script.sends.lock().unwrap().is_empty(), "nothing was sent");
}

// spec: SOC-085, #1511
#[test]
fn soc_085_another_account_never_gets_the_parked_post_and_an_account_that_is_another_server_now_parks_the_box() {
    let _held = HeldClock::new();
    let (mut w, store) = window("other");
    let (id, server) = (demo::account().account.id, demo::account().account.server);
    w.click("new-post");
    type_text(&mut w, "for ada only");
    // the same id on another server is not the account the post was written for: the box is parked at once
    w.app.cfg.social_accounts[0].account.server = "https://other.social".into();
    w.frames(3);
    // to see it fail: take out the `other_server` test in `park_lost`
    assert!(w.app.social.compose.is_none(), "parked");
    assert_eq!((kept(&w).saved.account.as_str(), kept(&w).saved.server.as_str()), (id.as_str(), server.as_str()), "the file names the account the post was written for");
    assert!(matches!(kept(&w).status(&w.app.cfg.social_accounts), Status::TextOnly(_)));
    assert_eq!(read_saved(&store.join("p")).server, server);
    assert!(!w.app.social.rects.iter().any(|r| r.0 == "kept-post:continue"));
    // another account in the settings: Continue does nothing for it, however it is asked
    let other = bluesky();
    w.app.cfg.social_accounts = vec![other.clone()];
    w.frames(3);
    let ctx = w.ctx.clone();
    let tab = active_tab(&w);
    // to see it fail: take out the `same_account` check of `continue_kept`
    w.app.social.continue_kept(&ctx, &other, tab);
    assert!(w.app.social.compose.is_none() && w.app.social.kept.is_some() && w.script.sends.lock().unwrap().is_empty());
    assert!(!w.app.social.rects.iter().any(|r| r.0 == "kept-post:continue"));
}

// spec: SOC-085, #1511
#[test]
fn soc_085_discard_of_a_parked_box_removes_its_pasted_files_and_the_kept_copy_and_continue_keeps_the_copy_it_still_uses() {
    let _held = HeldClock::new();
    let files = test_dir::TestDir::new("park-pasted-files");
    for discard in [true, false] {
        let (mut w, store) = window(&format!("pasted-{discard}"));
        let dir = store.join("p");
        let pic = png(&files, &format!("pasted-{discard}.png"));
        w.click("new-post");
        type_text(&mut w, "with a picture");
        {
            let c = w.app.social.compose.as_mut().unwrap();
            c.pictures.push(DraftPicture { path: pic.clone(), alt: String::new() });
            c.pasted.push(pic.clone());
        }
        w.frames(2);
        lose(&mut w, Lose::Account);
        assert_eq!(std::fs::read_dir(dir.join("media")).unwrap().count(), 1, "the copy is written with the file");
        if discard {
            w.click("kept-post:discard");
            // to see it fail: take out `live.forget_pasted()` in `discard_kept`
            assert!(!pic.exists(), "the temporary file of the pasted picture is gone");
            assert!(!dir.join(FILE).exists() && !dir.join("media").exists() && w.app.social.kept.is_none());
        } else {
            w.app.cfg.social_accounts = vec![demo::account()];
            w.frames(3);
            w.click("kept-post:continue");
            crate::scheduler::advance(Duration::from_secs(5));
            w.frames(3);
            // to see it fail: in `continue_kept` build the box of a parked post with `restore` (from the file) instead of taking the live one: the picture is then the copy in `media/`, not the file the box uses
            assert_eq!(compose(&w).pictures.iter().map(|p| p.path.clone()).collect::<Vec<_>>(), vec![pic.clone()]);
            assert!(pic.exists() && std::fs::read_dir(dir.join("media")).unwrap().count() == 1, "the box still uses its file and its copy");
        }
    }
}

// spec: SOC-085, #1511
#[test]
fn soc_085_a_box_whose_answered_post_was_still_loading_is_loaded_again_after_continue_and_an_answer_that_came_while_parked_is_dropped() {
    let _held = HeldClock::new();
    let mut w = W::new("park-answer");
    w.click("new-post");
    let id = demo::account().account.id;
    {
        let c = w.app.social.compose.as_mut().unwrap();
        c.text = "@dora@m.test my answer".into();
        c.reply = Some(Box::new(SavedRef { id: "p9".into(), ..Default::default() }.stub(Network::Mastodon)));
        c.unloaded = true;
        c.answer_loading = true;
    }
    lose(&mut w, Lose::Account);
    // to see it fail: take out `c.answer_loading = false` in `park_lost`
    assert!(live(&w).unloaded && !live(&w).answer_loading, "a load that is not finished is not waited for");
    // the answer of the load that was running arrives now: it fills nothing
    w.app.social.answered(&id, Role::Reply, "p9", Ok(Box::new(post("p9", "dora", 1000, None))));
    assert!(live(&w).unloaded);
    w.app.cfg.social_accounts = vec![demo::account()];
    w.frames(3);
    w.script.posts.lock().unwrap().push(post("p9", "dora", 1000, None));
    w.click("kept-post:continue");
    wait_for(&mut w, |w| w.app.social.compose.as_ref().is_some_and(|c| !c.unloaded));
    assert_eq!(*w.script.post_calls.lock().unwrap(), ["p9".to_string()]);
    assert_eq!(compose(&w).text, "@dora@m.test my answer");
}

// spec: SOC-085, #1511
#[test]
fn soc_085_a_file_of_a_newer_shale_is_never_written_over_by_a_parked_box_and_a_post_of_an_earlier_run_is_not_touched_while_it_waits() {
    let _held = HeldClock::new();
    let store = test_dir::TestDir::new("park-newer");
    let dir = store.join("p");
    std::fs::create_dir_all(&dir).unwrap();
    let newer = r#"{"version": 99, "account": "mastodon:ada@demo.social", "server": "https://demo.social", "handle": "ada@demo.social", "network": "mastodon", "text": "from a newer Shale", "extra": true}"#;
    std::fs::write(dir.join(FILE), newer).unwrap();
    let mut k = Keeper::at(dir.clone());
    assert!(k.load().0.is_some());
    let mut c = Compose::new(7, &demo::account().account.id, "home");
    c.text = "a parked box".into();
    let saved = Saved::of(&c, &[demo::account()]);
    let t0 = Instant::now();
    // to see it fail: take out the `!self.writable` check of `park`, `retry` or `flush_parked` (draft_keep.rs)
    assert_eq!(k.park(saved, t0), None);
    assert_eq!(k.retry(t0 + Duration::from_secs(60)), None);
    assert!(k.flush_parked(&c).is_err(), "the end says that the text is in no file");
    assert_eq!((k.tries, k.writes, k.due()), (0, 0, None));
    assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), newer, "never overwritten");
    // a post of an earlier run waits in a window: its file is not touched, nothing is due, the end leaves it
    let dir2 = store.join("q");
    let mut earlier = Compose::new(7, &demo::account().account.id, "home");
    earlier.text = "from an earlier run".into();
    assert_eq!(Keeper::at(dir2.clone()).save_now(&earlier, &[demo::account()], Instant::now()), None);
    let mut w = W::new("park-earlier");
    w.app.social.start_keeping(dir2.clone());
    w.frames(3);
    crate::scheduler::advance(Duration::from_secs(60));
    w.frames(3);
    assert!(kept(&w).parked.is_none(), "it came from the file");
    // to see it fail: let `keep_tick` or `keep_flush` treat every kept post like a parked one
    assert_eq!((w.app.social.keep.tries, w.app.social.keep.writes, w.app.social.keep_due()), (0, 0, None));
    assert_eq!(w.app.social.keep_flush(&[]), Ok(()));
    assert_eq!(w.app.social.keep.tries, 0);
}

// spec: SOC-085, #1511
#[test]
fn soc_085_the_end_says_so_when_a_box_or_a_parked_box_cannot_be_kept_because_the_file_may_not_be_written_and_the_file_is_left_alone() {
    let store = test_dir::TestDir::new("park-unwritable");
    let dir = store.join("p");
    std::fs::create_dir_all(&dir).unwrap();
    let newer = r#"{"version": 99, "account": "mastodon:ada@demo.social", "server": "https://demo.social", "handle": "ada@demo.social", "network": "mastodon", "text": "from a newer Shale", "extra": true}"#;
    std::fs::write(dir.join(FILE), newer).unwrap();
    let mut k = Keeper::at(dir.clone());
    assert!(k.load().0.is_some(), "a file of a newer Shale: not writable");
    let mut c = Compose::new(7, &demo::account().account.id, "home");
    c.text = "text that is in no file".into();
    let empty = Compose::new(7, &demo::account().account.id, "home");
    let acc = [demo::account()];
    let t0 = Instant::now();
    // to see it fail: take out the `!self.writable` check that returns the error in `flush` or in `flush_parked` (draft_keep.rs)
    assert!(k.flush(Some(&c), &acc, t0).is_err(), "the live box");
    assert!(k.flush_parked(&c).is_err(), "the parked box");
    // nothing to lose, or nothing that is kept: Ok
    assert_eq!((k.flush(Some(&empty), &acc, t0), k.flush(None, &acc, t0), k.flush_parked(&empty)), (Ok(()), Ok(()), Ok(())));
    // a run that keeps nothing says Ok
    let mut off = Keeper::off();
    assert_eq!((off.flush(Some(&c), &acc, t0), off.flush_parked(&c)), (Ok(()), Ok(())));
    assert_eq!((k.tries, k.writes), (0, 0));
    assert_eq!(std::fs::read_to_string(dir.join(FILE)).unwrap(), newer, "the file is as it was");
}
