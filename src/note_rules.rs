//! The redaction registry of the core (EXT-092, #1044): what the core's history purge and holding
//! window need to know about the notes an add-on writes, without naming the add-on.
//!
//! An add-on registers the text rules of its notes under its key (`<addon-id>/<name>`, EXT-043):
//! whether a text is a note of its own ([`NoteRules::is_note`], the holding window of the file history
//! only holds such notes, CHAT-443) and how an item of it is taken out of a text ([`NoteRules::redact`],
//! what the purge writes into every earlier version, CHAT-446). The core asks all rules
//! ([`is_note`], [`redact`]); it never calls an add-on module. The folders the notes live in are the
//! sources' settings (`source_folders`) and the default ignore rules of `git::ignore`, which are core
//! literals (`ZAMMAD_TICKETS`, `PAPERLESS_RECORD`).
//!
//! The add-ons Shale ships register from inside the binary, under the addon id `shale` ([`builtin`]).

use crate::registry::{Key, Registry};
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock, RwLock};

/// The text rules of one add-on's notes.
#[derive(Clone, Copy)]
pub struct NoteRules {
    /// Is the text a note this add-on writes (by its front matter)?
    pub is_note: fn(&str) -> bool,
    /// The text with the item `item_id` taken out: its block, and what quotes it. None when nothing
    /// changes. Pure: the purge applies it to every earlier version of the note.
    pub redact: fn(&str, &str) -> Option<String>,
    /// How the note is split into the parts that the person's own text keeps a check value for (OWN-013): None for a note that has none.
    pub parts: Option<Parts>,
    /// What the history half of OWN-016 needs of the blocks of the person's below a deleted message: None for a note that has none.
    pub blocks: Option<Blocks>,
    /// What the search of the history by block id needs of the notes of the add-on (CHAT-571): None for an add-on whose items have no block id.
    pub reach: Option<Reach>,
}

/// Who a note is, so that two versions of one note under different names are known for the same note (CHAT-571): the fields that must be equal (`who`: the type, the account,
/// the room) and the day or the month it is for (`when`: 10 characters `2026-11-27` or 7 characters `2026-11`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub who: Vec<String>,
    pub when: String,
}

impl Identity {
    /// The same note: every field equal, and the same day, or a month and a day of it (the first version of the archive wrote one note for a month).
    pub fn same(&self, o: &Identity) -> bool {
        let (a, b) = (self.when.as_str(), o.when.as_str());
        self.who == o.who && (a == b || (a.len() != b.len() && (a.starts_with(b) || b.starts_with(a))))
    }
}

/// How a note holds a saved item with a block id (CHAT-571).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// no item with this block id
    No,
    /// the item is there and its text is taken out already
    Deleted,
    /// the item is there with its text
    Live,
}

/// What the history search by block id asks of the notes an add-on writes (CHAT-571). All pure.
#[derive(Clone, Copy)]
pub struct Reach {
    /// The block id that the item `item_id` has in a note.
    pub block_id: fn(&str) -> String,
    /// Who the note is; None when the text is no note of the add-on or a field that makes the identity is missing.
    pub identity: fn(&str) -> Option<Identity>,
    /// Does the note hold the item with this block id?
    pub held: fn(&str, &str) -> Held,
    /// The text with the preview of the item `block id` taken out of the quotes whose link goes to one of the notes named (their names, as a link writes them); None when nothing
    /// changes. Every other byte stays.
    pub previews: fn(&str, &str, &[String]) -> Option<String>,
    /// How many lines of the text are a copy of the item's block that no rule knows how to take out: a line that ends with the block id and is no link, not counting the item's own place.
    pub copies: fn(&str, &str) -> usize,
    /// The names of the notes that the quote previews of the item `block id` link to (the quote lines whose preview still shows a text), as a link writes them.
    pub quotes: fn(&str, &str) -> Vec<String>,
    /// The text with the item of this **block id** taken out, as `NoteRules::redact` does for an event id, for an item that was deleted earlier and whose event id is not known any
    /// more (CHAT-576); what the person wrote below it stays. None when nothing changes, and for a text whose check line cannot be read for sure ([`Reach::unclear`]).
    pub forget: fn(&str, &str) -> Option<String>,
    /// Does the text hold the item with this block id and cannot be cleaned of it for sure, because its check line is foreign, damaged or cut (what the person wrote below the item
    /// cannot be told apart then)?
    pub unclear: fn(&str, &str) -> bool,
    /// The block ids of the items of the text that are deleted and have **no entry in a readable check line**, with the time of each as the note shows it (CHAT-576): what a
    /// deletion of Shale leaves is a deleted item without an entry; an item whose entry is still there was typed by a person. The second number counts the deleted items that were
    /// left out because their entry is still there.
    pub deleted: fn(&str) -> (Vec<DeletedItem>, usize),
}

