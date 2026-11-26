//! The custom callout types of a vault (EDIT-162): the checks of the table, the words they add to the
//! parser, the colours and icons they get, and the settings file that holds them. The list is one per
//! process, so every test that sets it holds `test_lock`.

use super::custom::{check, parse_colour, set, test_lock, CustomType, MAX_TYPES};
use super::icons;
use super::model::find;
use super::palette::{tokens, tokens_of_hue, BAR_CONTRAST};
use super::{parse_head, Kind};
use crate::theme::Palette;
use crate::themes::{contrast, Themes, TEXT_CONTRAST};
use crate::thesis::Lang;
use eframe::egui::Color32;

fn entry(name: &str, colour: &str, icon: &str, aliases: &[&str]) -> CustomType {
    CustomType { name: name.into(), colour: colour.into(), icon: icon.into(), aliases: aliases.iter().map(|a| a.to_string()).collect() }
}

fn idea() -> CustomType {
    entry("idea", "#e0a030", "tip", &["lightbulb", "Spark"])
}

// spec: EDIT-162
#[test]
fn edit_162_a_colour_is_three_or_six_hex_digits_after_a_hash() {
    assert_eq!(parse_colour("#e0a030"), Some([0xe0, 0xa0, 0x30]));
    assert_eq!(parse_colour(" #FA0 "), Some([0xff, 0xaa, 0x00]));
    for bad in ["", "e0a030", "#e0a03", "#e0a0300", "#gg0000", "#é0a03", "red"] {
        assert_eq!(parse_colour(bad), None, "{bad:?}");
    }
}

// spec: EDIT-162
#[test]
fn edit_162_a_good_entry_is_valid_with_its_words_in_lower_case_and_an_empty_icon_is_a_note() {
    let c = check(&[idea(), entry("Plain", "#123", "", &[])]);
    assert_eq!(c.problems, vec![Vec::<String>::new(); 2]);
    let (_, r) = &c.valid[0];
    assert_eq!((r.name.as_str(), r.hue, r.icon), ("idea", [0xe0, 0xa0, 0x30], Kind::Tip));
    assert_eq!(r.words, ["idea", "lightbulb", "spark"]);
    assert_eq!(c.valid[1].1.icon, Kind::Note);
    assert_eq!(c.valid[1].1.words, ["plain"]);
}

// spec: EDIT-162
#[test]
fn edit_162_an_invalid_entry_is_skipped_with_its_problem_in_words_and_the_others_still_work() {
    let c = check(&[
        entry("bad colour", "#e0a030", "tip", &[]),
        entry("nocolour", "orange", "tip", &[]),
        entry("noshape", "#e0a030", "rocket", &[]),
        entry("", "#e0a030", "tip", &[]),
        entry("a]b", "#e0a030", "tip", &[]),
        entry(&"x".repeat(33), "#e0a030", "tip", &[]),
        idea(),
    ]);
    assert_eq!(c.valid.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [6], "only the good one works");
    let say = |i: usize| c.problems[i].join(" ");
    assert!(say(0).contains("one word"), "{}", say(0));
    assert!(say(1).contains("#rrggbb"), "{}", say(1));
    assert!(say(2).contains("not the name of a shape"), "{}", say(2));
    assert!(say(3).contains("one word") && say(4).contains("one word") && say(5).contains("one word"));
    assert!(c.problems[6].is_empty());
}

// spec: EDIT-162
#[test]
fn edit_162_the_built_in_wins_a_name_is_refused_and_an_alias_is_dropped() {
    let c = check(&[entry("Note", "#e0a030", "tip", &[]), entry("TLDR", "#e0a030", "tip", &[]), entry("carousel", "#e0a030", "tip", &[]), entry("idea", "#e0a030", "tip", &["warning", "Caution", "ok", "bright"])]);
    assert_eq!(c.valid.len(), 1);
    for p in &c.problems[..3] {
        assert!(p[0].contains("built-in type; the built-in one wins"), "{p:?}");
    }
    assert_eq!(c.valid[0].1.words, ["idea", "ok", "bright"], "the aliases of built-in words are dropped, the others stay");
    assert_eq!(c.problems[3].len(), 2);
    assert!(c.problems[3][0].contains("\"warning\" is dropped"));
}

