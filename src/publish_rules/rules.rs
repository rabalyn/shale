//! Which notes are published (SITE-002, SITE-053…SITE-057): the publishing rules of the vault's
//! `.shale/settings.json` applied to a note. Reading only (SITE-059): nothing here writes a file.

use crate::i18n::tr;
use crate::markdown;
use crate::property_doc::{Holds, Property};
use crate::vault::{name_key, Vault};
use crate::vault_state::{PublishSettings, VaultSettings};
use std::path::Path;

/// The private kind a type belongs to: a saved post is written as `social-post` (SOC-011) and is
/// the same kind as `post`, so one tick (and one name in `private_types`) covers both; the notes of
/// saved chats (`chat-messages`, `chat-thread`, `chat-archive`, CHAT-404) are the kind `chat`.
pub fn kind_of(t: &str) -> &str {
    if t == "social-post" {
        "post"
    } else if t.starts_with("chat-") {
        // saved and archived chats (CHAT-416): one tick covers all three types
        "chat"
    } else {
        t
    }
}

/// The publishing settings of the vault at `root`, read without touching anything: a missing file
/// is all default (publishing off). A file that cannot be read is an error, so a broken settings
/// file never publishes by surprise and is never set aside by an export (SITE-016).
pub fn read_settings(root: &Path) -> Result<VaultSettings, String> {
    let path = crate::vault_state::VaultData::settings_path(root);
    match crate::fsutil::read(&path) {
        Ok(bytes) => crate::vault_state::parse::<VaultSettings>(&bytes).map(|(s, _)| s).map_err(|e| format!("{} cannot be read: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(VaultSettings::default()),
        Err(e) => Err(format!("{} cannot be read: {e}", path.display())),
    }
}

/// What the rules need to know of a note.
pub struct Candidate<'a> {
    pub rel: &'a Path,
    pub text: &'a str,
    /// every tag of the note, inline and front matter (TAG-001)
    pub tags: &'a [String],
}

/// The `publish:` property of a note: `Some(true)` or `Some(false)` when it says so (SITE-057).
pub fn publish_property(text: &str) -> Option<bool> {
    bool_property(text, "publish")
}

/// A property of a note that says `true`/`yes` or `false`/`no`: `publish` for the site (SITE-057), `xwiki` for the XWiki (XWIKI-001).
pub fn bool_property(text: &str, key: &str) -> Option<bool> {
    // a byte order mark in front of the text hides the front matter from the first-line check (#1479)
    let (_, values) = markdown::front_matter_values(crate::vault::without_mark(text)).into_iter().find(|(k, _)| k == key)?;
    match values.first()?.trim().to_lowercase().as_str() {
        "true" | "yes" => Some(true),
        "false" | "no" => Some(false),
        _ => None,
    }
}

/// Whether the folder rule `folder` holds `rel` (the folder itself and everything below it).
fn in_folder(rel: &Path, folder: &str) -> bool {
    let parts = |s: &str| s.split('/').filter(|p| !p.is_empty() && *p != ".").map(name_key).collect::<Vec<_>>();
    let want = parts(folder);
    let have = parts(&crate::vault::rel_to_string(rel.parent().unwrap_or(Path::new(""))));
    !want.is_empty() && have.starts_with(&want)
}

/// Whether a note tag matches the tag rule `rule` (`#a` or `a`): the same tag, or one below it, so
/// `a/b` matches a rule for `a` (SITE-054).
fn tag_matches(tag: &str, rule: &str) -> bool {
    let (tag, rule) = (name_key(tag.trim_start_matches('#')), name_key(rule.trim().trim_start_matches('#')));
    !rule.is_empty() && (tag == rule || tag.strip_prefix(&rule).is_some_and(|rest| rest.starts_with('/')))
}

fn has_tag(tags: &[String], rules: &[String]) -> bool {
    tags.iter().any(|t| rules.iter().any(|r| tag_matches(t, r)))
}

/// The kind of a note below the addons folder that has no private type of its own (a clip, say): no private type ticks it,
/// only `publish: true` chooses it (ADDON-019).
pub const ADDON_KIND: &str = "addon";

/// The folders whose every note is private, with the kind each one counts as (SITE-056): the addons folder (everything a
/// source writes, ADDON-019), the folder of every address book (`VaultSettings::book_folders`, PPL-001) and, for a vault not
/// moved yet, the old folder of the Zammad tickets (ZAM-080). This is the one place that names them.
pub fn private_folders(settings: &VaultSettings) -> Vec<(String, &'static str)> {
    let addons = crate::addons::path::check_addons_name(&settings.addons_folder).ok().map(|p| (crate::vault::rel_to_string(p.as_path()), ADDON_KIND));
    // the old folder goes with the move (ADR-0058 §6)
    let old = (crate::git::ignore::ZAMMAD_TICKETS.to_string(), "zammad-ticket");
    addons.into_iter().chain(settings.book_folders().into_iter().map(|b| (b, "person"))).chain(std::iter::once(old)).collect()
}

/// The private kind of a note, if it has one (SITE-056): its `type:` when that is a private type (so a note dragged out of
/// the addons folder stays private, ADDON-025), or the kind of the private folder it is in.
fn private_kind(settings: &VaultSettings, c: &Candidate) -> Option<String> {
    crate::note_types::type_value(c.text)
        .filter(|t| crate::note_types::known::is_private(t))
        .or_else(|| private_folders(settings).into_iter().find(|(dir, _)| !dir.trim_matches('/').is_empty() && in_folder(c.rel, dir)).map(|(_, kind)| kind.to_string()))
}

/// The files that a private note links to which is not published itself (ADDON-036): such a file counts as private,
/// wherever it lies (`z_media/`, `addons/shared/`, another source's folder), because the link index decides, not the folder.
/// A private note that the rules or its own `publish: true` choose (`published`) is published with its files. A note that cannot be read counts as a
/// private note that is not published, whatever its folder, and what it may link is looked for in its bytes (`vault::unread_links`, #1542). An error means
/// that the files of such a note are not known: nothing may be published then.
pub fn private_linked_files(vault: &Vault, settings: &VaultSettings, published: &std::collections::HashSet<&Path>) -> Result<std::collections::BTreeSet<std::path::PathBuf>, String> {
    let mut files = vault.linked_by(&|rel, text| !published.contains(rel) && private_kind(settings, &Candidate { rel, text, tags: &[] }).is_some());
    crate::vault::unread_links::add_may_link(vault, &mut files).map_err(|u| format!("“{}” cannot be read: its private files are not known, so nothing is published ({})", crate::vault::rel_to_string(&u.note), u.error))?;
    Ok(files)
}

/// Whether a note is of a private kind that is not ticked in the settings (SITE-056).
pub fn private_and_not_ticked(s: &PublishSettings, vault: &VaultSettings, c: &Candidate) -> bool {
    private_kind(vault, c).is_some_and(|t| !s.private_types.iter().any(|x| kind_of(&x.trim().to_lowercase()) == kind_of(&t)))
}

/// Whether the include and exclude rules alone choose the note, as if no note were private.
fn rules_choose(s: &PublishSettings, c: &Candidate) -> bool {
    if s.exclude_folders.iter().any(|f| in_folder(c.rel, f)) || has_tag(c.tags, &s.exclude_tags) {
        return false;
    }
    s.all_notes || s.include_folders.iter().any(|f| in_folder(c.rel, f)) || has_tag(c.tags, &s.include_tags)
}

/// Why an exclusion rule alone keeps the note out (XWIKI-180): a note named in the exclusions, a folder or a tag. None when no exclusion rule names it.
pub fn excluded_by(s: &PublishSettings, c: &Candidate) -> Option<&'static str> {
    if s.exclude_notes.iter().any(|n| name_key(n) == name_key(&crate::vault::rel_to_string(c.rel))) {
        Some("it is on the list of excluded notes")
    } else if s.exclude_folders.iter().any(|f| in_folder(c.rel, f)) {
        Some("it lies in an excluded folder")
    } else if has_tag(c.tags, &s.exclude_tags) {
        Some("it has an excluded tag")
    } else {
        None
    }
}

