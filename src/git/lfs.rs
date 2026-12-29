//! Media files in Git LFS (ADR-0015, SYNC-016…SYNC-019, SYNC-021, SYNC-022).
//!
//! Shale sets Git LFS up in the vault's own repository (`git lfs install --local --skip-smudge`,
//! never the global configuration) and routes the media extensions to it with a block in
//! `.gitattributes`; every other line of that file belongs to the user. History is never rewritten.

use super::*;

mod batch;
mod config;
#[cfg(test)]
mod config_tests;
mod folder;
mod group;
#[cfg(test)]
mod group_tests;
mod login;
mod pushed;
mod server;
mod ssh;
mod transfer;
#[cfg(test)]
mod transfer_tests;

// for the tests against a real Forgejo, which run on Linux only
#[cfg(all(test, target_os = "linux"))]
pub(crate) use transfer::UPLOADS;

/// First line of Shale's block in `.gitattributes`.
pub const BEGIN: &str = "# shale-media-begin";
/// Last line of Shale's block in `.gitattributes`.
pub const END: &str = "# shale-media-end";
pub(super) const ATTRIBUTES: &str = ".gitattributes";
const POINTER_VERSION: &str = "version https://git-lfs.github.com/spec/v1";
/// Bigger local objects are left as pointer files when a conflict copy is written.
const MAX_EXPAND: u64 = 512 * 1024 * 1024;

/// What the sync settings show (SYNC-016).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// The version line of `git lfs version`; None: git-lfs is not installed.
    pub version: Option<String>,
    /// This repository sends media to LFS: Shale's block is in `.gitattributes` and the filter is set.
    pub stores_media: bool,
}

/// Where to get git-lfs (BUILD-018).
pub const INSTALL_HINT: &str = "Install it from https://git-lfs.com (or with your package manager: the package is called git-lfs).";

fn missing() -> String {
    format!("Git LFS is not installed. {INSTALL_HINT}")
}

impl Git {
    /// The installed git-lfs' version line, or None without it (SYNC-016).
    pub fn lfs_version(&self) -> Option<String> {
        let o = self.run(super::no_hooks_dir(), args!["lfs", "version"]).ok()?;
        (o.ok && !o.text().is_empty()).then(|| o.text())
    }
}

/// Whether git-lfs is installed and whether this vault stores media with it (SYNC-016).
pub fn status(git: &Git, vault: &Path) -> Status {
    Status { version: git.lfs_version(), stores_media: uses_repo(vault) && configured(git, vault) && read_attributes(vault).is_ok_and(|a| has_block(&a)) }
}

/// The Git LFS filter is set up for this repository (by `git lfs install`, in any config scope).
pub fn configured(git: &Git, vault: &Path) -> bool {
    git.run(vault, args!["config", "--get", "filter.lfs.clean"]).is_ok_and(|o| o.ok && !o.text().is_empty())
}

/// What a repository sends to LFS (ADR-0015, ADR-0059).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Routes {
    /// A vault: sounds and videos, PDFs and pictures (SYNC-017, SYNC-096).
    Vault,
    /// The repository of a published site: sounds and videos only (SITE-069). A server that builds the site from
    /// the branch has no LFS smudge, so a picture or PDF there would be a pointer file on the web page.
    Site,
}

/// The extensions of the files, besides sounds and videos, that a vault sends to LFS (SYNC-096): PDFs and the
/// pictures Shale shows (`media::IMAGE_EXTS`). SVG is text and stays plain git (VAULT-049).
pub fn document_extensions() -> impl Iterator<Item = &'static str> {
    std::iter::once("pdf").chain(crate::media::IMAGE_EXTS)
}

fn both_cases(extensions: impl Iterator<Item = &'static str>) -> Vec<String> {
    extensions.flat_map(|e| [format!("*.{e}"), format!("*.{}", e.to_ascii_uppercase())]).collect()
}

/// The patterns of the sounds and videos, one per extension of the media list (`media::media_extensions`, #206): `*.mp3`, `*.MP3`, ….
pub fn media_patterns() -> Vec<String> {
    both_cases(crate::media::media_extensions())
}

/// The patterns Shale routes to LFS in a repository of this kind: [`media_patterns`], for a vault the
/// extensions of [`document_extensions`] too.
pub fn patterns(routes: Routes) -> Vec<String> {
    match routes {
        Routes::Site => media_patterns(),
        Routes::Vault => both_cases(crate::media::media_extensions().chain(document_extensions())),
    }
}

/// Shale's block, ready to write.
fn block(routes: Routes) -> String {
    let mut b = format!("{BEGIN}\n");
    for p in patterns(routes) {
        b.push_str(&format!("{p} filter=lfs diff=lfs merge=lfs -text\n"));
    }
    b.push_str(END);
    b.push('\n');
    b
}

/// Where Shale's block starts and ends (line numbers), if it is there.
fn block_lines(lines: &[&str]) -> Result<Option<(usize, usize)>, String> {
    let Some(b) = lines.iter().position(|l| l.trim_end() == BEGIN) else { return Ok(None) };
    match lines[b..].iter().position(|l| l.trim_end() == END) {
        Some(e) => Ok(Some((b, b + e))),
        None => Err(format!("{ATTRIBUTES} has “{BEGIN}” but no “{END}”; fix or remove that line and try again")),
    }
}

