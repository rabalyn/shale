//! Device verification responder and the restore check with a fresh device.

use std::collections::BTreeSet;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use matrix_sdk::Client;
use matrix_sdk::config::SyncSettings;
use matrix_sdk::deserialized_responses::TimelineEventKind;
use matrix_sdk::encryption::verification::SasState;
use matrix_sdk::encryption::verification::{SasVerification, Verification, VerificationRequest, VerificationRequestState};
use matrix_sdk::room::MessagesOptions;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::events::key::verification::VerificationMethod;
use matrix_sdk::ruma::events::key::verification::request::ToDeviceKeyVerificationRequestEvent;
use tokio::sync::mpsc;

use crate::client::{Dirs, open};
use crate::envfile::Env;
use crate::manifest::Manifest;
use crate::mas::Mas;
use crate::seed::DEVICES;

/// How long a device keeps syncing after a verification, so that the signature it made is uploaded.
const SETTLE: Duration = Duration::from_secs(8);

/// The symbols of a comparison, a space between them ("none" when the other side only does numbers): the line the
/// test that drives the other device reads and compares with its own.
fn symbols_line(symbols: Option<Vec<&str>>) -> String {
    symbols.map(|s| s.join(" ")).unwrap_or_else(|| "none".to_string())
}

fn emoji_line(sas: &SasVerification) -> String {
    symbols_line(sas.emoji().map(|e| e.iter().map(|e| e.symbol).collect()))
}

/// What a device does once the request is ready: start the comparison itself, or only wait for the other side to
/// start it (as Element and Element X do, which announce the QR methods besides SAS and start nothing).
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Mode {
    /// start the comparison as soon as the request is ready
    Start,
    /// announce what Element X announces (SAS and the three QR methods) and start nothing
    AcceptOnly,
}

/// The methods a device announces: Element X's set (the QR methods are only announced here, the tool never shows or
/// scans a code) or SAS alone.
fn methods(mode: Mode) -> Vec<VerificationMethod> {
    match mode {
        Mode::Start => vec![VerificationMethod::SasV1],
        Mode::AcceptOnly => vec![VerificationMethod::SasV1, VerificationMethod::QrCodeScanV1, VerificationMethod::QrCodeShowV1, VerificationMethod::ReciprocateV1],
    }
}

/// Follows a verification request of this device (`name` prefixes the printed lines) to its end: starts the comparison
/// when `mode` says so, accepts one the other side starts, prints the pictures and confirms them without comparing
/// (test-only!).
async fn drive(request: VerificationRequest, mode: Mode, name: &str) -> Result<()> {
    let mut started = false;
    let mut changes = request.changes();
    // the changes tell what happens next, not what is already so (the request may be ready by now)
    let mut next = Some(request.state());
    while let Some(current) = next {
        match current {
            VerificationRequestState::Ready { .. } if mode == Mode::Start && !started => {
                started = true;
                println!("{name}: ready, starting the comparison");
                request.start_sas().await?.context("SAS is not supported by the other device")?;
            }
            VerificationRequestState::Ready { .. } => println!("{name}: ready, waiting for the other side to start the comparison"),
            VerificationRequestState::Transitioned { verification: Verification::SasV1(sas), .. } => return drive_sas(sas, name).await,
            VerificationRequestState::Done => {
                println!("{name}: DONE");
                return Ok(());
            }
            VerificationRequestState::Cancelled(info) => {
                println!("{name}: CANCELLED {}", info.reason());
                bail!("verification cancelled: {}", info.reason())
            }
            _ => {}
        }
        next = changes.next().await;
    }
    bail!("the verification ended without a result")
}

async fn drive_sas(sas: SasVerification, name: &str) -> Result<()> {
    // does nothing unless the other side started (`we_started` says who sent the request, not who sent the start)
    sas.accept().await?;
    let mut changes = sas.changes();
    while let Some(state) = changes.next().await {
        match state {
            SasState::KeysExchanged { .. } => {
                // printed for the test that drives the other device, which compares them with its own
                println!("{name}: EMOJI {}", emoji_line(&sas));
                println!("{name}: keys exchanged, confirming the emoji (test-only: not compared here)");
                sas.confirm().await?;
            }
            SasState::Done { .. } => {
                // the signature of the other device is uploaded by the sync that goes on: give it a moment
                tokio::time::sleep(SETTLE).await;
                println!("{name}: DONE, device verified");
                return Ok(());
            }
            SasState::Cancelled(info) => {
                println!("{name}: CANCELLED {}", info.reason());
                bail!("verification cancelled: {}", info.reason())
            }
            _ => {}
        }
    }
    bail!("the comparison ended without a result")
}

