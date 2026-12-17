//! The chat archive's entry in the core's redaction registry (EXT-092, `note_rules`): which texts are
//! its notes, and how a deleted message is taken out of one. The core's history purge and holding
//! window use these rules without naming this module.

use super::{follow, notes, owned};
use crate::note_rules::NoteRules;

/// The rules of the archive notes of chats (`type: chat-*`).
pub fn note_rules() -> NoteRules {
    NoteRules { is_note: |text| notes::kind_of(text).is_some(), redact: follow::redact_text, parts: Some(owned::parts_rule()), blocks: Some(owned::blocks_rule()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-092
    #[test]
    fn ext_092_the_chat_rules_know_an_archive_note_and_redact_a_deleted_message() {
        let r = note_rules();
        let head = "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-27\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\nhello ^m-0000000000000001\n";
        let text = format!("{head}\n*09:13*\n\nThe password is hunter2 ^{}\n", super::super::render::anchor("$e:x"));
        assert!((r.is_note)(&text) && !(r.is_note)("# a plain note\n"));
        let done = (r.redact)(&text, "$e:x").expect("the block is found");
        assert!(done.contains("*Message deleted*") && !done.contains("hunter2") && done.contains("hello"), "{done}");
        assert_eq!((r.redact)(&done, "$e:x"), None, "a second time changes nothing");
    }
}
