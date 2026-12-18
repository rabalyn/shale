//! The open actions built into Shale, registered under the addon id `shale` (EXT-047), and the typed
//! constructors (`Action::open_feed(feed)`) and accessors (`Action::as_open_feed`) of their payloads.

use super::{register, OpenDesc, OpenOp};
use crate::app::{Action, ShaleApp};
use crate::calendar::store::Occ;
use crate::chat::ChatRef;
use crate::mail::db::MessageSummary;
use crate::registry::{Key, Payload, Registry};
use crate::social::post_index::PostHit;
use crate::social::{FeedRef, Post};

/// The payload of `shale/feed_post`: the conversation of a post in a feed.
#[derive(Clone)]
pub struct FeedPost {
    pub feed: FeedRef,
    pub post: Post,
}

/// The payload of `shale/chat_room`: a room of the sidebar's Chat pane.
#[derive(Clone)]
pub struct ChatRoom {
    pub chat: ChatRef,
    pub new_tab: bool,
}

/// The payload of `shale/chat_message`: a message of a room, and the thread it is in.
#[derive(Clone)]
pub struct ChatMessage {
    pub chat: ChatRef,
    pub event: String,
    pub thread: Option<String>,
}

/// The payload of `shale/mail_folder`: a folder as the server spells it.
#[derive(Clone)]
pub struct MailFolder {
    pub account: String,
    pub folder: String,
}

/// The payload of `shale/forge_item`: the list of a repository with one of its items selected (none: the list alone).
#[derive(Clone)]
pub struct ForgeItem {
    pub r: crate::forge::ForgeRef,
    pub id: String,
}

fn entry(name: &str, run: fn(&mut ShaleApp, &Payload)) -> OpenDesc {
    OpenDesc { key: Key::core(name).expect("a built-in key is valid"), run }
}

/// The registry with the open actions built into Shale (the order is the one of the constants of [`OpenOp`]).
pub fn registry() -> Registry<OpenDesc> {
    let mut reg = Registry::new();
    let all = [
        // show a day (a day number) in the calendar: the sidebar's, else the big one (EDIT-108)
        entry("calendar_day", |app, p| {
            if let Some(day) = p.get::<i64>() {
                app.open_calendar_day(*day);
            }
        }),
        // show an event in the Calendar tab (opened when there is none), from the sidebar's Calendar pane (LAY-033)
        entry("calendar_event", |app, p| {
            if let Some(occ) = p.get::<Occ>() {
                app.open_calendar_event(occ.clone());
            }
        }),
        // open the conversation of a post of the sidebar's Feeds pane in a Feeds tab (opened when there is none, LAY-034)
        entry("feed_post", |app, p| {
            if let Some(FeedPost { feed, post }) = p.get::<FeedPost>() {
                app.open_feed_post(feed.clone(), post);
            }
        }),
        // show a feed in the tab that shows it, else in a new tab (a notification of a feed, NOTIF-044)
        entry("feed", |app, p| {
            if let Some(feed) = p.get::<FeedRef>() {
                app.open_feed_reusing_tab(feed.clone());
            }
        }),
        // open a post found by the search in its feed, in a new tab (SOC-035)
        entry("post", |app, p| {
            if let Some(hit) = p.get::<PostHit>() {
                app.open_post_hit(hit);
            }
        }),
        // open a room of the sidebar's Chat pane in a chat tab (CHAT-109)
        entry("chat_room", |app, p| {
            if let Some(ChatRoom { chat, new_tab }) = p.get::<ChatRoom>() {
                app.open_chat_room(chat.clone(), *new_tab);
            }
        }),
        // open a chat message found by the search: its room, scrolled to the message (a reply: its thread beside the room)
        // and highlighted (CHAT-419)
        entry("chat_message", |app, p| {
            if let Some(ChatMessage { chat, event, thread }) = p.get::<ChatMessage>() {
                app.open_chat_message(chat.clone(), event, thread.as_deref());
            }
        }),
        // open a mail found by the search in the mail view (NAV-025)
        entry("mail_message", |app, p| {
            if let Some(msg) = p.get::<MessageSummary>() {
                app.open_mail_hit(msg.clone());
            }
        }),
        // open a folder in the mail view, as the server spells it (NOTIF-043)
        entry("mail_folder", |app, p| {
            if let Some(MailFolder { account, folder }) = p.get::<MailFolder>() {
                app.open_mail_folder(account, folder);
            }
        }),
        // open an item that `g:` found or a chip names in the forge window: its list with the item selected (FRG-202, FRG-206)
        entry("forge_item", |app, p| {
            if let Some(ForgeItem { r, id }) = p.get::<ForgeItem>() {
                app.show_forge_item(r.clone(), id.clone());
            }
        }),
    ];
    for desc in all {
        register(&mut reg, desc).expect("the built-in open actions do not clash");
    }
    reg
}

