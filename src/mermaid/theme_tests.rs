use super::*;

// spec: MERM-022
#[test]
fn merm_022_css_colours_are_read_in_every_form_a_diagram_uses() {
    assert_eq!(css_color("#fff"), Some(Rgba([255, 255, 255, 255])));
    assert_eq!(css_color("#F8FAFC"), Some(Rgba([0xf8, 0xfa, 0xfc, 255])));
    assert_eq!(css_color("#11223344"), Some(Rgba([0x11, 0x22, 0x33, 0x44])));
    assert_eq!(css_color("#abcd"), Some(Rgba([0xaa, 0xbb, 0xcc, 0xdd])));
    assert_eq!(css_color("rgb(255, 0, 128)"), Some(Rgba([255, 0, 128, 255])));
    assert_eq!(css_color("rgba(248,250,252, 0.92)"), Some(Rgba([248, 250, 252, 235])));
    assert_eq!(css_color("hsl(0, 100%, 50%)"), Some(Rgba([255, 0, 0, 255])));
    assert_eq!(css_color("hsl(240, 60%, 86.2745098039%)"), Some(Rgba([200, 200, 240, 255])));
    assert_eq!(css_color("  Red "), Some(Rgba([255, 0, 0, 255])));
    assert_eq!(css_color("none"), Some(Rgba::TRANSPARENT));
    assert_eq!(css_color("transparent"), Some(Rgba::TRANSPARENT));
}

// spec: MERM-022
#[test]
fn merm_022_what_is_not_a_colour_is_not_read() {
    for bad in ["", "#12", "#ggg", "rgb(1,2)", "rgb(a,b,c)", "var(--x)", "url(#a)", "notacolour", "hsl(1)"] {
        assert_eq!(css_color(bad), None, "{bad}");
    }
}

// spec: MERM-022
#[test]
fn merm_022_the_shale_colours_become_the_crates_theme_in_the_light_and_the_dark_theme() {
    let light = crate_theme(&Colors::light());
    let dark = crate_theme(&Colors::dark());
    assert_eq!(light.primary_color, Colors::light().node_fill.hex());
    assert_eq!(dark.primary_color, Colors::dark().node_fill.hex());
    assert_eq!(light.primary_text_color, Colors::light().text.hex());
    assert_ne!(light.line_color, dark.line_color);
    assert_eq!(dark.sequence_note_fill, Colors::dark().note_fill.hex());
    // every colour of the crate's theme that the painter reads is one we can read back
    for c in [&light.background, &light.primary_color, &light.primary_text_color, &light.primary_border_color, &light.line_color, &light.cluster_background, &light.cluster_border, &light.edge_label_background, &light.sequence_note_fill] {
        assert!(css_color(c).is_some(), "{c}");
    }
}

// spec: MERM-022
#[test]
fn merm_022_pie_slices_get_the_shale_palette_not_the_crates_near_white_one() {
    let t = crate_theme(&Colors::light());
    assert_eq!(t.pie_colors[0], PIE_LIGHT[0]);
    assert_eq!(crate_theme(&Colors::dark()).pie_colors[0], PIE_DARK[0]);
    let distinct: std::collections::HashSet<_> = PIE_LIGHT.iter().chain(PIE_DARK.iter()).collect();
    assert_eq!(distinct.len(), 24, "twelve distinct colours for each theme");
    assert!(PIE_LIGHT.iter().all(|c| css_color(c).is_some_and(|c| c.luma() < 0.85)), "no slice is near white on a light page");
}

// spec: CFG-061
#[test]
fn cfg_061_the_colours_follow_the_shale_palette_of_the_theme_that_is_on() {
    let p = crate::theme::palette();
    let c = Colors::from_palette(&p);
    assert_eq!(c.dark, p.dark);
    assert_eq!(c.text.0[..3], [p.text.r(), p.text.g(), p.text.b()]);
    assert_eq!(c.background.0[..3], [p.bg_primary.r(), p.bg_primary.g(), p.bg_primary.b()]);
}
