//! The writes of the forge views (FRG-016, FRG-181 to FRG-187): the comment box, the preview and its one Send, the confirm lines, the reactions, what becomes of a write
//! (done, refused, not known), the drafts, and what happens when the file cannot be written. The window is drawn headless over the fake source; the file is a folder of
//! the test; nothing here counts time (the clock of the debounce is held and moved by the test).

use super::composer::{Composer, Env, Intent, Phase, DEBOUNCE};
use super::drafts::{key_of, Draft, Store};
use super::fake::*;
use super::state::ForgeState;
use super::testkit::H;
use super::*;
use eframe::egui::{Event, Key, Modifiers};
use shale_fsio::fault::{self, Fault, Step};
use std::path::PathBuf;

fn comment_act(number: u64, body: &str) -> Act {
    Act::Comment { repo: MAIN_REPO.into(), kind: ItemKind::Issue, number, body: body.into() }
}

fn key1() -> String {
    key_of(FORGEJO, &comment_act(1, ""))
}

fn file_of(dir: &test_dir::TestDir) -> PathBuf {
    dir.join("forge-drafts").join("drafts.json")
}

/// The tab with issue 1 of the Forgejo account open, its comment box drawn, and a file of drafts of its own.
fn open() -> (H, test_dir::TestDir) {
    let (mut h, dir) = H::with_drafts(ItemKind::Issue);
    h.open_item("1");
    assert!(h.rect("forge:comment:body").is_some(), "the comment box is there: {:?}", h.text);
    (h, dir)
}

fn body_of(h: &H) -> String {
    h.st.composer.get(&key1()).map(|e| e.fields.body.clone()).unwrap_or_default()
}

fn on_disk(dir: &test_dir::TestDir) -> Vec<Draft> {
    Store::at(file_of(dir)).of_account(FORGEJO).unwrap()
}

/// Types `text`, opens the preview.
fn preview(h: &mut H, text: &str) {
    h.type_into("forge:comment:body", text);
    h.click("forge:comment:preview");
    assert!(h.rect("forge:comment:send").is_some(), "the preview is open: {:?}", h.text);
}

fn env() -> Env {
    Env { now: 1_000, write: true, account_name: "Home".into(), host: "git.example.test".into(), labels: vec![], item_labels: vec![] }
}

fn composer_at(path: PathBuf) -> Composer {
    Composer::new(Store::at(path))
}

/// A box for a comment on item `n` of `o/r` with `body` typed and its preview open; its key.
fn ready(c: &mut Composer, n: u64, body: &str) -> String {
    let key = c.open("acc", Act::Comment { repo: "o/r".into(), kind: ItemKind::Issue, number: n, body: String::new() }).unwrap();
    let e = c.entry_mut(&key).unwrap();
    e.fields.body = body.into();
    e.edited();
    c.apply(&key, Intent::Preview, &env());
    key
}

fn sent(cmd: Option<ForgeCommand>) -> (u64, Act) {
    match cmd {
        Some(ForgeCommand::Act { send, act, .. }) => (send, act),
        other => panic!("a write was expected: {other:?}"),
    }
}

// spec: FRG-181
#[test]
fn frg_181_nothing_is_sent_before_the_send_of_the_preview_and_what_is_sent_is_the_previewed_text_byte_for_byte() {
    let (mut h, _dir) = open();
    let text = "**Hello**  [[not a vault link]] <b>raw</b> and `code`   ";
    h.type_into("forge:comment:body", text);
    assert!(h.acts().is_empty(), "typing sends nothing");
    h.click("forge:comment:preview");
    assert!(h.acts().is_empty(), "the preview alone sends nothing");
    assert!(h.has_part("Comment on ada/shale#1"), "the target is named: {:?}", h.text);
    assert!(h.has_part("As git.home.example.test on git.home.example.test"), "the account and the host of the instance are named: {:?}", h.text);
    h.click("forge:comment:send");
    let acts = h.acts();
    assert_eq!(acts.len(), 1, "one press, one write");
    assert_eq!(acts[0].1, comment_act(1, text), "exactly the previewed text, with its spaces and its markup");
}

// spec: FRG-181
#[test]
fn frg_181_editing_after_the_preview_closes_it_and_the_only_send_is_in_the_preview() {
    let (mut h, _dir) = open();
    h.type_into("forge:comment:body", "first");
    assert!(h.rect("forge:comment:send").is_none(), "no Send before a preview");
    h.click("forge:comment:preview");
    assert!(h.rect("forge:comment:send").is_some());
    h.type_into("forge:comment:body", " and more");
    assert!(h.rect("forge:comment:send").is_none(), "a changed text has no Send until it is previewed again");
    assert!(h.acts().is_empty());
    h.click("forge:comment:preview");
    h.click("forge:comment:send");
    assert_eq!(h.acts()[0].1, comment_act(1, "first and more"), "what is sent is what was previewed last");
}

// spec: FRG-181, FRG-183
#[test]
fn frg_181_no_key_sends_from_the_text_box_or_the_preview() {
    let (mut h, _dir) = open();
    preview(&mut h, "keys do not send");
    for modifiers in [Modifiers::NONE, Modifiers::COMMAND, Modifiers::CTRL, Modifiers::SHIFT, Modifiers::ALT] {
        for repeat in [false, true] {
            h.frame(vec![Event::Key { key: Key::Enter, physical_key: Some(Key::Enter), pressed: true, repeat, modifiers }, Event::Key { key: Key::Enter, physical_key: Some(Key::Enter), pressed: false, repeat: false, modifiers }]);
        }
    }
    h.click("forge:comment:body");
    h.frame(vec![Event::Key { key: Key::Enter, physical_key: Some(Key::Enter), pressed: true, repeat: false, modifiers: Modifiers::COMMAND }]);
    h.frame(vec![]);
    assert!(h.acts().is_empty(), "no key made a request: {:?}", h.acts());
}

// spec: FRG-183
#[test]
fn frg_183_a_double_click_makes_one_request_and_a_key_repeat_on_send_makes_one() {
    let (mut h, _dir) = open();
    h.plan.lock().unwrap().hold = true;
    preview(&mut h, "once");
    let p = h.rect("forge:comment:send").unwrap().center();
    h.click_at(p, false);
    h.click_at(p, false);
    assert_eq!(h.acts().len(), 1, "the second press found a write on its way: {:?}", h.text);
    assert!(h.has("Sending…") && h.rect("forge:comment:send").is_none(), "Send is gone while the write is in flight");
    // the same at the level of the box: a press that finds no preview does nothing, however often it comes
    let dir = test_dir::TestDir::new("forge-repeat");
    let mut c = composer_at(file_of(&dir));
    let key = ready(&mut c, 1, "text");
    let first = c.apply(&key, Intent::Send, &env());
    sent(first);
    for _ in 0..20 {
        assert!(c.apply(&key, Intent::Send, &env()).is_none() && c.apply(&key, Intent::Confirm, &env()).is_none());
    }
}