/// Logs in as the seeding device of `user`, waits for a verification request of another device of
/// the same user, accepts it and confirms the emoji match without comparing (test-only!).
pub async fn responder(env: &Env, dirs: &Dirs, user: &str, timeout: Duration, mode: Mode) -> Result<()> {
    let device = DEVICES.iter().find(|(n, _)| *n == user).map(|(_, d)| *d).context("unknown test user")?;
    let opened = open(env, None, user, device, &dirs.user_state(user), false).await?;
    let client = opened.client;
    client.sync_once(SyncSettings::default().timeout(Duration::from_millis(300))).await?;

    let (tx, mut rx) = mpsc::unbounded_channel::<(OwnedUserId, String)>();
    client.add_event_handler(move |event: ToDeviceKeyVerificationRequestEvent| {
        let tx = tx.clone();
        async move {
            let _ = tx.send((event.sender, event.content.transaction_id.to_string()));
        }
    });
    let syncer = client.clone();
    let sync_task = tokio::spawn(async move { syncer.sync(SyncSettings::default()).await });
    println!("verify-responder: READY, waiting up to {}s for a verification request of {user}", timeout.as_secs());

    let result = tokio::time::timeout(timeout, async {
        let (sender, flow_id) = rx.recv().await.context("event handler closed")?;
        let request = client.encryption().get_verification_request(&sender, &flow_id).await.context("the verification request is not known to the client")?;
        println!("verify-responder: request from {} received, accepting ({mode:?})", request.other_user_id());
        request.accept_with_methods(methods(mode)).await?;
        drive(request, mode, "verify-responder").await
    })
    .await;
    sync_task.abort();
    match result {
        Ok(inner) => inner,
        Err(_) => bail!("no verification request within {}s", timeout.as_secs()),
    }
}

/// The seeding device of `user` signs the device `device` of the same user without a comparison (test-only!): the server then shows a
/// device that the account's identity signed, while that device itself never verified the identity.
pub async fn sign_device(env: &Env, dirs: &Dirs, user: &str, device: &str) -> Result<()> {
    let seeding = DEVICES.iter().find(|(n, _)| *n == user).map(|(_, d)| *d).context("unknown test user")?;
    let client = open(env, None, user, seeding, &dirs.user_state(user), false).await?.client;
    client.sync_once(SyncSettings::default().timeout(Duration::from_millis(300))).await?;
    let own = client.user_id().context("not signed in")?.to_owned();
    let encryption = client.encryption();
    // asks the server for the devices too, so that one which signed in a moment ago is known
    encryption.request_user_identity(&own).await?;
    encryption.get_device(&own, device.into()).await?.with_context(|| format!("the device {device} is not known"))?.verify().await?;
    encryption.request_user_identity(&own).await?;
    let signed = encryption.get_device(&own, device.into()).await?.is_some_and(|d| d.is_cross_signed_by_owner());
    if !signed {
        bail!("the server does not show the signature of {device}");
    }
    println!("sign-device: SIGNED {device}");
    Ok(())
}