/// A deleted item of a note: its block id and its time as the note shows it.
pub type DeletedItem = (String, String);

/// The parts of a note of an add-on whose check line names them (OWN-013).
#[derive(Clone, Copy)]
pub struct Parts {
    /// Do these ids of a check line belong to this kind of note?
    pub fits: fn(&[crate::own::line::Entry]) -> bool,
    /// Does the line start a part?
    pub is_start: fn(&str) -> bool,
    /// The parts of the text without its check line: `(id, hashed text)`.
    pub parts: fn(&str) -> Vec<(String, String)>,
}

/// What `Blocks::held` is: the note on disk, its conflict copies and the copies named, what they hold below a message. `None`: no note that holds the message was found, so it is not known
/// what the person holds (CHAT-577); `Some` of an empty set: a note holds the message and no block.
pub type HeldFn = fn(&std::path::Path, &std::path::Path, &[std::path::PathBuf], &str) -> Result<Option<std::collections::BTreeSet<String>>, String>;

/// The blocks of the person's below a deleted message, for the purge of the history (OWN-016): all pure but `held`, which reads the vault.
#[derive(Clone, Copy)]
pub struct Blocks {
    /// The check values of the blocks below the message `anchor` of a text.
    pub values: fn(&str, &str) -> Vec<String>,
    /// The values the notes on disk hold below the message now, `None` when no note holds the message; an error when something cannot be read.
    pub held: HeldFn,
    /// A version of a note without the blocks whose values are in the list, or None when none goes.
    pub redact: fn(&str, &str, &[String]) -> Option<String>,
    /// Whether a version holds the message and cannot be cleaned of the listed blocks for sure.
    pub unclear: fn(&str, &str, &[String]) -> bool,
}

/// The built-in rules, registered from inside the binary.
pub fn builtin() -> Registry<NoteRules> {
    let mut r = Registry::new();
    r.register(Key::core("chat").expect("a valid key"), crate::chat::archive::rules::note_rules()).expect("the first entry of the registry");
    r
}

/// The registry of this process (the built-in rules).
pub fn registry() -> &'static Registry<NoteRules> {
    static RULES: OnceLock<Registry<NoteRules>> = OnceLock::new();
    RULES.get_or_init(builtin)
}

/// Is the text a note of any registered add-on?
pub fn is_note(text: &str) -> bool {
    registry().iter().any(|(_, r)| (r.is_note)(text))
}

/// The text with the item taken out by every registered rule in turn; None when no rule changed it.
pub fn redact(text: &str, item_id: &str) -> Option<String> {
    redact_with(registry(), text, item_id)
}

fn redact_with(rules: &Registry<NoteRules>, text: &str, item_id: &str) -> Option<String> {
    let mut now = text.to_string();
    for (_, r) in rules.iter() {
        if let Some(next) = (r.redact)(&now, item_id) {
            now = next;
        }
    }
    (now != text).then_some(now)
}

