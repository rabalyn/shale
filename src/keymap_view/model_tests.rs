//! Tests of the data of the keymap view (KEY-055).

use super::layouts::{Layout, Reach};
use super::model::{chord_text, chord_text_at, short_of, Category, Filter, Kind, Layer, Mod, Model, System, Where};
use super::tables::{self, Match};
use crate::keys::{defs, Action, Binding, Keymap};
use eframe::egui::Key;

fn linux() -> Keymap {
    Keymap::for_os(false)
}

fn mac() -> Keymap {
    Keymap::for_os(true)
}

fn has(model: &Model, layer: Layer, key: Key, a: Action) -> bool {
    model.at(layer, key).iter().any(|e| e.action == Some(a))
}

// spec: KEY-055
#[test]
fn key_055_the_actions_sit_on_the_layer_and_key_of_their_first_chord() {
    let m = Model::new(&linux(), System::Linux);
    assert!(has(&m, Layer::CTRL, Key::Num0, Action::FocusPane0));
    assert!(has(&m, Layer::CTRL_SHIFT, Key::F, Action::Search));
    assert!(has(&m, Layer::ALT, Key::B, Action::NoteBold));
    assert!(has(&m, Layer::SHIFT, Key::Tab, Action::HitSourcePrev));
    assert!(has(&m, Layer::NONE, Key::J, Action::TreeNextFile));
    assert!(!has(&m, Layer::NONE, Key::Num0, Action::FocusPane0), "not on the bare key");
    assert!(!has(&m, Layer::ALT, Key::Num0, Action::FocusPane0), "not on another layer");
    // an action with no default key is on no key (KEY-075)
    assert!(m.entries().iter().all(|e| e.action != Some(Action::FocusSidebar)));
    // two keys of one action are two entries, a Ctrl+O as well as a Ctrl+P
    assert!(has(&m, Layer::CTRL, Key::P, Action::QuickSwitcher) && has(&m, Layer::CTRL, Key::O, Action::QuickSwitcher));
    // every definable key of the registry is on the keyboard once per binding
    let on_keys = defs().map(|d| linux().bindings(d.action).len()).sum::<usize>();
    assert_eq!(m.entries().iter().filter(|e| e.action.is_some()).count(), on_keys);
}

// spec: KEY-055
#[test]
fn key_055_a_sequence_sits_on_its_first_key_in_the_bare_layer_with_its_whole_text() {
    let m = Model::new(&linux(), System::Linux);
    let on_space: Vec<_> = m.at(Layer::NONE, Key::Space).into_iter().filter(|e| e.sequence).collect();
    let find_file = on_space.iter().find(|e| e.action == Some(Action::NormalFindFile)).expect("Space f f is on Space");
    assert_eq!(find_file.text, "Space f f", "the later keys are typed bare");
    assert!(on_space.iter().any(|e| e.action == Some(Action::MainBoards)));
    assert!(m.sequences().iter().all(|e| e.layer == Layer::NONE || e.action.is_some()));
    assert!(!m.at(Layer::NONE, Key::F).iter().any(|e| e.action == Some(Action::NormalFindFile)), "not on the second key");
}

// spec: KEY-055
#[test]
fn key_055_the_live_changes_of_the_user_show_and_the_old_key_is_empty() {
    let mut k = linux();
    k.set(Action::Save, Binding::parse("Ctrl+Alt+Q").unwrap()).unwrap();
    let m = Model::new(&k, System::Linux);
    let e = m.at(Layer::CTRL_ALT, Key::Q).into_iter().find(|e| e.action == Some(Action::Save)).expect("Save moved");
    assert_eq!(e.kind, Kind::Changed);
    assert_eq!(e.text, "Ctrl+Alt+Q");
    assert!(!has(&m, Layer::CTRL, Key::S, Action::Save), "the default key is free now");
    // an action that was cleared is on no key
    k.clear(Action::NewNote);
    let m = Model::new(&k, System::Linux);
    assert!(m.entries().iter().all(|e| e.action != Some(Action::NewNote)));
    // the untouched ones stay defaults
    assert!(m.at(Layer::CTRL, Key::O).iter().any(|e| e.action == Some(Action::QuickSwitcher) && e.kind == Kind::Default));
}

