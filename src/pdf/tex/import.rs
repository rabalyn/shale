//! Importing a template set into the vault (TEX-006, TEX-081): from an entry of the catalogue
//! (`catalogue.rs`: TU Darmstadt, HsH, ... at a pinned commit, laid out as the entry says), from the
//! newest version on CTAN, from a GitHub repository, or from a zip, a `.tar.gz` or a folder of this
//! computer. The host **fetches** (the download, its SHA-256 check, the person's file or folder) and
//! **places**; in between the **LaTeX add-on builds** the set (EXT-273, EXT-274, #1239): the archive
//! is put into the input folder of a helper that has no network, which unpacks it, runs docstrip when
//! the set ships only `.dtx`/`.ins`, and lays the files and manifests out as `sets.rs` says. **The host
//! never reads an archive**, not even CTAN's: when the helper says a mirror's archive is broken
//! (`broken_archive`), the host fetches it from another mirror and asks again (`ctan.rs`). The host
//! checks what the helper proposes (names, kinds of file, sizes, manifests) before it copies it next
//! to its place in the vault and moves it into place in one step, so a vault never holds half a set.
//! A set that is there already is updated: its folder goes to the vault's trash and the person's
//! `settings.toml` and `logo/` are carried over. The job reports progress and can be cancelled; a
//! cancelled or failed import leaves the vault as it was.

use super::catalogue::{self, Entry};
use super::ctan;
use super::install::{download, Handle, Stage};
use super::sets::{self, SetMeta, SetSettings, Source};
use crate::extension::engine::call::{Run, Ticket};
use crate::extension::engine::run::EngineError;
use crate::extension::engine::templates::{Proposed, TemplatesRun};
use crate::git::TreeLock;
use crate::proc_run::{self as proc, Ending};
use crate::unpack as archive;
use crate::work_dir::WorkDir;
use shale_source_protocol::{TaskProgress, TemplateInput, TemplateSource, INPUT_FOLDER, MAX_ARCHIVE_BYTES};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The newest tuda-ci on CTAN: the redirector picks a mirror, the archive has the same layout.
pub const CTAN_URL: &str = "https://mirrors.ctan.org/macros/latex/contrib/tuda-ci.zip";

