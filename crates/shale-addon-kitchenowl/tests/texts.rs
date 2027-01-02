//! The texts of the add-on (EXT-583, KOW-022).

use shale_addon_sdk::texts_check::{check_texts, TextsUnderTest};
use std::path::PathBuf;

fn file(path: PathBuf) -> String {
    std::fs::read_to_string(path).unwrap()
}

// spec: KOW-022
#[test]
fn kow_022_the_texts_are_complete_in_english_and_german() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let sources: Vec<(String, String)> = std::fs::read_dir(root.join("src"))
        .unwrap()
        .flatten()
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), entry.path()))
        .filter(|(name, _)| name.ends_with(".rs") && !name.ends_with("_tests.rs") && name != "fake_server.rs")
        .map(|(name, path)| (name, file(path)))
        .collect();
    let borrowed: Vec<(&str, &str)> = sources.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    let (en, de, manifest) = (file(root.join("i18n").join("en.ftl")), file(root.join("i18n").join("de.ftl")), file(root.join("manifest.toml")));
    let problems = check_texts(&TextsUnderTest { en: &en, de: Some(&de), sources: &borrowed, manifest: &manifest });
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
