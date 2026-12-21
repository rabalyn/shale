//! `seed-stack` (DEV-178): what the local test stack (`tests/matrix-env`, DEV-177) needs of a real client, which its Python seeding cannot do: the first test
//! user (alice, `anna` there) gets cross-signing, secret storage and a key backup (the recovery key goes to the config folder), and an end-to-end encrypted
//! room of alice and bob (`tom`) is made with a few messages that are backed up. Alice's seeding device stays: `verify-responder` is the other device that
//! verifies a new device of hers (the "verify this device" of the guide video). The rooms of `seed` (the env tests of the homelab stack) are not made.
//! The messages carry the time of the seeding: Synapse lets only an application service date a message back, and a client cannot be one.

use anyhow::{Context, Result};
use matrix_sdk::ruma::api::client::room::create_room::v3::RoomPreset;
use matrix_sdk::ruma::events::room::message::RoomMessageEventContent;

use crate::client::{Dirs, open, settle, write_private};
use crate::envfile::Env;
use crate::mas::Mas;
use crate::seed::{ALICE, BOB, DEVICES, Who, join_all, new_room, step};

const ROOM_NAME: &str = "Supervisor Notes";
const ROOM_TOPIC: &str = "Private notes of the thesis supervision, end-to-end encrypted";
const MESSAGES: [(bool, &str); 4] = [
    (true, "Prof. Keller agreed to read the second draft before the end of the month."),
    (false, "Good. She asked for the new figure and the updated bibliography."),
    (true, "Both are in the shared folder since yesterday."),
    (false, "Then we are ready. I will send her the link this afternoon."),
];

pub async fn seed_stack(env: &Env, dirs: &Dirs) -> Result<()> {
    if dirs.recovery_key(ALICE).exists() {
        open(env, None, ALICE, DEVICES[0].1, &dirs.user_state(ALICE), false).await.context("the recovery key exists but alice's session is gone: run matrix-env.sh reset, then up, then e2ee")?;
        step("already seeded, nothing to do");
        return Ok(());
    }
    let mas = Mas::connect(env).await?;
    step("alice and bob: devices");
    let a = Who { name: ALICE, opened: open(env, Some(&mas), ALICE, DEVICES[0].1, &dirs.user_state(ALICE), true).await? };
    let b = Who { name: BOB, opened: open(env, Some(&mas), BOB, DEVICES[1].1, &dirs.user_state(BOB), true).await? };
    let all = [a.client(), b.client()];
    settle(&all).await?;

    step("alice: cross-signing, secret storage, key backup");
    a.client().encryption().bootstrap_cross_signing_if_needed(None).await.context("cross-signing bootstrap")?;
    let recovery_key = a.client().encryption().recovery().enable().await.context("enabling recovery")?;
    write_private(&dirs.recovery_key(ALICE), &format!("{recovery_key}\n"))?;

    step("the encrypted room");
    let room = new_room(&a, ROOM_NAME, ROOM_TOPIC, &[&b], RoomPreset::PrivateChat, false, false).await?;
    let joined = join_all(&room, &[&b]).await?;
    for (from_alice, text) in MESSAGES {
        let sender = if from_alice { &room } else { &joined[0] };
        sender.send(RoomMessageEventContent::text_plain(text)).await?;
    }
    settle(&all).await?;
    a.client().encryption().backups().wait_for_steady_state().await.context("key backup upload")?;
    settle(&all).await?;
    step("done");
    Ok(())
}