// spec: KEY-055
#[test]
fn key_055_the_macos_keyboard_has_the_macos_defaults_with_cmd_and_no_alt_keys() {
    let m = Model::new(&mac(), System::MacOs);
    // Cmd+Tab is the system's, so the alternate view is Cmd+Opt+6 (KEY-019, KEY-076)
    assert!(has(&m, Layer::CTRL_ALT, Key::Num6, Action::AlternateView));
    assert!(!has(&m, Layer::CTRL, Key::Tab, Action::AlternateView));
    assert!(has(&m, Layer::CTRL, Key::OpenBracket, Action::Back));
    assert!(has(&m, Layer::CTRL_ALT, Key::ArrowLeft, Action::PrevTab));
    // Option+letter types characters, so the buttons of a note have no default there
    assert!(m.entries().iter().all(|e| e.action != Some(Action::NoteBold) && e.action != Some(Action::RibbonSlot1)));
    let e = m.at(Layer::CTRL, Key::S).into_iter().find(|e| e.action == Some(Action::Save)).unwrap();
    assert_eq!(e.text, "Cmd+S");
    let e = m.at(Layer::CTRL, Key::B).into_iter().find(|e| e.action == Some(Action::SidebarLeft)).expect("the left sidebar has Cmd+B on macOS (KEY-074)");
    assert_eq!(e.text, "Cmd+B");
}

// spec: KEY-055
#[test]
fn key_055_another_system_shows_the_changes_of_the_user_on_its_own_defaults() {
    let mut k = linux();
    k.set(Action::Save, Binding::parse("Ctrl+Alt+Q").unwrap()).unwrap();
    let on_mac = Model::new(&k, System::MacOs);
    assert!(has(&on_mac, Layer::CTRL_ALT, Key::Q, Action::Save), "the change comes along");
    assert!(has(&on_mac, Layer::CTRL_ALT, Key::Num6, Action::AlternateView), "the rest are the defaults of macOS");
    let on_windows = Model::new(&k, System::Windows);
    assert!(has(&on_windows, Layer::CTRL, Key::Tab, Action::AlternateView));
    assert!(has(&on_windows, Layer::ALT, Key::B, Action::NoteBold));
    assert_eq!(on_windows.at(Layer::CTRL_ALT, Key::Q)[0].text, "Ctrl+Alt+Q");
}

// spec: KEY-055
#[test]
fn key_055_the_fixed_keys_of_the_program_are_on_the_keyboard_per_system() {
    let linux_m = Model::new(&linux(), System::Linux);
    let undo = linux_m.at(Layer::CTRL, Key::Z);
    assert!(undo.iter().any(|e| e.label == "Undo" && e.kind == Kind::Fixed && e.scope == Where::Text && e.cat == Category::Text));
    assert!(linux_m.at(Layer::NONE, Key::H).iter().any(|e| e.scope == Where::EditorNormal && e.cat == Category::Vim), "vim-lite normal mode");
    assert!(linux_m.at(Layer::NONE, Key::R).iter().any(|e| e.scope == Where::Drawing && e.cat == Category::Draw), "the drawing tools");
    assert!(linux_m.at(Layer::CTRL, Key::Q).iter().any(|e| e.label == "Quit"), "egui's quit key");
    assert!(linux_m.at(Layer::CTRL, Key::Num0).iter().any(|e| e.label == "Reset zoom"), "egui's zoom");
    // a fixed key is no definable action
    assert!(linux_m.entries().iter().filter(|e| e.kind == Kind::Fixed).all(|e| e.action.is_none()));
    // the Mac moves in text with Cmd and Option, not with Ctrl
    let mac_m = Model::new(&mac(), System::MacOs);
    assert!(mac_m.at(Layer::ALT, Key::ArrowLeft).iter().any(|e| e.label == "Word left"));
    assert!(!linux_m.at(Layer::ALT, Key::ArrowLeft).iter().any(|e| e.label == "Word left"));
    assert!(linux_m.at(Layer::CTRL, Key::ArrowLeft).iter().any(|e| e.label == "Word left"));
    assert!(mac_m.at(Layer { sup: true, ..Layer::NONE }, Key::A).iter().any(|e| e.label.contains("Emacs")), "Control+A on a Mac");
    // the fixed keys come after the keys of the user on a shared key
    let on_ctrl_shift_z = linux_m.at(Layer::CTRL_SHIFT, Key::Z);
    assert!(on_ctrl_shift_z.iter().all(|e| e.kind == Kind::Fixed));
}

