//! The adapter between the texts of add-ons (protocol feature `texts`, #1230, ADR-0092, EXT-577 to EXT-582) and the core's
//! language mechanism: a [`Text`] an add-on sent becomes the words to show ([`text`]), and each add-on that names
//! `languages` has a space of its own there (`i18n::set_space`, LANG-018) under its id. The space is made when the
//! manifest is read ([`read_manifest`], in this thread, so also on a thread that only reads manifests) and follows the
//! installed set and the switches ([`keep`]). The mechanism itself knows no add-on and no protocol (ADR-0090).

mod files;
mod manifest;

#[cfg(test)]
mod tests;

pub use files::{package_of, Package};
#[cfg(test)]
pub use manifest::check_manifest;
pub use manifest::{english_manifest, read_manifest};

use crate::i18n::{self, tr, Failed};
use crate::remote_text::plain_name;
use shale_source_protocol::{Manifest, Text, TextValue, Unit};
use std::cell::RefCell;
use std::collections::BTreeMap;

/// The features the host offers an add-on that names `languages` (EXT-578): only then may it send a key with values.
pub fn features(manifest: Option<&Manifest>) -> Vec<&'static str> {
    match manifest.filter(|m| !m.languages.is_empty()) {
        Some(_) => vec![shale_source_protocol::feature::TEXTS],
        None => Vec::new(),
    }
}

/// What became of the language files of an add-on.
struct Registered {
    /// the files that were refused, shown on the add-on's page (LANG-019)
    failed: Vec<Failed>,
    /// why there is no English, so that the add-on is not started
    unusable: Option<String>,
    /// whether its space is there
    live: bool,
}

thread_local! {
    static REGISTERED: RefCell<BTreeMap<String, Registered>> = const { RefCell::new(BTreeMap::new()) };
}

/// Makes the space of the add-on of `package` from its files and the person's own, and keeps what failed.
fn register(package: &Package, languages: &[String]) {
    let (files, mut failed) = package.language_files(languages);
    let unusable = match i18n::set_space(package.id(), &files) {
        Ok(more) => {
            failed.extend(more);
            None
        }
        Err(why) => {
            tracing::warn!(extension = %package.id(), "its texts are not used: {}: {}", why.file, why.reason);
            failed.retain(|f| f.file != why.file);
            failed.push(why.clone());
            Some(format!("{}: {}", why.file, why.reason))
        }
    };
    let entry = Registered { failed, live: unusable.is_none(), unusable };
    REGISTERED.with_borrow_mut(|all| all.insert(package.id().to_string(), entry));
}

/// Keeps the spaces as the add-ons need them: `on` are those that are switched on and name languages (with their package),
/// `installed` the ids of all that are installed. The space of an add-on that is switched off or gone is dropped.
pub fn keep(on: &[(Package, Vec<String>)], installed: &[String]) {
    let dropped: Vec<String> = REGISTERED.with_borrow_mut(|all| {
        let off: Vec<String> = all.iter().filter(|(id, r)| r.live && !on.iter().any(|(p, _)| p.id() == id.as_str())).map(|(id, _)| id.clone()).collect();
        for id in &off {
            if let Some(r) = all.get_mut(id) {
                r.live = false;
            }
        }
        all.retain(|id, _| installed.contains(id));
        off
    });
    for id in dropped {
        i18n::drop_space(&id);
    }
    for (package, languages) in on {
        let live = REGISTERED.with_borrow(|all| all.get(package.id()).is_some_and(|r| r.live || r.unusable.is_some()));
        if !live {
            register(package, languages);
        }
    }
}

/// The language files of add-on `addon` that were refused (LANG-019).
pub fn failed_files(addon: &str) -> Vec<Failed> {
    REGISTERED.with_borrow(|all| all.get(addon).map(|r| r.failed.clone()).unwrap_or_default())
}

/// Why add-on `addon` must not be started: its English texts cannot be used (LANG-019).
pub fn unusable(addon: &str) -> Option<String> {
    REGISTERED.with_borrow(|all| all.get(addon).and_then(|r| r.unusable.clone()))
}