/// The block id of the item `item_id`, by the first registered rule that has one (CHAT-571).
pub fn block_id(item_id: &str) -> Option<String> {
    registry().iter().find_map(|(_, r)| r.reach.map(|x| (x.block_id)(item_id)))
}

/// How the text holds the item with the block id `id`, and who the note is when it is a note of a rule that has a reach: `(held, identity)`. `(No, None)` for a text that is no note
/// of such a rule or has no such item.
pub fn held_in(text: &str, id: &str) -> (Held, Option<Identity>) {
    for (_, r) in registry().iter() {
        let Some(x) = r.reach else { continue };
        if !(r.is_note)(text) {
            continue;
        }
        match (x.held)(text, id) {
            Held::No => {}
            h => return (h, (x.identity)(text)),
        }
    }
    (Held::No, None)
}

/// The text with the previews of the item `id` taken out of the quotes that link to one of the notes `targets` (CHAT-571), by every rule that has a reach and knows the text for
/// a note of its own; None when nothing changes.
pub fn forget_previews(text: &str, id: &str, targets: &[String]) -> Option<String> {
    let mut now = text.to_string();
    for (_, r) in registry().iter() {
        let Some(x) = r.reach else { continue };
        if (r.is_note)(&now) {
            if let Some(next) = (x.previews)(&now, id, targets) {
                now = next;
            }
        }
    }
    (now != text).then_some(now)
}

/// The text with the item of the block id `id` taken out by every rule that has a reach and knows the text for a note of its own (CHAT-576); None when nothing changes.
pub fn redact_block_id(text: &str, id: &str) -> Option<String> {
    let mut now = text.to_string();
    for (_, r) in registry().iter() {
        let Some(x) = r.reach else { continue };
        if (r.is_note)(&now) {
            if let Some(next) = (x.forget)(&now, id) {
                now = next;
            }
        }
    }
    (now != text).then_some(now)
}

/// Does a rule that knows the text for a note of its own say that it holds the item `id` and cannot be cleaned of it for sure (CHAT-576)?
pub fn block_id_unclear(text: &str, id: &str) -> bool {
    registry().iter().any(|(_, r)| r.reach.is_some_and(|x| (r.is_note)(text) && (x.unclear)(text, id)))
}

/// The deleted items of a text that no entry of a readable check line vouches for, `(block id, time)`, and how many deleted items were left out because their entry is still in the
/// line (CHAT-576); by every rule that has a reach and knows the text for a note of its own.
pub fn deleted_items(text: &str) -> (Vec<(String, String)>, usize) {
    let (mut found, mut typed) = (vec![], 0);
    for (_, r) in registry().iter() {
        if let Some(x) = r.reach.filter(|_| (r.is_note)(text)) {
            let (f, t) = (x.deleted)(text);
            found.extend(f);
            typed += t;
        }
    }
    (found, typed)
}

/// The names of the notes that the quote previews of the item `id` link to, in a text that is a note of a rule that has a reach (CHAT-571).
pub fn quote_targets(text: &str, id: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for (_, r) in registry().iter() {
        if let Some(x) = r.reach.filter(|_| (r.is_note)(text)) {
            out.extend((x.quotes)(text, id));
        }
    }
    out
}

/// How many lines of the text are a copy of the block `id` that is neither the item's own place nor a link (CHAT-571); any text, a note of a rule or not.
pub fn copies(text: &str, id: &str) -> usize {
    registry().iter().filter_map(|(_, r)| r.reach).map(|x| (x.copies)(text, id)).max().unwrap_or(0)
}

/// The check values of the blocks below the message `anchor` of a text, by every registered rule that has blocks.
pub fn block_values(text: &str, anchor: &str) -> Vec<String> {
    registry().iter().filter_map(|(_, r)| r.blocks).flat_map(|b| (b.values)(text, anchor)).collect()
}

