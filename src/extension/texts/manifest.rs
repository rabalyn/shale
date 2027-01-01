//! A manifest with texts of its own (EXT-581): where it names `languages`, a label may be `{ key = "…" }`, and it is
//! resolved here, before the [`Manifest`] is made of it. A manifest without `languages` is read as before.

use super::{register, Package};
use crate::i18n;
use shale_source_protocol::{with_manifest_texts, Manifest};

#[derive(serde::Deserialize)]
struct Languages {
    #[serde(default)]
    languages: Vec<String>,
}

/// The languages a manifest names; none when it has none or cannot be read.
fn languages_of(text: &str) -> Vec<String> {
    toml::from_str::<Languages>(text).map(|l| l.languages).unwrap_or_default()
}

fn not_a_manifest(e: impl std::fmt::Display) -> String {
    format!("manifest.toml is not a manifest ({e})")
}

/// The manifest with its keys replaced by the texts `lookup` gives.
fn resolved(text: &str, lookup: &dyn Fn(&str) -> String) -> Result<Manifest, String> {
    let value: serde_json::Value = toml::from_str(text).map_err(not_a_manifest)?;
    let value = with_manifest_texts(value, &|key| Some(lookup(key))).map_err(|_| not_a_manifest("a text is missing"))?;
    serde_json::from_value(value).map_err(not_a_manifest)
}

/// The manifest of the add-on of `package` for use, from the text of its file: its space is made, and its labels are in the
/// language of this thread. A key that no file has is the core's "Text missing" (LANG-020).
pub fn read_manifest(text: &str, package: &Package) -> Result<Manifest, String> {
    let languages = languages_of(text);
    if languages.is_empty() {
        return toml::from_str(text).map_err(not_a_manifest);
    }
    register(package, &languages);
    resolved(text, &|key| i18n::tr_space(package.id(), key, &[]))
}

/// The manifest with its labels in English, whatever the language of the window is, so that a search finds them in both
/// (LANG-028); none for a manifest without texts of its own, which is shown as it is written.
pub fn english_manifest(text: &str, package: &Package) -> Option<Manifest> {
    if languages_of(text).is_empty() {
        return None;
    }
    let (files, _) = package.language_files(&[i18n::ENGLISH.to_string()]);
    let english = i18n::english_of(&files);
    resolved(text, &|key| english(key).unwrap_or_default()).ok()
}

/// The checks of a package that is installed (EXT-581, LANG-019): every language it names is there, English is usable and
/// has every key of the manifest. The labels of the manifest it gives are the English ones; no space is kept.
#[cfg(test)]
pub fn check_manifest(text: &str, package: &Package) -> Result<Manifest, String> {
    let languages = languages_of(text);
    if languages.is_empty() {
        return toml::from_str(text).map_err(not_a_manifest);
    }
    if !languages.iter().any(|l| l == i18n::ENGLISH) {
        return Err("manifest.toml names languages without en".to_string());
    }
    if let Some(missing) = languages.iter().find(|tag| package.language_file(tag).is_none()) {
        return Err(format!("the package has no i18n/{}.ftl, which manifest.toml names", i18n::cut_content(missing)));
    }
    // the package's own English alone: a file of the person who installs it does not make a package whole
    let id = package.id();
    let file = package.language_file(i18n::ENGLISH).map(|bytes| (i18n::ENGLISH.to_string(), bytes));
    let mut english = i18n::I18n::embedded();
    english.set_space(id, file.as_slice()).map_err(|why| format!("i18n/{} of the package cannot be used: {}", why.file, why.reason))?;
    let value: serde_json::Value = toml::from_str(text).map_err(not_a_manifest)?;
    let lacking: Vec<String> = shale_source_protocol::manifest_keys(&value).into_iter().filter(|key| !english.in_english(id, key)).take(5).map(|key| i18n::cut_content(&key)).collect();
    if !lacking.is_empty() {
        return Err(format!("i18n/en.ftl of the package lacks keys that manifest.toml uses: {}", lacking.join(", ")));
    }
    resolved(text, &|key| english.tr_space(id, key, &[]))
}
