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
use std::sync::OnceLock;

/// The text rules of one add-on's notes.
#[derive(Clone, Copy)]
pub struct NoteRules {
    /// Is the text a note this add-on writes (by its front matter)?
    pub is_note: fn(&str) -> bool,
    /// The text with the item `item_id` taken out: its block, and what quotes it. None when nothing
    /// changes. Pure: the purge applies it to every earlier version of the note.
    pub redact: fn(&str, &str) -> Option<String>,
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
        rules.register(key("one"), NoteRules { is_note: |t| t.starts_with("one"), redact: upper }).unwrap();
        rules.register(key("two"), NoteRules { is_note: |t| t.starts_with("two"), redact: |t, id| t.contains("x").then(|| t.replace('x', id)) }).unwrap();
        // the rules run in the order they were registered, each on the text the one before it left: "one" makes "AB x", and "two" takes that x out
        assert_eq!(redact_with(&rules, "ab x", "ab").as_deref(), Some("AB ab"));
        assert_eq!(redact_with(&rules, "nothing here", "zz"), None, "no rule changed it");
    }
}
