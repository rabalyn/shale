//! The lookup of the folder rules (TPL-040 to TPL-044), without a window.

use super::model::Kind;
use super::rules::*;
use super::source::{Entry, List, State, VAULT_GROUP};
use crate::vault_state::FolderRule;
use std::path::Path;

fn rule(folder: &str, template: &str) -> FolderRule {
    FolderRule { folder: folder.into(), template: template.into() }
}

fn entry(id: &str, kinds: &[Kind]) -> Entry {
    Entry { id: id.into(), name: id.into(), group: VAULT_GROUP.into(), folders: vec![], kinds: kinds.to_vec(), state: State::Own }
}

fn list(ids: &[&str]) -> List {
    List { entries: ids.iter().map(|id| entry(id, &[Kind::NewNote])).collect(), problems: vec![], hints: vec![] }
}

// spec: TPL-041
#[test]
fn tpl_041_the_deepest_matching_folder_wins_and_a_rule_covers_the_sub_folders() {
    let rules = [rule("Work", "Work"), rule("Work/Projects", "Project"), rule("Home", "Home")];
    let l = list(&["Work", "Project", "Home"]);
    let at = |f: &str| template_for(&rules, Path::new(f), &l);
    assert_eq!(at("Work"), Some("Work"), "the folder itself");
    assert_eq!(at("Work/Notes"), Some("Work"), "a sub-folder takes the rule of its parent");
    assert_eq!(at("Work/Projects"), Some("Project"), "the deeper rule wins");
    assert_eq!(at("Work/Projects/2026/Q4"), Some("Project"), "and covers what is below it");
    assert_eq!(at("Home"), Some("Home"));
    assert_eq!(at("Workshop"), None, "a folder that only starts with the same letters is not below it");
    assert_eq!(at("Elsewhere"), None, "no rule above it: nothing");
    assert_eq!(at(""), None, "the top of the vault has no rule here");
}

// spec: TPL-041, TPL-040
#[test]
fn tpl_041_a_rule_for_the_top_of_the_vault_covers_every_folder_and_a_typed_folder_is_read_forgivingly() {
    let rules = [rule("", "Everything"), rule("\\Work\\", "Work"), rule("Work", "Second")];
    let l = list(&["Everything", "Work", "Second"]);
    assert_eq!(template_for(&rules, Path::new(""), &l), Some("Everything"));
    assert_eq!(template_for(&rules, Path::new("Any/Where"), &l), Some("Everything"));
    assert_eq!(template_for(&rules, Path::new("Work/x"), &l), Some("Work"), "a slash at the ends does not matter, and the first rule of a folder is the one");
    assert_eq!(normalize(" /A\\B/ "), "A/B");
}

// spec: TPL-044
#[test]
fn tpl_044_a_rule_naming_a_missing_template_does_nothing_and_no_other_rule_takes_its_place() {
    let rules = [rule("Work", "Work"), rule("Work/Old", "Gone")];
    let l = list(&["Work"]);
    assert_eq!(template_for(&rules, Path::new("Work/Old"), &l), None, "the template is not there: the note is made as if the folder had no rule");
    assert_eq!(template_for(&rules, Path::new("Work/Old/Sub"), &l), None);
    assert_eq!(template_for(&rules, Path::new("Work"), &l), Some("Work"), "the other folders are not touched");
    // a template that is only for inserting is no template for a note
    let insert_only = List { entries: vec![entry("Snip", &[Kind::Insert])], problems: vec![], hints: vec![] };
    assert_eq!(template_for(&[rule("A", "Snip")], Path::new("A"), &insert_only), None);
    // a rule that has no template yet (just added in the settings) is skipped
    assert_eq!(template_for(&[rule("A", ""), rule("", "Work")], Path::new("A"), &list(&["Work"])), Some("Work"));
}
