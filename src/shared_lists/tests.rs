//! The views on a made-up source. Spec: EXT-570, EXT-571.

use super::act::Ask;
use super::fake::{self, club, Fake};
use super::rows::{ListRef, RowId};
use super::state::{Form, Pane};
use super::testkit::Harness;
use crate::i18n::{tr, tr_count};
use crate::list_model::{Amount, Entry, EntryPending, State, Status, Value, Why};
use eframe::egui::{Key, Modifiers};
use std::collections::BTreeSet;

fn ctrl() -> Modifiers {
    Modifiers { ctrl: true, command: true, ..Modifiers::default() }
}

fn tab() -> Harness {
    Harness::new(club(), Form::Tab)
}

fn on(h: &Harness) -> Option<RowId> {
    h.st.place(h.form).cursor.id.clone()
}

fn on_entry(h: &Harness, id: &str) -> bool {
    on(h) == Some(RowId::Entry(id.to_string()))
}

fn shown_list(h: &Harness) -> Option<String> {
    h.st.place(h.form).list.as_ref().map(|l| l.list.clone())
}

// spec: EXT-570
#[test]
fn ext_570_entries_stand_by_section_with_done_and_no_section() {
    let h = tab();
    for words in ["Drinks", "Kit", "Water", "Crème fraîche", "Balls", "Tape", "Cups", "Ben", "Club", "Workshop", "Match day"] {
        assert!(h.has(words), "{words} is missing in {}", h.text);
    }
    assert!(h.has(&tr("shared-lists-no-section")) && h.has(&tr("shared-lists-done-section")));
    assert!(h.has(&tr("shared-lists-state-unknown")));
    assert_eq!(h.drawn("section:"), 4);
    assert_eq!(h.drawn("entry:"), 5);
}

// spec: EXT-570
#[test]
fn ext_570_what_the_server_holds_beyond_is_said() {
    let mut fake = club();
    fake.change(|a| Fake::first(a).more = 1234);
    let h = Harness::new(fake, Form::Tab);
    assert!(h.has(&tr_count("shared-lists-more", 1234)), "{}", h.text);
}

// spec: EXT-570
#[test]
fn ext_570_no_entry_is_missing_whatever_section_it_names() {
    let mut fake = club();
    let mut gone = fake::entry("e6", "Net", Some("also nowhere"), State::Done);
    fake.change(|a| Fake::first(a).entries.push(gone.clone()));
    gone.state = State::Open;
    gone.id = "e7".to_string();
    fake.change(|a| Fake::first(a).entries.push(gone));
    let entries = fake.accounts[0].groups[0].lists[0].content.as_ref().map_or(0, |c| c.entries.len());
    let h = Harness::new(fake, Form::Tab);
    assert_eq!(h.drawn("entry:"), entries);
    assert!(h.has(&tr("shared-lists-no-section")), "{}", h.text);
}

// spec: EXT-570
#[test]
fn ext_570_missing_entries_are_said_also_with_none_here_and_with_a_filter() {
    let mut fake = club();
    fake.change(|a| {
        let content = Fake::first(a);
        content.entries.clear();
        content.more = 7;
    });
    let mut h = Harness::new(fake, Form::Tab);
    let more = tr_count("shared-lists-more", 7);
    assert!(h.has(&more) && !h.has(&tr("shared-lists-empty")), "{}", h.text);
    h.press(Key::Slash);
    h.type_text("zzz");
    assert!(h.has(&more) && h.has(&tr("shared-lists-nothing-matches")), "{}", h.text);
}

// spec: EXT-570
#[test]
fn ext_570_a_name_with_nothing_to_read_gets_words_and_a_row() {
    let mut fake = club();
    let hidden = "\u{200b}\u{202e} ";
    fake.change(|a| {
        a[0].groups[1].name = String::new();
        a[0].groups[0].lists[1].name = hidden.to_string();
        let content = Fake::first(a);
        content.sections[1].name = hidden.to_string();
        content.entries[0].name = String::new();
    });
    let h = Harness::new(fake, Form::Tab);
    assert_eq!(h.drawn("entry:"), 5);
    assert!(h.text.matches(&tr("shared-lists-without-name")).count() >= 4, "{}", h.text);
}

