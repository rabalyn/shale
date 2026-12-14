//! What the programs of a compile may use and touch (SEC-037, TEX-004). A document, a template or a bibliography
//! can carry Lua that LuaLaTeX runs (`\directlua`, the Lua of a package, the text biber writes into the `.bbl`), so
//! a compile (1) names no bibliography biber would fetch or take from outside the work folder, (2) works on a
//! **private copy of the font cache** (`TEXMFVAR`, `TEXMFCACHE`, `TMPDIR` below the work folder) instead of the
//! one the next compile, and every other TeX of the user, would read, and (3) where the system can (Linux:
//! Landlock, [`crate::sandbox`]) runs with only the folders of TeX and the fonts readable, only the work folder
//! writable, and no network.

use super::compile::SEARCH_PATH_SEP;
use super::engine::Engine;
use super::tool_policy::Tool;
use crate::proc_run as proc;
use crate::sandbox::{Env, Policy};
use shale_source_protocol::{LatexOptions, MAX_TEX_TREES};
use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

/// How long finding out where TeX keeps its files may take.
const ASK_TIMEOUT: Duration = Duration::from_secs(30);

/// How long building the font names database of a TeX that has none may take.
const FONTS_TIMEOUT: Duration = Duration::from_secs(600);

/// The most bytes of the font cache that are copied for a compile; a bigger cache is left out (luaotfload builds
/// what it needs again).
const CACHE_LIMIT: u64 = 1 << 30;

/// Folders below the home of the user that TeX may read: the fonts of the user (the TeX trees are named by `kpsewhich`).
pub(crate) const HOME_READ: [&str; 4] = [".fonts", ".local/share/fonts", ".config/fontconfig", ".cache/fontconfig"];

/// The variables of Shale's environment that the programs of a compile get (SEC-060): where things are (`PATH`, the home, the
/// temporary folder, the TeX trees the person named), the language and the clock; nothing else, so no token or key in the
/// environment of Shale reaches a document's Lua.
pub(crate) const KEEP_ENV: [&str; 22] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LANGUAGE",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "TERM",
    "SOURCE_DATE_EPOCH",
    "FORCE_SOURCE_DATE",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_CONFIG_HOME",
    "TEXMFHOME",
    "TEXMFLOCAL",
    "TEXMFCONFIG",
    "SystemRoot",
    "TEMP",
    "TMP",
    "USERPROFILE",
];

/// Whether the name of a bibliography in a `.bcf` is a file below the folders biber searches: no web address, no
/// absolute path, no drive, no folder up, nothing that is not a plain character of a file name.
pub fn plain_data_file(name: &str) -> bool {
    let ok_char = |c: char| c.is_alphanumeric() || " _-.,+()@=/".contains(c);
    !name.is_empty() && !name.starts_with(['/', '-', ' ']) && name.chars().all(ok_char) && name.split('/').all(|part| part != "..")
}

/// The first bibliography of a `.bcf` (biblatex's control file) that biber should not be given: the name of
/// a `bcf:datasource` that is no [`plain_data_file`] (a web address, an absolute path, a folder up).
pub fn unsafe_datasource(bcf: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bcf);
    let mut rest: &str = &text;
    while let Some(at) = rest.find("<bcf:datasource") {
        rest = &rest[at + "<bcf:datasource".len()..];
        let Some(open) = rest.find('>') else { return Some(rest.chars().take(40).collect()) };
        if rest[..open].ends_with('/') {
            continue;
        }
        let body = &rest[open + 1..];
        let Some(close) = body.find("</bcf:datasource>") else { return Some(body.chars().take(40).collect()) };
        let name = body[..close].trim();
        if !plain_data_file(name) {
            return Some(name.chars().take(80).collect());
        }
        rest = &body[close..];
    }
    None
}

/// Where TeX keeps its files, as `kpsewhich` expands the variables (`name`, the folders). Empty when it cannot be asked.
pub(crate) fn trees(engine: &Engine, work: &Path) -> Vec<(&'static str, Vec<PathBuf>)> {
    const NAMES: [&str; 9] = ["TEXMFROOT", "TEXMFHOME", "TEXMFLOCAL", "TEXMFVAR", "TEXMFSYSVAR", "TEXMFCONFIG", "TEXMFSYSCONFIG", "SELFAUTOPARENT", "TEXMFCACHE"];
    let mut cmd = engine.tool("kpsewhich", &Tool { write: &[work.to_path_buf()], ..Tool::default() });
    cmd.arg(format!("-expand-var={}", NAMES.map(|n| format!("${n}")).join("|"))).current_dir(work);
    let Ok(run) = proc::run(cmd, ASK_TIMEOUT, None, |_| {}) else { return vec![] };
    let text = run.tail_text();
    let Some(line) = text.lines().find(|l| l.matches('|').count() == NAMES.len() - 1) else { return vec![] };
    NAMES
        .iter()
        .zip(line.split('|'))
        .map(|(name, value)| {
            let folders = value.split(SEARCH_PATH_SEP).map(|f| f.trim_start_matches("!!")).filter(|f| !f.is_empty() && !f.contains(['{', '$'])).map(PathBuf::from).collect();
            (*name, folders)
        })
        .collect()
}