#[cfg(test)]
thread_local! {
    /// A test points the CTAN import at its own mirrors.
    pub(super) static CTAN_AT: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// The address of the newest tuda-ci on CTAN: [`CTAN_URL`].
fn ctan_url() -> String {
    #[cfg(test)]
    {
        if let Some(url) = CTAN_AT.with(|at| at.borrow().clone()) {
            return url;
        }
    }
    CTAN_URL.to_string()
}

/// How long the tree lock of the vault is waited for when the set is moved into place.
pub const TREE_WAIT: Duration = Duration::from_secs(30);

/// The thesis set (TEX-051) is Shale's own: its files are in the program, nothing is downloaded.
pub struct Shipped {
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    /// `(name, text)` of the files of `tex/`.
    pub tex: &'static [(&'static str, &'static str)],
    /// `(id, text of kinds/<id>.toml)`.
    pub kinds: &'static [(&'static str, &'static str)],
    pub readme: &'static str,
}

/// The fonts of the thesis set (TEX-059): XCharter for the text and Roboto for the sans, both of
/// the TeX Live of `assets/tex/packages.txt`; the code stays in the template's monospace font.
pub const THESIS_FONT: &str = "XCharter";
pub const THESIS_FONT_SANS: &str = "Roboto";

/// "Thesis (KOMA-Script)": `thesis-book` (scrbook) and `thesis-report` (scrreprt).
pub const THESIS: Shipped = Shipped {
    id: "thesis",
    name: "Thesis (KOMA-Script)",
    version: "1.0",
    tex: &[("shale-thesis.sty", include_str!("../../../assets/tex/sets/thesis/tex/shale-thesis.sty"))],
    kinds: &[("thesis-book", include_str!("../../../assets/tex/sets/thesis/kinds/thesis-book.toml")), ("thesis-report", include_str!("../../../assets/tex/sets/thesis/kinds/thesis-report.toml"))],
    readme: include_str!("../../../assets/tex/sets/thesis/README.md"),
};

impl Shipped {
    /// The settings of a new set: the citation style and the caption positions of ADR-0039 §3 and
    /// §5, and the fonts.
    pub fn settings(&self) -> SetSettings {
        SetSettings { citation_style: "authoryear".into(), table_caption: "above".into(), figure_caption: "below".into(), font: THESIS_FONT.into(), font_sans: THESIS_FONT_SANS.into(), ..SetSettings::default() }
    }

    /// The set laid out as `sets.rs` says, in `out`.
    fn write(&self, out: &Path) -> Result<Imported, String> {
        let put = |dir: &str, name: &str, text: &str| -> Result<(), String> {
            let dir = out.join(dir);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            crate::fsutil::create_new(&dir.join(name), text.as_bytes()).map_err(|e| format!("{name} could not be written ({e})"))
        };
        for (name, text) in self.tex {
            put("tex", name, text)?;
        }
        for (id, text) in self.kinds {
            put("kinds", &format!("{id}.toml"), text)?;
        }
        let meta = SetMeta { name: self.name.into(), version: Some(self.version.into()), imported_at: crate::today::today_string(), source: Source::Builtin, logo_file: None, catalogue: None, packages: vec![], accent: None };
        crate::fsutil::create_new(&out.join("set.toml"), toml::to_string_pretty(&meta).map_err(|e| e.to_string())?.as_bytes()).map_err(|e| e.to_string())?;
        sets::save_settings(out, &self.settings())?;
        crate::fsutil::create_new(&out.join("README.md"), self.readme.as_bytes()).map_err(|e| e.to_string())?;
        Ok(Imported { id: self.id.into(), name: self.name.into(), version: Some(self.version.into()), kinds: self.kinds.len(), replaced: false, logo_needed: false, packages: vec![] })
    }
}

/// The name of the archive in the input folder of the helper.
const ARCHIVE_NAME: &str = "archive";

/// What to import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// An entry of the catalogue (TEX-080): its pinned archive, laid out as the entry says.
    Catalogue(&'static Entry),
    /// The newest tuda-ci on CTAN (no checksum).
    Ctan,
    /// The thesis set of KOMA-Script that Shale ships (TEX-051): no download.
    Thesis,
    /// A GitHub repository (`https://github.com/owner/repo`) at a commit, tag or branch (empty: the default branch).
    Github { url: String, reference: String },
    /// A `.zip`, a `.tar.gz` or a folder of this computer.
    Local(PathBuf),
}

/// An import job.
pub struct Request {
    pub vault: PathBuf,
    pub what: What,
    /// The LaTeX add-on's build of the set (EXT-273): tickets for its engine, made where the add-ons are, **one per try** (a ticket is used up by one build). One is enough, except for
    /// the newest tuda-ci from CTAN: a mirror may send a broken archive, which the helper reports and which is fetched again, so [`MIRROR_TRIES`](super::install::MIRROR_TRIES) tickets
    /// let every mirror be tried. None: the add-on is not installed or not switched on, and a set that is not Shale's own cannot be imported (EXT-275).
    pub helpers: Vec<Ticket>,
    /// The lock on the vault's files: the set is moved into place while it is held.
    pub tree: TreeLock,
    /// How long to wait for the lock ([`TREE_WAIT`]).
    pub tree_wait: Duration,
}

/// What an import made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    /// The folder name below `templates/tex`.
    pub id: String,
    pub name: String,
    pub version: Option<String>,
    /// How many document kinds the set has: none for a set Shale has no manifests for.
    pub kinds: usize,
    /// The set was there already and has been updated.
    pub replaced: bool,
    /// The set needs a logo and has none yet.
    pub logo_needed: bool,
    /// The TeX Live packages the templates need beyond Shale's list (TEX-083).
    pub packages: Vec<String>,
}

impl Imported {
    /// What the person is told.
    pub fn notice(&self) -> String {
        let what = format!("{}{}", self.name, self.version.as_ref().map(|v| format!(" {v}")).unwrap_or_default());
        let verb = if self.replaced { "updated (your settings and logo were kept; the old files are in the vault's .trash folder)" } else { "imported" };
        let packages =
            if self.packages.is_empty() { String::new() } else { format!(" The templates need these TeX Live packages: {}; the set's “Install its TeX packages” button installs them in Shale's own TeX Live.", self.packages.join(", ")) };
        if self.kinds == 0 {
            format!("{what} was {verb}, but Shale has no document kinds for it: the kinds must be added by hand in its kinds folder (see the README in the set's folder).")
        } else if self.logo_needed {
            format!("{what} was {verb}: {} document kinds. The logo is missing: choose it, or exports use a placeholder and are not CI-conformant.{packages}", self.kinds)
        } else {
            format!("{what} was {verb}: {} document kinds.{packages}", self.kinds)
        }
    }
}

// ---------------------------------------------------------------- sources