// spec: EXT-570
#[test]
fn ext_570_names_of_pictures_are_cleaned_and_odd_values_are_shown() {
    let mut fake = club();
    fake.change(|a| {
        let content = Fake::first(a);
        content.more = u64::MAX;
        let water = &mut content.entries[0];
        water.picture = Some("bot\u{202e}tle\nx".to_string());
        water.amount = Some(Amount { raw: "a few".to_string(), number: None });
        water.added_at = Some(i64::MAX);
        water.done_at = Some(i64::MIN);
    });
    let h = Harness::new(fake, Form::Tab);
    assert!(h.has("a few"), "{}", h.text);
    assert!(!h.text.contains('\u{202e}'), "{}", h.text);
    let mut fake = club();
    fake.change(|a| Fake::first(a).entries[0].amount = Some(Amount { raw: String::new(), number: None }));
    let h = Harness::new(fake, Form::Tab);
    let empty_amount = crate::i18n::tr_args("shared-lists-amount", &[("amount", "")]);
    assert!(!h.text.lines().any(|l| l == empty_amount), "{}", h.text);
}

// spec: EXT-570
#[test]
fn ext_570_loading_never_read_empty_failed_and_no_match_are_five_sentences() {
    for language in ["en", "de"] {
        let mut h = tab();
        crate::i18n::select(language);
        // with the keyboard in the tree nothing is held back
        h.press_with(Modifiers::SHIFT, Key::Tab);
        h.fake.change(|a| {
            a[0].groups[0].lists[0].content = None;
            a[0].reading = true;
        });
        h.frame(Vec::new());
        let loading = tr("shared-lists-loading");
        assert!(h.has(&loading), "{}", h.text);
        h.fake.change(|a| {
            a[0].reading = false;
            a[0].read_at = None;
        });
        h.frame(Vec::new());
        let never = tr("shared-lists-never-read");
        assert!(h.has(&never), "{}", h.text);
        h.fake.change(|a| a[0].groups[0].lists[0].failed = Some(Why::Offline));
        h.frame(Vec::new());
        let failed = tr("shared-lists-could-not-read");
        assert!(h.has(&failed) && h.has(&tr("shared-lists-why-offline")), "{}", h.text);
        h.fake.change(|a| {
            a[0].groups[0].lists[0].failed = None;
            Fake::first(a);
        });
        h.frame(Vec::new());
        let empty = tr("shared-lists-empty");
        assert!(h.has(&empty), "{}", h.text);
        h.fake.change(|a| Fake::first(a).entries.push(fake::entry("x", "Rope", None, State::Open)));
        h.frame(Vec::new());
        h.press(Key::Slash);
        h.type_text("zzz");
        let nothing = tr("shared-lists-nothing-matches");
        assert!(h.has(&nothing), "{}", h.text);
        let said: BTreeSet<String> = [loading, never, empty, failed, nothing].into();
        assert_eq!(said.len(), 5, "{language}");
    }
}

// spec: EXT-570
#[test]
fn ext_570_each_reason_has_its_own_sentence_in_both_languages() {
    let reasons = [Why::Offline, Why::RefusedKey, Why::Forbidden, Why::Gone, Why::TooOld, Why::TooNew, Why::NameTooLong, Why::AmountTooLong, Why::NameNotClear, Why::TooMany, Why::Other(String::new())];
    for language in ["en", "de"] {
        crate::i18n::select(language);
        let said: BTreeSet<String> = reasons.iter().map(super::text::why).collect();
        assert_eq!(said.len(), reasons.len(), "{language}: {said:?}");
        assert!(said.iter().all(|s| !s.is_empty() && !s.starts_with("shared-lists-")), "{language}: {said:?}");
    }
}

// spec: EXT-570
#[test]
fn ext_570_a_failure_stands_beside_the_last_content() {
    let mut fake = club();
    fake.change(|a| a[0].failed = Some(Why::Other("the disk is full".to_string())));
    let h = Harness::new(fake, Form::Tab);
    assert!(h.has("Water") && h.has("the disk is full"), "{}", h.text);
}

// spec: EXT-570
#[test]
fn ext_570_a_refused_key_has_a_way_to_the_account() {
    let mut fake = club();
    fake.change(|a| a[0].failed = Some(Why::RefusedKey));
    let mut h = Harness::new(fake, Form::Tab);
    assert!(h.has(&tr("shared-lists-open-account")));
    h.press_with(Modifiers::SHIFT, Key::A);
    assert_eq!(h.fake.opened, [fake::key("anna")]);
}

// spec: EXT-570
#[test]
fn ext_570_the_filter_ignores_case_and_accents() {
    let mut h = tab();
    h.press(Key::Slash);
    h.type_text("CREME");
    assert_eq!(h.drawn("entry:"), 1, "{}", h.text);
    assert!(h.has("Crème fraîche"));
}

