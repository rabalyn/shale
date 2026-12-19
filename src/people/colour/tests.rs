//! Person colours (PPL-004 to PPL-006, PPL-010, PPL-011): who is a person, the own colour, the palette in every theme, what is drawn, the
//! snapshot the views ask and the setting. The automatic colours are tested in `auto_tests.rs`, the card in `card_tests.rs`.

#![cfg(test)]

use super::auto::Assigned;
use super::*;
use crate::callout::palette::BAR_CONTRAST;
use crate::themes::{contrast, Themes, TEXT_CONTRAST};
use crate::vault::Vault;
use crate::vault_state::VaultSettings;
use std::path::PathBuf;

/// The distance below which two colours of the palette would read alike: CIE76 ΔE in CIE L*a*b* (D65), PPL-006.
const MIN_DISTANCE: f32 = 12.0;

fn lab(c: Color32) -> [f32; 3] {
    let lin = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(c.r()), lin(c.g()), lin(c.b()));
    let x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    let y = 0.2126729 * r + 0.7151522 * g + 0.072175 * b;
    let z = (0.0193339 * r + 0.119192 * g + 0.9503041 * b) / 1.08883;
    let f = |t: f32| if t > 216.0 / 24389.0 { t.cbrt() } else { (24389.0 / 27.0 * t + 16.0) / 116.0 };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

