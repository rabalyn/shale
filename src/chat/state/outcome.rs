//! What became of the messages, edits and files given to a source (CHAT-509, CHAT-510, CHAT-528, CHAT-533, CHAT-565): the notice of this connection confirms or refuses, a
//! notice of an earlier one (`ChatUpdate::Earlier`, #1532) confirms nothing, and a request that the add-on did not answer (`ChatUpdate::Unanswered`, #1541, EXT-325) is **in
//! doubt**: the text goes back to its box, the entry stays "may have been sent", and the person is never told "not sent".

use super::undelivered::MAY_HAVE_BEEN_SENT;
use super::*;
use crate::chat::composer::BoxRef;
use crate::chat::undelivered::Fate;

/// What a refusal that came late from an earlier connection says when its text is not given back (#1532): the window holds no such message as given to it, so the text is
/// in its box already or waits in the list of messages that wait (CHAT-575).
const LATE_REFUSAL: &str = "An earlier message was not sent. Its text is in its box or in the list of messages that wait.";

/// The same for an earlier message that the add-on did not answer for (#1541): it may have been sent, and nothing is said of its text but where it is.
const LATE_UNANSWERED: &str = "An earlier message may have been sent after all: look in the room before you write it again.";

/// A reason ends with a full stop before the next sentence.
fn sentence(why: &str) -> String {
    let why = why.trim_end();
    if why.ends_with(['.', '!', '?']) {
        why.to_string()
    } else {
        format!("{why}.")
    }
}

/// How a failure came: from an earlier connection (it touches no count and only a frozen entry), and whether it is certain (refused) or in doubt (unanswered).
#[derive(Clone)]
pub(super) struct How {
    pub(super) earlier: bool,
    pub(super) fate: Fate,
    /// the ID the notice came with: it names its entry for certain (EXT-414)
    pub(super) send_id: Option<String>,
}

/// What a message that comes back is: put back as a new message, a reply with its strip, or an edit.
enum Kind {
    Plain,
    Reply(String),
    Edit(String),
}

impl ChatState {
    /// What became of a message, an edit or a file given to the source of the account at place `n`: the notice of **this** connection confirms it (the count of the close and the
    /// file of the kept messages) or returns its text to its box with the reason. A notice of an **earlier** connection ([`ChatUpdate::Earlier`], #1532) confirms nothing and never
    /// touches the count or an entry of this one: a late failure returns its text only when the window still holds that message as given to an earlier connection
    /// (`Undelivered::refused_earlier`); with none the text is already in its box or waits (CHAT-575), and only the words are shown. An **unanswered** one
    /// ([`ChatUpdate::Unanswered`], #1541) is treated the same way but is in doubt: see the module. Nothing else is ever wrapped; if it were, it is ignored.
    /// `ChatUpdate::ConnectionOver` freezes the entries as a swap does and keeps the count of what the source still holds.
    pub(super) fn outcome(&mut self, n: usize, u: ChatUpdate) {
        if let ChatUpdate::ConnectionOver { held_messages, held_files } = u {
            // the connection is over (#1532): what was handed over to it is in doubt, as when the source is replaced; what the source still holds is waited for
            let a = &mut self.accounts[n];
            a.in_flight = a.in_flight.min(held_messages + held_files);
            let account = a.entry.id.clone();
            // (what was frozen with an ID waits for the add-on's own answer, EXT-414; without one it stays in the file as before)
            let frozen = self.undelivered.connection_over(&account, held_messages);
            self.unconfirmed_start(&account, &frozen);
            self.unconfirmed_files_over(&account, held_files);
            return;
        }
        // (`Earlier`, `Unanswered` and the ID are opened in one place, so nothing here depends on how they are nested)
        let crate::chat::OpenedOutcome { earlier, unanswered, send_id, update: u } = u.open_outcome();
        let how = How { earlier, fate: if unanswered { Fate::Unanswered } else { Fate::Refused }, send_id: send_id.clone() };
        let a = &mut self.accounts[n];
        if !earlier && matches!(u, ChatUpdate::Queued { .. } | ChatUpdate::FileQueued { .. } | ChatUpdate::FileNotSent { .. } | ChatUpdate::EditNotSent { .. } | ChatUpdate::NotSentIn { .. } | ChatUpdate::NotSent { .. }) {
            a.in_flight = a.in_flight.saturating_sub(1);
        }
        let account = a.entry.id.clone();
        if let Some(id) = send_id.as_deref() {
            if self.outcome_by_id(n, &how, id, &u) {
                return;
            }
        } else {
            // (a file that an add-on without `chat-stored` confirmed or refused is settled: it must not be checked and told as in doubt after a later stop; an earlier
            // connection's confirmation confirms nothing)
            match &u {
                ChatUpdate::FileQueued { room, name } if !earlier => self.unconfirmed.bare_file_outcome(&account, room, name, false),
                ChatUpdate::FileNotSent { room, name, .. } => self.unconfirmed.bare_file_outcome(&account, room, name, earlier),
                _ => {}
            }
        }
        // (a message that a notice without an ID takes out of the handed over entries is not waited for any more, so its wait ends with it)
        let before = send_id.is_none().then(|| self.undelivered.unconfirmed_ids(&account));
        self.outcome_of(n, how, &account, u);
        if let Some(before) = before {
            let after = self.undelivered.unconfirmed_ids(&account);
            for id in before.iter().filter(|id| !after.contains(id)) {
                self.unconfirmed.remove(id);
            }
        }
    }