/// `owner/repo` and the reference from a GitHub address and the reference field.
pub fn parse_github(url: &str, reference: &str) -> Result<(String, String), String> {
    let bad = || format!("{url:?} is not a GitHub repository address (https://github.com/owner/repository)");
    let rest = url.trim().strip_prefix("https://github.com/").ok_or_else(bad)?;
    let mut parts = rest.trim_end_matches('/').split('/');
    let (owner, name) = (parts.next().ok_or_else(bad)?, parts.next().ok_or_else(bad)?);
    let name = name.strip_suffix(".git").unwrap_or(name);
    let part_ok = |p: &str| !p.is_empty() && !p.starts_with(['.', '-']) && p.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if !part_ok(owner) || !part_ok(name) {
        return Err(bad());
    }
    let from_url = match (parts.next(), parts.next()) {
        (Some("tree"), Some(first)) => Some(std::iter::once(first).chain(parts).collect::<Vec<_>>().join("/")),
        (None, _) => None,
        _ => return Err(bad()),
    };
    let reference = match reference.trim() {
        "" => from_url.unwrap_or_else(|| "HEAD".into()),
        r => r.to_string(),
    };
    let ref_ok = !reference.starts_with(['-', '/', '.']) && !reference.split('/').any(|p| p.is_empty() || p == "..") && reference.chars().all(|c| c.is_ascii_alphanumeric() || "._/-".contains(c));
    if !ref_ok {
        return Err(format!("{reference:?} is not a branch, tag or commit name"));
    }
    Ok((format!("{owner}/{name}"), reference))
}

/// The address of GitHub's archive of a reference.
pub fn github_archive_url(repo: &str, reference: &str) -> String {
    format!("https://github.com/{repo}/archive/{reference}.tar.gz")
}

/// The archive must be the one that was tested: refused when its SHA-256 is another.
pub fn verify_sha256(bytes: &[u8], expected: &str) -> Result<(), String> {
    let got = crate::digest::sha256_hex(bytes);
    if got == expected {
        Ok(())
    } else {
        Err(format!("the downloaded archive has the checksum {got}, but {expected} was expected: it was not imported"))
    }
}

/// What the helper is given.
enum Input {
    /// An archive file of this computer (the download, or the person's file).
    Archive(PathBuf),
    /// A folder of this computer (the person's folder).
    Folder(PathBuf),
    /// Nothing: a set of TeX Live packages has nothing to fetch.
    Empty,
}

/// Why a build did not give a set: the helper could not read the archive (fetching another copy may help), or any other reason.
enum Failure {
    Broken(String),
    Other(String),
}

impl From<String> for Failure {
    fn from(why: String) -> Failure {
        Failure::Other(why)
    }
}

/// What was fetched, where it came from and how the helper reads it.
struct Fetched {
    input: Input,
    source: Source,
    /// The name of a set that is no entry: the repository's or the file's.
    name: Option<String>,
    /// The archive has one folder around everything (GitHub's and CTAN's have, a pinned zip has none).
    single_root: bool,
}

/// The archive of `url` in `file`, checked against `expected` when there is a checksum.
fn download_checked(handle: &Handle, url: &str, expected: Option<&str>, file: &Path) -> Result<(), String> {
    handle.stage(Stage::Fetch);
    download(handle, url, file)?;
    if let Some(want) = expected {
        verify_sha256(&crate::fsutil::read(file).map_err(|e| e.to_string())?, want)?;
    }
    handle.stage(Stage::Read);
    Ok(())
}

/// What is to be built from, in `work`, and where it came from. The host does not read the archive: the helper does (EXT-273).
fn fetch(req: &Request, handle: &Handle, work: &WorkDir, tries: &mut ctan::Tries) -> Result<Fetched, String> {
    let archive_file = work.path().join(ARCHIVE_NAME);
    match &req.what {
        What::Thesis => Err("the thesis set is not fetched, it is Shale's own".to_string()),
        What::Catalogue(entry) => {
            // a TeX Live package has nothing to fetch; a repository's archive has one folder around everything, a pinned zip has none
            let Some(url) = entry.archive_url() else { return Ok(Fetched { input: Input::Empty, source: entry.source(), name: None, single_root: false }) };
            download_checked(handle, &url, entry.upstream.sha256.as_deref(), &archive_file)?;
            Ok(Fetched { input: Input::Archive(archive_file), source: entry.source(), name: None, single_root: entry.upstream.zip.is_none() })
        }
        What::Ctan => {
            // (a mirror that is down is left for another; one whose archive the helper cannot read is left for another by `import`: this only downloads)
            let url = ctan_url();
            ctan::fetch(handle, &url, &archive_file, tries)?;
            Ok(Fetched { input: Input::Archive(archive_file), source: Source::Ctan { url }, name: None, single_root: true })
        }
        What::Github { url, reference } => {
            let (repo, reference) = parse_github(url, reference)?;
            download_checked(handle, &github_archive_url(&repo, &reference), None, &archive_file)?;
            let name = repo.rsplit('/').next().map(str::to_string);
            Ok(Fetched { input: Input::Archive(archive_file), source: Source::Github { repo, reference, sha256: None }, name, single_root: true })
        }
        What::Local(path) => {
            handle.stage(Stage::Read);
            let meta = std::fs::metadata(path).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            let source = Source::Local { path: path.to_string_lossy().into_owned() };
            if meta.is_dir() {
                return Ok(Fetched { input: Input::Folder(path.clone()), source, name, single_root: false });
            }
            if meta.len() > MAX_ARCHIVE_BYTES {
                return Err(format!("{} is larger than {} MB: refused", path.display(), MAX_ARCHIVE_BYTES >> 20));
            }
            Ok(Fetched { input: Input::Archive(path.clone()), source, name, single_root: true })
        }
    }
}

