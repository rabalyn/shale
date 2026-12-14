//! Importing a template set into the vault (TEX-006, TEX-081): from an entry of the catalogue
//! (`catalogue.rs`: TU Darmstadt, HsH, ... at a pinned commit, laid out as the entry says), from the
//! newest version on CTAN, from a GitHub repository, or from a zip, a `.tar.gz` or a folder of this
//! computer. The set is built whole in
//! a temporary folder (archive read, class files made with docstrip when the set ships only
//! `.dtx`/`.ins`, files and manifests laid out as `sets.rs` says), copied next to its place in the
//! vault, and moved into place in one step, so a vault never holds half a set. A set that is there
//! already is updated: its folder goes to the vault's trash and the person's `settings.toml` and
//! `logo/` are carried over. The job reports progress and can be cancelled; a cancelled or failed
//! import leaves the vault as it was.

use super::catalogue::{self, Entry};
use super::compile::WorkDir;
use super::ctan;
use super::engine::Engine;
use super::install::{download, Handle, Stage};
use super::proc::{self, Ending};
use super::sets::{self, SetMeta, SetSettings, Source};
use super::tool_policy::Tool;
use crate::git::TreeLock;
use crate::unpack as archive;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The newest tuda-ci on CTAN: the redirector picks a mirror, the archive has the same layout.
pub const CTAN_URL: &str = "https://mirrors.ctan.org/macros/latex/contrib/tuda-ci.zip";

/// How long docstrip may run for one `.ins` file.
const DOCSTRIP_TIMEOUT: Duration = Duration::from_secs(120);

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

/// The note of a set that has no manifests of Shale's.
const UNKNOWN_README: &str = include_str!("../../../assets/tex/sets/unknown-README.md");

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
    /// The TeX that runs docstrip when the set needs it.
    pub engine: Option<Engine>,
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

/// The archive or folder in `work/src`, and where it came from.
fn fetch(req: &Request, handle: &Handle, work: &WorkDir) -> Result<(PathBuf, Source, Option<String>), String> {
    let src = work.path().join("src");
    std::fs::create_dir(&src).map_err(|e| e.to_string())?;
    let archive_file = work.path().join("archive");
    // (url, source, expected checksum, name for the set)
    let download_and_read = |url: &str, expected: Option<&str>| -> Result<(), String> {
        handle.stage(Stage::Fetch);
        download(handle, url, &archive_file)?;
        let bytes = crate::fsutil::read(&archive_file).map_err(|e| e.to_string())?;
        if let Some(want) = expected {
            verify_sha256(&bytes, want)?;
        }
        handle.stage(Stage::Read);
        archive::extract(&bytes, &src)
    };
    match &req.what {
        What::Thesis => Err("the thesis set is not fetched, it is Shale's own".to_string()),
        What::Catalogue(entry) => {
            // a TeX Live package has nothing to fetch; a repository's archive has one folder around everything, a pinned zip has none
            let Some(url) = entry.archive_url() else { return Ok((src, entry.source(), None)) };
            download_and_read(&url, entry.upstream.sha256.as_deref())?;
            Ok((if entry.upstream.zip.is_some() { src } else { archive::single_root(&src) }, entry.source(), None))
        }
        What::Ctan => {
            handle.stage(Stage::Fetch);
            ctan::fetch(handle, CTAN_URL, &archive_file, &src)?;
            Ok((archive::single_root(&src), Source::Ctan { url: CTAN_URL.into() }, None))
        }
        What::Github { url, reference } => {
            let (repo, reference) = parse_github(url, reference)?;
            download_and_read(&github_archive_url(&repo, &reference), None)?;
            let name = repo.rsplit('/').next().map(str::to_string);
            Ok((archive::single_root(&src), Source::Github { repo, reference, sha256: None }, name))
        }
        What::Local(path) => {
            handle.stage(Stage::Read);
            let meta = std::fs::metadata(path).map_err(|e| format!("{} cannot be read ({e})", path.display()))?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
            if meta.is_dir() {
                archive::copy_folder(path, &src)?;
                return Ok((src, Source::Local { path: path.to_string_lossy().into_owned() }, name));
            }
            if meta.len() > archive::MAX_TOTAL {
                return Err(format!("{} is larger than {} MB: refused", path.display(), archive::MAX_TOTAL >> 20));
            }
            archive::extract(&crate::fsutil::read(path).map_err(|e| e.to_string())?, &src)?;
            Ok((archive::single_root(&src), Source::Local { path: path.to_string_lossy().into_owned() }, name))
        }
    }
}

