//! Building a template set (EXT-273; moved from the host's `pdf/tex/import.rs`, #1239): the archive the host fetched (or the person's folder) becomes the folder `set/` of the
//! output folder, whole, or nothing. The steps:
//!
//! 1. the archive is unpacked into the scratch folder (`unpack.rs`: hostile input, every refusal there), or the person's folder is copied;
//! 2. a set of a catalogue entry that names what to copy is laid out as the entry says (`lay_out`); any other set is *discovered*: the class and package files are found, and when the
//!    archive has only `.dtx` and `.ins` docstrip makes them (`discover`), and the images the files name are carried along (`copy_assets`);
//! 3. the manifests of Shale (`set.toml`, `settings.toml`, `kinds/`, `starters/`, `README.md`) are written from what the catalogue knows of the set;
//! 4. the result is checked against the rules of the protocol ([`shale_source_protocol::check_set_file`], the caps) and summed up.
//!
//! The helper never writes the vault and has no network (EXT-138, EXT-147, EXT-277): the host places the set after its own check (EXT-274). Docstrip is a TeX program, so it runs through
//! the [`Programs`] of the request, in a folder of the scratch or output folder, with the private environment of a compile (`confine.rs`). The catalogue is the [`Catalogue`] the
//! helper is built with.

use crate::confine;
use crate::unpack::{copy_folder, copy_new, extract_file, single_root, write_new};
use serde::Serialize;
use shale_source_protocol::{check_set_file, Programs, RanEnding, SetSummary, TemplateInput, TemplateSource, TemplatesBuild, TemplatesResult, INPUT_FOLDER, MAX_SET_BYTES, MAX_SET_FILES, MAX_SET_FILE_BYTES, SET_FOLDER};
use shale_source_protocol::{EngineOutcome, MAX_DIAGNOSTIC_TEXT};
use std::cell::OnceCell;
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The folder of the starter notes of a set, below the set (the host's `newdoc::STARTERS_DIR`).
const STARTERS_DIR: &str = "starters";

/// The note of a set that has no manifests of Shale's.
const UNKNOWN_README: &str = include_str!("../../../assets/tex/sets/unknown-README.md");

/// What the catalogue knows of one entry: everything a set of it is made of (EXT-273).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// The folder name below `templates/tex`.
    pub id: String,
    /// The name shown in lists.
    pub name: String,
    /// The version a set shows when its classes do not say one: the pinned commit.
    pub version: Option<String>,
    /// `(file, class)`: the class file whose `\ProvidesExplClass` line says the version.
    pub version_from: Option<(String, String)>,
    /// The entry names what to copy, or is a TeX Live package: its set is laid out as the entry says. Without both, the class files are found in the archive.
    pub adapter: bool,
    /// The pairs of `copy` from the fetched files into the set (files and folders of any type, logos included).
    pub copy: Vec<[String; 2]>,
    /// The `.ins` files run with plain `pdftex` in their folders (in the set, after the copy).
    pub ins: Vec<String>,
    /// `(file name, text)` of the files Shale adds to the set's `tex/`.
    pub wrappers: Vec<(String, String)>,
    /// `(id, text of kinds/<id>.toml)`.
    pub kinds: Vec<(String, String)>,
    /// `(file name, text)` of the starter notes and the files they name.
    pub starters: Vec<(String, String)>,
    /// The text of `settings.toml` a new set starts with.
    pub settings: String,
    /// The note in the set's folder.
    pub readme: String,
    /// The TeX Live packages the templates need beyond Shale's list.
    pub packages: Vec<String>,
    /// The name of the logo file without its extension: the set needs a logo the person supplies.
    pub logo_file: Option<String>,
    /// What the accent setting is called.
    pub accent_label: Option<String>,
}

/// The entries the helper knows (EXT-273).
pub trait Catalogue: Send + Sync {
    /// The entry of an id.
    fn entry(&self, id: &str) -> Option<Recipe>;
    /// The entry that a set with these files is: the first whose signature file is in `tex_dir`.
    fn recognise(&self, tex_dir: &Path) -> Option<Recipe>;
}

