//! Which notes are published (SITE-002, SITE-053…SITE-057): the publishing rules of the vault's
//! `.shale/settings.json` applied to a note. Reading only (SITE-059): nothing here writes a file.

use crate::markdown;
use crate::vault::name_key;
use crate::vault_state::{PublishSettings, VaultSettings};
use std::path::Path;

/// The note types that hold private data and that "all notes" leaves out (SITE-056).
pub const PRIVATE_TYPES: [&str; 9] = ["email", "event", "post", "social-post", "person", "chat-messages", "chat-thread", "chat-archive", "zammad-ticket"];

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
    let (_, values) = markdown::front_matter_values(text).into_iter().find(|(k, _)| k == key)?;
    match values.first()?.trim().to_lowercase().as_str() {
        "true" | "yes" => Some(true),
        "false" | "no" => Some(false),
        _ => None,
    }
}

/// The `type:` of a note in lower case.
pub fn note_type(text: &str) -> Option<String> {
    let (_, values) = markdown::front_matter_values(text).into_iter().find(|(k, _)| k == "type")?;
    values.first().map(|v| v.trim().to_lowercase()).filter(|v| !v.is_empty())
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

/// The folders whose every note is private, with the kind each one counts as (SITE-056): the folder
/// of every address book (`books`, `VaultSettings::book_folders`, PPL-001) and the folder of the Zammad
/// tickets (ZAM-080). This is the one place that names them.
pub fn private_folders(books: &[String]) -> Vec<(String, &'static str)> {
    books.iter().map(|b| (b.clone(), "person")).chain(std::iter::once((crate::gitsync::ignore::ZAMMAD_TICKETS.to_string(), "zammad-ticket"))).collect()
}

/// The private kind of a note, if it has one (SITE-056): its `type:` when that is a private type, or
/// the kind of the private folder it is in.
fn private_kind(books: &[String], c: &Candidate) -> Option<String> {
    note_type(c.text).filter(|t| PRIVATE_TYPES.contains(&t.as_str())).or_else(|| private_folders(books).into_iter().find(|(dir, _)| !dir.trim_matches('/').is_empty() && in_folder(c.rel, dir)).map(|(_, kind)| kind.to_string()))
}

/// Whether a note is of a private kind that is not ticked in the settings (SITE-056).
fn private_and_not_ticked(s: &PublishSettings, books: &[String], c: &Candidate) -> bool {
    private_kind(books, c).is_some_and(|t| !s.private_types.iter().any(|x| kind_of(&x.trim().to_lowercase()) == kind_of(&t)))
}

/// Whether the include and exclude rules alone choose the note, as if no note were private.
fn rules_choose(s: &PublishSettings, c: &Candidate) -> bool {
    if s.exclude_folders.iter().any(|f| in_folder(c.rel, f)) || has_tag(c.tags, &s.exclude_tags) {
        return false;
    }
    s.all_notes || s.include_folders.iter().any(|f| in_folder(c.rel, f)) || has_tag(c.tags, &s.include_tags)
}

/// Whether the rules choose the note (SITE-002). The switch of the vault is the caller's (SITE-051).
/// The note's own `publish:` wins over every rule (SITE-057); an exclude rule wins over every
/// include rule (SITE-055); a private note whose kind is not ticked is chosen by no rule, neither
/// "all notes" nor a folder nor a tag (SITE-056).
pub fn chosen(s: &PublishSettings, books: &[String], c: &Candidate) -> bool {
    chosen_by(s, books, c, "publish")
}

/// [`chosen`] for the note property `key` that wins over the rules (`publish` for the site, `xwiki` for the XWiki, XWIKI-001).
pub fn chosen_by(s: &PublishSettings, books: &[String], c: &Candidate, key: &str) -> bool {
    if s.exclude_notes.iter().any(|n| name_key(n) == name_key(&crate::vault::rel_to_string(c.rel))) {
        return false;
    }
    if let Some(own) = bool_property(c.text, key) {
        return own;
    }
    rules_choose(s, c) && !private_and_not_ticked(s, books, c)
}

/// Whether the rules would choose the note but its private kind is not ticked, so it is held back
/// (SITE-058): the notes the Publishing page counts as held back.
pub fn held_back(s: &PublishSettings, books: &[String], c: &Candidate) -> bool {
    s.exclude_notes.iter().all(|n| name_key(n) != name_key(&crate::vault::rel_to_string(c.rel))) && publish_property(c.text).is_none() && rules_choose(s, c) && private_and_not_ticked(s, books, c)
}