pub(super) fn has_block(attributes: &str) -> bool {
    let lines: Vec<&str> = attributes.split_inclusive('\n').collect();
    matches!(block_lines(&lines), Ok(Some(_)))
}

/// The text of `.gitattributes` with Shale's block in it: replaced where it is, appended when it
/// is not there; every line outside it stays as it is.
pub(super) fn with_block(existing: &str, routes: Routes) -> Result<String, String> {
    let lines: Vec<&str> = existing.split_inclusive('\n').collect();
    let block = block(routes);
    Ok(match block_lines(&lines)? {
        Some((b, e)) => format!("{}{block}{}", lines[..b].concat(), lines[e + 1..].concat()),
        None if existing.is_empty() => block,
        None if existing.ends_with('\n') => format!("{existing}\n{block}"),
        None => format!("{existing}\n\n{block}"),
    })
}

/// A `.gitattributes` text that sends paths to LFS.
pub(super) fn uses_lfs(attributes: &str) -> bool {
    attributes.lines().any(|l| !l.trim_start().starts_with('#') && l.contains("filter=lfs"))
}

/// The text of the vault's `.gitattributes` (empty when there is none).
fn read_attributes(vault: &Path) -> Result<String, String> {
    match crate::fsutil::read_to_string(vault.join(ATTRIBUTES)) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("{ATTRIBUTES} could not be read: {e}")),
    }
}

/// `git lfs install --local --skip-smudge`: filter and hooks in this repository only. Shale runs no
/// hook (SEC-029) and pushes the files itself (SYNC-021); the hooks are for the person who uses git in
/// the vault by hand, so this one call keeps the repository's own hooks folder (`Git::command`). A hook the user wrote themselves makes git-lfs complain
/// after it set the filter; the filter is what counts here.
fn install_local(git: &Git, vault: &Path) -> Result<(), String> {
    let o = git.run(vault, args!["lfs", "install", "--local", "--skip-smudge"])?;
    if o.ok || configured(git, vault) {
        Ok(())
    } else {
        Err(format!("git lfs install: {}", o.stderr))
    }
}

/// A new repository: filter and `.gitattributes`, nothing to convert and nothing to commit (the
/// first sync commits the file). Nothing happens without git-lfs (SYNC-017).
pub(crate) fn prepare_new(tree: &TreeGuard, git: &Git, vault: &Path, routes: Routes) -> Result<(), String> {
    if git.lfs_version().is_none() {
        return Ok(());
    }
    install_local(git, vault)?;
    write_block(tree, vault, routes)
}

/// Put Shale's block of `routes` into `.gitattributes`: one read, the block derived from exactly those bytes ([`edit_attributes`]).
fn write_block(tree: &TreeGuard, vault: &Path, routes: Routes) -> Result<(), String> {
    edit_attributes(tree, vault, |current| with_block(current, routes).map(Some))
}

/// Change `.gitattributes` (#1433): it is read once, `change` makes the new text from exactly that text (`None`: nothing to change), and the file is replaced
/// only if it still holds the bytes that were read (`vault::write_file_bytes`; a file that was not there is made only if it is still not there). When another
/// program saved it meanwhile its version stays, the file is read again and `change` is applied to the **new** text (so `change` may run more than once), at most
/// `NOTE_TRIES` times in all; then the answer is an error that says nothing was written. A file that was deleted meanwhile is not made again.
fn edit_attributes(tree: &TreeGuard, vault: &Path, mut change: impl FnMut(&str) -> Result<Option<String>, String>) -> Result<(), String> {
    let words = |e: &dyn std::fmt::Display| format!("{ATTRIBUTES} could not be written: {e}");
    for _ in 0..crate::vault::NOTE_TRIES {
        // `.gitattributes` as a link would send the read, and the write, out of the vault: refused before the read (SEC-047)
        crate::vault::write_path(vault, &vault.join(ATTRIBUTES)).map_err(|e| words(&e))?;
        let read = match crate::fsutil::read(vault.join(ATTRIBUTES)) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("{ATTRIBUTES} could not be read: {e}")),
        };
        let text = match &read {
            Some(bytes) => String::from_utf8(bytes.clone()).map_err(|_| format!("{ATTRIBUTES} could not be read: it is not valid UTF-8 text"))?,
            None => String::new(),
        };
        let Some(new) = change(&text)? else { return Ok(()) };
        if new == text {
            return Ok(());
        }
        match crate::vault::write_file_bytes(tree, vault, Path::new(ATTRIBUTES), read.as_deref(), new.as_bytes()) {
            Ok(crate::vault::BytesWrite::Written) => return Ok(()),
            Ok(crate::vault::BytesWrite::Changed { copy }) => {
                if let Some(copy) = copy {
                    tracing::warn!("{ATTRIBUTES} was changed by two programs at once; a version of one is kept as {}", vault.join(copy).display());
                }
            }
            Err(e) if read.is_some() && e.kind() == std::io::ErrorKind::NotFound => return Err(format!("{ATTRIBUTES} was deleted meanwhile; nothing was written")),
            Err(e) => return Err(words(&e)),
        }
    }
    Err(format!("{ATTRIBUTES} was changed by another program again and again; nothing was written"))
}