// spec: FRG-185, FRG-187
#[test]
fn frg_185_a_done_write_shows_what_the_forge_returned_refreshes_the_item_and_clears_its_own_draft() {
    let (mut h, dir) = open();
    preview(&mut h, "Hello from the test");
    let items_before = h.commands().iter().filter(|c| matches!(c, ForgeCommand::Item(_))).count();
    h.click("forge:comment:send");
    h.frame(vec![]);
    assert!(h.has_part("Hello from the test"), "the new comment is in the timeline: {:?}", h.text);
    assert_eq!(body_of(&h), "", "the box is empty again");
    assert!(on_disk(&dir).is_empty(), "the saved copy of exactly this text is gone");
    let items_after = h.commands().iter().filter(|c| matches!(c, ForgeCommand::Item(_))).count();
    assert_eq!(items_after, items_before + 1, "the item is asked for again");
    h.settle("the refreshed item", |h| h.has_part("Hello from the test") && !h.st.waiting());
    assert!(h.has("3 comments") || h.has_part("comments"), "{:?}", h.text);
}

// spec: FRG-183, FRG-187
#[test]
fn frg_183_a_refused_write_keeps_the_text_shows_the_forges_words_and_can_be_sent_again_through_the_preview() {
    let (mut h, dir) = open();
    h.plan.lock().unwrap().acts.push_back(ActOutcome::Refused("The label is protected".into()));
    preview(&mut h, "my text");
    h.click("forge:comment:send");
    h.frame(vec![]);
    assert!(h.has_part("The label is protected") && h.has_part("nothing was changed"), "{:?}", h.text);
    assert_eq!(body_of(&h), "my text", "the text is still in the box");
    h.st.flush_drafts();
    let drafts = on_disk(&dir);
    assert_eq!((drafts.len(), drafts[0].sending_since), (1, None), "the draft is kept, without the mark");
    assert!(h.rect("forge:comment:send").is_none() && h.rect("forge:comment:preview").is_some(), "Send is only through the preview again");
    h.click("forge:comment:preview");
    h.click("forge:comment:send");
    assert_eq!(h.acts().len(), 2, "the person sent it again, on purpose");
}

// spec: FRG-183
#[test]
fn frg_183_an_unsure_write_turns_send_off_sends_nothing_by_itself_and_waits_for_the_person() {
    let (mut h, dir) = open();
    h.plan.lock().unwrap().acts.push_back(ActOutcome::Unsure("The connection broke".into()));
    preview(&mut h, "did this arrive?");
    h.click("forge:comment:send");
    for _ in 0..30 {
        h.frame(vec![]);
    }
    assert!(h.has_part("not known whether this arrived") && h.has_part("The connection broke"), "{:?}", h.text);
    assert!(h.rect("forge:comment:send").is_none() && h.rect("forge:comment:preview").is_none(), "no way to send from here");
    assert!(h.rect("forge:comment:check").is_some(), "Check on the forge is offered");
    assert_eq!((h.acts().len(), h.lookups()), (1, 0), "nothing was sent again and nothing was looked up by itself");
    let drafts = on_disk(&dir);
    assert_eq!((drafts.len(), drafts[0].sending_since.is_some()), (1, true), "the text and the mark are on disk");
    h.type_into("forge:comment:body", "typed on while not known");
    assert_eq!(body_of(&h), "did this arrive?", "the box is read-only while the write is not known");
}

// spec: FRG-183
#[test]
fn frg_183_a_look_that_finds_the_write_offers_to_clear_the_draft_or_to_send_again_and_does_neither_by_itself() {
    let (mut h, dir) = open();
    {
        let mut plan = h.plan.lock().unwrap();
        plan.acts.push_back(ActOutcome::Unsure("The connection broke".into()));
        plan.lookups.push_back(Lookup::Found(Done::Comment(Comment { id: "c-found".into(), author: "ada".into(), body: "found it, it is there".into(), body_truncated: false, created: NOW, reactions: vec![] })));
    }
    preview(&mut h, "did this arrive?");
    h.click("forge:comment:send");
    h.frame(vec![]);
    h.click("forge:comment:check");
    h.frame(vec![]);
    assert_eq!(h.lookups(), 1);
    assert!(h.has_part("It is there:") && h.has_part("found it, it is there"), "{:?}", h.text);
    assert!(h.rect("forge:comment:clear-found").is_some() && h.rect("forge:comment:send-again").is_some());
    assert_eq!((h.acts().len(), on_disk(&dir).len()), (1, 1), "found: nothing is cleared and nothing is sent until the person says");
    h.click("forge:comment:clear-found");
    assert!(on_disk(&dir).is_empty() && body_of(&h).is_empty(), "the person cleared the draft");
    assert_eq!(h.acts().len(), 1);
}

// spec: FRG-183
#[test]
fn frg_183_a_look_that_finds_nothing_allows_sending_again_through_the_preview_and_a_failed_look_is_still_unknown() {
    let (mut h, _dir) = open();
    {
        let mut plan = h.plan.lock().unwrap();
        plan.acts.push_back(ActOutcome::Unsure("The connection broke".into()));
        plan.lookups.push_back(Lookup::Failed("rate limit".into()));
        plan.lookups.push_back(Lookup::NotFound);
    }
    preview(&mut h, "maybe");
    h.click("forge:comment:send");
    h.frame(vec![]);
    h.click("forge:comment:check");
    h.frame(vec![]);
    assert!(h.has_part("still not known") && h.has_part("rate limit"), "{:?}", h.text);
    assert!(h.rect("forge:comment:send-again").is_none() && h.rect("forge:comment:check").is_some(), "a failed look changes nothing");
    h.click("forge:comment:check");
    h.frame(vec![]);
    assert!(h.has_part("not found on the forge"), "{:?}", h.text);
    h.click("forge:comment:send-again");
    assert_eq!(body_of(&h), "maybe", "the text is back in the box");
    assert_eq!(h.acts().len(), 1, "send again opens the box, it does not send");
    h.click("forge:comment:preview");
    h.click("forge:comment:send");
    assert_eq!(h.acts().len(), 2);
}

// spec: FRG-183, FRG-187
#[test]
fn frg_183_a_write_not_known_when_shale_ended_is_not_known_at_the_next_start_and_the_text_is_there() {
    let (mut h, dir) = open();
    h.plan.lock().unwrap().hold = true;
    preview(&mut h, "sent just before the end");
    h.click("forge:comment:send");
    assert_eq!(h.acts().len(), 1);
    drop(h);
    let mut next = H::with_drafts_at(ItemKind::Issue, file_of(&dir));
    next.open_item("1");
    assert!(next.has_part("not known whether this arrived") && next.rect("forge:comment:check").is_some(), "{:?}", next.text);
    assert!(next.acts().is_empty(), "the next start sends nothing");
    next.click("forge:comment:check");
    let lookups: Vec<_> = next.commands().into_iter().filter_map(|c| if let ForgeCommand::ActLookup { since, act, .. } = c { Some((since, act)) } else { None }).collect();
    assert_eq!(lookups.len(), 1);
    assert_eq!(lookups[0].1, comment_act(1, "sent just before the end"));
    assert_eq!(lookups[0].0, on_disk_since(&dir) - 600, "the look starts ten minutes before the first press");
}

