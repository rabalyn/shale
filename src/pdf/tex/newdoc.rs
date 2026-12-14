//! A new document from a template (TEX-071 to TEX-074, #707): the starter note of a kind and the
//! state of the "New document…" wizard. A starter is made from the manifest of the kind (the front
//! matter with every field, the body the mapping expects), or it is the set's own hand-written
//! `starters/<kind>.md`, which comes with the other files next to it (`refs.bib`). The dialog
//! itself is `newdoc_ui.rs`; creating the files in the vault is `app/tex_newdoc.rs`.

use super::sets::{self, Field, KindManifest, Mapping, SetInfo, SetSettings};
use super::writer;
use crate::pdf::export_dialog::EngineNote;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The folder of a set that holds the hand-written starter notes (`starters/<kind>.md`) and the
/// files they name.
pub const STARTERS_DIR: &str = "starters";

/// What a new document starts from: its text, and the files it names that go next to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Starter {
    pub text: String,
    /// Name and bytes of the other files of `starters/` (`refs.bib`, a picture), sorted by name.
    pub files: Vec<(String, Vec<u8>)>,
    /// The set ships this note (`starters/<kind>.md`); false: it was made from the manifest.
    pub hand_written: bool,
}

/// The other files of a set's `starters/` folder (a `refs.bib`, a picture): name and bytes, sorted.
pub(super) fn starter_files(set_dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found: Vec<(String, Vec<u8>)> = std::fs::read_dir(set_dir.join(STARTERS_DIR))
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_none_or(|x| x != "md")).filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), crate::fsutil::read(&p).ok()?))).collect())
        .unwrap_or_default();
    found.sort();
    found
}

/// The hand-written starter note of a kind of a set, when the set has one.
pub fn hand_written(set_dir: &Path, kind_id: &str) -> Option<String> {
    crate::fsutil::read_to_string(set_dir.join(STARTERS_DIR).join(format!("{kind_id}.md"))).ok()
}

/// What a field holds in a starter (TEX-072): its choice (the one picked, else the default when it is
/// one of the choices, else the first), else what the set's settings give (the author, the
/// department), else its placeholder, the label in angle brackets (TEX-090).
fn value_of(field: &Field, settings: &SetSettings, picks: &BTreeMap<String, String>) -> String {
    if !field.choices.is_empty() {
        let pick = picks.get(&field.key).filter(|p| field.choices.contains(p));
        return pick.or_else(|| field.choices.iter().find(|c| **c == field.default)).unwrap_or(&field.choices[0]).clone();
    }
    writer::settings_default(settings, &field.key).unwrap_or_else(|| format!("<{}>", placeholder_name(field)))
}

/// The name inside a field's placeholder: its label (its key without one). A list-valued field
/// writes its separator in the label ("Reviewers (separated by \and)"), which the split of the
/// value into lines would cut in two, so that label goes without its parenthesis (TEX-090).
fn placeholder_name(field: &Field) -> &str {
    let label = if field.label.is_empty() { &field.key } else { &field.label };
    match label.split_once(" (") {
        Some((name, _)) if label.contains(writer::joiner(field)) => name,
        _ => label,
    }
}

/// A front matter value, quoted when plain YAML would read it as something else.
fn yaml_value(v: &str) -> String {
    let special = v.is_empty() || v.starts_with(|c: char| "[]{}*&!|>'\"%@`-?:#,".contains(c) || c.is_whitespace()) || v.contains(": ") || v.contains(" #") || v.ends_with(':') || v.ends_with(char::is_whitespace);
    if special {
        format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        v.to_string()
    }
}

/// The body that the mapping of a kind expects (TEX-073): chapters for a book, frames for slides,
/// sections for an article and a poster, plain text for a letter.
fn skeleton(mapping: Mapping) -> &'static str {
    match mapping {
        Mapping::Article => "## Introduction\n\nWhat this document is about.\n\n## Main part\n\nThe argument, with figures and tables.\n\n## Conclusion\n\nWhat follows from it.\n",
        Mapping::Book => "# Introduction\n\nMotivation and question.\n\n# Background\n\nTerms and related work.\n\n# Main part\n\nDesign, implementation and results.\n\n# Conclusion\n\nSummary and outlook.\n",
        Mapping::Beamer => "## Outline\n\n- First point\n- Second point\n\n## Motivation\n\nWhy this matters.\n\n## Results\n\nThe main finding in one sentence.\n\n## Summary\n\nConclusion and questions.\n",
        Mapping::Letter => "Write the letter here.\n",
        Mapping::Poster => "## Aim\n\nWhat the work wants to show.\n\n## Method\n\nHow it was done.\n\n## Results\n\nWhat came out.\n\n## Conclusion\n\nWhat it means.\n",
    }
}