/// Store media with Git LFS in this repository (SYNC-017, SYNC-018): filter, block, existing
/// media converted in one commit. Returns the number of files in that commit (0: nothing to do).
pub fn setup(git: &Git, vault: &Path, opts: &Options, tree: &TreeLock) -> Result<usize, String> {
    if !uses_repo(vault) {
        return Err("The vault is not a git repository".into());
    }
    let _flow = tracing::info_span!("flow.git_lfs_setup", peer = "sync").entered();
    let held = tree.hold();
    ensure_idle(git, vault)?;
    if git.lfs_version().is_none() {
        return Err(missing());
    }
    let ident = identity(git, vault)?;
    tracing::info_span!("flow.git_lfs_setup.install", peer = "git").in_scope(|| install_local(git, vault))?;
    // SYNC-153: before the attributes are written, so that what is staged is compared with the person's files
    super::staged::keep(&held, git, vault, &[])?;
    tracing::info_span!("flow.git_lfs_setup.attributes", peer = "vault").in_scope(|| write_block(&held, vault, Routes::Vault))?;
    git.ok(vault, args!["add", "--", ATTRIBUTES])?;
    // only tracked files can be converted (a pattern without a match would make `git add` fail);
    // files not tracked yet are cleaned by the next sync's `git add`. Pictures and PDFs that are
    // already in the history as plain files are left as they are (SYNC-097): only sounds and videos are converted.
    let tracked = tracked_matching(git, vault, &media_patterns())?;
    renormalize(git, vault, &tracked)?;
    let staged = staged_count(git, vault)?;
    if staged > 0 {
        let msg = opts.message("Store media files with Git LFS", super::history::Reason::Sync);
        tracing::info_span!("flow.git_lfs_setup.commit", peer = "git").in_scope(|| commit(git, vault, &ident, &["commit", "--quiet", "-m", &msg]))?;
    }
    Ok(staged)
}

/// The tracked files whose names match `patterns` (`git ls-files`).
fn tracked_matching(git: &Git, vault: &Path, patterns: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut ls: Vec<&OsStr> = vec![OsStr::new("ls-files"), OsStr::new("-z"), OsStr::new("--")];
    ls.extend(patterns.iter().map(OsStr::new));
    let listing = git.ok(vault, &ls)?;
    super::names::paths(&listing.stdout)
}

/// `git add --renormalize` of tracked files, so the clean filter turns them into pointers (staged, not committed).
/// SYNC-143: the names of a pair that the disk of the vault takes as one are left out (the one file would be converted and committed under both names), and what was staged for them is
/// taken out of the index first, because the commit that follows takes the whole index.
fn renormalize(git: &Git, vault: &Path, tracked: &[PathBuf]) -> Result<(), String> {
    if tracked.is_empty() {
        return Ok(());
    }
    let pair_names = super::same_name::head_pair_names(git, vault)?;
    super::same_name::unstage(git, vault, &pair_names)?;
    let tracked: Vec<&PathBuf> = tracked.iter().filter(|p| !pair_names.contains(p)).collect();
    for chunk in tracked.chunks(100) {
        let specs: Vec<OsString> = chunk.iter().map(|p| super::names::literal(p)).collect();
        let mut a: Vec<&OsStr> = vec![OsStr::new("add"), OsStr::new("--renormalize"), OsStr::new("--")];
        a.extend(specs.iter().map(OsString::as_os_str));
        tracing::info_span!("flow.git_lfs_setup.convert", peer = "git").in_scope(|| git.ok(vault, &a))?;
    }
    Ok(())
}

/// The files staged for the next commit, with their names.
fn staged_names(git: &Git, vault: &Path) -> Result<Vec<PathBuf>, String> {
    super::names::paths(&git.ok(vault, args!["diff", "--cached", "--name-only", "-z"])?.stdout)
}

fn staged_count(git: &Git, vault: &Path) -> Result<usize, String> {
    staged_names(git, vault).map(|n| n.len())
}

/// The pictures and PDFs that a repository holds as plain files (SYNC-100), with their size in the work tree.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plain {
    /// The names for a person to read (a name that is not UTF-8 shows U+FFFD).
    pub files: Vec<String>,
    /// The same files as paths, as git has them: what is renormalized (#1475).
    pub paths: Vec<PathBuf>,
    pub bytes: u64,
}

/// The tracked pictures and PDFs (`document_extensions`) that are not stored in LFS and are in the work tree as real files
/// (SYNC-100): what the convert button would move. Runs git, so on a worker.
pub fn plain_documents(git: &Git, vault: &Path) -> Result<Plain, String> {
    if !uses_repo(vault) {
        return Err("The vault is not a git repository".into());
    }
    if git.lfs_version().is_none() {
        return Err(missing());
    }
    plain_documents_in(git, vault)
}