    /// The path of an outcome by its kind: see `outcome`.
    fn outcome_of(&mut self, n: usize, how: How, account: &str, u: ChatUpdate) {
        let earlier = how.earlier;
        match u {
            ChatUpdate::Queued { room } if !earlier => self.undelivered.queued(account, &room),
            ChatUpdate::FileNotSent { room, name, why } => self.file_failed(n, how, &room, &name, &why),
            // an edit the SDK did not take: back in the box, in edit mode (CHAT-533)
            ChatUpdate::EditNotSent { timeline, item, message, why } => self.message_failed(n, how, timeline, Kind::Edit(item), message, &why),
            // a reply or a message of a thread's box that the send queue could not take: back in its box, with its strip
            ChatUpdate::NotSentIn { timeline, reply, message, why } => self.message_failed(n, how, timeline, reply.map_or(Kind::Plain, Kind::Reply), message, &why),
            // a message the send queue could not take: back in its box, with the reason (CHAT-509, CHAT-510)
            ChatUpdate::NotSent { room, message, why } => self.message_failed(n, how, TimelineId::room(&room), Kind::Plain, message, &why),
            // a confirmation (a file's, a message's) only counted above; an earlier connection's confirms nothing; anything else is not an outcome
            _ => {}
        }
    }

    /// A notice that came with the ID of its message, edit or file (EXT-414): it is about exactly that entry, also when it is late (`Earlier`). True when it is settled here.
    /// Stored (`Queued`, `FileQueued`) takes the entry out of the file, writes, and then lets the add-on forget the ID. An outcome that is **in doubt** (`Unanswered`) starts the wait
    /// for the add-on's own answer (nothing is said yet). A refusal that is certain ends a wait and goes on to the path of a refusal (false is returned). An ID that is none of
    /// ours confirms nothing: it is never counted by room or text.
    fn outcome_by_id(&mut self, n: usize, how: &How, id: &str, u: &ChatUpdate) -> bool {
        let account = self.accounts[n].entry.id.clone();
        let known = self.undelivered.with_id(id).is_some() || self.unconfirmed.knows_file(id) || self.unconfirmed.waits(id);
        let confirmation = matches!(u, ChatUpdate::Queued { .. } | ChatUpdate::FileQueued { .. });
        if !known {
            // (a confirmation of nothing we hold counts for nothing; a refusal still gives its text back, as before)
            return confirmation;
        }
        match u {
            ChatUpdate::FileQueued { room, name } => {
                self.unconfirmed.file_done(Some(id), &account, room, name);
                self.confirm_id(&account, id);
                true
            }
            ChatUpdate::Queued { .. } => {
                self.confirm_id(&account, id);
                true
            }
            ChatUpdate::FileNotSent { room, name, .. } if how.fate == Fate::Unanswered => {
                // (as `file_failed`: an earlier connection's failure could hit the upload of this one that has the same name)
                if !how.earlier {
                    self.files.not_sent(&account, room, name);
                }
                self.unconfirmed_wait_for(n, id, room, None, Some(name));
                true
            }
            ChatUpdate::NotSent { room, .. } | ChatUpdate::NotSentIn { timeline: TimelineId { room, .. }, .. } | ChatUpdate::EditNotSent { timeline: TimelineId { room, .. }, .. } if how.fate == Fate::Unanswered => {
                let thread = match u {
                    ChatUpdate::NotSentIn { timeline, .. } | ChatUpdate::EditNotSent { timeline, .. } => timeline.thread.clone(),
                    _ => None,
                };
                self.unconfirmed_wait_for(n, id, room, thread, None);
                true
            }
            // a refusal that is certain: nothing was stored, the wait (if any) ends and the text goes back as for any refusal
            _ => {
                self.unconfirmed.remove(id);
                if let ChatUpdate::FileNotSent { room, name, .. } = u {
                    self.unconfirmed.file_done(Some(id), &account, room, name);
                }
                false
            }
        }
    }

    /// The name of a room as the notice of the start gives it.
    fn room_words(&self, n: usize, room: &str) -> String {
        let a = &self.accounts[n];
        a.rooms.get(room).map_or_else(|| format!("a room of {}", a.entry.user_id), |r| r.name.clone())
    }

