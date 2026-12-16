//! Which notes of a vault the publishing rules choose (SITE-002, SITE-056, SITE-058, XWIKI-001),
//! shared by the site export and the XWiki export (EXT-072, #1044): the rules are the vault's, so
//! the core works them out and neither add-on uses the other.

use super::files::file_allowed;
use super::rules::{self, Candidate};
use crate::board::file::{self, Board};
use crate::vault::{sort_key, Vault};
use std::path::PathBuf;

/// The name of the vault: its folder's name.
pub fn vault_name(vault: &Vault) -> String {
    vault.root.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Vault".to_string())
}

/// What the publishing rules make of the notes of a vault (SITE-002, SITE-058).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    /// the notes the rules choose, in path order
    pub chosen: Vec<PathBuf>,
    /// the private notes the rules would have chosen but that are held back until their type is
    /// ticked or they say `publish: true` (SITE-056), in path order
    pub held_back: Vec<PathBuf>,
    /// the notes that cannot be read (their text is empty, so no rule can look at it) and that the rules would choose or hold back by their place and name alone (#1488); they are
    /// not published, and what they say about themselves (`publish: false`) is not known
    pub unreadable: Vec<PathBuf>,
}

impl Choice {
    /// One line for the result of a run that says which notes were not published because they cannot be read, or None (#1488). One note is named with its reason, several are listed
    /// by name, the first few only.
    pub fn unreadable_words(&self, vault: &Vault) -> Option<String> {
        const NAMED: usize = 3;
        let names: Vec<String> = self.unreadable.iter().map(|r| crate::vault::rel_to_string(r)).collect();
        match self.unreadable.as_slice() {
            [] => None,
            [one] => {
                let why = crate::markdown::export_prep::unreadable(vault, one).unwrap_or_default();
                Some(format!("{}, so it is not published (the rules may have chosen it)", crate::markdown::export_prep::could_not_read(&names[0], &why)))
            }
            _ => {
                let more = names.len().saturating_sub(NAMED);
                let shown = names.iter().take(NAMED).map(|n| format!("“{n}”")).collect::<Vec<_>>().join(", ");
                Some(format!("{} notes could not be read, so they are not published (the rules may have chosen them): {shown}{}", names.len(), if more > 0 { format!(" and {more} more") } else { String::new() }))
            }
        }
    }
}

/// [`choice`] with other rules and the note property `key` that wins over them (the XWiki export, XWIKI-001).
pub fn choice_by(vault: &Vault, settings: &crate::vault_state::VaultSettings, publish: &crate::vault_state::PublishSettings, key: &str) -> Choice {
    let mut notes: Vec<&PathBuf> = vault.notes.keys().collect();
    notes.sort_by_cached_key(|p| sort_key(p));
    let mut out = Choice::default();
    for rel in notes {
        let n = &vault.notes[rel];
        // a note that cannot be read is no note (DATA-008); a file that may not be written is no page (SITE-003…SITE-005)
        if !file_allowed(rel) || !vault.file(rel).is_some_and(|f| f.kind == crate::vault::FileKind::Note) {
            continue;
        }
        if n.unreadable.is_some() {
            // its own `publish:` cannot be read: the rules by place, name and type alone say whether it could concern them (#1488)
            let c = Candidate { rel, text: "", tags: &[] };
            if rules::chosen_by(publish, settings, &c, key) || rules::held_back(publish, settings, &c) {
                out.unreadable.push(rel.clone());
            }
            continue;
        }
        // a board's tags are those of its page, not those of its lanes' queries (SITE-045)
        let tags = if file::is_board(&n.text) { board_tags(&n.text, &Board::parse(&n.text).intro()) } else { n.tags.clone() };
        let c = Candidate { rel, text: &n.text, tags: &tags };
        if rules::chosen_by(publish, settings, &c, key) {
            out.chosen.push(rel.clone());
        } else if rules::held_back(publish, settings, &c) {
            out.held_back.push(rel.clone());
        }
    }
    out
}

/// The tags of a board page: those of its front matter and of its own words (`intro`). A lane's
/// query line such as `query: #hushtag` makes the vault tag the note, but that tag is the lane's
/// filter, and it could belong to notes that are not published (SITE-010).
pub fn board_tags(text: &str, intro: &str) -> Vec<String> {
    let mut tags = crate::markdown::frontmatter_tags(text);
    tags.extend(crate::markdown::find_tags(intro).into_iter().map(|t| t.1));
    tags.sort();
    tags.dedup();
    tags
}