fn distance(a: Color32, b: Color32) -> f32 {
    let (a, b) = (lab(a), lab(b));
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

fn all_themes() -> Vec<(String, Palette)> {
    Themes::load(None).list.into_iter().map(|t| (t.name, t.palette)).collect()
}

/// What is wrong with the 12 hues in the theme `p`, as lines of text.
fn problems(p: &Palette) -> Vec<String> {
    let mut bad = vec![];
    let hues: Vec<Hue> = (0..palette::NAMES.len() as u8).map(Hue::Named).collect();
    for h in &hues {
        let (text, surface) = (h.text(p), h.surface(p));
        for (what, bg) in [("bg_primary", p.bg_primary), ("bg_secondary", p.bg_secondary), ("code_bg", p.code_bg), ("selection_bg", p.selection_bg)] {
            if contrast(text, bg) < TEXT_CONTRAST {
                bad.push(format!("{} text on {what}: {:.2}", h.name(), contrast(text, bg)));
            }
        }
        for (what, bg) in [("bg_primary", p.bg_primary), ("bg_secondary", p.bg_secondary)] {
            if contrast(surface, bg) < BAR_CONTRAST {
                bad.push(format!("{} surface on {what}: {:.2}", h.name(), contrast(surface, bg)));
            }
        }
    }
    for (i, a) in hues.iter().enumerate() {
        for b in &hues[i + 1..] {
            for (form, d) in [("text", distance(a.text(p), b.text(p))), ("surface", distance(a.surface(p), b.surface(p)))] {
                if d < MIN_DISTANCE {
                    bad.push(format!("{} and {} read alike as {form}: {d:.1} < {MIN_DISTANCE}", a.name(), b.name()));
                }
            }
        }
    }
    bad
}

// spec: PPL-006
#[test]
fn ppl_006_the_palette_has_twelve_named_hues_and_a_name_is_read_in_any_case() {
    assert_eq!(palette::NAMES, ["red", "orange", "amber", "lime", "green", "teal", "cyan", "blue", "indigo", "violet", "magenta", "pink"]);
    for (i, n) in palette::NAMES.iter().enumerate() {
        assert_eq!(Hue::parse(n), Some(Hue::Named(i as u8)));
        assert_eq!(Hue::parse(&n.to_uppercase()), Some(Hue::Named(i as u8)));
        assert_eq!(Hue::Named(i as u8).name(), *n);
    }
    let mut bases: Vec<[u8; 3]> = (0..12).map(palette::base).collect();
    bases.sort_unstable();
    bases.dedup();
    assert_eq!(bases.len(), 12);
}

// spec: PPL-006
#[test]
fn ppl_006_every_hue_reads_in_every_builtin_theme_and_the_twelve_stay_apart() {
    let themes = all_themes();
    assert!(themes.len() >= 9);
    let mut all = vec![];
    for (name, p) in &themes {
        all.extend(problems(p).into_iter().map(|f| format!("{name}: {f}")));
    }
    assert!(all.is_empty(), "{}", all.join("\n"));
}

// spec: PPL-006
#[test]
fn ppl_006_a_user_theme_gets_the_same_derivation() {
    // a loud terminal theme: pastel colours on a light background
    let guard = test_dir::TestDir::new("person-colours-theme");
    let dir = guard.path().to_path_buf();
    let text = "[colors.primary]\nbackground = '#f6f0f0'\nforeground = '#6a5a6a'\n[colors.normal]\nblack = '#000000'\nred = '#ff9090'\ngreen = '#a0ff90'\nyellow = '#ffff90'\nblue = '#90a0ff'\nmagenta = '#ff80c0'\ncyan = '#90ffff'\nwhite = '#ffffff'\n";
    crate::fsutil::write_atomic(&dir.join("Loud.toml"), text.as_bytes()).unwrap();
    let themes = Themes::load(Some(&dir));
    assert!(themes.errors.is_empty(), "{:?}", themes.errors);
    let p = themes.get("Loud").expect("the user theme").palette;
    assert_eq!(problems(&p), Vec::<String>::new());
}

// spec: PPL-006
#[test]
fn ppl_006_a_hex_colour_of_the_person_is_lifted_until_it_reads_in_every_theme() {
    // the worst cases: yellow on a light theme, a dark blue on a dark one
    for (name, p) in all_themes() {
        for hex in ["#ffff00", "#000080", "#ffffff", "#000000"] {
            let h = Hue::parse(hex).unwrap();
            for bg in [p.bg_primary, p.bg_secondary, p.code_bg, p.selection_bg] {
                assert!(contrast(h.text(&p), bg) >= TEXT_CONTRAST, "{name}: {hex} as text");
            }
            for bg in [p.bg_primary, p.bg_secondary] {
                assert!(contrast(h.surface(&p), bg) >= BAR_CONTRAST, "{name}: {hex} as surface");
            }
        }
    }
}

// spec: PPL-006
#[test]
fn ppl_006_the_export_forms_are_fixed_and_read_on_paper_and_on_the_dark_site() {
    let paper_bg = crate::callout::palette::print_palette();
    let site_dark_bg = Palette::shale();
    for i in 0..12u8 {
        let h = Hue::Named(i);
        let c = h.paper();
        let (colour, dark) = (Color32::from_rgb(c[0], c[1], c[2]), Hue::parse(&h.site_dark_hex()).unwrap().base());
        assert!(contrast(colour, paper_bg.bg_primary) >= TEXT_CONTRAST && contrast(colour, paper_bg.bg_secondary) >= TEXT_CONTRAST, "{} on paper", h.name());
        assert!(contrast(Color32::from_rgb(dark[0], dark[1], dark[2]), site_dark_bg.bg_primary) >= TEXT_CONTRAST, "{} on the dark site", h.name());
        let hex = h.paper_hex();
        assert!(hex.len() == 7 && hex.starts_with('#') && hex[1..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)), "lowercase #rrggbb: {hex}");
        assert_eq!(Hue::parse(&hex).map(Hue::base), Some(c), "the hex is the colour");
    }
    // the same whatever the theme of the window: the forms do not ask for it
    let c = Colour { own: Hue::parse("blue"), ..Default::default() };
    assert_eq!((c.site_light_hex(), c.paper_hex()), (c.paper_hex(), Some(Hue::Named(7).paper_hex())));
    assert_eq!(c.site_dark_hex(), Some(Hue::Named(7).site_dark_hex()));
    assert_eq!(c.paper(), Some(Hue::Named(7).paper()));
}

// spec: PPL-005
#[test]
fn ppl_005_a_colour_is_a_palette_name_or_exactly_six_hex_digits_after_a_hash() {
    for (text, want) in [("red", Some(Hue::Named(0))), (" Pink ", Some(Hue::Named(11))), ("#e0a030", Some(Hue::Custom([0xe0, 0xa0, 0x30]))), ("#E0A030", Some(Hue::Custom([0xe0, 0xa0, 0x30])))] {
        assert_eq!(Hue::parse(text), want, "{text:?}");
    }
    for bad in ["", "#", "#fff", "#e0a03", "#e0a0300", "e0a030", "#e0a03g", "#+1+1+1", "#e0 a03", "rgb(1,2,3)", "blu", "red blue", "#é0a030"] {
        assert_eq!(Hue::parse(bad), None, "{bad:?}");
    }
    assert_eq!(Hue::Custom([0xe0, 0xa0, 0x30]).name(), "#e0a030");
}