    /// A file the source could not take (CHAT-528, CHAT-529), or did not answer for: its upload row ends as it did, unless the failure is an earlier connection's, which could
    /// hit the upload of this one that has the same name; the person is told in words (never "not sent" for an unanswered one).
    pub(super) fn file_failed(&mut self, n: usize, how: How, room: &str, name: &str, why: &str) {
        let (account, user) = (self.accounts[n].entry.id.clone(), self.accounts[n].entry.user_id.clone());
        if !how.earlier {
            self.files.not_sent(&account, room, name);
        }
        self.messages.push(match how.fate {
            Fate::Refused => format!("{user}: {name} was not sent: {why}"),
            Fate::Unanswered => format!("{user}: The add-on stopped before it answered about the file {name} for {}. {MAY_HAVE_BEEN_SENT}", self.room_words(n, room)),
        });
    }

    /// The words of a message that the add-on did not answer for and whose entry now waits unplaced (#1541): placing it says which of the two happened (a free box, or an offer).
    pub(super) fn unanswered_told(&mut self, n: usize, what: &str, room: &str) {
        let user = self.accounts[n].entry.user_id.clone();
        let room = self.room_words(n, room);
        let to = if what == "edit" { "in" } else { "to" };
        self.restore_undelivered();
        let words = if self.undelivered.restored.last().is_some_and(|r| r.offered) { "Its text was not put in the box, because something else was in it: it is offered above the box." } else { "Its text is back in the box of that room." };
        self.messages.push(format!("{user}: The add-on stopped before it answered your {what} {to} {room}. {MAY_HAVE_BEEN_SENT} {words}"));
    }

    /// A message, reply, thread message or edit the source gave back. A **refusal** (certain) puts its text back into the box it came from, in front of what is typed there; an
    /// **unanswered** one (in doubt, #1541) goes to the list of messages that came back, unplaced, and `restore_undelivered` puts its text into the box only when the box is
    /// free and marks it, else offers it above the box: nothing typed is ever touched. For an earlier connection's failure this holds only when the window still has the message
    /// as handed over to it (a frozen entry); with none the text is already in its box or waits, and only the words are shown.
    fn message_failed(&mut self, n: usize, how: How, timeline: TimelineId, kind: Kind, message: Outgoing, why: &str) {
        let (account, user) = (self.accounts[n].entry.id.clone(), self.accounts[n].entry.user_id.clone());
        let by_id = how.send_id.as_deref().filter(|id| self.undelivered.with_id(id).is_some());
        let back = if let Some(id) = by_id {
            // (found by its ID, exactly: a late refusal too, and never an entry of the same text)
            self.undelivered.refused_id(id, how.fate)
        } else if how.earlier {
            self.undelivered.refused_earlier(&account, &timeline.room, &message.body, how.fate)
        } else {
            let found = self.undelivered.refused(&account, &timeline.room, &message.body, how.fate);
            found || how.fate == Fate::Refused
        };
        if !back {
            self.messages.push(match how.fate {
                Fate::Refused => format!("{user}: {} {LATE_REFUSAL}", sentence(why)),
                Fate::Unanswered => format!("{user}: {LATE_UNANSWERED}"),
            });
            return;
        }
        let what = if matches!(kind, Kind::Edit(_)) { "edit" } else { "message" };
        if how.fate == Fate::Unanswered {
            self.unanswered_told(n, what, &timeline.room);
            return;
        }
        // (back in the box it came from: the room's, or the thread's panel, #871)
        let b = BoxRef { chat: ChatRef { account, room: timeline.room.clone() }, thread: timeline.thread.clone() };
        match kind {
            Kind::Edit(item) => self.composer.put_back_edit(&b, super::super::composer::edit::EditOf { event: item, original: String::new() }, &message.body),
            Kind::Reply(id) => {
                let of = answered_message(self.accounts[n].timelines.get(&timeline), id);
                self.composer.put_back_reply(&b, of, &message.body);
            }
            Kind::Plain => self.composer.put_back(&b, &message.body),
        }
        self.messages.push(format!("{user}: {} Your {what} is back in the box.", sentence(why)));
    }
}

#[cfg(test)]
mod tests {
    use super::sentence;

    // spec: CHAT-565, CHAT-509, #1541
    #[test]
    fn chat_509_a_reason_gets_a_full_stop_before_the_next_sentence_and_one_that_has_a_stop_keeps_it() {
        // To fail: return `why` unchanged from `sentence`.
        assert_eq!(sentence("The room is gone"), "The room is gone.");
        assert_eq!(sentence("The room is gone. "), "The room is gone.");
        assert_eq!((sentence("Really?"), sentence("No!")), ("Really?".to_string(), "No!".to_string()));
    }
}