// spec: KEY-055
#[test]
fn key_055_the_keys_the_system_keeps_are_marked_per_system() {
    let linux_m = Model::new(&linux(), System::Linux);
    let windows = Model::new(&linux(), System::Windows);
    let mac_m = Model::new(&mac(), System::MacOs);
    assert_eq!(linux_m.reserved(Layer::ALT, Key::Tab), Some("Switch windows"));
    assert!(windows.reserved(Layer::ALT, Key::Tab).is_some());
    assert_eq!(mac_m.reserved(Layer::CTRL, Key::H), Some("Hide Shale"), "Cmd+H hides the app (KEY-019)");
    assert_eq!(linux_m.reserved(Layer::CTRL, Key::H), None);
    assert_eq!(mac_m.reserved(Layer::CTRL_SHIFT, Key::Num3), Some("Screenshot"));
    // the Super key takes every key with it, on every system
    let sup = Layer { sup: true, ..Layer::NONE };
    for m in [&linux_m, &windows, &mac_m] {
        assert!(m.reserved(Layer { sup: true, shift: true, ..Layer::NONE }, Key::K).is_some() == (m.system != System::MacOs));
    }
    assert!(linux_m.reserved(sup, Key::G).is_some() && windows.reserved(sup, Key::G).is_some());
    // AltGr is Ctrl+Alt on Windows: every key that types is taken, an arrow is not
    assert!(windows.reserved(Layer::CTRL_ALT, Key::Q).is_some());
    assert_eq!(windows.reserved(Layer::CTRL_ALT, Key::ArrowLeft), None);
    assert_eq!(windows.reserved(Layer::NONE, Key::Q), None);
    // a layer of a key lists the system's chord too, so a key that only the system uses is listed
    let layers = mac_m.layers_of(Key::H);
    assert!(layers.iter().any(|l| l.layer == Layer::CTRL && l.reserved == Some("Hide Shale")));
}

// spec: KEY-055
#[test]
fn key_055_every_row_of_the_two_tables_is_a_valid_chord_and_every_short_name_is_short() {
    for b in tables::BUILTIN {
        let (_, key) = Layer::parse(b.keys).unwrap_or_else(|| panic!("{} is no chord", b.keys));
        assert!(key.is_some(), "{} has no key", b.keys);
        assert!(!b.systems.is_empty() && b.systems.chars().all(|c| "lwm".contains(c)), "{}", b.keys);
    }
    for table in [tables::RESERVED_LINUX, tables::RESERVED_WINDOWS, tables::RESERVED_MACOS] {
        for r in table {
            let (_, key) = Layer::parse(r.keys).unwrap_or_else(|| panic!("{} is no chord", r.keys));
            assert_eq!(key.is_some(), r.kind == Match::Exact, "{}", r.keys);
        }
    }
    for d in defs() {
        let short = short_of(d);
        assert!(!short.is_empty() && short.chars().count() <= 26, "{}: {short}", d.id);
    }
    for (id, _) in tables::SHORT {
        assert!(defs().any(|d| d.id == *id), "{id} is no action");
    }
    assert_eq!(Layer::parse("Ctrl+Shift+K"), Some((Layer::CTRL_SHIFT, Some(Key::K))));
    assert_eq!(Layer::parse("Super+Alt"), Some((Layer { sup: true, alt: true, ..Layer::NONE }, None)));
    assert_eq!(Layer::parse("Nope+K"), None);
}

// spec: KEY-055
#[test]
fn key_055_every_action_has_a_category_and_the_ids_decide_it() {
    let cat = |id: &str| Category::of_def(defs().find(|d| d.id == id).unwrap());
    assert_eq!(cat("note.bold"), Category::Format);
    assert_eq!(cat("note.fold"), Category::Format);
    assert_eq!(cat("mail.reply"), Category::Mail);
    assert_eq!(cat("global.ribbon_3"), Category::Ribbon);
    assert_eq!(cat("global.sidebar_left"), Category::Ribbon);
    assert_eq!(cat("global.back"), Category::Moving);
    assert_eq!(cat("files.next_file"), Category::Moving);
    assert_eq!(cat("list.open"), Category::Moving);
    assert_eq!(cat("global.save"), Category::App);
    assert_eq!(cat("global.keymap"), Category::App);
    // the colours are different in the light and the dark theme and no two kinds share one
    for dark in [false, true] {
        let colours: std::collections::HashSet<_> = Category::ALL.iter().map(|c| c.colour(dark)).collect();
        assert_eq!(colours.len(), Category::ALL.len());
    }
    assert!(Category::ALL.iter().all(|c| c.colour(false) != c.colour(true)));
}