/// The source as `set.toml` is told it.
fn wire_source(source: &Source) -> Result<TemplateSource, String> {
    Ok(match source {
        Source::Github { repo, reference, sha256 } => TemplateSource::Github { repo: repo.clone(), reference: reference.clone(), sha256: sha256.clone() },
        Source::Ctan { url } => TemplateSource::Ctan { url: url.clone() },
        Source::Local { path } => TemplateSource::Local { path: path.clone() },
        Source::Archive { url, sha256 } => TemplateSource::Archive { url: url.clone(), sha256: sha256.clone() },
        Source::Builtin => return Err("a set that Shale ships is not built from files".to_string()),
    })
}

/// What the person's window shows of the helper's progress: reading, then the class files and the layout.
fn stage_of(p: &TaskProgress) -> Stage {
    if p.step.as_deref().is_some_and(|s| s.starts_with("Reading")) {
        Stage::Read
    } else {
        Stage::Generate
    }
}

/// The set the helper builds from `fetched` and the host checked (EXT-273, EXT-274): the input is put into the helper's input folder, the helper runs without network and cannot write the
/// vault, and the proposed set stays in its output folder until the host has placed it. The helper has no catalogue: the recipe of the entry goes with the request, and for a set that is
/// no entry the recipes it may be recognised as (`catalogue::recognisable`).
fn build(req: &Request, helper: Ticket, fetched: Fetched, handle: &Handle, notify: &dyn Fn()) -> Result<Proposed, Failure> {
    let mut ticket = helper;
    handle.stage(Stage::Read);
    notify();
    let input = match &fetched.input {
        Input::Archive(path) => {
            ticket.folder().put_file(ARCHIVE_NAME, path)?;
            TemplateInput::Archive { file: ARCHIVE_NAME.into() }
        }
        Input::Folder(path) => {
            ticket.folder().put_tree(INPUT_FOLDER, path)?;
            TemplateInput::Folder
        }
        Input::Empty => TemplateInput::Empty,
    };
    let (recipe, known) = match &req.what {
        What::Catalogue(entry) => (Some(entry.recipe()?), Vec::new()),
        _ => (None, catalogue::recognisable()),
    };
    let run = TemplatesRun { input, recipe, known, source: wire_source(&fetched.source)?, name: fetched.name, imported_at: crate::today::today_string(), single_root: fetched.single_root };
    let token = handle.token();
    let progress = |p: &TaskProgress| {
        handle.stage(stage_of(p));
        notify();
    };
    ticket.build_templates(run, Run { cancel: &token, progress: &progress, options: Default::default() }).map_err(|e| match e {
        EngineError::Cancelled => Failure::Other("cancelled".to_string()),
        EngineError::BrokenArchive(why) => Failure::Broken(why),
        other => Failure::Other(other.to_string()),
    })
}

// ---------------------------------------------------------------- placing it

/// Remove the folders this import made when it ends without placing a set.
fn clean_up(staging: &Path, made: &[PathBuf]) {
    let _ = std::fs::remove_dir_all(staging);
    // the folders made for the set go again when nothing is in them
    for dir in made.iter().rev() {
        let _ = std::fs::remove_dir(dir);
    }
}

