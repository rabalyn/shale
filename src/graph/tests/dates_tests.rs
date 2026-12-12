//! The date the year rings go by (LINK-056): the switch of a view, its copy by pull and push, its file, the filter that follows it and
//! the rebuilds a save of only `modified:` makes (none for the created date, one after the typing settled for the modified date).

use super::*;
use crate::time::days_from_civil;

/// A note created on `created` and last changed on `modified` (`2024-03-14`), linking `links`.
fn two_dates(name: &str, created: &str, modified: &str, links: &[&str]) -> (String, String) {
    (format!("{name}.md"), format!("---\ncreated: {created}T10:00:00Z\nmodified: {modified}T10:00:00Z\n---\nA line of prose.\n{}", links.iter().map(|l| format!("[[{l}]] ")).collect::<String>()))
}

/// Made in 2023 and changed in July 2024, made in January 2024 and changed in the same month, made in 2022 and changed in 2022.
fn notes() -> Vec<(String, String)> {
    vec![two_dates("A", "2023-03-05", "2024-07-10", &["B"]), two_dates("B", "2024-01-02", "2024-01-03", &["A"]), two_dates("C", "2022-05-06", "2022-05-07", &["A"])]
}

fn rings_by(v: &Vault, by: DateBy, filter: GraphFilter) -> GraphView {
    let mut g = GraphView::new(false);
    g.layout = Layout::Rings;
    g.dates = by;
    g.filter = filter;
    g.rebuild(v);
    g
}

fn day_of(g: &GraphView, label: &str) -> Option<i64> {
    g.nodes.iter().find(|n| n.label == label).unwrap_or_else(|| panic!("no {label}")).day
}

// spec: LINK-056
#[test]
fn link_056_the_rings_lie_on_the_created_day_or_the_modified_day_of_the_view() {
    let (v, _dir) = vault_of("dates-rings", &notes());
    let created = rings_by(&v, DateBy::Created, GraphFilter::default());
    assert_eq!(day_of(&created, "A"), Some(days_from_civil(2023, 3, 5)));
    assert_eq!(created.rings.as_ref().unwrap().rings.iter().map(|r| r.year).collect::<Vec<_>>(), [2024, 2023, 2022]);
    let modified = rings_by(&v, DateBy::Modified, GraphFilter::default());
    assert_eq!(day_of(&modified, "A"), Some(days_from_civil(2024, 7, 10)));
    assert_eq!(day_of(&modified, "B"), Some(days_from_civil(2024, 1, 3)));
    assert_eq!(modified.rings.as_ref().unwrap().rings.iter().map(|r| r.year).collect::<Vec<_>>(), [2024, 2022], "2023 has no note changed in it");
    assert!(modified.nodes.iter().all(|n| n.modified_day.is_none()), "the other date is dropped: two builds of one graph are one graph");
    // a note lies in the month of the chosen date
    let a = modified.pos[modified.nodes.iter().position(|n| n.label == "A").unwrap()];
    assert_eq!(rings::month_at(&modified.rings.as_ref().unwrap().rings, a), Some((2024, 6)), "July 2024");
}

// spec: LINK-056
#[test]
fn link_056_the_years_months_and_the_month_focus_of_the_filter_follow_the_chosen_date() {
    let (v, _dir) = vault_of("dates-filter", &notes());
    let off_2023 = GraphFilter { years_off: vec![2023], ..Default::default() };
    let count = |g: &GraphView| g.nodes.iter().filter(|n| n.rel.is_some()).count();
    assert_eq!(count(&rings_by(&v, DateBy::Created, off_2023.clone())), 2, "created: A is of 2023 and is off");
    assert_eq!(count(&rings_by(&v, DateBy::Modified, off_2023)), 3, "modified: A is of 2024, nobody is of 2023");
    let july = GraphFilter { focus: Some((2024, 7)), ..Default::default() };
    let g = rings_by(&v, DateBy::Modified, july.clone());
    assert_eq!(g.nodes.iter().filter(|n| n.rel.is_some()).map(|n| n.label.as_str()).collect::<Vec<_>>(), ["A"], "the month focus is the month of the modified day");
    assert_eq!(rings_by(&v, DateBy::Created, july).nodes.iter().filter(|n| n.rel.is_some()).count(), 0, "nothing was created in July 2024");
    // the list of years the filter shows is the one of the chosen date
    let g = rings_by(&v, DateBy::Modified, GraphFilter::default());
    assert_eq!(g.facts.years, [(2024, 2), (2022, 1)]);
}