fn plain_documents_in(git: &Git, vault: &Path) -> Result<Plain, String> {
    let tracked = tracked_matching(git, vault, &both_cases(document_extensions()))?;
    if tracked.is_empty() {
        return Ok(Plain::default());
    }
    // what LFS already holds (HEAD and the index) is not plain; the names are the repository's own, so they compare as the bytes they are: two names that
    // look alike when shown (U+FFFD) are two files, and a plain one is never taken for stored because of the other (#1484)
    let stored = git.ok(vault, args!["lfs", "ls-files", "--name-only"])?;
    let stored: std::collections::HashSet<Vec<u8>> = stored.stdout.split(|b| *b == b'\n').filter(|n| !n.is_empty()).map(<[u8]>::to_vec).collect();
    let mut plain = Plain::default();
    for file in tracked.into_iter().filter(|f| !stored.contains(&super::names::bytes_of(f))) {
        // gone from the work tree, or a pointer already (not downloaded): nothing to convert
        let abs = vault.join(&file);
        let Ok(meta) = std::fs::metadata(&abs) else { continue };
        if !meta.is_file() || pointer_of(&abs).is_some() {
            continue;
        }
        plain.bytes += meta.len();
        plain.files.push(super::names::show(&file));
        plain.paths.push(file);
    }
    Ok(plain)
}

/// Move the plain pictures and PDFs of the repository into LFS in one commit (SYNC-100): the filter and Shale's block are
/// made current, then `git add --renormalize` of exactly the files of [`plain_documents`] and one commit. History is
/// never rewritten (SYNC-012). Returns how many files the commit moved (0: nothing to do, nothing committed).
pub fn convert_documents(git: &Git, vault: &Path, opts: &Options, tree: &TreeLock) -> Result<usize, String> {
    if !uses_repo(vault) {
        return Err("The vault is not a git repository".into());
    }
    let held = tree.hold();
    ensure_idle(git, vault)?;
    if git.lfs_version().is_none() {
        return Err(missing());
    }
    let attributes = read_attributes(vault)?;
    if !uses_lfs(&attributes) {
        return Err("This vault does not store files with Git LFS yet: use “Store pictures, PDFs and media with Git LFS” in the settings first".into());
    }
    let ident = identity(git, vault)?;
    install_local(git, vault)?;
    super::staged::keep(&held, git, vault, &[])?;
    // an older Shale's block has no line for the pictures and PDFs: without it the filter would not turn them into pointers
    refresh_block(&held, vault)?;
    let current = read_attributes(vault)?;
    if let Some(p) = both_cases(document_extensions()).into_iter().find(|p| !current.lines().any(|l| l.split_whitespace().next() == Some(p.as_str()) && l.contains("filter=lfs"))) {
        return Err(format!("{ATTRIBUTES} does not send “{p}” to Git LFS (a line `{p} filter=lfs diff=lfs merge=lfs -text`), so the pictures and PDFs cannot be moved"));
    }
    git.ok(vault, args!["add", "--", ATTRIBUTES])?;
    let found = plain_documents_in(git, vault)?;
    renormalize(git, vault, &found.paths)?;
    let staged = staged_names(git, vault)?;
    let moved = staged.iter().filter(|n| n.as_path() != Path::new(ATTRIBUTES)).count();
    if !staged.is_empty() {
        let msg = opts.message("Move pictures and PDFs to Git LFS", super::history::Reason::Sync);
        commit(git, vault, &ident, &["commit", "--quiet", "-m", &msg])?;
    }
    Ok(moved)
}

/// The guard of every sync (SYNC-019): when `.gitattributes` sends paths to LFS, the repository
/// is set up for it, or, without git-lfs, the sync stops before it commits anything, so a media
/// file never lands in the history as a plain file.
pub(crate) fn guard(git: &Git, vault: &Path) -> Result<(), String> {
    if !uses_lfs(&read_attributes(vault)?) {
        return Ok(());
    }
    if git.lfs_version().is_none() {
        return Err(format!(
            "This vault stores files with Git LFS (see {ATTRIBUTES}), but Git LFS is not installed on this computer. Nothing was committed, so that no media file lands in the history as a plain file. {INSTALL_HINT} Then sync again."
        ));
    }
    if !configured(git, vault) {
        install_local(git, vault)?;
    }
    Ok(())
}

/// Brings Shale's block of a vault up to date before a sync commits (SYNC-098): a vault set up by an
/// older Shale has only the sounds and videos in it, so its new pictures and PDFs would go into the history
/// as plain files. Only the lines between Shale's markers change; a vault without the block, or with a
/// block that is already current, is left alone. Needs the filter (the guard sets it up first). The caller holds the lock on the vault's files (SYNC-146).
/// True when the block was out of date, so the file was written (PERF-086).
pub(crate) fn refresh_block(tree: &TreeGuard, vault: &Path) -> Result<bool, String> {
    tree.covers(vault).map_err(|e| e.to_string())?;
    let mut out_of_date = false;
    edit_attributes(tree, vault, |current| {
        if !has_block(current) {
            return Ok(None);
        }
        let new = with_block(current, Routes::Vault)?;
        out_of_date |= new != current;
        Ok((new != current).then_some(new))
    })?;
    Ok(out_of_date)
}

/// This repository sends files to LFS, so the sync uploads them before it pushes (SYNC-021).
pub fn in_use(vault: &Path) -> bool {
    read_attributes(vault).is_ok_and(|a| uses_lfs(&a))
}

