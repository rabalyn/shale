//! The texts of add-ons: the adapter, the package files and the manifest (#1230).

#![cfg(test)]

use super::*;
use crate::extension::package::cached::Cached;
use crate::extension::package::installer::{BundledInstaller, Installer, Kind};
use crate::extension::package::target::Target;
use shale_source_protocol::COMMON_WORDS;
use std::path::Path;
use test_dir::TestDir;

const EN: &str = "addon-name = Shopping\nhello = Hello\nitems = { $n ->\n    [one] { $n-shown } item\n   *[other] { $n-shown } items\n}\nqty = You need { $amount }\n";
const DE: &str = "addon-name = Einkaufen\nhello = Hallo\n";

fn manifest_text(id: &str, languages: &str) -> String {
    format!("id = \"{id}\"\nversion = \"1.0.0\"\nlanguages = [{languages}]\nname = {{ key = \"addon-name\" }}\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n")
}

fn write(dir: &Path, name: &str, text: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(name), text).unwrap();
}

fn downloaded(dir: &TestDir, id: &str, en: &str, de: &str) -> Package {
    write(&dir.path().join("i18n"), "en.ftl", en);
    write(&dir.path().join("i18n"), "de.ftl", de);
    Package::downloaded(dir.path().to_path_buf(), id)
}

/// A file that is refused as a whole, unlike one with a bad entry, which only lacks that entry (LANG-005).
fn refused() -> String {
    format!("hello = {}\n", "{".repeat(200))
}

fn key(key: &str, values: Vec<(&str, TextValue)>) -> Text {
    Text::Key { key: key.to_string(), values: values.into_iter().map(|(n, v)| (n.to_string(), v)).collect() }
}

#[test]
fn ext_582_every_common_word_is_the_cores_in_english_and_german() {
    for (language, german) in [("en", false), ("de", true)] {
        i18n::select(language);
        for word in COMMON_WORDS {
            let shown = text("demo", &Text::Common { common: word.id.to_string(), en: "sent along".to_string() });
            assert_eq!(shown, if german { word.de } else { word.en }, "{}", word.id);
        }
    }
    i18n::select("en");
    assert_eq!(text("demo", &Text::Common { common: "from-a-later-version".to_string(), en: "Sent\nalong".to_string() }), plain_name("Sent\nalong"));
}

#[test]
fn ext_577_a_key_is_worded_from_the_add_ons_space_with_its_values() {
    let dir = TestDir::new("texts-values");
    let manifest = read_manifest(&manifest_text("demo-values", "\"en\", \"de\""), &downloaded(&dir, "demo-values", EN, DE)).unwrap();
    assert_eq!(manifest.name.as_deref(), Some("Shopping"));
    assert_eq!(text("demo-values", &key("items", vec![("n", TextValue::Count(1))])), "1 item");
    assert_eq!(text("demo-values", &key("items", vec![("n", TextValue::Count(1000))])), "1,000 items");
    assert_eq!(text("demo-values", &key("qty", vec![("amount", TextValue::Amount { number: "2".to_string(), unit: Some(Unit::Piece) })])), "You need 2x");
    assert_eq!(text("demo-values", &Text::Plain("as sent".to_string())), "as sent");
}

#[test]
fn ext_580_a_sort_or_unit_of_a_later_version_is_unknown_and_never_shown_as_it_came() {
    let dir = TestDir::new("texts-unknown");
    read_manifest(&manifest_text("demo-unknown", "\"en\", \"de\""), &downloaded(&dir, "demo-unknown", EN, DE)).unwrap();
    let stone = TextValue::Amount { number: "2".to_string(), unit: Some(Unit::Other("stone".to_string())) };
    for value in [stone, TextValue::Unknown("zzz".to_string())] {
        assert_eq!(text("demo-unknown", &key("qty", vec![("amount", value)])), "You need Unknown");
    }
}

#[test]
fn lang_019_a_broken_german_file_is_named_and_english_is_used() {
    let dir = TestDir::new("texts-broken");
    let package = downloaded(&dir, "demo-broken", EN, &refused());
    i18n::select("de");
    let manifest = read_manifest(&manifest_text("demo-broken", "\"en\", \"de\""), &package).unwrap();
    i18n::select("en");
    assert_eq!(manifest.name.as_deref(), Some("Shopping"));
    assert_eq!(failed_files("demo-broken").iter().map(|f| f.file.as_str()).collect::<Vec<_>>(), ["de.ftl"]);
    assert_eq!(unusable("demo-broken"), None);
}

#[test]
fn lang_019_without_usable_english_the_add_on_is_not_started() {
    let dir = TestDir::new("texts-no-english");
    let package = downloaded(&dir, "demo-no-english", &refused(), DE);
    read_manifest(&manifest_text("demo-no-english", "\"en\", \"de\""), &package).unwrap();
    assert!(unusable("demo-no-english").is_some_and(|why| why.starts_with("en.ftl:")));
}

