//! The caches of an extension in the data usage (EXT-016, EXT-058, EXT-045): the extension answers `usage` with a list
//! of caches (an id, a label, bytes) and clears one on `usage/clear`. The host checks the list (a cache id must be a
//! valid name part, so `<extension id>/<cache id>` is a registry key, EXT-043), keeps it, and asks the extension to
//! clear only an id it reported. The data-usage dialog lists [`Cache`]s next to the built-in ones: `app::wired` registers each
//! one in `data_usage::caches` under its key while the add-on is switched on, with a handle that asks the add-on to clear it.

use crate::registry::Key;
use serde_json::Value;
use shale_source_protocol::validate::MAX_TEXT;
use shale_source_protocol::Usage;
#[cfg(test)]
use shale_source_protocol::UsageClear;
use std::collections::HashSet;

/// The most caches one extension may report.
pub const MAX_CACHES: usize = 100;

/// One cache of an extension, as the data usage lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cache {
    /// `<extension id>/<cache id>`.
    pub key: Key,
    pub label: String,
    pub bytes: u64,
    /// The cache has a retention that the host's cleanup drives with `usage/prune` (EXT-102, USE-029).
    pub retention: bool,
}

/// The caches one extension reported.
pub struct Caches {
    extension: String,
    caches: Vec<Cache>,
}

impl Caches {
    pub fn new(extension: &str) -> Caches {
        Caches { extension: extension.to_string(), caches: Vec::new() }
    }

    /// Takes the result of a `usage` request. A list with a bad entry is refused as a whole (with the entry named) and
    /// the caches known before stay.
    pub fn update(&mut self, result: &Value) -> Result<(), String> {
        let reported: Vec<Usage> = serde_json::from_value(result.clone()).map_err(|e| format!("the usage list is not a list of caches: {e}"))?;
        if reported.len() > MAX_CACHES {
            return Err(format!("the add-on reports more than {MAX_CACHES} caches"));
        }
        let mut seen = HashSet::new();
        let mut caches = Vec::new();
        for u in reported {
            let key = Key::new(&self.extension, &u.id).map_err(|e| format!("the cache id {:?}: {e}", u.id.chars().take(60).collect::<String>()))?;
            if !seen.insert(u.id.clone()) {
                return Err(format!("the cache id {:?} is listed twice", u.id));
            }
            let label = u.label.trim();
            if label.is_empty() || label.len() > MAX_TEXT || label.chars().any(char::is_control) {
                return Err(format!("the cache {:?} has no usable label", u.id));
            }
            caches.push(Cache { key, label: label.to_string(), bytes: u.bytes, retention: u.retention });
        }
        self.caches = caches;
        Ok(())
    }

    /// The caches in the order the extension listed them.
    pub fn list(&self) -> &[Cache] {
        &self.caches
    }

    /// All of them together, in bytes.
    /// Built for tests only: the data usage lists each cache by itself.
    #[cfg(test)]
    pub fn total(&self) -> u64 {
        self.caches.iter().fold(0u64, |t, c| t.saturating_add(c.bytes))
    }

    /// The params of `usage/clear` for a cache the extension reported; none for any other key (the host never asks the
    /// extension to clear something it did not list, and never one of another extension).
    /// Built for tests only: the app's cache handle of a reported cache is the only thing that asks, and it holds the reported id.
    #[cfg(test)]
    pub fn clear_params(&self, key: &Key) -> Option<UsageClear> {
        self.caches.iter().find(|c| c.key == *key).map(|c| UsageClear { id: c.key.name().to_string() })
    }

    /// The extension cleared the cache: it holds no bytes now (the next `usage` says what is left).
    /// Built for tests only: the app asks for the caches again after a clear.
    #[cfg(test)]
    pub fn cleared(&mut self, key: &Key) {
        if let Some(c) = self.caches.iter_mut().find(|c| c.key == *key) {
            c.bytes = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(ext: &str, name: &str) -> Key {
        Key::new(ext, name).unwrap()
    }

    // spec: EXT-016, EXT-058
    #[test]
    fn ext_058_the_reported_caches_are_keyed_by_the_extension_and_listed_in_order() {
        let mut c = Caches::new("zammad");
        c.update(&json!([{"id": "thumbs", "label": " Thumbnails ", "bytes": 100}, {"id": "state", "label": "Ticket state", "bytes": u64::MAX}, {"id": "idx", "label": "Index", "bytes": 5}])).unwrap();
        let keys: Vec<&str> = c.list().iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["zammad/thumbs", "zammad/state", "zammad/idx"]);
        assert_eq!(c.list()[0].label, "Thumbnails");
        assert_eq!(c.total(), u64::MAX, "the sum does not overflow");
        assert_eq!(c.list()[0], Cache { key: key("zammad", "thumbs"), label: "Thumbnails".into(), bytes: 100, retention: false });
    }

    // spec: EXT-016, EXT-058
    #[test]
    fn ext_058_a_bad_list_is_refused_whole_and_the_old_caches_stay() {
        let mut c = Caches::new("zammad");
        c.update(&json!([{"id": "a", "label": "A", "bytes": 1}])).unwrap();
        let bad: [(Value, &str); 6] = [
            (json!("nope"), "not a list"),
            (json!([{"id": "Bad Id", "label": "x", "bytes": 1}]), "Bad Id"),
            (json!([{"id": "a", "label": "x", "bytes": 1}, {"id": "a", "label": "y", "bytes": 1}]), "twice"),
            (json!([{"id": "b", "label": "  ", "bytes": 1}]), "label"),
            (json!([{"id": "b", "label": "bad\u{7}", "bytes": 1}]), "label"),
            (Value::Array((0..=MAX_CACHES).map(|i| json!({"id": format!("c{i}"), "label": "x", "bytes": 1})).collect()), "more than"),
        ];
        for (value, word) in bad {
            let e = c.update(&value).unwrap_err();
            assert!(e.contains(word), "{e}");
            assert_eq!(c.list().len(), 1, "the caches known before stay");
        }
    }

    // spec: EXT-016, EXT-058
    #[test]
    fn ext_058_only_a_reported_cache_of_this_extension_can_be_cleared() {
        let mut c = Caches::new("zammad");
        c.update(&json!([{"id": "thumbs", "label": "Thumbnails", "bytes": 100}])).unwrap();
        assert_eq!(c.clear_params(&key("zammad", "thumbs")), Some(UsageClear { id: "thumbs".into() }));
        assert_eq!(c.clear_params(&key("zammad", "other")), None);
        assert_eq!(c.clear_params(&key("paperless", "thumbs")), None, "another extension's key is not ours");
        c.cleared(&key("zammad", "thumbs"));
        c.cleared(&key("zammad", "other"));
        assert_eq!(c.total(), 0);
    }
}