/// A fresh device of `user`: restore from the key backup with the recovery key and decrypt the history.
pub async fn check_restore(env: &Env, dirs: &Dirs, user: &str) -> Result<()> {
    let manifest = Manifest::read(&dirs.manifest())?;
    let key = std::fs::read_to_string(dirs.recovery_key(user)).with_context(|| format!("no recovery key file for {user}"))?;
    let mas = Mas::connect(env).await?;
    let device = format!("CHECK{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs());
    let dir = dirs.user_state(&format!("{user}-check"));
    let _ = std::fs::remove_dir_all(&dir);
    let opened = open(env, Some(&mas), user, &device, &dir, true).await?;
    let client = opened.client.clone();
    println!("check-restore: fresh device {} of {}", opened.device_id, opened.user_id);
    let outcome = check_rooms(&client, &manifest, user, key.trim()).await;
    let _ = mas.revoke(&opened.personal_session_id).await;
    drop(client);
    drop(opened);
    let _ = std::fs::remove_dir_all(&dir);
    outcome
}

async fn check_rooms(client: &Client, manifest: &Manifest, user: &str, key: &str) -> Result<()> {
    client.sync_once(SyncSettings::default()).await?;
    client.encryption().recovery().recover(key).await.context("recovering with the recovery key")?;
    println!("check-restore: recovered, backup enabled: {}", client.encryption().backups().are_enabled().await);
    let mut missing_total = 0;
    for (name, room) in &manifest.rooms {
        if !room.encrypted || !room.members.iter().any(|m| m == user) {
            continue;
        }
        let room_id: matrix_sdk::ruma::OwnedRoomId = room.room_id.parse()?;
        let Some(joined) = client.get_room(&room_id) else {
            println!("check-restore: {name}: room not visible to the fresh device");
            missing_total += room.events.len();
            continue;
        };
        if let Err(e) = client.encryption().backups().download_room_keys_for_room(&room_id).await {
            println!("check-restore: {name}: downloading the room keys from the backup failed: {e}");
        }
        let mut options = MessagesOptions::backward();
        options.limit = 500u32.into();
        let messages = joined.messages(options).await?;
        let mut decrypted = BTreeSet::new();
        let mut utd = BTreeSet::new();
        for event in &messages.chunk {
            let Some(id) = event.event_id() else { continue };
            match event.kind {
                TimelineEventKind::UnableToDecrypt { .. } => utd.insert(id.to_string()),
                _ => decrypted.insert(id.to_string()),
            };
        }
        let expected: Vec<_> = room.events.iter().filter(|(k, _)| *k != "to-redact" && *k != "redaction").collect();
        let missing: Vec<&str> = expected.iter().filter(|(_, e)| !decrypted.contains(&e.event_id)).map(|(k, _)| k.as_str()).collect();
        println!(
            "check-restore: {name:<14} {}/{} events decrypted ({} undecryptable in the room){}",
            expected.len() - missing.len(),
            expected.len(),
            utd.len(),
            if missing.is_empty() { String::new() } else { format!("; missing: {}", missing.join(", ")) }
        );
        missing_total += missing.len();
    }
    if missing_total > 0 {
        bail!("{missing_total} seeded events did not decrypt on the fresh device");
    }
    println!("check-restore: OK, everything decrypts from the key backup");
    Ok(())
}

/// Test helper (and self-test of `responder`): a fresh device of `user` asks the user's other
/// devices for verification and runs the SAS flow, confirming the emoji without comparing. With
/// `Mode::AcceptOnly` it starts nothing and waits for the other side to start the comparison.
pub async fn request(env: &Env, dirs: &Dirs, user: &str, mode: Mode, delay: Duration) -> Result<()> {
    let mas = Mas::connect(env).await?;
    let device = format!("VERIFY{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs());
    let dir = dirs.user_state(&format!("{user}-verify"));
    let _ = std::fs::remove_dir_all(&dir);
    let opened = open(env, Some(&mas), user, &device, &dir, true).await?;
    let outcome = request_flow(&opened.client, mode, delay).await;
    let _ = mas.revoke(&opened.personal_session_id).await;
    drop(opened);
    let _ = std::fs::remove_dir_all(&dir);
    outcome
}

async fn request_flow(client: &Client, mode: Mode, delay: Duration) -> Result<()> {
    client.sync_once(SyncSettings::default()).await?;
    let syncer = client.clone();
    let sync_task = tokio::spawn(async move { syncer.sync(SyncSettings::default()).await });
    let result = tokio::time::timeout(Duration::from_secs(60) + delay, async {
        let own = client.user_id().context("no user id")?.to_owned();
        println!("verify-request: SIGNED IN as device {}", client.device_id().context("no device id")?);
        // the other devices only answer a request of a device they know: give them the time to learn this one
        tokio::time::sleep(delay).await;
        let identity = client.encryption().request_user_identity(&own).await?.context("the user has no cross-signing identity")?;
        let request = identity.request_verification_with_methods(methods(mode)).await?;
        println!("verify-request: REQUESTED ({mode:?})");
        drive(request, mode, "verify-request").await
    })
    .await;
    sync_task.abort();
    result.unwrap_or_else(|_| bail!("no answer to the verification request within 60s"))
}

#[cfg(test)]
mod tests {
    use super::symbols_line;

    #[test]
    fn the_emoji_line_has_the_symbols_in_order_and_none_for_a_numbers_only_comparison() {
        assert_eq!(symbols_line(Some(vec!["🐶", "🔑", "🌹"])), "🐶 🔑 🌹");
        assert_eq!(symbols_line(None), "none");
    }
}
