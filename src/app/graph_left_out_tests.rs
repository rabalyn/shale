//! The notes the graphs leave out, in the whole window (LINK-030): the list in the vault's settings, rename and move.

use super::tests::test_app;
use super::{graph_event, Action};
use crate::graph::GraphClick;
use crate::vault_state::VaultSettings;
use std::path::Path;

// spec: LINK-030
#[test]
fn link_030_a_click_in_the_graph_becomes_an_action_that_changes_the_list_of_the_vault_settings() {
    // a note to open still becomes an action, the three others change the list
    let (mut app, d) = test_app("lo-settings");
    let mut actions = vec![];
    assert!(!graph_event(&mut app.vdata, false, &mut actions, GraphClick::Open("A.md".into())));
    assert!(matches!(actions.first(), Some(Action::Open { .. })));
    let event = |app: &mut crate::app::ShaleApp, c| graph_event(&mut app.vdata, false, &mut vec![], c);

    assert!(event(&mut app, GraphClick::LeaveOut("Notes and links.md".into())));
    assert!(!event(&mut app, GraphClick::LeaveOut("Notes and links.md".into())), "once");
    assert!(event(&mut app, GraphClick::LeaveOut("missing:ghost".into())));
    assert_eq!(app.vdata.settings.graph_left_out, vec!["Notes and links.md", "missing:ghost"], "sorted, once each");
    // it is in the vault's settings file and comes back from it (the tests do not save by themselves)
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(text.contains("graph_left_out"), "{text}");
    let (back, _) = crate::vault_state::parse::<VaultSettings>(text.as_bytes()).unwrap();
    assert_eq!(back.graph_left_out, app.vdata.settings.graph_left_out);
    assert!(event(&mut app, GraphClick::BringBack("missing:ghost".into())));
    assert_eq!(app.vdata.settings.graph_left_out, vec!["Notes and links.md"]);
    assert!(event(&mut app, GraphClick::BringAllBack));
    assert!(app.vdata.settings.graph_left_out.is_empty());
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(!text.contains("graph_left_out"), "an empty list is not written: {text}");
}

// spec: LINK-030
#[test]
fn link_030_a_rename_or_move_of_the_note_or_its_folder_carries_the_entry_along() {
    let (mut app, _d) = test_app("lo-rename");
    for key in ["Notes and links.md", "Thesis sample/Abstract.md", "missing:ghost"] {
        graph_event(&mut app.vdata, false, &mut vec![], GraphClick::LeaveOut(key.into()));
    }
    app.rename(Path::new("Notes and links.md"), "Thoughts").unwrap();
    assert!(app.vdata.settings.graph_left_out.contains(&"Thoughts.md".to_string()), "{:?}", app.vdata.settings.graph_left_out);
    app.rename(Path::new("Thesis sample"), "Work").unwrap();
    assert!(app.vdata.settings.graph_left_out.contains(&"Work/Abstract.md".to_string()), "{:?}", app.vdata.settings.graph_left_out);
    assert!(app.vdata.settings.graph_left_out.contains(&"missing:ghost".to_string()), "a missing note stays");
    app.create_folder(Path::new(""), "Elsewhere").unwrap();
    app.move_into(Path::new("Thoughts.md"), Path::new("Elsewhere")).unwrap();
    assert!(app.vdata.settings.graph_left_out.contains(&"Elsewhere/Thoughts.md".to_string()), "{:?}", app.vdata.settings.graph_left_out);
    let list = app.vdata.settings.graph_left_out.clone();
    let mut sorted = list.clone();
    sorted.sort();
    assert_eq!(list, sorted, "still sorted");
}

// spec: LINK-031
#[test]
fn link_031_the_layout_of_the_graphs_is_the_vaults_choice_kept_in_its_settings_and_the_default_is_not_written() {
    use crate::graph::Layout;
    let (mut app, d) = test_app("layout-settings");
    let event = |app: &mut crate::app::ShaleApp, c| graph_event(&mut app.vdata, false, &mut vec![], c);
    assert_eq!(Layout::from_name(&app.vdata.settings.graph_layout), Layout::Force, "the present layout is the default");
    assert!(event(&mut app, GraphClick::Layout(Layout::Rings)));
    assert!(!event(&mut app, GraphClick::Layout(Layout::Rings)), "no change, nothing to save");
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(text.contains("graph_layout"), "{text}");
    let (back, _) = crate::vault_state::parse::<VaultSettings>(text.as_bytes()).unwrap();
    assert_eq!(Layout::from_name(&back.graph_layout), Layout::Rings, "it comes back with the vault");
    assert!(event(&mut app, GraphClick::Layout(Layout::Force)));
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(!text.contains("graph_layout"), "the default is left out of the file: {text}");
}