// spec: KEY-055
#[test]
fn key_055_the_layers_have_names_and_ids_on_every_system_and_a_key_lists_its_layers() {
    assert_eq!(Layer::CTRL_SHIFT.name(System::Linux), "Ctrl+Shift");
    assert_eq!(Layer::CTRL_SHIFT.name(System::MacOs), "Cmd+Shift");
    assert_eq!(Layer::ALT.name(System::MacOs), "Option");
    assert_eq!(Layer::NONE.name(System::Windows), "no modifier");
    assert_eq!(Layer { sup: true, ..Layer::NONE }.name(System::Windows), "Win");
    assert_eq!(Layer::CTRL_SHIFT.id(System::MacOs), "cmd-shift");
    for system in System::ALL {
        for bits in 0..16u8 {
            let l = Layer { ctrl: bits & 1 != 0, alt: bits & 2 != 0, shift: bits & 4 != 0, sup: bits & 8 != 0 };
            assert_eq!(Layer::from_id(system, &l.id(system)), Some(l), "{system:?} {l:?}");
        }
        assert_eq!(System::from_id(system.id()), Some(system));
    }
    assert_eq!(chord_text(System::MacOs, Layer::CTRL_ALT, Key::ArrowLeft), "Cmd+Option+←");
    assert!(Layer::PRESETS.iter().all(|l| l.has(Mod::Ctrl) as u8 + l.has(Mod::Alt) as u8 + l.has(Mod::Shift) as u8 <= 2));
    // K is fold on Ctrl+Shift, the link preview on Shift, vim up on the bare key
    let m = Model::new(&linux(), System::Linux);
    let layers: Vec<Layer> = m.layers_of(Key::K).iter().map(|l| l.layer).collect();
    assert!(layers.contains(&Layer::NONE) && layers.contains(&Layer::SHIFT) && layers.contains(&Layer::CTRL_SHIFT));
    assert!(layers.windows(2).all(|w| w[0].name(System::Linux).len() <= w[1].name(System::Linux).len() || w[0] < w[1]), "fewest modifiers first");
}

// spec: KEY-055
#[test]
fn key_055_the_filter_hides_a_kind_and_a_place() {
    let m = Model::new(&linux(), System::Linux);
    let mut f = Filter::default();
    let all = m.entries().len();
    assert_eq!(m.entries().iter().filter(|e| f.shows(e)).count(), all);
    f.hidden_cats.push(Category::Mail);
    let no_mail = m.entries().iter().filter(|e| f.shows(e)).count();
    assert!(no_mail < all && m.entries().iter().filter(|e| f.shows(e)).all(|e| e.cat != Category::Mail));
    f.hidden_scopes.push(Where::Global);
    assert!(m.entries().iter().filter(|e| f.shows(e)).all(|e| e.scope != Where::Global && e.cat != Category::Mail));
}

// spec: KEY-055, KEY-058, KEY-019
#[test]
fn key_058_the_default_key_of_the_keymap_action_is_free_on_every_system_and_nothing_fixed_uses_it() {
    for (system, k) in [(System::Linux, linux()), (System::Windows, linux()), (System::MacOs, mac())] {
        let m = Model::new(&k, system);
        assert_eq!(m.reserved(Layer::CTRL_SHIFT, Key::Y), None, "{system:?}");
        let on = m.at(Layer::CTRL_SHIFT, Key::Y);
        assert_eq!(on.len(), 1, "{system:?}: only the keymap action is on Ctrl+Shift+Y");
        assert_eq!(on[0].action, Some(Action::KeymapView));
        assert_eq!(on[0].cat, Category::App);
    }
}

fn on(layout: Layout, system: System) -> Model {
    Model::with_layout(&if system.is_mac() { mac() } else { linux() }, system, layout)
}