// spec: PPL-005
#[test]
fn ppl_005_the_key_is_colour_then_color_and_a_value_that_is_no_colour_is_ignored() {
    let note = |front: &str| format!("---\n{front}\n---\n\n# Anna\n");
    assert_eq!(own_of(&note("colour: blue")), Own::Is(Hue::Named(7)));
    assert_eq!(own_of(&note("color: \"#ff8800\"")), Own::Is(Hue::Custom([255, 136, 0])));
    assert_eq!(own_of(&note("colour: teal\ncolor: red")), Own::Is(Hue::Named(5)), "colour first");
    assert_eq!(own_of(&note("color: red\ncolour: teal")), Own::Is(Hue::Named(5)), "whatever the order in the note");
    assert_eq!(own_entry(&note("color: red")), Some(("color", "red".to_string())));
    assert_eq!(own_entry(&note("colour: \ncolor: red")), Some(("color", "red".to_string())), "an empty value is none");
    assert_eq!(own_of(&note("colour: chartreuse")), Own::Invalid("chartreuse".into()));
    assert_eq!(own_of(&note("colour: \"#fff\"")), Own::Invalid("#fff".into()));
    for unset in [note("title: x"), "# no front matter\ncolour: red\n".to_string(), String::new(), note("colour:")] {
        assert_eq!(own_of(&unset), Own::Unset, "{unset:?}");
    }
}

// spec: PPL-004
#[test]
fn ppl_004_a_person_note_is_in_an_address_book_or_has_the_type_person() {
    let books = ["Adressbuch".to_string(), "Kunden/Intern".to_string()];
    let typed = "---\ntype: person\n---\n";
    let plain = "# Note\n";
    for (rel, text, want) in [
        ("Adressbuch/Anna.md", plain, true),
        ("adressbuch/Anna.md", plain, true),
        ("Kunden/Intern/Deep/Bob.md", plain, true),
        ("Other/Carl.md", typed, true),
        ("Adressbuch/Dee.md", typed, true),
        ("Other/Eve.md", "---\ntype: \"person\"\ntags: [x]\n---\n", true),
        ("Other/Fay.md", "---\ntype: email\n---\n", false),
        ("Other/Gus.md", "# Gus\n\ntype: person\n", false),
        ("Adressbuchs/Hal.md", plain, false),
        ("Kunden/Ivy.md", plain, false),
        // a group of an address book is no person (PPL-039)
        ("Adressbuch/Team A.md", "---\ntype: group\nmembers:\n  - \"[[Anna]]\"\n---\n", false),
        ("Adressbuch/Team B.md", "---\nmembers: [\"[[Anna]]\"]\n---\n", false),
    ] {
        let rel: PathBuf = rel.split('/').collect();
        assert_eq!(is_person(&rel, text, &books), want, "{rel:?}");
    }
    assert!(is_person(Path::new("Other").join("x.md").as_path(), typed, &[] as &[String]), "the type alone is enough");
    // the one function behind the contact views: the type, the same test
    for text in [typed, plain, "---\ntype: person", ""] {
        assert_eq!(crate::contacts::contact_view::is_contact(text), typed_person(text), "{text:?}");
    }
}

// spec: PPL-004
#[test]
fn ppl_004_the_matrix_ids_of_a_note_are_found_like_its_addresses() {
    let text = "@anna:matrix.example.org, (@Bob:Example.com) and a@b.de or @:x.org, @nobody, @x:, @a:b";
    assert_eq!(matrix_ids_in(text), ["@anna:matrix.example.org", "@bob:example.com"]);
    assert_eq!(matrix_ids_in("**@carl_1:chat.org:8448.** and @carl_1:chat.org:8448"), ["@carl_1:chat.org:8448"], "a port, no sentence dot, once");
    assert!(matrix_ids_in("mail anna@example.org").is_empty());
}

// spec: PPL-010
#[test]
fn ppl_010_the_personal_colour_is_the_own_else_the_automatic_and_a_group_colour_splits_it() {
    let (red, blue, green) = (Hue::Named(0), Hue::Named(7), Hue::Named(4));
    let p = Palette::shale();
    // none
    let none = Colour::default();
    assert!(none.is_none() && none.shape() == Shape::None && none.one().is_none() && none.source() == Source::None);
    assert!(none.text(&p).is_none() && none.surface(&p).is_none() && none.paper().is_none() && none.paper_hex().is_none() && none.site_dark_hex().is_none());
    // own beats automatic
    let c = Colour { own: Some(red), auto: Some(blue), group: None };
    assert_eq!((c.personal(), c.one(), c.source(), c.shape()), (Some(red), Some(red), Source::Own, Shape::One(red)));
    // automatic alone
    let c = Colour { auto: Some(blue), ..Default::default() };
    assert_eq!((c.personal(), c.source(), c.shape()), (Some(blue), Source::Auto, Shape::One(blue)));
    // a group alone is drawn as one colour
    let c = Colour { group: Some(green), ..Default::default() };
    assert_eq!((c.personal(), c.one(), c.source(), c.shape()), (None, Some(green), Source::Group, Shape::One(green)));
    // a group and a personal colour: split where there is a surface, the personal one where one colour fits
    let c = Colour { own: Some(red), group: Some(green), auto: None };
    assert_eq!(c.shape(), Shape::Split { group: green, personal: red });
    assert_eq!(c.surface(&p), Some(Surface::Split { left: green.surface(&p), right: red.surface(&p) }));
    assert_eq!((c.one(), c.text(&p)), (Some(red), Some(red.text(&p))));
    assert_eq!((c.paper_hex(), c.site_light_hex(), c.site_dark_hex()), (Some(red.paper_hex()), Some(red.paper_hex()), Some(red.site_dark_hex())));
    let c = Colour { auto: Some(blue), group: Some(green), own: None };
    assert_eq!(c.shape(), Shape::Split { group: green, personal: blue });
    assert_eq!(c.surface(&p).map(|s| matches!(s, Surface::Split { .. })), Some(true));
}