fn on_disk_since(dir: &test_dir::TestDir) -> i64 {
    on_disk(dir)[0].sending_since.unwrap()
}

// spec: FRG-187
#[test]
fn frg_187_the_text_survives_a_closed_preview_a_closed_tab_and_a_restart() {
    let held = crate::ui_test_support::HeldClock::new();
    let (mut h, dir) = open();
    preview(&mut h, "do not lose me");
    h.click("forge:comment:close-preview");
    assert!(h.rect("forge:comment:send").is_none() && body_of(&h) == "do not lose me", "closing the preview keeps the text");
    h.click("forge:close");
    assert!(h.rect("forge:comment:body").is_none(), "the detail is closed");
    h.open_item("1");
    assert_eq!(body_of(&h), "do not lose me", "a closed tab or item brings the text back");
    assert!(on_disk(&dir).is_empty(), "the debounce has not run yet: nothing was written");
    crate::scheduler::advance(DEBOUNCE);
    h.frame(vec![]);
    assert_eq!(on_disk(&dir).len(), 1, "after the debounce the draft is on disk");
    let mut next = H::with_drafts_at(ItemKind::Issue, file_of(&dir));
    next.open_item("1");
    assert_eq!(body_of(&next), "do not lose me", "and a new start has it");
    drop(held);
}

// spec: FRG-187
#[test]
fn frg_187_a_draft_is_flushed_when_the_window_ends_before_the_debounce_ran() {
    let _held = crate::ui_test_support::HeldClock::new();
    let (mut h, dir) = open();
    h.type_into("forge:comment:body", "typed a moment before the end");
    assert!(on_disk(&dir).is_empty());
    h.st.flush_drafts();
    assert_eq!(on_disk(&dir).len(), 1, "flushed at quit");
}

// spec: FRG-187
#[test]
fn frg_187_a_draft_that_cannot_be_saved_while_typing_says_so_keeps_the_text_and_clears_the_words_when_a_later_save_works() {
    let _held = crate::ui_test_support::HeldClock::new();
    let dir = test_dir::TestDir::new("forge-save-fails");
    let mut c = composer_at(file_of(&dir));
    let key = c.open("acc", Act::Comment { repo: "o/r".into(), kind: ItemKind::Issue, number: 1, body: String::new() }).unwrap();
    c.entry_mut(&key).unwrap().fields.body = "typing on".into();
    c.entry_mut(&key).unwrap().edited();
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    crate::scheduler::advance(DEBOUNCE);
    c.tick(crate::scheduler::now(), 1_000);
    drop(armed);
    let e = c.get(&key).unwrap();
    assert_eq!(e.fields.body, "typing on", "the text stays in the box");
    assert!(e.save_problem.as_deref().is_some_and(|p| p.contains("not saved yet")), "the composer says it is not saved: {:?}", e.save_problem);
    assert!(c.waiting(), "it is tried again");
    crate::scheduler::advance(DEBOUNCE);
    c.tick(crate::scheduler::now(), 1_000);
    assert!(c.get(&key).unwrap().save_problem.is_none(), "a later save that works clears the words");
    assert_eq!(c.store.of_account("acc").unwrap().len(), 1);
    assert!(!c.waiting());
}

// spec: FRG-183, FRG-187
#[test]
fn frg_183_when_the_mark_cannot_be_saved_nothing_is_sent_the_text_stays_and_the_person_is_told() {
    let dir = test_dir::TestDir::new("forge-mark-fails");
    let mut c = composer_at(file_of(&dir));
    let key = ready(&mut c, 1, "must not leave");
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    let cmd = c.apply(&key, Intent::Send, &env());
    drop(armed);
    assert!(cmd.is_none(), "no write leaves when the mark is not on disk");
    let e = c.get(&key).unwrap();
    assert!(matches!(e.phase, Phase::Preview { .. }), "the preview stays");
    assert_eq!(e.fields.body, "must not leave");
    assert!(e.notice.as_deref().is_some_and(|n| n.contains("Not sent") && n.contains("could not be saved")), "{:?}", e.notice);
    sent(c.apply(&key, Intent::Send, &env()));
    assert!(c.store.get(&key).unwrap().unwrap().sending_since.is_some(), "the mark was on disk when the write left");
}

// spec: FRG-183, FRG-187
#[test]
fn frg_187_without_a_place_for_drafts_sending_is_off_and_says_why_in_words() {
    let mut c = Composer::default();
    let key = ready(&mut c, 1, "text");
    assert!(c.apply(&key, Intent::Send, &env()).is_none());
    let notice = c.get(&key).unwrap().notice.clone().unwrap();
    assert!(notice.contains("sending is off"), "{notice}");
    // a vault around the place: nothing is written there, and the words say so
    let dir = test_dir::TestDir::new("forge-in-vault");
    let mut store = Store::at(dir.join("vault").join(".shale").join("drafts.json"));
    store.set_vault(Some(&dir.join("vault")));
    let mut c = Composer::new(store);
    let key = ready(&mut c, 1, "text");
    assert!(c.apply(&key, Intent::Send, &env()).is_none());
    assert!(c.get(&key).unwrap().notice.clone().unwrap().contains("inside the open vault"));
    assert!(!dir.join("vault").exists(), "nothing was written, not even a folder");
}

// spec: FRG-007, FRG-184
#[test]
fn frg_184_an_account_that_may_not_write_has_no_composer_and_no_write_button_and_the_box_does_not_send() {
    let (mut h, _dir) = H::with_drafts(ItemKind::Issue);
    h.r = Some(ForgeRef::new(GITHUB, "ada/notes-app", ItemKind::Issue));
    h.open_item("1");
    for name in ["forge:comment:body", "forge:state", "forge:labels", "forge:new-issue", "forge:react-add:item"] {
        assert!(h.rect(name).is_none(), "{name} is not drawn for an account with the switch off");
    }
    assert!(h.rect_starting("forge:react").is_none(), "no reaction button, the counts are words only");
    assert!(h.has("👍 2"), "{:?}", h.text);
    // a hijacked state: the box of that account is asked to send anyway
    let dir = test_dir::TestDir::new("forge-no-write");
    let mut c = composer_at(file_of(&dir));
    let key = ready(&mut c, 1, "text");
    let off = Env { write: false, ..env() };
    assert!(c.apply(&key, Intent::Send, &off).is_none(), "the host's own gate holds");
    assert!(c.get(&key).unwrap().notice.clone().unwrap().contains("may not write"));
}

