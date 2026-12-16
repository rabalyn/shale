//! What the programs of a compile may use and touch (SEC-037, EXT-277; moved from the host's `pdf/tex/confine.rs`, #1239). A document, a template or a
//! bibliography can carry Lua that LuaLaTeX runs, so a compile (1) names no bibliography biber would fetch or take from outside the folders it is given,
//! (2) works on a **private copy of the font cache** (`TEXMFVAR`, `TEXMFCACHE`, `TMPDIR` below the scratch folder) instead of the one the next compile,
//! and every other TeX of the user, would read, and (3) writes only into the scratch folder (`openout_any=p`). The sandbox of the whole helper is the
//! host's (EXT-224).

use shale_source_protocol::LatexOptions;
use shale_source_protocol::Programs;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// How long finding out where TeX keeps its files may take.
const ASK_TIMEOUT: Duration = Duration::from_secs(30);

/// The most bytes of the font cache that are copied for a compile; a bigger cache is left out (luaotfload builds what it needs again).
const CACHE_LIMIT: u64 = 1 << 30;

/// The separator of TeX's search paths (kpathsea's `ENV_SEP`): `;` on Windows, `:` elsewhere.
pub const SEARCH_PATH_SEP: char = if cfg!(windows) { ';' } else { ':' };

/// Whether the name of a bibliography in a `.bcf` is a file below the folders biber searches: no web address, no absolute path, no drive, no folder up,
/// nothing that is not a plain character of a file name.
pub fn plain_data_file(name: &str) -> bool {
    let ok_char = |c: char| c.is_alphanumeric() || " _-.,+()@=/".contains(c);
    !name.is_empty() && !name.starts_with(['/', '-', ' ']) && name.chars().all(ok_char) && name.split('/').all(|part| part != "..")
}

/// The first bibliography of a `.bcf` (biblatex's control file) that biber should not be given: the name of a `bcf:datasource` that is no
/// [`plain_data_file`] (a web address, an absolute path, a folder up).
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

/// The folders `kpsewhich -expand-var` printed for the variables `names`, as `line` (the values joined with `|`) says them.
pub fn parse_trees<'a>(names: &[&'a str], output: &str) -> Vec<(&'a str, Vec<PathBuf>)> {
    let Some(line) = output.lines().find(|l| l.matches('|').count() == names.len() - 1) else { return vec![] };
    names
        .iter()
        .zip(line.split('|'))
        .map(|(name, value)| {
            let folders = value.split(SEARCH_PATH_SEP).map(|f| f.trim_start_matches("!!")).filter(|f| !f.is_empty() && !f.contains(['{', '$'])).map(PathBuf::from).collect();
            (*name, folders)
        })
        .collect()
}

/// Where TeX keeps its font caches, as `kpsewhich` expands the variables. Empty when it cannot be asked.
fn cache_roots(programs: &dyn Programs, work: &Path, cancel: &AtomicBool) -> Vec<PathBuf> {
    const NAMES: [&str; 3] = ["TEXMFCACHE", "TEXMFSYSVAR", "TEXMFVAR"];
    let args = [OsString::from(format!("-expand-var={}", NAMES.map(|n| format!("${n}")).join("|")))];
    let Ok(ran) = programs.run("kpsewhich", &args, work, &[], ASK_TIMEOUT, cancel) else { return vec![] };
    parse_trees(&NAMES, &ran.tail).into_iter().flat_map(|(_, folders)| folders).collect()
}

/// Copy a folder with its files and sub folders (links are left out, nothing is linked: every file is a copy of its own) into `to`; stops without an
/// error when more than `left` bytes would be copied.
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
            shale_fsio::copy_new_scratch(&entry.path(), &target)?;
        }
    }
    Ok(())
}

/// The cache folder of this TeX that holds a font names database (`luaotfload-names.*`), the first of `sources`.
fn shared_cache(sources: &[PathBuf]) -> Option<PathBuf> {
    let has_names = |cache: &Path| std::fs::read_dir(cache.join("generic").join("names")).ok().is_some_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with("luaotfload-names")));
    sources.iter().map(|d| d.join("luatex-cache")).find(|d| has_names(d))
}

/// Prepare a compile in `work` (the scratch folder): the private font cache (a copy of the cache of this TeX, which stays as it is) and the temporary
/// folder. The environment of the programs: where the private cache is, `openout_any=p` (a document writes only into its own folder, not into a
/// parent or a dot file), `max_print_line` (a log line is never broken), and the template search paths `inputs` for `TEXINPUTS` and `bib` for `BIBINPUTS`.
pub fn prepare(programs: &dyn Programs, work: &Path, opts: &LatexOptions, inputs: OsString, bib: OsString, cancel: &AtomicBool) -> std::io::Result<Vec<(OsString, OsString)>> {
    let private = work.join("texmf-var");
    std::fs::create_dir_all(&private)?;
    let sources: Vec<PathBuf> = cache_roots(programs, work, cancel).into_iter().chain(opts.tex_trees.iter().map(PathBuf::from)).collect();
    if let Some(shared) = shared_cache(&sources).or_else(|| sources.iter().map(|d| d.join("luatex-cache")).find(|d| d.is_dir())) {
        let mut left = CACHE_LIMIT;
        copy_tree(&shared, &private.join("luatex-cache"), &mut left)?;
    }
    let temp = work.join("tmp");
    std::fs::create_dir_all(&temp)?;
    let name = |n: &str| OsString::from(n);
    Ok(vec![
        (name("TEXINPUTS"), inputs),
        (name("BIBINPUTS"), bib),
        (name("openout_any"), name("p")),
        // TeX breaks the lines of its log at 79 characters, and a file name of a long path would end up in two lines: the file and line of an error would be lost
        (name("max_print_line"), name("10000")),
        (name("TEXMFVAR"), private.clone().into_os_string()),
        (name("TEXMFCACHE"), private.into_os_string()),
        (name("TMPDIR"), temp.clone().into_os_string()),
        (name("TEMP"), temp.clone().into_os_string()),
        (name("TMP"), temp.into_os_string()),
    ])
}
