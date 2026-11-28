//! The rooms for the notification settings (rabalyn/shale#797): one muted and one "mentions and
//! keywords only", both encrypted, with messages from bob (one of them mentions alice), and the
//! push rules of alice that make them so. `seed-notify` adds what is missing to a seeded stack
//! (no reset); `seed` includes it.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::OwnedRoomId;
use matrix_sdk::ruma::UserId;
use matrix_sdk::ruma::api::client::room::create_room::v3::RoomPreset;
use matrix_sdk::ruma::events::Mentions;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;

use crate::client::{Dirs, open, settle};
use crate::envfile::Env;
use crate::manifest::{Manifest, RoomEntry};
use crate::seed::{ALICE, BOB, DEVICES, Who, entry, join_all, new_room, say, step};

/// What the manifest says about these rooms (`notes`).
pub const NOTE: &str =
    "Rooms `notify_muted` and `notify_mentions` (#797): alice's push rules mute the first and set the second to mentions and keywords only; each has one message of bob that mentions alice (`m.mentions`), see `notes` of the room.";

/// A message of bob; `mention` sets `m.mentions` to alice (what her `.m.rule.is_user_mention` push rule reads).
pub struct Message {
    pub text: &'static str,
    pub mention: bool,
}

pub struct Spec {
    /// the key in the manifest
    pub key: &'static str,
    pub name: &'static str,
    pub topic: &'static str,
    pub mode: RoomNotificationMode,
    /// what the manifest says in `notes.notify_mode`
    pub mode_note: &'static str,
    pub messages: &'static [Message],
}

pub const SPECS: [Spec; 2] = [
    Spec {
        key: "notify_muted",
        name: "Seed: Muted",
        topic: "Alice muted this room (matrix-seed, #797)",
        mode: RoomNotificationMode::Mute,
        mode_note: "mute",
        messages: &[Message { text: "Muted room: the first message.", mention: false }, Message { text: "Muted room: alice, are you there?", mention: true }, Message { text: "Muted room: a last message.", mention: false }],
    },
    Spec {
        key: "notify_mentions",
        name: "Seed: Mentions only",
        topic: "Alice wants only mentions and keywords from this room (matrix-seed, #797)",
        mode: RoomNotificationMode::MentionsAndKeywordsOnly,
        mode_note: "mentions",
        messages: &[
            Message { text: "Mentions-only room: the first message.", mention: false },
            Message { text: "Mentions-only room: nothing for alice here.", mention: false },
            Message { text: "Mentions-only room: alice, this one is for you.", mention: true },
            Message { text: "Mentions-only room: a last plain message.", mention: false },
        ],
    },
];

/// The content bob sends: plain text, with alice named in `m.mentions` when `mention` is set.
pub fn content(message: &Message, alice: &UserId) -> RoomMessageEventContent {
    let content = RoomMessageEventContent::text_plain(message.text);
    if message.mention { content.add_mentions(Mentions::with_user_ids([alice.to_owned()])) } else { content }
}

