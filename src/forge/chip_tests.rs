//! The chips of forge addresses (FRG-206, FRG-207): the words and the state of a chip, the hover card, and that the lookups come from the snapshot and are made once for as long
//! as it is the same.

use super::chip::*;
use super::index::*;
use super::index_tests::{account, global, raw};
use super::{Ci, ItemState, Kind, Label};
use crate::link_chip::{self, Tone};
use std::sync::Arc;

const HOST: &str = "https://git.example.test";

fn snap(raws: &[Raw], number: u64) -> Snapshot {
    Snapshot::build(raws, &[account("home", HOST, Kind::Forgejo, &["ada/shale"])], number)
}

fn item(thing: Thing, id: &str, title: &str, state: ItemState) -> Raw {
    let path = match thing {
        Thing::Issue => format!("issues/{id}"),
        Thing::Pull => format!("pulls/{id}"),
        Thing::Commit => format!("commit/{id}"),
        Thing::Repo => String::new(),
    };
    let mut r = raw("home", "ada/shale", thing, id, title, &format!("{HOST}/ada/shale/{path}").trim_end_matches('/').to_string());
    r.item.state = state;
    r
}

// spec: FRG-206
#[test]
fn frg_206_a_chip_says_the_state_as_a_glyph_and_in_words_and_never_by_colour_alone() {
    let sha = "abc1234def5678abc1234def5678abc1234def56";
    let mut commit = item(Thing::Commit, sha, "Fix the sidebar", ItemState::Open);
    commit.item.ci = Ci::Passed;
    let s = snap(
        &[
            item(Thing::Issue, "1062", "Add-on search", ItemState::Open),
            item(Thing::Pull, "7", "A pull", ItemState::Merged),
            item(Thing::Issue, "8", "Gone", ItemState::Closed),
            item(Thing::Pull, "9", "Not yet", ItemState::Draft),
            commit,
            item(Thing::Repo, "", "ada/shale", ItemState::Open),
        ],
        1,
    );
    let chips: Vec<_> = s.entries().iter().map(chip_of).collect();
    let said = |i: usize| (chips[i].icon, chips[i].bare.as_str(), chips[i].tone);
    assert_eq!(said(0), ("●", "shale#1062 Add-on search, open", Tone::Good));
    assert_eq!(said(1), ("✓", "shale#7 A pull, merged", Tone::Done));
    assert_eq!(said(2), ("✓", "shale#8 Gone, closed", Tone::Muted));
    assert_eq!(said(3), ("○", "shale#9 Not yet, draft", Tone::Muted));
    assert_eq!(said(4), ("✓", "shale@abc1234 Fix the sidebar, passed", Tone::Good));
    assert_eq!(said(5), ("○", "ada/shale", Tone::Muted));
    for (state, glyph) in [(ItemState::Open, "●"), (ItemState::Merged, "✓"), (ItemState::Closed, "✓"), (ItemState::Draft, "○"), (ItemState::Unknown, "○")] {
        assert_eq!(glyph_of(state), glyph);
    }
}

fn glyph_of(state: ItemState) -> &'static str {
    glyph(state)
}

// spec: FRG-206
#[test]
fn frg_206_a_long_title_is_cut_and_the_chip_of_a_commit_without_ci_has_no_state_words() {
    let long = "w".repeat(200);
    let mut commit = item(Thing::Commit, "abc1234def5678abc1234def5678abc1234def56", "Subject", ItemState::Open);
    commit.item.ci = Ci::None;
    let s = snap(&[item(Thing::Issue, "1", &long, ItemState::Open), commit], 1);
    let chip = chip_of(&s.entries()[0]);
    let title: String = chip.bare.trim_start_matches("shale#1 ").trim_end_matches(", open").to_string();
    assert_eq!(title.chars().count(), MAX_TITLE, "{title}");
    assert!(title.ends_with('…'));
    assert_eq!(chip_of(&s.entries()[1]).bare, "shale@abc1234 Subject");
}

// spec: FRG-206
#[test]
fn frg_206_the_hover_card_has_the_title_the_state_the_labels_the_last_change_and_ci() {
    let mut pull = item(Thing::Pull, "7", "Add-on search", ItemState::Open);
    pull.item.labels = vec![Label { name: "bug".into(), colour: None }, Label { name: "ui".into(), colour: None }];
    pull.item.updated = 1_000;
    pull.item.ci = Ci::Failed;
    let bare = item(Thing::Issue, "8", "No details", ItemState::Closed);
    let mut quiet = bare.clone();
    quiet.item.updated = 0;
    quiet.item.author = String::new();
    let s = snap(&[pull, quiet], 1);
    let card = card_of(&s.entries()[0], 1_000 + 2 * 3600);
    assert_eq!(card[0], "Add-on search");
    assert_eq!(card[1], "● open · ada/shale#7");
    assert_eq!(card[2], "Labels: bug, ui");
    assert!(card[3].starts_with("Updated 2 hours ago") && card[3].ends_with("by ada"), "{card:?}");
    assert_eq!(card[4], "CI: × failed");
    let quiet_card = card_of(&s.entries()[1], 5_000);
    assert_eq!(quiet_card, ["No details", "✓ closed · ada/shale#8"], "no labels, no time, no CI: no line for them");
}

// spec: FRG-206, FRG-207
#[test]
fn frg_207_a_chip_is_looked_up_in_the_snapshot_once_for_as_long_as_it_is_the_same_and_an_unknown_address_has_none() {
    let _g = global();
    link_chip::this_is_the_window();
    let url = format!("{HOST}/ada/shale/issues/12");
    let first = snap(&[raw("home", "ada/shale", Thing::Issue, "12", "Twelve", &url)], next_number());
    install(Some(Arc::new(first)));
    link_chip::register("forge-chip-test", Arc::new(Chips));
    let made = || MADE.with(std::cell::Cell::get);
    let before = made();
    let chip = link_chip::chip(&url).expect("a known address");
    assert_eq!(chip.bare, "shale#12 Twelve, open");
    for _ in 0..5 {
        assert_eq!(link_chip::chip(&url).as_ref(), Some(&chip));
    }
    assert_eq!(made() - before, 1, "five more frames of the reading view cost no lookup");
    let other = "https://elsewhere.example.test/ada/shale/issues/12";
    assert!(link_chip::chip(other).is_none() && link_chip::chip(other).is_none());
    assert_eq!(made() - before, 2, "an address nobody knows is looked up once as well");
    assert_eq!(link_chip::card(&url)[0], "Twelve");
    assert!(link_chip::card(other).is_empty());
    // a new snapshot: what was kept is not
    let second = snap(&[raw("home", "ada/shale", Thing::Issue, "12", "Twelve renamed", &url)], next_number());
    install(Some(Arc::new(second)));
    assert_eq!(link_chip::chip(&url).unwrap().bare, "shale#12 Twelve renamed, open");
    assert_eq!(made() - before, 3);
    // the add-on is off, or there is no account: no snapshot, no chip
    install(None);
    assert!(link_chip::chip(&url).is_none() && link_chip::card(&url).is_empty());
    link_chip::unregister("forge-chip-test");
}
