//! Hostile language files (I18N-004, I18N-006): refused or partly loaded, no panic, bounded output.

use super::load::{parse, MAX_I18N_FILE_BYTES, MAX_I18N_MESSAGES, MAX_I18N_NESTING};
use super::*;

/// A language "xx" from `text`; a file must name itself (I18N-003), so a `language-name` message comes first, and a
/// `language-name` of the text itself (the later one) replaces it.
fn loaded(text: &str) -> I18n {
    let mut i18n = I18n::embedded();
    i18n.add_file("xx", format!("language-name = Hostile\n{text}").as_bytes()).unwrap();
    i18n.select("xx");
    i18n
}

// spec: I18N-004
#[test]
fn i18n_004_an_oversize_or_non_utf8_or_overfull_file_is_refused() {
    let big = format!("language-name = X\n# {}\n", "a".repeat(MAX_I18N_FILE_BYTES as usize));
    assert!(parse(big.as_bytes()).unwrap_err().contains("larger"));
    assert!(parse(&[b'a', 0xc3, 0x28]).unwrap_err().contains("UTF-8"));
    let many: String = (0..=MAX_I18N_MESSAGES).map(|n| format!("k{n} = v\n")).collect();
    assert!(parse(many.as_bytes()).unwrap_err().contains("messages"));
    let at_limit: String = (0..MAX_I18N_MESSAGES).map(|n| format!("k{n} = v\n")).collect();
    assert!(parse(at_limit.as_bytes()).is_ok());
    // the limits are the ones the spec names
    assert_eq!((MAX_I18N_FILE_BYTES, MAX_I18N_MESSAGES), (256 * 1024, 5000));
    // a file on disk over the limit is refused as a whole and reported
    let dir = test_dir::TestDir::new("i18n-oversize");
    std::fs::write(dir.path().join("xx.ftl"), big).unwrap();
    let mut i18n = I18n::embedded();
    i18n.load_dir(dir.path());
    assert_eq!(i18n.failed().len(), 1);
    assert_eq!(i18n.languages().len(), 2);
}

// spec: I18N-006
#[test]
fn i18n_006_hostile_files_never_panic_and_the_output_is_bounded() {
    // a cycle, a message that refers to itself, and a missing term
    let i18n = loaded("language-name = X\na = { b }\nb = { a }\nself = { self }\nt = { -nope }\npalette-hint = ok\npalette-title = { a }");
    assert_eq!(i18n.tr("palette-hint"), "ok");
    assert_eq!(i18n.tr("palette-title"), "Command palette", "a cycle uses the English text");
    // nesting too deep is refused before the parser sees it (it recurses, and a stack overflow cannot be caught)
    let deep = format!("language-name = X\npalette-hint = {}x{}\n", "{".repeat(MAX_I18N_NESTING + 1), "}".repeat(MAX_I18N_NESTING + 1));
    assert!(parse(deep.as_bytes()).unwrap_err().contains("nests"));
    let deeper = format!("palette-hint = {}x{}\n", "{ ".repeat(100_000), " }".repeat(100_000));
    assert!(parse(deeper.as_bytes()).is_err(), "no stack overflow, whatever the nesting");
    // too many placeables in one message
    let placeables = format!("language-name = X\npalette-hint = {}\npalette-title = ok\n", "{ \"a\" }".repeat(500));
    let i18n = loaded(&placeables);
    assert_eq!(i18n.tr("palette-hint"), "Type a command…", "too many placeables use the English text");
    assert_eq!(i18n.tr("palette-title"), "ok");
    // a function of the system is not there: an unknown function is an error, so English shows
    let functions = loaded("language-name = X\npalette-hint = { NUMBER(1) }{ DATETIME(1) }{ SYSTEM() }\n");
    assert_eq!(functions.tr("palette-hint"), "Type a command…");
    // a text is cut: a 200 KiB message referred to many times stays below the bound
    let long = "a".repeat(200 << 10);
    let text = format!("language-name = X\nlong = {long}\npalette-hint = {}\n", "{ long }".repeat(90));
    let bounded = loaded(&text).tr("palette-hint");
    assert!(bounded.len() <= MAX_I18N_TEXT_BYTES, "{} bytes", bounded.len());
    // a separator is cut too
    let mut sep = I18n::embedded();
    sep.add_file("yy", format!("language-name = Y\nnumber-group = {}\n", "-".repeat(1000)).as_bytes()).unwrap();
    sep.select("yy");
    assert!(sep.int(1_000_000).len() < 40);
    // junk of every kind: no panic, and the embedded texts still show
    for junk in ["", "\0\0\0", "{{{{", "}}}}", "a = { $x -> }", "a = { $x -> [one] }", "-t = x\na = { -t(", "a =\n  .b = \n", "\u{feff}language-name = X", "a = { \"unterminated"] {
        let i18n = loaded(&format!("language-name = X\n{junk}\n"));
        assert_eq!(i18n.tr("palette-title"), "Command palette", "{junk:?}");
    }
}
