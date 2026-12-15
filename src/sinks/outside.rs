//! The notes that left the home folders (EXT-156, #1202): with `home_keys` the plan holds the notes of the homes only, so a helper never sees a
//! note that was moved out of them and its page would look gone. The plan tells it which notes carry the sink's note property (any value) but lie
//! outside every home: the key and the hash the plan would give the note (of its file, or of its tree for `note_form = "blocks"`), never the
//! content. They are no entries of the plan, so `sink/open` refuses them.

use super::choose::{renders_of, DocInputs, MakeDoc, Render};
use super::homes;
use super::plan::HashCache;
use crate::markdown::front_matter_values;
use crate::publish_rules::rules::{private_and_not_ticked, Candidate};
use crate::vault::{rel_to_string, Vault};
use crate::vault_state::{PublishSettings, VaultSettings};
use shale_source_protocol::{SinkDecl, SinkOutside, MAX_OUTSIDE};
use std::collections::HashSet;
use std::path::PathBuf;

/// What the hash of a note outside the homes is made with: the same inputs as the notes of the plan.
pub struct Ctx<'a> {
    pub vault: &'a Vault,
    pub decl: &'a SinkDecl,
    pub render: Render<'a>,
    pub render_version: &'a str,
    pub make_doc: Option<MakeDoc<'a>>,
    /// The rules of the sink and the vault's settings: a note of a private kind the rules do not allow is not named (SITE-056, EXT-133).
    pub rules: &'a PublishSettings,
    pub vault_settings: &'a VaultSettings,
    pub notes: &'a HashSet<String>,
    pub files: &'a HashSet<String>,
}

/// The notes of the vault outside every one of `homes` that have the front matter property `property`, the first [`MAX_OUTSIDE`] by key, and
/// whether there were more. The hash of each is the one the plan gives an entry: the file's (through `cache`) or the tree's (one build, kept by the
/// window's cache of trees); a note that cannot be hashed is left out with a line in `warnings`.
pub fn of(ctx: &Ctx, homes: &[PathBuf], property: &str, cache: &mut HashCache, warnings: &mut Vec<String>) -> (Vec<SinkOutside>, bool) {
    let mut found: Vec<(String, &PathBuf)> = ctx
        .vault
        .notes
        .iter()
        .filter(|(rel, note)| {
            note.unreadable.is_none()
                && !private_and_not_ticked(ctx.rules, ctx.vault_settings, &Candidate { rel, text: &note.text, tags: &[] })
                && !homes::holds(homes, rel)
                && front_matter_values(&note.text).iter().any(|(k, _)| k == property)
        })
        .map(|(rel, _)| (rel_to_string(rel), rel))
        .collect();
    found.sort();
    let truncated = found.len() > MAX_OUTSIDE;
    found.truncate(MAX_OUTSIDE);
    let mut out = Vec::new();
    for (key, rel) in found {
        let Some(note) = ctx.vault.notes.get(rel) else { continue };
        match ctx.make_doc {
            Some(make) => {
                if super::stripped::bytes(&note.text).is_err() {
                    warnings.push(format!("{key} is not listed as outside the homes: a marker of your version has no partner"));
                    continue;
                }
                let plain = crate::markdown::export_prep::note_text_quiet(ctx.vault, rel);
                let (_, drawn) = renders_of(&plain, &key, ctx.render, ctx.render_version, &mut Vec::new());
                let (json, _) = make(ctx.vault, rel, &note.text, &DocInputs { notes: ctx.notes, files: ctx.files, drawn: &drawn, page_keys: &ctx.decl.page_keys });
                out.push(SinkOutside { key, sha256: crate::digest::sha256_hex(&json) });
            }
            None => match super::stripped::bytes(&note.text) {
                Ok(Some((bytes, _))) => out.push(SinkOutside { key, sha256: crate::digest::sha256_hex(&bytes) }),
                Ok(None) => match cache.hash(&ctx.vault.abs(rel)) {
                    Ok((_, sha256)) => out.push(SinkOutside { key, sha256 }),
                    Err(why) => warnings.push(format!("{key} is not listed as outside the homes: {why}")),
                },
                Err(why) => warnings.push(format!("{key} is not listed as outside the homes: {why}")),
            },
        }
    }
    (out, truncated)
}
