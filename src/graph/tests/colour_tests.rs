//! The colours of the graph: the mode of a view, the type colours, the age colours, the legend, the three dots (LINK-051 to LINK-053, #1132, #1066).

use super::*;
use crate::note_types::colours::TypeColour;
use crate::themes::{contrast, Themes};
use colours::{age_colours, age_step, age_text, span_text, AgeStep, Mode, Reach};
use egui::Color32;

/// A note of the type `ty` (a `type:` value) made on `day` (`2024-03-14`; none: no date), linking `links`.
fn typed(name: &str, ty: &str, day: Option<&str>, links: &[&str]) -> (String, String) {
    let created = day.map(|d| format!("created: {d}\n")).unwrap_or_default();
    (format!("{name}.md"), format!("---\ntype: {ty}\n{created}---\nA line of prose.\n{}", links.iter().map(|l| format!("[[{l}]] ")).collect::<String>()))
}

/// Two persons, two mails and a plain note, all linked to Pat, and a link to a note that does not exist.
fn desk() -> Vec<(String, String)> {
    vec![
        typed("Pat", "person", Some("2024-03-10"), &["M0", "M1", "Nowhere"]),
        typed("Sam", "contact", Some("2024-03-12"), &["Pat"]),
        typed("M0", "email", Some("2023-01-01"), &[]),
        typed("M1", "email", Some("2024-03-11"), &[]),
        ("Plain.md".to_string(), "[[Pat]] No front matter at all.".to_string()),
    ]
}

fn built(tag: &str, mode: Mode) -> (GraphView, Vault, test_dir::TestDir) {
    let (v, dir) = vault_of(tag, &desk());
    let mut g = GraphView::new(false);
    g.rebuild(&v);
    g.set_colours(mode);
    (g, v, dir)
}

fn fill_of(g: &GraphView, label: &str) -> Option<Color32> {
    g.node_fill(g.nodes.iter().position(|n| n.label == label).unwrap())
}

fn labels(g: &GraphView) -> Vec<&str> {
    let mut v: Vec<&str> = g.nodes.iter().map(|n| n.label.as_str()).collect();
    v.sort();
    v
}

fn legend(g: &GraphView) -> Vec<String> {
    g.colouring.legend.iter().map(|r| r.text.clone()).collect()
}

// spec: LINK-051
#[test]
fn link_051_the_colour_mode_is_off_type_or_age_and_a_name_the_file_does_not_know_is_off() {
    assert_eq!(Mode::ALL.map(|m| Mode::from_name(m.name())), Mode::ALL);
    assert_eq!(Mode::from_name("rainbow"), Mode::Off);
    assert_eq!(GraphView::new(false).colour_mode(), Mode::Off, "off until the person chooses");
    let (g, _v, _d) = built("colours-off", Mode::Off);
    assert!(g.node_fill(0).is_none() && g.colouring.legend.is_empty(), "no fills and no legend while off");
}

// spec: LINK-051
#[test]
fn link_051_the_type_mode_fills_each_node_with_the_colour_of_its_type_and_a_chosen_colour_wins() {
    let (mut g, v, _d) = built("colours-type", Mode::Type);
    let p = crate::theme::palette();
    let registry = Registry::new(&[]);
    assert_eq!(fill_of(&g, "Pat"), Some(registry.colour("person", &[], &p)));
    assert_eq!(fill_of(&g, "Sam"), Some(registry.colour("person", &[], &p)), "`contact` is a person");
    assert_eq!(fill_of(&g, "M0"), Some(registry.colour("mail", &[], &p)));
    assert_eq!(fill_of(&g, "Plain"), Some(registry.colour("note", &[], &p)));
    assert_eq!(fill_of(&g, "Nowhere"), Some(registry.colour("missing", &[], &p).gamma_multiply(0.7)), "a missing note is paler");
    assert!(g.colouring.set_inputs(&[TypeColour { id: "person".into(), colour: [1, 2, 3] }], p));
    g.rebuild(&v);
    assert_eq!(fill_of(&g, "Pat"), Some(Color32::from_rgb(1, 2, 3)), "a colour the person chose wins");
}

