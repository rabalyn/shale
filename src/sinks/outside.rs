//! The notes that left the home folders (EXT-156, #1202): with `home_keys` the plan holds the notes of the homes only, so a helper never sees a
//! note that was moved out of them and its page would look gone. The plan tells it which notes carry the sink's note property (any value) but lie
//! outside every home: the key and the hash the plan would give the note (of its gated text, or of its tree for `note_form = "blocks"`), never the
//! content. They are no entries of the plan, so `sink/open` refuses them.

use super::choose::{renders_of, DocInputs, Docs, MakeDoc, Render};
use super::homes;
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
    /// the version of the drawing, and the texts of the notes that were ticked in the window (EXT-331)
    pub docs: &'a Docs<'a>,
    pub make_doc: Option<MakeDoc<'a>>,
    /// The rules of the sink and the vault's settings: a note of a private kind the rules do not allow is not named (SITE-056, EXT-133).
    pub rules: &'a PublishSettings,
    pub vault_settings: &'a VaultSettings,
    pub notes: &'a HashSet<String>,
    pub files: &'a HashSet<String>,
    /// the files held back because a private note links them: the same set the plan's trees were made with, so the hash is the plan's (ADDON-044)
    pub held: &'a HashSet<String>,
}

/// The notes of the vault outside every one of `homes` that have the front matter property `property`, the first [`MAX_OUTSIDE`] by key, and
/// whether there were more. The hash of each is the one the plan gives an entry: the gated text's or the tree's (one build, kept by the
/// window's cache of trees); a note that the gate refuses is left out with a line in `warnings`, and its key is added to `refused` (EXT-204).
pub fn of(ctx: &Ctx, homes: &[PathBuf], property: &str, warnings: &mut Vec<String>, refused: &mut Vec<String>) -> (Vec<SinkOutside>, bool) {
    let mut found: Vec<(String, &PathBuf)> = ctx
        .vault
        .notes
        .iter()
        .filter(|(rel, note)| {
            let text = ctx.docs.text_of(rel, &note.text);
            note.unreadable.is_none() && !private_and_not_ticked(ctx.rules, ctx.vault_settings, &Candidate { rel, text, tags: &[] }) && !homes::holds(homes, rel) && front_matter_values(text).iter().any(|(k, _)| k == property)
        })
        .map(|(rel, _)| (rel_to_string(rel), rel))
        .collect();
    found.sort();
    let truncated = found.len() > MAX_OUTSIDE;
    found.truncate(MAX_OUTSIDE);
    let mut out = Vec::new();
    for (key, rel) in found {
        let Some(note) = ctx.vault.notes.get(rel) else { continue };
        let own = ctx.docs.text_of(rel, &note.text);
        let gated = if ctx.make_doc.is_some() { super::stripped::gate(own) } else { super::stripped::gate_file(own) };
        let gated = match gated {
            Ok(g) => g,
            Err(why) => {
                warnings.push(format!("{key} is not listed as outside the homes: {why}"));
                // it is not sent either, and the helper is told so (EXT-204)
                refused.push(key);
                continue;
            }
        };
        // the hash of what would be sent: the tree, or the gated text (a note is never sent as its file, EXT-159)
        match ctx.make_doc {
            Some(make) => {
                let (_, drawn) = renders_of(&gated.text, &key, ctx.render, ctx.docs.render_version, &mut Vec::new());
                let (json, _) = make(ctx.vault, rel, own, &DocInputs { notes: ctx.notes, files: ctx.files, held: ctx.held, drawn: &drawn, page_keys: &ctx.decl.page_keys });
                out.push(SinkOutside { key, sha256: crate::digest::sha256_hex(&json) });
            }
            None => out.push(SinkOutside { key, sha256: crate::digest::sha256_hex(gated.text.as_bytes()) }),
        }
    }
    (out, truncated)
}
