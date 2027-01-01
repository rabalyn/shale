//! The tree of EXT-122 as a whole: from notes in a vault through the cache to the model (counters, no clock), and the widget with its keys,
//! its clicks, its folds and its scroll in a bare window (the made-up source and Zammad's manifest are in `addon_ui::tests`).

#![cfg(test)]

use super::draw::{branch_cols, item_cols, row_h, show, Choice, Params, TreeUi};
use super::item::{Item, StateType};
use super::model::{self, tests::item, Child, Counts};
use crate::addon_ui::family_notes::{items, list, Cache, Scope};
use crate::addons::layout_note::{zammad_layout, Families};
use crate::extension::accounts::model::Account;
use crate::extension::services::folders::AccountFolders;
use crate::vault::Vault;
use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Vec2};
use serde_json::Map;
use shale_source_protocol::{NoteLayout, ViewDecl};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

fn account(id: &str, name: &str) -> Account {
    Account { id: id.into(), name: name.into(), url: String::new(), folder: String::new(), sync_on_start: true, sync_hours: 1, values: Map::new() }
}

/// The ticket layout of the tests with a view like Zammad's (the real manifest's is in `zammad_manifest_layout`).
fn viewed() -> NoteLayout {
    let mut l = zammad_layout();
    l.view = Some(ViewDecl { group_key: "group".into(), group_separator: Some("::".into()), date_key: Some("created".into()), state_key: Some("state".into()), state_type_key: Some("zammad-state-type".into()), ..ViewDecl::default() });
    l
}

/// The layout of the tickets as the manifest of the Zammad add-on declares it, with its `view`.
fn zammad_manifest_layout() -> NoteLayout {
    let m: shale_source_protocol::Manifest = toml::from_str(shale_addon_zammad::MANIFEST).expect("the manifest of the Zammad add-on");
    m.note_layout.expect("the ticket layout")
}

fn ticket_text(id: u64, group: &str, created: &str, state: &str, ty: &str, title: &str) -> String {
    format!("---\nzammad-account: Work\nzammad-id: {id}\ngroup: {group}\ncreated: {created}\nstate: {state}\nzammad-state-type: {ty}\n---\n# {title}\n")
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

struct Place {
    families: Families,
    folders: Arc<AccountFolders>,
    accounts: Vec<Account>,
}

impl Place {
    fn new(layout: NoteLayout) -> Place {
        Place { families: Families::new(vec![layout]).unwrap(), folders: AccountFolders::new("Zammad"), accounts: vec![account("Work", "Support")] }
    }

    fn scope(&self) -> Scope<'_> {
        Scope { addon: "zammad", families: &self.families, folders: &self.folders, accounts: &self.accounts, addons_folder: "addons" }
    }
}

fn labels(t: &model::Tree, of: Option<usize>) -> Vec<String> {
    let list: Vec<usize> = match of {
        None => t.roots.clone(),
        Some(b) => t.branches[b].children.iter().filter_map(|c| if let Child::Branch(x) = c { Some(*x) } else { None }).collect(),
    };
    list.into_iter().map(|b| t.branches[b].label.clone()).collect()
}

