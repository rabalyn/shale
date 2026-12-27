//! The cache rows of an add-on that runs, made up for the pictures of a screenshot run (USE-029, EXT-058): a cache is registered in
//! the data usage only while its add-on runs and answers `usage`, and the screenshot demo runs no add-on. [`register`] takes the answer
//! a running add-on gives (checked like a real one, `Caches::update`) and registers its caches with a fixed size that cannot be cleared.
//! Only the demo views of `--screenshot` call it, never a normal run.

use crate::data_usage::caches::{addon_cache, register_live, AddonCache};
use crate::data_usage::{CacheStats, Freed};
use crate::extension::services::usage::Caches;
use crate::registry::leak_str;
use serde_json::Value;

/// A cache with the size the demo gives it.
struct Fixed(u64);

impl AddonCache for Fixed {
    fn stats(&self) -> Result<CacheStats, String> {
        Ok(CacheStats { bytes: self.0, ..CacheStats::default() })
    }

    fn clear(&self) -> Result<Freed, String> {
        Err("this is the demo of a screenshot run: no add-on runs".to_string())
    }
}

/// What the Zammad add-on answers to `usage` while it runs: its one row, with the retention (the same id and label as the add-on's).
pub(crate) fn zammad_answer() -> Value {
    serde_json::json!([{"id": "tickets", "label": "Zammad tickets", "bytes": 48_000_000u64, "retention": true}])
}

/// Registers the caches in `answer` (what add-on `addon` answers to `usage`) as the data usage lists them while it runs; the first
/// problem, when the answer is not a valid list or a cache cannot be listed.
pub(crate) fn register(addon: &str, answer: &Value) -> Result<(), String> {
    let mut caches = Caches::new(addon);
    caches.update(answer)?;
    let owner = crate::extension::app::page::title_of(addon);
    for c in caches.list() {
        let handle: &'static Fixed = Box::leak(Box::new(Fixed(c.bytes)));
        let desc = addon_cache(c.key.clone(), leak_str(&format!("{owner}: {}", c.label)), handle, c.retention);
        register_live(desc).map_err(|e| format!("a cache of an add-on is not listed: {e}"))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_usage::{self, CacheId, Places};
    use crate::registry::Key;

    // spec: USE-029, EXT-058
    #[test]
    fn use_029_the_demo_lists_the_cache_row_of_a_running_zammad_with_its_retention() {
        let dir = test_dir::TestDir::new("demo-cache-row");
        let places = Places::in_folder(&dir.join("places"));
        let key = Key::new("zammad", "tickets").unwrap();
        assert!(CacheId::of_key(&key).is_none(), "no add-on runs, so no row");
        assert!(register("zammad", &serde_json::json!("nope")).is_err(), "an answer that is no list is refused like a real one");
        register("zammad", &zammad_answer()).unwrap();
        let id = CacheId::of_key(&key).expect("the row is listed");
        assert_eq!((id.name(), id.kept_current()), ("Zammad: Zammad tickets", false), "a row with a retention is not kept current");
        assert_eq!(data_usage::stats(id, &places).unwrap().bytes, 48_000_000);
        assert!(data_usage::clear(id, &places, None).is_err(), "the demo row cannot be cleared");
    }
}
