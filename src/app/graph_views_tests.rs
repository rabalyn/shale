//! Graph views in the whole window (LINK-070 to LINK-047): new views and their tabs, pull and push, the save key, the history and the
//! migration of the old settings.

use super::tests::test_app;
use super::{graph_event, Modal, SettingsTab, ShaleApp, View};
use crate::graph::colours::Mode;
use crate::graph::{GraphClick, GraphId, Layout};
use crate::vault_state::{GraphFilter, VaultSettings};
use std::time::Duration;

/// The window with the graph views written to its vault (the tests do not write by themselves).
fn writing(tag: &str) -> (ShaleApp, test_dir::TestDir) {
    let (mut app, d) = test_app(tag);
    app.persist_config = true;
    let root = app.vdata.root.clone();
    let (_, problems) = app.graphs.open_vault(&root, true, &mut app.vdata.settings);
    assert!(problems.is_empty(), "{problems:?}");
    (app, d)
}

fn event(app: &mut ShaleApp, id: &GraphId, click: GraphClick) -> bool {
    graph_event(&mut app.graphs, id, &mut app.vdata, false, &mut vec![], click)
}

fn graph_file(app: &ShaleApp, id: &GraphId) -> std::path::PathBuf {
    app.vdata.root.join(".shale").join("graphs").join(format!("{}.json", id.as_str()))
}

// spec: LINK-070
#[test]
fn link_070_new_graph_view_opens_a_tab_named_graph_2_and_closing_it_keeps_the_saved_file() {
    let (mut app, _d) = writing("graph-new");
    app.show_view(View::graph(), false);
    app.new_graph_view();
    let tab = app.tabbar.active;
    let View::Graph(id) = app.tabbar.tabs[tab].view.clone() else { panic!("a graph tab") };
    assert!(!id.is_main());
    assert_eq!(app.tab_title(&View::Graph(id.clone())), "Graph 2", "the tab is titled by the name of the view");
    assert_eq!(app.tab_title(&View::graph()), "Graph");
    app.new_graph_view();
    let View::Graph(third) = app.tabbar.tabs[app.tabbar.active].view.clone() else { panic!("a graph tab") };
    assert_eq!(app.tab_title(&View::Graph(third)), "Graph 3");
    // renamed: the title follows
    app.graphs.view_mut(&id).unwrap().name = "Rings of 2025".into();
    assert!(event(&mut app, &id, GraphClick::Renamed));
    assert_eq!(app.tab_title(&View::Graph(id.clone())), "Rings of 2025");
    // closing the tab writes the view, drops it from memory and keeps the file
    app.close_tab(tab);
    assert!(app.graphs.view(&id).is_none(), "gone from memory");
    assert!(graph_file(&app, &id).exists(), "the file stays");
    app.graphs.refresh_saved();
    assert!(app.graphs.saved.iter().any(|e| e.id == id && e.name == "Rings of 2025"), "and the Open menu lists it");
    // opened again from the Open menu: read from its file
    let mut actions = vec![];
    graph_event(&mut app.graphs, &GraphId::main(), &mut app.vdata, false, &mut actions, GraphClick::OpenSaved(id.clone()));
    assert!(app.graphs.view(&id).is_some_and(|v| v.title() == "Rings of 2025"));
    assert!(matches!(actions.first(), Some(super::Action::ShowView(View::Graph(i))) if *i == id));
}

// spec: LINK-070
#[test]
fn link_070_a_click_changes_the_view_it_came_from_and_no_other() {
    let (mut app, _d) = test_app("graph-own");
    let other = app.graphs.create();
    assert!(event(&mut app, &other, GraphClick::Layout(Layout::Rings)));
    assert!(event(&mut app, &other, GraphClick::Follow(true)));
    assert_eq!(app.graphs.view(&other).unwrap().look().layout(), Layout::Rings);
    assert_eq!((app.graphs.global.look().layout(), app.graphs.global.look().follow), (Layout::Force, false));
    assert_eq!(app.graphs.local.look().layout(), Layout::Force);
}