// spec: EXT-122
#[test]
fn ext_122_the_view_of_zammads_manifest_makes_groups_months_and_counts_of_ticket_notes() {
    let d = test_dir::TestDir::new("ext-122-zammad");
    let base = "addons/Zammad";
    write(&d, &format!("{base}/2026/11/a.md"), &ticket_text(1, "Support::Level 1", "2026-11-12T12:00:00.000Z", "open", "open", "Printer"));
    write(&d, &format!("{base}/2026/11/b.md"), &ticket_text(2, "Support::Level 1", "2026-11-13T12:00:00.000Z", "pending reminder", "pending", "Scanner"));
    write(&d, &format!("{base}/2026/05/c.md"), &ticket_text(3, "Support::Level 1", "2026-05-13T12:00:00.000Z", "closed", "closed", "Old"));
    write(&d, &format!("{base}/2026/11/d.md"), &ticket_text(4, "Support", "2026-11-14T12:00:00Z", "new", "open", "Direct"));
    write(&d, &format!("{base}/2026/11/e.md"), &ticket_text(5, "", "soon", "new", "", "Odd"));
    write(&d, &format!("{base}/2026/11/f.md"), "---\nzammad-account: Work\nzammad-id: 6\ngroup: Support::Level 1\n---\n# Old note without the new keys\n");
    let v = Vault::open(&d).unwrap();
    let place = Place::new(zammad_manifest_layout());
    let layout = zammad_manifest_layout();
    assert!(layout.view.is_some());
    let (items, _) = items(&mut Cache::default(), &v, &place.scope(), &layout);
    assert_eq!(items.len(), 6);
    let t = model::build(&items);
    assert_eq!(labels(&t, None), ["Support"], "the account by its name");
    assert_eq!(labels(&t, Some(0)), ["Support", "No group"]);
    let support = t.branches[0].children.iter().find_map(|c| if let Child::Branch(b) = c { Some(*b).filter(|b| t.branches[*b].label == "Support") } else { None }).unwrap();
    assert_eq!(labels(&t, Some(support)), ["Level 1", "2026"], "the subgroup before the years of the group itself");
    let level1 = t.branches[support].children.iter().find_map(|c| if let Child::Branch(b) = c { Some(*b).filter(|b| t.branches[*b].label == "Level 1") } else { None }).unwrap();
    assert_eq!(labels(&t, Some(level1)), ["2026", "No date"], "the ticket without the new keys has no date");
    let counts = |b: usize| t.branches[b].counts;
    assert_eq!(counts(level1), Counts { open: 1, total: 4 });
    assert_eq!(counts(support), Counts { open: 2, total: 5 });
    assert_eq!(counts(0), Counts { open: 2, total: 6 }, "the unknown type is in the total only");
    let y2026 = t.branches[level1].children.iter().find_map(|c| if let Child::Branch(b) = c { Some(*b).filter(|b| t.branches[*b].label == "2026") } else { None }).unwrap();
    assert_eq!(labels(&t, Some(y2026)), ["November", "May"]);
}

// spec: EXT-122
#[test]
fn ext_122_twenty_thousand_notes_are_parsed_once_a_second_frame_parses_nothing_and_a_changed_note_parses_one() {
    const N: usize = 20_000;
    let d = test_dir::TestDir::new("ext-122-big");
    for i in 0..N {
        let (month, day) = (1 + i % 12, 1 + i % 27);
        let group = format!("Group {}::Sub {}", i % 40, i % 3);
        let ty = ["open", "pending", "closed"][i % 3];
        write(&d, &format!("addons/Zammad/{}/t{i}.md", i % 50), &ticket_text(i as u64, &group, &format!("2026-{month:02}-{day:02}T12:00:00Z"), ty, ty, &format!("Ticket {i}")));
    }
    let mut v = Vault::open(&d).unwrap();
    let place = Place::new(viewed());
    let layout = viewed();
    let mut cache = Cache::default();
    let (first, rev) = items(&mut cache, &v, &place.scope(), &layout);
    assert_eq!((first.len(), cache.parsed), (N, N), "every note was parsed once");
    // a second frame: nothing is parsed, the same items are handed out
    let (again, rev_again) = items(&mut cache, &v, &place.scope(), &layout);
    assert_eq!(cache.parsed, N);
    assert!(Arc::ptr_eq(&first, &again) && rev == rev_again);
    // a scan that finds nothing new does not parse
    v.rescan();
    items(&mut cache, &v, &place.scope(), &layout);
    assert_eq!(cache.parsed, N, "a note that did not change is not parsed again");
    // one note changed: one parse
    write(&d, "addons/Zammad/7/t7.md", &ticket_text(7, "Other", "2025-01-02T12:00:00Z", "closed", "closed", "Ticket 7 renamed"));
    v.rescan();
    let (after, rev_after) = items(&mut cache, &v, &place.scope(), &layout);
    assert_eq!(cache.parsed, N + 1, "one changed note, one parse");
    assert_ne!(rev, rev_after);
    let changed = after.iter().find(|i| i.title == "Ticket 7 renamed").expect("the changed note");
    assert_eq!((changed.fields.group.clone(), changed.fields.state_type), (vec!["Other".to_string()], StateType::Closed));
    assert_eq!(after.len(), N);
    // the tree of all of them: counts add up
    let t = model::build(&after);
    let total: usize = t.roots.iter().map(|&r| t.branches[r].counts.total).sum();
    assert_eq!(total, N);
    // the list of EXT-119 is the same notes, cut by the caller and not by the tree
    assert_eq!(list(&mut cache, &v, &place.scope(), &layout).len(), N);
    assert_eq!(cache.parsed, N + 1);
}