// spec: KEY-065
#[test]
fn key_065_a_qwertz_fixture_shows_ctrl_z_on_the_position_of_us_y() {
    let us = on(Layout::Us, System::Linux);
    assert!(us.at(Layer::CTRL, Key::Z).iter().any(|e| e.label == "Undo"), "US: Undo is on Z");
    let de = on(Layout::German, System::Linux);
    let undo: Vec<_> = de.at(Layer::CTRL, Key::Y).into_iter().filter(|e| e.label == "Undo").collect();
    assert_eq!(undo.len(), 1, "QWERTZ: Ctrl+Z is on the position of US Y");
    assert_eq!((undo[0].logical, undo[0].reach, undo[0].dead), (Key::Z, Reach::Plain, false));
    assert!(undo[0].how_to_type(System::Linux, Layout::German).is_none(), "a plain key has no note and no mark");
    assert!(de.at(Layer::CTRL, Key::Y).iter().all(|e| e.label != "Redo"), "Redo (Ctrl+Y) went to the position of Z");
    assert!(de.at(Layer::CTRL, Key::Z).iter().any(|e| e.label == "Redo"));
    // the panel names the key as the layout does
    assert_eq!(chord_text_at(System::Linux, Layout::German, Layer::CTRL, Key::Y), "Ctrl+Z");
}

// spec: KEY-065
#[test]
fn key_065_azerty_swaps_a_and_q_and_the_digits_need_shift() {
    let fr = on(Layout::French, System::Linux);
    let has = |layer, key, label: &str| fr.at(layer, key).iter().any(|e| e.label == label);
    assert!(has(Layer::CTRL, Key::Q, "Select all"), "Ctrl+A is on the position of US Q");
    assert!(has(Layer::CTRL, Key::A, "Quit"), "Ctrl+Q is on the position of US A");
    assert!(!has(Layer::CTRL, Key::A, "Select all"));
    // Alt+1 (the first item of the ribbon) is Alt+Shift+& on AZERTY: the layer gets the Shift
    let e = fr.at(Layer::ALT_SHIFT, Key::Num1).into_iter().find(|e| e.action == Some(Action::RibbonSlot1)).expect("Alt+1 on the Shift layer of the 1 key");
    assert_eq!((e.reach, e.bound), (Reach::Shift, Layer::ALT));
    assert!(e.how_to_type(System::Linux, Layout::French).unwrap().contains("needs Shift on French AZERTY: press Alt+Shift+&"));
    assert!(fr.at(Layer::ALT, Key::Num1).iter().all(|e| e.action != Some(Action::RibbonSlot1)));
}

// spec: KEY-065
#[test]
fn key_065_an_action_on_a_bracket_is_marked_on_qwertz_and_cannot_be_typed_with_ctrl_on_windows() {
    // Back on Ctrl+[ (the default on a Mac, a key of the user on Linux and Windows): on QWERTZ the bracket is AltGr+8
    let bracket = |mut k: Keymap| {
        k.set(Action::Back, Binding::parse("Ctrl+[").unwrap()).unwrap();
        k
    };
    let de = Model::with_layout(&bracket(linux()), System::Linux, Layout::German);
    let e = de.at(Layer::CTRL, Key::Num8).into_iter().find(|e| e.action == Some(Action::Back)).expect("Back on the 8 key");
    assert_eq!((e.reach, e.logical), (Reach::AltGr, Key::OpenBracket));
    assert!(!e.unusable(System::Linux));
    let how = e.how_to_type(System::Linux, Layout::German).unwrap();
    assert!(how.contains("[ needs AltGr on German QWERTZ: hold AltGr and press 8"), "{how}");
    // the mac names it Option
    // (a key of the user: the default of Back on a German keyboard is another one, KEY-069)
    let mut german_mac = mac().with_layout(Some(Layout::German));
    german_mac.set(Action::Back, Binding::parse("Ctrl+[").unwrap()).unwrap();
    assert!(Model::with_layout(&german_mac, System::MacOs, Layout::German).at(Layer::CTRL, Key::Num5).iter().any(|e| e.action == Some(Action::Back) && e.how_to_type(System::MacOs, Layout::German).unwrap().contains("needs Option")));
    // Windows: AltGr is Ctrl+Alt, so Ctrl+AltGr cannot be typed
    let win = Model::with_layout(&bracket(Keymap::for_windows()), System::Windows, Layout::German);
    let e = win.at(Layer::CTRL, Key::Num8).into_iter().find(|e| e.action == Some(Action::Back)).expect("Back on Windows");
    assert!(e.unusable(System::Windows));
    assert!(e.how_to_type(System::Windows, Layout::German).unwrap().starts_with("Can't be typed on Windows"));
    // on the US layout the bracket is a plain key
    let us = Model::with_layout(&bracket(linux()), System::Linux, Layout::Us);
    let e = us.at(Layer::CTRL, Key::OpenBracket).into_iter().find(|e| e.action == Some(Action::Back)).unwrap();
    assert!(e.how_to_type(System::Linux, Layout::Us).is_none() && !e.unusable(System::Windows));
    // a dead key is said so
    let intl = on(Layout::UsIntl, System::Linux);
    assert!(intl.entries().iter().filter(|e| e.logical == Key::Quote).all(|e| e.dead && e.how_to_type(System::Linux, Layout::UsIntl).unwrap().contains("dead key")));
}