/// A catalogue without an entry: every set is discovered.
pub struct NoCatalogue;

impl Catalogue for NoCatalogue {
    fn entry(&self, _: &str) -> Option<Recipe> {
        None
    }

    fn recognise(&self, _: &Path) -> Option<Recipe> {
        None
    }
}

/// The catalogue this helper is built with.
pub fn catalogue() -> &'static dyn Catalogue {
    &NoCatalogue
}

/// Why a build stopped.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    Failed(String),
    Cancelled,
    Limit(String),
}

impl From<String> for Stop {
    fn from(text: String) -> Stop {
        Stop::Failed(text)
    }
}

impl From<&str> for Stop {
    fn from(text: &str) -> Stop {
        Stop::Failed(text.to_string())
    }
}

/// What a build needs besides the request.
pub struct Job<'a> {
    pub req: &'a TemplatesBuild,
    pub programs: &'a dyn Programs,
    pub catalogue: &'a dyn Catalogue,
    pub cancel: &'a AtomicBool,
    /// The wall time of the whole build is over at this moment.
    pub deadline: Instant,
    /// Hears what the build is doing now (for the host's progress list).
    pub progress: &'a dyn Fn(&str),
}

struct Ctx<'a> {
    job: &'a Job<'a>,
    scratch: PathBuf,
    /// The environment of docstrip, made when the first run needs it.
    env: OnceCell<Vec<(OsString, OsString)>>,
}

impl Ctx<'_> {
    fn check_cancelled(&self) -> Result<(), Stop> {
        if self.job.cancel.load(Ordering::SeqCst) {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }

    /// The time the next program may take: one run's limit, or what is left of the build.
    fn limit(&self) -> Result<Duration, Stop> {
        let left = self.job.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Stop::Limit("the build of the template set reached its time limit".into()));
        }
        Ok(left.min(Duration::from_secs(self.job.req.latex.run_limit_seconds())))
    }

    fn env(&self) -> Result<&[(OsString, OsString)], Stop> {
        if self.env.get().is_none() {
            let mut env = confine::prepare(self.job.programs, &self.scratch.join("docstrip"), &self.job.req.latex, OsString::new(), OsString::new()).map_err(|e| format!("the scratch folder could not be prepared ({e})"))?;
            // docstrip reads the files of its own folder; the search paths of a compile are not its business
            env.retain(|(k, _)| k != "TEXINPUTS" && k != "BIBINPUTS");
            let _ = self.env.set(env);
        }
        Ok(self.env.get().map_or(&[][..], Vec::as_slice))
    }
}