// spec: LINK-071
#[test]
fn link_071_pull_and_push_between_the_tab_and_the_side_panel() {
    let (mut app, _d) = test_app("graph-sync");
    let (main, side) = (GraphId::main(), GraphId::side());
    event(&mut app, &main, GraphClick::Layout(Layout::Rings));
    event(&mut app, &main, GraphClick::Filter(GraphFilter { years_off: vec![2021], ..Default::default() }));
    assert!(event(&mut app, &side, GraphClick::Pull(main.clone())), "the side panel pulls the tab's layout and filter");
    assert_eq!(app.graphs.local.look().layout(), Layout::Rings);
    assert_eq!(app.graphs.local.look().filter.years_off, vec![2021]);
    event(&mut app, &main, GraphClick::Filter(GraphFilter::default()));
    assert!(event(&mut app, &main, GraphClick::Push(side.clone())), "the tab pushes its filter to the side panel");
    assert!(app.graphs.local.look().filter.years_off.is_empty());
    assert!(!event(&mut app, &main, GraphClick::Push(side)), "nothing differs: nothing changes");
}

// spec: LINK-072
#[test]
fn link_072_the_save_key_writes_the_open_graph_view_at_once_and_a_change_waits_for_its_time() {
    let (mut app, _d) = writing("graph-save");
    app.show_view(View::graph(), false);
    let main = GraphId::main();
    assert!(app.graphs.due().is_none(), "nothing changed: nothing is due");
    event(&mut app, &main, GraphClick::Layout(Layout::Rings));
    assert!(app.graphs.due().is_some(), "a change is due");
    assert!(app.graphs.tick(crate::git::TreeGuard::shared_test(), crate::scheduler::now(), 10).is_empty());
    assert!(!graph_file(&app, &main).exists(), "not before its time");
    app.save_graph_view();
    assert!(graph_file(&app, &main).exists(), "the save key writes at once");
    assert!(app.graphs.due().is_none());
    // a second change is written by the tick, after its time
    event(&mut app, &main, GraphClick::Filter(GraphFilter { months_off: vec![2], ..Default::default() }));
    let later = crate::scheduler::now() + Duration::from_secs(3);
    assert!(app.graphs.tick(crate::git::TreeGuard::shared_test(), later, 20).is_empty());
    assert!(app.graphs.due().is_none(), "written");
    let text = std::fs::read_to_string(graph_file(&app, &main)).unwrap();
    assert!(text.contains("\"rings\"") && text.contains("history"), "{text}");
}

// spec: LINK-045
#[test]
fn link_045_restoring_a_version_puts_it_into_the_view_and_the_replaced_state_into_the_history() {
    let (mut app, _d) = writing("graph-history");
    let main = GraphId::main();
    event(&mut app, &main, GraphClick::Layout(Layout::Rings));
    app.graphs.save_now(&main);
    event(&mut app, &main, GraphClick::Follow(true));
    app.graphs.save_now(&main);
    assert_eq!(app.graphs.global.look().layout(), Layout::Rings);
    let history = app.graphs.view(&main).unwrap().look();
    assert!(history.follow);
    // version 0 is the state before the last save: rings, no follow
    assert!(event(&mut app, &main, GraphClick::Restore(0)));
    assert!(!app.graphs.global.look().follow, "the version is in the view");
    assert!(!event(&mut app, &main, GraphClick::Restore(9)), "no such version");
    app.graphs.save_now(&main);
    let text = std::fs::read_to_string(graph_file(&app, &main)).unwrap();
    assert!(text.matches("\"at\"").count() >= 3, "the replaced state is in the history: {text}");
}

// spec: LINK-047
#[test]
fn link_047_opening_a_vault_with_the_old_keys_moves_them_into_the_graph_view() {
    let (mut app, d) = test_app("graph-migrate");
    let old = VaultSettings { graph_layout: "rings".into(), graph_follow: true, ..Default::default() };
    crate::vault_state::save(&crate::vault_state::VaultData::settings_path(&d), &old, true).unwrap();
    app.open_vault(&d);
    assert_eq!((app.graphs.global.look().layout(), app.graphs.global.look().follow), (Layout::Rings, true));
    assert!(app.vdata.settings.graph_layout.is_empty() && !app.vdata.settings.graph_follow, "reset in the settings in memory");
    assert_eq!(app.graphs.local.look().layout(), Layout::Force);
}