// spec: EXT-570
#[test]
fn ext_570_details_show_what_was_written_and_the_picture() {
    let h = tab();
    assert!(h.has("6 bottles") && h.has("bottle"), "{}", h.text);
}

// spec: EXT-570
#[test]
fn ext_570_who_added_it_gives_way_to_the_name_where_there_is_no_room() {
    let mut h = Harness::new(club(), Form::Side);
    assert!(h.has("6x · Ben"), "{}", h.text);
    h.width = 140.0;
    h.frame(Vec::new());
    assert!(h.has("Water") && h.has("6x") && !h.has("Ben"), "{}", h.text);
}

// spec: EXT-570
#[test]
fn ext_570_new_data_waits_while_the_keyboard_is_on_a_row() {
    let mut h = tab();
    h.press(Key::ArrowDown);
    h.press(Key::ArrowUp);
    assert!(on_entry(&h, "e1"));
    h.fake.change(|a| Fake::first(a).entries[0].name = "Juice".to_string());
    h.frame(Vec::new());
    h.frame(Vec::new());
    assert!(h.has("Water") && !h.has("Juice"), "{}", h.text);
    assert!(h.has(&tr("shared-lists-new-data")));
    h.press(Key::ArrowDown);
    assert!(h.has("Juice") && !h.has(&tr("shared-lists-new-data")), "{}", h.text);
    assert!(on_entry(&h, "e2"));
}

/// The keyboard on the first entry, whose tick is waiting to be sent; then the server has it, and
/// `also` is what else arrived with the reading.
fn own_change_arrives(also: impl FnOnce(&mut Vec<Entry>)) -> Harness {
    let mut fake = club();
    fake.change(|a| {
        let wanted = Value { state: Some(State::Done), amount: None };
        Fake::first(a).entries[0].pending = Some(EntryPending { wanted, status: Status::Sending, change: "c1".to_string(), count: 1 });
    });
    let mut h = Harness::new(fake, Form::Tab);
    h.st.choose_row(Form::Tab, RowId::Entry("e1".to_string()));
    h.frame(Vec::new());
    assert!(h.has(&tr("shared-lists-status-sending")), "{}", h.text);
    h.fake.change(|a| {
        let entries = &mut Fake::first(a).entries;
        // the server has it at another place, by another person and time
        let mut ticked = entries.remove(0);
        (ticked.pending, ticked.state, ticked.added_at) = (None, State::Done, Some(1_700_000_100));
        entries.push(ticked);
        also(entries);
    });
    h.frame(Vec::new());
    h.frame(Vec::new());
    h
}

// spec: EXT-570
#[test]
fn ext_570_the_outcome_of_the_own_change_is_shown_at_once() {
    let h = own_change_arrives(|_| {});
    assert!(!h.has(&tr("shared-lists-status-sending")) && !h.has(&tr("shared-lists-new-data")), "{}", h.text);
    assert!(on_entry(&h, "e1"), "the keyboard stays with the entry");
}

// spec: EXT-570, EXT-599
#[test]
fn ext_599_a_change_the_server_took_is_no_news_at_any_stage() {
    let mut fake = club();
    fake.change(|a| {
        let wanted = Value { state: Some(State::Done), amount: None };
        Fake::first(a).entries[0].pending = Some(EntryPending { wanted, status: Status::Sending, change: "c1".to_string(), count: 1 });
    });
    let mut h = Harness::new(fake, Form::Tab);
    h.st.choose_row(Form::Tab, RowId::Entry("e1".to_string()));
    let quiet = |h: &mut Harness| {
        h.frame(Vec::new());
        h.frame(Vec::new());
        assert!(!h.has(&tr("shared-lists-new-data")) && on_entry(h, "e1"), "{}", h.text);
    };
    quiet(&mut h);
    // taken: the mark stays, though no change of its id waits any more
    h.fake.change(|a| a[0].reading = true);
    quiet(&mut h);
    assert!(h.has(&tr("shared-lists-status-sending")), "{}", h.text);
    h.fake.change(|a| {
        a[0].reading = false;
        let ticked = &mut Fake::first(a).entries[0];
        (ticked.pending, ticked.state) = (None, State::Done);
    });
    quiet(&mut h);
    assert!(!h.has(&tr("shared-lists-status-sending")), "{}", h.text);
}