/// Makes the rooms that `rooms` lacks and sets alice's mode for each (also for a room that is there, when the rule is
/// gone). True when anything was added or set. Waits until alice's key backup has the new rooms' keys.
pub async fn add_rooms(a: &Who, b: &Who, rooms: &mut BTreeMap<String, RoomEntry>) -> Result<bool> {
    let settings = a.client().notification_settings().await;
    let mut changed = false;
    for spec in &SPECS {
        if let Some(existing) = rooms.get(spec.key) {
            let id: OwnedRoomId = existing.room_id.parse()?;
            if settings.get_user_defined_room_notification_mode(&id).await != Some(spec.mode) {
                step(&format!("{}: alice's setting is gone, set again", spec.name));
                settings.set_room_notification_mode(&id, spec.mode).await.with_context(|| format!("cannot set the mode of {}", spec.name))?;
                changed = true;
            }
            continue;
        }
        step(&format!("notification room {}", spec.name));
        let ra = new_room(a, spec.name, spec.topic, &[b], RoomPreset::PrivateChat, false, false).await?;
        let rb = join_all(&ra, &[b]).await?.remove(0);
        settle(&[a.client(), b.client()]).await?;
        // alice's setting first, so the server counts by it from the first message
        settings.set_room_notification_mode(ra.room_id(), spec.mode).await.with_context(|| format!("cannot set the mode of {}", spec.name))?;
        let mut e = entry(&ra, Some(spec.name), Some(spec.topic), true, &[ALICE, BOB]);
        let alice = a.user();
        for (i, message) in spec.messages.iter().enumerate() {
            let key = if message.mention { "mention".to_string() } else { format!("plain-{}", i + 1) };
            say(&rb, BOB, &mut e, &key, "text", content(message, &alice), message.text).await?;
        }
        e.notes.insert("notify_mode".into(), spec.mode_note.into());
        e.notes.insert("notify_unread".into(), spec.messages.len().to_string());
        e.notes.insert("notify_mentions".into(), spec.messages.iter().filter(|m| m.mention).count().to_string());
        rooms.insert(spec.key.to_string(), e);
        changed = true;
    }
    if changed {
        settle(&[a.client(), b.client()]).await?;
        a.client().encryption().backups().wait_for_steady_state().await.context("key backup upload of the notification rooms")?;
    }
    Ok(changed)
}

/// `seed-notify`: adds the notification rooms to a seeded stack and writes the manifest again.
pub async fn seed_notify(env: &Env, dirs: &Dirs) -> Result<()> {
    if !dirs.manifest().exists() {
        bail!("not seeded (no manifest): run `matrix-seed seed` first");
    }
    let mut manifest = Manifest::read(&dirs.manifest())?;
    let mut people = Vec::new();
    for (name, device) in DEVICES.into_iter().take(2) {
        people.push(Who { name, opened: open(env, None, name, device, &dirs.user_state(name), false).await? });
    }
    let (a, b) = (&people[0], &people[1]);
    settle(&[a.client(), b.client()]).await?;
    if add_rooms(a, b, &mut manifest.rooms).await? {
        if !manifest.notes.iter().any(|n| n == NOTE) {
            manifest.notes.push(NOTE.into());
        }
        manifest.write(&dirs.manifest())?;
        step(&format!("done; manifest {}", dirs.manifest().display()));
    } else {
        step("the notification rooms are there, nothing to do");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alice() -> matrix_sdk::ruma::OwnedUserId {
        "@alice:example.org".parse().unwrap()
    }

    #[test]
    fn each_room_has_a_mention_and_plain_messages_and_the_modes_differ() {
        assert_eq!(SPECS.len(), 2);
        for spec in &SPECS {
            assert_eq!(spec.messages.iter().filter(|m| m.mention).count(), 1, "{}: exactly one mention", spec.key);
            assert!(spec.messages.iter().any(|m| !m.mention), "{}: and messages that are none", spec.key);
        }
        assert_ne!(SPECS[0].mode, SPECS[1].mode);
        assert_ne!(SPECS[0].key, SPECS[1].key);
        assert_eq!((SPECS[0].mode, SPECS[1].mode), (RoomNotificationMode::Mute, RoomNotificationMode::MentionsAndKeywordsOnly));
    }

    #[test]
    fn a_mention_names_alice_in_m_mentions_and_a_plain_message_does_not() {
        let spec = &SPECS[1];
        let json = |m: &Message| serde_json::to_value(content(m, &alice())).unwrap();
        let mention = json(spec.messages.iter().find(|m| m.mention).unwrap());
        assert_eq!(mention["m.mentions"]["user_ids"], serde_json::json!(["@alice:example.org"]));
        let plain = json(spec.messages.iter().find(|m| !m.mention).unwrap());
        assert!(plain.get("m.mentions").is_none_or(|m| m.get("user_ids").is_none_or(|u| u.as_array().is_some_and(Vec::is_empty))));
    }
}
