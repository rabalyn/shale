//! What the front matter lists from the LaTeX template sets of the vault (EDIT-311, EDIT-313, #1295): the `<set>/<kind>` pairs and the
//! fields of a kind. Read only through the public functions of `pdf::tex::sets` (the LaTeX part moves into an add-on, #1239), so this
//! file is the one place that changes with it.

use crate::pdf::tex::sets;
use std::path::Path;

/// One field of a kind: the property it is read from, the label the manifest gives it and the values it accepts (TEX-065).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct KindField {
    pub key: String,
    pub label: String,
    pub choices: Vec<String>,
}

/// Every `<set>/<kind>` of the sets of the vault at `root` with the name of the kind, by set and kind.
pub(super) fn pairs(root: &Path) -> Vec<(String, String)> {
    sets::scan(root)
        .into_iter()
        .filter_map(|e| e.info.ok())
        .flat_map(|set| {
            let set_id = set.id;
            set.kinds.into_iter().map(move |(id, kind)| (format!("{set_id}/{id}"), kind.name))
        })
        .collect()
}

/// The fields of the kind that `choice` (the value of `latex-template:`, `<set>/<kind>`) names; none when it names no kind of the vault.
pub(super) fn fields_of(root: &Path, choice: &str) -> Vec<KindField> {
    let Some((set, kind)) = choice.trim().split_once('/') else { return Vec::new() };
    if set.is_empty() || set.starts_with('.') || set.contains(['/', '\\']) {
        return Vec::new();
    }
    let Ok(info) = sets::read_set(set, &sets::sets_root(root).join(set)) else { return Vec::new() };
    info.kinds.into_iter().find(|(id, _)| id == kind.trim()).map(|(_, k)| k.fields.into_iter().map(|f| KindField { key: f.key, label: f.label, choices: f.choices }).collect()).unwrap_or_default()
}
