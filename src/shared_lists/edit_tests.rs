//! Changing lists from the view: each key and button, where the keyboard goes, what a field keeps,
//! the line for adding, the conflicts and "Waiting changes".

use super::adding::{add_up, understand};
use super::fake::{self, club, Fake};
use super::rows::RowId;
use super::state::Form;
use super::testkit::{typing, Harness};
use crate::i18n::{tr, tr_args, tr_count};
use crate::list_model::{Ask, AskFail, Entry, EntryPending, NoWrite, Notice, Op, PendingChange, ShownValue, State, Status, Value};
use eframe::egui::{self, Key, Modifiers};

fn ctrl() -> Modifiers {
    Modifiers { ctrl: true, command: true, ..Modifiers::default() }
}

fn on(h: &Harness) -> Option<RowId> {
    h.st.place(h.form).cursor.id.clone()
}

fn entry_id(id: &str) -> Option<RowId> {
    Some(RowId::Entry(id.to_string()))
}

/// The view with the keyboard on the entry `id` of the first list.
fn at(fake: Fake, form: Form, id: &str) -> Harness {
    let mut h = Harness::new(fake, form);
    h.st.choose_row(form, RowId::Entry(id.to_string()));
    h.frame(Vec::new());
    assert_eq!(on(&h), entry_id(id));
    h
}

fn asked(h: &Harness) -> Vec<Ask> {
    h.fake.asked.iter().map(|(_, ask)| ask.clone()).collect()
}

/// What the row of `entry` of the club shows.
fn shown(entry: &str) -> ShownValue {
    let mut fake = club();
    Fake::first(&mut fake.accounts).entries.iter().find(|e| e.id == entry).map(Entry::shown).expect("an entry of the club")
}

fn done(entry: &str) -> Ask {
    Ask::Done { list: "l1".to_string(), entry: entry.to_string(), seen: shown(entry) }
}

fn amount(entry: &str, text: &str) -> Ask {
    Ask::Amount { list: "l1".to_string(), entry: entry.to_string(), amount: text.to_string(), seen: shown(entry) }
}

fn value(state: State, amount: &str) -> Value {
    Value { state: Some(state), amount: (!amount.is_empty()).then(|| amount.to_string()) }
}

/// The club with one change of the entry e1 that waits with `status`.
fn waiting(op: Op, seen: Value, wanted: Value, status: Status) -> Fake {
    let mut fake = club();
    fake.change(|accounts| {
        let change = PendingChange { id: "c1".to_string(), list: "l1".to_string(), list_name: Some("Match day".to_string()), name: "Water".to_string(), op, seen, wanted: wanted.clone(), at: 1_700_000_000, status: status.clone() };
        accounts[0].waiting.changes.push(change);
        Fake::first(accounts).entries[0].pending = Some(EntryPending { wanted, status, change: "c1".to_string(), count: 1 });
    });
    fake
}

fn conflict() -> Fake {
    let now = value(State::Open, "8 l");
    waiting(Op::Amount, value(State::Open, "6 l"), value(State::Open, "2 l"), Status::Different { now })
}

// spec: EXT-602
#[test]
fn ext_602_space_ticks_off_and_goes_to_the_next_open_entry() {
    let mut h = at(club(), Form::Tab, "e1");
    h.press(Key::Space);
    assert_eq!(asked(&h), [done("e1")]);
    assert_eq!(on(&h), entry_id("e2"), "a whole list is worked through with Space");
    h.press(Key::Space);
    assert_eq!(asked(&h), [done("e1"), done("e2")]);
    assert_eq!(on(&h), entry_id("e3"));
}

// spec: EXT-602
#[test]
fn ext_602_space_on_an_entry_that_is_done_puts_it_back() {
    let mut h = at(club(), Form::Side, "e5");
    h.press(Key::Space);
    assert_eq!(asked(&h), [Ask::PutBack { list: "l1".to_string(), entry: "e5".to_string(), seen: shown("e5") }]);
    assert_eq!(on(&h), entry_id("e5"));
}

