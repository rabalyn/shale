//! What the env tests of sending need (rabalyn/shale#862, CHAT-516, CHAT-531, CHAT-514, CHAT-517): a bob whom alice
//! has verified (both have cross-signing, alice signed bob's identity), a second encrypted room, a second device of
//! bob that nobody signed, and an unencrypted room when the server lets one be made. `seed-send` adds what is missing
//! to a seeded stack (no reset); `seed` includes it. `receipt-seen` is the observer of read receipts (CHAT-517).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use matrix_sdk::config::SyncSettings;
use matrix_sdk::ruma::api::client::room::create_room::v3::{Request as CreateRoom, RoomPreset};
use matrix_sdk::ruma::events::AnySyncEphemeralRoomEvent;
use matrix_sdk::ruma::events::receipt::{ReceiptThread, ReceiptType};
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use matrix_sdk::ruma::{EventId, OwnedUserId, RoomId};

use crate::client::{Dirs, open, settle, sync_round};
use crate::envfile::Env;
use crate::manifest::{Manifest, RoomEntry, UserEntry};
use crate::mas::Mas;
use crate::seed::{ALICE, BOB, DEVICES, Who, create, entry, join_all, new_room, say, step};

/// The name of bob's second device, which nobody signs.
pub const BOB_UNSIGNED: &str = "bob2";
const BOB_UNSIGNED_DEVICE: &str = "SEEDBOB2";

pub const KEY_SECOND: &str = "send_second";
pub const KEY_OPEN: &str = "send_open";
/// the note of `send_second` that says the server encrypts every room
const NOTE_REFUSED: &str = "unencrypted_room";

/// What the manifest says about this (`notes`).
pub const NOTE: &str = "For the env tests of sending (#862): alice (SEEDALICE) has signed bob's cross-signing identity, bob has a second device SEEDBOB2 that nobody signed (user `bob2`), the room `send_second` is a second encrypted room of alice and bob, and the room `send_open` is unencrypted when the server allows one (otherwise it is missing and `send_second` says why in its notes).";

const SECOND: (&str, &str) = ("Seed: Second", "A second seeded room of alice and bob (matrix-seed, #862)");
const OPEN: (&str, &str) = ("Seed: Open", "An unencrypted room of alice and bob (matrix-seed, #862)");

/// Makes bob's cross-signing identity (if he has none) and has alice sign it (if she has not). True when anything changed.
async fn verified_bob(a: &Who, b: &Who) -> Result<bool> {
    let mut changed = false;
    if b.client().encryption().cross_signing_status().await.is_none_or(|s| !s.is_complete()) {
        step("bob: cross-signing");
        b.client().encryption().bootstrap_cross_signing_if_needed(None).await.context("bob's cross-signing bootstrap")?;
        changed = true;
    }
    settle(&[a.client(), b.client()]).await?;
    let bob = b.user();
    let identity = a.client().encryption().get_user_identity(&bob).await?.context("alice does not know bob's identity (bob's keys are not on the server?)")?;
    if !identity.is_verified() {
        step("alice signs bob's identity");
        identity.verify().await.context("alice cannot sign bob's identity (is her cross-signing there?)")?;
        changed = true;
    }
    settle(&[a.client(), b.client()]).await?;
    let identity = a.client().encryption().get_user_identity(&bob).await?.context("bob's identity")?;
    if !identity.is_verified() {
        bail!("alice signed bob's identity, but her client does not count it as verified");
    }
    Ok(changed)
}

/// Bob's second device, signed in once and never signed. True when it was made.
async fn unsigned_device(env: &Env, mas: &Mas, dirs: &Dirs, users: &mut BTreeMap<String, UserEntry>) -> Result<bool> {
    let dir = dirs.user_state(BOB_UNSIGNED);
    let existed = dir.join("session.json").exists();
    if !existed {
        step("bob: a second device that nobody signs");
    }
    let opened = open(env, Some(mas), BOB, BOB_UNSIGNED_DEVICE, &dir, true).await?;
    // one sync, so the server has its keys
    sync_round(&[&opened.client]).await?;
    users.insert(BOB_UNSIGNED.to_string(), UserEntry { user_id: opened.user_id, device_id: opened.device_id });
    Ok(!existed)
}

