//! The notes the graphs leave out, in the whole window (LINK-030): the list in the vault's settings, rename and move.

use super::tests::test_app;
use super::{graph_event, Action};
use crate::graph::{GraphClick, GraphId};
use crate::vault_state::VaultSettings;
use std::path::Path;

// spec: LINK-030
#[test]
fn link_030_a_click_in_the_graph_becomes_an_action_that_changes_the_list_of_the_vault_settings() {
    // a note to open still becomes an action, the three others change the list
    let (mut app, d) = test_app("lo-settings");
    let mut actions = vec![];
    assert!(!graph_event(&mut app.graphs, &GraphId::main(), &mut app.vdata, false, &mut actions, GraphClick::Open("A.md".into())));
    assert!(matches!(actions.first(), Some(Action::Open { .. })));
    let event = |app: &mut crate::app::ShaleApp, c| graph_event(&mut app.graphs, &GraphId::main(), &mut app.vdata, false, &mut vec![], c);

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
        graph_event(&mut app.graphs, &GraphId::main(), &mut app.vdata, false, &mut vec![], GraphClick::LeaveOut(key.into()));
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

// spec: LINK-031, LINK-070
#[test]
fn link_031_the_layout_is_the_views_own_not_the_vaults_and_a_change_is_marked_for_the_autosave() {
    use crate::graph::Layout;
    let (mut app, d) = test_app("layout-view");
    let event = |app: &mut crate::app::ShaleApp, c| graph_event(&mut app.graphs, &GraphId::main(), &mut app.vdata, false, &mut vec![], c);
    assert_eq!(app.graphs.global.look().layout(), Layout::Force, "the present layout is the default");
    assert!(event(&mut app, GraphClick::Layout(Layout::Rings)));
    assert!(!event(&mut app, GraphClick::Layout(Layout::Rings)), "no change, nothing to save");
    assert_eq!(app.graphs.global.look().layout(), Layout::Rings);
    assert_eq!(app.graphs.local.look().layout(), Layout::Force, "the side panel's view is not changed");
    assert!(app.graphs.due().is_none() || !app.persist_config, "the tests do not write: nothing is due");
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(!text.contains("graph_layout"), "the settings no longer hold it: {text}");
    assert!(event(&mut app, GraphClick::Layout(Layout::Force)));
}

// spec: LINK-034, LINK-070
#[test]
fn link_034_the_filter_is_the_views_own_but_for_the_four_numbers_which_are_the_vaults() {
    use crate::vault_state::GraphFilter;
    let (mut app, d) = test_app("filter-view");
    let event = |app: &mut crate::app::ShaleApp, c| graph_event(&mut app.graphs, &GraphId::main(), &mut app.vdata, false, &mut vec![], c);
    assert!(app.graphs.global.look().filter.is_default(), "a year that appears later is on");
    let new = GraphFilter { years_off: vec![2023, 2021], months_off: vec![6], limit_over: 5000, ..Default::default() };
    assert!(event(&mut app, GraphClick::Filter(new.clone())));
    assert!(!event(&mut app, GraphClick::Filter(new)), "no change, nothing to save");
    let f = app.graphs.global.look().filter;
    assert_eq!(f.years_off, vec![2021, 2023], "the years are sorted");
    assert_eq!(app.vdata.settings.graph_filter.limit_over, 1000, "the numbers are the vault's, clamped, in the settings");
    assert!(app.vdata.settings.graph_filter.years_off.is_empty(), "and the years are not");
    assert!(app.graphs.local.look().filter.is_default(), "the side panel's view keeps its own");
    app.vdata.save().unwrap();
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(!text.contains("years_off") && !text.contains("2023"), "the settings no longer hold the years: {text}");
    assert!(event(&mut app, GraphClick::Filter(GraphFilter::default())), "the numbers back to the default are a change of the settings");
    assert!(app.graphs.global.look().filter.is_default());
}

// spec: LINK-039, LINK-070
#[test]
fn link_039_the_month_the_graph_is_focused_on_is_part_of_the_views_filter() {
    use crate::vault_state::GraphFilter;
    let (mut app, _d) = test_app("filter-focus");
    let event = |app: &mut crate::app::ShaleApp, c| graph_event(&mut app.graphs, &GraphId::main(), &mut app.vdata, false, &mut vec![], c);
    assert_eq!(app.graphs.global.look().filter.focus, None);
    let focused = GraphFilter { focus: Some((2025, 3)), ..Default::default() };
    assert!(event(&mut app, GraphClick::Filter(focused.clone())));
    assert!(!event(&mut app, GraphClick::Filter(focused)), "no change, nothing to save");
    assert!(!event(&mut app, GraphClick::Filter(GraphFilter { focus: Some((2025, 3)), months_off: vec![13], ..Default::default() })), "a month that does not exist is dropped: still the same filter");
    assert!(event(&mut app, GraphClick::Filter(GraphFilter { focus: Some((2025, 14)), ..Default::default() })), "a month that does not exist is no month: the filter is the default again");
    assert!(app.graphs.global.look().filter.is_default());
    assert!(event(&mut app, GraphClick::Filter(GraphFilter { focus: Some((2025, 3)), ..Default::default() })));
    assert_eq!(app.graphs.global.look().filter.focus, Some((2025, 3)));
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