/// The host of a remote address (`https://user@host:port/…`, `ssh://…`, `user@host:path`), lower
/// case; None for a folder path.
fn host_of(url: &str) -> Option<String> {
    let url = url.trim();
    let authority = match url.split_once("://") {
        Some((_, rest)) => rest.split(['/', '?', '#']).next().unwrap_or(""),
        None if is_folder_path(url) => return None,
        None => url.split_once(':')?.0,
    };
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if host_port.starts_with('[') { host_port.split_inclusive(']').next().unwrap_or("") } else { host_port.split(':').next().unwrap_or("") };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// SEC-031: a committed `.lfsconfig` is part of what a remote sends, so it may not move the
/// uploads and downloads of the media files to another server than `origin` or to a plain `http`
/// address. A file that names no server is fine.
pub(crate) fn check_config(git: &Git, vault: &Path) -> Result<(), String> {
    let text = match crate::fsutil::read_to_string(vault.join(".lfsconfig")) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!(".lfsconfig could not be read: {e}")),
    };
    let endpoints = super::scan::lfs_endpoints(&text);
    if endpoints.is_empty() {
        return Ok(());
    }
    let origin = remote_url(git, vault).and_then(|u| host_of(&u));
    for url in &endpoints {
        let lower = url.trim().to_ascii_lowercase();
        let local = matches!(host_of(&lower).as_deref(), Some("localhost" | "127.0.0.1" | "[::1]"));
        if lower.starts_with("http://") && !local {
            return Err(format!(".lfsconfig sends media files over an unencrypted address ({}); Shale did not use it", hide_passwords(url)));
        }
        if host_of(url).is_none() || host_of(url) != origin {
            return Err(format!(".lfsconfig names another server for media files ({}) than the remote of this vault; Shale did not use it. Remove it from .lfsconfig to use Git LFS.", hide_passwords(url)));
        }
    }
    Ok(())
}

/// The ref a media push goes by, there only while it runs.
pub(crate) const PUSHING: &str = "refs/shale/pushing";

/// The LFS files of the commit `tip` that the history `known` does not hold go to the server before the commit does
/// (SYNC-021, SYNC-250); any error means that the commit must not be pushed. A folder remote is git-lfs's own job
/// (`git lfs push`, with no network); every other is Shale's transfer (SEC-105). `cancel` ends a transfer that runs.
pub(crate) fn push(git: &Git, vault: &Path, tip: &str, known: Option<&str>, branch: &str, cancel: &crate::busy::Cancel) -> Result<(), String> {
    check_config(git, vault)?;
    let server = server::find(git, vault, true)?;
    let folder = matches!(server, server::Server::Folder);
    let files = pushed::pointers(git, vault, tip, known)?;
    if files.is_empty() {
        return if folder { push_to_folder(git, vault, tip, cancel) } else { Ok(()) };
    }
    let media = media_dir(git, vault)?;
    if folder {
        // git-lfs copies an object of the right size as it is, damaged or not
        transfer::check_stored(vault, &media, &files, &|p, from| folder::mend(git, vault, p, from))?;
        return push_to_folder(git, vault, tip, cancel);
    }
    crate::http_curl::stoppable(cancel.flag(), || transfer::send(git, vault, &media, server, files, branch))
}

/// `git lfs push origin <ref>`: explicit, so it works with git hooks turned off. The ref points at the very commit that was
/// checked and is pushed next (SYNC-236), so the media of a commit that came later do not go.
fn push_to_folder(git: &Git, vault: &Path, tip: &str, cancel: &crate::busy::Cancel) -> Result<(), String> {
    git.ok(vault, args!["update-ref", PUSHING, tip])?;
    let sent = git.run_until(vault, args!["lfs", "push", REMOTE, PUSHING], cancel).and_then(|out| match out {
        Some(o) if o.ok => Ok(()),
        Some(o) => Err(format!("git lfs push: {}", o.stderr)),
        None => Err("the transfer was stopped".to_string()),
    });
    if let Err(e) = git.ok(vault, args!["update-ref", "-d", PUSHING]) {
        tracing::warn!("{PUSHING} could not be removed: {e}");
    }
    sent
}

/// The objects of the pointer files at `rels` into the store `media`: Shale's transfer (SEC-105, SYNC-250), or `folder_args`,
/// a `git lfs fetch`, when the remote is a folder.
fn fetch(git: &Git, vault: &Path, media: &Path, rels: &[PathBuf], folder_args: &[&OsStr]) -> Result<(), String> {
    let server = server::find(git, vault, false)?;
    if matches!(server, server::Server::Folder) {
        rels.iter().filter_map(|rel| pointer_of(&vault.join(rel))).for_each(|p| set_damaged_aside(media, &p));
        return git.ok(vault, folder_args).map(|_| ()).map_err(|e| match rels {
            [rel] => format!("“{}” was not downloaded: {e}", super::names::show(rel)),
            _ => e,
        });
    }
    let wanted = rels.iter().filter_map(|rel| Some((pointer_of(&vault.join(rel))?, super::names::show(rel)))).collect();
    transfer::fetch(git, vault, media, server, wanted)
}