/// A vault of people: Anna (own colour, an alias, an address, a Matrix id), Bob (none of his own), Cy (`color` with a hex), Dee (outside the
/// address books, by her type), a note that is no person and a person with no colour.
fn people_vault(tag: &str) -> (Vault, test_dir::TestDir) {
    let d = test_dir::TestDir::new(&format!("person-colours-{tag}"));
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(d.join(rel).parent().unwrap()).unwrap();
        std::fs::write(d.join(rel), text).unwrap();
    };
    write("Adressbuch/Anna Berg.md", "---\ncolour: Blue\naliases: [Annie]\n---\n\nanna@example.org\n@anna:matrix.example.org\n");
    write("Adressbuch/Bob Berg.md", "# Bob\n\nBob <bob@example.org>\n");
    write("Adressbuch/Cy.md", "---\ncolor: \"#12ab9c\"\n---\n\ncy@example.org\n");
    write("Other/Dee.md", "---\ntype: person\ncolour: pink\n---\n\n@dee:chat.example\n");
    write("Adressbuch/Eli.md", "# Eli\n");
    write("Notes/Plain.md", "---\ncolour: red\n---\n\nplain@example.org\n");
    (Vault::open(&d).unwrap(), d)
}

fn books() -> Vec<String> {
    vec!["Adressbuch".to_string()]
}

fn p(s: &str) -> PathBuf {
    s.split('/').collect()
}

// spec: PPL-005, PPL-010
#[test]
fn ppl_010_the_resolver_finds_a_person_by_path_address_matrix_id_name_and_alias() {
    let (v, _d) = people_vault("lookup");
    let bob = "Adressbuch/Bob Berg.md";
    let mut state = State::with_assigned(Assigned { people: [(bob.to_string(), 3)].into() });
    state.refresh(Some(&v), Mode::Auto, &books());
    let blue = Colour { own: Some(Hue::Named(7)), ..Default::default() };
    // by path, address (any case, `mailto:`), Matrix id (any case), name (`Berg, Anna` is `Anna Berg`) and alias
    assert_eq!(of_path(&p("Adressbuch/Anna Berg.md")), blue);
    assert_eq!(of_email("Anna@Example.org"), blue);
    assert_eq!(of_email("mailto:anna@example.org"), blue);
    assert_eq!(of_matrix("@ANNA:matrix.example.org"), blue);
    assert_eq!(of_name("anna berg"), blue);
    assert_eq!(of_name("Berg, Anna"), blue);
    assert_eq!(of_name("Annie"), blue);
    // the own colour of a hex, from the key `color`, and a person outside the address books by their type
    assert_eq!(of_path(&p("Adressbuch/Cy.md")).own, Some(Hue::Custom([0x12, 0xab, 0x9c])));
    assert_eq!(of_email("cy@example.org").own, of_path(&p("Adressbuch/Cy.md")).own);
    assert_eq!(of_path(&p("Other/Dee.md")).own, Some(Hue::Named(11)));
    assert_eq!(of_matrix("@dee:chat.example").own, Some(Hue::Named(11)));
    // the automatic colour of the cache, for a person with no own one
    assert_eq!(of_path(&p(bob)), Colour { auto: Some(Hue::Named(3)), ..Default::default() });
    assert_eq!(of_email("bob@example.org").source(), Source::Auto);
    // a person with no colour, a note that is no person and what is not known: none
    for none in [of_path(&p("Adressbuch/Eli.md")), of_path(&p("Notes/Plain.md")), of_email("plain@example.org"), of_email("nobody@example.org"), of_matrix("@nobody:x.org"), of_name(""), of_name("Nobody")] {
        assert!(none.is_none());
    }
    // who is a person is known for every one of them
    assert!(is_person_note(&p("Adressbuch/Eli.md")) && is_person_note(&p("Other/Dee.md")) && !is_person_note(&p("Notes/Plain.md")));
}