// spec: LINK-051
#[test]
fn link_051_the_colour_mode_is_the_views_own_saved_in_its_file_and_not_copied_by_pull_and_push() {
    let (mut app, _d) = writing("graph-colours");
    let (main, side) = (GraphId::main(), GraphId::side());
    assert!(event(&mut app, &main, GraphClick::Colours(Mode::Age)));
    assert!(!event(&mut app, &main, GraphClick::Colours(Mode::Age)), "no change, nothing to save");
    assert_eq!((app.graphs.global.look().colours(), app.graphs.local.look().colours()), (Mode::Age, Mode::Off), "only the view the click came from");
    event(&mut app, &main, GraphClick::Layout(Layout::Rings));
    assert!(event(&mut app, &side, GraphClick::Pull(main.clone())), "the layout comes with a pull");
    assert_eq!((app.graphs.local.look().layout(), app.graphs.local.look().colours()), (Layout::Rings, Mode::Off), "the colours do not");
    event(&mut app, &side, GraphClick::Colours(Mode::Type));
    event(&mut app, &main, GraphClick::Layout(Layout::Force));
    event(&mut app, &main, GraphClick::Push(side.clone()));
    assert_eq!((app.graphs.local.look().layout(), app.graphs.local.look().colours()), (Layout::Force, Mode::Type), "a push leaves the colours of the other view");
    assert_eq!(app.graphs.global.look().colours(), Mode::Age);
    // saved with the view, and back with its file
    assert!(app.graphs.save_now(&main).is_none());
    let text = std::fs::read_to_string(graph_file(&app, &main)).unwrap();
    assert!(text.contains("\"colours\": \"age\"") || text.contains("\"colours\":\"age\""), "{text}");
    let mut again = crate::graph::GraphView::with_id(main.clone(), false);
    let store = crate::graph::views::Store { root: app.vdata.root.clone(), write: false };
    let (file, bytes) = store.load_raw(&main).unwrap();
    again.apply_file(file, bytes);
    assert_eq!(again.colour_mode(), Mode::Age);
}

// spec: LINK-053
#[test]
fn link_053_the_three_dots_become_the_action_that_opens_settings_on_the_graph_tab() {
    let (mut app, _d) = test_app("graph-dots");
    let mut actions = vec![];
    assert!(!graph_event(&mut app.graphs, &GraphId::main(), &mut app.vdata, false, &mut actions, GraphClick::Settings));
    assert!(matches!(actions.as_slice(), [super::Action::OpenGraphSettings]), "an action, no change of the view");
    app.ctx = Some(eframe::egui::Context::default());
    app.actions = actions;
    app.process_actions();
    assert!(matches!(&app.modal, Some(Modal::Settings { tab: SettingsTab::Graph, .. })), "Settings is open on the Graph tab");
}

// spec: SYNC-146, LINK-072
#[test]
fn sync_146_a_graph_view_that_is_due_is_not_written_while_another_job_has_the_lock_and_is_written_once_when_it_is_let_go() {
    let (mut app, _d) = writing("graph-busy-tick");
    app.graphs.set_tree(app.sync.tree.clone());
    // a window that its jobs can wake: the lock keeps a wake for the release
    app.ctx = Some(eframe::egui::Context::default());
    app.show_view(View::graph(), false);
    let main = GraphId::main();
    event(&mut app, &main, GraphClick::Layout(Layout::Rings));
    crate::scheduler::advance(Duration::from_secs(3));
    let other = app.sync.tree.try_hold().expect("the lock is free");
    // the break: in `graphs_tick` call `self.graphs.tick` without the lock
    app.graphs_tick();
    assert!(!graph_file(&app, &main).exists(), "nothing was written while the other job had the lock");
    assert!(app.graphs.is_due(crate::scheduler::now()), "the change is still due");
    assert!(app.graphs.due().is_none(), "but no frame is asked for at its time: no loop of repaints");
    assert!(app.sync.tree.wakes_on_release(), "the release will wake the window");
    drop(other);
    app.graphs_tick();
    assert!(graph_file(&app, &main).exists(), "written when the lock was let go");
    assert!(!app.graphs.is_due(crate::scheduler::now()) && app.graphs.due().is_none());
    assert_eq!(app.sync.tree.waits_here(), 0, "the window waited for nobody");
}

