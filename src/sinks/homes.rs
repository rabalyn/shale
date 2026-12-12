//! The home folders of a sink (EXT-152, #1198): where in the sink's settings they are is the manifest key `home_keys` (a plain key, `home`, or the key
//! of a field of the rows of a list, `homes[].home`). The plan and the marks of the file list take the **union** of the folders; no folder at all,
//! or an empty one, is the whole vault. A sink without `home_keys` is read as before: the plain key `home` is the marks' scope (the plan is not
//! narrowed, the helper does that itself).

use serde_json::{Map, Value};
use shale_source_protocol::SinkDecl;
use std::path::{Path, PathBuf};

/// The key the marks read when the manifest names none (the convention of the XWiki add-on).
pub const DEFAULT_KEY: &str = "home";

/// A folder as written in the settings (`/` between, any trailing or leading `/`, `.` parts) as a path of the vault.
fn folder(text: &str) -> PathBuf {
    text.trim().trim_matches('/').split('/').filter(|p| !p.is_empty() && *p != ".").collect()
}

/// The folders that `keys` (a plain key or `<list>[].<field>`) finds in the sink's settings `values`: none for a key that is not there; an empty
/// folder stays one, it is the whole vault. **A list with no rows** (or none at all) falls back to the plain key of the field's name (`home` for
/// `homes[].home`), the setting a sink had before it had a list, so a vault set up with one home keeps that home until the person makes a row of
/// the list (XWIKI-160); the rows win as soon as there is one.
pub fn homes_of(keys: &str, values: &Map<String, Value>) -> Vec<PathBuf> {
    let plain = |key: &str| -> Vec<PathBuf> { values.get(key).and_then(Value::as_str).map(folder).into_iter().collect() };
    match keys.split_once("[].") {
        Some((list, field)) => {
            let rows: Vec<PathBuf> = values.get(list).and_then(Value::as_array).into_iter().flatten().filter_map(|row| row.get(field)).filter_map(Value::as_str).map(folder).collect();
            if rows.is_empty() {
                plain(field)
            } else {
                rows
            }
        }
        None => plain(keys),
    }
}

/// The folders of the sink `decl` in its settings `values`: where its `home_keys` says, else the plain key [`DEFAULT_KEY`].
pub fn of_decl(decl: &SinkDecl, values: &Map<String, Value>) -> Vec<PathBuf> {
    homes_of(decl.home_keys.as_deref().unwrap_or(DEFAULT_KEY), values)
}

/// Whether the note or file `rel` is in one of the `homes`; nowhere to look is everywhere.
pub fn holds(homes: &[PathBuf], rel: &Path) -> bool {
    homes.is_empty() || homes.iter().any(|h| rel.starts_with(h))
}
