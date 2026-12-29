//! A template set built by a `latex` engine (EXT-273, EXT-274, #1239): the host's side of `templates/build`. The archive the host fetched (or the person's folder) is put into the
//! input folder, the helper unpacks it with no network and leaves the **proposed** set in `out/set`, and the host **checks** it ([`check_set`]) before anything of it is taken: every name
//! and place, the kinds of file, the sizes, no link, the manifests. The helper never writes the vault (EXT-138, EXT-147): the host places the checked set (`pdf/tex/import.rs`).
//!
//! The run is the one of `engine/compile` (`run.rs`): the helper is started by the launcher it is given, waited for with a clock the caller controls, told to cancel and ended at its
//! wall limit, and every text it wrote goes through `remote_text`.

use crate::busy::Cancel;
use crate::extension::engine::catalog::Engine;
use crate::extension::engine::folder::InputFolder;
use crate::extension::engine::run::{config, first_error, inert, limit_error, Clock, EngineError, Waited, WallClock, Watch, CANCEL_GRACE};
use crate::extension::host::Host;
use crate::extension::launch::Launcher;
use crate::pdf::tex::sets::{KindManifest, SetMeta, SetSettings};
use serde_json::json;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{
    check_set_file, check_set_id, templates_task_key, EngineOutcome, LatexOptions, SetSummary, TaskProgress, TemplateInput, TemplateRecipe, TemplateSource, TemplatesBuild, TemplatesResult, MAX_SET_BYTES, MAX_SET_FILES, MAX_SET_FILE_BYTES,
    SET_FOLDER, TEMPLATES_BUILD,
};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The largest text of a `kinds/<id>.toml` the host reads.
const MAX_KIND_BYTES: usize = 256 * 1024;

/// What the host asks the helper to build (EXT-273): the input it put into the input folder and what `set.toml` should say of where the set came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplatesRun {
    /// What the input folder holds: the archive `file`, the folder [`shale_source_protocol::INPUT_FOLDER`], or nothing.
    pub input: TemplateInput,
    /// The recipe of the catalogue entry the set is made of; none: the helper discovers what the files are. **The helper has no catalogue**: the host sends what it read from the
    /// add-on's package (`Entry::recipe`), and `entry` of the request is its id.
    pub recipe: Option<TemplateRecipe>,
    /// For a set that is no entry: the recipes it may be recognised as, the first whose signature file is in its `tex/` (`catalogue::recognisable`). Empty for an entry.
    pub known: Vec<TemplateRecipe>,
    pub source: TemplateSource,
    /// A name for a set that is no entry (a repository's name, a file's name).
    pub name: Option<String>,
    /// The day of the import, `YYYY-MM-DD`.
    pub imported_at: String,
    /// The archive has one folder around everything, which is stepped into.
    pub single_root: bool,
}

/// Everything one build needs besides the helper's launcher.
pub struct TemplatesJob {
    pub engine: Engine,
    /// The filled input folder, with a scratch folder; the proposed set lives in its output folder, so it is removed when the proposed set is dropped.
    pub input: InputFolder,
    pub latex: LatexOptions,
    pub run: TemplatesRun,
    /// How long the helper has after Cancel (EXT-225): [`CANCEL_GRACE`], less in a test.
    pub cancel_grace: Duration,
    pub clock: Box<dyn Clock>,
}

impl TemplatesJob {
    pub fn new(engine: Engine, input: InputFolder, latex: LatexOptions, run: TemplatesRun) -> TemplatesJob {
        TemplatesJob { engine, input, latex, run, cancel_grace: CANCEL_GRACE, clock: Box::new(WallClock::start()) }
    }
}

/// A set the helper proposed and the host checked: it is in the output folder of the run, which goes when this is dropped, so place it (copy it) before.
pub struct Proposed {
    pub summary: SetSummary,
    dir: PathBuf,
    /// (the run folder is removed with it)
    _folder: InputFolder,
}

impl std::fmt::Debug for Proposed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proposed").field("summary", &self.summary).field("dir", &self.dir).finish()
    }
}

impl Proposed {
    /// The folder of the proposed set.
    pub fn dir(&self) -> &Path {
        &self.dir
    }
}

