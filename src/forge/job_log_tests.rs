//! FRG-234: the end of the log of a failed job in the window: asked only on a click, held in memory only, drawn as plain text and dropped as soon as nobody looks at it.

use super::fake::{self, FakeSource};
use super::job_log::{button, Look};
use super::testkit::H;
use super::*;
use eframe::egui::{self, RawInput};
use std::sync::{Arc, Mutex};

/// The failed run of the made-up forge: its job 9001 passed, its job 9002 failed.
const RUN: &str = "9000";
const FAILED: &str = "9002";
const SHOWN_LINE: &str = "step 100000: building crate 100000 of 100000";

fn key(id: &str) -> ItemKey {
    ItemKey { r: ForgeRef::new(fake::FORGEJO, fake::MAIN_REPO, ItemKind::Run), id: id.into() }
}

fn opened() -> H {
    let mut h = H::demo(ItemKind::Run);
    h.open_item(RUN);
    h
}

fn asked(h: &H) -> usize {
    h.commands().iter().filter(|c| matches!(c, ForgeCommand::JobLog { .. })).count()
}

fn frames(h: &mut H) {
    for _ in 0..3 {
        h.frame(vec![]);
    }
}

/// Presses the button of the failed job and waits for the log to be painted.
fn show_log(h: &mut H) {
    h.click(&format!("forge:log:{FAILED}"));
    frames(h);
    assert!(h.st.job_log.holds(&key(RUN)) && h.has(SHOWN_LINE), "the log is shown: {:?}", h.text);
}

fn gone(h: &H) -> bool {
    !h.st.job_log.holds(&key(RUN)) && !h.has(SHOWN_LINE)
}

/// The fake source, but a request for a log is only noted: the test answers it, or never does.
struct Held {
    inner: FakeSource,
    extra: Arc<Mutex<Vec<ForgeUpdate>>>,
}

impl ForgeSource for Held {
    fn command(&mut self, cmd: ForgeCommand) {
        if matches!(cmd, ForgeCommand::JobLog { .. }) {
            self.inner.log.lock().unwrap().push(cmd);
        } else {
            self.inner.command(cmd);
        }
    }

    fn poll(&mut self) -> Vec<ForgeUpdate> {
        let mut out = self.inner.poll();
        out.extend(std::mem::take(&mut *self.extra.lock().unwrap()));
        out
    }
}

fn held() -> H {
    let mut h = H::demo(ItemKind::Run);
    let inner = FakeSource::new(h.st.waker());
    h.log = inner.log.clone();
    h.st.set_source(Box::new(Held { inner, extra: h.extra.clone() }));
    h.open_item(RUN);
    h
}

fn answer(id: &str, lines: &[&str], cut: bool) -> ForgeUpdate {
    ForgeUpdate::JobLog { key: key(id), job: FAILED.into(), log: JobLog { lines: lines.iter().map(|l| l.to_string()).collect(), cut, bytes: 10 } }
}

fn give(h: &mut H, update: ForgeUpdate) {
    h.extra.lock().unwrap().push(update);
    frames(h);
}

#[test]
fn frg_234_nothing_is_asked_without_a_click_and_one_click_asks_once() {
    let mut h = opened();
    frames(&mut h);
    assert_eq!(asked(&h), 0, "opening a failed run asks for no log");
    show_log(&mut h);
    frames(&mut h);
    assert_eq!(asked(&h), 1, "one click, one request");
}

#[test]
fn frg_234_only_a_failed_job_of_a_run_with_a_number_has_the_button() {
    let h = opened();
    assert!(h.rect(&format!("forge:log:{FAILED}")).is_some());
    assert!(h.rect("forge:log:9001").is_none(), "a job that passed has none");

    let drawn = |kind: ItemKind, ci: Ci, job: &str| {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx);
        let mut st = state::ForgeState::new();
        let key = ItemKey { r: ForgeRef::new(fake::FORGEJO, fake::MAIN_REPO, kind), id: "1".into() };
        let check = Check { name: "test".into(), ci, url: String::new(), job: job.into() };
        ctx.run_ui(RawInput::default(), |ui| button(ui, &mut st, &key, &check)).textures_delta.clear();
        st.rects.iter().any(|r| r.0.starts_with("forge:log:"))
    };
    assert!(drawn(ItemKind::Run, Ci::Failed, FAILED));
    assert!(!drawn(ItemKind::Run, Ci::Failed, ""), "a forge that gives no number (Forgejo 15) has no button");
    assert!(!drawn(ItemKind::Run, Ci::Passed, FAILED));
    assert!(!drawn(ItemKind::Run, Ci::Running, FAILED));
    assert!(!drawn(ItemKind::Pull, Ci::Failed, FAILED), "the checks of a pull request are no jobs of a run");
}

#[test]
fn frg_234_a_hidden_log_is_gone_and_asked_again_only_on_the_next_click() {
    let mut h = opened();
    show_log(&mut h);
    h.click("forge:log-hide");
    frames(&mut h);
    assert!(gone(&h), "{:?}", h.text);
    assert_eq!(asked(&h), 1);
    show_log(&mut h);
    assert_eq!(asked(&h), 2);
    // the button of the job hides it too
    h.click(&format!("forge:log:{FAILED}"));
    frames(&mut h);
    assert!(gone(&h));
    assert_eq!(asked(&h), 2);
}

