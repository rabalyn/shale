use super::*;
use crate::mermaid::theme::crate_theme;
use serde_json::json;

fn base() -> (Theme, Colors) {
    let colors = Colors::light();
    (crate_theme(&colors), colors)
}

// spec: MERM-022
#[test]
fn merm_022_theme_variables_override_single_colours() {
    let (mut t, colors) = base();
    let applied = apply(&mut t, &colors, &json!({"themeVariables": {"primaryColor": "#ff0000", "lineColor": "rgb(0, 128, 0)", "noteBkgColor": "yellow"}}));
    assert_eq!(t.primary_color, "#ff0000");
    assert_eq!(t.line_color, "rgb(0, 128, 0)");
    assert_eq!(t.sequence_note_fill, "yellow");
    assert_eq!(applied.theme, None);
    assert_eq!(applied.variables.len(), 3);
    // what was not named is the Shale theme's
    assert_eq!(t.primary_border_color, colors.node_border.hex());
}

// spec: MERM-022
#[test]
fn merm_022_a_value_that_is_not_a_colour_or_a_name_that_is_unknown_is_ignored() {
    let (mut t, colors) = base();
    let before = t.clone();
    let applied = apply(&mut t, &colors, &json!({"theme": "no-such-theme", "themeVariables": {"primaryColor": "javascript:alert(1)", "fontFamily": "Comic Sans", "primaryTextColor": 7, "unknownVar": "#fff"}}));
    assert_eq!(t.primary_color, before.primary_color);
    assert_eq!(t.primary_text_color, before.primary_text_color);
    assert_eq!(t.font_family, before.font_family);
    assert_eq!(applied, Applied::default());
}

// spec: MERM-022
#[test]
fn merm_022_a_named_theme_replaces_the_colours_but_keeps_the_font_and_the_pie_palette_of_shale() {
    let (mut t, colors) = base();
    let font = (t.font_family.clone(), t.font_size);
    let applied = apply(&mut t, &colors, &json!({"theme": "dark"}));
    assert_eq!(applied.theme.as_deref(), Some("dark"));
    assert_ne!(t.primary_color, colors.node_fill.hex());
    assert_eq!((t.font_family.clone(), t.font_size), font);
    assert_eq!(t.pie_colors[0], PIE_DARK[0]);
    let (mut t, colors) = base();
    apply(&mut t, &colors, &json!({"theme": "forest"}));
    assert_eq!(t.pie_colors[0], PIE_LIGHT[0]);
}

// spec: MERM-022
#[test]
fn merm_022_the_variables_win_over_the_theme_and_pie_colours_can_be_set() {
    let (mut t, colors) = base();
    apply(&mut t, &colors, &json!({"theme": "neutral", "themeVariables": {"primaryColor": "#123456", "pie1": "#abcdef", "pie13": "#000000"}}));
    assert_eq!(t.primary_color, "#123456");
    assert_eq!(t.pie_colors[0], "#abcdef");
}

// spec: MERM-022
#[test]
fn merm_022_an_init_directive_of_a_block_reaches_the_paint_list() {
    use crate::mermaid::helper::{layout, Request, Response};
    use crate::mermaid::paint::{Item, Rgba};
    let text = "%%{init: {\"themeVariables\": {\"primaryColor\": \"#ff0000\"}}}%%\nflowchart TD\n  A[Start] --> B[End]\n";
    let Response::Drawn(list) = layout(&Request { text: text.to_string(), colors: Colors::light() }) else { panic!("drawn") };
    let red = Some(Rgba::opaque(255, 0, 0));
    assert!(list.items.iter().any(|i| matches!(i, Item::Rect { fill, .. } if *fill == red)), "a node is filled with the block's colour");
    let plain = "flowchart TD\n  A[Start] --> B[End]\n";
    let Response::Drawn(list) = layout(&Request { text: plain.to_string(), colors: Colors::light() }) else { panic!("drawn") };
    assert!(!list.items.iter().any(|i| matches!(i, Item::Rect { fill, .. } if *fill == red)));
}