// spec: PPL-011
#[test]
fn ppl_011_set_gives_no_automatic_colours_and_off_gives_no_colours_at_all() {
    let (v, _d) = people_vault("modes");
    let bob = p("Adressbuch/Bob Berg.md");
    let assigned = Assigned { people: [("Adressbuch/Bob Berg.md".to_string(), 3), ("Adressbuch/Anna Berg.md".to_string(), 1)].into() };
    let mut state = State::with_assigned(assigned);
    state.refresh(Some(&v), Mode::Auto, &books());
    let auto_generation = generation();
    assert_eq!((mode(), of_path(&bob).auto, of_path(&p("Adressbuch/Anna Berg.md")).auto), (Mode::Auto, Some(Hue::Named(3)), None), "an own colour takes the place of an automatic one");
    // the same state, the other setting: the snapshot is made again
    state.refresh(Some(&v), Mode::Set, &books());
    assert_ne!(generation(), auto_generation);
    assert_eq!((mode(), of_path(&bob).is_none(), of_path(&p("Adressbuch/Anna Berg.md")).own), (Mode::Set, true, Some(Hue::Named(7))));
    state.refresh(Some(&v), Mode::Off, &books());
    assert_eq!(mode(), Mode::Off);
    for c in [of_path(&bob), of_path(&p("Adressbuch/Anna Berg.md")), of_email("anna@example.org"), of_matrix("@anna:matrix.example.org"), of_name("Anna Berg")] {
        assert!(c.is_none());
    }
    assert!(is_person_note(&bob), "still known as a person: the card says the colours are off");
    // nothing changed, nothing is made again
    let before = generation();
    state.refresh(Some(&v), Mode::Off, &books());
    assert_eq!(generation(), before);
    // a closed vault leaves none
    state.refresh(None, Mode::Off, &books());
    assert_ne!(generation(), before);
    assert!(!is_person_note(&bob));
}

// spec: PPL-011
#[test]
fn ppl_011_the_setting_is_auto_by_default_left_out_of_the_file_and_an_unknown_word_is_auto() {
    assert_eq!(Mode::default(), Mode::Auto);
    let none = serde_json::to_string(&VaultSettings::default()).unwrap();
    assert!(!none.contains("person_colours"), "{none}");
    for (word, mode) in [("auto", Mode::Auto), ("set", Mode::Set), ("off", Mode::Off), ("OFF", Mode::Off), ("later-version", Mode::Auto), ("", Mode::Auto)] {
        let s: VaultSettings = serde_json::from_str(&format!("{{\"person_colours\": \"{word}\"}}")).unwrap();
        assert_eq!(s.person_colours, mode, "{word:?}");
    }
    let s = VaultSettings { person_colours: Mode::Set, ..Default::default() };
    assert!(serde_json::to_string(&s).unwrap().contains("\"person_colours\":\"set\""));
    let s: VaultSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(s.person_colours, Mode::Auto, "a file of an older version");
    for m in Mode::ALL {
        assert_eq!(Mode::from(String::from(m)), m);
    }
}

// spec: PPL-008
#[test]
fn ppl_008_data_usage_lists_the_cache_and_clearing_it_loses_only_the_file() {
    use crate::data_usage::{caches::CacheId, Places};
    let d = test_dir::TestDir::new("person-colours-usage");
    assert_eq!(CacheId::PERSON_COLOURS.registry_key().to_string(), "shale/person_colours");
    assert_eq!(CacheId::PERSON_COLOURS.name(), "Person colours");
    assert!(CacheId::PERSON_COLOURS.kept_current(), "no retention: it is counted again");
    let mut places = Places::in_folder(&d.join("data"));
    places.vault = Some(d.path().to_path_buf());
    assert_eq!(crate::data_usage::stats(CacheId::PERSON_COLOURS, &places).unwrap().bytes, 0);
    super::auto::save_choice(&d, &Assigned { people: [("A.md".to_string(), 1)].into() });
    assert!(crate::data_usage::stats(CacheId::PERSON_COLOURS, &places).unwrap().bytes > 0);
    crate::data_usage::clear(CacheId::PERSON_COLOURS, &places, None).unwrap();
    assert!(!super::auto::file_in(&d).exists());
}