/// A file name docstrip may be started on (it goes on a command line).
fn valid_ins_name(name: &str) -> bool {
    name.ends_with(".ins") && !name.starts_with(['-', '.']) && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

/// Run docstrip (`program` on an `.ins` file: LuaLaTeX for what is found in an archive, plain `pdftex` for a catalogue entry's `ins` list) in the folder of the file.
fn docstrip(ctx: &Ctx, program: &str, dir: &Path, ins: &str) -> Result<(), Stop> {
    let limit = ctx.limit()?;
    let args: Vec<OsString> = ["-interaction=nonstopmode", "-halt-on-error", "-no-shell-escape", ins].map(OsString::from).to_vec();
    let ran = ctx.job.programs.run(program, &args, dir, ctx.env()?, limit).map_err(|e| format!("docstrip could not be started ({e}); check Settings → LaTeX"))?;
    ctx.check_cancelled()?;
    match ran.ending {
        RanEnding::TimedOut => Err(Stop::Limit(format!("docstrip on {ins} took more than {} seconds and was stopped", limit.as_secs()))),
        RanEnding::Exited(Some(0)) => Ok(()),
        RanEnding::Exited(_) => {
            let lines: Vec<&str> = ran.tail.lines().collect();
            let from = lines.len().saturating_sub(8);
            Err(Stop::Failed(format!("docstrip on {ins} failed:\n{}", lines[from..].join("\n"))))
        }
    }
}

// ---------------------------------------------------------------- finding the files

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

/// The shallowest folder with class or package files (`tex/` in tuda-ci's archive, the top folder of a repository that keeps them there).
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

/// A set from an archive Shale knows nothing about, or the whole of tuda-ci: docstrip makes the class files when there are only `.dtx` and `.ins`, and the shallowest folder with
/// class or package files is copied into `tex/`.
fn discover(ctx: &Ctx, src: &Path, tex: &Path) -> Result<(), Stop> {
    // no class files, only .ins and .dtx: make them with docstrip
    let mut all = vec![];
    files_below(src, src, &mut all);
    if !all.iter().any(|p| has_ext(p, &["cls"])) {
        let inses: Vec<&PathBuf> = all.iter().filter(|p| has_ext(p, &["ins"])).collect();
        if !inses.is_empty() {
            (ctx.job.progress)("Making the class files with docstrip");
            for ins in inses {
                ctx.check_cancelled()?;
                let name = ins.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if !valid_ins_name(&name) {
                    return Err(Stop::Failed(format!("{} cannot be run through docstrip (an odd file name)", ins.display())));
                }
                docstrip(ctx, "lualatex", &src.join(ins).parent().map(Path::to_path_buf).unwrap_or_else(|| src.to_path_buf()), &name)?;
            }
        }
    }
    ctx.check_cancelled()?;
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
        copy_new(&root.join(rel), &to).map_err(|e| format!("{} could not be copied ({e})", rel.display()))?;
        copied += 1;
    }
    if copied == 0 {
        return Err(Stop::Failed("no class or package files were found in these templates".into()));
    }
    copy_assets(&root, tex, &files)?;
    Ok(())
}

/// The image types `\includegraphics` can read without conversion.
const ASSET_FILES: [&str; 5] = ["pdf", "png", "jpg", "jpeg", "eps"];

/// The text files whose `\includegraphics` and `\graphicspath` are read for the images to carry.
const ASSET_READERS: [&str; 4] = ["tex", "sty", "cls", "def"];

/// The text of a plain file of at most `limit` bytes, none when it is a link, too large or not UTF-8.
fn read_small(path: &Path, limit: u64) -> Option<String> {
    std::fs::symlink_metadata(path).ok().filter(|m| m.is_file() && m.len() <= limit)?;
    String::from_utf8(std::fs::read(path).ok()?).ok()
}

/// Copy the images (logos, pictures) that the template's files name with `\includegraphics{…}` into `tex/` at the same relative place (the compile finds them through `TEXINPUTS`,
/// TEX-026), so a title page does not fail on a missing `hsh/Logo.pdf`. A name is looked up below `root` only, with and without an extension and in the folders of a `\graphicspath`;
/// a name with `..`, an absolute one, a macro, a link and a file over the size limit are left out (the import is of hostile input).
fn copy_assets(root: &Path, tex: &Path, files: &[PathBuf]) -> Result<(), String> {
    let have: HashSet<&PathBuf> = files.iter().collect();
    let mut names: Vec<String> = vec![];
    let mut dirs: Vec<String> = vec![String::new()];
    for rel in files.iter().filter(|p| has_ext(p, &ASSET_READERS)) {
        let Some(text) = read_small(&root.join(rel), MAX_SET_FILE_BYTES) else { continue };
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
            if to.exists() || std::fs::metadata(root.join(&found)).map_or(true, |m| m.len() > MAX_SET_FILE_BYTES) {
                break;
            }
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            copy_new(&root.join(&found), &to).map_err(|e| format!("{} could not be copied ({e})", found.display()))?;
            break;
        }
    }
    Ok(())
}

/// `a/b.pdf` as a relative path of plain names; none for an absolute path, `..`, a macro or a backslash (the text of a template is not trusted).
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

