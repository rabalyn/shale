//! The language mechanism (LANG-001, LANG-003, LANG-005 and LANG-007 to LANG-012). The hostile files are in `hostile_tests`.
#![cfg(test)]

use super::*;

/// A language file that names itself and has `extra`.
fn file(name: &str, extra: &str) -> String {
    format!("language-name = {name}\n{extra}\n")
}

fn with_files(files: &[(&str, String)]) -> I18n {
    let mut i18n = I18n::embedded();
    for (tag, text) in files {
        i18n.add_file(tag, text.as_bytes()).unwrap();
    }
    i18n
}

// spec: LANG-001
#[test]
fn lang_001_en_is_the_default_and_a_translated_area_has_no_literal_text() {
    // a thread that chose nothing speaks English
    assert_eq!(tr("palette-hint"), "Type a command…");
    assert_eq!(tr("palette-title"), "Command palette");
    // the palette's texts are in the source of truth and in no code: the files hold every one
    for key in ["palette-title", "palette-hint", "palette-no-match", "palette-group-global", "palette-key-run", "palette-key-close"] {
        assert!(EN_FTL.contains(&format!("{key} =")), "{key} is in en.ftl");
        assert_ne!(tr(key), key);
    }
    let palette_ui = include_str!("../palette/ui.rs");
    for literal in ["\"Type a command", "\"Nothing matches\"", "\"Command palette\"", "\"next group\"", "\"close\""] {
        assert!(!palette_ui.contains(literal), "the palette's own text {literal} comes from a key");
    }
}

// spec: LANG-003
#[test]
fn lang_003_embedded_files_and_the_drop_in_folder_are_loaded() {
    let embedded: Vec<_> = I18n::embedded().languages();
    assert_eq!(embedded, vec![("en".to_string(), "English".to_string()), ("de".to_string(), "Deutsch".to_string())]);
    let dir = test_dir::TestDir::new("i18n-drop-in");
    std::fs::write(dir.path().join("fr.ftl"), file("Français", "palette-hint = Saisir une commande…")).unwrap();
    // a drop-in with the tag of an embedded one replaces it
    std::fs::write(dir.path().join("de.ftl"), file("Deutsch (eigene)", "palette-hint = Eigener Hinweis")).unwrap();
    std::fs::write(dir.path().join("notes.txt"), "not a language file").unwrap();
    let mut i18n = I18n::embedded();
    i18n.load_dir(dir.path());
    assert_eq!(i18n.languages(), vec![("en".into(), "English".into()), ("de".into(), "Deutsch (eigene)".into()), ("fr".into(), "Français".into())]);
    i18n.select("fr");
    assert_eq!(i18n.tr("palette-hint"), "Saisir une commande…");
    i18n.select("de");
    assert_eq!(i18n.tr("palette-hint"), "Eigener Hinweis");
    assert!(i18n.failed().is_empty());
    // a folder that is not there is no error
    I18n::embedded().load_dir(&dir.path().join("none"));
}

// spec: LANG-005
#[test]
fn lang_005_a_bad_entry_is_skipped_and_the_rest_loads() {
    let text = file("Test", "= nothing before the equals sign\npalette-hint = Fine\nbroken entry without value\npalette-title = { $missing }\nunknown-key = ignored");
    let mut i18n = with_files(&[("xx", text)]);
    i18n.select("xx");
    assert_eq!(i18n.tr("palette-hint"), "Fine", "the entry after the junk loads");
    assert_eq!(i18n.tr("palette-title"), "Command palette", "a text that cannot be resolved uses the English one");
    assert_eq!(i18n.tr("palette-no-match"), "Nothing matches", "a key the file lacks too");
}

// spec: LANG-007
#[test]
fn lang_007_a_failed_file_is_reported_and_not_offered() {
    let dir = test_dir::TestDir::new("i18n-failed");
    std::fs::write(dir.path().join("aa.ftl"), "palette-hint = no name").unwrap();
    std::fs::write(dir.path().join("bb.ftl"), [0xff, 0xfe, 0x00]).unwrap();
    std::fs::write(dir.path().join("cc.ftl"), file("Gut", "")).unwrap();
    let mut i18n = I18n::embedded();
    i18n.load_dir(dir.path());
    let failed: Vec<_> = i18n.failed().iter().map(|f| f.file.as_str()).collect();
    assert_eq!(failed, ["aa.ftl", "bb.ftl"]);
    assert!(i18n.failed()[0].reason.contains("language-name"), "{:?}", i18n.failed()[0]);
    assert!(i18n.failed()[1].reason.contains("UTF-8"), "{:?}", i18n.failed()[1]);
    let tags: Vec<_> = i18n.languages().into_iter().map(|(t, _)| t).collect();
    assert_eq!(tags, ["en", "de", "cc"], "a file that failed is not offered");
}