#[test]
fn frg_234_a_refresh_another_item_a_tab_that_is_not_drawn_and_a_new_source_drop_the_log() {
    let mut h = opened();
    show_log(&mut h);
    h.st.refresh_item(&key(RUN));
    frames(&mut h);
    assert!(gone(&h), "the person's refresh drops it");
    assert_eq!(asked(&h), 1, "and does not ask again");

    show_log(&mut h);
    let r = h.r.clone().unwrap();
    h.st.ui_of(&r).sel = Some("9001".into());
    frames(&mut h);
    h.st.ui_of(&r).sel = Some(RUN.into());
    frames(&mut h);
    assert!(gone(&h), "another item drops it, and coming back does not bring it back");
    assert_eq!(asked(&h), 2);

    show_log(&mut h);
    // (a tab that shows no list draws no detail)
    let tab = h.r.take();
    h.frame(vec![]);
    h.frame(vec![]);
    h.r = tab;
    assert!(!h.st.job_log.holds(&key(RUN)), "a detail that is not drawn drops it");
    frames(&mut h);
    assert!(gone(&h));
    assert_eq!(asked(&h), 3);

    show_log(&mut h);
    let inner = FakeSource::new(h.st.waker());
    h.st.set_source(Box::new(inner));
    assert!(!h.st.job_log.holds(&key(RUN)), "a new source drops it");
}

#[test]
fn frg_234_removing_the_account_drops_the_log() {
    let mut h = opened();
    show_log(&mut h);
    let others: Vec<_> = fake::accounts().into_iter().filter(|a| a.id != fake::FORGEJO).collect();
    h.st.sync_accounts(&others);
    assert!(!h.st.job_log.holds(&key(RUN)));
}

#[test]
fn frg_234_a_late_answer_is_dropped() {
    let mut h = held();
    h.click(&format!("forge:log:{FAILED}"));
    assert_eq!(h.st.job_log.look(&key(RUN), FAILED), Look::Loading);
    // (the button is off while the request is on its way)
    h.click(&format!("forge:log:{FAILED}"));
    assert_eq!(asked(&h), 1);

    h.click("forge:log-hide");
    frames(&mut h);
    give(&mut h, answer(RUN, &["late line"], false));
    assert!(!h.st.job_log.holds(&key(RUN)) && !h.has("late line"), "hidden meanwhile");

    h.click(&format!("forge:log:{FAILED}"));
    give(&mut h, answer("9001", &["line of another run"], false));
    assert_eq!(h.st.job_log.look(&key(RUN), FAILED), Look::Loading);
    assert!(!h.has("line of another run"), "an answer for another item");
    give(&mut h, answer(RUN, &["the answer"], false));
    assert!(h.has("the answer"));
    give(&mut h, answer(RUN, &["a second answer"], false));
    give(&mut h, ForgeUpdate::Failed { what: Failed::JobLog { key: key(RUN), job: FAILED.into() }, why: "too late".into() });
    assert!(h.has("the answer") && !h.has("a second answer") && !h.has_part("too late"), "one request, one answer");
}

#[test]
fn frg_234_a_notice_that_the_run_changed_keeps_the_log_and_asks_for_none() {
    let mut h = opened();
    show_log(&mut h);
    let items = |h: &H| h.commands().iter().filter(|c| matches!(c, ForgeCommand::Item(k) if *k == key(RUN))).count();
    let before = items(&h);
    let changed = key(RUN).r.item_key(RUN);
    give(&mut h, ForgeUpdate::Changed { account: fake::FORGEJO.into(), keys: vec![changed] });
    assert!(items(&h) > before, "the item was asked for again");
    assert!(h.st.job_log.holds(&key(RUN)) && h.has(SHOWN_LINE), "{:?}", h.text);
    assert_eq!(asked(&h), 1);
}

#[test]
fn frg_234_the_lines_are_plain_text_and_a_cut_or_empty_log_says_so() {
    let mut h = held();
    h.click(&format!("forge:log:{FAILED}"));
    let hostile = "[[Private note]] **bold** <b>tag</b> ![i](https://example.test/x.png) https://example.test/a";
    give(&mut h, answer(RUN, &[hostile], true));
    assert!(h.has(hostile), "painted as it is, not as Markdown: {:?}", h.text);
    assert!(h.has(&crate::i18n::tr("forge-log-cut")) && h.has(&crate::i18n::tr("forge-log-memory")));

    h.click("forge:log-hide");
    frames(&mut h);
    h.click(&format!("forge:log:{FAILED}"));
    give(&mut h, answer(RUN, &[], false));
    assert!(h.has(&crate::i18n::tr("forge-log-empty")) && !h.has(&crate::i18n::tr("forge-log-cut")), "{:?}", h.text);
}

#[test]
fn frg_234_a_failed_request_is_retried_only_by_the_person() {
    let mut h = held();
    h.click(&format!("forge:log:{FAILED}"));
    give(&mut h, ForgeUpdate::Failed { what: Failed::JobLog { key: key(RUN), job: FAILED.into() }, why: "the server is down".into() });
    assert!(h.has_part("the server is down"), "{:?}", h.text);
    frames(&mut h);
    assert_eq!(asked(&h), 1, "nothing retries by itself");
    h.click("forge:log-retry");
    assert_eq!(asked(&h), 2);
    assert_eq!(h.st.job_log.look(&key(RUN), FAILED), Look::Loading);
}

#[test]
fn frg_234_no_line_of_a_log_is_in_a_debug_output() {
    let mut h = held();
    h.click(&format!("forge:log:{FAILED}"));
    let update = answer(RUN, &["TOKEN=hunter2"], false);
    assert!(!format!("{update:?}").contains("hunter2"), "{update:?}");
    give(&mut h, update);
    assert!(h.has("TOKEN=hunter2"));
    let state = format!("{:?}", h.st.job_log);
    assert!(!state.contains("hunter2"), "{state}");
}