// spec: SYNC-146, LINK-072
#[test]
fn sync_146_the_save_key_on_a_busy_lock_writes_nothing_tells_so_and_keeps_the_change_marked() {
    let (mut app, _d) = writing("graph-busy-key");
    app.graphs.set_tree(app.sync.tree.clone());
    app.show_view(View::graph(), false);
    let main = GraphId::main();
    event(&mut app, &main, GraphClick::Layout(Layout::Rings));
    let other = app.sync.tree.try_hold().expect("the lock is free");
    app.toasts.clear();
    app.save_graph_view();
    assert!(!graph_file(&app, &main).exists());
    assert!(app.toasts.iter().any(|(t, _)| t.contains("in use")), "{:?}", app.toasts);
    assert!(app.graphs.due().is_some(), "the change is still marked");
    drop(other);
    app.save_graph_view();
    assert!(graph_file(&app, &main).exists(), "written when the lock is free");
}

// spec: LINK-046, LINK-072, DATA-032
#[test]
fn data_032_a_graph_view_that_was_changed_elsewhere_is_saved_and_the_other_version_is_told_as_a_kept_copy() {
    let (mut app, _d) = writing("graph-kept");
    let main = GraphId::main();
    let file = graph_file(&app, &main);
    assert!(event(&mut app, &main, GraphClick::Layout(Layout::Rings)));
    assert!(app.graphs.save_now(&main).is_none(), "nothing to tell: the file is as it was written");
    let copies = || std::fs::read_dir(file.parent().unwrap()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".conflict-")).count();
    assert_eq!(copies(), 0);
    // a sync brings another version of the file; the Save key writes this view, and the person is told where the other one is
    std::fs::write(&file, r#"{"name": "From a sync"}"#).unwrap();
    assert!(event(&mut app, &main, GraphClick::Follow(true)));
    // the break: in `GraphView::write` answer `None` for `said` (the copy is made, the person is not told)
    let told = app.graphs.save_now(&main).expect("the kept copy is told");
    assert!(told.contains(".conflict-") && told.contains("changed elsewhere"), "{told}");
    assert_eq!(copies(), 1);
    assert!(std::fs::read_to_string(&file).unwrap().contains("\"follow\": true"), "this view is the file");
    // the frame step tells it too, and the save is counted as done (the Open menu is read again)
    std::fs::write(&file, r#"{"name": "From a sync again"}"#).unwrap();
    assert!(event(&mut app, &main, GraphClick::Follow(false)));
    let problems = app.graphs.tick(crate::git::TreeGuard::shared_test(), crate::scheduler::now() + Duration::from_secs(60), crate::scheduler::unix_now());
    assert!(problems.len() == 1 && problems[0].contains(".conflict-"), "{problems:?}");
    assert_eq!(copies(), 2);
    // closing the vault tells it too
    std::fs::write(&file, r#"{"name": "And once more"}"#).unwrap();
    assert!(event(&mut app, &main, GraphClick::Follow(true)));
    let (problems, failed) = app.graphs.flush_all(crate::git::TreeGuard::shared_test());
    assert!(failed.is_empty(), "{failed:?}");
    assert!(problems.len() == 1 && problems[0].contains(".conflict-"), "{problems:?}");
    assert_eq!(copies(), 3);
    // the Save now button of the menu tells it as a toast too
    std::fs::write(&file, r#"{"name": "Before the click"}"#).unwrap();
    assert!(event(&mut app, &main, GraphClick::Follow(false)));
    let mut actions = vec![];
    // the break: in `graph_event` log the told text for `SaveNow` and push no `Action::Toast`
    graph_event(&mut app.graphs, &main, &mut app.vdata, false, &mut actions, GraphClick::SaveNow);
    assert!(matches!(actions.as_slice(), [super::Action::Toast(t)] if t.contains(".conflict-")), "a toast with the kept copy");
    assert_eq!(copies(), 4);
    // a file of a newer Shale is told as a problem, in words, and is not touched
    let newer = r#"{"version": 9, "name": "Future"}"#;
    std::fs::write(&file, newer).unwrap();
    assert!(event(&mut app, &main, GraphClick::Follow(true)));
    let told = app.graphs.save_now(&main).expect("told");
    assert!(told.contains("newer version of Shale"), "{told}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), newer);
    assert_eq!(copies(), 4);
}

/// The files below the recovery folder of the window called `name`, with their text.
fn recovered(app: &ShaleApp, name: &str) -> Vec<String> {
    let mut found = vec![];
    let mut stack = vec![app.recovery.root.clone()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else if e.file_name().to_string_lossy() == name {
                found.push(std::fs::read_to_string(e.path()).unwrap());
            }
        }
    }
    found
}

// spec: SYNC-146, VAULT-037
#[test]
fn sync_146_leaving_with_nothing_unsaved_asks_for_no_lock_while_another_job_holds_it() {
    let (mut app, _d) = writing("graph-leave-clean");
    app.graphs.set_tree(app.sync.tree.clone());
    let left = app.sync.tree.clone();
    let other = left.try_hold().expect("the lock is free");
    let takes = left.takes();
    // the break: in `drop_vault_state` take the lock (`hold_for`) before `has_unsaved` is asked
    assert!(!app.graphs_wait_for_lock(), "nothing unsaved: the leave is not put off");
    app.drop_vault_state();
    assert_eq!((left.waits_here(), left.takes()), (0, takes), "the lock of the vault that was left was not asked for");
    drop(other);
}

// spec: SYNC-146, VAULT-037
#[test]
fn sync_146_leaving_with_an_unsaved_view_is_put_off_while_another_job_holds_the_lock_and_done_after_its_release() {
    let (mut app, _d) = writing("graph-leave-wait");
    app.graphs.set_tree(app.sync.tree.clone());
    app.show_view(View::graph(), false);
    let main = GraphId::main();
    event(&mut app, &main, GraphClick::Layout(Layout::Rings));
    let file = graph_file(&app, &main);
    let left = app.sync.tree.clone();
    let other = left.try_hold().expect("the lock is free");
    // the break: leave out `graphs_wait_for_lock` in `leave_blocked`
    assert!(app.graphs_wait_for_lock());
    assert!(!app.leave_ready(&super::vault_close::Leave::Start), "put off");
    assert!(app.pending_leave.is_some() && !file.exists(), "it waits, as for a sync, and nothing was written");
    app.vault_leave_step(std::time::Instant::now());
    assert!(app.pending_leave.is_some(), "still waiting while the lock is held");
    drop(other);
    app.vault_leave_step(std::time::Instant::now());
    assert!(app.pending_leave.is_none() && app.vault.is_none(), "the vault was left after the release");
    assert!(file.exists(), "and the view was written");
    assert_eq!(left.waits_here(), 0, "without a wait on the window's thread");
}

// spec: SYNC-146, DATA-011
#[test]
fn sync_146_the_last_net_puts_an_unsaved_view_into_the_recovery_folder_when_the_lock_is_held_and_tells_where() {
    let (mut app, _d) = writing("graph-leave-net");
    app.graphs.set_tree(app.sync.tree.clone());
    let main = GraphId::main();
    event(&mut app, &main, GraphClick::Layout(Layout::Rings));
    let file = graph_file(&app, &main);
    let left = app.sync.tree.clone();
    let other = left.try_hold().expect("the lock is free");
    app.toasts.clear();
    // the break: in `save_changed_graph_views` answer `(vec![], true)` when `try_hold` gives none (the view is dropped, not kept)
    app.drop_vault_state();
    assert!(!file.exists(), "nothing was written into the vault");
    let kept = recovered(&app, "main.json");
    assert!(kept.len() == 1 && kept[0].contains("rings"), "{kept:?}");
    // the message names the view by its shown name and gives the full path of the file, and says why it is not in the vault
    let title = app.graphs.view(&main).unwrap().title().to_string();
    let path = app.recovery.root.clone();
    assert!(app.toasts.iter().any(|(t, _)| t.contains(&format!("“{title}”")) && t.contains(&path.display().to_string()) && t.contains("main.json") && t.contains("files were in use")), "{:?}", app.toasts);
    assert_eq!(left.waits_here(), 0, "no wait");
    drop(other);
}