// spec: EXT-122
#[test]
fn ext_122_a_family_without_a_view_makes_no_items() {
    let d = test_dir::TestDir::new("ext-122-noview");
    write(&d, "addons/Zammad/a.md", &ticket_text(1, "G", "2026-11-12T12:00:00Z", "open", "open", "A"));
    let v = Vault::open(&d).unwrap();
    let layout = zammad_layout();
    let place = Place::new(layout.clone());
    let mut cache = Cache::default();
    let (made, _) = items(&mut cache, &v, &place.scope(), &layout);
    assert!(made.is_empty());
    assert_eq!(list(&mut cache, &v, &place.scope(), &layout).len(), 1, "the list is as before");
}

// ---------------------------------------------------------------- the widget

struct Rig {
    ctx: egui::Context,
    st: TreeUi,
    store: BTreeMap<String, Vec<String>>,
    items: Arc<Vec<Item>>,
    revision: u64,
    words: String,
    vault: u64,
    t: f64,
    top: Pos2,
    /// A text field above the tree, with this text.
    field: Option<String>,
    /// The id of the tree's focus and the text painted in the last frame.
    id: egui::Id,
    texts: Vec<(String, f32)>,
}

fn collect(shape: &egui::Shape, out: &mut Vec<(String, f32)>) {
    match shape {
        egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.galley.size().x)),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
        _ => {}
    }
}

fn field_id() -> egui::Id {
    egui::Id::NULL.with("field")
}

fn press(key: Key) -> Vec<Event> {
    vec![Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE }, Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers: Modifiers::NONE }]
}

impl Rig {
    fn new(items: Vec<Item>) -> Rig {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut r = Rig { ctx, st: TreeUi::default(), store: BTreeMap::new(), items: Arc::new(items), revision: 1, words: String::new(), vault: 1, t: 0.0, top: Pos2::ZERO, field: None, id: egui::Id::NULL, texts: Vec::new() };
        r.frames(3);
        r
    }