// spec: LINK-051
#[test]
fn link_051_the_colours_are_worked_out_once_for_each_build_and_change_and_never_for_a_frame() {
    let mut f = Frames::new("colours-once", &[("A.md", "[[B]]"), ("B.md", "[[A]]")]);
    f.colour_mode = Mode::Type;
    f.frame(vec![]);
    let worked = f.g.colouring.worked;
    for _ in 0..6 {
        f.frame(vec![]);
    }
    assert_eq!(f.g.colouring.worked, worked, "six frames of a graph at rest work out nothing");
    f.type_colours = vec![TypeColour { id: "note".into(), colour: [9, 9, 9] }];
    f.frame(vec![]);
    f.frame(vec![]);
    assert_eq!(f.g.colouring.worked, worked + 1, "a colour the person chose is one change, and the graph is not built again");
    assert_eq!(f.g.node_fill(0), Some(Color32::from_rgb(9, 9, 9)));
    let rebuilds = f.g.rebuilds;
    f.g.built = None;
    f.frame(vec![]);
    assert_eq!((f.g.rebuilds, f.g.colouring.worked), (rebuilds + 1, worked + 2), "one build, one map");
}

// spec: LINK-051
#[test]
fn link_051_the_legend_lists_only_the_types_in_view_and_only_in_the_type_mode() {
    let (mut g, v, _d) = built("colours-legend", Mode::Type);
    assert_eq!(legend(&g), ["Notes", "Persons", "Mails", "Missing notes"], "in the order of the registry, no type without a note");
    g.filter = GraphFilter { types_off: vec!["mail".into()], ..Default::default() };
    g.rebuild(&v);
    assert_eq!(legend(&g), ["Notes", "Persons", "Missing notes"], "a type that is off is not in view");
    assert!(g.type_swatches().is_some());
    assert!(g.set_colours(Mode::Off) && g.colouring.legend.is_empty() && g.type_swatches().is_none());
}

// spec: LINK-051
#[test]
fn link_051_the_legend_is_drawn_only_while_the_colours_are_on_and_the_filter_shows_the_colour_beside_the_type() {
    let mut f = Frames::of("colours-draw", desk());
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.frame(vec![]);
    assert!(!f.text.iter().any(|t| t == "Persons"), "no legend while the colours are off: {:?}", f.text);
    f.colour_mode = Mode::Type;
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(f.text.iter().any(|t| t == "Persons") && f.text.iter().any(|t| t == "Mails"), "the legend names the types: {:?}", f.text);
    let button = f.at("Filter");
    f.click_at(button);
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(f.text.iter().any(|t| t == "● Mails (2)"), "the switch has the colour of its type in front: {:?}", f.text);
    f.colour_mode = Mode::Off;
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(f.text.iter().any(|t| t == "Mails (2)") && !f.text.iter().any(|t| t == "● Mails (2)"), "no colour while off: {:?}", f.text);
}

// spec: LINK-052
#[test]
fn link_052_the_steps_are_the_same_day_a_week_a_month_a_quarter_a_year_and_older_before_and_after() {
    let step = |d: i64| age_step(1000 + d, 1000);
    let at = |reach, after| AgeStep { reach, after };
    assert_eq!(step(0), at(Reach::Same, false));
    for (d, reach) in [(1, Reach::Week), (7, Reach::Week), (8, Reach::Month), (31, Reach::Month), (32, Reach::Quarter), (92, Reach::Quarter), (93, Reach::Year), (366, Reach::Year), (367, Reach::Older), (5000, Reach::Older)] {
        assert_eq!(step(d), at(reach, true), "{d} days after");
        assert_eq!(step(-d), at(reach, false), "{d} days before");
    }
    assert_eq!(AgeStep::ALL.iter().enumerate().filter(|(i, s)| s.index() != *i).count(), 0, "the index is the place in the scale");
    assert_eq!(AgeStep::ALL[5].label(), "Same day");
    assert_eq!(at(Reach::Quarter, false).label(), "Within 3 months before");
}

// spec: LINK-052
#[test]
fn link_052_the_tooltip_says_how_long_before_or_after() {
    assert_eq!(age_text(1000, 1000), "the same day as");
    assert_eq!(age_text(1000 - 21, 1000), "3 weeks before");
    assert_eq!(age_text(1000 + 61, 1000), "2 months after");
    assert_eq!(age_text(1000 + 1, 1000), "1 day after");
    assert_eq!(span_text(3 * 365), "3 years");
    assert_eq!(span_text(400), "13 months");
}

