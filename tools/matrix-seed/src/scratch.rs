//! A scratch room for tests that change messages of a live room (rabalyn/shale#827): bob makes an encrypted room of his
//! own, invites alice, and sends, edits and deletes messages in it, one command at a time, so that the seeded rooms stay
//! as they were seeded. Each command prints the id it made (`room: …`, `event: …`) on one line.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use matrix_sdk::RoomState;
use matrix_sdk::room::Room;
use matrix_sdk::ruma::api::client::room::create_room::v3::RoomPreset;
use matrix_sdk::ruma::events::room::message::{ReplacementMetadata, RoomMessageEventContent};
use matrix_sdk::ruma::{EventId, OwnedEventId, OwnedRoomId, RoomId};

use crate::client::{Dirs, open, settle};
use crate::envfile::Env;
use crate::seed::{ALICE, BOB, DEVICES, Who, join_all, new_room};

/// The device a user of the seeding signs in with.
fn device_of(name: &str) -> &'static str {
    DEVICES.iter().find(|(n, _)| *n == name).map(|(_, d)| *d).unwrap_or_default()
}

async fn who(env: &Env, dirs: &Dirs, name: &'static str) -> Result<Who> {
    let opened = open(env, None, name, device_of(name), &dirs.user_state(name), false).await?;
    Ok(Who { name, opened })
}

/// The ids a command is given, parsed.
fn ids(room: &str, event: Option<&str>) -> Result<(OwnedRoomId, Option<OwnedEventId>)> {
    let room = RoomId::parse(room).with_context(|| format!("{room} is not a room id"))?;
    let event = event.map(|e| EventId::parse(e).with_context(|| format!("{e} is not an event id"))).transpose()?;
    Ok((room, event))
}

/// Bob's room as his client knows it, after it has caught up with the server.
async fn bobs_room(env: &Env, dirs: &Dirs, room: &str) -> Result<(Who, Room)> {
    let (room_id, _) = ids(room, None)?;
    let bob = who(env, dirs, BOB).await?;
    settle(&[bob.client()]).await?;
    let room = bob.client().get_room(&room_id).with_context(|| format!("bob is not in {room_id}"))?;
    Ok((bob, room))
}

/// `scratch-room`: bob makes an encrypted room and invites alice, whose seeding device joins it.
pub async fn make_room(env: &Env, dirs: &Dirs) -> Result<()> {
    let (bob, alice) = (who(env, dirs, BOB).await?, who(env, dirs, ALICE).await?);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    // earlier runs' rooms go first, so the test accounts do not collect rooms (and their syncs stay small)
    forget_old(&[&bob, &alice], stamp, STALE_AFTER_SECS).await?;
    let room = new_room(&bob, &format!("Scratch: {stamp}"), "A room for tests that change messages (matrix-seed scratch-room)", &[&alice], RoomPreset::PrivateChat, false, false).await?;
    settle(&[bob.client(), alice.client()]).await?;
    join_all(&room, &[&alice]).await?;
    settle(&[bob.client(), alice.client()]).await?;
    println!("room: {}", room.room_id());
    Ok(())
}

/// A scratch room older than this is left behind by a run that is over.
const STALE_AFTER_SECS: u64 = 3600;

/// The time a scratch room was made, from its name (`Scratch: <seconds>`).
fn made_at(name: &str) -> Option<u64> {
    name.strip_prefix("Scratch: ")?.parse().ok()
}

/// Whether a room is one of the scratch rooms of an earlier run.
fn is_stale(name: &str, now: u64, after: u64) -> bool {
    made_at(name).is_some_and(|at| now.saturating_sub(at) >= after)
}

