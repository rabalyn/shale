//! The plan of a push from the vault (EXT-134): the host chooses with its own publishing rules and hands the helper the result, so the add-on
//! never sees a note that is not chosen and never opens a vault file. The notes are the ones the rules choose (the note property of the
//! sink wins, XWIKI-001); a file only when a chosen note embeds or links it and it may leave the vault (SITE-003 to SITE-005, SITE-096); a
//! diagram is drawn by the host and offered as a `render` entry beside its note.

use super::held_names;
use super::plan::{memory_entry, Content, HashCache, LeftOut, Plan, PlanEntry};
use super::settings::SinkSettings;
use super::{homes, outside};
use crate::publish_rules::{choice, files, rules};
use crate::vault::{rel_to_string, FileKind, Vault};
use crate::vault_state::{PublishSettings, VaultSettings};
use shale_source_protocol::{held_json_len, EntryKind, SinkChoose, SinkDecl, SinkEntry, SinkHeld, SinkRead, MAX_HELD, MAX_HELD_BYTES, MAX_HELD_FILES};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// What the host draws for a fenced block: the format (`svg` or `png`) and the bytes, or none when it cannot (the helper then writes the source).
pub type Render<'a> = &'a dyn Fn(&str, &str) -> Option<(&'static str, Vec<u8>)>;

/// The languages of the fenced blocks the host draws pictures of; the number of a block is its place among the blocks of its language.
pub const DRAWN: [&str; 1] = ["mermaid"];

/// The plan of a run and what is said of the choice.
#[derive(Debug, Default)]
pub struct Built {
    pub plan: Plan,
    /// How many notes the rules chose.
    pub chosen: usize,
    /// Private notes the rules would take but whose kind is not ticked (SITE-056).
    pub held_back: usize,
    /// Plain words about what was left out or written plainly, with the note it is in.
    pub warnings: Vec<String>,
}

/// The rules of a sink that wants the whole vault: every note, also the private kinds (the person said yes once, EXT-133).
fn whole_vault() -> PublishSettings {
    PublishSettings { all_notes: true, private_types: crate::note_types::known::KNOWN.iter().filter(|k| k.private).map(|k| rules::kind_of(k.value).to_string()).collect(), ..PublishSettings::default() }
}

/// A line without its block quote marks (`> `, also nested): a diagram in a callout is a fenced block of its lines (XWIKI-069).
fn unquote(line: &str) -> &str {
    let mut rest = line;
    while let Some(after) = rest.trim_start_matches(' ').strip_prefix('>') {
        rest = after.strip_prefix(' ').unwrap_or(after);
    }
    rest
}

/// The fenced code blocks of a note, as language and source, in order: a line of three or more backticks or tildes opens one (the first word of
/// the line after them is the language) and a line of the same fence closes it; one that never closes ends with the note.
pub fn fences(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut open: Option<(char, usize, String, Vec<&str>)> = None;
    for line in text.lines().map(unquote) {
        let t = line.trim_start_matches(' ');
        let fence = t.chars().next().filter(|c| *c == '`' || *c == '~').map(|c| (c, t.chars().take_while(|x| *x == c).count()));
        match (&mut open, fence) {
            (None, Some((c, n))) if n >= 3 && line.len() - t.len() <= 3 => {
                let lang = t[n..].split_whitespace().next().unwrap_or("").to_lowercase();
                open = Some((c, n, lang, Vec::new()));
            }
            (Some((c, n, _, _)), Some((fc, fnn))) if fc == *c && fnn >= *n && t[fnn..].trim().is_empty() => {
                if let Some((_, _, lang, body)) = open.take() {
                    out.push((lang, body.join("\n")));
                }
            }
            (Some((_, _, _, body)), _) => body.push(line),
            _ => {}
        }
    }
    if let Some((_, _, lang, body)) = open {
        out.push((lang, body.join("\n")));
    }
    out
}

fn wants(decl: &SinkDecl, kind: &SinkRead) -> bool {
    // a manifest that names nothing gets the notes
    if decl.reads.is_empty() {
        return *kind == SinkRead::Notes;
    }
    decl.reads.contains(kind)
}

/// The hash that stands for the picture of a diagram (MERM-025): of the renderer's version and the source, never of the bytes, which depend on the
/// fonts of the computer. A new Shale that draws differently has another version, so each diagram is sent once more. An empty version is the source alone.
fn source_hash(version: &str, source: &str) -> String {
    if version.is_empty() {
        return crate::digest::sha256_hex(source.as_bytes());
    }
    crate::digest::sha256_hex(format!("{version}\n{source}").as_bytes())
}

/// The pictures the host draws for the diagrams of a note: their `render` entries and the numbers that were drawn; one that cannot be drawn is
/// said in `warnings` and stays its source.
pub(super) fn renders_of(text: &str, key: &str, render: Render, render_version: &str, warnings: &mut Vec<String>) -> (Vec<PlanEntry>, HashSet<u32>) {
    let mut renders: Vec<PlanEntry> = Vec::new();
    let mut drawn: HashSet<u32> = HashSet::new();
    let mut count: Vec<(String, u32)> = Vec::new();
    for (language, source) in fences(text) {
        if !DRAWN.contains(&language.as_str()) {
            continue;
        }
        let n = match count.iter_mut().find(|(l, _)| *l == language) {
            Some((_, n)) => {
                *n += 1;
                *n
            }
            None => {
                count.push((language.clone(), 1));
                1
            }
        };
        match render(&language, &source) {
            Some((format, bytes)) => {
                drawn.insert(n);
                let entry = SinkEntry {
                    key: key.to_string(),
                    kind: EntryKind::Render,
                    size: 0,
                    sha256: String::new(),
                    title: format!("{language} {n}"),
                    block: Some(n),
                    source_sha256: Some(source_hash(render_version, &source)),
                    format: Some(format.to_string()),
                };
                renders.push(memory_entry(entry, bytes));
            }
            None => warnings.push(format!("{key}: the {language} block {n} cannot be drawn and stays as its source")),
        }
    }
    (renders, drawn)
}

/// What the function that makes the tree of a note (EXT-149) is told: the keys the tree may name, the files held back, the diagrams the host drew and the page keys the sink reads.
pub struct DocInputs<'a> {
    pub notes: &'a HashSet<String>,
    pub files: &'a HashSet<String>,
    /// The keys of the files a chosen note shows but that are held back because a private note that is not sent links them (ADDON-044): a link or an embed of one is
    /// its words only, never its name or address, and a formula picture is the formula's source.
    pub held: &'a HashSet<String>,
    pub drawn: &'a HashSet<u32>,
    pub page_keys: &'a [String],
}