    fn frame(&mut self, events: Vec<Event>) -> Option<Choice> {
        self.t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))), time: Some(self.t), events, ..Default::default() };
        let ctx = self.ctx.clone();
        let mut chosen = None;
        let mut out = ctx.run_ui(raw, |ui| {
            if let Some(text) = self.field.as_mut() {
                ui.add(egui::TextEdit::singleline(text).id(field_id()));
            }
            self.top = ui.available_rect_before_wrap().min;
            self.id = ui.make_persistent_id(("addon-tree", "zammad/ticket"));
            let params = Params {
                salt: "zammad/ticket",
                items: &self.items,
                revision: self.revision,
                words: &self.words,
                typed: true,
                vault: self.vault,
                today: (2026, 12, 7),
                family: "ticket",
                addon: "Zammad",
                empty: "No tickets yet.",
                can_clear: false,
            };
            chosen = show(ui, &mut self.st, &params, &mut self.store).or(chosen.take());
        });
        out.textures_delta.clear();
        self.texts.clear();
        out.shapes.iter().for_each(|c| collect(&c.shape, &mut self.texts));
        chosen
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame(vec![]);
        }
    }

    fn at(&self, row: usize) -> Pos2 {
        self.top + Vec2::new(60.0, row as f32 * row_h() + row_h() / 2.0 - self.st_offset())
    }

    fn st_offset(&self) -> f32 {
        0.0
    }

    /// Click the row; the choice of the frame the click completed in.
    fn click(&mut self, row: usize, button: PointerButton, modifiers: Modifiers) -> Option<Choice> {
        let p = self.at(row);
        self.frame(vec![Event::ModifiersChanged(modifiers), Event::PointerMoved(p)]);
        self.frame(vec![Event::PointerButton { pos: p, button, pressed: true, modifiers }]);
        let chosen = self.frame(vec![Event::PointerButton { pos: p, button, pressed: false, modifiers }]);
        self.frames(2);
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        chosen
    }

    fn key(&mut self, key: Key) -> Option<Choice> {
        let chosen = self.frame(press(key));
        self.frames(2);
        chosen
    }
}

/// One account `A`, one group `G` with `n` items of the one month, newest first by their number.
fn many(n: usize) -> Vec<Item> {
    (0..n).map(|i| item("A", &["G"], Some((2026, 11, 1 + (i % 27) as u32)), StateType::Open, &format!("Ticket {i}"))).collect()
}

fn plain() -> Modifiers {
    Modifiers::NONE
}

// spec: EXT-122
#[test]
fn ext_122_only_the_rows_in_view_are_drawn_and_a_frame_with_nothing_new_builds_nothing() {
    let mut r = Rig::new(many(20_000));
    assert_eq!(r.st.builds, 1, "built once, over several frames");
    // account, group; a click on the group opens it: 20 000 items below, a window of 300 points
    r.click(1, PointerButton::Primary, plain());
    r.frames(5);
    assert_eq!(r.st.builds, 1, "a fold builds no tree");
    assert!(r.st.drawn >= 8 && r.st.drawn < 40, "{} rows drawn of 20 000", r.st.drawn);
}

// spec: EXT-122
#[test]
fn ext_122_a_click_on_a_branch_folds_it_and_the_choice_is_kept_in_the_vault_state() {
    let items = vec![item("A", &["G"], Some((2026, 11, 5)), StateType::Open, "One"), item("A", &["G"], Some((2025, 1, 5)), StateType::Open, "Two")];
    let mut r = Rig::new(items.clone());
    assert!(r.store.is_empty(), "nothing is saved before the person chooses");
    assert_eq!(r.st.row_count(), 2, "the account is open, the group closed");
    r.click(1, PointerButton::Primary, plain());
    assert_eq!(r.st.row_count(), 6, "the group opens: its newest year and that year's newest month are open (G, 2026, November, One, 2025)");
    assert_eq!(r.store.len(), 1);
    let saved = r.store["zammad/ticket"].clone();
    assert_eq!(saved.len(), 1, "the one choice");
    assert!(saved[0].starts_with('+'), "open");
    // the same state in a new window of the same vault
    let mut again = Rig::new(items.clone());
    again.store = r.store.clone();
    again.st = TreeUi::default();
    again.frames(3);
    assert_eq!(again.st.row_count(), r.st.row_count(), "the fold state is read back");
    // closed again: that is a choice too
    r.click(1, PointerButton::Primary, plain());
    assert_eq!(r.store["zammad/ticket"].len(), 1);
    assert!(r.store["zammad/ticket"][0].starts_with('-'));
    assert_eq!(r.st.row_count(), 2);
}