/// The values that the notes on disk hold below the message now (OWN-016, CHAT-577); `None` when no note that holds the message was found (nothing is known of what the person holds),
/// an error when a note, a copy or a folder cannot be read.
pub fn held_values(root: &std::path::Path, rel: &std::path::Path, also: &[std::path::PathBuf], anchor: &str) -> Result<Option<std::collections::BTreeSet<String>>, String> {
    let mut all: Option<std::collections::BTreeSet<String>> = None;
    for b in registry().iter().filter_map(|(_, r)| r.blocks) {
        if let Some(held) = (b.held)(root, rel, also, anchor)? {
            all.get_or_insert_with(Default::default).extend(held);
        }
    }
    Ok(all)
}

/// A version of a note without the blocks of the list below the message `anchor`; None when no rule cut anything.
pub fn redact_blocks(text: &str, anchor: &str, blocks: &[String]) -> Option<String> {
    let mut now = text.to_string();
    for b in registry().iter().filter_map(|(_, r)| r.blocks) {
        if let Some(next) = (b.redact)(&now, anchor, blocks) {
            now = next;
        }
    }
    (now != text).then_some(now)
}

/// Whether a version holds the message and cannot be cleaned of the blocks of the list for sure.
pub fn blocks_unclear(text: &str, anchor: &str, blocks: &[String]) -> bool {
    registry().iter().filter_map(|(_, r)| r.blocks).any(|b| (b.unclear)(text, anchor, blocks))
}

/// How a note of one layout is brought up to date after a rewrite by the host (OWN-013, #1409): the text before and after the rewrite in, the text the rewrite should have
/// made out; None when the note is not one of this layout, or is not understood, or needs nothing. A layout note cannot be split into parts without its layout, which an
/// add-on declares in its manifest, so the code of the add-ons fills a registry and the core asks it without naming or depending on an add-on.
pub type LayoutRewrite = Arc<dyn Fn(&str, &str) -> Option<String> + Send + Sync>;

fn layouts() -> &'static RwLock<BTreeMap<String, Vec<LayoutRewrite>>> {
    static LAYOUTS: OnceLock<RwLock<BTreeMap<String, Vec<LayoutRewrite>>>> = OnceLock::new();
    LAYOUTS.get_or_init(|| RwLock::new(BTreeMap::new()))
}

/// The layouts of the add-on `id` replace the ones it had (an add-on that declares none removes its entry). A poisoned lock is read through: the registry holds only
/// closures and has no state that a panic could leave half done. A stopped add-on is not removed: its layout is still the right one for the notes it wrote.
pub fn register_layouts(id: &str, rewrites: Vec<LayoutRewrite>) {
    let mut all = layouts().write().unwrap_or_else(|e| e.into_inner());
    if rewrites.is_empty() {
        all.remove(id);
    } else {
        all.insert(id.to_string(), rewrites);
    }
}

/// `new`, the text of the note `old` after a rewrite by the host (a link pointed at another file, the property of a neighbour in a thread, the properties of a sink), with the
/// check line rebased onto it (OWN-013, `own::rebase`): the rewrite neither turns an untouched part into an edited one (which would later cost a block or a copy) nor hides a real
/// edit. The kind of the note is told by the ids in its line: `note` a whole-note proposal, `front` and `body` an import (both read by `own::kinds`), the ids of a chat message by
/// the rule of the chat archive. For a note of **another kind, or with no line** the layouts that add-ons registered ([`register_layouts`]) are asked: when all that answer
/// give the same text, that is the text; when none answers, or two differ, the rewrite is returned as the host made it (doubt is the person's, never a guess).
pub fn rewritten(old: &str, new: &str) -> String {
    if new.contains("shale: check") {
        if let Some(done) = rebased_by_kind(old, new) {
            return done;
        }
    }
    by_layout(old, new)
}

