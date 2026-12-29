//! The words of the one-time new search of the history (CHAT-576, #1483): the question, the result and the line of the settings. **Numbers, names of notes and the time of a message,
//! never a text, a sender's words, an event id or a block id.** The user guide says the same things.

use super::earlier::Found;
use super::earlier_state::{Phase, State};
use super::report::Remain;

pub const TITLE: &str = "Clean the history of messages deleted earlier?";
pub const YES: &str = "Clean the history";
pub const NOT_NOW: &str = "Not now";
pub const SEARCH_AGAIN: &str = "Search again and ask";

/// What the settings call the search.
const NAME: &str = "The one-time search of the history for chat messages that were deleted earlier";

/// How many remains the question names; the rest is counted.
const SHOWN: usize = 3;

/// What was counted and not changed, in a few words (the lasting report lists them all); None when nothing was.
pub fn counted(remains: &[Remain]) -> Option<String> {
    if remains.is_empty() {
        return None;
    }
    let shown: Vec<String> = remains.iter().take(SHOWN).map(Remain::words).collect();
    let more = remains.len().saturating_sub(SHOWN);
    let tail = if more > 0 { format!(" (and {more} more)") } else { String::new() };
    Some(format!("Counted and not changed: {}{tail}", shown.join("; ")))
}

/// The paragraphs of the question (CHAT-576): what was found, what a yes does, what the list is for, what was left out, what is not covered. The list of notes with the time of each message
/// is `Found::messages`, shown below them.
pub fn question(f: &Found) -> Vec<String> {
    let mut out = vec![
        format!(
            "{} deleted chat message(s) in {} note(s) of this vault still have their text in older versions: in {} commit(s) of the history ({} version(s) of notes). The list below names the notes and the day and time of each message; it never shows a text.",
            f.messages.len(),
            f.notes,
            f.commits,
            f.versions
        ),
        "A yes replaces the text of these messages with “Message deleted” in every older version, then removes the old versions from the repository, so that no object holds it. The notes as they are now, and what you wrote below those messages, are not changed. Nothing is changed before you say yes, and only what is in the list is cleaned (these messages, and the quotes of them in the notes listed as quotes): if the history changed meanwhile, Shale asks again.".to_string(),
        "Look at the list. A vault that is synced or shared can hold a note whose “Message deleted” did not come from you (anybody who can write a note, or a sender, can put that text there), and Shale cannot tell. Only these messages and their quotes are cleaned, and nothing else.".to_string(),
    ];
    if !f.quoting.is_empty() {
        out.push(format!("{} other chat note(s) quote these messages: the quoted text goes from those quotes too (their names are listed below as quotes).", f.quoting.len()));
    }
    if f.typed > 0 {
        out.push(format!("{} message(s) that look deleted were left out: the note says that a person typed that text (the entry of a message that Shale deleted is not in its check line any more).", f.typed));
    }
    if f.unread > 0 {
        out.push(format!("{} note(s) could not be read and were not searched.", f.unread));
    }
    out.extend(counted(&f.remains));
    out.push(
        "The files that belonged to these messages are not known any more: none is removed. If the vault is synced, a second question comes after this one, because the synced history is rewritten and pushed only with its own consent."
            .to_string(),
    );
    out
}

/// What is said when a search ran to its end and there is nothing to clean; None for a vault without a saved chat note (nothing to say).
pub fn nothing(f: &Found) -> Option<String> {
    if f.chat_notes == 0 {
        return None;
    }
    let typed = if f.typed > 0 { format!(" {} message(s) that look deleted were left out because their note says that a person typed that text.", f.typed) } else { String::new() };
    let unread = if f.unread > 0 { format!(" {} note(s) could not be read.", f.unread) } else { String::new() };
    let counted = counted(&f.remains).map(|c| format!(" {c}.")).unwrap_or_default();
    let first = if f.marks == 0 {
        format!("Looked at {} chat note(s) of this vault: none holds a message that was deleted earlier, so there is nothing to clean.", f.chat_notes)
    } else {
        format!("Looked through {} version(s) of notes for {} deleted message(s): nothing to clean.", f.looked, f.marks)
    };
    Some(format!("{first}{typed}{unread}{counted}"))
}

/// What is said once the history is cleaned.
pub fn cleaned(f: &Found, pushed: bool) -> String {
    let after = if pushed { " The synced history was rewritten and pushed; your other devices follow when they sync." } else { "" };
    format!("Looked through {} version(s) of notes and took {} deleted message(s) of {} note(s) out of {} version(s) in {} commit(s).{after}", f.looked, f.messages.len(), f.notes, f.versions, f.commits)
}

/// What is said when the messages are in the synced history and rewriting it is off: nothing of it was changed.
pub fn held_back(f: &Found, commits: usize) -> String {
    format!("{commits} commit(s) of the synced history hold the text of {} deleted message(s) of {} note(s); rewriting the synced history is off, so nothing of it was changed. Turn it on in Settings → Add-ons → Matrix → Deleted messages and search again to be asked.", f.messages.len(), f.notes)
}