// spec: KEY-065
#[test]
fn key_065_the_keys_the_system_keeps_are_on_the_position_the_layout_types_them_at() {
    // Cmd+Q quits on a Mac: on AZERTY it is the position of A
    let fr = on(Layout::French, System::MacOs);
    assert!(fr.reserved(Layer::CTRL, Key::A).is_some_and(|r| r.contains("Quit")));
    assert!(fr.reserved(Layer::CTRL, Key::Q).is_none());
    let us = on(Layout::Us, System::MacOs);
    assert!(us.reserved(Layer::CTRL, Key::Q).is_some_and(|r| r.contains("Quit")));
    assert!(fr.layers_of(Key::A).iter().any(|l| l.layer == Layer::CTRL && l.reserved.is_some()));
}

// spec: KEY-065
#[test]
fn key_065_the_us_layout_changes_nothing_for_the_plain_keys_and_a_sign_the_layout_lacks_is_on_no_key() {
    let m = on(Layout::Us, System::Linux);
    assert!(m.at(Layer::CTRL, Key::O).iter().any(|e| e.action == Some(Action::QuickSwitcher)));
    // a sign the layout has no key for is on no key
    for l in Layout::ALL {
        let m = on(l, System::Linux);
        for e in m.entries().iter().filter(|e| !e.typed) {
            assert!(l.place(false, e.logical).is_none());
        }
    }
    // a sign no key of the layout types (the curly brace on the UK keyboard is Shift+[, so it is typed; the pipe on AZERTY is AltGr+6)
    assert!(Layout::French.place(false, Key::Pipe).is_some_and(|p| p.reach == Reach::AltGr));
    assert!(Layout::Uk.place(false, Key::OpenCurlyBracket).is_some());
}

fn plain_defaults(mac: bool, windows: bool) -> Keymap {
    Keymap::from_overrides_on(&std::collections::BTreeMap::new(), mac, windows)
}

// spec: KEY-069
#[test]
fn key_069_no_default_needs_altgr_on_any_layout_and_each_other_default_is_typed_plainly_and_free() {
    let mut changed = 0;
    for layout in Layout::ALL {
        for (mac_os, windows, system) in [(false, false, System::Linux), (false, true, System::Windows), (true, false, System::MacOs)] {
            let k = plain_defaults(mac_os, windows).with_layout(Some(layout));
            let base = plain_defaults(mac_os, windows);
            let model = Model::with_layout(&k, system, layout);
            for d in defs() {
                let now = k.bindings(d.action);
                for b in &now {
                    for c in &b.0 {
                        let p = layout.place(system.is_mac(), c.key);
                        assert!(p.is_none_or(|p| !matches!(p.reach, Reach::AltGr | Reach::AltGrShift)), "{} on {} {:?}: {} needs AltGr", d.id, layout.name(), system, b.to_text());
                    }
                }
                if now == base.bindings(d.action) {
                    continue;
                }
                // a default of this layout: the other key is typed with no modifier but its own, is no dead key, is allowed for the action,
                // free of every other action and not one that the system keeps
                changed += 1;
                for b in &now {
                    for c in &b.0 {
                        let p = layout.place(system.is_mac(), c.key).expect("the layout has a key for it");
                        assert!(p.reach == Reach::Plain && !p.dead, "{} {}", d.id, b.to_text());
                    }
                    assert_eq!(k.check_rules(d.action, b), Ok(()), "{} on {}", d.id, layout.name());
                    assert!(k.clashes_of(d.action, b).is_empty(), "{} {} clashes on {}", d.id, b.to_text(), layout.name());
                }
                let e = model.entries().iter().find(|e| e.action == Some(d.action) && e.kind == Kind::Default).expect("the default is on the keyboard");
                assert_eq!(model.reserved(e.layer, e.key), None, "{} is on a key {:?} keeps on {}", d.id, system, layout.name());
            }
        }
    }
    assert!(changed > 0);
}