// spec: EXT-602
#[test]
fn ext_602_a_tick_that_is_not_kept_is_said_and_the_keyboard_stays() {
    let mut h = at(club(), Form::Tab, "e1");
    h.fake.fail = Some(AskFail::Busy);
    h.press(Key::Space);
    assert_eq!(on(&h), entry_id("e1"));
    assert!(h.has(&tr("shared-lists-fail-busy")), "{}", h.text);
}

// spec: EXT-602
#[test]
fn ext_602_the_amount_is_typed_in_the_row_and_enter_saves() {
    let mut h = at(club(), Form::Tab, "e2");
    h.press(Key::E);
    assert_eq!(h.drawn("amount"), 1);
    h.type_text("2 l");
    h.press(Key::Enter);
    assert_eq!(asked(&h), [amount("e2", "2 l")]);
    assert_eq!(h.drawn("amount"), 0, "the box is closed");
}

// spec: EXT-602
#[test]
fn ext_602_escape_leaves_the_amount_and_a_failure_keeps_the_text() {
    let mut h = at(club(), Form::Tab, "e2");
    h.press(Key::E);
    h.type_text("3 l");
    h.press(Key::Escape);
    assert_eq!((h.drawn("amount"), asked(&h)), (0, Vec::new()));

    h.fake.fail = Some(AskFail::Invalid);
    h.press(Key::E);
    h.type_text("5 kg");
    h.press(Key::Enter);
    assert!(h.has("5 kg") && h.has(&tr("shared-lists-fail-invalid")), "{}", h.text);
    assert_eq!(h.drawn("amount"), 1);
}

// spec: EXT-602
#[test]
fn ext_602_ctrl_z_takes_back_in_the_list_and_not_in_a_field() {
    let mut h = at(club(), Form::Tab, "e2");
    h.press(Key::E);
    h.type_text("9");
    h.press_with(ctrl(), Key::Z);
    assert_eq!(asked(&h), Vec::new(), "inside a field Ctrl+Z is the field's");
    h.press(Key::Escape);
    h.press_with(ctrl(), Key::Z);
    assert_eq!(asked(&h), [Ask::Undo]);
}

// spec: EXT-603
#[test]
fn ext_603_a_goes_to_the_line_and_enter_empties_it() {
    for form in [Form::Tab, Form::Side] {
        let mut h = at(club(), form, "e1");
        h.press(Key::A);
        h.type_text("2 l milk");
        let understood = tr_args("shared-lists-add-understood", &[("entry", "milk, 2 l")]);
        assert!(h.has(&understood), "{}", h.text);
        h.press(Key::Enter);
        let ask = Ask::Add { list: "l1".to_string(), name: "milk".to_string(), amount: Some("2 l".to_string()) };
        assert_eq!(asked(&h), std::slice::from_ref(&ask));
        h.press(Key::Enter);
        assert_eq!(asked(&h), [ask], "the line is empty and an empty line sends nothing");
        h.type_text("bread");
        h.press(Key::Enter);
        assert_eq!(asked(&h).len(), 2, "and it still has the keyboard");
    }
}

// spec: EXT-603
#[test]
fn ext_603_a_line_that_is_not_taken_stays_with_the_reason() {
    let mut h = at(club(), Form::Tab, "e1");
    h.fake.fail = Some(AskFail::Full);
    h.press(Key::A);
    h.type_text("bread");
    h.press(Key::Enter);
    assert!(h.has("bread") && h.has(&tr("shared-lists-fail-full")), "{}", h.text);
}

// spec: EXT-603
#[test]
fn ext_603_only_a_number_with_a_known_unit_or_a_bare_number_is_an_amount() {
    let cases: [(&str, &str, Option<&str>); 10] = [
        ("2 l milk", "milk", Some("2 l")),
        ("2l milk", "milk", Some("2l")),
        ("milk, 2 l", "milk", Some("2 l")),
        ("milk, 1,5 l", "milk", Some("1,5 l")),
        ("1,5 l milk", "milk", Some("1,5 l")),
        ("3 apples", "apples", Some("3")),
        ("milk, two", "milk, two", None),
        ("7up", "7up", None),
        ("2 l", "2 l", None),
        ("salt, pepper", "salt, pepper", None),
    ];
    for (typed, name, amount) in cases {
        let said = understand(typed).unwrap();
        assert_eq!((said.name.as_str(), said.amount.as_deref()), (name, amount), "{typed}");
    }
    assert_eq!(understand("   "), None);
}