/// The file names of the `\includegraphics[…]{name}` of a text and the folders of its `\graphicspath{{a/}{b/}}`.
pub fn graphics_names(text: &str) -> (Vec<String>, Vec<String>) {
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

/// A set of a catalogue entry that names what to copy (TEX-081): the pairs of `copy` from the fetched files into the set (files and folders of any type, logos included), Shale's
/// wrapper files in `tex/`, and the entry's `.ins` files run with plain `pdftex` in their folders.
fn lay_out(ctx: &Ctx, recipe: &Recipe, src: &Path, out: &Path) -> Result<(), Stop> {
    for [from, to] in &recipe.copy {
        ctx.check_cancelled()?;
        let (from_path, to_path) = (src.join(from), out.join(to));
        let meta = std::fs::symlink_metadata(&from_path).map_err(|_| format!("{from} is not in the templates of “{}”: it was not imported", recipe.name))?;
        if meta.is_dir() {
            std::fs::create_dir_all(&to_path).map_err(|e| format!("{to} could not be made ({e})"))?;
            copy_folder(&from_path, &to_path)?;
        } else if meta.is_file() && meta.len() <= MAX_SET_FILE_BYTES {
            if let Some(parent) = to_path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{to} could not be made ({e})"))?;
            }
            copy_new(&from_path, &to_path).map_err(|e| format!("{from} could not be copied ({e})"))?;
        } else {
            return Err(Stop::Failed(format!("{from} is a link, a special file or larger than {} MB: refused", MAX_SET_FILE_BYTES >> 20)));
        }
    }
    for (name, text) in &recipe.wrappers {
        let to = out.join("tex").join(name);
        write_new(&to, text.as_bytes()).map_err(|e| format!("{name} could not be written ({e})"))?;
    }
    if !recipe.ins.is_empty() {
        (ctx.job.progress)("Making the class files with docstrip");
        for ins in &recipe.ins {
            ctx.check_cancelled()?;
            let path = out.join(ins);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !valid_ins_name(&name) || !path.is_file() {
                return Err(Stop::Failed(format!("{ins} cannot be run through docstrip (it is not there, or an odd file name)")));
            }
            docstrip(ctx, "pdftex", path.parent().unwrap_or(out), &name)?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- the manifests

/// A file name or repository name without `.tar.gz`, `.zip` or `.git`.
pub fn strip_archive_ext(name: &str) -> &str {
    name.strip_suffix(".tar.gz").or_else(|| name.strip_suffix(".zip")).or_else(|| name.strip_suffix(".git")).unwrap_or(name)
}

/// A folder name made from a repository or file name (`Tuda_Latex Templates.zip` → `tuda_latex-templates`).
pub fn id_from(name: &str) -> String {
    let stem = strip_archive_ext(name);
    let id: String = stem.to_lowercase().chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c) { c } else { '-' }).collect();
    let id = id.trim_matches(['.', '-']).chars().take(40).collect::<String>();
    if id.is_empty() {
        "templates".into()
    } else {
        id
    }
}

/// `\ProvidesExplClass{tudapub}{2026-06-08}{4.06}` as "4.06".
fn provided_version(class_file: &str, class: &str) -> Option<String> {
    let at = class_file.find(&format!("\\ProvidesExplClass{{{class}}}"))?;
    let rest = &class_file[at..];
    let mut groups = rest.split('{').skip(1).map(|g| g.split('}').next().unwrap_or(""));
    let version = groups.nth(2)?.trim();
    (!version.is_empty() && version.len() < 20).then(|| version.to_string())
}

/// `set.toml`: what a set is (the same keys as the host's `SetMeta`).
#[derive(Serialize)]
struct SetToml<'a> {
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<&'a str>,
    imported_at: &'a str,
    source: &'a TemplateSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    logo_file: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    catalogue: Option<&'a str>,
    #[serde(skip_serializing_if = "no_packages")]
    packages: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    accent: Option<AccentToml<'a>>,
}

