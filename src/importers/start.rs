//! The one way an import is started (EXT-144): the menu entry, the palette entry, the dialog and the command
//! `shale import <addon-id>/<id> <source> --folder <new folder>` (CLI-039) all end here, with the same checks in the same order:
//! the new folder, the input (EXT-145), the helper in its sandbox (EXT-146), the plan, and the write (EXT-147). Choosing the new folder is
//! the consent for this one run: nothing is stored and no grant dialog appears (EXT-147 point 1).

use super::catalog::Importer;
use super::input::{self, Prepared};
use super::run::{self, Collected, Control, Job, Stop};
use super::write;
use crate::extension::app::Launchers;
use crate::vault::rel_to_string;
use shale_source_protocol::{Capabilities, ImporterSummary};
use std::path::{Path, PathBuf};

/// What an import needs of the system besides what the person chose.
pub struct World<'a> {
    pub launchers: &'a dyn Launchers,
    /// the data folder (`userdirs::data_dir()`): the add-on's own folder with the run's output folder is below it (EXT-022)
    pub data_root: &'a Path,
    /// where private temporary folders are made (`userdirs::temp_dir()`)
    pub temp: &'a Path,
}

/// What the person chose: the importer, the source, the new folder and whether to only look.
pub struct Request<'a> {
    pub importer: &'a Importer,
    pub source: &'a Path,
    pub vault_root: &'a Path,
    /// the new folder, from the vault root
    pub folder: &'a Path,
    /// read and convert everything and say what would be made, writing nothing
    pub dry_run: bool,
}

/// What an import did (or, for a dry run, would do).
#[derive(Debug)]
pub struct Done {
    /// the new folder, `/` between the parts
    pub folder: String,
    pub summary: ImporterSummary,
    pub notes: usize,
    pub media: usize,
    pub dry_run: bool,
}

/// The output folder of a run, removed when it is dropped, also after an error (EXT-145).
struct Output(PathBuf);

impl Output {
    /// A new private folder below the core's own place for the add-on (`launch::host_dir`, EXT-480): on disk, where the temporary folder of
    /// many Linux systems is memory and an import holds large media. On Windows below `temp`, because the sandbox there confines no
    /// program that writes outside it (SEC-060) and it is on disk. What a run left behind that did not end is removed after a week.
    fn make(data_root: &Path, temp: &Path, id: &str) -> Result<Output, String> {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
        let parent = if cfg!(windows) { temp.to_path_buf() } else { crate::extension::launch::host_dir(data_root, id) };
        std::fs::create_dir_all(&parent).map_err(|e| format!("{} could not be made ({e})", parent.display()))?;
        let base = crate::fsutil::private_temp_root_in(&parent, "shale-importer-out").map_err(|e| format!("no private folder for the import ({e})"))?;
        if !cfg!(windows) {
            remove_left_behind(&base);
        }
        let dir = base.join(format!("run-{}-{nanos}-{n}", std::process::id()));
        crate::fsutil::create_private_dir_new(&dir).map_err(|e| format!("{} could not be made ({e})", dir.display()))?;
        Ok(Output(dir))
    }
}

/// Remove the output folders below `base` that are older than a week: of a run that was killed.
fn remove_left_behind(base: &Path) {
    const WEEK: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);
    for entry in std::fs::read_dir(base).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|age| age > WEEK));
        if old && entry.file_name().to_string_lossy().starts_with("run-") {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Ask the helper for the proposals, checked.
fn read(world: &World, req: &Request, prepared: &Prepared, output: &Output, control: &mut dyn Control) -> Result<Collected, Stop> {
    // an importer reads a folder: no network and no program, whatever its manifest says (EXT-146)
    let mut launcher = world.launchers.importer(&req.importer.addon, req.importer.helper.clone(), Capabilities::default(), &prepared.dir, &output.0).map_err(|e| Stop::Failed(format!("the importer could not be started: {e}")))?;
    let folder_name = req.folder.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    run::run(&Job { importer: req.importer, input: &prepared.dir, output: &output.0, folder_name: &folder_name, source_name: &prepared.name, left_out: &prepared.left_out }, launcher.as_mut(), control)
}

/// Run the import `req`. The new folder must not exist yet; a refusal or an error before the write leaves the vault as it was.
pub fn start(world: &World, req: &Request, control: &mut dyn Control) -> Result<Done, Stop> {
    // an add-on that is switched off runs nothing, not even the importer the person asked for
    if let Some(why) = req.importer.off_reason() {
        return Err(Stop::Failed(why));
    }
    if req.folder.as_os_str().is_empty() {
        return Err(Stop::Failed("the import needs a folder of its own (name a new folder, not the vault itself)".into()));
    }
    if req.vault_root.join(req.folder).exists() {
        return Err(Stop::Failed(format!("the folder “{}” is in the vault already: choose a folder that is not there, so that nothing is replaced", rel_to_string(req.folder))));
    }
    // the checked input and the output folder live until the write is done: the files of the proposals are in them
    let prepared = input::prepare(req.source, &req.importer.decl, world.temp).map_err(Stop::Failed)?;
    let output = Output::make(world.data_root, world.temp, &req.importer.addon).map_err(Stop::Failed)?;
    let collected = read(world, req, &prepared, &output, control)?;
    if control.cancelled() {
        return Err(Stop::Cancelled);
    }
    // neither the window's job (a worker) nor the command line is the window's thread: the candidates are read (IMP-101); the command line holds
    // the exclusive vault lock for the whole run, which the helper's run is under as well
    let plan = write::plan(&collected, req.vault_root, req.folder, &crate::media::dedup::Reuse::Read).map_err(Stop::Failed)?;
    if !req.dry_run {
        write::write(&plan, req.vault_root).map_err(Stop::Failed)?;
    }
    let (notes, media) = plan.counts();
    Ok(Done { folder: rel_to_string(req.folder), summary: plan.summary, notes, media, dry_run: req.dry_run })
}

/// What this system gives the importers: the installed add-ons, how their helpers are started, and the folders. The command line and the
/// window both hold one (`actions::Env::importers`); a test makes its own.
pub struct System {
    pub installer: Box<dyn crate::extension::package::installer::Installer + Send>,
    pub launchers: Box<dyn Launchers + Send>,
    /// the data folder (`userdirs::data_dir()`)
    pub data_root: PathBuf,
    /// where private temporary folders are made
    pub temp: PathBuf,
}

impl System {
    /// The installed add-ons and the sandbox launchers of this system (EXT-086, EXT-107).
    pub fn real() -> System {
        let temp = crate::userdirs::temp_dir();
        let data_root = crate::userdirs::data_dir().unwrap_or_else(|| temp.join("shale-data"));
        System { installer: crate::extension::app::system_installer(&data_root), launchers: crate::extension::app::system_launchers(&data_root), data_root, temp }
    }

    /// The importers of the installed add-ons, each on or off by `enabled`, the add-ons that are switched on (EXT-144).
    pub fn importers(&self, enabled: &[String]) -> Vec<Importer> {
        super::catalog::list(self.installer.as_ref(), enabled)
    }

    pub fn world(&self) -> World<'_> {
        World { launchers: self.launchers.as_ref(), data_root: &self.data_root, temp: &self.temp }
    }
}