// spec: LANG-008
#[test]
fn lang_008_a_missing_key_falls_back_to_the_base_language_then_en() {
    let regional = file("Deutsch (Österreich)", "palette-hint = Servus");
    let mut i18n = with_files(&[("de-at", regional)]);
    i18n.select("de-AT");
    assert_eq!(i18n.tr("palette-hint"), "Servus", "the chosen language first");
    assert_eq!(i18n.tr("palette-title"), "Befehlspalette", "then its base language de");
    // a key that only English has
    let mut de = with_files(&[("de", file("Deutsch", "")), ("de-ch", file("CH", ""))]);
    de.select("de-CH");
    assert_eq!(de.tr("palette-hint"), "Type a command…", "de.ftl was replaced by a file with no keys: English shows");
    // an unknown language and a tag that is no language give English, never an empty text or a key
    for setting in ["xx", "", "de_DE.UTF-8", SYSTEM] {
        let mut i18n = I18n::embedded();
        i18n.select(setting);
        assert!(!i18n.tr("palette-hint").is_empty() && i18n.tr("palette-hint") != "palette-hint", "{setting}");
    }
    let mut en = I18n::embedded();
    en.select("xx");
    assert_eq!(en.tr("palette-hint"), "Type a command…");
    en.select("de_DE.UTF-8");
    assert_eq!(en.tr("palette-hint"), "Befehl eingeben…", "the form of a system locale is understood");
}

// spec: LANG-009
#[test]
fn lang_009_the_language_setting_lists_system_en_de_and_loaded_files() {
    let i18n = with_files(&[("nl", file("Nederlands", "")), ("fr", file("Français", ""))]);
    let tags: Vec<_> = i18n.languages().into_iter().map(|(t, _)| t).collect();
    assert_eq!(tags, ["en", "de", "fr", "nl"], "English, Deutsch, then the extras by tag");
    assert_eq!(i18n.languages()[3].1, "Nederlands", "each by its own name");
    // System in a test build is English (it never asks the machine)
    let mut system = I18n::embedded();
    system.select(SYSTEM);
    assert_eq!(system.tr("palette-hint"), "Type a command…");
    assert_eq!(crate::config::Config::default().interface.language, SYSTEM, "the setting defaults to System and is stored in the config");
}

// spec: LANG-010
#[test]
fn lang_010_changing_the_language_changes_the_texts_at_once() {
    assert!(!select("en"), "the same setting again changes nothing");
    assert_eq!(tr("palette-title"), "Command palette");
    assert!(select("de"));
    assert_eq!(tr("palette-title"), "Befehlspalette", "the next text asked for is German");
    assert_eq!(tr_args("palette-hint-item", &[("key", "Ctrl+N"), ("what", "x")]), "Ctrl+N x");
    assert!(!select("de"));
    assert!(select("en"));
    assert_eq!(tr("palette-title"), "Command palette");
}

// spec: LANG-011
#[test]
fn lang_011_numbers_follow_the_language_file() {
    let mut i18n = I18n::embedded();
    assert_eq!(i18n.int(1_234_567), "1,234,567");
    assert_eq!((i18n.int(0), i18n.int(999), i18n.int(1000)), ("0".into(), "999".into(), "1,000".into()));
    i18n.select("de");
    assert_eq!(i18n.int(1_234_567), "1.234.567");
}

// spec: LANG-012
#[test]
fn lang_012_a_count_picks_the_plural_category_of_the_language() {
    let mut i18n = I18n::embedded();
    assert_eq!(i18n.tr_count("palette-matches", 1), "1 match");
    assert_eq!(i18n.tr_count("palette-matches", 2), "2 matches");
    assert_eq!(i18n.tr_count("palette-matches", 0), "0 matches");
    assert_eq!(i18n.tr_count("palette-matches", 12_345), "12,345 matches");
    i18n.select("de");
    assert_eq!(i18n.tr_count("palette-matches", 1), "1 Treffer");
    assert_eq!(i18n.tr_count("palette-matches", 12_345), "12.345 Treffer");
}

// spec: EXT-238
#[test]
fn ext_238_the_language_tag_is_the_one_chosen_and_english_for_the_system_in_a_test() {
    let mut i18n = I18n::embedded();
    i18n.select("de");
    assert_eq!(i18n.tag(), "de");
    i18n.select(SYSTEM);
    assert_eq!(i18n.tag(), "en", "a test build never asks the system");
}
