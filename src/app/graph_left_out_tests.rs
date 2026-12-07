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
