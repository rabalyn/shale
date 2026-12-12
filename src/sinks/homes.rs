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
    rows_of(keys, values).into_iter().map(|(home, _)| home).collect()
}

/// [`homes_of`] with what else the row says in text, for a list of the homes a person chooses from (XWIKI-162): the other text fields of the row that are
/// not empty, joined with `, ` (the XWiki's target, for one); empty for a plain key and for a row that says nothing else.
pub fn rows_of(keys: &str, values: &Map<String, Value>) -> Vec<(PathBuf, String)> {
    let plain = |key: &str| -> Vec<(PathBuf, String)> { values.get(key).and_then(Value::as_str).map(|h| (folder(h), String::new())).into_iter().collect() };
    match keys.split_once("[].") {
        Some((list, field)) => {
            let rows: Vec<(PathBuf, String)> = values
                .get(list)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|row| {
                    let home = row.get(field)?.as_str()?;
                    let rest: Vec<&str> = row.as_object().into_iter().flatten().filter(|(k, _)| k.as_str() != field).filter_map(|(_, v)| v.as_str()).map(str::trim).filter(|t| !t.is_empty()).collect();
                    Some((folder(home), rest.join(", ")))
                })
                .collect();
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

/// [`of_decl`] with the rows' other texts ([`rows_of`]).
pub fn rows_of_decl(decl: &SinkDecl, values: &Map<String, Value>) -> Vec<(PathBuf, String)> {
    rows_of(decl.home_keys.as_deref().unwrap_or(DEFAULT_KEY), values)
}

/// Whether the note or file `rel` is in one of the `homes`; nowhere to look is everywhere.
pub fn holds(homes: &[PathBuf], rel: &Path) -> bool {
    homes.is_empty() || homes.iter().any(|h| rel.starts_with(h))
}