// spec: FRG-016
#[test]
fn frg_016_text_that_looks_like_a_token_warns_on_the_preview_and_needs_a_second_click() {
    let (mut h, _dir) = open();
    let text = "my token is ghp_0123456789abcdefghijABCDEFGHIJ012345 please";
    preview(&mut h, text);
    h.click("forge:comment:send");
    assert!(h.acts().is_empty(), "the first click only warns");
    // (the preview shows the text that will be sent; the warning line itself names only the start of what it found)
    let warning = h.text.iter().find(|t| t.contains("looks like a password or a token")).unwrap_or_else(|| panic!("a warning: {:?}", h.text));
    assert!(!warning.contains("ABCDEFGHIJ012345"), "the warning does not repeat the secret: {warning}");
    h.click("forge:comment:send");
    assert_eq!(h.acts().len(), 1, "the second click sends");
    assert_eq!(h.acts()[0].1, comment_act(1, text));
    // what is not a secret is not warned about, and a commit hash is not one
    for plain in ["see commit 4f9c2a1b8d3e5f60718293a4b5c6d7e8f9012345 for it", "a plain sentence with no secret at all"] {
        assert!(super::secret::find(plain).is_none(), "{plain}");
    }
    for secret in ["glpat-abcdefghij0123456789", "github_pat_11AAAAAAA0abcdefghijkl", "-----BEGIN OPENSSH PRIVATE KEY-----\nxx", "token=ghp_aaaaaaaaaaaaaaaaaaaa"] {
        assert!(super::secret::find(secret).is_some(), "{secret}");
    }
}

// spec: FRG-182
#[test]
fn frg_182_close_asks_one_confirm_line_naming_the_target_and_a_cancelled_confirm_sends_nothing() {
    let (mut h, _dir) = open();
    h.click("forge:state");
    assert!(h.has_part("Close ada/shale#1?"), "{:?}", h.text);
    assert!(h.acts().is_empty(), "asking sends nothing");
    h.click("forge:state:cancel");
    assert!(!h.has_part("Close ada/shale#1?") && h.acts().is_empty(), "cancelled: gone, and nothing sent");
    h.click("forge:state");
    h.click("forge:state:confirm");
    assert_eq!(h.acts().len(), 1);
    assert_eq!(h.acts()[0].1, Act::SetState { repo: MAIN_REPO.into(), kind: ItemKind::Issue, number: 1, open: false });
}

// spec: FRG-182
#[test]
fn frg_182_labels_are_changed_in_the_editor_and_the_confirm_line_names_what_is_added_and_what_is_taken_away() {
    let (mut h, _dir) = open();
    let items_before = h.commands().iter().filter(|c| matches!(c, ForgeCommand::Item(_))).count();
    h.click("forge:labels");
    let items_after = h.commands().iter().filter(|c| matches!(c, ForgeCommand::Item(_))).count();
    assert_eq!(items_after, items_before + 1, "opening the editor asks for the item again");
    h.click("forge:labels:review");
    assert!(h.has_part("Nothing is added and nothing is taken away") && h.rect("forge:labels:confirm").is_none(), "no change, no confirm: {:?}", h.text);
    h.click("forge:labels:label:addons");
    h.type_into("forge:labels:name", "needs, a comma");
    h.click("forge:labels:add");
    h.click("forge:labels:review");
    assert!(h.has_part("Add: needs, a comma. Take away: addons. Result: search, needs, a comma"), "{:?}", h.text);
    assert!(h.acts().is_empty());
    h.click("forge:labels:cancel");
    h.click("forge:labels:review");
    h.click("forge:labels:confirm");
    let acts = h.acts();
    assert_eq!(acts.len(), 1);
    assert!(matches!(&acts[0].1, Act::SetLabels { number: 1, labels, .. } if labels == &["search".to_string(), "needs, a comma".to_string()]), "a name with a comma is one name: {acts:?}");
}

fn labels_box(c: &mut Composer, current: &[String]) -> String {
    let template = Act::SetLabels { repo: "o/r".into(), kind: ItemKind::Issue, number: 4, labels: vec![] };
    c.edit_labels("acc", template.clone(), current);
    key_of("acc", &template)
}

fn names(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("label {i}")).collect()
}

// spec: FRG-182
#[test]
fn frg_182_labels_are_never_cut_an_item_with_many_labels_loses_none_and_one_with_too_many_cannot_be_edited_here() {
    let dir = test_dir::TestDir::new("forge-labels-many");
    let mut c = composer_at(file_of(&dir));
    let mut current = names(35);
    current.push("with, a comma".into());
    let key = labels_box(&mut c, &current);
    c.entry_mut(&key).unwrap().labels.added.push("one more".into());
    let labels_env = Env { item_labels: current.clone(), ..env() };
    c.apply(&key, Intent::Preview, &labels_env);
    let (_, act) = sent(c.apply(&key, Intent::Confirm, &labels_env));
    let mut want = current.clone();
    want.push("one more".into());
    assert!(matches!(&act, Act::SetLabels { labels, .. } if *labels == want), "all 36 names, the comma inside one of them: {act:?}");
    // more than one write can carry: said in words, no confirm, nothing cut (a file of its own: the write above is held in the first one, FRG-183)
    let dir = test_dir::TestDir::new("forge-labels-too-many");
    let mut c = composer_at(file_of(&dir));
    let many = names(101);
    let key = labels_box(&mut c, &many);
    assert!(c.get(&key).unwrap().labels.too_many);
    c.entry_mut(&key).unwrap().labels.added.push("x".into());
    let many_env = Env { item_labels: many, ..env() };
    c.apply(&key, Intent::Preview, &many_env);
    let e = c.get(&key).unwrap();
    assert!(matches!(e.phase, Phase::Editing) && e.notice.as_deref().is_some_and(|n| n.contains("cannot be edited here")), "{:?}", e.notice);
    assert!(c.apply(&key, Intent::Confirm, &many_env).is_none());
    // a new issue with too many names: a problem of the write, not a cut
    let issue = c.open("acc", Act::CreateIssue { repo: "o/r".into(), title: String::new(), body: String::new(), labels: vec![] }).unwrap();
    let e = c.entry_mut(&issue).unwrap();
    (e.fields.title, e.fields.labels) = ("A title".into(), names(101).join(", "));
    c.apply(&issue, Intent::Preview, &env());
    assert!(matches!(c.get(&issue).unwrap().phase, Phase::Editing) && c.get(&issue).unwrap().notice.is_some(), "no preview, and nothing cut");
}

// spec: FRG-182
#[test]
fn frg_182_the_labels_list_is_made_again_from_the_newest_labels_at_the_confirm_and_a_changed_line_sends_nothing() {
    let dir = test_dir::TestDir::new("forge-labels-newest");
    let mut c = composer_at(file_of(&dir));
    let current = vec!["bug".to_string(), "old".to_string()];
    let key = labels_box(&mut c, &current);
    c.entry_mut(&key).unwrap().labels.removed.push("old".into());
    let env = Env { item_labels: current, ..env() };
    c.apply(&key, Intent::Preview, &env);
    // somebody added a label since the review
    let newer = Env { item_labels: vec!["bug".into(), "old".into(), "late".into()], ..env.clone() };
    assert!(c.apply(&key, Intent::Confirm, &newer).is_none(), "nothing is sent on the press that found the line changed");
    let e = c.get(&key).unwrap();
    assert!(e.notice.as_deref().is_some_and(|n| n.contains("changed meanwhile")), "{:?}", e.notice);
    assert!(matches!(&e.phase, Phase::Confirm { act: Act::SetLabels { labels, .. } } if *labels == ["bug".to_string(), "late".to_string()]), "the new line is the one on screen");
    let (_, act) = sent(c.apply(&key, Intent::Confirm, &newer));
    assert!(matches!(&act, Act::SetLabels { labels, .. } if *labels == ["bug".to_string(), "late".to_string()]), "{act:?}");
}