// spec: EDIT-162
#[test]
fn edit_162_a_duplicate_name_is_invalid_and_an_alias_of_an_earlier_entry_is_dropped() {
    let c = check(&[idea(), entry("IDEA", "#102030", "bug", &[]), entry("other", "#102030", "bug", &["lightbulb", "own"]), entry("a b", "#102030", "bug", &["x y"])]);
    assert_eq!(c.valid.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0, 2]);
    assert!(c.problems[1][0].contains("already the name of an earlier type"));
    assert_eq!(c.valid[1].1.words, ["other", "own"]);
    assert!(c.problems[2][0].contains("\"lightbulb\" is dropped"));
    assert!(c.problems[3].iter().any(|p| p.contains("one word")));
}

// spec: EDIT-162
#[test]
fn edit_162_only_the_first_64_entries_count() {
    let many: Vec<CustomType> = (0..MAX_TYPES + 2).map(|i| entry(&format!("t{i}"), "#336699", "note", &[])).collect();
    let c = check(&many);
    assert_eq!(c.valid.len(), MAX_TYPES);
    assert!(c.problems[MAX_TYPES].join(" ").contains("first 64"));
    assert!(c.problems[MAX_TYPES - 1].is_empty());
}

// spec: EDIT-162
#[test]
fn edit_162_the_words_of_the_table_are_read_by_the_parser_after_the_built_in_ones() {
    let _g = test_lock();
    set(&[idea(), entry("note", "#102030", "bug", &[]), entry("Tip2", "#102030", "bug", &["info"])]);
    let kind = |w: &str| parse_head(&format!("[!{w}] T")).unwrap().0;
    assert_eq!(kind("idea"), Kind::Custom(0));
    assert_eq!(kind("IDEA"), Kind::Custom(0), "not case-sensitive");
    assert_eq!(kind("lightbulb"), Kind::Custom(0));
    assert_eq!(kind("spark"), Kind::Custom(0));
    assert_eq!(kind("tip2"), Kind::Custom(1), "the entry that was refused leaves no gap in the numbers");
    assert_eq!(kind("note"), Kind::Note, "a built-in word is the built-in type");
    assert_eq!(kind("info"), Kind::Info);
    assert_eq!(kind("unknown"), Kind::Note);
    let c = find("> [!idea]- Mine\n> body\n");
    assert_eq!((c[0].kind, c[0].drawn_kind(), c[0].word.as_str()), (Kind::Custom(0), Kind::Custom(0), "idea"));
    set(&[]);
    assert_eq!(kind("idea"), Kind::Note, "with no table an unknown word is a note again");
}

// spec: EDIT-162
#[test]
fn edit_162_setting_the_same_table_again_changes_nothing_and_another_changes_the_generation() {
    let _g = test_lock();
    set(&[]);
    let before = super::custom::generation();
    set(&[]);
    set(&[entry("bad", "x", "tip", &[])]);
    assert_eq!(super::custom::generation(), before, "no valid entry, no change");
    set(&[idea()]);
    let one = super::custom::generation();
    assert!(one > before);
    set(&[idea()]);
    assert_eq!(super::custom::generation(), one);
    set(&[entry("idea", "#e0a030", "bug", &[])]);
    assert!(super::custom::generation() > one, "another icon is another list");
    set(&[]);
}

// spec: EDIT-162
#[test]
fn edit_162_a_callout_with_no_title_shows_the_name_with_a_capital_in_every_language() {
    let _g = test_lock();
    set(&[idea(), entry("überall", "#336699", "note", &[])]);
    let c = find("> [!idea]\n> x\n\n> [!überall]\n> y\n");
    assert_eq!(c[0].shown_title(Lang::En), "Idea");
    assert_eq!(c[0].shown_title(Lang::De), "Idea");
    assert_eq!(c[1].shown_title(Lang::En), "Überall");
    assert_eq!(find("> [!idea] Mine\n")[0].shown_title(Lang::En), "Mine");
    // a Custom kind left over from before the list changed is drawn as a note
    let stale = Kind::Custom(9);
    assert_eq!((stale.name(Lang::De), stale.shape()), ("Hinweis".to_string(), Kind::Note));
    assert_eq!(Kind::Tip.name(Lang::De), "Tipp");
    assert_eq!(Kind::Custom(0).label(Lang::En), "");
    set(&[]);
}

