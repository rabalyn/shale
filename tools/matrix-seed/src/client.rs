//! Matrix clients of the seeding users, each with a persistent store (so its device and keys survive).

use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use matrix_sdk::authentication::matrix::MatrixSession;
use matrix_sdk::config::SyncSettings;
use matrix_sdk::{Client, SessionMeta, SessionTokens};
use serde::{Deserialize, Serialize};

use crate::envfile::Env;
use crate::mas::Mas;

/// Where the tool keeps its files.
#[derive(Debug, Clone)]
pub struct Dirs {
    /// test values (the env file, the recovery key, the manifest): `~/.config/shale-test`
    pub config: PathBuf,
    /// per-user stores and sessions: `~/.cache/shale-test/matrix-seed`
    pub state: PathBuf,
}

impl Dirs {
    pub fn manifest(&self) -> PathBuf {
        self.config.join("matrix-seed.json")
    }
    pub fn seed_env(&self) -> PathBuf {
        self.config.join("matrix-seed.env")
    }
    pub fn recovery_key(&self, user: &str) -> PathBuf {
        self.config.join(format!("matrix-recovery-{user}.key"))
    }
    pub fn user_state(&self, name: &str) -> PathBuf {
        self.state.join(name)
    }
}

/// Writes a file readable by the owner only.
pub fn write_private(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path).with_context(|| format!("cannot write {}", path.display()))?;
    std::io::Write::write_all(&mut file, content.as_bytes())?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct SavedSession {
    user_id: String,
    device_id: String,
    access_token: String,
    personal_session_id: String,
}

pub struct Opened {
    pub client: Client,
    pub user_id: String,
    pub device_id: String,
    pub personal_session_id: String,
}

async fn build(env: &Env, dir: &Path) -> Result<Client> {
    std::fs::create_dir_all(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    Client::builder().homeserver_url(&env.homeserver).sqlite_store(dir.join("store"), None).build().await.context("cannot build the Matrix client")
}

async fn restore(client: &Client, saved: &SavedSession) -> Result<()> {
    let session = MatrixSession { meta: SessionMeta { user_id: saved.user_id.parse()?, device_id: saved.device_id.as_str().into() }, tokens: SessionTokens { access_token: saved.access_token.clone(), refresh_token: None } };
    client.restore_session(session).await?;
    Ok(())
}

/// Opens (or, with `create`, first creates) the client of `name` with the given device in `dir`.
/// A saved session is reused as is: its device must not be recreated, or its keys would be lost.
pub async fn open(env: &Env, mas: Option<&Mas>, name: &str, device: &str, dir: &Path, create: bool) -> Result<Opened> {
    let session_file = dir.join("session.json");
    if let Ok(text) = std::fs::read_to_string(&session_file) {
        let saved: SavedSession = serde_json::from_str(&text)?;
        let client = build(env, dir).await?;
        restore(&client, &saved).await?;
        if client.whoami().await.is_err() {
            bail!("the saved session of {name} is not valid any more (stack reset?): run `matrix-seed seed --force`");
        }
        return Ok(Opened { client, user_id: saved.user_id, device_id: saved.device_id, personal_session_id: saved.personal_session_id });
    }
    if !create {
        bail!("{name} has no saved session in {}: run `matrix-seed seed` first", dir.display());
    }
    let mas = mas.context("MAS access needed to create a session")?;
    let localpart = env.users.get(name).with_context(|| format!("unknown test user {name}"))?;
    let mas_id = mas.ensure_user(localpart).await?;
    let personal = mas.personal_session(&mas_id, device, None).await?;
    let saved = SavedSession { user_id: format!("@{localpart}:{}", env.server_name), device_id: device.to_string(), access_token: personal.token.expose().to_string(), personal_session_id: personal.id };
    write_private(&session_file, &serde_json::to_string(&saved)?)?;
    let client = build(env, dir).await?;
    restore(&client, &saved).await?;
    client.whoami().await.context("the new session does not work")?;
    Ok(Opened { client, user_id: saved.user_id, device_id: saved.device_id, personal_session_id: saved.personal_session_id })
}

/// One sync round: picks up what happened and the to-device messages (keys) for this client.
pub async fn sync_round(clients: &[&Client]) -> Result<()> {
    for client in clients {
        client.sync_once(SyncSettings::default().timeout(Duration::from_millis(300))).await?;
    }
    Ok(())
}

/// Several rounds, so room keys and memberships have reached everyone.
pub async fn settle(clients: &[&Client]) -> Result<()> {
    for _ in 0..3 {
        sync_round(clients).await?;
    }
    Ok(())
}