// spec: FRG-183
#[test]
fn frg_183_a_reaction_click_after_a_confirm_that_stayed_open_sends_the_write_that_was_clicked() {
    let dir = test_dir::TestDir::new("forge-react-stays");
    let mut c = composer_at(file_of(&dir));
    let react = |remove| Act::React { repo: "o/r".into(), kind: ItemKind::Issue, number: 1, comment: None, content: "+1".into(), remove };
    let armed = fault::arm(Step::OpenTemp, 0, Fault::Error);
    assert!(c.quick_send("acc", react(false), &env()).is_none(), "the mark could not be saved: nothing was sent");
    drop(armed);
    let (_, act) = sent(c.quick_send("acc", react(true), &env()));
    assert_eq!(act, react(true), "the click for taking it back sends taking it back, not the add that was left open");
}

// spec: FRG-187
#[test]
fn frg_187_a_draft_that_cannot_be_read_locks_the_box_is_not_written_over_and_is_read_again_on_a_retry() {
    let dir = test_dir::TestDir::new("forge-unreadable");
    let path = file_of(&dir);
    let mut c = composer_at(path.clone());
    let key = ready(&mut c, 1, "the text that was saved");
    sent(c.apply(&key, Intent::Send, &env()));
    drop(c);
    // the file cannot be read now (a folder stands where it was)
    let kept = path.with_extension("kept");
    std::fs::rename(&path, &kept).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    let mut c = composer_at(path.clone());
    let key = c.open("acc", Act::Comment { repo: "o/r".into(), kind: ItemKind::Issue, number: 1, body: String::new() }).unwrap();
    assert!(c.get(&key).unwrap().locked.is_some(), "the box is locked, with the reason");
    c.entry_mut(&key).unwrap().fields.body = "typed over it".into();
    c.entry_mut(&key).unwrap().edited();
    c.flush_all(1);
    assert!(path.is_dir(), "nothing was written over what could not be read");
    c.apply(&key, Intent::Preview, &env());
    assert!(c.apply(&key, Intent::Send, &env()).is_none() && !matches!(c.get(&key).unwrap().phase, Phase::Sending { .. }));
    // it can be read again: the saved text and its mark come back, not the typed text
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&kept, &path).unwrap();
    c.apply(&key, Intent::Retry, &env());
    let e = c.get(&key).unwrap();
    assert!(e.locked.is_none() && matches!(e.phase, Phase::Unsure { .. }) && e.fields.body == "the text that was saved", "{:?}", e.locked);
}

// spec: FRG-187
#[test]
fn frg_187_an_item_whose_saved_writes_could_not_be_read_is_looked_up_again_later() {
    let _held = crate::ui_test_support::HeldClock::new();
    let dir = test_dir::TestDir::new("forge-resume-retry");
    let path = file_of(&dir);
    let mut c = composer_at(path.clone());
    let react = Act::React { repo: "o/r".into(), kind: ItemKind::Issue, number: 3, comment: None, content: "+1".into(), remove: false };
    sent(c.quick_send("acc", react, &env()));
    drop(c);
    let kept = path.with_extension("kept");
    std::fs::rename(&path, &kept).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    let mut c = composer_at(path.clone());
    c.resume_item("acc", "o/r", ItemKind::Issue, 3);
    assert!(c.quick_keys("acc", "o/r", ItemKind::Issue, 3).is_empty());
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&kept, &path).unwrap();
    crate::scheduler::advance(DEBOUNCE * 6);
    c.resume_item("acc", "o/r", ItemKind::Issue, 3);
    assert_eq!(c.quick_keys("acc", "o/r", ItemKind::Issue, 3).len(), 1, "the write that was not known is shown after the read worked");
}

// spec: FRG-183
#[test]
fn frg_183_a_look_after_send_again_still_reaches_back_to_the_first_press_and_a_found_write_starts_over() {
    let dir = test_dir::TestDir::new("forge-first-press");
    let path = file_of(&dir);
    let mut c = composer_at(path.clone());
    let key = ready(&mut c, 1, "text");
    let at = |now| Env { now, ..env() };
    let look = |c: &mut Composer, key: &str| match c.check(key) {
        Some(ForgeCommand::ActLookup { send, since, .. }) => (send, since),
        other => panic!("a look was expected: {other:?}"),
    };
    let (send, _) = sent(c.apply(&key, Intent::Send, &at(10_000)));
    c.on_acted(send, ActOutcome::Unsure("broke".into()));
    let (lookup, since) = look(&mut c, &key);
    assert_eq!(since, 10_000 - 600);
    c.on_looked(lookup, Lookup::NotFound);
    c.apply(&key, Intent::SendAgain, &at(20_000));
    assert_eq!(c.store.get(&key).unwrap().unwrap().first_press, Some(10_000), "the first press is in the draft too");
    c.apply(&key, Intent::Preview, &at(20_000));
    let (send, _) = sent(c.apply(&key, Intent::Send, &at(20_000)));
    c.on_acted(send, ActOutcome::Unsure("broke again".into()));
    assert_eq!(look(&mut c, &key).1, 10_000 - 600, "the second press does not move the window of the look");
    // after a restart too
    let mut next = composer_at(path);
    let key2 = next.open("acc", Act::Comment { repo: "o/r".into(), kind: ItemKind::Issue, number: 1, body: String::new() }).unwrap();
    assert_eq!(look(&mut next, &key2).1, 10_000 - 600);
    // a write that was found is a new write: the next press is a first press again
    let found_dir = test_dir::TestDir::new("forge-first-press-found");
    let mut c = composer_at(file_of(&found_dir));
    let key = ready(&mut c, 1, "text");
    let (send, _) = sent(c.apply(&key, Intent::Send, &at(10_000)));
    c.on_acted(send, ActOutcome::Unsure("broke".into()));
    let (lookup, _) = look(&mut c, &key);
    c.on_looked(lookup, Lookup::Found(Done::Comment(Comment { id: "f".into(), author: "a".into(), body: "text".into(), body_truncated: false, created: 0, reactions: vec![] })));
    c.apply(&key, Intent::SendAgain, &at(20_000));
    c.apply(&key, Intent::Preview, &at(20_000));
    let (send, _) = sent(c.apply(&key, Intent::Send, &at(20_000)));
    c.on_acted(send, ActOutcome::Unsure("again".into()));
    assert_eq!(look(&mut c, &key).1, 20_000 - 600);
    // and editing the text starts over as well
    let edit_dir = test_dir::TestDir::new("forge-first-press-edit");
    let mut c = composer_at(file_of(&edit_dir));
    let key = ready(&mut c, 1, "text");
    let (send, _) = sent(c.apply(&key, Intent::Send, &at(10_000)));
    c.on_acted(send, ActOutcome::Unsure("broke".into()));
    let (lookup, _) = look(&mut c, &key);
    c.on_looked(lookup, Lookup::NotFound);
    c.apply(&key, Intent::SendAgain, &at(20_000));
    c.entry_mut(&key).unwrap().fields.body = "other text".into();
    c.entry_mut(&key).unwrap().edited();
    c.apply(&key, Intent::Preview, &at(20_000));
    let (send, _) = sent(c.apply(&key, Intent::Send, &at(20_000)));
    c.on_acted(send, ActOutcome::Unsure("again".into()));
    assert_eq!(look(&mut c, &key).1, 20_000 - 600, "another text is another write");
}

