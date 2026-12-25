//! The form of the Paperless settings (DMS-025 to DMS-029): what is typed, kept apart from what is saved until Save checks it, and
//! the test of the connection as a task that the page polls. The page itself is `settings/paperless.rs`.

use super::client::Error;
use super::settings::{self, Checked, PaperlessVault, Pick};
use crate::busy::{Job, Key};
use crate::secret::Secret;
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;

/// The test of the connection as a task of the busy registry (DMS-028).
pub const PAPERLESS_CHECK: Key = Key::new("paperless-check");

/// What the window knows of the Paperless settings.
#[derive(Default)]
pub struct DmsState {
    /// the prefix Paperless has in the registry of link sources; none while it is not listed
    pub(crate) listed: Option<String>,
    pub form: Option<Form>,
    /// the downloads that run, each with the placeholder link that waits in a note (DMS-040)
    pub downloads: Vec<super::fetch::Running>,
    /// downloads that have arrived and wait for the lock on the vault's files: the file is kept (the temporary file stays) and written in a
    /// later frame (SYNC-147, #1367)
    pub(crate) arrived: Vec<(super::fetch::Running, super::seam::Blob)>,
    /// uploads that are done and whose origin and link wait for the lock on the vault's files: the document id and the checksum
    pub(crate) uploaded: Vec<(super::upload_ui::Running, u64, String)>,
    /// the previews of Paperless links that were read, and the reads that run (DMS-059)
    pub(crate) previews: super::links::Previews,
    /// the dialog "Rewrite Paperless links" while it is open (DMS-060)
    pub(crate) rewrite: Option<super::rewrite::Dialog>,
    /// the uploads that run (DMS-055)
    pub uploads: Vec<super::upload_ui::Running>,
    /// questions that came while another dialog was open: a file that the server has already (DMS-050); shown when none is
    pub asks: Vec<super::upload_ui::Ask>,
}

impl DmsState {
    /// Downloads wait for a note and uploads for their file and note: they follow to the new paths, below the vault folder `root`.
    pub(crate) fn moved(&mut self, root: &Path, remap: &dyn Fn(&Path) -> Option<PathBuf>) {
        let downloads = self.downloads.iter_mut().chain(self.arrived.iter_mut().map(|(r, _)| r));
        for r in downloads {
            if let Some(to) = remap(&r.note) {
                r.note = to;
            }
        }
        let uploads = self.uploads.iter_mut().map(|r| &mut r.request).chain(self.uploaded.iter_mut().map(|(r, _, _)| &mut r.request));
        for request in uploads.chain(self.asks.iter_mut().map(|a| &mut a.request)) {
            if let Some(to) = remap(&request.rel) {
                request.abs = root.join(&to);
                request.rel = to;
            }
            if let Some((note, _)) = &mut request.local {
                if let Some(to) = remap(note) {
                    *note = to;
                }
            }
        }
    }
}

/// The typed values of one vault's page.
pub struct Form {
    /// the vault this form was made for (a form of another vault is made again)
    pub vault: PathBuf,
    pub url: String,
    /// one alias per line
    pub aliases: String,
    pub prefix: String,
    pub pick: Pick,
    /// the token typed now; empty: the saved one stays
    pub token: Secret,
    pub problem: Option<String>,
    pub(crate) check: Option<Job<Result<Checked, Error>>>,
    /// the lines of the last test, or its error in words
    pub checked: Option<Result<Vec<String>, String>>,
}

impl Form {
    pub fn from_saved(vault: &Path, saved: &PaperlessVault) -> Form {
        Form { vault: vault.to_path_buf(), url: saved.url.clone(), aliases: saved.aliases.join("\n"), prefix: saved.prefix_or_default().to_string(), pick: saved.pick, token: Secret::default(), problem: None, check: None, checked: None }
    }

    /// The settings the typed values make, or what is wrong with them in words (DMS-027, DMS-029).
    pub fn built(&self) -> Result<PaperlessVault, String> {
        if self.url.trim().is_empty() {
            // no address: no server (the other fields are kept as they are)
            return Ok(PaperlessVault { url: String::new(), aliases: Vec::new(), prefix: settings::clean_prefix(&self.prefix)?, pick: self.pick });
        }
        let url = settings::clean_address(&self.url)?;
        let aliases = settings::clean_aliases(&self.aliases, &url)?;
        Ok(PaperlessVault { url, aliases, prefix: settings::clean_prefix(&self.prefix)?, pick: self.pick })
    }

    /// Take in the answer of the test when it has come; true when it did.
    pub fn poll(&mut self) -> bool {
        let Some(job) = &self.check else { return false };
        let answer = match job.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err("The test stopped without an answer.".to_string()),
            Ok(Err(panic)) => Err(panic),
            Ok(Ok(Err(e))) => Err(e.to_string()),
            Ok(Ok(Ok(found))) => Ok(found.lines()),
        };
        self.check = None;
        self.checked = Some(answer);
        true
    }
}

#[cfg(test)]
#[path = "form_tests.rs"]
mod tests;
