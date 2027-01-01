//! The keymap as a web page (KEY-060, rabalyn/shale#712): `docs/keymap/index.html` is the template
//! `docs/keymap/template.html` with the data of the program put in: the definable actions with their
//! default keys on Linux and Windows and on macOS (`keys::defs`), the categories, the places, and the
//! tables of `tables.rs` (fixed keys, keys the systems reserve). The page has no other source of keys, so it
//! cannot drift from the program; a test builds it and compares it with the checked-in file (run it with
//! `SHALE_UPDATE_KEYMAP=1` to write the file instead).

use super::default_layout::from_locale;
use super::layouts::{char_of, Layout, POSITIONS};
use super::model::{short_of, Category, Where};
use super::tables::{self, Match, Reserved};
use crate::keys::{defs, Keymap};
use serde_json::{json, Value};

const TEMPLATE: &str = include_str!("../../docs/keymap/template.html");

fn texts(km: &Keymap, d: &crate::keys::Def) -> Vec<String> {
    km.bindings(d.action).iter().map(|b| b.to_text()).collect()
}

/// The keymap of `km`'s system with the defaults of a layout.
fn lin_for(km: &Keymap, layout: Layout) -> Keymap {
    Keymap::from_overrides_on(&Default::default(), km.is_mac(), km.is_windows()).with_layout(Some(layout))
}

fn actions() -> Vec<Value> {
    let (lin, win, mac) = (Keymap::for_os(false), Keymap::for_windows(), Keymap::for_os(true));
    defs()
        .map(|d| {
            let mut row = json!({ "id": d.id, "label": d.label, "scope": format!("{:?}", Where::from(d.scope)), "cat": format!("{:?}", Category::of_def(d)), "short": short_of(d), "lin": texts(&lin, d), "mac": texts(&mac, d) });
            // Windows has keys of its own only where they differ from Linux's (KEY-019, CLIP-056): the page takes `lin` for it otherwise
            if texts(&win, d) != texts(&lin, d) {
                row["win"] = json!(texts(&win, d));
            }
            // a layout that types a default key only with AltGr has other defaults (KEY-069): the three systems' lists for it
            let mut lay = serde_json::Map::new();
            for l in Layout::ALL {
                let (l_lin, l_win, l_mac) = (lin_for(&lin, l), lin_for(&win, l), lin_for(&mac, l));
                if (texts(&l_lin, d), texts(&l_win, d), texts(&l_mac, d)) != (texts(&lin, d), texts(&win, d), texts(&mac, d)) {
                    lay.insert(l.id().to_string(), json!({ "l": texts(&l_lin, d), "w": texts(&l_win, d), "m": texts(&l_mac, d) }));
                }
            }
            if !lay.is_empty() {
                row["lay"] = Value::Object(lay);
            }
            row
        })
        .collect()
}

fn builtin() -> Vec<Value> {
    tables::builtins().map(|b| json!({ "c": b.keys, "p": b.systems, "label": b.label, "scope": format!("{:?}", b.scope), "cat": format!("{:?}", b.cat), "note": b.note })).collect()
}

fn reserved(table: &[Reserved]) -> Vec<Value> {
    table
        .iter()
        .map(|r| {
            let kind = match r.kind {
                Match::Exact => "exact",
                Match::AnyKeyWith => "any",
                Match::AnyCharWith => "char",
            };
            json!({ "keys": r.keys, "label": r.label, "kind": kind })
        })
        .collect()
}

/// The cells of the table of a layout on a PC or on a Mac, in the order of `positions`: plain, Shift, AltGr and AltGr with Shift (an empty
/// string for none).
fn cells(l: Layout, mac: bool) -> Vec<Value> {
    let text = |c: Option<char>| c.map(String::from).unwrap_or_default();
    l.slots(mac).iter().map(|s| json!([text(s.plain), text(s.shift), text(s.altgr), text(s.altgr_shift)])).collect()
}