/// The line of the settings for the state of the search; None while there is nothing to say.
pub fn settings(s: &State) -> Option<String> {
    let found = format!("{} message(s) in {} note(s), in {} commit(s)", s.messages, s.notes, s.commits);
    let line = match s.phase {
        Phase::NotFinished => return None,
        Phase::NothingFound => format!("{NAME} found nothing to clean (it looked through {} version(s) of notes).", s.looked),
        Phase::Waiting => format!("{NAME} found {found} that still have their text in older versions. The question waits for your answer."),
        Phase::NotNow => format!("{NAME} found {found} that still have their text in older versions. You said “Not now”: nothing was changed."),
        Phase::HeldBack => format!("{NAME} found {found} in the synced history. Rewriting the synced history is off, so nothing was changed."),
        Phase::Done => format!("{NAME} is done: it cleaned {found} (it looked through {} version(s) of notes).", s.looked),
    };
    let unread = if s.unread > 0 { format!(" {} note(s) could not be read and were not searched.", s.unread) } else { String::new() };
    Some(format!("{line}{unread}"))
}

/// Does the settings line come with the button that searches again and asks? For every state but "not finished": a later sync can bring such messages in, and the search changes nothing.
pub fn can_search_again(s: &State) -> bool {
    s.phase != Phase::NotFinished
}

#[cfg(test)]
mod tests {
    use super::super::report::Reason;
    use super::*;

    fn found() -> Found {
        Found {
            messages: vec![("Chat/ada-x/Dev/2026/11/Dev 2026-11-27.md".into(), "2026-11-27 09:13".into()), ("Chat/ada-x/Dev/2026/11/Dev 2026-11-27.md".into(), "2026-11-27 09:20".into())],
            notes: 1,
            commits: 4,
            versions: 3,
            looked: 25,
            marks: 6,
            typed: 2,
            unread: 1,
            chat_notes: 9,
            remains: vec![Remain { note: "Old.md".into(), versions: 1, reason: Reason::Undecodable }],
            ..Default::default()
        }
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_the_question_names_the_numbers_what_a_yes_does_the_marks_of_others_what_was_left_out_and_what_is_not_covered_and_never_a_text() {
        // the break: in `question` leave out the sentence about a mark that did not come from the person, the paragraph of what was left out, or the one about files
        let text = question(&found()).join("\n");
        for part in [
            "2 deleted chat message(s) in 1 note(s)",
            "4 commit(s)",
            "3 version(s)",
            "never shows a text",
            "did not come from you",
            "2 message(s) that look deleted were left out",
            "1 note(s) could not be read",
            "Counted and not changed",
            "The files that belonged to these messages are not known any more",
            "second question",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(text.contains("replaces the text of these messages with “Message deleted” in every older version") && text.contains("Nothing is changed before you say yes"));
        assert!(!text.contains("other chat note(s) quote"), "no quote, no sentence");
        let quoted = question(&Found { quoting: vec!["Reply.md".into()], ..found() }).join("\n");
        assert!(quoted.contains("1 other chat note(s) quote these messages") && quoted.contains("quoted text goes from those quotes too"), "{quoted}");
        let plain = Found { typed: 0, unread: 0, remains: vec![], ..found() };
        let text = question(&plain).join("\n");
        assert!(!text.contains("look deleted") && !text.contains("could not be read") && !text.contains("Counted"));
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_the_results_are_said_with_numbers_also_when_nothing_was_found_and_a_vault_without_a_chat_note_says_nothing() {
        // the break: in `nothing` return None for a search that found nothing, or leave out the numbers of the versions looked through
        let n = nothing(&Found { marks: 6, looked: 25, chat_notes: 9, typed: 2, ..Default::default() }).unwrap();
        assert!(n.contains("25 version(s)") && n.contains("6 deleted message(s)") && n.contains("nothing to clean") && n.contains("2 message(s) that look deleted were left out"), "{n}");
        let none = nothing(&Found { chat_notes: 3, ..Default::default() }).unwrap();
        assert!(none.contains("3 chat note(s)") && none.contains("nothing to clean"), "{none}");
        assert_eq!(nothing(&Found::default()), None, "no saved chat note: nothing is said");
        let c = cleaned(&found(), false);
        assert!(c.contains("25 version(s)") && c.contains("2 deleted message(s) of 1 note(s)") && c.contains("3 version(s) in 4 commit(s)") && !c.contains("pushed"), "{c}");
        assert!(cleaned(&found(), true).contains("pushed"));
        let h = held_back(&found(), 4);
        assert!(h.contains("4 commit(s)") && h.contains("off") && h.contains("nothing of it was changed"), "{h}");
    }

    // spec: CHAT-576
    #[test]
    fn chat_576_the_line_of_the_settings_has_the_numbers_for_every_phase_and_the_button_for_every_phase_that_is_finished_or_waits() {
        // the break: in `can_search_again` refuse a finished phase, or in `settings` leave out the numbers of a phase or the notes that could not be read
        let s = |phase| State { phase, messages: 2, notes: 1, commits: 4, versions: 3, looked: 25, typed: 0, unread: 0, last_try: 0 };
        assert_eq!(settings(&s(Phase::NotFinished)), None);
        assert!(!can_search_again(&s(Phase::NotFinished)));
        let unread = settings(&State { unread: 3, ..s(Phase::NothingFound) }).unwrap();
        assert!(unread.contains("3 note(s) could not be read"), "{unread}");
        for (phase, word) in [(Phase::NothingFound, "found nothing to clean"), (Phase::Waiting, "waits for your answer"), (Phase::NotNow, "Not now"), (Phase::HeldBack, "is off"), (Phase::Done, "is done")] {
            let line = settings(&s(phase)).unwrap();
            assert!(line.contains(word) && (phase == Phase::NothingFound || line.contains("2 message(s) in 1 note(s), in 4 commit(s)")), "{phase:?}: {line}");
            assert!(can_search_again(&s(phase)), "{phase:?}");
        }
    }
}