/// Whether the note is of a private kind (an e-mail, an event, a saved post, a ticket, a person, a note below the addons folder: SITE-056), ticked or not.
pub fn is_private(vault: &VaultSettings, c: &Candidate) -> bool {
    private_kind(vault, c).is_some()
}

/// Whether the rules choose the note (SITE-002). The switch of the vault is the caller's (SITE-051).
/// The note's own `publish:` wins over every rule (SITE-057); an exclude rule wins over every
/// include rule (SITE-055); a private note whose kind is not ticked is chosen by no rule, neither
/// "all notes" nor a folder nor a tag (SITE-056).
/// `key` is the note property that wins: `publish` for the site (SITE-057), `xwiki` for the XWiki (XWIKI-001).
pub fn chosen_by(s: &PublishSettings, vault: &VaultSettings, c: &Candidate, key: &str) -> bool {
    if s.exclude_notes.iter().any(|n| name_key(n) == name_key(&crate::vault::rel_to_string(c.rel))) {
        return false;
    }
    if let Some(own) = bool_property(c.text, key) {
        return own;
    }
    rules_choose(s, c) && !private_and_not_ticked(s, vault, c)
}

/// Whether the rules would choose the note but its private kind is not ticked, so it is held back
/// (SITE-058): the notes the Publishing page counts as held back.
pub fn held_back(s: &PublishSettings, vault: &VaultSettings, c: &Candidate) -> bool {
    s.exclude_notes.iter().all(|n| name_key(n) != name_key(&crate::vault::rel_to_string(c.rel))) && publish_property(c.text).is_none() && rules_choose(s, c) && private_and_not_ticked(s, vault, c)
}

/// The properties of a note read here (EDIT-485).
pub const PROPERTIES: &[Property] = &[Property::new("publish", || tr("property-publish")).holds(Holds::Flag), Property::new("graph", || tr("property-graph")).holds(Holds::Flag)];
