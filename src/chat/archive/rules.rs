//! The chat archive's entry in the core's redaction registry (EXT-092, `note_rules`): which texts are
//! its notes, and how a deleted message is taken out of one. The core's history purge and holding
//! window use these rules without naming this module.

use super::{follow, notes, owned};
use crate::note_rules::NoteRules;

/// The rules of the archive notes of chats (`type: chat-*`).
pub fn note_rules() -> NoteRules {
    NoteRules { is_note: |text| notes::kind_of(text).is_some(), redact: follow::redact_text, parts: Some(owned::parts_rule()), blocks: Some(owned::blocks_rule()), reach: Some(super::reach::reach()) }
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
    // spec: EXT-092, CHAT-444, DATA-026
    #[test]
    fn data_026_a_note_with_a_byte_order_mark_is_an_archive_note_and_a_deleted_message_leaves_it_with_the_mark_kept() {
        let id = super::super::render::anchor("$e:x");
        let current = format!(
            "---\ntype: chat-archive\nnetwork: matrix\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\ndate: 2026-11-27\n---\n\n# Dev\n\n#### 09:12 · ada:x\n\n*@ada:x*\n\nhello ^m-0000000000000001\n\n*09:13*\n\nThe password is hunter2 ^{id}\n"
        );
        let legacy = format!("---\ntype: chat-archive\naccount: \"@ada:x\"\nroom-id: \"!r:x\"\nmonth: 2026-11\n---\n\n# Dev – 2026-11\n\n**Ada** · 2026-11-20 14:05 · @ada:x ^{id}\n\nThe password is hunter2\n");
        // what fails without which line, traced: the `is_note` assertion fails without `without_mark` in `note_types::type_value` (`kind_of` asks it). The two notes with a front
        // matter keep their mark even without `behind_mark` (`transcript::parse` keeps the first line in `pre`, `splice_legacy` keeps the text as it is, `front_value` strips the
        // mark itself), so they show nothing of it. The note saved by hand fails without `behind_mark` in `follow::redacted`: a first line "**Ada** · … ^m-…" behind the mark is
        // no message start (`legacy_msg` wants `**` at byte 0), so no message is found and the text stays.
        let by_hand = format!("**Ada** · 2026-11-20 14:05 · @ada:x ^{id}\n\nThe password is hunter2\n");
        let marked = format!("\u{feff}{by_hand}");
        let plain = crate::note_rules::redact(&by_hand, "$e:x").expect("a note saved by hand holds the message");
        assert_eq!(crate::note_rules::redact(&marked, "$e:x"), Some(format!("\u{feff}{plain}")), "the message is found behind the mark and the mark stays");
        // a note in use keeps a message of unknown state (no check line) whole as a block of the person's, who is asked about it (OWN-016): the text is in the block and
        // nowhere else
        let outside_blocks = |k: &str| crate::own::output::strip_for_export(k.trim_start_matches('\u{feff}')).expect("the block is paired").0;
        assert!(follow::redact_keeping(&marked, "$e:x").is_some_and(|k| k.starts_with('\u{feff}') && !outside_blocks(&k).contains("hunter2")));
        for text in [current, legacy] {
            let marked = format!("\u{feff}{text}");
            assert!(crate::note_rules::is_note(&marked) && notes::kind_of(&marked).is_some());
            let plain = crate::note_rules::redact(&text, "$e:x").expect("the message is found");
            let done = crate::note_rules::redact(&marked, "$e:x").expect("also behind the mark");
            assert_eq!(done, format!("\u{feff}{plain}"), "the same change, the mark kept, once");
            assert!(!done.contains("hunter2"));
            assert_eq!(crate::note_rules::redact(&done, "$e:x"), None, "a second time changes nothing");
            // a note in use: the same, and a text without a mark gets none
            let kept = follow::redact_keeping(&marked, "$e:x").expect("kept too");
            assert!(kept.starts_with('\u{feff}') && !kept[3..].starts_with('\u{feff}') && !outside_blocks(&kept).contains("hunter2"), "{kept}");
            assert!(!follow::redact_keeping(&text, "$e:x").expect("changed").starts_with('\u{feff}'));
            assert_eq!(follow::redact_keeping(&marked, "$other:x"), None);
        }
    }
}
