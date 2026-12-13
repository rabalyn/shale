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
use std::ffi::OsString;
use std::path::{Path, PathBuf};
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
#[cfg(test)]
pub(crate) fn engine_read(latex: &shale_source_protocol::LatexOptions) -> Vec<PathBuf> {
    let trees: Vec<PathBuf> = latex.tex_trees.iter().map(PathBuf::from).collect();
    let mut read = read_set(Path::new(&latex.tex_bin), &trees);
    read.extend(home_read());
    read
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
    let folders_of = |name: &str| known.iter().find(|(n, _)| *n == name).map(|(_, f)| f.clone()).unwrap_or_default();
    // the private cache: what luaotfload built in this TeX (the font names and the fonts it read before), copied
    let private = work.join("texmf-var");
    std::fs::create_dir_all(&private)?;
    let sources = [folders_of("TEXMFCACHE"), folders_of("TEXMFSYSVAR"), folders_of("TEXMFVAR")].concat();
    let mut shared = shared_cache(&sources);
    if shared.is_none() && !sources.is_empty() {
        // a TeX that never built its font names database: it is built once here, by the program itself with no document at all
        // (a private copy would be built again by every compile), and what it made is then copied like any other cache
        // it writes the cache of this TeX (what the next compile copies), which it makes where it is not there yet
        let caches: Vec<PathBuf> = sources.clone();
        for d in &caches {
            let _ = std::fs::create_dir_all(d);
        }
        let write: Vec<PathBuf> = std::iter::once(work.to_path_buf()).chain(caches).collect();
        let mut update = engine.tool("luaotfload-tool", &Tool { write: &write, timeout: Some(FONTS_TIMEOUT), ..Tool::default() });
        update.arg("--update").current_dir(work);
        let _ = proc::run(update, FONTS_TIMEOUT, cancel, |_| {});
        shared = shared_cache(&sources);
    }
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