// spec: EXT-570
#[test]
fn ext_570_what_somebody_else_changed_still_waits_beside_the_own_change() {
    let renamed = own_change_arrives(|entries| entries.iter_mut().filter(|e| e.id == "e2").for_each(|e| e.name = "Juice".to_string()));
    let gone = own_change_arrives(|entries| entries.retain(|e| e.id != "e2"));
    let added = own_change_arrives(|entries| entries.insert(0, fake::entry("e9", "Juice", Some("s1"), State::Open)));
    for h in [renamed, gone, added] {
        assert!(h.has(&tr("shared-lists-new-data")) && h.has(&tr("shared-lists-status-sending")), "{}", h.text);
    }
}

// spec: EXT-570
#[test]
fn ext_570_the_count_of_drawn_rows_does_not_grow_with_the_list() {
    let drawn = |n: usize| {
        let mut fake = club();
        fake.change(|a| {
            Fake::first(a).entries = (0..n).map(|i| fake::entry(&format!("e{i}"), "Rope", Some("s1"), State::Open)).collect();
        });
        Harness::new(fake, Form::Tab).drawn("entry:")
    };
    let (few, many) = (drawn(200), drawn(2000));
    assert!(few > 0 && few < 100);
    assert_eq!(few, many);
}

// spec: EXT-570
#[test]
fn ext_570_the_source_is_told_what_is_on_the_screen() {
    let mut h = tab();
    let anna = fake::key("anna");
    assert_eq!(h.fake.seen, [(anna.clone(), vec!["l1".to_string()])]);
    assert!(h.fake.refreshed.is_empty(), "the source asks by itself when something comes into view");
    h.hidden();
    assert!(h.fake.seen.is_empty());
    h.frame(Vec::new());
    h.minimised = true;
    h.frame(Vec::new());
    assert!(h.fake.seen.is_empty(), "nothing is asked for a minimised window");
}

// spec: EXT-570
#[test]
fn ext_570_what_comes_after_opening_is_shown_at_once() {
    let mut h = tab();
    let juice = |h: &mut Harness, name: &str| {
        h.fake.change(|a| Fake::first(a).entries[0].name = name.to_string());
        h.frame(Vec::new());
        h.frame(Vec::new());
    };
    juice(&mut h, "Juice");
    assert!(h.has("Juice") && !h.has(&tr("shared-lists-new-data")), "{}", h.text);
    h.press(Key::ArrowDown);
    h.hidden();
    juice(&mut h, "Milk");
    assert!(h.has("Milk"), "opened again: {}", h.text);
}

// spec: EXT-571
#[test]
fn ext_571_arrows_and_j_k_move_and_the_place_is_outlined() {
    let mut h = tab();
    assert!(h.outlines > 0);
    h.press(Key::J);
    assert!(on_entry(&h, "e2"));
    h.press(Key::K);
    assert!(on_entry(&h, "e1"));
    h.press(Key::End);
    assert!(on_entry(&h, "e5"));
    h.press(Key::Home);
    assert!(matches!(on(&h), Some(RowId::Section(_))));
    h.press(Key::PageDown);
    assert!(on_entry(&h, "e5"));
}

// spec: EXT-571
#[test]
fn ext_571_without_vim_style_j_does_nothing() {
    let mut h = tab();
    h.keys = super::keys::ListKeys::defaults(false);
    h.press(Key::J);
    assert!(on_entry(&h, "e1"));
}

// spec: EXT-571
#[test]
fn ext_571_sections_are_jumped_to_and_folded() {
    let mut h = tab();
    h.press_with(ctrl(), Key::ArrowDown);
    assert!(matches!(on(&h), Some(RowId::Section(_))));
    h.press(Key::ArrowLeft);
    assert_eq!(h.drawn("entry:"), 4, "Kit is folded");
    h.press(Key::ArrowRight);
    assert_eq!(h.drawn("entry:"), 5);
    h.press_with(ctrl(), Key::ArrowUp);
    h.press(Key::Enter);
    assert_eq!(h.drawn("entry:"), 3, "Drinks is folded");
}

// spec: EXT-571
#[test]
fn ext_571_tab_walks_the_panes_and_the_tree_chooses_a_list() {
    let mut h = tab();
    h.press(Key::Tab);
    assert_eq!(h.st.tab.pane, Pane::Detail);
    h.press(Key::Tab);
    assert_eq!(h.st.tab.pane, Pane::Tree);
    h.press(Key::ArrowDown);
    assert_eq!(shown_list(&h).as_deref(), Some("l2"));
    h.press(Key::Enter);
    assert_eq!(h.st.tab.pane, Pane::Entries);
    h.press_with(Modifiers::SHIFT, Key::Tab);
    assert_eq!(h.st.tab.pane, Pane::Tree);
}