// spec: FRG-183
#[test]
fn frg_183_a_write_without_a_source_is_refused_in_words_and_a_source_that_is_replaced_makes_writes_not_known() {
    let mut st = ForgeState::new();
    st.sync_accounts(&accounts());
    let dir = test_dir::TestDir::new("forge-no-source");
    st.composer = composer_at(file_of(&dir));
    let key = ready(&mut st.composer, 1, "nobody listens");
    let cmd = st.composer.apply(&key, Intent::Send, &env()).expect("the box sends");
    st.send_cmd(cmd);
    let e = st.composer.get(&key).unwrap();
    assert!(matches!(e.phase, Phase::Editing) && e.fields.body == "nobody listens", "not stuck in sending");
    assert!(e.notice.as_deref().is_some_and(|n| n.contains("not connected")), "{:?}", e.notice);
    // a source that is replaced while a write and a look are on their way
    let (mut h, _dir) = open();
    h.plan.lock().unwrap().hold = true;
    preview(&mut h, "on its way");
    h.click("forge:comment:send");
    assert!(matches!(h.st.composer.get(&key1()).unwrap().phase, Phase::Sending { .. }));
    let waker = h.st.waker();
    let held = || {
        let source = FakeSource::new(waker.clone());
        source.plan.lock().unwrap().hold = true;
        Box::new(source)
    };
    h.st.set_source(held());
    let e = h.st.composer.get(&key1()).unwrap();
    assert!(matches!(&e.phase, Phase::Unsure { why, .. } if why.contains("replaced")), "the write is not known now");
    h.frame(vec![]);
    h.click("forge:comment:check");
    h.st.set_source(held());
    let e = h.st.composer.get(&key1()).unwrap();
    assert!(matches!(&e.phase, Phase::Unsure { lookup: None, found: Some(l), .. } if matches!(**l, Lookup::Failed(_))), "the look did not work");
}

// spec: FRG-010
#[test]
fn frg_010_unsent_texts_that_cannot_be_counted_or_removed_are_told_with_the_file_and_removed_later() {
    let _held = crate::ui_test_support::HeldClock::new();
    let dir = test_dir::TestDir::new("forge-removal");
    let path = file_of(&dir);
    let mut st = ForgeState::new();
    st.composer = composer_at(path.clone());
    st.composer.store.put(Draft { key: "acc|o/r|comment|issue|1".into(), account: "acc".into(), act: comment_act(1, "kept text"), sending_since: None, first_press: None, updated: 1 }).unwrap();
    let kept = path.with_extension("kept");
    std::fs::rename(&path, &kept).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    let told = st.warn_removal("acc").expect("not counted is told, and the removal waits");
    assert!(told.contains("drafts.json") && told.contains("could not be counted"), "{told}");
    assert_eq!(st.warn_removal("acc"), None, "the next press removes");
    st.account_removed("acc");
    st.settings_saved(|_| false);
    assert!(st.messages.iter().any(|m| m.contains("drafts.json") && m.contains("could not be removed")), "{:?}", st.messages);
    // the file can be read again: the removal that was remembered is done
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&kept, &path).unwrap();
    crate::scheduler::advance(DEBOUNCE * 6);
    st.composer.tick(crate::scheduler::now(), 1);
    assert!(Store::at(path).of_account("acc").unwrap().is_empty(), "the drafts went with the account after all");
}

// spec: FRG-185
#[test]
fn frg_185_a_new_comment_on_a_long_thread_stays_after_the_refresh_and_after_more_comments_and_is_drawn_once() {
    let (mut h, _dir) = open();
    h.open_item(TALKY);
    let thread = ItemKey { r: h.r.clone().unwrap(), id: TALKY.into() };
    assert!(h.st.details[&thread].next_page.is_some(), "the thread has a next page");
    h.type_into("forge:comment:body", "posted on a long thread");
    h.click("forge:comment:preview");
    h.click("forge:comment:send");
    h.settle("the refreshed item", |h| !h.st.waiting());
    h.frame(vec![]);
    let drawn = |h: &H| h.text.iter().filter(|t| t.contains("posted on a long thread")).count();
    assert_eq!(drawn(&h), 1, "the refresh brought the first page only, and the comment is still there, once: {:?}", h.text);
    h.click("forge:more-comments");
    h.settle("the second page", |h| !h.st.waiting());
    h.frame(vec![]);
    assert_eq!(drawn(&h), 1, "after the page that has it, still once");
}
// spec: FRG-182, FRG-183
#[test]
fn frg_182_a_reaction_is_sent_by_its_click_and_taken_back_by_clicking_it_again_on_an_item_and_on_a_comment() {
    let (mut h, _dir) = open();
    h.click("forge:react:item:+1");
    h.click("forge:react:item:heart");
    h.click("forge:react:c0:rocket");
    let acts = h.acts();
    assert_eq!(acts.len(), 3, "one request for each click: {acts:?}");
    let react = |comment: Option<&str>, content: &str, remove: bool| Act::React { repo: MAIN_REPO.into(), kind: ItemKind::Issue, number: 1, comment: comment.map(str::to_string), content: content.into(), remove };
    assert_eq!(acts[0].1, react(None, "+1", false));
    assert_eq!(acts[1].1, react(None, "heart", true), "my own reaction is taken back");
    assert_eq!(acts[2].1, react(Some("c0"), "rocket", false));
    // not known: the same rules as any write
    h.plan.lock().unwrap().acts.push_back(ActOutcome::Unsure("broke".into()));
    h.click("forge:react:item:+1");
    assert!(h.has_part("not known whether this arrived") && h.rect("forge:react:check").is_some(), "{:?}", h.text);
}

