//! The notes a note links to or embeds, sorted for the window before a push (XWIKI-180, #1414): **found by the core, from the vault's resolved links** (the list the
//! plan's file entries and the tree's links come from), so the window and the pushed page agree. Each linked note is `Published` (the rules choose it), `Unmarked`
//! (it can be marked) or `Cannot` (with the reason in words). Nothing here reads the add-on or the wiki, and nothing is written; [`marked`] is the one function that
//! makes the text of a marked note, for the overlay of the plan ([`super::choose::Docs::overlay`]) and for the write of the mark (XWIKI-182).

use super::homes;
use super::settings::SinkSettings;
use crate::publish_rules::{choice, files, rules};
use crate::vault::{rel_to_string, Vault};
use crate::vault_state::{PublishSettings, VaultSettings};
use shale_source_protocol::{NoteForm, SinkChoose, SinkDecl};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Where a linked note stands for the sink.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// The rules choose it: its page is in the plan, so a link to it is a link.
    Published,
    /// No rule chooses it and nothing forbids it: ticking marks it.
    Unmarked,
    /// It cannot be marked, with the reason in words.
    Cannot(String),
}

/// A note a note links to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linked {
    pub key: String,
    pub title: String,
    pub standing: Standing,
    /// An e-mail, an event, a saved post, a ticket, a person, a note of an add-on (SITE-056).
    pub private: bool,
}

/// What the finder needs of the vault's rules and the sink's settings, owned so the window can keep it.
#[derive(Clone)]
pub struct Finder {
    rules: PublishSettings,
    vault_settings: VaultSettings,
    property: String,
    homes: Option<Vec<PathBuf>>,
    chosen: HashSet<PathBuf>,
    /// the sink takes the notes as trees (`note_form = "blocks"`): the gate of the tree form reads them (EXT-159)
    blocks: bool,
}

/// `text` with the sink's note property set `true`: **the one function** that makes a marked note's text, whether it is only the overlay of a plan or
/// what is written (XWIKI-182).
pub fn marked(text: &str, property: &str) -> String {
    crate::note_props::set_property(text, property, "true")
}

/// The keys of the front matter of `text` that are `property` in any case, **as they are written** (`front_matter_values` gives the keys in lower case), the lines of a list
/// or a block skipped as that reader skips them.
fn written_keys(text: &str, property: &str) -> Vec<String> {
    let head = crate::markdown::front_matter_head(text);
    head.lines()
        .skip(1)
        .filter_map(|l| l.split_once(':').map(|(k, _)| k))
        .filter(|k| !k.is_empty() && !k.starts_with(char::is_whitespace) && !k.starts_with(['#', '-']))
        .map(str::trim)
        .filter(|k| k.eq_ignore_ascii_case(property))
        .map(str::to_string)
        .collect()
}

/// The text of the marked note, **checked before anything is written** (XWIKI-182): the property is `true` in it, the rest of the note is byte for byte what it was (a note
/// without a front matter gets one that holds only the mark), and the note is of a shape the mark can be made in without guessing. A note that starts with a byte-order mark, has a front matter that is not closed, has the property twice or in
/// another case or with a value that is not true or false (a list, say), or whose line ends the mark would change, is **not marked**, with the reason in words.
pub fn mark_check(text: &str, property: &str) -> Result<String, String> {
    if text.starts_with('\u{feff}') {
        return Err("the note starts with a byte-order mark".into());
    }
    if text.starts_with("---") && crate::markdown::front_matter_lines(text) == 0 {
        return Err("its front matter is not closed".into());
    }
    let own = written_keys(text, property);
    if own.len() > 1 {
        return Err(format!("it has {property} twice in its front matter"));
    }
    if let Some(k) = own.first() {
        if k != property || rules::bool_property(text, property).is_none() {
            return Err(format!("its {k} is not written as {property}: true or false"));
        }
    }
    let made = marked(text, property);
    if rules::bool_property(&made, property) != Some(true) {
        return Err("the mark would not read as true".into());
    }
    // (a note without a front matter gets one that holds only the mark: without the mark it is the empty front matter in front of the note)
    let (rest_made, rest) = (crate::note_props::remove_property(&made, property), crate::note_props::remove_property(text, property));
    let only_new_front = crate::markdown::front_matter_lines(text) == 0 && ["---\n---\n", "---\r\n---\r\n"].iter().any(|empty| rest_made.strip_prefix(empty) == Some(text));
    if rest_made != rest && !only_new_front {
        return Err("marking would change more of the note than the mark".into());
    }
    let crlf = text.contains("\r\n");
    if crlf != made.contains("\r\n") || (crlf && made.matches('\n').count() != made.matches("\r\n").count()) {
        return Err("marking would change the line ends of the note".into());
    }
    Ok(made)
}