// spec: EXT-601
#[test]
fn ext_601_amounts_are_added_only_when_the_sum_is_exact() {
    assert_eq!(add_up("2 l", "1 l").as_deref(), Some("3 l"));
    assert_eq!(add_up("0,5 l", "1 l").as_deref(), Some("1,5 l"));
    assert_eq!(add_up("2", "3").as_deref(), Some("5"));
    assert_eq!(add_up("2 l", "500 g"), None);
    assert_eq!(add_up("a few", "2"), None);
    assert_eq!(add_up("1,000 g", "1 g"), None);
}

// spec: EXT-601
#[test]
fn ext_601_a_conflict_stands_below_its_entry_and_enter_answers_it() {
    let mut h = at(conflict(), Form::Tab, "e1");
    let theirs = tr_args("shared-lists-theirs", &[("value", "8 l")]);
    let yours = tr_args("shared-lists-yours", &[("value", "2 l")]);
    assert!(h.has(&theirs) && h.has(&yours) && h.has("Ben"), "{}", h.text);
    assert!(h.has(&tr("shared-lists-keep-theirs")) && h.has(&tr_args("shared-lists-add-up", &[("amount", "10 l")])), "{}", h.text);
    let keep = Some(RowId::Extra("e1".to_string(), 2));
    for _ in 0..4 {
        if on(&h) != keep {
            h.press(Key::ArrowDown);
        }
    }
    assert_eq!(on(&h), keep);
    h.press(Key::Enter);
    assert_eq!(asked(&h), [Ask::KeepTheirs { change: "c1".to_string() }]);
}

// spec: EXT-601
#[test]
fn ext_601_the_questions_fit_what_happened() {
    let ticked = waiting(Op::Done, value(State::Open, "1 l"), value(State::Done, "1 l"), Status::Different { now: value(State::Open, "2 l") });
    let h = at(ticked, Form::Side, "e1");
    assert!(h.has(&tr("shared-lists-still-needed")), "{}", h.text);

    // the break: with the same amount on both sides it says that somebody else changed the amount
    let again = waiting(Op::Done, value(State::Open, "1 l"), value(State::Done, "1 l"), Status::Different { now: value(State::Open, "1 l") });
    let h = at(again, Form::Side, "e1");
    assert!(h.has(&tr("shared-lists-added-again")), "{}", h.text);

    let changed = waiting(Op::Amount, value(State::Open, "1 l"), value(State::Open, "2 l"), Status::Different { now: value(State::Done, "1 l") });
    let mut h = Harness::new(changed, Form::Side);
    h.frame(Vec::new());
    assert!(h.has(&tr("shared-lists-put-back-question")), "{}", h.text);
}

// spec: EXT-599
#[test]
fn ext_599_the_entry_and_the_head_say_in_words_what_waits() {
    let h = at(waiting(Op::Done, value(State::Open, ""), value(State::Done, ""), Status::Waiting), Form::Tab, "e1");
    assert!(h.has(&tr("shared-lists-status-waiting")), "{}", h.text);
    assert!(h.has(&tr_count("shared-lists-waiting-count", 1)), "{}", h.text);
}

// spec: EXT-599
#[test]
fn ext_599_w_opens_what_waits_and_it_is_answered_by_keyboard() {
    let mut h = at(waiting(Op::Amount, value(State::Open, "1 l"), value(State::Open, "2 l"), Status::Refused(crate::list_model::Why::Forbidden)), Form::Tab, "e1");
    h.press(Key::W);
    let title = tr_args("shared-lists-waiting-of", &[("account", "Anna")]);
    assert!(h.has(&title) && h.has(&tr("shared-lists-why-forbidden")), "{}", h.text);
    assert_eq!(h.drawn("answer:"), 2);
    h.press(Key::ArrowDown);
    h.press(Key::Enter);
    assert_eq!(asked(&h), [Ask::Discard { change: "c1".to_string() }]);
    h.press(Key::Escape);
    assert!(!h.has(&title), "Esc goes back to the list");
}