/// The users leave and forget every scratch room made at least `after` seconds ago; returns how many rooms went (#1064).
/// The leaving is told by a sync round before anyone forgets: a sync that tells of a room after its `forget` makes the
/// client's event cache fail with "The state of a cache is not found" (it drops the room's caches on `forget`, but keeps
/// the state of a room that a sync made before), and that sync is the one that tells the leaving.
async fn forget_old(users: &[&Who], now: u64, after: u64) -> Result<usize> {
    let clients: Vec<_> = users.iter().map(|u| u.client()).collect();
    settle(&clients).await?;
    let mut old = Vec::new();
    for who in users {
        for room in who.client().rooms() {
            if room.name().is_some_and(|n| is_stale(&n, now, after)) {
                if matches!(room.state(), RoomState::Joined | RoomState::Invited) {
                    room.leave().await.with_context(|| format!("{} cannot leave {}", who.name, room.room_id()))?;
                }
                old.push((who, room));
            }
        }
    }
    if old.is_empty() {
        return Ok(0);
    }
    settle(&clients).await?;
    for (who, room) in &old {
        room.forget().await.with_context(|| format!("{} cannot forget {}", who.name, room.room_id()))?;
    }
    Ok(old.len())
}

/// `scratch-clean`: bob and alice leave and forget the scratch rooms of earlier runs (all of them, with `--all`).
pub async fn clean(env: &Env, dirs: &Dirs, all: bool) -> Result<()> {
    let (bob, alice) = (who(env, dirs, BOB).await?, who(env, dirs, ALICE).await?);
    let (now, after) = (SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs(), if all { 0 } else { STALE_AFTER_SECS });
    println!("left: {}", forget_old(&[&bob, &alice], now, after).await?);
    Ok(())
}

/// `scratch-send`: bob sends a text message.
pub async fn send(env: &Env, dirs: &Dirs, room: &str, text: &str) -> Result<()> {
    let (_bob, room) = bobs_room(env, dirs, room).await?;
    let id = room.send(RoomMessageEventContent::text_plain(text)).await?.response.event_id;
    println!("event: {id}");
    Ok(())
}

/// `scratch-edit`: bob replaces the text of a message of his.
pub async fn edit(env: &Env, dirs: &Dirs, room: &str, event: &str, text: &str) -> Result<()> {
    let (_, target) = ids(room, Some(event))?;
    let (_bob, room) = bobs_room(env, dirs, room).await?;
    let edit = RoomMessageEventContent::text_plain(text).make_replacement(ReplacementMetadata::new(target.context("an event id")?, None));
    let id = room.send(edit).await?.response.event_id;
    println!("event: {id}");
    Ok(())
}

/// `scratch-redact`: bob deletes a message of his.
pub async fn redact(env: &Env, dirs: &Dirs, room: &str, event: &str) -> Result<()> {
    let (_, target) = ids(room, Some(event))?;
    let (_bob, room) = bobs_room(env, dirs, room).await?;
    let id = room.redact(&target.context("an event id")?, Some("scratch"), None).await?.event_id;
    println!("event: {id}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_checked_before_anything_is_sent() {
        assert!(ids("!abc:example.org", Some("$def:example.org")).is_ok());
        assert!(ids("!abc:example.org", None).is_ok_and(|(_, e)| e.is_none()));
        assert!(ids("abc", None).unwrap_err().to_string().contains("not a room id"));
        assert!(ids("!abc:example.org", Some("def")).unwrap_err().to_string().contains("not an event id"));
    }

    #[test]
    fn only_old_scratch_rooms_are_cleaned_up() {
        assert!(is_stale("Scratch: 1000", 5000, 3600));
        assert!(!is_stale("Scratch: 1000", 2000, 3600), "a room of a run that may still be going");
        assert!(is_stale("Scratch: 1000", 1000, 0), "--all");
        assert!(!is_stale("Seed: Group", 99999, 0), "a seeded room is never touched");
        assert!(!is_stale("Scratch: soon", 99999, 0));
        assert_eq!(made_at("Scratch: 42"), Some(42));
    }

    #[test]
    fn the_scratch_room_is_bobs_and_alice_joins_with_her_seeding_device() {
        assert_eq!(device_of(BOB), "SEEDBOB");
        assert_eq!(device_of(ALICE), "SEEDALICE");
        assert_eq!(device_of("nobody"), "");
    }
}