// spec: LINK-056
#[test]
fn link_056_the_switch_is_the_views_own_and_a_change_is_saved_and_makes_the_graph_again() {
    let mut a = GraphView::new(false);
    let b = GraphView::with_id(GraphId::parse("g0123abcd").unwrap(), false);
    assert_eq!(a.dates, DateBy::Created, "created is the default");
    a.built = Some((1, 1));
    assert!(a.set_rings_by(DateBy::Modified));
    assert!(a.built.is_none(), "the days of the notes change: the graph is made again");
    assert!(a.save.pending() && !b.save.pending(), "only the changed view is marked for the autosave");
    assert!(!a.set_rings_by(DateBy::Modified), "the same again changes nothing");
    assert_eq!(b.dates, DateBy::Created, "the other view is not changed");
    assert_eq!(a.look().dates(), DateBy::Modified);
    // a click asks for it
    assert!(a.apply(&GraphClick::RingsBy(DateBy::Created)) && a.dates == DateBy::Created);
}

// spec: LINK-056
#[test]
fn link_056_pull_and_push_copy_the_date_of_the_rings_and_a_restore_takes_it_back() {
    let mut g = Graphs::new();
    let id = g.create();
    g.view_mut(&id).unwrap().set_rings_by(DateBy::Modified);
    assert!(g.pull(&GraphId::main(), &id));
    assert_eq!(g.global.dates, DateBy::Modified, "pull copies it");
    assert!(!g.pull(&GraphId::main(), &id), "the same again changes nothing");
    assert!(g.push(&GraphId::main(), &GraphId::side()));
    assert_eq!(g.local.dates, DateBy::Modified, "push copies it");
    // an earlier version of the view has the date it had
    let before = g.global.look();
    g.global.set_rings_by(DateBy::Created);
    assert!(g.global.set_look(&before) && g.global.dates == DateBy::Modified);
}

// spec: LINK-056
#[test]
fn link_056_the_view_file_keeps_the_date_by_its_name_and_the_default_is_not_written() {
    let look = views::Look::new(Layout::Rings, GraphFilter::default(), false);
    let default = serde_json::to_string(&look).unwrap();
    assert!(!default.contains("rings_by"), "{default}");
    let modified = serde_json::to_string(&look.clone().by(DateBy::Modified)).unwrap();
    assert!(modified.contains("\"rings_by\":\"modified\""), "{modified}");
    let back: views::Look = serde_json::from_str(&modified).unwrap();
    assert_eq!(back.dates(), DateBy::Modified);
    let old: views::Look = serde_json::from_str("{\"layout\":\"rings\"}").unwrap();
    assert_eq!(old.dates(), DateBy::Created, "a file without the key is the default");
    let odd: views::Look = serde_json::from_str("{\"rings_by\":\"accessed\"}").unwrap();
    assert_eq!(odd.dates(), DateBy::Created, "a name this version does not know is the default");
}

// spec: LINK-056
#[test]
fn link_056_the_toolbar_and_the_menu_of_the_compact_graph_have_the_switch_in_the_year_rings_only() {
    let mut f = Frames::new("dates-toolbar", LINKED);
    f.compact = false;
    f.screen = Vec2::new(900.0, 500.0);
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(!f.text.iter().any(|t| t.starts_with("Rings by")), "not in the force-directed layout: {:?}", f.text);
    f.layout = Layout::Rings;
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(f.text.contains(&"Rings by: Created".to_string()), "{:?}", f.text);
    let at = f.at("Rings by: Created");
    f.click_at(at);
    f.frame(vec![]);
    f.frame(vec![]);
    f.click = None;
    let modified = f.at("Modified");
    assert_eq!(f.click_at(modified).map(|c| matches!(c, GraphClick::RingsBy(DateBy::Modified))), Some(true));
    // the compact graph has no line above it: the same rows are in its right-click menu, and only in the year rings
    let mut side = Frames::new("dates-compact", LINKED);
    side.right_click_at(Pos2::new(30.0, 360.0));
    assert!(!side.text.iter().any(|t| t == "Rings by"), "not in the force-directed layout: {:?}", side.text);
    // a right click while a menu is open only closes that menu: the year rings are another graph with a menu of its own
    let mut side = Frames::new("dates-compact-rings", LINKED);
    side.layout = Layout::Rings;
    side.frame(vec![]);
    side.frame(vec![]);
    side.right_click_at(Pos2::new(30.0, 360.0));
    assert!(side.text.contains(&"Rings by".to_string()) && side.text.contains(&"Modified".to_string()), "{:?}", side.text);
}

