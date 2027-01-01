//! The login of one transfer (SEC-122): git asks Shale over the askpass channel, and Shale asks the person's credential helpers, with a
//! local `git credential fill` in the vault.

use super::super::askpass_channel::{self, Lease};
use super::super::credentials::{self, Prompt};
use super::super::login::{self, Login};
use super::super::{Git, Out};
use crate::secret::Secret;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// The start of git's own line that the server took none of the login. What the server prints stands behind `remote: `.
const REFUSED: &str = "fatal: Authentication failed for ";

/// What answers the questions of the git of one transfer, for the server of its address only.
pub(super) struct Desk {
    git: Git,
    vault: PathBuf,
    address: String,
    /// the login, once it was asked for; `Some(None)`: there is none
    login: Mutex<Option<Option<Login>>>,
    /// why the login could not be worked out, when that is so
    failed: Mutex<Option<String>>,
}

impl Desk {
    pub fn new(git: &Git, vault: &Path, address: &str) -> Arc<Desk> {
        Arc::new(Desk { git: git.clone(), vault: vault.to_path_buf(), address: address.to_string(), login: Mutex::new(None), failed: Mutex::new(None) })
    }

    /// The right of one run to ask this desk; `None` for an address that has no login over http.
    pub fn lease(self: &Arc<Desk>) -> std::io::Result<Option<Lease>> {
        let Some(server) = credentials::server_key(&self.address) else { return Ok(None) };
        let desk = Arc::clone(self);
        askpass_channel::lease_with(&server, Arc::new(move |prompt: &Prompt| desk.answer(prompt))).map(Some)
    }

    fn answer(&self, prompt: &Prompt) -> Option<Secret> {
        let mut kept = self.login.lock().unwrap_or_else(PoisonError::into_inner);
        let login = kept
            .get_or_insert_with(|| {
                login::fill(&self.git, &self.vault, &self.address, None).unwrap_or_else(|why| {
                    *self.failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
                    None
                })
            })
            .as_ref()?;
        if !prompt.password {
            return Some(Secret::new(&login.username));
        }
        prompt.user.as_ref().is_none_or(|u| crate::media::percent_decode(u) == login.username).then(|| login.password.clone())
    }

    /// Tell the helpers what became of the login that this run used, when it used one. A sentence for the person when a refused login stays
    /// stored, or when Shale could not work the login out.
    pub fn settle(&self, out: &Out) -> Option<String> {
        if let Some(why) = self.failed.lock().unwrap_or_else(PoisonError::into_inner).take().filter(|_| !out.ok) {
            let server = credentials::server_key(&self.address).unwrap_or_default();
            return Some(format!("Shale could not hand over the password for {server}: {why}"));
        }
        let kept = self.login.lock().unwrap_or_else(PoisonError::into_inner).take();
        let login = kept.flatten()?;
        if out.ok {
            login::approve(&self.git, &self.vault, &login);
        } else if out.stderr.lines().any(|l| l.starts_with(REFUSED)) {
            return login::reject(&self.git, &self.vault, &login);
        }
        None
    }
}