/// One `templates/build` (EXT-273): the helper is started by `launcher`, asked with the folders of the input, waited for, ended, and its proposed set checked. `progress` hears each
/// `progress` notification of the helper. The folders of the run are removed when this returns an error.
pub fn build(launcher: Box<dyn Launcher>, job: TemplatesJob, cancel: &Cancel, progress: &dyn Fn(&TaskProgress)) -> Result<Proposed, EngineError> {
    let limits = job.engine.decl.limits;
    let dirs = job.input.dirs().clone();
    let scratch = job.input.scratch().ok_or_else(|| EngineError::Start("the folder for the build has no scratch folder".to_string()))?;
    let run = &job.run;
    let params = TemplatesBuild {
        run: job.input.run().to_string(),
        engine: job.engine.decl.id.clone(),
        in_dir: dirs.input().to_string_lossy().into_owned(),
        out_dir: dirs.output().to_string_lossy().into_owned(),
        scratch_dir: scratch.to_string_lossy().into_owned(),
        input: run.input.clone(),
        entry: run.recipe.as_ref().map(|r| r.id.clone()),
        recipe: run.recipe.clone(),
        known: run.known.clone(),
        source: run.source.clone(),
        name: run.name.clone(),
        imported_at: run.imported_at.clone(),
        single_root: run.single_root,
        wall_seconds: limits.wall_seconds,
        latex: job.latex.clone(),
    };
    params.validate().map_err(|e| EngineError::Rejected(format!("the build was not started: {e}")))?;
    let watch = Watch { clock: job.clock.as_ref(), wall: Duration::from_secs(limits.wall_seconds), grace: job.cancel_grace, cancel, progress };
    let (waited, asked) = {
        let host = Host::new(config(&job.engine.addon), launcher).map_err(|e| EngineError::Start(format!("the add-on could not be started ({e})")))?;
        watch.started(&host)?;
        let pending = host.request(TEMPLATES_BUILD, json!(params));
        watch.answer(&host, &pending, &templates_task_key(&job.engine.addon, &job.engine.decl.id))
        // (the helper is ended here, with the host: its input is closed and, when it does not end, it is killed)
    };
    match waited {
        Waited::Limit => Err(limit_error(watch.wall)),
        Waited::GraceOver => Err(EngineError::Cancelled),
        Waited::Answer(Err(e)) => Err(if asked { EngineError::Cancelled } else { EngineError::Failed { message: inert(&e.message), diagnostics: Vec::new(), log: None } }),
        Waited::Answer(Ok(value)) => take(value, asked, job.input),
    }
}

/// The helper's result as the host takes it (EXT-273, EXT-274): decoded, checked, every text through `remote_text`, and for a done build the proposed set.
fn take(value: serde_json::Value, asked: bool, folder: InputFolder) -> Result<Proposed, EngineError> {
    let result: TemplatesResult = serde_json::from_value(value).map_err(|e| EngineError::Rejected(format!("The add-on's result is not one: {}", inert(&e.to_string()))))?;
    result.validate().map_err(|e| EngineError::Rejected(format!("The add-on's result is not one: {}", inert(&e.to_string()))))?;
    let result = result.map_texts(inert);
    if asked {
        return Err(EngineError::Cancelled);
    }
    let broken = result.broken_archive;
    match (result.outcome, result.set) {
        (EngineOutcome::Done, Some(summary)) => {
            let dir = folder.dirs().output().join(SET_FOLDER);
            check_set(&dir, &summary).map_err(|why| EngineError::Rejected(format!("The proposed template set was not taken: {why}")))?;
            Ok(Proposed { summary, dir, _folder: folder })
        }
        (EngineOutcome::Cancelled, _) => Err(EngineError::Cancelled),
        // the archive could not be read as an archive: the caller may fetch another copy and ask again (EXT-273)
        (EngineOutcome::Failed, _) if broken => Err(EngineError::BrokenArchive(first_error(&result.diagnostics, "The archive could not be read."))),
        (EngineOutcome::Limit, _) => Err(EngineError::Limit(first_error(&result.diagnostics, "The build stopped at one of its limits."))),
        // (a done build without a set, and an outcome that is none of the four, were refused by `validate`)
        _ => Err(EngineError::Failed { message: first_error(&result.diagnostics, "The template set could not be built."), diagnostics: result.diagnostics, log: None }),
    }
}