// spec: LINK-034
#[test]
fn link_034_the_filter_is_the_vaults_choice_clamped_kept_in_its_settings_and_the_default_is_not_written() {
    use crate::vault_state::GraphFilter;
    let (mut app, d) = test_app("filter-settings");
    let event = |app: &mut crate::app::ShaleApp, c| graph_event(&mut app.vdata, false, &mut vec![], c);
    assert!(app.vdata.settings.graph_filter.is_default(), "a year that appears later is on");
    let new = GraphFilter { years_off: vec![2023, 2021], months_off: vec![6], limit_over: 5000, ..Default::default() };
    assert!(event(&mut app, GraphClick::Filter(new.clone())));
    assert!(!event(&mut app, GraphClick::Filter(new)), "no change, nothing to save");
    assert_eq!((app.vdata.settings.graph_filter.limit_over, app.vdata.settings.graph_filter.years_off.clone()), (1000, vec![2021, 2023]), "numbers are clamped, the years sorted");
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(text.contains("graph_filter"), "{text}");
    let (back, _) = crate::vault_state::parse::<VaultSettings>(text.as_bytes()).unwrap();
    assert_eq!(back.graph_filter, app.vdata.settings.graph_filter, "it comes back with the vault");
    assert!(event(&mut app, GraphClick::Filter(GraphFilter::default())));
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(!text.contains("graph_filter"), "the default is left out of the file: {text}");
}

// spec: LINK-039
#[test]
fn link_039_the_month_the_graph_is_focused_on_is_the_vaults_choice_kept_in_its_settings_and_left_out_when_none() {
    use crate::vault_state::GraphFilter;
    let (mut app, d) = test_app("filter-focus");
    let event = |app: &mut crate::app::ShaleApp, c| graph_event(&mut app.vdata, false, &mut vec![], c);
    assert_eq!(app.vdata.settings.graph_filter.focus, None);
    let focused = GraphFilter { focus: Some((2025, 3)), ..Default::default() };
    assert!(event(&mut app, GraphClick::Filter(focused.clone())));
    assert!(!event(&mut app, GraphClick::Filter(focused)), "no change, nothing to save");
    assert!(!event(&mut app, GraphClick::Filter(GraphFilter { focus: Some((2025, 3)), months_off: vec![13], ..Default::default() })), "a month that does not exist is dropped: still the same filter");
    assert!(event(&mut app, GraphClick::Filter(GraphFilter { focus: Some((2025, 14)), ..Default::default() })), "a month that does not exist is no month: the filter is the default again");
    assert!(app.vdata.settings.graph_filter.is_default());
    assert!(event(&mut app, GraphClick::Filter(GraphFilter { focus: Some((2025, 3)), ..Default::default() })));
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(text.contains("\"focus\""), "{text}");
    let (back, _) = crate::vault_state::parse::<VaultSettings>(text.as_bytes()).unwrap();
    assert_eq!(back.graph_filter.focus, Some((2025, 3)), "it comes back with the vault");
    assert!(event(&mut app, GraphClick::Filter(GraphFilter::default())));
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(!text.contains("graph_filter") && !text.contains("focus"), "the default is left out of the file: {text}");
}

// spec: LINK-040
#[test]
fn link_040_follow_the_open_note_is_the_vaults_choice_kept_in_its_settings_and_left_out_while_off() {
    let (mut app, d) = test_app("follow-settings");
    let event = |app: &mut crate::app::ShaleApp, c| graph_event(&mut app.vdata, false, &mut vec![], c);
    assert!(!app.vdata.settings.graph_follow, "off by default");
    assert!(event(&mut app, GraphClick::Follow(true)));
    assert!(!event(&mut app, GraphClick::Follow(true)), "no change, nothing to save");
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(text.contains("\"graph_follow\": true"), "{text}");
    let (back, _) = crate::vault_state::parse::<VaultSettings>(text.as_bytes()).unwrap();
    assert!(back.graph_follow, "it comes back with the vault");
    assert!(crate::graph::Prefs::of(&back, true).follow);
    assert!(event(&mut app, GraphClick::Follow(false)));
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(!text.contains("graph_follow"), "the default is left out of the file: {text}");
}

// spec: LINK-040
#[test]
fn link_040_the_note_open_in_the_focused_pane_is_remembered_for_the_graph_tab() {
    let (mut app, _d) = test_app("follow-open");
    assert_eq!(app.graphs.open, None);
    app.open(Path::new("Notes and links.md"), false);
    app.see_open_note();
    assert_eq!(app.graphs.open.as_deref(), Some(Path::new("Notes and links.md")));
    app.open(Path::new("Graph and backlinks.md"), true);
    app.see_open_note();
    assert_eq!(app.graphs.open.as_deref(), Some(Path::new("Graph and backlinks.md")), "another note, another tab: the graph follows the new one");
}