// spec: LINK-052
#[test]
fn link_052_the_scale_reads_in_every_scheme_and_blue_and_orange_are_told_apart() {
    for t in Themes::load(None).list {
        let p = t.palette;
        let scale = age_colours(&p);
        for (s, c) in AgeStep::ALL.iter().zip(scale) {
            assert!(contrast(c, p.bg_primary) >= 3.0 && contrast(c, p.bg_secondary) >= 3.0, "{}: {s:?} {c:?} reads on the background", t.name);
        }
        let (older, newer) = (scale[4], scale[6]);
        assert!(older.b() > older.r() && newer.r() > newer.b(), "{}: older is blue, newer is orange: {older:?} {newer:?}", t.name);
    }
}

// spec: LINK-052
#[test]
fn link_052_the_age_mode_counts_from_the_selected_note_and_a_note_without_a_date_is_grey() {
    let (mut g, _v, _d) = built("colours-age", Mode::Age);
    let p = crate::theme::palette();
    let scale = age_colours(&p);
    // nothing selected: from today, so every note of 2023 and 2024 is older than a year or so, and the grey of the note without a date
    assert_eq!(g.colouring.title, "Age, from today");
    assert!(!scale.contains(&fill_of(&g, "Plain").unwrap()), "a note without a date has the grey, whatever is selected");
    assert!(g.select(Some("Pat.md".to_string())), "a change of the selected note works the colours out again");
    assert_eq!(g.colouring.title, "Age, from Pat");
    assert_eq!(fill_of(&g, "Pat"), Some(scale[AgeStep { reach: Reach::Same, after: false }.index()]));
    assert_eq!(fill_of(&g, "Sam"), Some(scale[AgeStep { reach: Reach::Week, after: true }.index()]), "two days after");
    assert_eq!(fill_of(&g, "M0"), Some(scale[AgeStep { reach: Reach::Older, after: false }.index()]), "2023-01-01 is 434 days before 2024-03-10: more than a year");
    let grey = fill_of(&g, "Plain").unwrap();
    assert!(!scale.contains(&grey), "a note without a date has a grey of its own");
    assert_eq!(legend(&g), ["More than a year before", "Same day", "Within a week after", "No date"], "the steps in view, then the notes without a date");
    assert_eq!(g.age_hint(g.nodes.iter().position(|n| n.label == "Sam").unwrap()).as_deref(), Some("Sam: 2 days after Pat"));
    assert_eq!(g.age_hint(g.nodes.iter().position(|n| n.label == "Plain").unwrap()).as_deref(), Some("Plain: No date"));
    // a selected note without a date, or one that is not in the graph, counts from today
    g.select(Some("Plain.md".to_string()));
    assert_eq!(g.colouring.title, "Age, from today");
}

// spec: LINK-052
#[test]
fn link_052_a_change_of_the_selected_note_works_the_colours_out_once_and_only_in_the_age_mode() {
    let (mut g, _v, _d) = built("colours-select", Mode::Type);
    let worked = g.colouring.worked;
    assert!(!g.select(Some("Pat.md".to_string())), "the type mode has no use for the selected note");
    assert_eq!(g.colouring.worked, worked);
    g.set_colours(Mode::Age);
    assert_eq!(g.colouring.worked, worked + 1);
    assert!(!g.select(Some("Pat.md".to_string())), "the same note again changes nothing");
    assert!(g.select(Some("Sam.md".to_string())));
    assert!(g.select(None));
    assert_eq!(g.colouring.worked, worked + 3, "one work for each change");
}

// spec: LINK-052
#[test]
fn link_052_the_side_panel_counts_from_the_open_note_and_the_tab_only_from_a_note_that_was_clicked() {
    let mut f = Frames::of("colours-select-ui", desk());
    f.colour_mode = Mode::Age;
    f.current = Some(PathBuf::from("Sam.md"));
    f.frame(vec![]);
    assert_eq!(f.g.colouring.title, "Age, from Sam", "the compact graph: the open note");
    let mut tab = Frames::of("colours-select-tab", desk());
    tab.compact = false;
    tab.colour_mode = Mode::Age;
    tab.current = Some(PathBuf::from("Sam.md"));
    tab.frame(vec![]);
    tab.frame(vec![]);
    assert_eq!(tab.g.colouring.title, "Age, from today", "the graph tab does not take the open note: a click on a node does");
    assert!(tab.g.select(Some("Sam.md".to_string())));
    assert_eq!(tab.g.colouring.title, "Age, from Sam");
}