/// The keyboard layouts (KEY-064, KEY-067, KEY-070): for each the cells of its table in the order of `positions` (plain, Shift, AltGr, AltGr with
/// Shift; an empty string for none), the legends of the key caps and the dead keys, and where a Mac has a table of its own the same three as `mcells`,
/// `mlegends` and `mdead`. The page places a key as `Layout::place` does and has no table of its own.
fn layouts() -> Vec<Value> {
    Layout::ALL
        .iter()
        .map(|l| {
            let legends = |mac: bool| POSITIONS.iter().map(|p| l.legend(mac, *p).unwrap_or_default()).collect::<Vec<String>>();
            let mut row = json!({ "id": l.id(), "name": l.name(), "about": l.about(), "iso": l.iso(), "dead": l.dead(false), "legends": legends(false), "cells": cells(*l, false) });
            if l.has_mac_table() {
                row["mcells"] = json!(cells(*l, true));
                row["mlegends"] = json!(legends(true));
                row["mdead"] = json!(l.dead(true));
            }
            row
        })
        .collect()
}

/// The names of the positions: the keys of the US keyboard that sit there (`F35` is the key left of Z of an ISO keyboard).
fn positions() -> Vec<String> {
    POSITIONS.iter().map(|p| p.name().to_string()).collect()
}

/// The sign each logical key types, for the keys that type one.
fn keychars() -> Value {
    let mut keys: Vec<eframe::egui::Key> = POSITIONS.to_vec();
    keys.extend([eframe::egui::Key::Plus, eframe::egui::Key::Colon, eframe::egui::Key::Pipe, eframe::egui::Key::Questionmark, eframe::egui::Key::Exclamationmark, eframe::egui::Key::OpenCurlyBracket, eframe::egui::Key::CloseCurlyBracket]);
    let map: std::collections::BTreeMap<String, String> = keys.into_iter().filter_map(|k| char_of(k).map(|c| (k.name().to_string(), c.to_string()))).collect();
    json!(map)
}

/// The layout the language of the browser starts with (KEY-066): the languages and regions `default_layout::from_locale` knows.
fn langs() -> Value {
    let codes = ["en", "en_GB", "en_IE", "en_AU", "en_NZ", "de", "fr", "fr_CH", "es", "es_US", "es_MX", "it", "sv", "fi", "nb", "nn", "no", "da"];
    let map: std::collections::BTreeMap<&str, &str> = codes.into_iter().filter_map(|c| from_locale(c).map(|l| (c, l.id()))).collect();
    json!(map)
}

/// `"name": [` and one item per line, so a change of one key is one line of the diff.
fn array(name: &str, items: &[Value]) -> String {
    let lines: Vec<String> = items.iter().map(|v| format!("  {v}")).collect();
    format!(" \"{name}\": [\n{}\n ]", lines.join(",\n"))
}

/// The `const DATA = …;` of the page.
fn data() -> String {
    let cats: Vec<Value> = Category::ALL.iter().map(|c| json!({ "id": format!("{c:?}"), "name": c.name() })).collect();
    let scopes: Vec<Value> = Where::ALL.iter().map(|w| json!({ "id": format!("{w:?}"), "label": w.label() })).collect();
    let parts = [
        array("actions", &actions()),
        array("cats", &cats),
        array("scopes", &scopes),
        array("builtin", &builtin()),
        array("reservedLinux", &reserved(tables::RESERVED_LINUX)),
        array("reservedWindows", &reserved(tables::RESERVED_WINDOWS)),
        array("reservedMacos", &reserved(tables::RESERVED_MACOS)),
        array("layouts", &layouts()),
        format!(" \"positions\": {}", json!(positions())),
        format!(" \"keychars\": {}", keychars()),
        format!(" \"langs\": {}", langs()),
    ];
    // no `</script>` can end the script early
    format!("const DATA = {{\n{}\n}};", parts.join(",\n")).replace("</", "<\\/")
}

