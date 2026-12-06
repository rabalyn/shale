//! The tests of the typed values of the Paperless page (DMS-025, DMS-027, DMS-029, DMS-030).

use super::*;
use std::path::Path;

fn saved() -> PaperlessVault {
    PaperlessVault { url: "https://paperless.example".into(), aliases: vec!["https://paperless.lan".into(), "https://p.example/paperless".into()], prefix: "doc".into(), pick: Pick::Download }
}

// spec: DMS-025
#[test]
fn dms_025_the_form_starts_from_what_is_saved_and_builds_the_same_settings_again() {
    let f = Form::from_saved(Path::new("vault"), &saved());
    assert_eq!((f.url.as_str(), f.prefix.as_str(), f.pick, f.aliases.lines().count()), ("https://paperless.example", "doc", Pick::Download, 2));
    assert!(f.token.is_empty(), "the token is never shown again");
    assert_eq!(f.built(), Ok(saved()), "nothing changes by opening the page and saving it");
    let fresh = Form::from_saved(Path::new("vault"), &PaperlessVault::default());
    assert_eq!((fresh.url.as_str(), fresh.prefix.as_str(), fresh.pick), ("", "d", Pick::Link));
}

// spec: DMS-027, DMS-029
#[test]
fn dms_027_what_is_typed_is_cleaned_or_refused_in_words_and_a_bad_value_changes_nothing() {
    let mut f = Form::from_saved(Path::new("vault"), &PaperlessVault::default());
    f.url = " https://paperless.example/api/ ".into();
    f.aliases = "https://paperless.lan/, https://paperless.example".into();
    f.prefix = " DOC ".into();
    assert_eq!(f.built(), Ok(PaperlessVault { url: "https://paperless.example".into(), aliases: vec!["https://paperless.lan".into()], prefix: "doc".into(), pick: Pick::Link }));
    f.prefix = "p".into();
    assert!(f.built().unwrap_err().contains("another completion"));
    f.prefix = "d".into();
    f.aliases = "http://elsewhere.example".into();
    assert!(f.built().unwrap_err().contains("only https"));
    f.aliases = String::new();
    f.url = "https://paperless.example?token=x".into();
    assert!(f.built().unwrap_err().contains("query"));
}

// spec: DMS-030
#[test]
fn dms_030_an_empty_address_means_no_server_and_keeps_the_other_choices() {
    let mut f = Form::from_saved(Path::new("vault"), &saved());
    f.url = "  ".into();
    let built = f.built().unwrap();
    assert!(!built.is_configured(), "no server: no Paperless entry anywhere");
    assert_eq!((built.prefix.as_str(), built.pick, built.aliases.len()), ("doc", Pick::Download, 0), "aliases belong to the address and go with it");
    f.prefix = "no way".into();
    assert!(f.built().is_err(), "a bad prefix is refused even then");
}
