//! The home folders of a sink (EXT-152, #1198): where in the sink's settings they are is the manifest key `home_keys` (a plain key, `home`, or the key
//! of a field of the rows of a list, `homes[].home`). The plan and the marks of the file list take the **union** of the folders; no folder at all,
//! or an empty one, is the whole vault. A sink without `home_keys` is read as before: the plain key `home` is the marks' scope (the plan is not
//! narrowed, the helper does that itself).

use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// The key the marks read when the manifest names none (the convention of the XWiki add-on).
pub const DEFAULT_KEY: &str = "home";

/// A folder as written in the settings (`/` between, any trailing or leading `/`, `.` parts) as a path of the vault.
fn folder(text: &str) -> PathBuf {
    text.trim().trim_matches('/').split('/').filter(|p| !p.is_empty() && *p != ".").collect()
}

/// The folders that `keys` (a plain key or `<list>[].<field>`) finds in the sink's settings `values`: none for a key that is not there; an empty
/// folder stays one, it is the whole vault.
pub fn homes_of(keys: &str, values: &Map<String, Value>) -> Vec<PathBuf> {
    match keys.split_once("[].") {
        Some((list, field)) => values.get(list).and_then(Value::as_array).into_iter().flatten().filter_map(|row| row.get(field)).filter_map(Value::as_str).map(folder).collect(),
        None => values.get(keys).and_then(Value::as_str).map(folder).into_iter().collect(),
    }
}

/// Whether the note or file `rel` is in one of the `homes`; nowhere to look is everywhere.
pub fn holds(homes: &[PathBuf], rel: &Path) -> bool {
    homes.is_empty() || homes.iter().any(|h| rel.starts_with(h))
}