/// Read the object of `p` in the store `media` whole. An error of the kind `InvalidData` says that it is not the one the
/// pointer names.
fn read_object(media: &Path, p: &Pointer) -> std::io::Result<()> {
    crate::fsutil::open_read(object_of(media, p)).and_then(|file| copy_checked(file, &mut std::io::sink(), p))
}

/// git-lfs looks only at the size of an object it holds: a damaged one is moved to `lfs/bad`, where `git lfs fsck` puts
/// them, so that it is brought again (SYNC-250). Only one that was read whole and is wrong is moved.
fn set_damaged_aside(media: &Path, p: &Pointer) {
    if !read_object(media, p).is_err_and(|e| e.kind() == std::io::ErrorKind::InvalidData) {
        return;
    }
    let object = object_of(media, p);
    let bad = media.parent().unwrap_or(media).join("bad");
    if let Err(e) = std::fs::create_dir_all(&bad).and_then(|()| crate::fsutil::rename_replace(&object, &bad.join(&p.oid))) {
        tracing::warn!("a damaged LFS object could not be moved to {}: {e}", bad.display());
    }
}

/// What an LFS pointer file says.
#[derive(Clone, Debug, PartialEq)]
pub struct Pointer {
    pub oid: String,
    pub size: u64,
}

/// The pointer a file holds, if it is one.
pub fn parse_pointer(bytes: &[u8]) -> Option<Pointer> {
    if bytes.len() > 1024 {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.lines();
    if lines.next()? != POINTER_VERSION {
        return None;
    }
    let (mut oid, mut size) = (None, None);
    for l in lines {
        if let Some(h) = l.strip_prefix("oid sha256:") {
            oid = Some(h.to_ascii_lowercase()).filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()));
        } else if let Some(s) = l.strip_prefix("size ") {
            size = s.parse().ok();
        }
    }
    Some(Pointer { oid: oid?, size: size? })
}

/// The pointer a file at `path` holds, if it is one (SYNC-099). The one check of every reader of media files: the reading
/// view's look-up (`media::look::Facts::of`), the exports, a mail attachment and the import all ask it. A file over 1 kB is
/// never read. Blocking: for workers and jobs, not for a frame.
pub fn pointer_of(path: &Path) -> Option<Pointer> {
    std::fs::metadata(path).ok().filter(|m| m.is_file() && m.len() <= 1024)?;
    parse_pointer(&crate::fsutil::read(path).ok()?)
}

/// The text of the pointer file of a real file of `size` bytes, as a clone without the download holds it (tests).
#[cfg(test)]
pub fn test_pointer(size: u64) -> String {
    format!("{POINTER_VERSION}\noid sha256:{}\nsize {size}\n", "c".repeat(64))
}

/// What a job says of a file at `path` that is still a pointer, `None` for a real file (SYNC-099): "“x.png” is not
/// downloaded (4 MB): download it in Shale first". Never the pointer's own text.
pub fn not_downloaded_words(path: &Path) -> Option<String> {
    let p = pointer_of(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Some(format!("“{name}” is not downloaded ({}): download it in Shale first", crate::media::download::size_text(p.size)))
}

/// The glob that `git lfs fetch --include=` takes for one file of the vault (SYNC-020): the path is checked to stay in
/// the vault (VAULT-018); the characters that make a pattern a glob become `?`, which matches themselves, so the pattern meets this file (and
/// at most files named alike). It is made of the bytes of the name: a byte that is not UTF-8 stays what it is (git-lfs takes it as it is), and is
/// never the text U+FFFD, which would meet a file that is really called so, and not this one (#1484, SYNC-144).
pub(super) fn include_pattern(rel: &Path) -> Result<OsString, String> {
    let checked = crate::vault_path::VaultPath::new(rel).map_err(|e| format!("“{}” is not a file in the vault: {e}", rel.display()))?;
    let path = checked.as_path();
    if path.as_os_str().is_empty() {
        return Err("The vault itself is no file to download".into());
    }
    // the characters that are replaced are ASCII: no byte of another character is touched
    let bytes = super::names::bytes_of(path).into_iter().map(|b| if matches!(b, b'*' | b'?' | b'[' | b']' | b'\\' | b'!' | b'{' | b'}') { b'?' } else { b }).collect();
    Ok(super::names::os_string(bytes))
}

/// A download in two steps (#1374, DATA-019): `transfer` brings the objects into the repository's LFS store, which writes nothing in the
/// vault's work tree, so it runs **without** the tree lock (it may take minutes, and while the lock is held nothing the person types
/// is saved: a crash then loses it); `replace` puts the real files in the place of the pointers and runs **holding** the lock, as
/// every write of files in the vault does (SYNC-013). It first waits for a sync that is changing files, so that the transfer asks
/// for what the sync leaves.
pub(super) fn transfer_then_replace<T>(tree: &TreeLock, transfer: impl FnOnce() -> Result<T, String>, replace: impl FnOnce(&TreeGuard, T) -> Result<(), String>) -> Result<(), String> {
    drop(tree.hold());
    let got = transfer()?;
    let held = tree.hold();
    replace(&held, got)
}

/// The folder of the repository's LFS store, as git-lfs names it (`git lfs env`).
fn media_dir(git: &Git, vault: &Path) -> Result<PathBuf, String> {
    let env = git.ok(vault, args!["lfs", "env"])?.text();
    env.lines().find_map(|l| l.strip_prefix("LocalMediaDir=")).map(|d| vault.join(d.trim())).ok_or_else(|| "git-lfs does not say where its store is (`git lfs env`)".to_string())
}

/// Where the store `media` holds the object of the pointer `p`.
fn object_of(media: &Path, p: &Pointer) -> PathBuf {
    media.join(&p.oid[..2]).join(&p.oid[2..4]).join(&p.oid)
}

/// Stream the object `from` into `to`, and fail when its size or SHA-256 is not the one of the pointer `p`.
fn copy_checked(mut from: std::fs::File, to: &mut impl std::io::Write, p: &Pointer) -> std::io::Result<()> {
    use std::io::Read;
    let mut hash = aws_lc_rs::digest::Context::new(&aws_lc_rs::digest::SHA256);
    let (mut block, mut size) = (vec![0u8; 64 * 1024], 0u64);
    loop {
        let n = from.read(&mut block)?;
        if n == 0 {
            break;
        }
        hash.update(&block[..n]);
        size += n as u64;
        to.write_all(&block[..n])?;
    }
    let oid: String = hash.finish().as_ref().iter().map(|b| format!("{b:02x}")).collect();
    if size != p.size || !oid.eq_ignore_ascii_case(&p.oid) {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "the file in the LFS store is not the one the pointer names (damaged or cut off)"));
    }
    Ok(())
}