// spec: KEY-069
#[test]
fn key_069_a_layout_with_the_key_on_altgr_gets_another_default_and_the_others_keep_theirs() {
    let bind = |k: &Keymap, a: Action| k.bindings(a).iter().map(Binding::to_text).collect::<Vec<_>>();
    let layout_keymap = |l: Layout| plain_defaults(false, false).with_layout(Some(l));
    // split right is Ctrl+\ (AltGr+ß on QWERTZ, AltGr+8 on AZERTY, AltGr+º on Spanish, AltGr on Nordic)
    for l in [Layout::German, Layout::French, Layout::Spanish, Layout::Nordic] {
        assert_eq!(bind(&layout_keymap(l), Action::SplitRight), ["Ctrl+F6"], "{}", l.name());
    }
    for l in [Layout::Us, Layout::Uk, Layout::Italian, Layout::UsIntl] {
        assert_eq!(bind(&layout_keymap(l), Action::SplitRight), ["Ctrl+Backslash"], "{}", l.name());
    }
    assert_eq!(bind(&plain_defaults(false, false), Action::SplitRight), ["Ctrl+Backslash"], "no layout known: the defaults of the table");
    // the next attachment of the mail view: the closing bracket, N on the layouts that need AltGr for it
    assert_eq!(bind(&layout_keymap(Layout::Italian), Action::MAIL_ATT_NEXT), ["N"]);
    assert_eq!(bind(&layout_keymap(Layout::Uk), Action::MAIL_ATT_NEXT), ["CloseBracket"]);
    // Back and Forward are brackets on a Mac only (KEY-019)
    let mac_de = plain_defaults(true, false).with_layout(Some(Layout::German));
    assert_eq!(bind(&mac_de, Action::Back), ["Ctrl+Alt+Z"]);
    assert_eq!(bind(&mac_de, Action::Forward), ["Ctrl+Alt+X"]);
    assert_eq!(bind(&layout_keymap(Layout::German), Action::Back), ["Alt+Left"], "Linux and Windows have no bracket there");
    // a key the person set is never changed, whatever the layout
    let mut de = layout_keymap(Layout::German);
    de.set(Action::SplitRight, Binding::parse("Ctrl+Backslash").unwrap()).unwrap();
    assert_eq!(bind(&de, Action::SplitRight), ["Ctrl+Backslash"]);
    assert!(!de.is_default(Action::SplitRight));
    assert_eq!(de.overrides().get("global.split_right"), Some(&vec!["Ctrl+Backslash".to_string()]));
    de.set_layout(Layout::Us);
    assert_eq!(bind(&de, Action::SplitRight), ["Ctrl+Backslash"], "it stays when the layout changes");
    // the key of the layout is the default again when the person sets it
    let mut de = layout_keymap(Layout::German);
    de.set(Action::SplitRight, Binding::parse("Ctrl+F6").unwrap()).unwrap();
    assert!(de.is_default(Action::SplitRight) && de.overrides().is_empty());
    // a key of the person that is the other default of the layout keeps its action: the default of the layout is not used then
    let mut k = plain_defaults(false, false);
    k.set(Action::Back, Binding::parse("Ctrl+F6").unwrap()).unwrap();
    k.set_layout(Layout::German);
    assert_eq!(bind(&k, Action::Back), ["Ctrl+F6"]);
    assert_eq!(bind(&k, Action::SplitRight), ["Ctrl+Backslash"]);
    assert_eq!(k.layout(), Some(Layout::German));
}