/// A frame sequence of the three notes in the rings, the first built.
fn rings_frames(tag: &str, by: DateBy) -> Frames {
    let mut f = Frames::of(tag, notes());
    f.layout = Layout::Rings;
    f.g.set_rings_by(by);
    f.frame(vec![]);
    f.frame(vec![]);
    // the zoom stays where it is: no fit, no move
    f.g.auto_fit = false;
    f.g.zoom = 1.0;
    f.g.offset = Vec2::ZERO;
    f.frame(vec![]);
    f
}

/// The text of `A.md` with `modified:` given another day: a save that stamps only that.
fn saved_on(day: &str) -> String {
    two_dates("A", "2023-03-05", day, &["B"]).1
}

// spec: LINK-056
#[test]
fn link_056_a_save_of_only_modified_makes_no_graph_while_the_rings_show_the_created_date() {
    let mut f = rings_frames("dates-created-save", DateBy::Created);
    let (rebuilds, epoch, saves) = (f.g.rebuilds, f.vault.index_epoch(), f.vault.modified_edits());
    for (i, day) in ["2025-01-01", "2025-01-02", "2025-01-03"].into_iter().enumerate() {
        f.vault.set_note_text(Path::new("A.md"), &saved_on(day));
        assert_eq!(f.vault.modified_edits(), saves + i as u64 + 1, "the save was counted");
        crate::scheduler::advance(Duration::from_secs(2));
        f.frame(vec![]);
        f.frame(vec![]);
    }
    assert_eq!(f.vault.index_epoch(), epoch, "a save of only modified: moves no epoch");
    assert_eq!(f.g.rebuilds, rebuilds, "so the graph is not made again");
    assert!(!f.repaint, "and nothing is asked for");
}

// spec: LINK-056
#[test]
fn link_056_a_save_of_only_modified_makes_the_graph_once_after_the_typing_settled_under_the_modified_date() {
    let mut f = rings_frames("dates-modified-save", DateBy::Modified);
    let rebuilds = f.g.rebuilds;
    assert_eq!(day_of(&f.g, "A"), Some(days_from_civil(2024, 7, 10)));
    // three saves in quick succession, each a frame later
    for day in ["2025-02-01", "2025-02-02", "2025-02-03"] {
        f.vault.set_note_text(Path::new("A.md"), &saved_on(day));
        crate::scheduler::advance(Duration::from_millis(50));
        f.frame(vec![]);
        assert_eq!(f.g.rebuilds, rebuilds, "not while the saves go on: it waits for the quiet");
    }
    // the wake is a due time the frame asked for, not a repaint at once
    assert!(!f.repaint, "a frame that waits asks to be drawn later, not now");
    crate::scheduler::advance(crate::panel_settle::GAP);
    f.frame(vec![]);
    assert_eq!(f.g.rebuilds, rebuilds + 1, "once the typing settled: one rebuild for all three saves");
    assert_eq!(day_of(&f.g, "A"), Some(days_from_civil(2025, 2, 3)), "with the day the last save wrote");
    for _ in 0..3 {
        crate::scheduler::advance(Duration::from_secs(2));
        f.frame(vec![]);
    }
    assert_eq!(f.g.rebuilds, rebuilds + 1, "and no more");
    // the next save is another rebuild, once
    f.vault.set_note_text(Path::new("A.md"), &saved_on("2025-03-01"));
    f.frame(vec![]);
    assert_eq!(f.g.rebuilds, rebuilds + 1, "it waits again");
    crate::scheduler::advance(Duration::from_secs(2));
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(f.g.rebuilds, rebuilds + 2);
}

// spec: LINK-056
#[test]
fn link_056_switching_the_date_makes_the_graph_again_once_and_the_watch_starts_from_the_new_count() {
    let mut f = rings_frames("dates-switch", DateBy::Created);
    f.vault.set_note_text(Path::new("A.md"), &saved_on("2025-01-01"));
    let rebuilds = f.g.rebuilds;
    f.g.set_rings_by(DateBy::Modified);
    f.frame(vec![]);
    assert_eq!(f.g.rebuilds, rebuilds + 1, "the switch is one rebuild");
    assert_eq!(day_of(&f.g, "A"), Some(days_from_civil(2025, 1, 1)), "it reads the save made before");
    for _ in 0..3 {
        crate::scheduler::advance(Duration::from_secs(2));
        f.frame(vec![]);
    }
    assert_eq!(f.g.rebuilds, rebuilds + 1, "the save made before the switch is not made again");
}
