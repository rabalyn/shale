//! Where installed packages live and how one is installed (EXT-081): a program folder per add-on and version below
//! `<data>/shale/addon-programs/`, apart from the add-on's own data folder (EXT-022); the version in use is named by
//! the add-ons state. An install verifies and unpacks into a staging folder, moves it into place and writes the state
//! last; a failure at any step leaves the version that was installed.

use super::compat::widened;
use super::file::{verify_and_unpack, Context, Downloaded, Expected};
use super::state::AddonsState;
use super::target::Target;
use shale_source_protocol::Manifest;
use std::path::{Path, PathBuf};

const STAGING: &str = ".staging";

/// A package that is verified and unpacked and waits to be put in place: after the person said yes to what it
/// adds (EXT-028), or right away.
#[derive(Debug)]
pub struct Staged {
    pub id: String,
    pub version: String,
    pub target: Target,
    pub manifest: Manifest,
    /// The staging folder it is in.
    pub dir: PathBuf,
    /// The capabilities this version has on that the installed one has off (EXT-028); empty for a first install.
    pub added: Vec<&'static str>,
}

/// An add-on that is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    pub id: String,
    pub version: String,
    /// Its helper executable.
    pub helper: PathBuf,
}

/// What an install did.
#[derive(Debug)]
pub enum Outcome {
    Installed(Installed),
    /// The update widens the capabilities: nothing is installed until the person agrees (`confirm`) or not (`cancel`).
    AsksAgain(Staged),
}

/// The programs and the state below one data folder (`userdirs::data_dir()`).
#[derive(Clone, Debug)]
pub struct Store {
    data_root: PathBuf,
}

impl Store {
    pub fn new(data_root: PathBuf) -> Store {
        Store { data_root }
    }

    /// `<data>/shale/addon-programs`
    pub fn programs_dir(&self) -> PathBuf {
        self.data_root.join("shale").join("addon-programs")
    }

    /// `<data>/shale/addon-programs/<id>/<ver>`
    pub fn program_dir(&self, id: &str, version: &str) -> PathBuf {
        self.programs_dir().join(id).join(version)
    }

    /// `<data>/shale/addons-state.json`
    pub fn state_path(&self) -> PathBuf {
        self.data_root.join("shale").join("addons-state.json")
    }

    pub fn state(&self) -> Result<AddonsState, String> {
        AddonsState::load(&self.state_path())
    }

    /// The helper of the installed version of `id`, when there is one.
    pub fn helper(&self, id: &str, target: Target) -> Option<PathBuf> {
        let version = self.state().ok()?.installed.get(id)?.clone();
        let helper = self.program_dir(id, &version).join(target.helper_name(id));
        std::fs::symlink_metadata(&helper).ok()?.is_file().then_some(helper)
    }

    /// The manifest of the installed version of `id`, when there is one and it reads.
    pub fn manifest_of(&self, id: &str) -> Option<Manifest> {
        let version = self.state().ok()?.installed.get(id)?.clone();
        let text = crate::fsutil::read_small_to_string(self.program_dir(id, &version).join("manifest.toml"), 256 << 10)?;
        toml::from_str(&text).ok()
    }

    /// Verify and unpack a download into the staging folder of its add-on. The download is deleted whatever the result,
    /// and an error leaves no staging folder and the installed version as it was.
    pub fn stage(&self, exp: &Expected, files: &Downloaded, ctx: &Context) -> Result<Staged, String> {
        let staged = self.stage_checked(exp, files, ctx);
        files.delete();
        staged
    }