/// Put the real file in the place of the pointer at `rel` (SYNC-201), **only while it is still that pointer**: a file that the
/// person changed during the download, that is gone or that is real already, is left alone (#1374). Shale writes it itself, from
/// the object in the store `media`, so that the file is either the pointer or the whole object. Whether it was replaced is `Ok(true)`.
pub(super) fn place(tree: &TreeGuard, vault: &Path, media: &Path, rel: &Path) -> Result<bool, String> {
    tree.covers(vault).map_err(|e| e.to_string())?;
    let abs = vault.join(rel);
    let Some(p) = pointer_of(&abs) else { return Ok(false) };
    let shown = super::names::show(rel);
    let pointer = crate::fsutil::read(&abs).map_err(|e| format!("could not read “{shown}”: {e}"))?;
    let object = match crate::fsutil::open_read(object_of(media, &p)) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(format!("Git LFS did not bring the file “{shown}”: it is still a pointer. Has the other computer synced it, so it is uploaded to the remote?")),
        Err(e) => return Err(format!("could not read the download of “{shown}”: {e}")),
    };
    crate::vault::write_path(vault, &abs).map_err(|e| format!("“{shown}” was not written: {e}"))?;
    crate::fsutil::replace_unchanged_with(vault, &abs, &pointer, |to| copy_checked(object, to, &p)).map_err(|e| format!("“{shown}” was not written: {e}"))
}

/// Without its filters in the repository a downloaded file would go into the next commit as it is, not as a pointer.
fn need_filters(git: &Git, vault: &Path) -> Result<(), String> {
    if configured(git, vault) {
        return Ok(());
    }
    Err("git-lfs is installed, but its filters are not set up for this vault (git lfs install --local), so no file was put in place".to_string())
}

/// Download the real file of the LFS pointer at `rel` (SYNC-020): into the store without the sync's tree lock (`git lfs fetch
/// --include=<rel> --exclude=""` for a folder remote, else Shale's transfer), then Shale puts it in place holding the lock,
/// because that rewrites the file in the vault (DATA-019, SYNC-201).
pub fn download(git: &Git, vault: &Path, rel: &Path, tree: &TreeLock) -> Result<(), String> {
    let pattern = include_pattern(rel)?;
    let _flow = tracing::info_span!("flow.git_lfs_download", peer = "sync").entered();
    if !uses_repo(vault) {
        return Err("The vault is not a git repository, so there is nothing to download from".into());
    }
    if git.lfs_version().is_none() {
        return Err(missing());
    }
    need_filters(git, vault)?;
    check_config(git, vault)?;
    transfer_then_replace(
        tree,
        || {
            let mut include = OsString::from("--include=");
            include.push(&pattern);
            let args = [OsString::from("lfs"), OsString::from("fetch"), include, OsString::from("--exclude=")];
            let list: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
            let media = media_dir(git, vault)?;
            tracing::info_span!("flow.git_lfs_download.pull", peer = "remote")
                .in_scope(|| fetch(git, vault, &media, &[rel.to_path_buf()], &list))
                .map_err(|e| format!("{e} (is the computer online, and does the remote's LFS store hold this file?)"))?;
            Ok(media)
        },
        |held, media| place(held, vault, &media, rel).map(|_| ()),
    )
}