/// The note of a kind the core knows: Some(text) when the kind is told (the text is `new` itself when nothing needs to change), None for any other kind or line.
fn rebased_by_kind(old: &str, new: &str) -> Option<String> {
    use crate::own::canon::{unix, uses_crlf, with_ends};
    use crate::own::line::{self, attach, State};
    let (o, n) = (unix(old), unix(new));
    let State::Entries(entries) = line::take(&n, &|_| false).state else { return None };
    let ids = |f: &dyn Fn(&str) -> bool| !entries.is_empty() && entries.iter().all(|e| f(&e.id));
    let built_in =
        [Parts { fits: |_| false, is_start: crate::own::kinds::whole_is_start, parts: crate::own::kinds::whole_parts }, Parts { fits: |_| false, is_start: crate::own::kinds::import_is_start, parts: crate::own::kinds::import_parts }];
    let kind = if ids(&|i| i == crate::own::kinds::WHOLE_PART) {
        Some(built_in[0])
    } else if ids(&|i| i == crate::own::kinds::FRONT || i == crate::own::kinds::BODY) {
        Some(built_in[1])
    } else {
        registry().iter().filter_map(|(_, r)| r.parts).find(|p| (p.fits)(&entries))
    };
    let Parts { is_start, parts, .. } = kind?;
    let (to, tn) = (line::take(&o, &is_start), line::take(&n, &is_start));
    // the rewrite left the line alone: if it is not the same line, something else is going on and the note stays as it is
    let (State::Entries(before), State::Entries(after)) = (&to.state, &tn.state) else { return Some(new.to_string()) };
    if before != after {
        return Some(new.to_string());
    }
    let rebased = crate::own::rebase::rebase(after, &parts(&to.text), &parts(&tn.text));
    if rebased == *after {
        return Some(new.to_string());
    }
    Some(with_ends(&attach(&tn.text, &rebased), uses_crlf(new)))
}