/// The folders of the TeX trees that a confined program reads, from what [`trees`] found: every tree but the two that hold the font cache (a compile has its own copy of
/// that, below its work folder).
pub(crate) fn read_trees(known: &[(&'static str, Vec<PathBuf>)]) -> Vec<PathBuf> {
    known.iter().filter(|(name, _)| !matches!(*name, "TEXMFVAR" | "TEXMFCACHE")).flat_map(|(_, folders)| folders.iter().cloned()).collect()
}

/// What a confined TeX program reads of TeX itself: the `trees`, the TeX Live the programs are in (the folder above `bin/<platform>`, only where that is a TeX Live tree: for
/// `/usr/bin` it would be `/`, and nothing would be kept from the programs) and the folder of the programs. Used by [`setup`] and, for the helper of an engine add-on, by
/// [`engine_read`].
pub(crate) fn read_set(bin_dir: &Path, trees: &[PathBuf]) -> Vec<PathBuf> {
    let mut read = trees.to_vec();
    if let Some(root) = bin_dir.ancestors().nth(2).filter(|r| r.join("texmf-dist").is_dir()) {
        read.push(root.to_path_buf());
    }
    read.push(bin_dir.to_path_buf());
    read
}

/// The folders below the home of the user that TeX may read: the fonts of the user ([`HOME_READ`]).
pub(crate) fn home_read() -> Vec<PathBuf> {
    crate::userdirs::home_dir().map(|home| HOME_READ.iter().map(|d| home.join(d)).collect()).unwrap_or_default()
}

/// What the helper of a `latex` engine may read besides its input folder (EXT-269): the TeX program folder and the TeX trees of the compile's options, as the confined LuaLaTeX
/// of the host reads them ([`read_set`]), and the fonts of the user ([`home_read`]). The programs the helper starts are inside the helper's sandbox and so read no more.
pub(crate) fn engine_read(latex: &LatexOptions) -> Vec<PathBuf> {
    let trees: Vec<PathBuf> = latex.tex_trees.iter().map(PathBuf::from).collect();
    let mut read = read_set(Path::new(&latex.tex_bin), &trees);
    read.extend(home_read());
    read
}

/// The absolute folder of the programs of the TeX `engine`: its own, or, for a TeX that has none, the folder of the `lualatex` that `path_var` finds. It runs nothing.
pub(crate) fn tex_bin(engine: &Engine, path_var: Option<&OsStr>) -> Result<String, String> {
    let bin = if engine.bin_dir.as_os_str().is_empty() { crate::exe_paths::find_in_path("lualatex", path_var).ok_or_else(|| "no lualatex in PATH".to_string())? } else { engine.bin_dir.clone() };
    bin.to_str().filter(|b| bin.is_absolute() && !b.contains(char::is_control)).map(String::from).ok_or_else(|| format!("the folder of the TeX programs, {}, is not an absolute path", bin.display()))
}

/// The options a `latex` engine is given for the TeX `engine` (EXT-268, EXT-280): the absolute folder of its programs (the folder of the managed TeX Live, or, for the TeX of the
/// computer, the folder of the `lualatex` that `path_var` finds) and the TeX trees `kpsewhich` names, which the confined programs read ([`read_trees`]). Runs `kpsewhich` in `work`
/// (a folder it may write), so call it from a job. `Err` says in words why the TeX cannot be named: no `lualatex` in `path_var`, or a folder that is not an absolute path.
pub(crate) fn latex_options(engine: &Engine, work: &Path, path_var: Option<&OsStr>) -> Result<LatexOptions, String> {
    let mut latex = LatexOptions::new(&tex_bin(engine, path_var)?);
    for tree in read_trees(&trees(engine, work)) {
        let plain = tree.is_absolute() && !tree.components().any(|c| c == Component::ParentDir);
        let Some(text) = tree.to_str().filter(|t| plain && !t.contains(char::is_control)) else { continue };
        if latex.tex_trees.len() < MAX_TEX_TREES && !latex.tex_trees.iter().any(|t| t == text) {
            latex.tex_trees.push(text.to_string());
        }
    }
    Ok(latex)
}

/// Copy a folder with its files and sub folders (links are left out) into `to`; stops without an error when more than `left` bytes would be copied.
fn copy_tree(from: &Path, to: &Path, left: &mut u64) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_tree(&entry.path(), &target, left)?;
        } else if kind.is_file() {
            let size = entry.metadata()?.len();
            if size > *left {
                return Ok(());
            }
            *left -= size;
            crate::fsutil::copy_new(&entry.path(), &target)?;
        }
    }
    Ok(())
}

/// The cache folder of this TeX that holds a font names database (`luaotfload-names.*`), the first of `sources`.
fn shared_cache(sources: &[PathBuf]) -> Option<PathBuf> {
    let has_names = |cache: &Path| std::fs::read_dir(cache.join("generic").join("names")).ok().is_some_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with("luaotfload-names")));
    sources.iter().map(|d| d.join("luatex-cache")).find(|d| has_names(d))
}