// spec: EXT-571
#[test]
fn ext_571_a_group_folds_in_the_tree() {
    let mut h = tab();
    h.press_with(Modifiers::SHIFT, Key::Tab);
    h.press(Key::ArrowLeft);
    h.press(Key::ArrowLeft);
    assert_eq!(h.drawn("tree:"), 3, "the lists of the club are folded away");
    h.press(Key::ArrowRight);
    assert_eq!(h.drawn("tree:"), 5);
}

// spec: EXT-571
#[test]
fn ext_571_esc_is_the_way_back() {
    let mut h = tab();
    h.press(Key::Enter);
    assert_eq!(h.st.tab.pane, Pane::Detail);
    assert!(h.press(Key::Escape).is_empty());
    assert_eq!(h.st.tab.pane, Pane::Entries);
    assert!(h.press(Key::Escape).is_empty());
    assert_eq!(h.st.tab.pane, Pane::Tree);
    assert_eq!(h.press(Key::Escape), [Ask::Leave]);
}

// spec: EXT-571
#[test]
fn ext_571_the_filter_is_left_and_cleared_by_keys() {
    let mut h = tab();
    h.press(Key::Slash);
    h.type_text("tape");
    assert_eq!(h.st.tab.filter, "tape");
    h.press(Key::Enter);
    h.press(Key::J);
    assert_eq!(h.st.tab.filter, "tape", "j moved and was not typed");
    h.press(Key::Escape);
    assert_eq!(h.st.tab.filter, "");
}

// spec: EXT-571
#[test]
fn ext_571_refresh_asks_at_once_and_takes_what_comes() {
    let mut h = tab();
    let asked = h.fake.refreshed.len();
    h.press(Key::F5);
    assert_eq!(h.fake.refreshed.len(), asked + 1);
    h.fake.change(|a| Fake::first(a).entries[0].name = "Juice".to_string());
    h.frame(Vec::new());
    h.frame(Vec::new());
    assert!(h.has("Juice"), "{}", h.text);
}

// spec: EXT-571
#[test]
fn ext_571_the_keyboard_stays_or_goes_to_the_next_entry() {
    let mut h = tab();
    h.press(Key::ArrowDown);
    h.press(Key::F5);
    h.fake.change(|a| Fake::first(a).entries.insert(0, fake::entry("e0", "Ice", Some("s1"), State::Open)));
    h.frame(Vec::new());
    h.frame(Vec::new());
    assert!(on_entry(&h, "e2") && h.has("Ice"), "{:?}", on(&h));
    h.press(Key::F5);
    h.fake.change(|a| Fake::first(a).entries.retain(|e| e.id != "e2"));
    h.frame(Vec::new());
    h.frame(Vec::new());
    assert!(on_entry(&h, "e3"), "{:?}", on(&h));
}

// spec: EXT-571
#[test]
fn ext_571_the_web_page_opens_only_on_a_key_and_only_http() {
    let mut h = tab();
    assert_eq!(h.press(Key::O), [Ask::OpenUrl("https://example.org/lists/1".to_string())]);
    for address in ["file:///etc/passwd", "mailto:carl@example.org", "javascript:alert(1)"] {
        h.fake.change(|a| a[0].groups[0].lists[0].url = Some(address.to_string()));
        h.frame(Vec::new());
        assert_eq!(h.press(Key::O), [], "{address}");
    }
}

// spec: EXT-571
#[test]
fn ext_571_buttons_show_their_key() {
    let h = tab();
    assert!(h.has(&format!("{} (F5)", tr("shared-lists-refresh"))), "{}", h.text);
    assert!(h.has(&format!("{} (o)", tr("shared-lists-open-page"))), "{}", h.text);
}

// spec: EXT-571
#[test]
fn ext_571_the_side_bar_shows_one_list_and_keeps_it() {
    let mut h = Harness::new(club(), Form::Side);
    assert!(h.has("Water") && !h.has("Workshop"), "{}", h.text);
    h.press(Key::L);
    assert!(h.has("Workshop"), "{}", h.text);
    h.press(Key::End);
    h.press(Key::Enter);
    assert_eq!(shown_list(&h).as_deref(), Some("l3"));
    assert!(h.has("Saw"));
    assert_eq!(h.st.side_list(), Some(&ListRef { key: fake::key("anna"), list: "l3".to_string() }));
}