impl Finder {
    /// The finder of sink `decl` with its `sink` settings for `vault`; none when the sink does not choose with the publishing rules (it takes every note, so no
    /// link is plain text because of a rule) or has no note property to mark with.
    pub fn new(vault: &Vault, vault_settings: &VaultSettings, sink: &SinkSettings, decl: &SinkDecl) -> Option<Finder> {
        let property = decl.note_property.clone().filter(|_| decl.choose == SinkChoose::PublishRules)?;
        let homes = decl.home_keys.as_deref().map(|keys| homes::homes_of(keys, &sink.values));
        let mut chosen: HashSet<PathBuf> = choice::choice_by(vault, vault_settings, &sink.rules, &property).chosen.into_iter().collect();
        if let Some(h) = &homes {
            chosen.retain(|r| homes::holds(h, r));
        }
        Some(Finder { rules: sink.rules.clone(), vault_settings: vault_settings.clone(), property, homes, chosen, blocks: decl.note_form == NoteForm::Blocks })
    }

    /// The property that marks a note.
    pub fn property(&self) -> &str {
        &self.property
    }

    /// The warnings of the command line (XWIKI-185): every link of the notes `roots` whose target is not published, so the link is plain text in the page, one
    /// line each, in the order of the notes. Asked of nothing but the vault: no add-on, no review.
    pub fn plain_text_warnings(&self, vault: &Vault, roots: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        for from in roots {
            for l in self.links_of(vault, from).into_iter().filter(|l| l.standing != Standing::Published && !roots.contains(&l.key)) {
                let why = match &l.standing {
                    Standing::Cannot(why) => format!("cannot be published, {why}"),
                    _ => "is not marked for publishing".to_string(),
                };
                out.push(format!("the link to {} in {from} is published as plain text, without a link: the note {why}", l.key));
            }
        }
        out
    }

    /// The notes the rules choose, by key in path order: the notes of a full push (XWIKI-179).
    pub fn chosen_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.chosen.iter().map(|r| rel_to_string(r)).collect();
        keys.sort();
        keys
    }

    fn standing(&self, vault: &Vault, rel: &Path) -> (Standing, bool) {
        let note = &vault.notes[rel];
        let candidate = rules::Candidate { rel, text: &note.text, tags: &note.tags };
        let private = rules::is_private(&self.vault_settings, &candidate);
        if self.chosen.contains(rel) {
            return (Standing::Published, private);
        }
        let property = &self.property;
        let why = if note.unreadable.is_some() || !files::file_allowed(rel) {
            Some("it is not a note that may leave the vault".to_string())
        } else if rules::bool_property(&note.text, property) == Some(false) {
            Some(format!("it says {property}: false"))
        } else if let Some(rule) = rules::excluded_by(&self.rules, &candidate) {
            Some(rule.to_string())
        } else if self.homes.as_ref().is_some_and(|h| !homes::holds(h, rel)) {
            Some("it lies outside every home folder".to_string())
        } else {
            None
        };
        (why.map_or(Standing::Unmarked, Standing::Cannot), private)
    }

    /// The notes the note `key` links to or embeds, directly, each once, in the order of the note, never itself (XWIKI-180). A key that is no note has none. **Read as the plan
    /// reads them** ([`super::choose::targets_gated`]): a link inside a private comment or a version of the person's is none, and a note the gate refuses has no links, so the
    /// window offers and the command line warns of what a push would really link (EXT-159).
    pub fn links_of(&self, vault: &Vault, key: &str) -> Vec<Linked> {
        let rel = PathBuf::from(key);
        let Some(note) = vault.notes.get(&rel) else { return Vec::new() };
        let Ok(targets) = super::choose::targets_gated(vault, &rel, &note.text, self.blocks) else { return Vec::new() };
        let mut seen: HashSet<&PathBuf> = HashSet::new();
        let mut out = Vec::new();
        for target in &targets {
            if *target == rel || !vault.notes.contains_key(target) || !seen.insert(target) {
                continue;
            }
            let (standing, private) = self.standing(vault, target);
            let title = target.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            out.push(Linked { key: rel_to_string(target), title, standing, private });
        }
        out
    }
}