/// Whether there are no packages to write (serde hands over a reference to the field).
fn no_packages(packages: &&[String]) -> bool {
    packages.is_empty()
}

#[derive(Serialize)]
struct AccentToml<'a> {
    label: &'a str,
}

/// The names of the files `dir` holds directly, with the extension taken off, in order.
fn stems(dir: &Path, extension: &str) -> Vec<String> {
    let mut found: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).filter_map(|n| n.strip_suffix(extension).map(String::from)).collect();
    found.sort();
    found
}

fn put_all(dir: &Path, files: &[(String, String)]) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    for (name, text) in files {
        write_new(&dir.join(name), text.as_bytes()).map_err(|e| format!("{name} could not be written ({e})"))?;
    }
    Ok(())
}

/// Everything of the set in `out`: `tex/`, `kinds/`, `starters/`, `set.toml`, `settings.toml` (a known set) and `README.md`; the summary of it.
fn assemble(ctx: &Ctx, src: &Path, out: &Path) -> Result<SetSummary, Stop> {
    let req = ctx.job.req;
    let tex = out.join("tex");
    std::fs::create_dir_all(&tex).map_err(|e| e.to_string())?;
    let asked = match &req.entry {
        Some(id) => Some(ctx.job.catalogue.entry(id).ok_or_else(|| format!("this add-on has no catalogue entry {id:?}"))?),
        None => None,
    };
    match asked.as_ref().filter(|r| r.adapter) {
        Some(recipe) => {
            (ctx.job.progress)("Laying out the set");
            lay_out(ctx, recipe, src, out)?
        }
        None => discover(ctx, src, &tex)?,
    }
    ctx.check_cancelled()?;
    // the entry that was asked for, or the one these files are (a tuda-ci from CTAN, from a folder)
    let known = asked.clone().or_else(|| ctx.job.catalogue.recognise(&tex));
    let (id, name, version, logo_file) = match &known {
        Some(r) => {
            let class_version = r.version_from.as_ref().and_then(|(file, class)| std::fs::read(tex.join(file)).ok().and_then(|b| String::from_utf8(b).ok()).and_then(|t| provided_version(&t, class)));
            (r.id.clone(), r.name.clone(), class_version.or_else(|| r.version.clone()), r.logo_file.clone())
        }
        None => {
            let derived = req.name.clone().unwrap_or_else(|| "templates".into());
            (id_from(&derived), strip_archive_ext(&derived).chars().take(128).collect::<String>(), None, None)
        }
    };
    let none: &[(String, String)] = &[];
    put_all(&out.join("kinds"), &known.as_ref().map_or(none, |r| &r.kinds[..]).iter().map(|(k, t)| (format!("{k}.toml"), t.clone())).collect::<Vec<_>>())?;
    put_all(&out.join(STARTERS_DIR), known.as_ref().map_or(none, |r| &r.starters[..]))?;
    let packages = known.as_ref().map(|r| r.packages.clone()).unwrap_or_default();
    let meta = SetToml {
        name: &name,
        version: version.as_deref(),
        imported_at: &req.imported_at,
        source: &req.source,
        logo_file: logo_file.as_deref(),
        catalogue: asked.as_ref().map(|r| r.id.as_str()),
        packages: &packages,
        accent: known.as_ref().and_then(|r| r.accent_label.as_deref()).map(|label| AccentToml { label }),
    };
    let meta_text = toml::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    write_new(&out.join("set.toml"), meta_text.as_bytes()).map_err(|e| e.to_string())?;
    if let Some(r) = &known {
        write_new(&out.join("settings.toml"), r.settings.as_bytes()).map_err(|e| e.to_string())?;
    }
    let readme = known.as_ref().map_or(UNKNOWN_README, |r| r.readme.as_str());
    write_new(&out.join("README.md"), readme.as_bytes()).map_err(|e| e.to_string())?;
    let (files, bytes) = check_tree(out)?;
    let kinds = stems(&out.join("kinds"), ".toml");
    Ok(SetSummary { id, name, version, kinds, files, bytes, logo_needed: logo_file.is_some(), packages })
}