// spec: FRG-183, FRG-187
#[test]
fn frg_183_a_box_is_read_only_while_its_write_is_on_its_way_so_nothing_typed_is_lost_when_it_is_done() {
    let (mut h, dir) = open();
    h.plan.lock().unwrap().hold = true;
    preview(&mut h, "the sent text");
    h.click("forge:comment:send");
    h.type_into("forge:comment:body", " typed while sending");
    assert_eq!(body_of(&h), "the sent text", "decision: the box is read-only while the write is in flight");
    let send = h.acts()[0].0;
    h.extra.lock().unwrap().push(ForgeUpdate::Acted { send, outcome: ActOutcome::Done(Done::Comment(Comment { id: "z".into(), author: "ada".into(), body: "the sent text".into(), body_truncated: false, created: NOW, reactions: vec![] })) });
    h.frame(vec![]);
    assert_eq!(body_of(&h), "", "the done write cleared the box");
    h.type_into("forge:comment:body", "the next text");
    h.st.flush_drafts();
    assert_eq!(on_disk(&dir).len(), 1, "and what is typed after it is a draft of its own");
}

// spec: FRG-187
#[test]
fn frg_187_a_done_write_clears_exactly_its_own_draft() {
    let dir = test_dir::TestDir::new("forge-own-draft");
    let mut c = composer_at(file_of(&dir));
    let (one, two) = (ready(&mut c, 1, "for item one"), ready(&mut c, 2, "for item two"));
    c.flush_all(1);
    assert_eq!(c.store.of_account("acc").unwrap().len(), 2);
    let (send, act) = sent(c.apply(&one, Intent::Send, &env()));
    let comment = Comment { id: "n1".into(), author: "ada".into(), body: "for item one".into(), body_truncated: false, created: 0, reactions: vec![] };
    let applied = c.on_acted(send, ActOutcome::Done(Done::Comment(comment))).expect("a done write is applied");
    assert_eq!(applied.act, act);
    assert!(c.store.get(&one).unwrap().is_none(), "its own draft is gone");
    assert_eq!(c.store.get(&two).unwrap().map(|d| d.key), Some(two), "the other one is not touched");
    // an answer for a press that is not the one in flight does nothing
    assert!(c.on_acted(send, ActOutcome::Refused("late".into())).is_none());
}

// spec: FRG-187
#[test]
fn frg_187_two_accounts_and_two_targets_have_drafts_that_do_not_mix_in_the_boxes() {
    let dir = test_dir::TestDir::new("forge-mix-boxes");
    let mut c = composer_at(file_of(&dir));
    let mk = |c: &mut Composer, account: &str, n: u64, body: &str| {
        let key = c.open(account, Act::Comment { repo: "o/r".into(), kind: ItemKind::Issue, number: n, body: String::new() }).unwrap();
        c.entry_mut(&key).unwrap().fields.body = body.into();
        c.entry_mut(&key).unwrap().edited();
        key
    };
    let keys = [mk(&mut c, "a", 1, "a1"), mk(&mut c, "b", 1, "b1"), mk(&mut c, "a", 2, "a2")];
    c.flush_all(1);
    let mut next = composer_at(file_of(&dir));
    for (account, n, body) in [("a", 1, "a1"), ("b", 1, "b1"), ("a", 2, "a2")] {
        let key = next.open(account, Act::Comment { repo: "o/r".into(), kind: ItemKind::Issue, number: n, body: String::new() }).unwrap();
        assert_eq!(next.get(&key).unwrap().fields.body, body);
        assert!(keys.contains(&key));
    }
}

// spec: FRG-010, FRG-187
#[test]
fn frg_010_removing_an_account_with_unsent_texts_tells_the_person_first_and_removes_its_drafts_only() {
    let (mut h, dir) = open();
    h.type_into("forge:comment:body", "an unsent text");
    h.st.flush_drafts();
    let other = Draft { key: "other|o/r|comment|issue|1".into(), account: "other".into(), act: comment_act(1, "other account"), sending_since: None, first_press: None, updated: 1 };
    h.st.composer.store.put(other).unwrap();
    assert!(h.st.warn_removal(FORGEJO).is_some_and(|w| w.contains("1 unsent text")), "the person is told how many there are, and nothing is removed yet");
    assert_eq!(on_disk(&dir).len(), 1);
    assert_eq!(h.st.warn_removal(FORGEJO), None, "the next press goes through");
    h.st.account_removed(FORGEJO);
    assert_eq!(on_disk(&dir).len(), 1, "only noted: the settings without the account are not in their file yet");
    h.st.settings_saved(|_| false);
    assert!(on_disk(&dir).is_empty(), "its drafts are gone");
    assert_eq!(Store::at(file_of(&dir)).of_account("other").unwrap().len(), 1, "another account's draft stays");
    assert_eq!(h.st.warn_removal("nobody"), None, "an account without drafts is removed at once");
}

// spec: FRG-010, FRG-187, #1551
#[test]
fn frg_010_the_texts_of_an_account_that_is_being_removed_are_kept_but_not_shown_sent_or_counted_and_are_back_with_the_account() {
    let _held = crate::ui_test_support::HeldClock::new();
    let dir = test_dir::TestDir::new("forge-leaving");
    let path = file_of(&dir);
    let mut st = ForgeState::new();
    st.composer = composer_at(path.clone());
    let key = ready(&mut st.composer, 1, "typed a moment ago");
    assert!(Store::at(path.clone()).of_account("acc").unwrap().is_empty(), "not written yet: the text waits for the debounce");
    st.account_removed("acc");
    // the break: in `note_removal` leave out the writing of what waits
    let saved = Store::at(path.clone()).of_account("acc").unwrap();
    assert!(matches!(&saved[..], [Draft { act: Act::Comment { body, .. }, .. }] if body == "typed a moment ago"), "the text is in the file");
    // the break: take the `is_leaving` tests out of `open`, `apply`, `send`
    assert!(st.composer.open("acc", comment_act(1, "")).is_none() && st.composer.open("acc", comment_act(2, "")).is_none(), "no box of it is shown");
    assert!(st.composer.apply(&key, Intent::Send, &env()).is_none() && st.composer.send(&key, &env()).is_none(), "nothing of it is sent");
    st.composer.apply(&key, Intent::Discard, &env());
    st.composer.entry_mut(&key).unwrap().edited();
    assert!(st.composer.unsaved().is_empty() && !st.composer.waiting(), "nothing of it counts as unsent");
    st.composer.apply(&key, Intent::Preview, &env());
    assert_eq!(Store::at(path.clone()).of_account("acc").unwrap().len(), 1, "and nothing of it was thrown away");
    // the settings file brought the account back: the save that goes through deletes nothing
    st.settings_saved(|a| a == "acc");
    assert!(st.messages.is_empty());
    assert_eq!(Store::at(path.clone()).of_account("acc").unwrap().len(), 1);
    let again = ready(&mut st.composer, 1, "typed a moment ago");
    assert_eq!(again, key);
    assert!(st.composer.send(&key, &env()).is_some(), "its box works again");
    // a later save deletes nothing either
    st.settings_saved(|_| false);
    assert_eq!(Store::at(path).of_account("acc").unwrap().len(), 1);
}