// ---------------------------------------------------------------- building the set

/// Folders that hold examples, documentation and tests, not class files.
fn skipped_dir(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "examples" | "example" | "doc" | "docs" | "test" | "tests")
}

/// The files of `dir` and below, as paths relative to `base`, in order; skipped folders left out.
fn files_below(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()).collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let Ok(t) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if t.is_dir() && !skipped_dir(&name) {
            files_below(base, &e.path(), out);
        } else if t.is_file() {
            out.extend(e.path().strip_prefix(base).map(Path::to_path_buf));
        }
    }
}

fn has_ext(p: &Path, exts: &[&str]) -> bool {
    p.extension().is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// A file name docstrip may be started on (it goes on a command line).
fn valid_ins_name(name: &str) -> bool {
    name.ends_with(".ins") && !name.starts_with(['-', '.']) && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

/// The folders docstrip writes in (SEC-060): its own folder and `scratch`, which holds the font cache (`TEXMFVAR` and
/// `TEXMFCACHE`) and the temporary folder (`TMPDIR`) that are returned too.
pub(super) fn docstrip_folders(dir: &Path, scratch: &Path) -> (Vec<PathBuf>, PathBuf, PathBuf) {
    (vec![dir.to_path_buf(), scratch.to_path_buf()], scratch.join("var"), scratch.join("tmp"))
}

/// Run docstrip (`program` on an `.ins` file: LuaLaTeX for what is found in an archive, plain
/// `pdftex` for a catalogue entry's `ins` list, as the test ground does) in the folder of the file.
/// LuaLaTeX needs a font cache it can write in, so the run gets a private one (and a temporary folder) in `scratch`,
/// a folder of its own beside the files of the set: whatever it keeps there is never copied into the vault (TEX-112).
pub(super) fn docstrip(engine: &Engine, program: &str, handle: &Handle, dir: &Path, scratch: &Path, ins: &str) -> Result<(), String> {
    let (write, var, tmp) = docstrip_folders(dir, scratch);
    for d in [&var, &tmp] {
        std::fs::create_dir_all(d).map_err(|e| format!("docstrip could not start ({} could not be made: {e})", d.display()))?;
    }
    let mut cmd = engine.tool(program, &Tool { write: &write, tmp: Some(&tmp), timeout: Some(DOCSTRIP_TIMEOUT), ..Tool::default() });
    super::engine::private_font_cache(&mut cmd, &var);
    cmd.current_dir(dir).env("openout_any", "p").args(["-interaction=nonstopmode", "-halt-on-error", "-no-shell-escape", ins]);
    let run = proc::run(cmd, DOCSTRIP_TIMEOUT, Some(&handle.cancel), |_| {}).map_err(|e| format!("docstrip could not be started ({e}); check Settings → LaTeX"))?;
    match run.ending {
        Ending::Cancelled => Err("cancelled".into()),
        Ending::TimedOut => Err(format!("docstrip on {ins} took more than {} seconds and was stopped", DOCSTRIP_TIMEOUT.as_secs())),
        Ending::Exited(Some(0)) => Ok(()),
        Ending::Exited(_) => {
            let from = run.tail.len().saturating_sub(8);
            Err(format!("docstrip on {ins} failed:\n{}", run.tail[from..].join("\n")))
        }
    }
}

/// The shallowest folder with class or package files (`tex/` in tuda-ci's archive, the top folder
/// of a repository that keeps them there).
fn class_root(src: &Path) -> Option<PathBuf> {
    shallowest_with(src, &["cls", "sty"])
}

/// The shallowest folder (the first in name order at its depth) with a file of one of these types.
fn shallowest_with(src: &Path, exts: &[&str]) -> Option<PathBuf> {
    let mut level = vec![src.to_path_buf()];
    while !level.is_empty() {
        let mut next = vec![];
        for dir in &level {
            let mut entries: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().filter_map(|e| e.ok()).collect();
            entries.sort_by_key(|e| e.file_name());
            if entries.iter().any(|e| e.file_type().is_ok_and(|t| t.is_file()) && has_ext(&e.path(), exts)) {
                return Some(dir.clone());
            }
            next.extend(entries.iter().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !skipped_dir(&e.file_name().to_string_lossy())).map(|e| e.path()));
        }
        level = next;
    }
    None
}

/// The file types that go into a set's `tex/`: what TeX reads from `TEXINPUTS`.
const TEX_FILES: [&str; 17] = ["cls", "sty", "def", "cfg", "clo", "lco", "ldf", "fd", "tex", "bst", "cbx", "bbx", "lbx", "dbx", "map", "otf", "ttf"];

/// `\ProvidesExplClass{tudapub}{2026-06-08}{4.06}` as "4.06".
fn provided_version(class_file: &str, class: &str) -> Option<String> {
    let at = class_file.find(&format!("\\ProvidesExplClass{{{class}}}"))?;
    let rest = &class_file[at..];
    let mut groups = rest.split('{').skip(1).map(|g| g.split('}').next().unwrap_or(""));
    let version = groups.nth(2)?.trim();
    (!version.is_empty() && version.len() < 20).then(|| version.to_string())
}

/// Everything of the set in `out`: `tex/`, `kinds/`, `set.toml`, `settings.toml` (new sets) and `README.md`.
fn build(src: &Path, out: &Path, source: Source, derived_name: Option<String>, req: &Request, handle: &Handle, notify: &dyn Fn()) -> Result<Imported, String> {
    let tex = out.join("tex");
    std::fs::create_dir_all(&tex).map_err(|e| e.to_string())?;
    let asked = match &req.what {
        What::Catalogue(entry) => Some(*entry),
        _ => None,
    };
    // docstrip's private cache and temporary folder: beside `out`, so that nothing of them is a file of the set
    let scratch = out.with_file_name("docstrip");
    match asked.filter(|e| e.is_adapter()) {
        Some(entry) => lay_out(entry, src, out, &scratch, req, handle, notify)?,
        None => discover(src, &tex, &scratch, req, handle, notify)?,
    }
    // the entry that was asked for, or the one these files are (a tuda-ci from CTAN, from a folder)
    let known = asked.or_else(|| catalogue::recognise(&tex));
    let (id, name, version, logo_file) = match known {
        Some(e) => {
            let class_version = e.offer.signature.as_ref().zip(e.offer.version_class.as_ref()).and_then(|(file, class)| crate::fsutil::read_to_string(tex.join(file)).ok().and_then(|t| provided_version(&t, class)));
            (e.id.clone(), e.name().to_string(), class_version.or_else(|| e.version()), e.offer.logo_file.clone())
        }
        None => {
            let derived = derived_name.unwrap_or_else(|| "templates".into());
            (sets::id_from(&derived), sets::strip_archive_ext(&derived).to_string(), None, None)
        }
    };
    let kinds = known.map_or(&[][..], |e| &e.kinds[..]);
    if !kinds.is_empty() {
        let dir = out.join("kinds");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for (kind_id, text) in kinds {
            crate::fsutil::create_new(&dir.join(format!("{kind_id}.toml")), text.as_bytes()).map_err(|e| e.to_string())?;
        }
    }
    // the set's own starter notes for the "New document…" wizard (TEX-074)
    let starters = known.map_or(&[][..], |e| &e.starters[..]);
    if !starters.is_empty() {
        let dir = out.join(super::newdoc::STARTERS_DIR);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        for (name, text) in starters {
            crate::fsutil::create_new(&dir.join(name), text.as_bytes()).map_err(|e| e.to_string())?;
        }
    }
    let packages = known.map(|e| e.upstream.packages.clone()).unwrap_or_default();
    let meta = SetMeta {
        name: name.clone(),
        version: version.clone(),
        imported_at: crate::today::today_string(),
        source,
        logo_file: logo_file.clone(),
        catalogue: asked.map(|e| e.id.clone()),
        packages: packages.clone(),
        accent: known.and_then(|e| e.offer.accent.clone()),
    };
    let meta_text = toml::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    crate::fsutil::create_new(&out.join("set.toml"), meta_text.as_bytes()).map_err(|e| e.to_string())?;
    sets::save_settings(out, &known.map(|e| e.settings.clone()).unwrap_or_default())?;
    let readme = known.map_or_else(|| UNKNOWN_README.to_string(), Entry::readme_text);
    crate::fsutil::create_new(&out.join("README.md"), readme.as_bytes()).map_err(|e| e.to_string())?;
    Ok(Imported { id, name, version, kinds: kinds.len(), replaced: false, logo_needed: logo_file.is_some(), packages })
}

fn check_cancelled(handle: &Handle) -> Result<(), String> {
    if handle.cancel.load(std::sync::atomic::Ordering::SeqCst) {
        Err("cancelled".to_string())
    } else {
        Ok(())
    }
}

/// A set from an archive Shale knows nothing about, or the whole of tuda-ci: docstrip makes the
/// class files when there are only `.dtx` and `.ins`, and the shallowest folder with class or
/// package files is copied into `tex/`.
fn discover(src: &Path, tex: &Path, scratch: &Path, req: &Request, handle: &Handle, notify: &dyn Fn()) -> Result<(), String> {
    // no class files, only .ins and .dtx: make them with docstrip
    let mut all = vec![];
    files_below(src, src, &mut all);
    if !all.iter().any(|p| has_ext(p, &["cls"])) {
        let inses: Vec<&PathBuf> = all.iter().filter(|p| has_ext(p, &["ins"])).collect();
        if !inses.is_empty() {
            let engine = req.engine.as_ref().ok_or("these templates need docstrip to make their class files, and no TeX is usable: install or choose one in this page first")?;
            handle.stage(Stage::Generate);
            notify();
            for ins in inses {
                check_cancelled(handle)?;
                let name = ins.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if !valid_ins_name(&name) {
                    return Err(format!("{} cannot be run through docstrip (an odd file name)", ins.display()));
                }
                docstrip(engine, "lualatex", handle, &src.join(ins).parent().map(Path::to_path_buf).unwrap_or_else(|| src.to_path_buf()), scratch, &name)?;
            }
        }
    }
    check_cancelled(handle)?;
    // plain templates have no class or package: a folder of `.tex` files and the images they use is a set too (#704)
    let root = class_root(src).or_else(|| shallowest_with(src, &["tex"])).ok_or("no class or package files (.cls, .sty) or .tex files were found in these templates")?;
    let mut files = vec![];
    files_below(&root, &root, &mut files);
    let mut copied = 0;
    for rel in files.iter().filter(|p| has_ext(p, &TEX_FILES)) {
        let to = tex.join(rel);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        crate::fsutil::copy_new(&root.join(rel), &to).map_err(|e| format!("{} could not be copied ({e})", rel.display()))?;
        copied += 1;
    }
    if copied == 0 {
        return Err("no class or package files were found in these templates".into());
    }
    copy_assets(&root, tex, &files)?;
    Ok(())
}

/// The image types `\includegraphics` can read without conversion.
const ASSET_FILES: [&str; 5] = ["pdf", "png", "jpg", "jpeg", "eps"];

/// The text files whose `\includegraphics` and `\graphicspath` are read for the images to carry.
const ASSET_READERS: [&str; 4] = ["tex", "sty", "cls", "def"];

/// Copy the images (logos, pictures) that the template's files name with `\includegraphics{…}` into
/// `tex/` at the same relative place (the compile finds them through `TEXINPUTS`, TEX-026), so a
/// title page does not fail on a missing `hsh/Logo.pdf`. A name is looked up below `root` only, with
/// and without an extension and in the folders of a `\graphicspath`; a name with `..`, an absolute
/// one, a macro, a link and a file over the size limit are left out (the import is of hostile input).
fn copy_assets(root: &Path, tex: &Path, files: &[PathBuf]) -> Result<(), String> {
    let have: std::collections::HashSet<&PathBuf> = files.iter().collect();
    let mut names: Vec<String> = vec![];
    let mut dirs: Vec<String> = vec![String::new()];
    for rel in files.iter().filter(|p| has_ext(p, &ASSET_READERS)) {
        let Some(text) = crate::fsutil::read_small_to_string(root.join(rel), archive::MAX_FILE as usize) else { continue };
        let (n, d) = graphics_names(&text);
        names.extend(n);
        dirs.extend(d);
    }
    for name in names {
        for dir in &dirs {
            let Some(base) = plain_relative(&format!("{dir}{name}")) else { continue };
            let with_ext = ASSET_FILES.iter().map(|e| PathBuf::from(format!("{}.{e}", base.display())));
            let Some(found) = std::iter::once(base.clone()).chain(with_ext).find(|c| have.contains(c) && has_ext(c, &ASSET_FILES)) else { continue };
            let to = tex.join(&found);
            if to.exists() || std::fs::metadata(root.join(&found)).map_or(true, |m| m.len() > archive::MAX_FILE) {
                break;
            }
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            crate::fsutil::copy_new(&root.join(&found), &to).map_err(|e| format!("{} could not be copied ({e})", found.display()))?;
            break;
        }
    }
    Ok(())
}

/// `a/b.pdf` as a relative path of plain names; none for an absolute path, `..`, a macro or a
/// backslash (the text of a template is not trusted).
fn plain_relative(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.starts_with('/') || name.contains(['\\', '#', '$', '~', '%', '{', '}', '\0']) {
        return None;
    }
    let mut out = PathBuf::new();
    for part in name.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            p if p.contains(':') => return None,
            p => out.push(p),
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// The file names of the `\includegraphics[…]{name}` of a text and the folders of its
/// `\graphicspath{{a/}{b/}}`.
fn graphics_names(text: &str) -> (Vec<String>, Vec<String>) {
    let (mut names, mut dirs) = (vec![], vec![]);
    let mut rest = text;
    while let Some(at) = rest.find("\\includegraphics") {
        rest = &rest[at + "\\includegraphics".len()..];
        let mut r = rest.trim_start_matches('*').trim_start();
        if let Some(opt) = r.strip_prefix('[') {
            let Some(end) = opt.find(']') else { continue };
            r = opt[end + 1..].trim_start();
        }
        if let Some(arg) = r.strip_prefix('{') {
            if let Some(end) = arg.find('}') {
                names.push(arg[..end].trim().to_string());
            }
        }
    }
    let mut rest = text;
    while let Some(at) = rest.find("\\graphicspath") {
        rest = &rest[at + "\\graphicspath".len()..];
        let Some(body) = rest.trim_start().strip_prefix('{') else { continue };
        let mut depth = 1;
        let mut cur = String::new();
        for c in body.chars() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    if depth == 1 && !cur.is_empty() {
                        dirs.push(std::mem::take(&mut cur));
                    }
                }
                c if depth == 2 => cur.push(c),
                _ => {}
            }
        }
    }
    (names, dirs)
}