// spec: EXT-599
#[test]
fn ext_599_a_list_that_cannot_be_changed_offers_nothing_and_says_why() {
    let mut fake = club();
    fake.change(|accounts| {
        accounts[0].waiting.no_write = Some(NoWrite::TooOld);
        accounts[0].waiting.other_sends = true;
    });
    let mut h = at(fake, Form::Tab, "e1");
    assert!(h.has(&tr("shared-lists-read-only-too-old")) && h.has(&tr("shared-lists-other-sends")), "{}", h.text);
    // the state is still shown, only nothing in the row takes a click
    assert!(h.has(super::text::sign(State::Open)), "{}", h.text);
    assert_eq!((h.drawn("sign:"), h.drawn("add")), (0, 0));
    for key in [Key::Space, Key::E, Key::A] {
        h.press(key);
    }
    h.press_with(ctrl(), Key::Z);
    assert_eq!((asked(&h), h.drawn("amount")), (Vec::new(), 0));
}

// spec: EXT-599
#[test]
fn ext_599_the_words_of_changing_are_german_too() {
    let mut h = at(conflict(), Form::Side, "e1");
    crate::i18n::select("de");
    h.st.place_mut(h.form).edit.no += 1;
    h.frame(Vec::new());
    h.frame(Vec::new());
    assert!(h.has("von jemand anderem geändert") && h.has("Deren Stand behalten"), "{}", h.text);
    crate::i18n::select("en");
}