/// Copy the built set next to its place, carry the person's files over, and move it into place.
fn place(req: &Request, out: &Path, imported: &mut Imported, handle: &Handle) -> Result<(), String> {
    let root = sets::sets_root(&req.vault);
    let mut made = vec![];
    for dir in [req.vault.join("templates"), root.clone()] {
        if !dir.exists() {
            made.push(dir);
        }
    }
    // a link in `templates` or `templates/tex` leads out of the vault: nothing is made or placed behind it (SEC-047)
    crate::vault::write_path(&req.vault, &root).map_err(|e| format!("{} could not be made ({e})", root.display()))?;
    std::fs::create_dir_all(&root).map_err(|e| format!("{} could not be made ({e})", root.display()))?;
    let staging = root.join(format!(".{}.staging", imported.id));
    let target = root.join(&imported.id);
    let result = (|| -> Result<(), String> {
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir(&staging).map_err(|e| format!("{} could not be made ({e})", staging.display()))?;
        archive::copy_folder(out, &staging)?;
        let existing = std::fs::symlink_metadata(&target).ok();
        if existing.as_ref().is_some_and(|m| !m.is_dir()) {
            return Err(format!("{} is there and is not a set folder", target.display()));
        }
        if existing.is_some() {
            imported.replaced = true;
            // the person's choices and logo stay
            let old_settings = target.join("settings.toml");
            if old_settings.is_file() {
                crate::fsutil::write_atomic(&staging.join("settings.toml"), &crate::fsutil::read(&old_settings).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            }
            let old_logo = target.join("logo");
            if old_logo.is_dir() {
                let new_logo = staging.join("logo");
                std::fs::create_dir(&new_logo).map_err(|e| e.to_string())?;
                archive::copy_folder(&old_logo, &new_logo)?;
            }
        }
        if handle.cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        let _lock = req.tree.hold_for(req.tree_wait).ok_or("the sync is still changing files in the vault: try again in a moment")?;
        let rel = Path::new(sets::SETS_DIR).join(&imported.id);
        let trashed = if existing.is_some() { Some(crate::vault::move_to_trash(&req.vault, &rel).map_err(|e| format!("the old files could not be moved to the trash ({e})"))?) } else { None };
        if let Err(e) = crate::fsutil::rename_noreplace(&staging, &target) {
            // put the old set back
            if let Some(t) = trashed {
                let _ = crate::fsutil::rename_noreplace(&req.vault.join(t), &target);
            }
            return Err(format!("the set could not be moved into place ({e})"));
        }
        Ok(())
    })();
    if result.is_err() {
        clean_up(&staging, &made);
    }
    result
}

/// Import a set into the vault (TEX-006). Runs in a job; `notify` asks for a repaint after progress.
pub fn import(mut req: Request, handle: &Handle, notify: &dyn Fn()) -> Result<Imported, String> {
    if !req.vault.is_dir() {
        return Err("there is no vault to import into".into());
    }
    let work = WorkDir::new().map_err(|e| format!("no temporary folder ({e})"))?;
    notify();
    if req.what == What::Thesis {
        let out = work.path().join("out");
        std::fs::create_dir(&out).map_err(|e| e.to_string())?;
        let mut imported = THESIS.write(&out)?;
        handle.stage(Stage::Place);
        notify();
        tracing::info_span!("flow.tex_setup.place", peer = "vault").in_scope(|| place(&req, &out, &mut imported, handle))?;
        return Ok(imported);
    }
    if req.helpers.is_empty() {
        return Err("Template sets are built by the LaTeX add-on: install it and switch it on in Settings → Add-ons first.".into());
    }
    let mut helpers = std::mem::take(&mut req.helpers).into_iter();
    // (a build is tried again only for CTAN, whose redirector has other mirrors to fetch the archive from again when the helper cannot read the one it got)
    let mut tries = ctan::Tries::default();
    let proposed = loop {
        let helper = helpers.next().ok_or("The LaTeX add-on was not given another run to try another mirror with.")?;
        let fetched = tracing::info_span!("flow.tex_setup.fetch", peer = "source").in_scope(|| fetch(&req, handle, &work, &mut tries))?;
        if handle.cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("cancelled".into());
        }
        notify();
        match tracing::info_span!("flow.tex_setup.build", peer = "latex").in_scope(|| build(&req, helper, fetched, handle, notify)) {
            Ok(proposed) => break proposed,
            Err(Failure::Broken(why)) if req.what == What::Ctan => tries.broken(&why)?,
            Err(Failure::Broken(why) | Failure::Other(why)) => return Err(why),
        }
    };
    handle.stage(Stage::Place);
    notify();
    let set = &proposed.summary;
    let mut imported = Imported { id: set.id.clone(), name: set.name.clone(), version: set.version.clone(), kinds: set.kinds.len(), replaced: false, logo_needed: set.logo_needed, packages: set.packages.clone() };
    tracing::info_span!("flow.tex_setup.place", peer = "vault").in_scope(|| place(&req, proposed.dir(), &mut imported, handle))?;
    Ok(imported)
}