/// Makes the tree of one note as JSON and the warnings about what could not be mapped; it is a shell function (the readers it uses are features).
pub type MakeDoc<'a> = &'a dyn Fn(&Vault, &Path, &str, &DocInputs) -> (Vec<u8>, Vec<String>);

/// What a plan needs beside the render function for a sink that takes the document tree: the function that makes a tree, and the version of the
/// drawing the hash of a picture covers (MERM-025; empty: the source alone).
#[derive(Clone, Copy, Default)]
pub struct Docs<'a> {
    pub make: Option<MakeDoc<'a>>,
    pub render_version: &'a str,
    /// The notes whose text is not the file's: the notes a person ticked in the window before the push, **with the mark of the sink in their front matter**,
    /// made in memory by the function that later writes the mark (XWIKI-182, EXT-331). Each is added to the chosen notes (when it lies in a home) and sent with
    /// this text, so the review's hashes are those of the real push. Nothing is written.
    pub overlay: Option<&'a HashMap<PathBuf, String>>,
}

impl Docs<'_> {
    /// The text of the note `rel` as this plan has it: the one of the overlay, else `own`, the vault's. It is **not gated**: what a sink gets goes through [`super::stripped`] first.
    pub(super) fn text_of<'t>(&'t self, rel: &Path, own: &'t str) -> &'t str {
        self.overlay.and_then(|o| o.get(rel)).map_or(own, String::as_str)
    }
}

/// A note that Shale could not read (an error in Shale) has no text here and is left out of every plan: the helper cannot be told "it is there, but not readable", and a page it
/// made before would look gone, so nothing is pushed until the note reads again (DATA-034, #1506).
fn refuse_unread(vault: &Vault) -> Result<(), String> {
    match vault.read_failed_notes().first() {
        Some(first) => Err(format!("“{}” could not be read because of an error in Shale, so nothing is pushed: it would look as if the note had been deleted", rel_to_string(first))),
        None => Ok(()),
    }
}