/// The custom properties of the colours of the categories, for a light or a dark theme.
fn colours(dark: bool) -> String {
    Category::ALL
        .iter()
        .map(|c| {
            let [r, g, b] = c.colour(dark);
            format!("--c-{}: #{r:02x}{g:02x}{b:02x};", format!("{c:?}").to_lowercase())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The whole page.
pub fn page() -> String {
    TEMPLATE.replace("/*DATA*/", &data()).replace("/*CAT_LIGHT*/", &colours(false)).replace("/*CAT_DARK*/", &colours(true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
    }

    // spec: KEY-060, KEY-067
    #[test]
    fn key_060_the_page_is_made_from_the_tables_and_is_checked_in() {
        let page = page();
        let path = root().join("docs/keymap/index.html");
        if std::env::var("SHALE_UPDATE_KEYMAP").is_ok_and(|v| v == "1") {
            std::fs::write(&path, &page).unwrap();
        }
        let checked_in = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(checked_in == page, "docs/keymap/index.html is out of date: run this test again with SHALE_UPDATE_KEYMAP=1 to write it, and commit the result");
    }

    // spec: KEY-060
    #[test]
    fn key_060_the_page_names_every_action_every_fixed_key_and_every_reserved_key() {
        let page = page();
        for d in defs() {
            assert!(page.contains(&format!("\"id\":\"{}\"", d.id)), "{} is not on the page", d.id);
        }
        // the keys of macOS are its own where the system keeps the key (KEY-019): the alternate view has Cmd+Opt+6
        assert!(page.contains(r#""id":"global.alternate_view","label":"Alternate view: swap with the previous view of this tab (again: back)","lin":["Ctrl+Tab"],"mac":["Ctrl+Alt+6"]"#));
        assert!(page.contains(r#""id":"global.keymap","label":"Keymap (the keyboard with every shortcut, in a tab)","lin":["Ctrl+Shift+Y"],"mac":["Ctrl+Shift+Y"]"#));
        assert_eq!(page.matches("{\"c\":\"").count(), tables::builtins().count());
        let reserved = tables::RESERVED_LINUX.len() + tables::RESERVED_WINDOWS.len() + tables::RESERVED_MACOS.len();
        assert_eq!(page.matches("\"kind\":\"").count(), reserved);
        for c in Category::ALL {
            assert!(page.contains(&format!("\"id\":\"{c:?}\",\"name\":\"{}\"", c.name())), "{c:?}");
            let [r, g, b] = c.colour(true);
            assert!(page.contains(&format!("--c-{}: #{r:02x}{g:02x}{b:02x};", format!("{c:?}").to_lowercase())), "the dark colour of {c:?}");
        }
        for w in Where::ALL {
            assert!(page.contains(&format!("\"id\":\"{w:?}\",\"label\":\"{}\"", w.label())), "{w:?}");
        }
    }

    // spec: KEY-060, KEY-019
    #[test]
    fn key_060_a_default_that_windows_does_not_have_is_on_the_page_as_its_own_list() {
        let page = page();
        // Paste as Markdown has Ctrl+Alt+V on Linux and macOS and no default on Windows (AltGr, KEY-019)
        assert!(page.contains(r#""lin":["Ctrl+Alt+V"],"mac":["Ctrl+Alt+V"],"scope":"NoteView","short":"Paste as Markdown","win":[]"#), "the Windows list of Paste as Markdown is empty");
        // an action whose Windows keys are Linux's has no list of its own
        assert!(page.contains(r#""id":"global.keymap","label":"Keymap (the keyboard with every shortcut, in a tab)","lin":["Ctrl+Shift+Y"],"mac":["Ctrl+Shift+Y"],"scope""#));
        assert_eq!(page.matches(r#""win":["#).count(), defs().filter(|d| d.action.is_unbound_on_windows()).count(), "only the actions Windows differs on have one");
        // the script reads it for the Windows system and says it in the list of all shortcuts
        assert!(page.contains(r#"(plat === "w" && a.win) ? a.win : a.lin"#) && page.contains(r#" · Windows: " +"#));
    }

    // spec: KEY-069, KEY-060
    #[test]
    fn key_069_the_page_has_the_defaults_of_a_layout_that_types_a_default_key_with_altgr() {
        let page = page();
        // split right: Ctrl+\ is on AltGr on four of the layouts, which have Ctrl+F6; the others have no list of their own
        assert!(page.contains(r#""lay":{"de":{"l":["Ctrl+F6"],"m":["Ctrl+F6"],"w":["Ctrl+F6"]},"es":"#), "the German list of Split right");
        assert!(page.contains(r#""id":"global.keymap","label":"Keymap (the keyboard with every shortcut, in a tab)","lin":["Ctrl+Shift+Y"]"#));
        assert_eq!(page.matches(r#""lay":{"#).count(), defs().filter(|d| Layout::ALL.iter().any(|l| [false, true].iter().any(|m| d.action.altgr_default(*m, *l).is_some()))).count());
        // the script takes the list of the layout in use, for the keyboard and for the list of all shortcuts
        assert!(page.contains("const L = a.lay && a.lay[ST.layout]; if (L) return L[plat];"));
        assert!(page.contains("alin = L ? L.l : a.lin"));
    }

    // spec: KEY-060
    #[test]
    fn key_060_the_page_is_one_file_that_loads_nothing_and_leaves_no_placeholder() {
        let page = page();
        for outside in ["http://", "https://", "src=\"//", "@import"] {
            assert!(!page.contains(outside), "the page refers to {outside}");
        }
        assert!(!page.contains("/*DATA*/") && !page.contains("/*CAT_"), "a placeholder is left");
        assert_eq!(page.matches("</script>").count(), 1, "the data must not end the script");
        assert!(page.starts_with("<!doctype html>") && page.trim_end().ends_with("</html>"));
    }

    // spec: KEY-088
    #[test]
    fn key_088_the_page_cuts_no_name_on_a_key_without_a_sign() {
        let page = page();
        // one chip has two lines and two have one each, every one ending in `…`; no line is squeezed out of the key
        assert!(page.contains(".cmd { flex: none;") && page.contains("-webkit-line-clamp: 2;") && page.contains(".key .cmd.one, .key .oslbl.one { -webkit-line-clamp: 1;"));
        assert!(page.contains(".oslbl { flex: none;"));
        // one action is one chip, and a name of one line is set smaller before it is cut
        assert!(page.contains("const chips = distinct(list)") && page.contains("fitChips();"));
        // no word is broken in the middle: two lines break at words only, and a word too wide makes the name one line
        assert!(page.contains("word-break: normal; overflow-wrap: normal;") && !page.contains("word-break: break-word"));
        assert!(page.contains(r#"querySelectorAll(".cmd:not(.one), .oslbl")"#));
    }

    // spec: KEY-067, KEY-070
    #[test]
    fn key_067_the_page_gets_every_layout_from_the_tables_of_the_program_and_has_none_of_its_own() {
        let page = page();
        assert_eq!(page.matches("\"legends\":").count(), Layout::ALL.len());
        for l in Layout::ALL {
            assert!(page.contains(&format!("\"id\":\"{}\",\"iso\":{}", l.id(), l.iso())), "{l:?}");
            assert!(page.contains(&format!("\"name\":\"{}\"", l.name())), "{l:?}");
            // each cell of the table, plain, Shift, AltGr and AltGr with Shift, is in the data
            assert!(page.contains(&format!("\"cells\":{}", Value::from(cells(l, false)))), "the cells of {l:?}");
            // and the Mac tables, where a Mac has one (KEY-070)
            assert_eq!(page.contains(&format!("\"mcells\":{}", Value::from(cells(l, true)))), l.has_mac_table(), "the Mac cells of {l:?}");
        }
        assert_eq!(page.matches("\"mcells\":").count(), Layout::ALL.iter().filter(|l| l.has_mac_table()).count());
        // German Mac: [ is Option+5 and \ is Option+Shift+7
        assert!(page.contains(r#"["5","%","[",""]"#) && page.contains(r#"["7","/","|","\\"]"#));
        assert!(page.contains(&format!("\"positions\": {}", serde_json::json!(POSITIONS.iter().map(|p| p.name()).collect::<Vec<_>>()))));
        // the German keyboard is not a table in the script any more
        assert!(!page.contains("const LAYOUTS") && !page.contains("[null, \"Ü\", 1]"), "the script has a table of its own");
        // the language of the browser: German goes to QWERTZ, the British to UK
        assert!(page.contains("\"de\":\"de\"") && page.contains("\"en_GB\":\"uk\"") && page.contains("\"sv\":\"nordic\""));
        // the signs the keys type, for placing a shortcut
        assert!(page.contains("\"OpenBracket\":\"[\"") && page.contains("\"Plus\":\"+\""));
    }

    // spec: KEY-067
    #[test]
    fn key_067_the_guide_and_the_keymap_note_show_the_layout_pictures() {
        let keymap = std::fs::read_to_string(root().join("docs/KEYMAP.md")).unwrap();
        let guide = std::fs::read_to_string(root().join("docs/userguide/Keyboard shortcuts.md")).unwrap();
        let features = std::fs::read_to_string(root().join("docs/FEATURES.md")).unwrap();
        for picture in ["keymap-layout-us-ansi.webp", "keymap-layout-de-iso.webp", "keymap-layout-fr-iso.webp"] {
            assert!(keymap.contains(&format!("](userguide/z_media/screenshots/{picture})")), "KEYMAP.md lacks {picture}");
            assert!(guide.contains(&format!("![[{picture}|")), "the guide lacks {picture}");
            assert!(root().join("docs/userguide/z_media/screenshots").join(picture).is_file(), "{picture} does not exist");
        }
        assert!(features.contains("keymap-layout-de-iso.webp"));
        // the settings reference names the setting
        let reference = std::fs::read_to_string(root().join("docs/userguide/Settings reference.md")).unwrap();
        assert!(reference.contains("| `keyboard_layout` |"));
    }

    // spec: KEY-061
    #[test]
    fn key_061_the_keymap_note_and_the_guide_show_every_layer_of_every_system() {
        let keymap = std::fs::read_to_string(root().join("docs/KEYMAP.md")).unwrap();
        let guide = std::fs::read_to_string(root().join("docs/userguide/Keyboard shortcuts.md")).unwrap();
        for (system, label, layers) in [
            ("linux", "Linux", ["none", "shift", "ctrl", "alt", "ctrl-shift", "alt-shift"]),
            ("windows", "Windows", ["none", "shift", "ctrl", "alt", "ctrl-shift", "alt-shift"]),
            ("macos", "macOS", ["none", "shift", "cmd", "option", "cmd-shift", "option-shift"]),
        ] {
            for layer in layers {
                let picture = format!("keymap-{system}-{layer}.webp");
                assert!(keymap.contains(&format!("](userguide/z_media/screenshots/{picture})")), "KEYMAP.md lacks {picture}");
                assert!(guide.contains(&format!("![[{picture}|")), "the guide lacks {picture}");
                assert!(root().join("docs/userguide/z_media/screenshots").join(&picture).is_file(), "{picture} does not exist");
            }
            assert!(keymap.contains(&format!("<details><summary>{label}: ")), "KEYMAP.md has no block for {label}");
            assert!(guide.contains(&format!("> [!carousel] Keyboard layers: {label}")), "the guide has no carousel for {label}");
        }
        // a blank line after the summary, so the Markdown inside is rendered on GitHub and Forgejo
        assert_eq!(keymap.matches("</summary>\n\n![").count(), keymap.matches("<summary>").count());
        // the page and the file are linked
        for doc in ["README.md", "docs/FEATURES.md"] {
            let text = std::fs::read_to_string(root().join(doc)).unwrap();
            assert!(text.contains("https://rabalyn.github.io/shale/") && text.contains("KEYMAP.md"), "{doc} does not link the keymap");
        }
    }
}