/// The folders that hold the font cache of a TeX, from what [`trees`] found.
fn cache_folders(known: &[(&'static str, Vec<PathBuf>)]) -> Vec<PathBuf> {
    let folders_of = |name: &str| known.iter().find(|(n, _)| *n == name).map(|(_, f)| f.clone()).unwrap_or_default();
    [folders_of("TEXMFCACHE"), folders_of("TEXMFSYSVAR"), folders_of("TEXMFVAR")].concat()
}

/// The cache folder of the TeX that holds a font names database, built first when there is none (a TeX that never built it): `luaotfload-tool --update` runs with no document at
/// all, confined as every program of TeX is ([`Tool`]: the system and the TeX trees read, `work` and the cache folders `sources` written, no network). It writes the cache of this
/// TeX, which it makes where it is not there yet, so the next compile finds it, and a private copy of it is not built again by every compile. None: there is no cache folder to
/// keep it in, or the build made none.
fn font_names_cache(engine: &Engine, work: &Path, sources: &[PathBuf], cancel: Option<&std::sync::atomic::AtomicBool>) -> Option<PathBuf> {
    let shared = shared_cache(sources);
    if shared.is_some() || sources.is_empty() {
        return shared;
    }
    for d in sources {
        let _ = std::fs::create_dir_all(d);
    }
    let write: Vec<PathBuf> = std::iter::once(work.to_path_buf()).chain(sources.iter().cloned()).collect();
    let mut update = engine.tool("luaotfload-tool", &Tool { write: &write, timeout: Some(FONTS_TIMEOUT), ..Tool::default() });
    update.arg("--update").current_dir(work);
    let _ = proc::run(update, FONTS_TIMEOUT, cancel, |_| {});
    shared_cache(sources)
}

/// Make sure that the TeX `engine` has its font names database (EXT-280): the compile of the LaTeX add-on's helper cannot write the shared TeX tree (its sandbox keeps it read-only,
/// EXT-269), so the host builds the database where it can, before the first compile and after an install or an update of the managed TeX Live, and the helper copies what is there
/// (`confine::prepare` of the add-on). Cheap when the database is there (`kpsewhich` and a look at the cache folders); builds it otherwise, which takes minutes, so call it from a job.
/// `work` is a folder the programs may write. Whether the database is there afterwards: a TeX with no cache folder to name, or a failed build, leaves the compile to build a private
/// one (slower, and the same result).
///
/// *Gated for tests until the LaTeX export calls it before the first compile of a session (lane L4b of #1239 removes the gate with its call, so that the build has no dead code before).*
#[cfg(test)]
pub(crate) fn ensure_font_names(engine: &Engine, work: &Path, cancel: Option<&std::sync::atomic::AtomicBool>) -> bool {
    let sources = cache_folders(&trees(engine, work));
    font_names_cache(engine, work, &sources, cancel).is_some()
}

/// What a compile is started with besides the engine's own folder.
#[derive(Debug, Default)]
pub struct Setup {
    /// environment variables for `lualatex` and `biber`
    pub env: Vec<(&'static str, OsString)>,
    /// the sandbox policy, when the engine is to run in one
    pub policy: Option<Policy>,
}

/// Prepare a compile in `work`: the private font cache (a copy of the cache of this TeX, which stays as it is), the
/// temporary folder and, when the engine is confined, the policy for the sandbox. `tex_inputs`: the template
/// folders, which are read.
pub fn setup(engine: &Engine, work: &Path, tex_inputs: &[PathBuf], cancel: Option<&std::sync::atomic::AtomicBool>) -> std::io::Result<Setup> {
    let known = trees(engine, work);
    // the private cache: what luaotfload built in this TeX (the font names and the fonts it read before), copied
    let private = work.join("texmf-var");
    std::fs::create_dir_all(&private)?;
    let sources = cache_folders(&known);
    // a TeX that never built its font names database gets it built once here (a private copy would be built again by every compile), and what it made is then copied like any other cache
    let shared = font_names_cache(engine, work, &sources, cancel);
    if let Some(shared) = shared.or_else(|| sources.iter().map(|d| d.join("luatex-cache")).find(|d| d.is_dir())) {
        let mut left = CACHE_LIMIT;
        copy_tree(&shared, &private.join("luatex-cache"), &mut left)?;
    }
    let temp = work.join("tmp");
    std::fs::create_dir_all(&temp)?;
    let env = vec![("TEXMFVAR", private.clone().into_os_string()), ("TEXMFCACHE", private.into_os_string()), ("TMPDIR", temp.clone().into_os_string()), ("TEMP", temp.clone().into_os_string()), ("TMP", temp.into_os_string())];
    let policy = engine.confine.then(|| {
        let mut read = crate::sandbox::policies::system_read();
        read.extend(read_set(&engine.bin_dir, &read_trees(&known)));
        read.extend(tex_inputs.iter().cloned());
        read.extend(home_read());
        Policy { read, write: vec![work.to_path_buf(), PathBuf::from("/dev/null")], env: Env::Clean(KEEP_ENV.iter().map(std::ffi::OsString::from).collect()), ..Policy::default() }
    });
    Ok(Setup { env, policy })
}
