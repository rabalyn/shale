//! Back and Forward of the graph views in the whole window (LINK-054): the clicks, the vault-wide list of notes left out, the views
//! side by side.

use super::graph_event;
use super::tests::test_app;
use super::ShaleApp;
use crate::graph::{GraphClick, GraphId};
use crate::vault_state::GraphFilter;

fn event(app: &mut ShaleApp, id: &GraphId, click: GraphClick) -> bool {
    graph_event(&mut app.graphs, id, &mut app.vdata, false, &mut vec![], click)
}

fn years(off: &[i32]) -> GraphFilter {
    GraphFilter { years_off: off.to_vec(), ..Default::default() }
}

// spec: LINK-054
#[test]
fn link_054_back_and_forward_walk_the_filter_and_the_notes_left_out_of_the_view_in_order() {
    let (mut app, _d) = test_app("graph-back");
    let main = GraphId::main();
    assert!(event(&mut app, &main, GraphClick::Filter(years(&[2023]))));
    assert!(event(&mut app, &main, GraphClick::LeaveOut("Start here.md".into())));
    assert!(event(&mut app, &main, GraphClick::Filter(GraphFilter { months_off: vec![6], ..years(&[2023]) })));
    // Back: the month, then the note left out, then the year
    assert!(event(&mut app, &main, GraphClick::Back));
    assert_eq!(app.graphs.global.look().filter.months_off, Vec::<u32>::new());
    assert_eq!(app.vdata.settings.graph_left_out, ["Start here.md"], "the note is still out");
    assert!(event(&mut app, &main, GraphClick::Back));
    assert!(app.vdata.settings.graph_left_out.is_empty(), "Back brings the note back");
    assert!(event(&mut app, &main, GraphClick::Back));
    assert!(app.graphs.global.look().filter.years_off.is_empty());
    assert!(!event(&mut app, &main, GraphClick::Back), "nothing is left");
    // Forward does it all again
    for _ in 0..3 {
        assert!(event(&mut app, &main, GraphClick::Forward));
    }
    assert_eq!(app.vdata.settings.graph_left_out, ["Start here.md"]);
    assert_eq!(app.graphs.global.look().filter.months_off, vec![6]);
    assert!(!event(&mut app, &main, GraphClick::Forward));
}

// spec: LINK-054
#[test]
fn link_054_bring_all_back_is_one_step_that_leaves_every_one_of_them_out_again() {
    let (mut app, _d) = test_app("graph-back-all");
    let main = GraphId::main();
    for key in ["a.md", "b.md"] {
        assert!(event(&mut app, &main, GraphClick::LeaveOut(key.into())));
    }
    assert!(event(&mut app, &main, GraphClick::BringAllBack));
    assert!(app.vdata.settings.graph_left_out.is_empty());
    assert!(event(&mut app, &main, GraphClick::Back));
    assert_eq!(app.vdata.settings.graph_left_out, ["a.md", "b.md"], "both are out again");
    assert!(event(&mut app, &main, GraphClick::Forward));
    assert!(app.vdata.settings.graph_left_out.is_empty());
}

// spec: LINK-054
#[test]
fn link_054_the_history_is_the_views_own_and_a_note_left_out_is_a_step_where_it_was_done() {
    let (mut app, _d) = test_app("graph-back-views");
    let (main, side) = (GraphId::main(), GraphId::side());
    assert!(event(&mut app, &main, GraphClick::Filter(years(&[2021]))));
    assert!(event(&mut app, &side, GraphClick::LeaveOut("a.md".into())));
    assert!(!event(&mut app, &side, GraphClick::Forward), "nothing was undone in the side panel");
    // the tab's Back undoes the tab's year, not the note the side panel left out
    assert!(event(&mut app, &main, GraphClick::Back));
    assert!(app.graphs.global.look().filter.years_off.is_empty());
    assert_eq!(app.vdata.settings.graph_left_out, ["a.md"]);
    assert!(!event(&mut app, &main, GraphClick::Back), "the tab has no step left");
    // the side panel's Back brings the note back, but a list that the tab changed meanwhile keeps the tab's note
    assert!(event(&mut app, &main, GraphClick::LeaveOut("b.md".into())));
    assert!(event(&mut app, &side, GraphClick::Back));
    assert_eq!(app.vdata.settings.graph_left_out, ["b.md"], "only the one note is toggled");
}

// spec: LINK-054
#[test]
fn link_054_back_saves_the_list_of_the_notes_left_out_with_the_vault_settings() {
    let (mut app, d) = test_app("graph-back-saved");
    let main = GraphId::main();
    let run = |app: &mut ShaleApp, click| graph_event(&mut app.graphs, &main, &mut app.vdata, true, &mut vec![], click);
    assert!(run(&mut app, GraphClick::LeaveOut("zz-left-out.md".into())));
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(text.contains("zz-left-out.md"), "saved with the step: {text}");
    assert!(run(&mut app, GraphClick::Back));
    let text = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&d)).unwrap();
    assert!(!text.contains("zz-left-out.md"), "the undone note is not in the file: {text}");
}
