//! `seed-bulk` (#1448, DEV-199): the end-to-end encrypted half of the large Matrix seeding of the memory measurement. A plan file (written by
//! `scripts/perf-memory/seed/k_matrix.py`, which has counted what the server already holds) names rooms, how many messages each should have and
//! how many it has; this makes the rooms that are missing (anna creates, tom joins; the rooms are found again by their name) and sends the missing
//! messages, a few rooms at a time, tom and anna taking turns. It needs the sessions of `seed-stack` (`matrix-env.sh e2ee`): the key backup of
//! anna is on, so the room keys that her seeding device holds (her own, and tom's, which reach her device through the sync) are in the backup
//! and a NEW device of anna can restore them with the recovery key (or through the verification by `verify-responder`).
//! Exit status 0: the plan is done; 3: `max_new` messages were sent and some are missing; anything else: a failure that says why.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result};
use futures_util::stream::{self, StreamExt};
use matrix_sdk::ruma::api::client::room::create_room::v3::RoomPreset;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;
use serde::Deserialize;

use crate::client::{Dirs, open, sync_round};
use crate::envfile::Env;
use crate::seed::{ALICE, BOB, DEVICES, Who, join_all, new_room, step};

#[derive(Deserialize)]
struct Plan {
    rooms: Vec<PlanRoom>,
    /// the most messages to send in this run (None: no limit)
    max_new: Option<u64>,
    #[serde(default = "one")]
    concurrency: usize,
}

#[derive(Deserialize)]
struct PlanRoom {
    index: u32,
    name: String,
    messages: u64,
    have: u64,
}

fn one() -> usize {
    1
}

const PHRASES: [&str; 8] = [
    "The harbour office opens at nine, bring the key.",
    "I moved the ferry timetable to the shared folder.",
    "Can someone check the budget sheet before Friday?",
    "The workshop room is free on Tuesday afternoon.",
    "New draft is up, please read the second chapter.",
    "Lunch at noon, the garden table is reserved.",
    "The survey has 40 answers now, more than we hoped.",
    "Reminder: the archive closes early on Thursday.",
];

/// The text of message `n` of room `index`: invented, the same every time. Its length is spread like that of the plain rooms (`k_matrix.py`,
/// `text_of`: most one or two sentences, 15 % longer, 5 % more than a thousand characters), so that both halves weigh about the same.
fn text_of(index: u32, n: u64) -> String {
    let first = index as usize + n as usize;
    let sentences = match (index as u64 + n * 7) % 20 {
        0 => 28,
        1..=3 => 6,
        roll => 1 + (roll % 2) as usize,
    };
    let text: Vec<&str> = (0..sentences).map(|k| PHRASES[(first + k) % PHRASES.len()]).collect();
    format!("{} ({}/{})", text.join(" "), index, n)
}

/// Takes one message from what `max_new` allows; false when none is left.
fn take(left: &AtomicU64) -> bool {
    left.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |v| v.checked_sub(1)).is_ok()
}

/// The room named `name` that anna is in, or a new encrypted one with tom invited; tom's side of it, joined.
async fn room_pair(a: &Who, b: &Who, name: &str) -> Result<(matrix_sdk::room::Room, matrix_sdk::room::Room)> {
    if let Some(room) = a.client().joined_rooms().into_iter().find(|r| r.name().as_deref() == Some(name)) {
        let joined = b.client().join_room_by_id(room.room_id()).await?;
        return Ok((room, joined));
    }
    let room = new_room(a, name, "An invented encrypted room of the memory measurement", &[b], RoomPreset::PrivateChat, false, false).await?;
    let mut joined = join_all(&room, &[b]).await?;
    Ok((room, joined.remove(0)))
}

/// One room: made if missing, then the messages from `have` on. Ok(true): the room is complete; Ok(false): `max_new` ran out.
async fn one_room(a: &Who, b: &Who, room: &PlanRoom, left: &AtomicU64) -> Result<bool> {
    if room.have >= room.messages {
        return Ok(true);
    }
    let (anna, tom) = room_pair(a, b, &room.name).await.with_context(|| format!("room {}", room.name))?;
    for n in room.have..room.messages {
        if !take(left) {
            return Ok(false);
        }
        let sender = if n % 3 == 2 { &tom } else { &anna };
        sender.send(RoomMessageEventContent::text_plain(text_of(room.index, n))).await.with_context(|| format!("message {n} of {}", room.name))?;
    }
    Ok(true)
}

/// Returns true when the plan is complete.
pub async fn seed_bulk(env: &Env, dirs: &Dirs, plan_file: &Path) -> Result<bool> {
    let plan: Plan = serde_json::from_str(&std::fs::read_to_string(plan_file).with_context(|| format!("cannot read {}", plan_file.display()))?).context("the plan is not valid")?;
    let a = Who { name: ALICE, opened: open(env, None, ALICE, DEVICES[0].1, &dirs.user_state(ALICE), false).await? };
    let b = Who { name: BOB, opened: open(env, None, BOB, DEVICES[1].1, &dirs.user_state(BOB), false).await? };
    let all = [a.client(), b.client()];
    step("sync before the rooms");
    sync_round(&all).await?;
    let left = AtomicU64::new(plan.max_new.unwrap_or(u64::MAX));
    step(&format!("{} encrypted rooms to look at", plan.rooms.len()));
    let results: Vec<Result<bool>> = stream::iter(&plan.rooms).map(|room| one_room(&a, &b, room, &left)).buffer_unordered(plan.concurrency.max(1)).collect().await;
    let mut complete = true;
    for result in results {
        complete &= result?;
    }
    // tom's keys reach anna's device through the sync, a hundred to-device messages at a time; her backup takes them from there
    for _ in 0..(3 + plan.rooms.len() / 50) {
        sync_round(&all).await?;
    }
    a.client().encryption().backups().wait_for_steady_state().await.context("key backup upload")?;
    step("done");
    Ok(complete)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DEV-199
    #[test]
    fn dev_199_the_encrypted_messages_have_the_lengths_of_the_plain_ones() {
        let lengths: Vec<usize> = (0..100).map(|n| text_of(1, n).len()).collect();
        let mean = lengths.iter().sum::<usize>() / lengths.len();
        assert!((150..250).contains(&mean), "{mean}");
        assert_eq!(lengths.iter().filter(|l| **l > 1000).count(), 5);
        assert_eq!(text_of(3, 4), text_of(3, 4));
        assert_ne!(text_of(3, 4), text_of(3, 5));
    }
}