// spec: EXT-602
#[test]
fn ext_602_the_sign_of_a_row_ticks_off_with_a_click() {
    let mut h = at(club(), Form::Tab, "e1");
    let sign = h.st.rects.iter().find(|(name, _)| name == "sign:e2").map(|(_, rect)| rect.center());
    let sign = sign.expect("the sign of e2 is drawn");
    for pressed in [true, false] {
        h.frame(vec![egui::Event::PointerMoved(sign), egui::Event::PointerButton { pos: sign, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
    }
    assert_eq!(asked(&h), [done("e2")]);
}

/// A click on the sign that the last frame drew for `entry`, after the data changed under the row that has the keyboard.
fn click_after(h: &mut Harness, entry: &str, edit: impl FnOnce(&mut Vec<crate::list_model::Account>)) {
    h.fake.change(edit);
    h.frame(Vec::new());
    let name = format!("sign:{entry}");
    let sign = h.st.rects.iter().find(|(n, _)| *n == name).map(|(_, rect)| rect.center());
    let sign = sign.expect("the sign is drawn");
    for pressed in [true, false] {
        h.frame(vec![egui::Event::PointerMoved(sign), egui::Event::PointerButton { pos: sign, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
    }
}

// spec: EXT-602
#[test]
fn ext_602_a_click_acts_on_the_entry_as_it_was_drawn() {
    let mut h = at(club(), Form::Tab, "e1");
    // somebody else ticks e2 off while its row still shows it open
    click_after(&mut h, "e2", |accounts| Fake::first(accounts).entries[1].state = State::Done);
    // the break: the click takes in the new data first, sees a done entry and puts it back
    assert_eq!(asked(&h), [done("e2")]);
}

// spec: EXT-602
#[test]
fn ext_602_a_click_on_an_entry_that_is_gone_asks_for_no_other_one() {
    let mut h = at(club(), Form::Tab, "e1");
    click_after(&mut h, "e2", |accounts| {
        Fake::first(accounts).entries.remove(1);
    });
    // the break: the keyboard lands on a neighbour of the row that went, and that one is ticked off
    assert_eq!(asked(&h), [done("e2")]);
}

// spec: EXT-569
#[test]
fn ext_569_each_typed_refusal_has_its_own_sentence_in_both_languages() {
    use crate::list_model::Why;
    let reasons = [Why::NameTooLong, Why::AmountTooLong, Why::NameNotClear, Why::TooMany];
    for language in ["en", "de"] {
        crate::i18n::select(language);
        let said: std::collections::BTreeSet<String> = reasons.iter().map(super::text::why).collect();
        assert_eq!(said.len(), reasons.len(), "{language}: {said:?}");
        assert!(said.iter().all(|s| !s.starts_with("shared-lists-")), "{language}: {said:?}");
    }
    crate::i18n::select("en");
}

// spec: EXT-599
#[test]
fn ext_599_a_notice_is_dismissed_by_keyboard() {
    let mut fake = club();
    fake.change(|accounts| accounts[0].waiting.notices.push(Notice::NotAsWanted { list: "Match day".to_string(), name: "Water".to_string() }));
    let mut h = at(fake, Form::Tab, "e1");
    h.press(Key::W);
    h.press(Key::Enter);
    assert_eq!(h.fake.dismissed, [fake::key("anna")]);
}

/// `key` and then `text`, all in one frame.
fn burst(key: &str, text: &str) -> Vec<egui::Event> {
    typing(key).into_iter().chain(typing(text)).collect()
}

fn down(key: Key) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

// spec: EXT-602
#[test]
fn ext_602_what_is_typed_with_a_in_one_frame_is_the_line() {
    for form in [Form::Tab, Form::Side] {
        let mut h = at(club(), form, "e1");
        h.frame(burst("a", "carrots, 1 kg"));
        assert_eq!(h.st.place(form).edit.add, "carrots, 1 kg");
        assert_eq!(asked(&h), Vec::new());
        h.press(Key::Enter);
        assert_eq!(asked(&h), [Ask::Add { list: "l1".to_string(), name: "carrots".to_string(), amount: Some("1 kg".to_string()) }]);
    }
}

// spec: EXT-602
#[test]
fn ext_602_a_space_typed_after_a_ticks_nothing_off() {
    let mut h = at(club(), Form::Tab, "e1");
    h.frame(burst("a", "oat milk o e"));
    assert_eq!(h.st.place(h.form).edit.add, "oat milk o e");
    assert_eq!((asked(&h), h.drawn("amount")), (Vec::new(), 0));
}

// spec: EXT-602
#[test]
fn ext_602_what_is_typed_with_slash_or_e_in_one_frame_is_the_fields() {
    let mut h = at(club(), Form::Tab, "e1");
    h.frame(burst("/", "milk a"));
    assert_eq!(h.st.place(h.form).filter, "milk a");

    let mut h = at(club(), Form::Tab, "e2");
    h.frame(burst("e", "3 l"));
    assert_eq!(h.st.place(h.form).edit.amount.as_ref().map(|b| b.text.clone()), Some("3 l".to_string()));
    assert_eq!(asked(&h), Vec::new());
}

// spec: EXT-602
#[test]
fn ext_602_an_enter_in_the_same_frame_sends_the_whole_text() {
    let mut h = at(club(), Form::Tab, "e1");
    let mut events = burst("a", "milk");
    events.push(down(Key::Enter));
    h.frame(events);
    h.frame(Vec::new());
    assert_eq!(asked(&h), [Ask::Add { list: "l1".to_string(), name: "milk".to_string(), amount: None }]);
    assert_eq!(h.st.place(h.form).edit.add, "");
}

// spec: EXT-602
#[test]
fn ext_602_keys_typed_before_a_in_one_frame_still_act() {
    let mut slow = at(club(), Form::Tab, "e1");
    slow.press(Key::ArrowDown);
    slow.press(Key::ArrowDown);
    let mut h = at(club(), Form::Tab, "e1");
    let mut events = vec![down(Key::ArrowDown), down(Key::ArrowDown)];
    events.extend(burst("a", "milk"));
    h.frame(events);
    assert_eq!(on(&h), on(&slow));
    assert_ne!(on(&h), entry_id("e1"));
    assert_eq!(h.st.place(h.form).edit.add, "milk");
}

// spec: EXT-602
#[test]
fn ext_602_a_and_the_text_in_two_frames_are_the_line_too() {
    let mut h = at(club(), Form::Tab, "e1");
    h.frame(typing("a"));
    h.frame(typing("milk a"));
    assert_eq!(h.st.place(h.form).edit.add, "milk a");
    assert_eq!(asked(&h), Vec::new());
}