// spec: KEY-069
#[test]
fn key_069_the_keyboard_shows_the_default_of_the_chosen_layout() {
    let split = |l: Layout, system: System| {
        let m = Model::with_layout(&plain_defaults(false, false), system, l);
        m.entries().iter().find(|e| e.action == Some(Action::SplitRight)).map(|e| (e.layer, e.key, e.reach, e.kind, e.unusable(System::Windows)))
    };
    // the US keyboard has it on the backslash key, the German one on the F6 key, typed plainly (Windows can press it)
    assert_eq!(split(Layout::Us, System::Linux), Some((Layer::CTRL, Key::Backslash, Reach::Plain, Kind::Default, false)));
    assert_eq!(split(Layout::German, System::Linux), Some((Layer::CTRL, Key::F6, Reach::Plain, Kind::Default, false)));
    assert_eq!(split(Layout::German, System::Windows), Some((Layer::CTRL, Key::F6, Reach::Plain, Kind::Default, false)));
    // the layout of the keymap in use is the one the view starts with: no rebuild is needed for it
    let live = plain_defaults(false, false).with_layout(Some(Layout::French));
    let m = Model::with_layout(&live, System::Linux, Layout::French);
    assert!(m.entries().iter().any(|e| e.action == Some(Action::SplitRight) && e.key == Key::F6 && e.layer == Layer::CTRL));
    // a key of the person stays and is marked as the layout types it (KEY-065)
    let mut own = plain_defaults(false, false).with_layout(Some(Layout::German));
    own.set(Action::SplitRight, Binding::parse("Ctrl+Backslash").unwrap()).unwrap();
    let m = Model::with_layout(&own, System::Windows, Layout::German);
    let e = m.entries().iter().find(|e| e.action == Some(Action::SplitRight)).unwrap();
    assert_eq!((e.kind, e.reach, e.unusable(System::Windows)), (Kind::Changed, Reach::AltGr, true));
}

// spec: KEY-070
#[test]
fn key_070_a_mac_shows_a_shortcut_on_the_key_the_mac_layout_types_it_with_and_a_pc_keeps_the_pc_table() {
    // Back on Ctrl+[ (a key of the user on a German or French Mac: the default there is another one, KEY-069)
    let bracket = |layout: Layout, system: System| {
        let mut k = if system.is_mac() { mac() } else { linux() }.with_layout(Some(layout));
        k.set(Action::Back, Binding::parse("Ctrl+[").unwrap()).unwrap();
        Model::with_layout(&k, system, layout)
    };
    let back = |m: &Model, layer: Layer, key: Key| m.at(layer, key).into_iter().find(|e| e.action == Some(Action::Back)).map(|e| (e.reach, e.how_to_type(m.system, m.layout)));
    // German: Option+5 on a Mac, AltGr+8 on a PC
    let (reach, how) = back(&bracket(Layout::German, System::MacOs), Layer::CTRL, Key::Num5).expect("on the 5 key of a Mac");
    assert_eq!(reach, Reach::AltGr);
    assert!(how.unwrap().contains("[ needs Option on German QWERTZ: hold Option and press 5"));
    assert!(back(&bracket(Layout::German, System::Linux), Layer::CTRL, Key::Num8).is_some_and(|(r, _)| r == Reach::AltGr));
    // French: Option+Shift+(, so the chord has Shift added like on a key that needs Shift
    let (reach, how) = back(&bracket(Layout::French, System::MacOs), Layer::CTRL_SHIFT, Key::Num5).expect("on the 5 key of a French Mac, with Shift");
    assert_eq!(reach, Reach::AltGrShift);
    assert!(how.unwrap().contains("[ needs Option and Shift on French AZERTY: hold Option and Shift and press ("), "the 5 key is the ( key");
    // the UK Mac types the bracket plainly
    assert!(back(&bracket(Layout::Uk, System::MacOs), Layer::CTRL, Key::OpenBracket).is_some_and(|(r, h)| r == Reach::Plain && h.is_none()));
    // a Mac of a layout with no table of its own uses the PC one (Italian: the bracket is AltGr on the key right of P)
    assert!(back(&bracket(Layout::Italian, System::MacOs), Layer::CTRL, Key::OpenBracket).is_some_and(|(r, _)| r == Reach::AltGr));
    // the keys of the system are put where the Mac types them: the Mac's hide-the-app Cmd+H is on the key of H on every layout
    assert!(on(Layout::French, System::MacOs).reserved(Layer::CTRL, Key::H).is_some());
}