/// A set of a catalogue entry that names what to copy (TEX-081): the pairs of `copy` from the
/// fetched files into the set (files and folders of any type, logos included), Shale's wrapper
/// files in `tex/`, and the entry's `.ins` files run with plain `pdftex` in their folders.
fn lay_out(entry: &Entry, src: &Path, out: &Path, scratch: &Path, req: &Request, handle: &Handle, notify: &dyn Fn()) -> Result<(), String> {
    for [from, to] in &entry.upstream.copy {
        check_cancelled(handle)?;
        let (from_path, to_path) = (src.join(from), out.join(to));
        let meta = std::fs::symlink_metadata(&from_path).map_err(|_| format!("{from} is not in the templates of “{}”: it was not imported", entry.name()))?;
        if meta.is_dir() {
            std::fs::create_dir_all(&to_path).map_err(|e| format!("{to} could not be made ({e})"))?;
            archive::copy_folder(&from_path, &to_path)?;
        } else if meta.is_file() && meta.len() <= archive::MAX_FILE {
            if let Some(parent) = to_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{to} could not be made ({e})"))?;
            }
            crate::fsutil::copy_new(&from_path, &to_path).map_err(|e| format!("{from} could not be copied ({e})"))?;
        } else {
            return Err(format!("{from} is a link, a special file or larger than {} MB: refused", archive::MAX_FILE >> 20));
        }
    }
    for (name, text) in &entry.wrappers {
        crate::fsutil::create_new(&out.join("tex").join(name), text.as_bytes()).map_err(|e| format!("{name} could not be written ({e})"))?;
    }
    if !entry.upstream.ins.is_empty() {
        let engine = req.engine.as_ref().ok_or("these templates need docstrip to make their class files, and no TeX is usable: install or choose one in this page first")?;
        handle.stage(Stage::Generate);
        notify();
        for ins in &entry.upstream.ins {
            check_cancelled(handle)?;
            let path = out.join(ins);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !valid_ins_name(&name) || !path.is_file() {
                return Err(format!("{ins} cannot be run through docstrip (it is not there, or an odd file name)"));
            }
            docstrip(engine, "pdftex", handle, path.parent().unwrap_or(out), scratch, &name)?;
        }
    }
    Ok(())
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
pub fn import(req: &Request, handle: &Handle, notify: &dyn Fn()) -> Result<Imported, String> {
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
        tracing::info_span!("flow.tex_setup.place", peer = "vault").in_scope(|| place(req, &out, &mut imported, handle))?;
        return Ok(imported);
    }
    let (src, source, name) = tracing::info_span!("flow.tex_setup.fetch", peer = "source").in_scope(|| fetch(req, handle, &work))?;
    if handle.cancel.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("cancelled".into());
    }
    notify();
    let out = work.path().join("out");
    std::fs::create_dir(&out).map_err(|e| e.to_string())?;
    let mut imported = tracing::info_span!("flow.tex_setup.build", peer = "tex").in_scope(|| build(&src, &out, source, name, req, handle, notify))?;
    handle.stage(Stage::Place);
    notify();
    tracing::info_span!("flow.tex_setup.place", peer = "vault").in_scope(|| place(req, &out, &mut imported, handle))?;
    Ok(imported)
}