/// The files among `listed` (the output of `git lfs ls-files --name-only`: the names of the LFS files of the repository as bytes,
/// one per line) that are still pointers on disk: a file that the person deleted or changed meanwhile is not among them, so it is
/// never brought back or replaced (#1374). A name that is not UTF-8 is its own bytes (#1484).
pub(super) fn pointers_among(vault: &Path, listed: &[u8]) -> Vec<PathBuf> {
    let names = listed.split(|b| *b == b'\n').filter(|n| !n.is_empty());
    names.filter_map(|n| super::names::path_of(n).ok()).filter(|rel| pointer_of(&vault.join(rel)).is_some()).collect()
}

/// Every LFS file of the repository that is still a pointer, fetched and put in place, the setting `always` after a sync (SYNC-020): the fetch
/// without the tree lock, the writing holding it (DATA-019). One file that cannot be written does not keep the others back.
pub fn pull_all(git: &Git, vault: &Path, tree: &TreeLock) -> Result<(), String> {
    let _flow = tracing::info_span!("flow.git_lfs_pull_all", peer = "sync").entered();
    if git.lfs_version().is_none() {
        return Err(missing());
    }
    need_filters(git, vault)?;
    check_config(git, vault)?;
    transfer_then_replace(
        tree,
        || {
            let media = media_dir(git, vault)?;
            let listed = git.ok(vault, args!["lfs", "ls-files", "--name-only"])?.stdout;
            let rels = pointers_among(vault, &listed);
            // a file that fails does not keep the others back: what came is put in place, and the failure is told after
            let fetched = tracing::info_span!("flow.git_lfs_pull_all.pull", peer = "remote").in_scope(|| fetch(git, vault, &media, &rels, args!["lfs", "fetch"]));
            Ok((media, fetched))
        },
        |held, (media, fetched)| {
            let listed = git.ok(vault, args!["lfs", "ls-files", "--name-only"])?.stdout;
            let mut failed = fetched.err();
            for rel in pointers_among(vault, &listed) {
                if let Err(e) = place(held, vault, &media, &rel) {
                    failed.get_or_insert(e);
                }
            }
            failed.map_or(Ok(()), Err)
        },
    )
}

/// Whether a finished sync is followed by [`pull_all`]: the vault's setting says `always` and
/// the repository sends files to LFS (SYNC-020).
pub fn pull_after_sync(setting: &crate::vault_state::LfsDownload, vault: &Path) -> bool {
    *setting == crate::vault_state::LfsDownload::Always && in_use(vault)
}

/// For a conflict copy (SYNC-022): the real file when `blob` is a pointer whose object this
/// repository holds, so the copy is playable at once; `git add` turns it back into the same
/// pointer. Anything else (not a pointer, object not here or damaged, too big) stays as it is, so
/// a pointer never becomes a broken file and raw media never bypasses LFS.
pub(crate) fn expand(git: &Git, vault: &Path, blob: Vec<u8>) -> Vec<u8> {
    let Some(p) = parse_pointer(&blob).filter(|p| p.size <= MAX_EXPAND) else { return blob };
    let Ok(common) = git.run(vault, args!["rev-parse", "--git-common-dir"]) else { return blob };
    let object = object_of(&vault.join(common.text()).join("lfs").join("objects"), &p);
    if !std::fs::metadata(&object).is_ok_and(|m| m.is_file() && m.len() == p.size) {
        return blob;
    }
    let mut real = Vec::new();
    match crate::fsutil::open_read(&object).and_then(|file| copy_checked(file, &mut real, &p)) {
        Ok(()) => real,
        Err(_) => blob,
    }
}

#[cfg(test)]
#[path = "lfs_write_tests.rs"]
mod write_tests;

#[cfg(test)]
mod link_tests {
    // spec: SEC-047
    #[cfg(unix)]
    #[test]
    fn sec_047_the_attributes_file_is_not_written_through_a_link() {
        let vault = test_dir::TestDir::new("lfs-attributes-link");
        let outside = test_dir::TestDir::new("lfs-attributes-link-outside");
        std::fs::write(outside.join("target"), "keep\n").unwrap();
        std::os::unix::fs::symlink(outside.join("target"), vault.join(super::ATTRIBUTES)).unwrap();
        assert!(super::write_block(crate::git::TreeGuard::shared_test(), &vault, super::Routes::Vault).is_err());
        assert_eq!(std::fs::read_to_string(outside.join("target")).unwrap(), "keep\n", "the file behind the link is as it was");
    }

    // spec: SEC-047
    #[cfg(unix)]
    #[test]
    fn sec_047_the_attributes_file_that_is_a_link_is_refused_also_when_nothing_is_to_change() {
        let vault = test_dir::TestDir::new("lfs-attributes-link-idle");
        let outside = test_dir::TestDir::new("lfs-attributes-link-idle-outside");
        // a file behind the link with no block of Shale: `refresh_block` has nothing to change there
        std::fs::write(outside.join("target"), "keep\n").unwrap();
        std::os::unix::fs::symlink(outside.join("target"), vault.join(super::ATTRIBUTES)).unwrap();
        // the break: in `edit_attributes` delete the `write_path(...)` line before the read: the file is read through the link and the answer is `Ok(())`
        assert!(super::refresh_block(&crate::git::TreeLock::default().hold(), &vault).is_err(), "a link is refused before the read");
        assert_eq!(std::fs::read_to_string(outside.join("target")).unwrap(), "keep\n");
    }
}