/// The files of the proposed folder `dir`, relative with `/` and their sizes, after the checks of EXT-274: no link or special file anywhere, every name and place one a set may have
/// ([`check_set_file`]), at most [`MAX_SET_FILES`] files, [`MAX_SET_FILE_BYTES`] in one and [`MAX_SET_BYTES`] in all.
fn files_of(dir: &Path) -> Result<Vec<(String, u64)>, String> {
    fn walk(at: &Path, rel: &str, out: &mut Vec<(String, u64)>, bytes: &mut u64) -> Result<(), String> {
        let mut entries = std::fs::read_dir(at).map_err(|e| format!("{} could not be read ({e})", at.display()))?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name().into_string().map_err(|_| "a file name is not text".to_string())?;
            let child = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            let meta = std::fs::symlink_metadata(entry.path()).map_err(|e| format!("{child:?} could not be read ({e})"))?;
            if meta.file_type().is_symlink() {
                return Err(format!("{child:?} is a link"));
            } else if meta.is_dir() {
                // (a folder is checked as the path of a file in it: the same rules for its name and its place)
                check_set_file(&format!("{child}/x"))?;
                walk(&entry.path(), &child, out, bytes)?;
            } else if meta.is_file() {
                check_set_file(&child)?;
                *bytes += meta.len();
                if meta.len() > MAX_SET_FILE_BYTES || *bytes > MAX_SET_BYTES || out.len() >= MAX_SET_FILES {
                    return Err(format!("the set is larger than the limits ({MAX_SET_FILES} files, {} MB in all, {} MB in one)", MAX_SET_BYTES >> 20, MAX_SET_FILE_BYTES >> 20));
                }
                out.push((child, meta.len()));
            } else {
                return Err(format!("{child:?} is a special file"));
            }
        }
        Ok(())
    }
    let meta = std::fs::symlink_metadata(dir).map_err(|_| "the helper said it was done and left no set".to_string())?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("the set is a link or not a folder".to_string());
    }
    let (mut out, mut bytes) = (Vec::new(), 0);
    walk(dir, "", &mut out, &mut bytes)?;
    Ok(out)
}

/// The check of a proposed set before it is placed (EXT-274): [`files_of`], then that it has `set.toml`, `README.md` and `tex/`; that `set.toml` and `settings.toml` parse as the host
/// reads them; that every file of `kinds/` is `<id>.toml` and passes [`KindManifest::parse`]; and that the summary says what the folder holds (the ids of the kinds, the count of the
/// files, the bytes). The name and the version of `set.toml` are made the ones of the summary, which went through `remote_text` (the file is rewritten when they differ).
pub fn check_set(dir: &Path, set: &SetSummary) -> Result<(), String> {
    set.validate().map_err(|e| e.to_string())?;
    let files = files_of(dir)?;
    let has = |name: &str| files.iter().any(|(f, _)| f == name);
    if !has("set.toml") || !has("README.md") || !std::fs::symlink_metadata(dir.join("tex")).is_ok_and(|m| m.is_dir()) {
        return Err("it lacks set.toml, README.md or the folder tex".to_string());
    }
    let read = |rel: &str| crate::fsutil::read_small_to_string(dir.join(rel), MAX_KIND_BYTES).ok_or_else(|| format!("{rel} cannot be read as text or is larger than {} KB", MAX_KIND_BYTES / 1024));
    let mut meta: SetMeta = toml::from_str(&read("set.toml")?).map_err(|e| format!("set.toml is not a set's manifest: {}", e.message()))?;
    if has("settings.toml") {
        let settings: SetSettings = toml::from_str(&read("settings.toml")?).map_err(|e| format!("settings.toml: {}", e.message()))?;
        settings.check().map_err(|e| format!("settings.toml: {e}"))?;
    }
    let mut kinds = Vec::new();
    for (file, _) in files.iter().filter(|(f, _)| f.starts_with("kinds/")) {
        let id = file.strip_prefix("kinds/").and_then(|f| f.strip_suffix(".toml")).filter(|id| check_set_id("kind", id).is_ok());
        let Some(id) = id else { return Err(format!("{file:?} is not a document kind (kinds/<id>.toml)")) };
        KindManifest::parse(&read(file)?).map_err(|e| format!("{file}: {e}"))?;
        kinds.push(id.to_string());
    }
    let mut named = set.kinds.clone();
    named.sort();
    if kinds != named {
        return Err("the document kinds the helper names are not the ones of the folder".to_string());
    }
    let bytes: u64 = files.iter().map(|(_, n)| n).sum();
    if files.len() != set.files as usize || bytes != set.bytes {
        return Err("the helper's count of the files and bytes is not what the folder holds".to_string());
    }
    if meta.name != set.name || meta.version != set.version {
        meta.name = set.name.clone();
        meta.version = set.version.clone();
        let text = toml::to_string_pretty(&meta).map_err(|e| e.to_string())?;
        crate::fsutil::write_atomic(&dir.join("set.toml"), text.as_bytes()).map_err(|e| format!("set.toml could not be written ({e})"))?;
    }
    Ok(())
}