/// What the proposed folder holds, checked against the rules the host checks it with (EXT-273, EXT-274): every file has a name and a place a set may have, no link or special file,
/// at most [`MAX_SET_FILES`] files and [`MAX_SET_BYTES`] bytes, at most [`MAX_SET_FILE_BYTES`] in one. The count of files and the bytes.
fn check_tree(out: &Path) -> Result<(u32, u64), String> {
    fn walk(base: &Path, dir: &Path, files: &mut u32, bytes: &mut u64) -> Result<(), String> {
        for entry in std::fs::read_dir(dir).map_err(|e| format!("{} cannot be read ({e})", dir.display()))? {
            let entry = entry.map_err(|e| e.to_string())?;
            let meta = std::fs::symlink_metadata(entry.path()).map_err(|e| e.to_string())?;
            let rel = entry.path().strip_prefix(base).map(|p| p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/")).unwrap_or_default();
            if meta.is_dir() {
                walk(base, &entry.path(), files, bytes)?;
                continue;
            }
            if !meta.is_file() {
                return Err(format!("{rel:?} is a link or a special file: the set was not built"));
            }
            check_set_file(&rel).map_err(|e| format!("{e}: the set was not built"))?;
            *files += 1;
            *bytes += meta.len();
            if meta.len() > MAX_SET_FILE_BYTES || *bytes > MAX_SET_BYTES || *files as usize > MAX_SET_FILES {
                return Err(format!("the set is larger than the limits ({MAX_SET_FILES} files, {} MB): the set was not built", MAX_SET_BYTES >> 20));
            }
        }
        Ok(())
    }
    let (mut files, mut bytes) = (0, 0);
    walk(out, out, &mut files, &mut bytes)?;
    Ok((files, bytes))
}

// ---------------------------------------------------------------- the build

fn run(job: &Job) -> Result<SetSummary, Stop> {
    let req = job.req;
    let (in_dir, out_dir, scratch) = (Path::new(&req.in_dir), Path::new(&req.out_dir), PathBuf::from(&req.scratch_dir));
    for (what, dir) in [("input", in_dir), ("output", out_dir)] {
        if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
            return Err(Stop::Failed(format!("the {what} folder is not a folder")));
        }
    }
    let ctx = Ctx { job, scratch, env: OnceCell::new() };
    let src = ctx.scratch.join("src");
    std::fs::create_dir_all(&src).map_err(|e| format!("the scratch folder could not be made ({e})"))?;
    (job.progress)("Reading the templates");
    let root = match &req.input {
        TemplateInput::Archive { file } => {
            extract_file(&in_dir.join(file), &src)?;
            if req.single_root {
                single_root(&src)
            } else {
                src.clone()
            }
        }
        TemplateInput::Folder => {
            copy_folder(&in_dir.join(INPUT_FOLDER), &src)?;
            src.clone()
        }
        TemplateInput::Empty => src.clone(),
    };
    ctx.check_cancelled()?;
    let out = out_dir.join(SET_FOLDER);
    std::fs::create_dir(&out).map_err(|e| format!("the folder for the set could not be made ({e})"))?;
    assemble(&ctx, &root, &out)
}

/// Build the set of the request (EXT-273): the answer says how it ended; a set is proposed only when it is `done`.
pub fn build(job: &Job) -> TemplatesResult {
    let text = |t: &str| t.chars().map(|c| if c.is_control() { ' ' } else { c }).take(MAX_DIAGNOSTIC_TEXT).collect::<String>();
    match run(job) {
        Ok(set) => TemplatesResult::done(set),
        Err(Stop::Failed(why)) => TemplatesResult::failed(&text(&why)),
        Err(Stop::Limit(why)) => TemplatesResult::ended(EngineOutcome::Limit, &text(&why)),
        Err(Stop::Cancelled) => TemplatesResult::ended(EngineOutcome::Cancelled, "the build of the template set was cancelled"),
    }
}