/// The files each of the notes `chosen` shows, as targets: those of the text a sink may read, not of the raw note (EXT-159). A link or an embed that the gate takes out (in a
/// comment, behind a backtick that hid the comment, in a version of the person's, in a marker-like comment) shows nothing, and a note the gate refuses shows nothing. A text the gate
/// leaves as it is has the targets the index holds; any other is read for links the way the index does it. Only the targets are kept, never the gated texts. The second answer is the
/// notes the gate refuses: they are not sent, so a private note among them does not publish its files (ADDON-044).
fn shown_by(vault: &Vault, chosen: &[PathBuf], docs: &Docs, blocks: bool) -> (HashMap<PathBuf, Vec<PathBuf>>, HashSet<PathBuf>) {
    let (mut out, mut refused) = (HashMap::new(), HashSet::new());
    for rel in chosen {
        let Some(note) = vault.notes.get(rel) else { continue };
        let targets = match targets_gated(vault, rel, docs.text_of(rel, &note.text), blocks) {
            Err(_) => {
                refused.insert(rel.clone());
                Vec::new()
            }
            Ok(targets) => targets,
        };
        out.insert(rel.clone(), targets);
    }
    (out, refused)
}

/// The targets of the note `rel` as a sink gets it: those of `own`, the text of the plan (the vault's or the window's overlay), after the gate of EXT-159 (`blocks`: the gate of
/// the tree form, else of the file form). A link or an embed that the gate takes out has no target, and a note it refuses has none, with its reason as the error. A text the gate
/// leaves as it is has the targets the index holds; any other is read for links the way the index does it. The plan ([`shown_by`]) and the window's finder
/// ([`super::links::Finder::links_of`]) both ask this, so a link inside a private comment is offered in neither.
pub(super) fn targets_gated(vault: &Vault, rel: &Path, own: &str, blocks: bool) -> Result<Vec<PathBuf>, String> {
    let Some(note) = vault.notes.get(rel) else { return Ok(Vec::new()) };
    let gated = (if blocks { super::stripped::gate(own) } else { super::stripped::gate_file(own) })?;
    Ok(if gated.text == note.text { note.resolved.iter().flatten().cloned().collect() } else { vault.targets_of_text(rel, &gated.text) })
}

