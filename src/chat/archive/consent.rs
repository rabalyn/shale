//! The consent to store decrypted chats as plain notes (CHAT-400, CHAT-401, CHAT-152): the same
//! typed, one-time consent that mail asks for before it stores decrypted mail (MAIL-180, ADR-0011),
//! given for each account. The sentence is the same as mail's ([`crate::config::CONSENT_PHRASE`]);
//! the date it was typed is kept with the account in the settings file. Nothing is written to the
//! vault by the archive without it, and withdrawing it stops the automatic archive at once.

use super::AutoRoom;
use crate::chat::ChatAccountEntry;
use crate::config::CONSENT_PHRASE;

/// The sentence a person types.
pub fn phrase() -> &'static str {
    CONSENT_PHRASE
}

/// Did the person give the consent for this account?
pub fn given(e: &ChatAccountEntry) -> bool {
    e.archive_consent.is_some()
}

/// Is what was typed the sentence, exactly (case, spaces and all)?
pub fn typed_ok(typed: &str) -> bool {
    typed == CONSENT_PHRASE
}

/// Give the consent when `typed` is the sentence: it is kept with the date. False: nothing changed.
pub fn give(e: &mut ChatAccountEntry, typed: &str, now: i64) -> bool {
    if !typed_ok(typed) {
        return false;
    }
    e.archive_consent = Some(crate::mail::ui::full_date(now));
    true
}

/// Withdraw the consent: the automatic archive of the account stops and its rooms are forgotten
/// (switching a room on again asks for the consent again); notes that were written stay (CHAT-401).
pub fn withdraw(e: &mut ChatAccountEntry) {
    e.archive_consent = None;
    e.auto_archive.clear();
}

/// The messages of the room from this time on are archived, when the room is switched on.
pub fn auto_since(e: &ChatAccountEntry, room: &str) -> Option<i64> {
    e.auto_archive.iter().find(|r| r.room == room).map(|r| r.since)
}

/// Switch the automatic archive of a room on or off. Only with the consent; switched on, the
/// archive starts at the beginning of the month of `now` (CHAT-409). True when it changed.
pub fn set_auto(e: &mut ChatAccountEntry, room: &str, on: bool, now: i64) -> bool {
    let is = auto_since(e, room).is_some();
    match (on, is) {
        (true, false) if given(e) => {
            e.auto_archive.push(AutoRoom { room: room.into(), since: month_start(now), attachments: None });
            true
        }
        (false, true) => {
            e.auto_archive.retain(|r| r.room != room);
            true
        }
        _ => false,
    }
}

/// The room's own setting for saving attachments (CHAT-461): None as the account, or when the room is not archived.
pub fn attachments_override(e: &ChatAccountEntry, room: &str) -> Option<bool> {
    e.auto_archive.iter().find(|r| r.room == room).and_then(|r| r.attachments)
}

/// Does the room's automatic archive save attachments: its own setting, else the account's (`account`, CHAT-420).
pub fn attachments(e: &ChatAccountEntry, room: &str, account: bool) -> bool {
    attachments_override(e, room).unwrap_or(account)
}

/// Set the room's own setting for attachments (None: as the account). Only for a room that is archived
/// automatically (the setting is kept with it). True when it changed.
pub fn set_attachments(e: &mut ChatAccountEntry, room: &str, value: Option<bool>) -> bool {
    match e.auto_archive.iter_mut().find(|r| r.room == room) {
        Some(r) if r.attachments != value => {
            r.attachments = value;
            true
        }
        _ => false,
    }
}