/// The second encrypted room, with a message of each.
async fn second_room(a: &Who, b: &Who) -> Result<RoomEntry> {
    let ra = new_room(a, SECOND.0, SECOND.1, &[b], RoomPreset::PrivateChat, false, false).await?;
    let rb = join_all(&ra, &[b]).await?.remove(0);
    settle(&[a.client(), b.client()]).await?;
    let mut e = entry(&ra, Some(SECOND.0), Some(SECOND.1), true, &[ALICE, BOB]);
    let (m1, m2) = ("Second room: a message of bob.", "Second room: a message of alice.");
    say(&rb, BOB, &mut e, "bob", "text", RoomMessageEventContent::text_plain(m1), m1).await?;
    say(&ra, ALICE, &mut e, "alice", "text", RoomMessageEventContent::text_plain(m2), m2).await?;
    Ok(e)
}

/// Tries to make a room without encryption (no `m.room.encryption` in the initial state). Synapse with
/// `encryption_enabled_by_default_for_room_type` adds it anyway: then the room is left and forgotten and `None` comes back.
async fn open_room(a: &Who, b: &Who) -> Result<Option<RoomEntry>> {
    let mut request = CreateRoom::new();
    request.name = Some(OPEN.0.to_string());
    request.topic = Some(OPEN.1.to_string());
    request.preset = Some(RoomPreset::PrivateChat);
    request.invite = vec![b.user()];
    let ra = create(a, request, OPEN.0).await?;
    let encrypted = ra.latest_encryption_state().await.context("the encryption state of the new room")?.is_encrypted();
    if encrypted {
        ra.leave().await?;
        ra.forget().await?;
        return Ok(None);
    }
    let rb = join_all(&ra, &[b]).await?.remove(0);
    settle(&[a.client(), b.client()]).await?;
    let mut e = entry(&ra, Some(OPEN.0), Some(OPEN.1), false, &[ALICE, BOB]);
    let (m1, m2) = ("Open room: a message of bob, readable by the server.", "Open room: a message of alice, readable by the server.");
    say(&rb, BOB, &mut e, "bob", "text", RoomMessageEventContent::text_plain(m1), m1).await?;
    say(&ra, ALICE, &mut e, "alice", "text", RoomMessageEventContent::text_plain(m2), m2).await?;
    Ok(Some(e))
}

/// Adds what is missing; true when anything was added. `mas` is for bob's second device.
pub async fn add(env: &Env, mas: &Mas, dirs: &Dirs, a: &Who, b: &Who, users: &mut BTreeMap<String, UserEntry>, rooms: &mut BTreeMap<String, RoomEntry>) -> Result<bool> {
    let mut changed = verified_bob(a, b).await?;
    changed |= unsigned_device(env, mas, dirs, users).await?;
    if !rooms.contains_key(KEY_SECOND) {
        step(&format!("room {}", SECOND.0));
        rooms.insert(KEY_SECOND.to_string(), second_room(a, b).await?);
        changed = true;
    }
    // a server that refused once is not asked again on every run (it makes and leaves a room each time): delete the note
    // `unencrypted_room` of `send_second` in the manifest to try again, e.g. after the stack's setting changed
    let refused = rooms.get(KEY_SECOND).is_some_and(|r| r.notes.contains_key(NOTE_REFUSED));
    if !rooms.contains_key(KEY_OPEN) && !refused {
        step(&format!("room {} (without encryption, if the server lets one be made)", OPEN.0));
        match open_room(a, b).await? {
            Some(e) => {
                rooms.insert(KEY_OPEN.to_string(), e);
                changed = true;
            }
            None => {
                step("the server encrypts the room although it was asked not to (Synapse `encryption_enabled_by_default_for_room_type`): no unencrypted room");
                if let Some(second) = rooms.get_mut(KEY_SECOND) {
                    changed |= second.notes.insert(NOTE_REFUSED.into(), "the server encrypts every room it makes".into()).is_none();
                }
            }
        }
    }
    if changed {
        settle(&[a.client(), b.client()]).await?;
        a.client().encryption().backups().wait_for_steady_state().await.context("key backup upload of the sending rooms")?;
    }
    Ok(changed)
}