#[test]
fn ext_581_a_package_is_refused_without_the_files_and_keys_its_manifest_names() {
    let dir = TestDir::new("texts-check");
    let package = downloaded(&dir, "demo-check", EN, DE);
    assert_eq!(check_manifest(&manifest_text("demo-check", "\"en\", \"de\""), &package).unwrap().name.as_deref(), Some("Shopping"));
    assert!(check_manifest(&manifest_text("demo-check", "\"de\""), &package).unwrap_err().contains("without en"));
    assert!(check_manifest(&manifest_text("demo-check", "\"en\", \"fr\""), &package).unwrap_err().contains("i18n/fr.ftl"));
    write(&dir.path().join("i18n"), "en.ftl", "hello = Hello\n");
    assert!(check_manifest(&manifest_text("demo-check", "\"en\""), &package).unwrap_err().contains("addon-name"));
    std::fs::remove_file(dir.path().join("i18n").join("en.ftl")).unwrap();
    assert!(check_manifest(&manifest_text("demo-check", "\"en\""), &package).unwrap_err().contains("i18n/en.ftl"));
}

#[test]
fn lang_017_package_files_have_plain_names_and_a_size_limit() {
    let dir = TestDir::new("texts-files");
    let package = Package::downloaded(dir.path().join("package"), "demo-files");
    write(&dir.path().join("package"), "icons.json", "{}");
    write(dir.path(), "outside", "x");
    assert_eq!(package.file("icons.json"), Some(b"{}".to_vec()));
    for name in ["../outside", "..", ".hidden", "a/b", ""] {
        assert_eq!(package.file(name), None, "{name}");
    }
    let large = "x".repeat(usize::try_from(files::MAX_PACKAGE_FILE).unwrap() + 1);
    write(&dir.path().join("package"), "large", &large);
    assert_eq!(package.file("large"), None);
}

#[cfg(unix)]
#[test]
fn lang_019_a_link_in_a_package_is_not_followed() {
    let dir = TestDir::new("texts-links");
    write(&dir.path().join("elsewhere"), "en.ftl", EN);
    std::fs::create_dir_all(dir.path().join("package")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("elsewhere"), dir.path().join("package").join("i18n")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("elsewhere").join("en.ftl"), dir.path().join("package").join("linked")).unwrap();
    let package = Package::downloaded(dir.path().join("package"), "demo-links");
    assert_eq!(package.file("linked"), None);
    assert_eq!(package.language_file("en"), None);
}

#[test]
fn lang_028_a_shipped_add_on_follows_the_language_and_its_switch() {
    let dir = TestDir::new("texts-shipped");
    let target = Target::current().unwrap();
    write(dir.path(), &target.helper_name("demo-shipped"), "");
    write(dir.path(), "shale-source-demo-shipped.toml", &manifest_text("demo-shipped", "\"en\", \"de\""));
    write(&dir.path().join("shale-source-demo-shipped.i18n"), "en.ftl", EN);
    write(&dir.path().join("shale-source-demo-shipped.i18n"), "de.ftl", DE);
    let cached = Cached::new(Box::new(BundledInstaller::new(Kind::MacBundle, dir.path().to_path_buf(), "1.0.0", target)));
    let on = ["demo-shipped".to_string()];
    i18n::select("en");
    assert!(cached.follow_texts(&on));
    assert_eq!(cached.manifest("demo-shipped").and_then(|m| m.name).as_deref(), Some("Shopping"));
    assert!(!cached.follow_texts(&on), "nothing changed");
    i18n::select("de");
    assert!(cached.follow_texts(&on));
    assert_eq!(cached.manifest("demo-shipped").and_then(|m| m.name).as_deref(), Some("Einkaufen"));
    assert_eq!(i18n::tr_space("demo-shipped", "hello", &[]), "Hallo");
    assert!(!cached.follow_texts(&[]));
    assert_eq!(i18n::tr_space("demo-shipped", "hello", &[]), "Text fehlt");
    cached.follow_texts(&on);
    assert_eq!(i18n::tr_space("demo-shipped", "hello", &[]), "Hallo");
    i18n::select("en");
}

// spec: EXT-578
#[test]
fn ext_578_the_host_offers_texts_to_an_add_on_that_names_languages_only() {
    let lists = "[shared_lists]\nname = \"Pinboard\"\nicon = \"tasks\"\n";
    for (tag, table) in [("plain", ""), ("lists", lists)] {
        for (languages, offered) in [("", false), ("\"en\", \"de\"", true)] {
            let id = format!("demo-{tag}-{offered}");
            let dir = TestDir::new(&format!("texts-hello-{tag}-{offered}"));
            // (a label may be a key only where the manifest names languages)
            let mut text = manifest_text(&id, languages);
            if !offered {
                text = text.replace("{ key = \"addon-name\" }", "\"Demo\"");
            }
            text.push_str(table);
            let manifest = read_manifest(&text, &downloaded(&dir, &id, EN, DE)).unwrap();
            let hello = crate::extension::app::testkit::window_hello(&id, &manifest);
            assert_eq!(hello.features.iter().any(|f| f == shale_source_protocol::feature::TEXTS), offered, "{id}: {:?}", hello.features);
        }
    }
}
