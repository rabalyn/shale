//! Puts the parts of a room list together (EXT-309). A chat add-on sends a list that does not fit in one line as `chat/rooms` notifications with a
//! `part` (the first one resets the list, the others add to it); what the host does with a list, the chat inbox and the index of the add-on, must see it
//! **whole or not at all**, because a list that is only partly there would make the rooms of the other parts look gone. So the parts are gathered in one
//! place, [`RoomsParts::feed`], before both users get what the host drained: a gathered list is **one** `ChatRooms { reset: true, part: None }` at the place of
//! its last part, and everything else passes in its order. Until the last part is there, the old list stays as it is, in the window and in the index.
//!
//! A part that is missing, out of order or of another count, a gathered list that grows past [`MAX_LIST_ROOMS`], and a list that begins before the old one
//! is complete, throw the unfinished list away; the old list stays. A new list that simply replaces an unfinished one needs no words; the rest is told
//! once for each account (a `chat/update` error, as the add-on's own would be), until a complete list arrives. A room upsert for the account that comes
//! between the parts is passed on at once and **again after the gathered list**, which is older than it. The add-on that stops or starts again drops
//! its unfinished parts (the new process sends its list again).

use crate::extension::check::Incoming;
use shale_source_protocol::{ChatNotice, ChatNotification, ChatRoom, ChatRooms, MAX_LIST_ROOMS};
use std::collections::{HashMap, HashSet};

/// The words the person reads when a list did not arrive whole.
const NOT_WHOLE: &str = "The room list did not arrive whole, so the rooms shown may be out of date.";

/// The parts of one account's list that are there.
struct Gather {
    of: u32,
    next: u32,
    rooms: Vec<ChatRoom>,
    /// The upserts that came between the parts, for after the list.
    held: Vec<ChatRooms>,
    held_rooms: usize,
}

impl Gather {
    fn new(of: u32) -> Gather {
        Gather { of, next: 0, rooms: Vec::new(), held: Vec::new(), held_rooms: 0 }
    }

    /// Takes the rooms of the next part; false when the list would pass the bound.
    fn add(&mut self, rooms: Vec<ChatRoom>) -> bool {
        if self.rooms.len() + self.held_rooms + rooms.len() > MAX_LIST_ROOMS {
            return false;
        }
        self.rooms.extend(rooms);
        self.next += 1;
        true
    }

    /// Keeps an upsert for after the list; false when it would pass the bound.
    fn hold(&mut self, upsert: &ChatRooms) -> bool {
        if self.rooms.len() + self.held_rooms + upsert.rooms.len() > MAX_LIST_ROOMS {
            return false;
        }
        self.held_rooms += upsert.rooms.len();
        self.held.push(upsert.clone());
        true
    }
}

/// The gathering of the room lists of one add-on, by account; one per wired add-on, fed every frame with what the host drained.
#[derive(Default)]
pub struct RoomsParts {
    gathering: HashMap<String, Gather>,
    /// The accounts whose unfinished list was told: told once, until a complete list arrives.
    told: HashSet<String>,
    /// The start of the add-on the parts come from (`Host::starts`): a new one drops what was gathered.
    starts: u64,
}

impl RoomsParts {
    /// What the host drained, with every gathered list as one message at its last part. `starts` is `Host::starts()`.
    ///
    /// `lost` are the accounts a room list message was dropped for (`Host::take_dropped_rooms`: refused by the checks, or the queue was full): their unfinished list
    /// is thrown away, the old list stays, and the person is told once, by the same [`RoomsParts::fail`] as for a missing part. They are taken after the drained
    /// messages; when a whole list of the account was completed in this same drain, the words are still true enough ("may be out of date"), and no order between the two
    /// is kept on purpose.
    pub fn feed(&mut self, starts: u64, incoming: Vec<Incoming>, lost: impl IntoIterator<Item = String>) -> Vec<Incoming> {
        if starts != self.starts {
            self.starts = starts;
            self.clear();
        }
        let mut out = Vec::with_capacity(incoming.len());
        for item in incoming {
            match item {
                Incoming::ChatRooms(rooms) => self.rooms(rooms, &mut out),
                other => out.push(other),
            }
        }
        for account in lost {
            self.fail(&account, &mut out);
        }
        out
    }

    /// The add-on is gone: the unfinished lists go with it, with no words (a new process sends its list again).
    pub fn clear(&mut self) {
        self.gathering.clear();
    }

    fn rooms(&mut self, rooms: ChatRooms, out: &mut Vec<Incoming>) {
        let account = rooms.account.clone();
        match rooms.part {
            // a whole list: it replaces an unfinished one, and a failure told before is over
            None if rooms.reset => {
                self.gathering.remove(&account);
                self.told.remove(&account);
                out.push(Incoming::ChatRooms(rooms));
            }
            // an upsert: applied now, and again after the list that is being gathered, which is older than it
            None => {
                let kept = self.gathering.get_mut(&account).is_none_or(|g| g.hold(&rooms));
                out.push(Incoming::ChatRooms(rooms));
                if !kept {
                    self.fail(&account, out);
                }
            }
            Some(part) if part.index == 0 && rooms.reset => {
                // a new list that begins before the old one is complete: the old one is replaced, with no words
                let mut gather = Gather::new(part.of);
                if gather.add(rooms.rooms) {
                    self.gathering.insert(account, gather);
                } else {
                    self.fail(&account, out);
                }
            }
            Some(part) => {
                let in_order = !rooms.reset && self.gathering.get(&account).is_some_and(|g| g.of == part.of && g.next == part.index);
                let added = in_order && self.gathering.get_mut(&account).is_some_and(|g| g.add(rooms.rooms));
                if !added {
                    self.fail(&account, out);
                } else if self.gathering.get(&account).is_some_and(|g| g.next == g.of) {
                    self.finish(account, out);
                }
            }
        }
    }

    /// The last part is there: the list, then the upserts that came between the parts.
    fn finish(&mut self, account: String, out: &mut Vec<Incoming>) {
        let Some(gather) = self.gathering.remove(&account) else { return };
        self.told.remove(&account);
        out.push(Incoming::ChatRooms(ChatRooms { account, reset: true, rooms: gather.rooms, part: None }));
        out.extend(gather.held.into_iter().map(Incoming::ChatRooms));
    }

    /// The unfinished list is thrown away and the old list stays; the person is told once.
    fn fail(&mut self, account: &str, out: &mut Vec<Incoming>) {
        self.gathering.remove(account);
        if self.told.insert(account.to_string()) {
            out.push(Incoming::Chat(ChatNotification { account: account.to_string(), notice: ChatNotice::Error { message: NOT_WHOLE.to_string() }, connection: None, send_id: None }));
        }
    }
}