// spec: FRG-010, #1551
#[test]
fn frg_010_a_deletion_that_failed_is_not_tried_again_for_an_account_that_is_back() {
    let _held = crate::ui_test_support::HeldClock::new();
    let dir = test_dir::TestDir::new("forge-removal-back");
    let path = file_of(&dir);
    let mut st = ForgeState::new();
    st.composer = composer_at(path.clone());
    for (n, account) in [(1, "back"), (2, "gone")] {
        let key = format!("{account}|o/r|comment|issue|{n}");
        st.composer.store.put(Draft { key, account: account.into(), act: comment_act(n, "kept text"), sending_since: None, first_press: None, updated: 1 }).unwrap();
        st.account_removed(account);
    }
    let kept = path.with_extension("kept");
    std::fs::rename(&path, &kept).unwrap();
    std::fs::create_dir_all(&path).unwrap();
    st.settings_saved(|_| false);
    assert_eq!(st.messages.len(), 2, "told for both: {:?}", st.messages);
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&kept, &path).unwrap();
    // the settings have one of them again before the next try
    // the break: in `accounts_back` leave `unremoved` alone
    st.composer.accounts_back(|a| a == "back");
    crate::scheduler::advance(DEBOUNCE * 6);
    st.composer.tick(crate::scheduler::now(), 1);
    let store = Store::at(path);
    assert_eq!((store.of_account("back").unwrap().len(), store.of_account("gone").unwrap().len()), (1, 0));
}

// spec: FRG-180
#[test]
fn frg_180_a_new_issue_and_a_new_pull_request_are_composed_previewed_and_sent_with_what_the_person_typed() {
    let (mut h, _dir) = open();
    h.click("forge:new-issue");
    for _ in 0..6 {
        h.frame(vec![]);
    }
    h.type_into("forge:issue:title", "  The title  ");
    h.type_into("forge:issue:body", "The body");
    h.click("forge:issue:label:bug");
    h.click("forge:issue:preview");
    assert!(h.acts().is_empty());
    // (the dialog grows to the preview over a few frames, DLG sizing: until then its lower part is cut off)
    h.settle("the preview names the target and the labels", |h| h.has_part("New issue in ada/shale") && h.has_part("Labels: bug"));
    h.click("forge:issue:send");
    let acts = h.acts();
    assert_eq!(acts.len(), 1);
    assert_eq!(acts[0].1, Act::CreateIssue { repo: MAIN_REPO.into(), title: "The title".into(), body: "The body".into(), labels: vec!["bug".into()] });
    h.frame(vec![]);
    assert!(h.has_part("Created #"), "the dialog shows what the forge returned: {:?}", h.text);
    // a pull request needs its branches
    let dir = test_dir::TestDir::new("forge-new-pull");
    let mut c = composer_at(file_of(&dir));
    let key = c.open("acc", Act::CreatePull { repo: "o/r".into(), head: String::new(), base: String::new(), title: String::new(), body: String::new(), draft: false }).unwrap();
    c.entry_mut(&key).unwrap().fields.title = "Fix".into();
    c.apply(&key, Intent::Preview, &env());
    assert!(matches!(c.get(&key).unwrap().phase, Phase::Editing), "no preview without a head and a base");
    assert!(c.get(&key).unwrap().notice.clone().unwrap().contains("head branch"));
    let e = c.entry_mut(&key).unwrap();
    (e.fields.head, e.fields.base, e.fields.draft) = (" topic ".into(), "main".into(), true);
    c.apply(&key, Intent::Preview, &env());
    let (_, act) = sent(c.apply(&key, Intent::Send, &env()));
    assert_eq!(act, Act::CreatePull { repo: "o/r".into(), head: "topic".into(), base: "main".into(), title: "Fix".into(), body: String::new(), draft: true });
}

// spec: FRG-185
#[test]
fn frg_185_a_found_write_and_a_done_write_are_put_into_the_item_the_view_holds() {
    let (mut h, _dir) = open();
    let key = ItemKey { r: h.r.clone().unwrap(), id: "1".into() };
    let before = h.st.details[&key].comments.len();
    preview(&mut h, "added now");
    h.click("forge:comment:send");
    h.frame(vec![]);
    // (the fake asks for the item again and answers at once: its page may have the comment already)
    let shown = h.st.details[&key].comments.clone();
    let in_page = shown.iter().filter(|c| c.body == "added now").count();
    assert_eq!((shown.len(), in_page + h.st.posted_of(&key, &shown).len()), (before + in_page, 1), "the new comment is kept apart until a page has it, never both");
    h.settle("the refreshed item", |h| !h.st.waiting());
    assert_eq!(h.text.iter().filter(|t| t.contains("added now")).count(), 1, "it is in the timeline, once: {:?}", h.text);
    h.extra
        .lock()
        .unwrap()
        .push(ForgeUpdate::Acted { send: 999, outcome: ActOutcome::Done(Done::Comment(Comment { id: "ghost".into(), author: "x".into(), body: "never asked".into(), body_truncated: false, created: 0, reactions: vec![] })) });
    h.frame(vec![]);
    assert!(h.st.details[&key].comments.iter().all(|c| c.id != "ghost"), "an outcome of a press that was never made is not shown");
}

// spec: FRG-187
#[test]
fn frg_187_the_texts_that_are_not_saved_are_named_with_everything_typed_and_a_text_that_was_saved_or_left_is_not_among_them() {
    let dir = test_dir::TestDir::new("forge-unsaved");
    let mut c = composer_at(file_of(&dir));
    let left = ready(&mut c, 1, "left for the forge");
    sent(c.apply(&left, Intent::Send, &env()));
    ready(&mut c, 2, "saved");
    c.flush_all(1);
    assert!(c.unsaved().is_empty(), "everything is in the file");
    let key = c.open("acc", Act::CreatePull { repo: "o/r".into(), head: String::new(), base: String::new(), title: String::new(), body: String::new(), draft: false }).unwrap();
    let e = c.entry_mut(&key).unwrap();
    (e.fields.title, e.fields.body, e.fields.head, e.fields.base) = ("Fix".into(), "why".into(), "topic".into(), "main".into());
    e.edited();
    let key = c.open("acc", Act::CreateIssue { repo: "o/r".into(), title: String::new(), body: String::new(), labels: vec![] }).unwrap();
    let e = c.entry_mut(&key).unwrap();
    (e.fields.title, e.fields.labels) = ("Broken".into(), "bug, later".into());
    e.edited();
    let ids = |c: &Composer| c.unsaved().into_iter().map(|u| u.id).collect::<Vec<_>>();
    assert!(ids(&c) == ids(&c) && ids(&c)[0] != ids(&c)[1], "an id is the same at every call and is one text's alone");
    assert!(c.unsaved().iter().all(|u| u.target == "o/r"), "something new has no number");
    let mut got: Vec<(&str, String)> = c.unsaved().into_iter().map(|u| (u.file, u.text)).collect();
    got.sort();
    assert_eq!(got, [("forge-issue.txt", "New issue in o/r\nTitle: Broken\nLabels: bug, later\n\n\n".to_string()), ("forge-pull-request.txt", "New pull request in o/r\nTitle: Fix\nFrom: topic\nInto: main\n\nwhy\n".to_string())]);
    c.flush_all(2);
    assert!(c.unsaved().is_empty(), "and now they are kept too");
}