// spec: EXT-122
#[test]
fn ext_122_the_choices_survive_an_empty_or_partial_tree_while_the_index_loads_or_an_account_is_away() {
    let full = vec![item("A", &["G"], Some((2026, 11, 5)), StateType::Open, "One"), item("B", &["H"], Some((2026, 11, 6)), StateType::Open, "Two")];
    let key = |label: &str| model::build(&full).branches.iter().find(|b| b.label == label).unwrap().key.clone();
    let saved = vec![format!("+{}", key("G")), format!("+{}", key("H"))];
    let mut r = Rig::new(Vec::new());
    r.store.insert("zammad/ticket".into(), saved.clone());
    r.vault = 2;
    r.frames(2);
    assert_eq!(r.st.row_count(), 0);
    // only account A is there, then both
    r.items = Arc::new(full[..1].to_vec());
    r.revision += 1;
    r.frames(2);
    assert_eq!(r.st.row_count(), 5, "G is open as chosen (A, G, 2026, November, One)");
    r.click(0, PointerButton::Primary, plain()); // the person closes account A: a new choice is saved next to the others
    r.items = Arc::new(full.clone());
    r.revision += 1;
    r.frames(2);
    assert!(r.store["zammad/ticket"].contains(&saved[1]), "the choice for account B's group was kept while B was away: {:?}", r.store);
    assert_eq!(r.st.row_count(), 6, "A closed; B, H, 2026, November and Two as chosen");
}

// spec: EXT-122
#[test]
fn ext_122_the_keys_walk_fold_and_choose_only_while_the_tree_has_the_focus() {
    let mut r = Rig::new(many(5));
    // nobody clicked: the keys do nothing
    r.key(Key::ArrowDown);
    assert_eq!(r.st.selected_row(), None);
    // a click on the group selects it, opens it and gives the tree the focus
    r.click(1, PointerButton::Primary, plain());
    assert_eq!(r.st.selected_row(), Some(1));
    r.key(Key::ArrowDown);
    assert_eq!(r.st.selected_row(), Some(2), "down: the year");
    r.key(Key::ArrowRight);
    assert_eq!(r.st.selected_row(), Some(3), "right on an open branch: its first child, the month");
    r.key(Key::ArrowLeft);
    assert_eq!((r.st.selected_row(), r.st.row_count()), (Some(3), 4), "left on an open branch closes it (its five items are gone)");
    r.key(Key::ArrowLeft);
    assert_eq!(r.st.selected_row(), Some(2), "left on a closed branch goes to the one above");
    r.key(Key::End);
    assert_eq!(r.st.selected_row(), Some(3));
    r.key(Key::Home);
    assert_eq!(r.st.selected_row(), Some(0));
    // Enter folds a branch
    r.key(Key::ArrowDown);
    r.key(Key::Enter);
    assert_eq!(r.st.row_count(), 2, "Enter closes the group");
    r.key(Key::Enter);
    assert_eq!(r.st.row_count(), 4, "and opens it again (the month stays closed)");
    // Right opens a closed branch, and walks into an open one; Enter on an item chooses it
    r.key(Key::ArrowDown);
    r.key(Key::ArrowDown);
    r.key(Key::ArrowRight);
    assert_eq!((r.st.selected_row(), r.st.row_count()), (Some(3), 9));
    r.key(Key::ArrowRight);
    assert_eq!(r.st.selected_row(), Some(4), "right on an open branch: its first item");
    let chosen = r.key(Key::Enter);
    assert_eq!(chosen.map(|c| c.new_tab), Some(false), "Enter chooses the item");
}

// spec: EXT-122
#[test]
fn ext_122_a_text_field_that_has_the_keyboard_keeps_the_keys_of_the_tree_out() {
    let mut r = Rig::new(many(5));
    r.click(1, PointerButton::Primary, plain());
    assert_eq!(r.st.selected_row(), Some(1));
    r.field = Some(String::new());
    r.frames(2);
    r.ctx.memory_mut(|m| m.request_focus(field_id()));
    r.frames(2);
    r.key(Key::ArrowDown);
    assert_eq!(r.st.selected_row(), Some(1), "the field has the keyboard: the tree does not move");
    assert!(r.ctx.memory(|m| m.has_focus(field_id())));
}