/// `seed-send`: adds the rooms and devices for the sending tests to a seeded stack and writes the manifest again.
pub async fn seed_send(env: &Env, dirs: &Dirs) -> Result<()> {
    if !dirs.manifest().exists() {
        bail!("not seeded (no manifest): run `matrix-seed seed` first");
    }
    let mut manifest = Manifest::read(&dirs.manifest())?;
    let mas = Mas::connect(env).await?;
    let mut people = Vec::new();
    for (name, device) in DEVICES.into_iter().take(2) {
        people.push(Who { name, opened: open(env, None, name, device, &dirs.user_state(name), false).await? });
    }
    let (a, b) = (&people[0], &people[1]);
    settle(&[a.client(), b.client()]).await?;
    if add(env, &mas, dirs, a, b, &mut manifest.users, &mut manifest.rooms).await? {
        if !manifest.notes.iter().any(|n| n == NOTE) {
            manifest.notes.push(NOTE.into());
        }
        manifest.write(&dirs.manifest())?;
        step(&format!("done; manifest {}", dirs.manifest().display()));
    } else {
        step("the rooms and devices for the sending tests are there, nothing to do");
    }
    Ok(())
}

/// `receipt-seen`: bob waits (up to `wait`) for the public read receipt of alice on `event` and prints
/// `receipt: seen` or `receipt: none`. Bob never sees a private receipt of alice: `none` is what one looks like.
pub async fn receipt_seen(env: &Env, dirs: &Dirs, room: &str, event: &str, wait: Duration) -> Result<()> {
    let room_id = RoomId::parse(room).with_context(|| format!("{room} is not a room id"))?;
    let event_id = EventId::parse(event).with_context(|| format!("{event} is not an event id"))?;
    let alice: OwnedUserId = format!("@{}:{}", env.users.get(ALICE).context("no test user alice")?, env.server_name).parse()?;
    let bob = Who { name: BOB, opened: open(env, None, BOB, DEVICES[1].1, &dirs.user_state(BOB), false).await? };
    let deadline = Instant::now() + wait;
    let mut at = None;
    loop {
        let response = bob.client().sync_once(SyncSettings::default().timeout(Duration::from_millis(500))).await?;
        // what the sync says (the receipt events of the room), and what bob's store knows from earlier syncs
        if let Some(update) = response.rooms.joined.get(&room_id) {
            for raw in &update.ephemeral {
                if let Ok(AnySyncEphemeralRoomEvent::Receipt(receipt)) = raw.deserialize() {
                    for (event, kinds) in receipt.content.iter() {
                        if kinds.get(&ReceiptType::Read).is_some_and(|users| users.contains_key(&alice)) {
                            at = Some(event.clone());
                        }
                    }
                }
            }
        }
        if at.is_none()
            && let Some(room) = bob.client().get_room(&room_id)
        {
            at = room.load_user_receipt(ReceiptType::Read, &ReceiptThread::Unthreaded, &alice).await?.map(|(id, _)| id);
        }
        if at.as_deref() == Some(&*event_id) {
            println!("receipt: seen");
            return Ok(());
        }
        if Instant::now() >= deadline {
            // where alice's public receipt is, if anywhere: the event ids are not secret
            println!("receipt: none (alice's public receipt in the room: {})", at.map_or("nowhere".to_string(), |id| id.to_string()));
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_device_has_a_name_of_its_own_and_the_rooms_are_never_taken_for_scratch_rooms() {
        assert!(DEVICES.iter().all(|(_, d)| *d != BOB_UNSIGNED_DEVICE), "a device of its own");
        assert!(SECOND.0.starts_with("Seed: ") && OPEN.0.starts_with("Seed: "), "the cleanup of scratch rooms never touches them");
        assert_ne!(KEY_SECOND, KEY_OPEN);
    }
}