    fn stage_checked(&self, exp: &Expected, files: &Downloaded, ctx: &Context) -> Result<Staged, String> {
        if !exp.target.downloads() {
            return Err(format!("add-ons for {} are not downloaded: their helpers are part of the app and update with it", exp.target.name()));
        }
        exp.check()?;
        let state = self.state()?;
        let id_dir = self.programs_dir().join(exp.id);
        let dir = id_dir.join(STAGING);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("{} could not be removed ({e})", dir.display()))?;
        }
        std::fs::create_dir_all(&id_dir).map_err(|e| format!("{} could not be made ({e})", id_dir.display()))?;
        let unpacked = verify_and_unpack(exp, files, ctx, &dir)?;
        let installed = state.installed.contains_key(exp.id).then(|| self.manifest_of(exp.id)).flatten();
        let added = installed.map(|old| widened(&old.capabilities, &unpacked.manifest.capabilities)).unwrap_or_default();
        Ok(Staged { id: exp.id.to_string(), version: exp.version.to_string(), target: exp.target, manifest: unpacked.manifest, dir, added })
    }

    /// Put a staged package in place: it becomes the installed version of its add-on and the older versions go.
    /// Whatever fails puts everything back as it was.
    pub fn commit(&self, staged: Staged) -> Result<Installed, String> {
        let result = self.place(&staged);
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&staged.dir);
        }
        result
    }

    fn place(&self, staged: &Staged) -> Result<Installed, String> {
        let mut state = self.state()?;
        let id_dir = self.programs_dir().join(&staged.id);
        let final_dir = self.program_dir(&staged.id, &staged.version);
        let aside = id_dir.join(format!(".old-{}", staged.version));
        let had = final_dir.exists();
        if had {
            let _ = std::fs::remove_dir_all(&aside);
            crate::fsutil::rename_noreplace(&final_dir, &aside).map_err(|e| format!("the installed version could not be put aside ({e})"))?;
        }
        let undo = |placed: bool| {
            if placed {
                let _ = std::fs::remove_dir_all(&final_dir);
            }
            if had {
                let _ = crate::fsutil::rename_noreplace(&aside, &final_dir);
            }
        };
        if let Err(e) = crate::fsutil::rename_noreplace(&staged.dir, &final_dir) {
            undo(false);
            return Err(format!("the add-on could not be put in place ({e}); the installed version stays"));
        }
        state.installed.insert(staged.id.clone(), staged.version.clone());
        if let Err(e) = state.save(&self.state_path()) {
            undo(true);
            return Err(format!("{e}; the installed version stays"));
        }
        let _ = std::fs::remove_dir_all(&aside);
        remove_other_versions(&id_dir, &staged.version);
        Ok(Installed { id: staged.id.clone(), version: staged.version.clone(), helper: final_dir.join(staged.target.helper_name(&staged.id)) })
    }

    /// Delete a staged package (the person said no, EXT-028).
    pub fn discard(&self, staged: Staged) {
        let _ = std::fs::remove_dir_all(&staged.dir);
    }

    /// Stage a download and, unless it widens the capabilities of the installed version and `consent` is not given
    /// (EXT-028), install it.
    pub fn install(&self, exp: &Expected, files: &Downloaded, ctx: &Context, consent: bool) -> Result<Outcome, String> {
        let staged = self.stage(exp, files, ctx)?;
        if !staged.added.is_empty() && !consent {
            return Ok(Outcome::AsksAgain(staged));
        }
        self.commit(staged).map(Outcome::Installed)
    }

    /// Remove what a crash or a failure left: staging folders, folders put aside, and versions the state does not name.
    pub fn clean(&self) -> Result<(), String> {
        let state = self.state()?;
        let Ok(ids) = std::fs::read_dir(self.programs_dir()) else { return Ok(()) };
        for id in ids.flatten() {
            let path = id.path();
            match id.file_name().to_str().and_then(|n| state.installed.get(n)) {
                Some(version) => remove_other_versions(&path, version),
                None => {
                    let _ = std::fs::remove_dir_all(&path);
                }
            }
        }
        Ok(())
    }
}

/// Everything in the folder of an add-on except the folder of `keep`.
fn remove_other_versions(id_dir: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(id_dir) else { return };
    for e in entries.flatten() {
        if e.file_name().to_str() != Some(keep) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}