/// The note made from the manifest of kind `kind_id` of the set `set_id` (TEX-072, TEX-073): front
/// matter with `latex-template: <set>/<kind>` and every field of the kind, then the body skeleton.
/// `picks` are the choices the person made for fields with `choices` (TEX-065).
pub fn generate(set_id: &str, kind_id: &str, kind: &KindManifest, settings: &SetSettings, picks: &BTreeMap<String, String>) -> String {
    let mut text = format!("---\nlatex-template: {set_id}/{kind_id}\n");
    for f in &kind.fields {
        text.push_str(&format!("{}: {}\n", f.key, yaml_value(&value_of(f, settings, picks))));
    }
    text.push_str("---\n");
    text.push_str(skeleton(kind.mapping));
    text
}

/// What a new document of a kind of a set starts from (TEX-074): the set's own `starters/<kind>.md`
/// with the files next to it, else the note made from the manifest.
pub fn starter(set: &SetInfo, kind_id: &str, kind: &KindManifest, picks: &BTreeMap<String, String>) -> Starter {
    match hand_written(&set.dir, kind_id) {
        Some(text) => Starter { text, files: starter_files(&set.dir), hand_written: true },
        None => Starter { text: generate(&set.id, kind_id, kind, &set.settings, picks), files: vec![], hand_written: false },
    }
}

/// The state of the "New document…" wizard: the sets with kinds, the kind chosen, the choices the
/// person made, and where the note goes.
pub struct Wizard {
    /// The folder of the vault the note is made in (as a new note is made, VAULT).
    pub folder: PathBuf,
    /// The sets of the vault that have document kinds, by name.
    pub sets: Vec<SetInfo>,
    /// The chosen set (an index into `sets`) and kind (its id).
    pub set: usize,
    pub kind: String,
    /// The choices for the fields of the chosen kind that list their values, by key.
    pub picks: BTreeMap<String, String>,
    /// The LaTeX add-on is not installed or is switched off (EXT-275): the note with the button that opens its page, kept up to date by the window. A set that is in the vault
    /// still makes a document; its PDF is made by the add-on.
    pub addon: Option<EngineNote>,
}

impl Wizard {
    /// The wizard for a new document in `folder` of the vault at `vault`: the sets are read now; the
    /// first kind of the first set is chosen.
    pub fn new(vault: &Path, folder: PathBuf) -> Wizard {
        let sets: Vec<SetInfo> = sets::scan(vault).into_iter().filter_map(|e| e.info.ok()).filter(|s| !s.kinds.is_empty()).collect();
        let mut w = Wizard { folder, sets, set: 0, kind: String::new(), picks: BTreeMap::new(), addon: None };
        if let Some(first) = w.sets.first().and_then(|s| s.kinds.first()).map(|(id, _)| id.clone()) {
            w.choose(0, &first);
        }
        w
    }

    /// Choose the kind `kind` of the set `set`; the choices start from the first of each list.
    pub fn choose(&mut self, set: usize, kind: &str) {
        let Some(found) = self.sets.get(set).and_then(|s| s.kinds.iter().find(|(id, _)| id == kind)) else { return };
        self.set = set;
        self.kind = kind.to_string();
        self.picks = found.1.fields.iter().filter(|f| !f.choices.is_empty()).map(|f| (f.key.clone(), value_of(f, &SetSettings::default(), &BTreeMap::new()))).collect();
    }

    pub fn current_set(&self) -> Option<&SetInfo> {
        self.sets.get(self.set)
    }

    pub fn current_kind(&self) -> Option<&KindManifest> {
        self.current_set()?.kinds.iter().find(|(id, _)| *id == self.kind).map(|(_, k)| k)
    }

    /// Whether the set ships its own starter note for the chosen kind.
    pub fn has_hand_written(&self) -> bool {
        self.current_set().is_some_and(|s| hand_written(&s.dir, &self.kind).is_some())
    }

    /// The starter of the chosen kind.
    pub fn starter(&self) -> Option<Starter> {
        Some(starter(self.current_set()?, &self.kind, self.current_kind()?, &self.picks))
    }
}