// spec: EXT-122
#[test]
fn ext_122_a_click_chooses_an_item_ctrl_click_and_middle_click_say_new_tab() {
    let mut r = Rig::new(many(3));
    r.click(1, PointerButton::Primary, plain()); // opens the group: rows A, G, 2026, November, then the items
    let first_item = 4;
    let c = r.click(first_item, PointerButton::Primary, plain()).expect("a choice");
    assert!(!c.new_tab);
    let titles: Vec<String> = (4..7).map(|i| r.items[r.st.item_at(i).unwrap()].title.clone()).collect();
    assert!(titles.contains(&c.rel.file_stem().unwrap().to_string_lossy().into_owned()), "{c:?} {titles:?}");
    let c = r.click(first_item, PointerButton::Primary, Modifiers::COMMAND).expect("a choice");
    assert!(c.new_tab, "ctrl+click");
    let c = r.click(first_item, PointerButton::Middle, plain()).expect("a choice");
    assert!(c.new_tab, "middle click");
    assert_eq!(r.st.selected_row(), Some(first_item));
}

// spec: EXT-122
#[test]
fn ext_122_the_selected_row_scrolls_into_view() {
    let mut r = Rig::new(many(500));
    r.click(1, PointerButton::Primary, plain());
    r.key(Key::End);
    let (row, rows) = (r.st.selected_row().unwrap(), r.st.row_count());
    assert_eq!(row, rows - 1);
    let (first, last) = (r.st.first_drawn, r.st.first_drawn + r.st.drawn);
    assert!(first <= row && row < last + 1, "row {row} of {rows} is in view ({first}..{last})");
    r.key(Key::Home);
    assert_eq!((r.st.selected_row(), r.st.first_drawn), (Some(0), 0));
    for _ in 0..30 {
        r.key(Key::ArrowDown);
    }
    let (row, first) = (r.st.selected_row().unwrap(), r.st.first_drawn);
    assert!(row >= first && row <= first + r.st.drawn, "walking down keeps the row in view: {row} in {first}+{}", r.st.drawn);
}

// spec: EXT-122
#[test]
fn ext_122_the_words_filter_the_tree_which_is_then_open_along_its_matches_with_their_counts() {
    let mut items = many(10);
    items.push(item("A", &["Other"], Some((2024, 3, 3)), StateType::Closed, "Needle"));
    items.push(item("A", &["Other"], Some((2024, 3, 4)), StateType::Open, "Needle two"));
    let mut r = Rig::new(items);
    assert_eq!(r.st.row_count(), 3, "A, G, Other");
    r.words = "needle".into();
    r.frames(3);
    // account, group, year, month, two items
    assert_eq!(r.st.row_count(), 6, "open along the matches");
    assert_eq!(r.st.counts_of_row(0), Some(Counts { open: 1, total: 2 }), "the counts are those of the matches");
    assert!(r.store.is_empty(), "the filter's tree says nothing about the saved folds");
    // clicking a branch while filtering folds nothing and saves nothing
    r.click(1, PointerButton::Primary, plain());
    assert!(r.store.is_empty() && r.st.row_count() == 6);
    r.words = "nothing like it".into();
    r.frames(2);
    assert_eq!(r.st.row_count(), 0);
    r.words.clear();
    r.frames(2);
    assert_eq!(r.st.row_count(), 3, "the folds are as they were");
}

// spec: EXT-122
#[test]
fn ext_122_the_tree_is_built_again_when_the_items_change_not_before() {
    let mut r = Rig::new(many(3));
    let b = r.st.builds;
    r.frames(4);
    assert_eq!(r.st.builds, b);
    r.items = Arc::new(many(4));
    r.revision += 1;
    r.frames(2);
    assert_eq!(r.st.builds, b + 1);
    // another vault: its own folds
    r.store.insert("zammad/ticket".into(), vec![]);
    r.vault = 2;
    r.frames(2);
    assert_eq!(r.st.builds, b + 2);
}

