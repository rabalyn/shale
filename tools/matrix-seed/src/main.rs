//! Seeds the Matrix test stack (rabalyn/shale#757, epic #764). Subcommands: `seed [--force]`,
//! `seed-notify`, `seed-send` (#862), `seed-stack` (the local stack, DEV-178), `seed-bulk` (#1448), `receipt-seen`, `status`, `verify-responder`, `sign-device`, `check-restore`, `scratch-room`, `scratch-send`, `scratch-edit`,
//! `scratch-redact`, `scratch-clean` (a room of bob's own for tests that change messages, rabalyn/shale#827); gaia-ansible runs it
//! (`playbooks/matrix-test-seed.yml`).
// matrix-sdk's futures nest deep enough for `tokio::spawn`'s Send check
#![recursion_limit = "256"]

mod bulk;
mod client;
mod envfile;
mod manifest;
mod mas;
mod notify;
mod scratch;
mod seed;
mod send;
mod stack;
mod testfiles;
mod verify;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use client::Dirs;

#[derive(Parser)]
#[command(about = "Seeds the Matrix test stack with users, encrypted rooms, history and a key backup")]
struct Cli {
    /// The test-values file written by gaia-ansible (default <config dir>/matrix-env.env; `env-tests.sh` sets the variable to the
    /// file it sourced, in the CI job container `/etc/shale-test/matrix-env.env`, #975)
    #[arg(long, global = true, env = "SHALE_MATRIX_TEST_ENV_FILE")]
    env_file: Option<PathBuf>,
    /// Where the recovery key, the manifest and the seed env file go (default ~/.config/shale-test; `env-tests.sh` sets
    /// the variable to the folder of the `matrix-seed.env` it sourced, in the CI job container `/etc/shale-test/seed`, #975)
    #[arg(long, global = true, env = "SHALE_MATRIX_TEST_CONFIG_DIR")]
    config_dir: Option<PathBuf>,
    /// Per-user stores and sessions (default ~/.cache/shale-test/matrix-seed; `env-tests.sh` sets the variable to a kept folder in the
    /// CI job container, where the CI tenant's own sessions are, #1103)
    #[arg(long, global = true, env = "SHALE_MATRIX_TEST_STATE_DIR")]
    state_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create users, rooms and history (idempotent; `--force` starts over after a stack reset)
    Seed {
        #[arg(long)]
        force: bool,
    },
    /// Add what is missing of the notification-settings rooms (a muted one and a mentions-only one, with alice's
    /// push rules) to a seeded stack, without a reset (`seed` includes them)
    SeedNotify,
    /// Add what is missing for the env tests of sending (#862): a bob whom alice has verified, a second device of bob
    /// that nobody signed, a second encrypted room and an unencrypted one (when the server allows it); `seed` includes it
    SeedSend,
    /// The local stack of `tests/matrix-env` (DEV-178, login by password): cross-signing and the key backup of alice, and one encrypted room of
    /// alice and bob; alice's seeding device stays for `verify-responder`. Not the rooms of `seed`
    SeedStack,
    /// The encrypted rooms of the large seeding of the memory measurement (#1448): makes the rooms and messages that a plan file (JSON, from
    /// `scripts/perf-memory/seed`) names and the stack does not hold yet; needs `seed-stack` first. Exit status 3: `max_new` ran out
    SeedBulk {
        #[arg(long)]
        plan: PathBuf,
    },
    /// Bob waits for the public read receipt of alice on an event and prints `receipt: seen` or `receipt: none` (#862)
    ReceiptSeen {
        #[arg(long)]
        room: String,
        #[arg(long)]
        event: String,
        #[arg(long, default_value_t = 20)]
        wait_secs: u64,
    },
    /// Print what is seeded (room ids and names, no secrets)
    Status,
    /// Log in as the user's seeding device, accept a SAS verification from another device of the
    /// user and confirm the emoji without comparing (test-only), then exit
    VerifyResponder {
        #[arg(long, default_value = "alice")]
        user: String,
        #[arg(long, default_value_t = 600)]
        timeout_secs: u64,
        /// `start`: start the comparison once ready; `accept-only`: announce Element X's methods and wait for the
        /// other side to start it
        #[arg(long, value_enum, default_value = "start")]
        mode: verify::Mode,
    },
    /// Test helper: a fresh device of the user requests verification from its other devices
    /// (against a running `verify-responder`) and runs the SAS flow
    VerifyRequest {
        #[arg(long, default_value = "alice")]
        user: String,
        /// `start`: start the comparison once the other device accepted; `accept-only`: wait for it to start
        #[arg(long, value_enum, default_value = "start")]
        mode: verify::Mode,
        /// seconds to wait after signing in before asking, so that the other devices know this one
        #[arg(long, default_value_t = 0)]
        delay_secs: u64,
    },
    /// Test helper: the seeding device signs another device of the user without a comparison, as some clients let a person do by hand
    SignDevice {
        #[arg(long, default_value = "alice")]
        user: String,
        /// the id of the device to sign
        #[arg(long)]
        device: String,
    },
    /// A fresh device restores from the key backup with the recovery key and decrypts the history
    CheckRestore {
        #[arg(long, default_value = "alice")]
        user: String,
    },
    /// Bob makes an encrypted room of his own and invites alice (printed as `room: …`), for tests that change messages
    ScratchRoom,
    /// Bob and alice leave and forget the scratch rooms of earlier runs (older than an hour, or all with `--all`)
    ScratchClean {
        #[arg(long)]
        all: bool,
    },
    /// Bob sends a text message to a scratch room (printed as `event: …`)
    ScratchSend {
        #[arg(long)]
        room: String,
        #[arg(long)]
        text: String,
    },
    /// Bob replaces the text of one of his messages in a scratch room
    ScratchEdit {
        #[arg(long)]
        room: String,
        #[arg(long)]
        event: String,
        #[arg(long)]
        text: String,
    },
    /// Bob deletes one of his messages in a scratch room
    ScratchRedact {
        #[arg(long)]
        room: String,
        #[arg(long)]
        event: String,
    },
}

fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?))
}

fn status(dirs: &Dirs) -> Result<()> {
    let manifest = manifest::Manifest::read(&dirs.manifest()).context("not seeded (no manifest)")?;
    println!("homeserver {} ({}), seeded at unix time {}", manifest.homeserver, manifest.server_name, manifest.seeded_at_unix);
    for (name, user) in &manifest.users {
        println!("user {name}: {} device {}", user.user_id, user.device_id);
    }
    for (key, room) in &manifest.rooms {
        println!("room {key:<14} {} {:<22} {} events", room.room_id, room.name.as_deref().unwrap_or("(direct chat)"), room.events.len());
    }
    println!("recovery key file {}: {}", dirs.recovery_key("alice").display(), if dirs.recovery_key("alice").exists() { "present" } else { "MISSING" });
    for note in &manifest.notes {
        println!("note: {note}");
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let home = home()?;
    let dirs = Dirs { config: cli.config_dir.unwrap_or_else(|| home.join(".config/shale-test")), state: cli.state_dir.unwrap_or_else(|| home.join(".cache/shale-test/matrix-seed")) };
    let env_file = cli.env_file.unwrap_or_else(|| dirs.config.join("matrix-env.env"));
    match cli.command {
        Command::Status => status(&dirs),
        Command::SeedNotify => notify::seed_notify(&envfile::Env::load(&env_file)?, &dirs).await,
        Command::SeedStack => stack::seed_stack(&envfile::Env::load(&env_file)?, &dirs).await,
        Command::SeedBulk { plan } => {
            if !bulk::seed_bulk(&envfile::Env::load(&env_file)?, &dirs, &plan).await? {
                std::process::exit(3);
            }
            Ok(())
        }
        Command::SeedSend => send::seed_send(&envfile::Env::load(&env_file)?, &dirs).await,
        Command::ReceiptSeen { room, event, wait_secs } => send::receipt_seen(&envfile::Env::load(&env_file)?, &dirs, &room, &event, Duration::from_secs(wait_secs)).await,
        Command::Seed { force } => seed::seed(&envfile::Env::load(&env_file)?, &dirs, force).await,
        Command::VerifyResponder { user, timeout_secs, mode } => verify::responder(&envfile::Env::load(&env_file)?, &dirs, &user, Duration::from_secs(timeout_secs), mode).await,
        Command::VerifyRequest { user, mode, delay_secs } => verify::request(&envfile::Env::load(&env_file)?, &dirs, &user, mode, Duration::from_secs(delay_secs)).await,
        Command::SignDevice { user, device } => verify::sign_device(&envfile::Env::load(&env_file)?, &dirs, &user, &device).await,
        Command::CheckRestore { user } => verify::check_restore(&envfile::Env::load(&env_file)?, &dirs, &user).await,
        Command::ScratchRoom => scratch::make_room(&envfile::Env::load(&env_file)?, &dirs).await,
        Command::ScratchClean { all } => scratch::clean(&envfile::Env::load(&env_file)?, &dirs, all).await,
        Command::ScratchSend { room, text } => scratch::send(&envfile::Env::load(&env_file)?, &dirs, &room, &text).await,
        Command::ScratchEdit { room, event, text } => scratch::edit(&envfile::Env::load(&env_file)?, &dirs, &room, &event, &text).await,
        Command::ScratchRedact { room, event } => scratch::redact(&envfile::Env::load(&env_file)?, &dirs, &room, &event).await,
    }
}