/// The common word of the core for `id` (EXT-582); none for one this version does not have.
fn common_word(id: &str) -> Option<String> {
    Some(match id {
        "add" => tr("addon-common-add"),
        "all" => tr("addon-common-all"),
        "back" => tr("addon-common-back"),
        "cancel" => tr("addon-common-cancel"),
        "clear" => tr("addon-common-clear"),
        "close" => tr("addon-common-close"),
        "copy" => tr("addon-common-copy"),
        "delete" => tr("addon-common-delete"),
        "details" => tr("addon-common-details"),
        "done" => tr("addon-common-done"),
        "edit" => tr("addon-common-edit"),
        "error" => tr("addon-common-error"),
        "loading" => tr("addon-common-loading"),
        "more" => tr("addon-common-more"),
        "name" => tr("addon-common-name"),
        "new" => tr("addon-common-new"),
        "next" => tr("addon-common-next"),
        "no" => tr("addon-common-no"),
        "none" => tr("addon-common-none"),
        "open" => tr("addon-common-open"),
        "open-in-the-browser" => tr("addon-common-open-in-the-browser"),
        "refresh" => tr("addon-common-refresh"),
        "remove" => tr("addon-common-remove"),
        "save" => tr("addon-common-save"),
        "search" => tr("addon-common-search"),
        "settings" => tr("addon-common-settings"),
        "today" => tr("addon-common-today"),
        "try-again" => tr("addon-common-try-again"),
        "undo" => tr("addon-common-undo"),
        "unknown" => tr("addon-common-unknown"),
        "yes" => tr("addon-common-yes"),
        _ => return None,
    })
}

/// The core's unit for one of the protocol; none for a unit this build does not know.
pub(crate) fn unit_of(unit: Option<&Unit>) -> Option<i18n::Unit> {
    Some(match unit {
        None => i18n::Unit::None,
        Some(Unit::Mg) => i18n::Unit::Mg,
        Some(Unit::G) => i18n::Unit::G,
        Some(Unit::Kg) => i18n::Unit::Kg,
        Some(Unit::Ml) => i18n::Unit::Ml,
        Some(Unit::L) => i18n::Unit::L,
        Some(Unit::Piece) => i18n::Unit::Piece,
        Some(Unit::Other(_)) => return None,
    })
}

/// A value of the protocol as the core's; what this version does not know is "unknown" and never shown raw (EXT-580).
fn value_of(value: &TextValue) -> i18n::Value {
    match value {
        TextValue::Count(n) => i18n::Value::Count(*n),
        TextValue::Number(n) => i18n::Value::Number(n.clone()),
        TextValue::Amount { number, unit } => unit_of(unit.as_ref()).map_or(i18n::Value::Unknown, |unit| i18n::Value::Amount { number: number.clone(), unit }),
        TextValue::Money { number, currency } => i18n::Value::Money { number: number.clone(), currency: currency.clone() },
        TextValue::Day(day) => i18n::Value::Day(day.clone()),
        TextValue::Time(time) => i18n::Value::Time(time.clone()),
        TextValue::Minutes(n) => i18n::Value::Minutes(*n),
        TextValue::Bytes(n) => i18n::Value::Bytes(*n),
        TextValue::Content(content) => i18n::Value::Content(content.clone()),
        TextValue::Choice(word) => i18n::Value::Choice(word.clone()),
        TextValue::Unknown(_) => i18n::Value::Unknown,
    }
}

/// The words to show for a text that add-on `addon` sent (EXT-577), in this thread's language.
pub fn text(addon: &str, text: &Text) -> String {
    match text {
        Text::Plain(plain) => plain.clone(),
        Text::Content(content) => plain_name(content),
        Text::Common { common, en } => common_word(common).unwrap_or_else(|| plain_name(en)),
        Text::Key { key, values } => {
            let values: Vec<(String, i18n::Value)> = values.iter().map(|(name, value)| (name.clone(), value_of(value))).collect();
            i18n::tr_space(addon, key, &values)
        }
    }
}