// spec: EXT-122
#[test]
fn ext_122_the_columns_of_a_row_never_overlap_and_the_state_goes_first_then_the_age_in_a_narrow_pane() {
    for width in [60.0_f32, 120.0, 200.0, 260.0, 400.0, 600.0, 1200.0] {
        for depth in [0.0_f32, 3.0, 13.0] {
            let left = 6.0 + depth * 16.0 + 20.0;
            let c = item_cols(left, width - 8.0, 36.0, 90.0);
            let spans: Vec<(f32, f32)> = std::iter::once(c.title).chain(c.state).chain(c.age).collect();
            assert!(spans.iter().all(|(a, b)| b >= a && *a >= left), "{width} {depth}: {c:?}");
            // left to right: title, state, age; each ends before the next begins
            let mut ordered = spans.clone();
            ordered.sort_by(|a, b| a.0.total_cmp(&b.0));
            assert_eq!(ordered, spans, "{c:?}");
            assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0), "{width} {depth}: {c:?}");
            assert!(c.age.is_some() || c.state.is_none(), "the state is dropped before the age: {c:?}");
            assert!(spans.iter().all(|(_, b)| *b <= (width - 8.0).max(left)), "{c:?}");
            let (label, count) = branch_cols(left, width - 8.0, 30.0);
            assert!(label.1 >= label.0 && count.is_none_or(|(a, b)| a >= label.1 && b >= a), "{label:?} {count:?}");
        }
    }
    let wide = item_cols(26.0, 592.0, 36.0, 90.0);
    assert!(wide.state.is_some() && wide.age.is_some(), "600 px has room for all three: {wide:?}");
    let narrow = item_cols(26.0, 192.0, 36.0, 90.0);
    assert!(narrow.age.is_some() && narrow.state.is_none(), "200 px: the age stays, the state goes: {narrow:?}");
    let tiny = item_cols(26.0, 90.0, 36.0, 90.0);
    assert!(tiny.age.is_none() && tiny.state.is_none() && tiny.title.1 > tiny.title.0, "{tiny:?}");
}

// spec: EXT-122
#[test]
fn ext_122_a_very_long_title_is_cut_with_an_ellipsis_and_laid_out_in_bounded_size() {
    let mut items = many(2);
    items[0].title = "w".repeat(100_000);
    items[0].fields.state = "s".repeat(100_000);
    let mut r = Rig::new(items);
    r.click(1, PointerButton::Primary, plain());
    r.frames(2);
    let long: Vec<&(String, f32)> = r.texts.iter().filter(|(t, _)| t.starts_with('w') || t.starts_with('s')).collect();
    assert!(long.len() >= 2, "the title and the state are drawn: {long:?}");
    assert!(long.iter().all(|(t, _)| t.chars().count() <= 160), "at most 160 characters are laid out");
    assert!(long.iter().all(|(_, w)| *w <= 400.0), "each is cut to its column of the 400 px pane (the cut shows as an ellipsis): {long:?}");
}

// spec: EXT-122
#[test]
fn ext_122_tab_reaches_the_tree_and_the_hover_text_of_a_count_says_open_of_total() {
    let mut r = Rig::new(many(3));
    assert!(!r.ctx.memory(|m| m.has_focus(r.id)));
    r.frame(press(Key::Tab));
    r.frames(2);
    assert!(r.ctx.memory(|m| m.has_focus(r.id)), "Tab gives the tree the focus");
    r.key(Key::ArrowDown);
    assert_eq!(r.st.selected_row(), Some(0), "and the keys work");
    // the pointer rests on the account row: "3 open of 3"
    let p = r.at(0);
    r.frame(vec![Event::PointerMoved(p)]);
    for _ in 0..4 {
        r.t += 0.6;
        r.frame(vec![]);
    }
    assert!(r.texts.iter().any(|(t, _)| t == "3 open of 3"), "{:?}", r.texts);
}
