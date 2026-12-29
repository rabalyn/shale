//! The folder rules (TPL-040 to TPL-044): which template a note made in a folder starts from. A pure lookup over the
//! vault's `templates.folder_rules` and the list of the templates; what is done with the answer (the questions, the
//! note) is `app/templates.rs`.

use super::model::Kind;
use super::source::List;
use crate::vault_state::FolderRule;
use std::path::Path;

/// `folder` as a rule names it: vault-relative with `/`, no slash at the ends (a rule typed as `\Work\` or `/Work/` is `Work`).
pub fn normalize(folder: &str) -> String {
    folder.trim().replace('\\', "/").split('/').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("/")
}

/// Is the rule folder `rule` (normalized) the folder `of` or one of its ancestors? The empty rule folder, the top of the vault, is
/// an ancestor of every folder.
fn covers(rule: &str, of: &str) -> bool {
    rule.is_empty() || of == rule || of.strip_prefix(rule).is_some_and(|rest| rest.starts_with('/'))
}

/// The rule of the nearest folder (TPL-041): the folder itself or its deepest ancestor with a rule; the first one of the list when a
/// folder has two. A rule without a template is not finished and is skipped.
pub fn rule_for<'a>(rules: &'a [FolderRule], folder: &Path) -> Option<&'a FolderRule> {
    let of = normalize(&crate::vault::rel_to_string(folder));
    let mut best: Option<(usize, &FolderRule)> = None;
    for r in rules.iter().filter(|r| !r.template.trim().is_empty()) {
        let at = normalize(&r.folder);
        // a longer folder is deeper; the same folder again does not replace the first rule
        if covers(&at, &of) && best.is_none_or(|(len, _)| at.len() > len) {
            best = Some((at.len(), r));
        }
    }
    best.map(|(_, r)| r)
}

/// Is `id` a template that a new note can be made from (TPL-044)? A template that is gone, renamed, unusable or of an add-on that is
/// disabled is not in the list.
pub fn offered(list: &List, id: &str) -> bool {
    list.entries.iter().any(|e| e.id == id && e.kinds.contains(&Kind::NewNote))
}

/// The id of the template a note made in `folder` starts from (TPL-041, TPL-044): the nearest rule's, when it names a template that is
/// offered. A nearest rule that names a missing template does nothing, and no rule further up takes its place: the person put the
/// nearest one there on purpose, so the note is made as if the folder had no rule.
pub fn template_for<'a>(rules: &'a [FolderRule], folder: &Path, list: &List) -> Option<&'a str> {
    let rule = rule_for(rules, folder)?;
    offered(list, rule.template.trim()).then_some(rule.template.trim())
}

/// The templates a rule can name, as (id, menu text): the ones for new notes, in the order of the menus (TPL-046).
pub fn choices(list: &List) -> Vec<(&str, &str)> {
    list.entries.iter().filter(|e| e.kinds.contains(&Kind::NewNote)).map(|e| (e.id.as_str(), e.name.as_str())).collect()
}

/// The rules that name a template that is not offered (TPL-044, TPL-046); a rule that names none yet is not one of them.
pub fn missing<'a>(rules: &'a [FolderRule], list: &List) -> Vec<&'a FolderRule> {
    rules.iter().filter(|r| !r.template.trim().is_empty() && !offered(list, r.template.trim())).collect()
}