// spec: EDIT-162
#[test]
fn edit_162_the_icon_is_the_shape_of_the_built_in_type_it_names() {
    let _g = test_lock();
    set(&[idea(), entry("plain", "#336699", "", &[])]);
    assert_eq!(Kind::Custom(0).shape(), Kind::Tip);
    assert_eq!(icons::path(Kind::Custom(0)), icons::path(Kind::Tip));
    assert_eq!(icons::path(Kind::Custom(1)), icons::path(Kind::Note));
    set(&[]);
}

fn palettes() -> Vec<(String, Palette)> {
    Themes::load(None).list.into_iter().map(|t| (t.name, t.palette)).collect()
}

// spec: EDIT-162, CFG-085
#[test]
fn edit_162_any_colour_is_adjusted_until_it_reads_in_every_theme() {
    let _g = test_lock();
    // colours that fail on one background or the other: near black, near white, the background colour of a theme, mid grey
    let hues = ["#000000", "#ffffff", "#0a0a0a", "#f8f8f8", "#808080", "#ff00ff", "#ffff00", "#1e1e2e", "#fdf6e3"];
    for (theme, p) in palettes() {
        for hue in hues {
            let [r, g, b] = parse_colour(hue).unwrap();
            let t = tokens_of_hue(&p, Color32::from_rgb(r, g, b));
            let mut bad = vec![];
            for (what, fg, bg, min) in
                [("title on tint", t.title, t.tint, TEXT_CONTRAST), ("text on tint", p.text, t.tint, TEXT_CONTRAST), ("bar on bg_primary", t.bar, p.bg_primary, BAR_CONTRAST), ("bar on bg_secondary", t.bar, p.bg_secondary, BAR_CONTRAST)]
            {
                if contrast(fg, bg) < min {
                    bad.push(format!("{what}: {:.2}", contrast(fg, bg)));
                }
            }
            assert!(bad.is_empty(), "{theme} {hue}: {bad:?}");
        }
    }
    // and a Custom kind goes through the same derivation, the colour of its table standing for the hue
    set(&[entry("idea", "#e0a030", "tip", &[])]);
    let p = &palettes()[0].1;
    assert_eq!(tokens(p, Kind::Custom(0)), tokens_of_hue(p, Color32::from_rgb(0xe0, 0xa0, 0x30)));
    assert_eq!(tokens(p, Kind::Custom(7)), tokens(p, Kind::Note), "a stale kind gets the colours of a note");
    set(&[]);
}

// spec: EDIT-162
#[test]
fn edit_162_the_table_is_a_key_of_the_vault_settings_left_out_while_empty_and_a_bad_entry_does_not_spoil_the_file() {
    use crate::vault_state::{VaultSettings, Versioned};
    let bytes = crate::vault_state::to_bytes(&VaultSettings::default());
    assert!(!String::from_utf8(bytes).unwrap().contains("callout_types"), "left out while empty");
    let s = VaultSettings { callout_types: vec![idea()], ..VaultSettings::default() };
    let bytes = crate::vault_state::to_bytes(&s);
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(text.contains("\"callout_types\"") && text.contains("\"colour\": \"#e0a030\"") && text.contains("\"lightbulb\""), "{text}");
    let (back, _): (VaultSettings, bool) = crate::vault_state::parse(&bytes).unwrap();
    assert_eq!(back.callout_types, vec![idea()]);
    // an entry that lacks a key, or has an unknown one, is read with what it has; the checks then skip it
    let json = format!(r##"{{"version": {}, "callout_types": [{{"name": "half"}}, {{"name": "full", "colour": "#102030", "future": 1}}]}}"##, VaultSettings::CURRENT);
    let (read, _): (VaultSettings, bool) = crate::vault_state::parse(json.as_bytes()).unwrap();
    assert_eq!(read.callout_types.len(), 2);
    let c = check(&read.callout_types);
    assert_eq!(c.valid.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [1]);
    assert!(c.problems[0].join(" ").contains("#rrggbb"));
}