// spec: LINK-053
#[test]
fn link_053_the_three_dots_of_the_graph_tab_offer_graph_settings_and_the_popup_has_no_numbers() {
    let mut f = Frames::of("colours-dots", desk());
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.frame(vec![]);
    let dots = f.at("⋯");
    f.click_at(dots);
    f.frame(vec![]);
    f.frame(vec![]);
    let item = f.at("Graph settings…");
    assert!(matches!(f.click_at(item), Some(GraphClick::Settings)), "Graph settings… asks the window to open Settings → Graph");
    // the popup: the line to the numbers, no number
    let button = f.at("Filter");
    f.click_at(button);
    f.frame(vec![]);
    f.frame(vec![]);
    assert!(f.text.iter().any(|t| t == "Numbers: Settings → Graph"), "{:?}", f.text);
    assert!(!f.text.iter().any(|t| t.starts_with("Limit the links") || t == "more than"), "the numbers are edited in Settings now: {:?}", f.text);
    assert!(!f.a11y.values().any(|(role, _, _)| *role == egui::accesskit::Role::SpinButton), "no number is edited in the popup");
    let link = f.at("Numbers: Settings → Graph");
    assert!(matches!(f.click_at(link), Some(GraphClick::Settings)));
}

// spec: LINK-053
#[test]
fn link_053_the_right_click_menu_of_the_side_panel_has_the_colours_and_graph_settings() {
    let mut f = Frames::of("colours-menu", desk());
    f.right_click_at(Pos2::new(20.0, 380.0));
    assert!(f.text.iter().any(|t| t == "Colours") && f.text.iter().any(|t| t == "Graph settings…"), "{:?}", f.text);
    let at = f.at("Type");
    assert!(matches!(f.click_at(at), Some(GraphClick::Colours(Mode::Type))));
}

// spec: LINK-051
#[test]
fn link_051_a_click_on_the_mode_of_the_menu_above_the_graph_asks_for_it() {
    let mut f = Frames::of("colours-toolbar", desk());
    f.compact = false;
    f.screen = Vec2::new(900.0, 700.0);
    f.frame(vec![]);
    let button = f.at("Colours: Off");
    f.click_at(button);
    f.frame(vec![]);
    f.frame(vec![]);
    let at = f.at("Age");
    assert!(matches!(f.click_at(at), Some(GraphClick::Colours(Mode::Age))));
}

// spec: LINK-067
#[test]
fn link_067_a_type_value_of_the_vault_is_listed_with_its_count_switched_and_coloured_like_any_type() {
    let files = vec![typed("R1", "recipe", None, &["R2"]), typed("R2", "recipe", None, &[]), typed("T1", "trip", None, &["R1"]), ("Plain.md".to_string(), "[[T1]]".to_string())];
    let (v, _dir) = vault_of("values-filter", &files);
    let mut registry = Registry::new(&[]);
    registry.learn(&v.type_values(), &[]);
    let mut g = GraphView::new(false);
    g.types = registry.clone();
    g.rebuild(&v);
    let listed: Vec<(&str, &str, usize)> = g.facts.types.iter().map(|t| (t.id.as_str(), t.name.as_str(), t.count)).collect();
    assert_eq!(listed, [("note", "Notes", 1), ("value:recipe", "recipe", 2), ("value:trip", "trip", 1)], "after Shale's types, with their counts");
    g.set_colours(Mode::Type);
    assert_eq!(fill_of(&g, "R1"), Some(registry.colour("value:recipe", &[], &crate::theme::palette())));
    assert_eq!(legend(&g), ["Notes", "recipe", "trip"], "the legend names the value");
    g.filter = GraphFilter { types_off: vec!["value:recipe".into()], ..Default::default() };
    g.rebuild(&v);
    assert_eq!(labels(&g), ["Plain", "T1"], "a value that is off takes its notes out like any type");
}