/// The answer of the registered layouts (OWN-013, #1409): the one text they agree on, or `new` as it was made.
fn by_layout(old: &str, new: &str) -> String {
    // (the functions are taken out of the lock before they run: a layout may take its time, and none may find the registry locked)
    let asked: Vec<LayoutRewrite> = layouts().read().unwrap_or_else(|e| e.into_inner()).values().flatten().cloned().collect();
    if asked.is_empty() {
        return new.to_string();
    }
    let answers: Vec<String> = asked.iter().filter_map(|f| f(old, new)).collect();
    match answers.split_first() {
        Some((first, rest)) if rest.iter().all(|a| a == first) => first.clone(),
        _ => new.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> Key {
        Key::new("test", name).unwrap()
    }

    fn upper(text: &str, id: &str) -> Option<String> {
        text.contains(id).then(|| text.replace(id, &id.to_uppercase()))
    }

    // spec: EXT-092
    #[test]
    fn ext_092_the_built_in_rules_are_registered_from_inside_the_binary_under_the_core_key() {
        let keys: Vec<String> = registry().iter().map(|(k, _)| k.to_string()).collect();
        assert_eq!(keys, ["shale/chat"]);
    }

    // spec: EXT-092
    #[test]
    fn ext_092_the_core_asks_every_registered_rule_and_names_no_add_on() {
        let archive = "---\ntype: chat-archive\n---\n\n# Dev\n";
        assert!(is_note(archive), "the chat rule knows its notes");
        assert!(!is_note("# a plain note\n"), "and no other");
        let mut rules = Registry::new();
        rules.register(key("one"), NoteRules { is_note: |t| t.starts_with("one"), redact: upper, parts: None, blocks: None, reach: None }).unwrap();
        rules.register(key("two"), NoteRules { is_note: |t| t.starts_with("two"), redact: |t, id| t.contains("x").then(|| t.replace('x', id)), parts: None, blocks: None, reach: None }).unwrap();
        // the rules run in the order they were registered, each on the text the one before it left: "one" makes "AB x", and "two" takes that x out
        assert_eq!(redact_with(&rules, "ab x", "ab").as_deref(), Some("AB ab"));
        assert_eq!(redact_with(&rules, "nothing here", "zz"), None, "no rule changed it");
    }

    use crate::own::canon::value;
    use crate::own::line::Entry;

    fn whole(link: &str) -> String {
        let body = format!("# T\n\nsee [[{link}]]");
        crate::own::line::attach(&format!("---\nsource: \"x\"\n---\n{body}\n"), &[Entry::new("note", value(&body))])
    }

    // spec: OWN-013
    #[test]
    fn own_013_a_rewritten_link_moves_the_value_of_an_untouched_part_and_not_that_of_an_edited_one() {
        let (old, new) = (whole("Old"), whole("Old").replace("[[Old]]", "[[New]]"));
        let fixed = rewritten(&old, &new);
        // the value follows the text, and the entry remembers the value of the text the source gave (#1408: `<value>/<source>`)
        let gave = |link: &str| value(&format!("# T\n\nsee [[{link}]]"));
        let line = Entry { id: "note".into(), value: gave("New"), source: Some(gave("Old")) };
        assert_eq!(fixed, crate::own::line::attach("---\nsource: \"x\"\n---\n# T\n\nsee [[New]]\n", &[line]), "the value follows the text");
        // an edited part: the value stays what Shale wrote, so it is still an edit
        let edited = old.replace("see", "my words, see");
        let after = rewritten(&edited, &edited.replace("[[Old]]", "[[New]]"));
        assert_eq!(after.lines().last(), old.lines().last(), "{after}");
    }

    // spec: OWN-013
    #[test]
    fn own_013_a_note_without_a_line_a_foreign_line_and_a_kind_that_is_not_known_come_back_as_the_rewrite_made_them() {
        let (old, new) = ("a [[Old]]\n", "a [[New]]\n");
        assert_eq!(rewritten(old, new), new);
        let other = "x\n<!-- shale: check 1 sha256-64 f:title=0000000000000000 -->\n";
        assert_eq!(rewritten(other, &other.replace('x', "y")), other.replace('x', "y"));
        let foreign = whole("Old").replace("check 1", "check 2");
        assert_eq!(rewritten(&foreign, &foreign.replace("Old", "New")), foreign.replace("Old", "New"));
    }

    // spec: OWN-013
    #[test]
    fn own_013_a_note_of_no_kind_the_core_knows_is_asked_of_the_registered_layouts_and_they_must_agree() {
        let marker = "own013-registry-marker";
        let say = |answer: &'static str| -> LayoutRewrite { Arc::new(move |_old: &str, new: &str| new.contains(marker).then(|| format!("{answer} {marker}"))) };
        let silent: LayoutRewrite = Arc::new(|_: &str, _: &str| None);
        let (old, new) = (format!("a [[Old]] {marker}\n"), format!("a [[New]] {marker}\n"));
        assert_eq!(rewritten(&old, &new), new, "nothing registered: the rewrite as the host made it");
        register_layouts("own013-test-one", vec![say("fixed")]);
        assert_eq!(rewritten(&old, &new), format!("fixed {marker}"));
        // another add-on that gives the same text, and a layout of it that says nothing: they agree
        register_layouts("own013-test-two", vec![say("fixed"), silent.clone()]);
        assert_eq!(rewritten(&old, &new), format!("fixed {marker}"));
        // two texts: the rewrite as made, never a guess; registering again replaces what the add-on had
        register_layouts("own013-test-two", vec![say("other")]);
        assert_eq!(rewritten(&old, &new), new);
        register_layouts("own013-test-two", vec![silent]);
        assert_eq!(rewritten(&old, &new), format!("fixed {marker}"));
        // an add-on with no layout is taken out; a note of another text is asked and no one answers
        register_layouts("own013-test-two", vec![]);
        register_layouts("own013-test-one", vec![]);
        assert_eq!(rewritten(&old, &new), new);
        assert_eq!(rewritten("a [[Old]]\n", "a [[New]]\n"), "a [[New]]\n");
    }
}