/// What a file that a note shows does with the plan (ADDON-036, ADDON-044, SITE-096).
#[derive(Clone, Copy)]
enum Verdict {
    /// no file of the kind a sink gets (a note, a drawing, a folder, a file that is not there)
    Skip,
    Send,
    /// hidden, a conflict copy, debris or a mail original: never leaves the vault
    Hidden(&'static str),
    /// a private note that is not sent links it too: held back, and said, with the reason
    Private(&'static str),
    /// a web page, a program or a picture with script: never sent
    Active(&'static str),
}

/// The one test of a file a chosen note shows (ADDON-044): the tree of a note (`files_split`) and the list of files (`file_entries`) both ask it, so they cannot disagree. The
/// rule is the website's own, `files::privacy_refusal` with the set of files that a private note links (`private`), then the check of the content (`files::active_content`).
fn verdict(vault: &Vault, private: &BTreeSet<PathBuf>, target: &Path) -> Verdict {
    if vault.file(target).map(|f| f.kind) != Some(FileKind::Other) {
        return Verdict::Skip;
    }
    match files::privacy_refusal(private, target) {
        Some(why) if files::file_allowed(target) => Verdict::Private(why),
        Some(why) => Verdict::Hidden(why),
        None => files::active_content(&vault.abs(target)).map_or(Verdict::Send, Verdict::Active),
    }
}

/// Whether `target` is a file that this sink holds back because a private note links it (ADDON-044): the one test of the tree and the list, asked for a name that a note writes (ADDON-046).
pub(super) fn is_held(vault: &Vault, private: &BTreeSet<PathBuf>, target: &Path) -> bool {
    matches!(verdict(vault, private, target), Verdict::Private(_))
}

/// The keys of the files that `shown` says the notes show: the ones that go with the plan, and the ones held back because a private note links them (ADDON-044).
fn files_split(vault: &Vault, private: &BTreeSet<PathBuf>, shown: &HashMap<PathBuf, Vec<PathBuf>>) -> (HashSet<String>, HashSet<String>) {
    let (mut sent, mut held) = (HashSet::new(), HashSet::new());
    let mut asked: HashSet<&PathBuf> = HashSet::new();
    for target in shown.values().flatten().filter(|t| asked.insert(*t)) {
        match verdict(vault, private, target) {
            Verdict::Send => {
                sent.insert(rel_to_string(target));
            }
            Verdict::Private(_) => {
                held.insert(rel_to_string(target));
            }
            Verdict::Skip | Verdict::Hidden(_) | Verdict::Active(_) => {}
        }
    }
    (sent, held)
}

/// What the files one note shows say of it when they are not sent (ADDON-044): the words, and the keys of the files that stay on the target. Kept until the plan is made, so
/// that a note the plan leaves out (too big) says nothing and holds nothing.
#[derive(Default)]
pub(super) struct Refused {
    pub(super) words: Vec<String>,
    pub(super) held: BTreeSet<String>,
}

/// The `file` entries of the targets one note (`note`, its key) shows: each file once over the whole plan (`seen`). A file that is not sent is a word: the reason (ADDON-044, once for each
/// note and file, without the name of any private note) for a hidden file or a file that a private note links; the content for a web page or a program, once, as a warning at once.
/// Each of these is also added to `refused.held` of every note that shows it (XWIKI-194).
fn file_entries(vault: &Vault, (note, targets): (&str, &[PathBuf]), private: &BTreeSet<PathBuf>, (seen, cache): (&mut HashSet<PathBuf>, &mut HashCache), (items, warnings, refused): (&mut Vec<PlanEntry>, &mut Vec<String>, &mut Refused)) {
    let mut said: HashSet<&PathBuf> = HashSet::new();
    for target in targets {
        match verdict(vault, private, target) {
            Verdict::Skip => continue,
            Verdict::Hidden(why) | Verdict::Private(why) => {
                // XWIKI-194: the note shows it, so a version that was sent earlier stays on the target
                refused.held.insert(rel_to_string(target));
                if said.insert(target) {
                    refused.words.push(format!("{note}: {} is not sent: {why}", rel_to_string(target)));
                }
                continue;
            }
            // a picture that cannot be read could not be checked: it is no program, so it stays on the target (XWIKI-193)
            Verdict::Active(why) if crate::fsutil::open_read(vault.abs(target)).is_err() => {
                super::missing::hold(note, rel_to_string(target), why, refused);
                continue;
            }
            Verdict::Active(why) => {
                // held for every note that shows it, as above; the words are said once over the plan
                refused.held.insert(rel_to_string(target));
                if seen.insert(target.clone()) {
                    warnings.push(format!("{} is not sent: {why}", rel_to_string(target)));
                }
                continue;
            }
            Verdict::Send => {}
        }
        if !seen.insert(target.clone()) {
            continue;
        }
        let abs = vault.abs(target);
        match cache.hash(&abs) {
            Ok((size, sha256)) => {
                let title = target.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                items.push(PlanEntry { entry: SinkEntry { key: rel_to_string(target), kind: EntryKind::File, size, sha256, title, block: None, source_sha256: None, format: None }, content: Content::File(abs) });
            }
            Err(why) => {
                // said and held for every note that shows it, so the next one looks again (XWIKI-193)
                seen.remove(target);
                super::missing::hold(note, rel_to_string(target), &why, refused);
            }
        }
    }
}

/// What a sink reads of the vault with its settings: the inputs of every pass of [`build_with`].
#[derive(Clone, Copy)]
struct Inputs<'a> {
    vault: &'a Vault,
    vault_settings: &'a VaultSettings,
    sink: &'a SinkSettings,
    decl: &'a SinkDecl,
    render: Render<'a>,
    docs: Docs<'a>,
}

/// One pass of [`build_with`]: the plan and what the loop needs to judge it.
struct Pass {
    built: Built,
    /// the files that a private note that is not sent links (ADDON-044); empty for a sink that sends the whole vault or reads no files
    private: BTreeSet<PathBuf>,
    /// whether `private` was asked for at all
    counted: bool,
    /// the notes this pass took as sent
    sent: HashSet<PathBuf>,
}

/// Works out the plan of sink `decl` for `vault` with its settings. Reads the vault and its files, never writes (SITE-059). `render` draws the
/// blocks of [`DRAWN`]; `cache` remembers hashes by size and modified time.
#[cfg(test)]
pub fn build(vault: &Vault, vault_settings: &VaultSettings, sink: &SinkSettings, decl: &SinkDecl, render: Render, cache: &mut HashCache) -> Result<Built, String> {
    build_with(vault, vault_settings, sink, decl, render, Docs::default(), cache)
}

/// [`build`], with `make_doc` for a sink whose notes are the document tree (`note_form = "blocks"`, EXT-149): the copy of a note is then the JSON of its
/// tree and its size and hash are those of that JSON, so the status follows what is sent.
///
/// A file that a private note links counts as private for the sink too (ADDON-036, ADDON-044): the files such notes link are worked out from the notes the sink
/// **really sends**, which are the chosen ones in the home folders that the gate of EXT-159 does not refuse and that the size limit does not leave out. The size limit is known only
/// once the plan is made, so when a note it leaves out was counted as sent and taking it out makes more files private, the plan is made again without it; the notes taken out
/// only grow, so this ends.
pub fn build_with(vault: &Vault, vault_settings: &VaultSettings, sink: &SinkSettings, decl: &SinkDecl, render: Render, docs: Docs, cache: &mut HashCache) -> Result<Built, String> {
    refuse_unread(vault)?;
    // SYNC-264: the notes and files of a drive that is away would look dropped, as for a site
    crate::git::drives::check(&vault.root)?;
    // DATA-063: the notes of a folder that cannot be read would look deleted
    let unread_folders = crate::vault::unread_folders::refuse(&vault.root)?;
    let said = |mut built: Built| {
        built.warnings.extend(unread_folders.iter().cloned());
        built
    };
    let inputs = Inputs { vault, vault_settings, sink, decl, render, docs };
    let mut too_big: HashSet<PathBuf> = HashSet::new();
    loop {
        let pass = build_pass(&inputs, cache, &too_big)?;
        let left: HashSet<&str> = pass.built.plan.left_out.iter().map(|l| l.key.as_str()).collect();
        let big: Vec<PathBuf> = pass.sent.iter().filter(|r| left.contains(rel_to_string(r).as_str())).cloned().collect();
        if big.is_empty() || !pass.counted {
            return Ok(said(pass.built));
        }
        let still: HashSet<&Path> = pass.sent.iter().filter(|r| !big.contains(*r)).map(PathBuf::as_path).collect();
        if rules::private_linked_files(vault, vault_settings, &still)? == pass.private {
            return Ok(said(pass.built));
        }
        too_big.extend(big);
    }
}

/// The rules of the sink and the notes they choose, narrowed to the homes: the whole vault for a sink that says so and the person confirmed it (EXT-133).
fn choose_notes(inputs: &Inputs) -> Result<(PublishSettings, choice::Choice, Option<Vec<PathBuf>>), String> {
    let (decl, sink) = (inputs.decl, inputs.sink);
    let rules = if decl.choose == SinkChoose::All {
        if !sink.all_confirmed {
            return Err("this sink sends every note of the vault: say yes to that in Settings → Add-ons → Publishing first".into());
        }
        whole_vault()
    } else {
        sink.rules.clone()
    };
    let mut chosen = choice::choice_by(inputs.vault, inputs.vault_settings, &rules, decl.note_property.as_deref().unwrap_or(""));
    // a sink that says where its home folders are gets the notes of their union only (EXT-152); none, or an empty one, is the whole vault
    let homes = decl.home_keys.as_deref().map(|keys| homes::homes_of(keys, &sink.values));
    if let Some(homes) = &homes {
        chosen.chosen.retain(|r| homes::holds(homes, r));
        chosen.held_back.retain(|r| homes::holds(homes, r));
        chosen.unreadable.retain(|r| homes::holds(homes, r));
    }
    // the notes a person ticked in the window count as chosen (EXT-331), and so as sent: a file that such a note links is not held back for it (ADDON-044)
    if let Some(overlay) = inputs.docs.overlay {
        let mut added: Vec<&PathBuf> = overlay.keys().filter(|rel| inputs.vault.notes.contains_key(*rel) && !chosen.chosen.contains(rel) && homes.as_ref().is_none_or(|h| homes::holds(h, rel))).collect();
        added.sort();
        chosen.chosen.extend(added.into_iter().cloned());
    }
    Ok((rules, chosen, homes))
}

/// The plan of one pass; `too_big` are notes that an earlier pass found over the size limit and that are not counted as sent.
fn build_pass(inputs: &Inputs, cache: &mut HashCache, too_big: &HashSet<PathBuf>) -> Result<Pass, String> {
    let Inputs { vault, vault_settings, decl, render, docs, .. } = *inputs;
    let (rules, chosen, homes) = choose_notes(inputs)?;
    let mut built = Built { chosen: chosen.chosen.len(), held_back: chosen.held_back.len(), ..Built::default() };
    // a note that cannot be read is not sent, and the result says so (#1488)
    built.warnings.extend(chosen.unreadable_words(vault));
    let (notes, file_kind) = (wants(decl, &SinkRead::Notes), wants(decl, &SinkRead::Files));
    let (make_doc, render_version) = (docs.make.filter(|_| decl.note_form == shale_source_protocol::NoteForm::Blocks), docs.render_version);
    // a tree may name only what is in the plan: the keys of the chosen notes and of the files they show that may leave the vault
    let notes_all: HashSet<String> = chosen.chosen.iter().map(|r| rel_to_string(r)).collect();
    let (shown, gated_out) = if file_kind { shown_by(vault, &chosen.chosen, &docs, make_doc.is_some()) } else { (HashMap::new(), HashSet::new()) };
    // ADDON-044: the files a private note links that this sink does not send count as private, as for the site (ADDON-036); a sink that sends the whole vault keeps every file
    let sent: HashSet<PathBuf> = chosen.chosen.iter().filter(|r| !gated_out.contains(*r) && !too_big.contains(*r)).cloned().collect();
    let counted = decl.choose != SinkChoose::All && file_kind;
    let published: HashSet<&Path> = sent.iter().map(PathBuf::as_path).collect();
    let private = if counted { rules::private_linked_files(vault, vault_settings, &published)? } else { BTreeSet::new() };
    // only a tree names files: the Markdown form needs no answer, so no file is read for it here
    let (files_all, held_all) = if make_doc.is_some() { files_split(vault, &private, &shown) } else { (HashSet::new(), HashSet::new()) };
    let mut items: Vec<PlanEntry> = Vec::new();
    let mut refused: Vec<LeftOut> = Vec::new();
    let mut files_seen: HashSet<PathBuf> = HashSet::new();
    let mut refused_by_note: BTreeMap<String, Refused> = BTreeMap::new();
    for rel in &chosen.chosen {
        let key = rel_to_string(rel);
        let Some(note) = vault.notes.get(rel) else { continue };
        // the names of held files that the note writes by hand (ADDON-046): words only, the text and the tree stay as they are
        let mut named: Vec<String> = Vec::new();
        let mut missing: BTreeSet<String> = BTreeSet::new();
        if notes {
            // the note's text, or the one with the mark of the window (EXT-331); both go through the gate
            let own = docs.text_of(rel, &note.text);
            // the text a sink may read: without the check line, the person's versions and the comments (OWN-020, EXT-159). A note with a marker that has no
            // partner, or a comment that never closes, is not sent in any form; the diagrams are drawn from this text, so a diagram in a comment is none
            let gated = if make_doc.is_some() { super::stripped::gate(own) } else { super::stripped::gate_file(own) };
            let gated = match gated {
                Ok(g) => g,
                Err(reason) => {
                    // in the plan's list of what is left out, so that a push of only this note says why, and the result says it once
                    refused.push(LeftOut { key, reason, note: true });
                    continue;
                }
            };
            if file_kind {
                missing = super::missing::files(vault, rel, &gated.text);
            }
            let (renders, drawn) = renders_of(&gated.text, &key, render, render_version, &mut built.warnings);
            let title = rel.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let entry = SinkEntry { key: key.clone(), kind: EntryKind::Note, size: 0, sha256: String::new(), title, block: None, source_sha256: None, format: None };
            match make_doc {
                Some(make) => {
                    let (json, warnings) = make(vault, rel, own, &DocInputs { notes: &notes_all, files: &files_all, held: &held_all, drawn: &drawn, page_keys: &decl.page_keys });
                    built.warnings.extend(warnings.into_iter().map(|w| format!("{key}: {w}")));
                    let (shown_here, page_keys) = (shown.get(rel).map(Vec::as_slice).unwrap_or(&[]), &decl.page_keys);
                    named = held_names::of(&held_names::Note { vault, rel, key: &key, shown: shown_here, text: &gated.text, page_keys, private: &private }, &json);
                    items.push(memory_entry(entry, json));
                }
                // a note is always sent from memory, as the gated text of the index (or of the overlay): never as its file, which may have changed since the index was read, and holds what nobody
                // gated; its hash is the hash of what is sent (OWN-020, EXT-159). A file in another character set goes out as the UTF-8 text Shale reads.
                None => {
                    built.warnings.extend(super::stripped::words(gated.left).map(|w| format!("{key}: {w}")));
                    items.push(memory_entry(entry, gated.text.into_bytes()));
                }
            }
            items.extend(renders);
        }
        let mut said = Refused { words: named, ..Refused::default() };
        for file in missing {
            super::missing::hold(&key, file, super::missing::NOT_THERE, &mut said);
        }
        if let Some(targets) = shown.get(rel) {
            file_entries(vault, (key.as_str(), targets.as_slice()), &private, (&mut files_seen, &mut *cache), (&mut items, &mut built.warnings, &mut said));
        }
        if !said.words.is_empty() || !said.held.is_empty() {
            refused_by_note.insert(key.clone(), said);
        }
    }
    built.plan = Plan::build(items, &decl.limits)?;
    built.plan.left_out.extend(refused);
    built.plan.held = settle_refused(&built.plan, refused_by_note, &mut built.warnings)?;
    // the notes with the sink's property that left the homes, by key and hash (EXT-156)
    if let (Some(homes), Some(property), true) = (&homes, decl.note_property.as_deref(), notes) {
        let ctx = outside::Ctx { vault, decl, render, docs: &docs, make_doc, rules: &rules, vault_settings, notes: &notes_all, files: &files_all, held: &held_all };
        (built.plan.outside, built.plan.outside_truncated) = outside::of(&ctx, homes, property, &mut built.warnings, &mut built.plan.outside_refused);
    }
    // the files each chosen note shows, for a push of only some notes (EXT-151)
    for (rel, targets) in &shown {
        targets.iter().for_each(|target| built.plan.show(&rel_to_string(rel), &rel_to_string(target)));
    }
    Ok(Pass { built, private, counted, sent })
}

/// What the files said of the notes that are in the plan, and the files held back for them (EXT-200): a note that the size limit or the gate left out says nothing and is not told to the
/// helper. A list that is over what a push takes is refused, never cut, since a helper that is not told of a file may delete it.
pub(super) fn settle_refused(plan: &Plan, by_note: BTreeMap<String, Refused>, warnings: &mut Vec<String>) -> Result<Vec<SinkHeld>, String> {
    let mut held: Vec<SinkHeld> = Vec::new();
    for (note, said) in by_note.into_iter().filter(|(note, _)| plan.find(note, None).is_some_and(|(_, e)| e.entry.kind == EntryKind::Note)) {
        warnings.extend(said.words);
        if !said.held.is_empty() {
            held.push(SinkHeld { note, files: said.held.into_iter().collect() });
        }
    }
    let total: usize = held.iter().map(|h| h.files.len()).sum();
    let bytes = held_json_len(&held);
    if held.len() > MAX_HELD || total > MAX_HELD_FILES || bytes > MAX_HELD_BYTES {
        return Err(format!(
            "{total} files of {} note(s) are held back because a private note that is not sent links them, because they may not be sent or because they are missing, more than one push can tell the add-on ({MAX_HELD_FILES} files, {MAX_HELD} notes, {} KB of names): send those private notes too, bring the missing files back, or narrow the rules that choose the notes",
            held.len(),
            MAX_HELD_BYTES / 1024
        ));
    }
    Ok(held)
}