impl Action {
    pub fn open_calendar_day(day: i64) -> Action {
        Action::open_source(OpenOp::CALENDAR_DAY, Payload::opaque(day))
    }

    pub fn open_calendar_event(occ: Occ) -> Action {
        Action::open_source(OpenOp::CALENDAR_EVENT, Payload::opaque(occ))
    }

    pub fn open_feed_post(feed: FeedRef, post: Post) -> Action {
        Action::open_source(OpenOp::FEED_POST, Payload::opaque(FeedPost { feed, post }))
    }

    pub fn open_feed(feed: FeedRef) -> Action {
        Action::open_source(OpenOp::FEED, Payload::opaque(feed))
    }

    pub fn open_post(hit: PostHit) -> Action {
        Action::open_source(OpenOp::POST, Payload::opaque(hit))
    }

    pub fn open_chat(chat: ChatRef, new_tab: bool) -> Action {
        Action::open_source(OpenOp::CHAT_ROOM, Payload::opaque(ChatRoom { chat, new_tab }))
    }

    pub fn open_chat_message(chat: ChatRef, event: String, thread: Option<String>) -> Action {
        Action::open_source(OpenOp::CHAT_MESSAGE, Payload::opaque(ChatMessage { chat, event, thread }))
    }

    pub fn open_mail(msg: MessageSummary) -> Action {
        Action::open_source(OpenOp::MAIL_MESSAGE, Payload::opaque(msg))
    }

    pub fn open_mail_folder(account: String, folder: String) -> Action {
        Action::open_source(OpenOp::MAIL_FOLDER, Payload::opaque(MailFolder { account, folder }))
    }

    pub fn open_forge_item(r: crate::forge::ForgeRef, id: String) -> Action {
        Action::open_source(OpenOp::FORGE_ITEM, Payload::opaque(ForgeItem { r, id }))
    }

    #[cfg(test)]
    pub fn as_open_calendar_day(&self) -> Option<i64> {
        self.open_arg::<i64>(OpenOp::CALENDAR_DAY).copied()
    }

    #[cfg(test)]
    pub fn as_open_calendar_event(&self) -> Option<&Occ> {
        self.open_arg(OpenOp::CALENDAR_EVENT)
    }

    #[cfg(test)]
    pub fn as_open_feed_post(&self) -> Option<&FeedPost> {
        self.open_arg(OpenOp::FEED_POST)
    }

    #[cfg(test)]
    pub fn as_open_feed(&self) -> Option<&FeedRef> {
        self.open_arg(OpenOp::FEED)
    }

    #[cfg(test)]
    pub fn as_open_post(&self) -> Option<&PostHit> {
        self.open_arg(OpenOp::POST)
    }

    #[cfg(test)]
    pub fn as_open_chat(&self) -> Option<&ChatRoom> {
        self.open_arg(OpenOp::CHAT_ROOM)
    }

    #[cfg(test)]
    pub fn as_open_chat_message(&self) -> Option<&ChatMessage> {
        self.open_arg(OpenOp::CHAT_MESSAGE)
    }

    #[cfg(test)]
    pub fn as_open_mail(&self) -> Option<&MessageSummary> {
        self.open_arg(OpenOp::MAIL_MESSAGE)
    }

    #[cfg(test)]
    pub fn as_open_mail_folder(&self) -> Option<&MailFolder> {
        self.open_arg(OpenOp::MAIL_FOLDER)
    }

    #[cfg(test)]
    pub fn as_open_forge_item(&self) -> Option<&ForgeItem> {
        self.open_arg(OpenOp::FORGE_ITEM)
    }
}