/// The first moment (unix seconds) of the local month that `ts` is in.
pub fn month_start(ts: i64) -> i64 {
    use crate::calendar::time as t;
    let (y, m, _) = t::civil_from_days(t::utc_to_local(ts).0);
    t::local_to_utc(t::days_from_civil(y, m, 1), 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::archive::render::tests::BASE;

    fn entry() -> ChatAccountEntry {
        crate::chat::fake::entry()
    }

    // spec: CHAT-400
    #[test]
    fn the_consent_is_the_sentence_of_mail_typed_exactly_and_kept_with_its_date() {
        let mut e = entry();
        assert!(!given(&e));
        assert_eq!(phrase(), "I agree to decrypted local storage", "the one sentence of mail (MAIL-180)");
        for wrong in ["", "i agree to decrypted local storage", " I agree to decrypted local storage", "I agree to decrypted local storage.", "I agree"] {
            assert!(!give(&mut e, wrong, BASE), "{wrong:?}");
            assert!(!given(&e));
        }
        assert!(give(&mut e, phrase(), BASE));
        assert!(given(&e));
        assert!(e.archive_consent.as_deref().is_some_and(|d| d.len() == 16 && d.starts_with("20")), "{:?}", e.archive_consent);
        // kept in the settings file with the account, and an old file has none
        let back: ChatAccountEntry = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(back, e);
        assert!(!serde_json::to_string(&entry()).unwrap().contains("archive"), "nothing is written for an account without it");
    }

    // spec: CHAT-401
    #[test]
    fn a_room_is_switched_on_only_with_the_consent_and_withdrawing_it_stops_all_of_them() {
        let mut e = entry();
        assert!(!set_auto(&mut e, "!dev", true, BASE), "no consent: not switched on");
        assert!(e.auto_archive.is_empty());
        assert!(give(&mut e, phrase(), BASE));
        assert!(set_auto(&mut e, "!dev", true, BASE));
        assert!(!set_auto(&mut e, "!dev", true, BASE), "once");
        assert!(set_auto(&mut e, "!design", true, BASE));
        assert_eq!(auto_since(&e, "!dev"), Some(month_start(BASE)));
        assert!(set_auto(&mut e, "!design", false, BASE));
        assert!(!set_auto(&mut e, "!design", false, BASE));
        assert_eq!(e.auto_archive.len(), 1);
        withdraw(&mut e);
        assert!(!given(&e) && e.auto_archive.is_empty());
        assert!(!set_auto(&mut e, "!dev", true, BASE), "asks again");
    }

    // spec: CHAT-461
    #[test]
    fn a_room_has_its_own_say_on_attachments_kept_with_it_and_an_old_file_means_as_the_account() {
        let mut e = entry();
        assert!(give(&mut e, phrase(), BASE));
        assert!(!set_attachments(&mut e, "!dev", Some(false)), "a room that is not archived keeps nothing");
        assert!(set_auto(&mut e, "!dev", true, BASE));
        // as the account: the account's setting decides
        assert_eq!(attachments_override(&e, "!dev"), None);
        assert!(attachments(&e, "!dev", true) && !attachments(&e, "!dev", false));
        // its own say wins over the account, either way
        assert!(set_attachments(&mut e, "!dev", Some(false)));
        assert!(!set_attachments(&mut e, "!dev", Some(false)), "no change");
        assert!(!attachments(&e, "!dev", true));
        assert!(set_attachments(&mut e, "!dev", Some(true)));
        assert!(attachments(&e, "!dev", false));
        // kept in the settings file with the room
        let back: ChatAccountEntry = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
        assert_eq!(attachments_override(&back, "!dev"), Some(true));
        assert!(set_attachments(&mut e, "!dev", None));
        assert!(!serde_json::to_string(&e).unwrap().contains("attachments"), "as the account writes nothing");
        // stopping the room drops it: switched on again, the room starts as the account
        assert!(set_attachments(&mut e, "!dev", Some(false)) && set_auto(&mut e, "!dev", false, BASE));
        assert!(set_auto(&mut e, "!dev", true, BASE));
        assert_eq!(attachments_override(&e, "!dev"), None);
        // a settings file from before has no such field
        let r: AutoRoom = serde_json::from_str(r#"{"room":"!dev","since":5}"#).unwrap();
        assert_eq!(r.attachments, None);
    }

    // spec: CHAT-409
    #[test]
    fn a_month_starts_on_its_first_day_in_local_time() {
        let start = month_start(BASE);
        assert!(start <= BASE && BASE - start < 31 * 86_400);
        assert_eq!(crate::import::local_stamp(start, false)[7..], *"-01 00:00");
        assert_eq!(month_start(start), start);
        assert!(month_start(start - 1) < start);
    }
}
