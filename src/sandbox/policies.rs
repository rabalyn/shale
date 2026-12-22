//! The policies of the programs that work on outside files (SEC-060, SEC-B13): pandoc (the Word import and export),
//! ffmpeg and ffprobe (the player), the screen recorder's ffmpeg. Each is a pure function from what the caller knows
//! (the program, the files it is given, the folder it writes in) to a [`Policy`], so it is tested on every system;
//! how a policy is kept is [`crate::sandbox`]'s business. The rule of them all: the program reads the folders of the
//! system, its own install folder and the files it is named, writes only where it is told to, and has no network.

pub mod broker;
pub mod etc;
pub mod git;

use super::{Budget, Env, Policy};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The folders of the system that programs and their libraries live in, and that hold nothing of the user's.
const SYSTEM_READ: [&str; 14] = ["/usr", "/lib", "/lib32", "/lib64", "/libx32", "/bin", "/sbin", "/etc", "/opt", "/nix", "/gnu", "/var/lib", "/var/cache/fontconfig", "/dev"];

/// The folders of macOS (and of Homebrew and MacPorts) that programs and their libraries live in; only read on macOS.
const MACOS_READ: [&str; 8] = ["/System", "/Library", "/private/etc", "/private/var/db", "/opt/homebrew", "/opt/local", "/Applications", "/Volumes"];

/// The variables of Shale's environment that these programs get: where programs are, the language and the clock, the
/// runtime options of pandoc's heap limit (`GHCRTS`), and what Windows needs to start any program. Nothing else, so
/// no token or key of Shale's environment reaches them.
const KEEP_ENV: [&str; 11] = ["PATH", "LANG", "LANGUAGE", "LC_ALL", "LC_CTYPE", "TZ", "GHCRTS", "SOURCE_DATE_EPOCH", "SystemRoot", "TEMP", "TMP"];

/// What a pandoc run that reads and writes no file of its own may use up while it asks (`--version`, the default
/// reference document), in CPU seconds.
const QUERY_SECS: u64 = 20;

/// The folders of the system that a confined program reads (the TeX compile uses the same).
pub fn system_read() -> Vec<PathBuf> {
    let mut read: Vec<PathBuf> = SYSTEM_READ.iter().map(PathBuf::from).collect();
    if cfg!(target_os = "macos") {
        read.extend(MACOS_READ.iter().map(PathBuf::from));
    }
    read
}

/// [`system_read`] without `/etc` (and without `/private/etc` on macOS): the base of the programs that read only the entries of
/// `/etc` they use (`curl` and `git`, SEC-101). Made from [`system_read`] by filtering, so a folder added there reaches them too.
pub fn system_read_without_etc() -> Vec<PathBuf> {
    system_read().into_iter().filter(|p| !etc::is_etc(p)).collect()
}

fn clean_env() -> Env {
    Env::Clean(KEEP_ENV.iter().map(std::ffi::OsString::from).collect())
}

/// The folder the program `program` is installed in, the folder of its real file when `program` is a link, and its
/// `share/pandoc` data (a program that is not in a system folder reads its libraries and data from there). A bare
/// name (`ffmpeg`) is looked up where Shale looks for programs.
pub fn install_dirs(program: &Path) -> Vec<PathBuf> {
    let found;
    let program = if program.is_absolute() {
        program
    } else {
        let Some(name) = program.to_str() else { return vec![] };
        let Some(p) = crate::program::find_in(name, &crate::program::search_dirs(&[])) else { return vec![] };
        found = p;
        &found
    };
    let real = program.canonicalize().ok();
    let mut dirs: Vec<PathBuf> = [Some(program), real.as_deref()].into_iter().flatten().filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
    // `<root>/bin/pandoc` with `<root>/share/pandoc` (a relocatable install)
    for root in dirs.clone().iter().filter_map(|d| d.parent()) {
        dirs.extend(pandoc_data_under(root));
    }
    dirs.dedup();
    dirs
}

/// The data folders of a pandoc installed below `root` (the folder with `bin` in it), SEC-060: `<root>/share/pandoc`
/// (a relocatable install, a distro's `/usr`, Homebrew, Nix) and the folder that cabal and stack make,
/// `<root>/share/<arch>-<os>-ghc-<version>/pandoc-<version>`. Only folders that are there, and never the person's own
/// pandoc user data folder ([`pandoc_data_under_with`]).
pub fn pandoc_data_under(root: &Path) -> Vec<PathBuf> {
    let home = crate::userdirs::home_dir();
    let xdg = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let mut user = user_data_dirs(home.as_deref(), xdg.as_deref());
    user.extend(crate::userdirs::data_dir().map(|d| d.join("pandoc")));
    pandoc_data_under_with(root, home.as_deref(), &user)
}

/// The folders where pandoc looks for the person's own templates, filters and reference documents: `$XDG_DATA_HOME/pandoc`
/// (else `<home>/.local/share/pandoc`) and the old `<home>/.pandoc`.
pub fn user_data_dirs(home: Option<&Path>, xdg_data_home: Option<&Path>) -> Vec<PathBuf> {
    let data = match xdg_data_home.filter(|d| d.is_absolute()) {
        Some(x) => Some(x.to_path_buf()),
        None => home.map(|h| h.join(".local").join("share")),
    };
    data.map(|d| d.join("pandoc")).into_iter().chain(home.map(|h| h.join(".pandoc"))).collect()
}

/// [`pandoc_data_under`] with the person's `home` and their pandoc user data folders `user` given. A pandoc in
/// `~/.local/bin` has the root `~/.local`, whose `share/pandoc` is the person's own folder (their Lua filters and
/// templates, which pandoc runs): it is not install data and is dropped, with anything below a user data folder
/// (canonical paths compared), and a root that is the home itself (`~/bin/pandoc`) gets nothing. The cabal folder
/// `share/<arch>-<os>-ghc-<version>/pandoc-<version>` may be below `~/.local`: it is data that cabal installed, not the person's.
pub fn pandoc_data_under_with(root: &Path, home: Option<&Path>, user: &[PathBuf]) -> Vec<PathBuf> {
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    if home.is_some_and(|h| canon(h) == canon(root)) {
        return Vec::new();
    }
    let user: Vec<PathBuf> = user.iter().map(|u| canon(u)).collect();
    let share = root.join("share");
    let mut found = Vec::new();
    let plain = share.join("pandoc");
    if plain.is_dir() {
        found.push(plain);
    }
    if let Ok(entries) = std::fs::read_dir(&share) {
        let mut tuples: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        tuples.sort();
        for tuple in tuples {
            if !tuple.file_name().is_some_and(|n| n.to_string_lossy().contains("-ghc-")) {
                continue;
            }
            let Ok(inner) = std::fs::read_dir(&tuple) else { continue };
            let mut versions: Vec<PathBuf> = inner.flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("pandoc-"))).collect();
            versions.sort();
            found.extend(versions);
        }
    }
    found.retain(|d| {
        let c = canon(d);
        !user.iter().any(|u| c.starts_with(u))
    });
    found
}

/// Folders that the stand-in programs of tests write their records in (a test's stand-in for pandoc notes its
/// arguments in a file of the test's folder, which no real program is allowed to write); every policy built while
/// the entry is there gets them. An entry is removed when its [`TestWrite`] guard is dropped.
#[cfg(all(test, unix))]
static TEST_WRITE: std::sync::Mutex<Vec<(u64, PathBuf)>> = std::sync::Mutex::new(Vec::new());

#[cfg(all(test, unix))]
static TEST_WRITE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The permission of [`allow_writes_in_tests`]; dropping it takes back exactly that folder.
#[cfg(all(test, unix))]
#[must_use = "the folder is allowed only while the guard lives"]
pub struct TestWrite(u64);

#[cfg(all(test, unix))]
impl Drop for TestWrite {
    fn drop(&mut self) {
        TEST_WRITE.lock().unwrap_or_else(|e| e.into_inner()).retain(|(id, _)| *id != self.0);
    }
}

#[cfg(all(test, unix))]
std::thread_local! {
    static HELD: std::cell::RefCell<Vec<TestWrite>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Let the programs of the policies built from now on write in `dir` too (for the records of a stand-in program),
/// until the guard is dropped.
#[cfg(all(test, unix))]
pub fn allow_writes_in_tests(dir: &Path) -> TestWrite {
    let id = TEST_WRITE_ID.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    TEST_WRITE.lock().unwrap_or_else(|e| e.into_inner()).push((id, dir.to_path_buf()));
    TestWrite(id)
}

/// [`allow_writes_in_tests`] for as long as the calling thread lives, which is one test: the helper that makes a
/// stand-in program cannot hand the guard to the test, and the permission ends with the test's thread.
#[cfg(all(test, unix))]
pub fn allow_writes_for_this_test(dir: &Path) {
    let guard = allow_writes_in_tests(dir);
    HELD.with(|h| h.borrow_mut().push(guard));
}

#[cfg(all(test, unix))]
fn test_writes() -> Vec<PathBuf> {
    TEST_WRITE.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, d)| d.clone()).collect()
}

#[cfg(not(all(test, unix)))]
fn test_writes() -> Vec<PathBuf> {
    Vec::new()
}

/// The base of every policy: the system folders and the install folders of `program`; `/dev/null` is writable.
fn base(program: &Path) -> Policy {
    base_from(program, system_read())
}

/// [`base`] with the system folders `system` given.
fn base_from(program: &Path, system: Vec<PathBuf>) -> Policy {
    let mut read = system;
    read.extend(install_dirs(program));
    let write = std::iter::once(PathBuf::from("/dev/null")).chain(test_writes()).collect();
    Policy { read, write, env: clean_env(), ..Policy::default() }
}

/// The base of the policies of `curl` and `git` (SEC-101): the system folders without `/etc`, the install folders of `program`,
/// and the entries of `/etc` that a run with `need` uses (never the folder itself); `/dev/null` is writable.
pub fn narrow_base(program: &Path, need: etc::Need) -> Policy {
    let mut p = base_from(program, system_read_without_etc());
    add_etc(&mut p.read, need);
    p
}

/// Add to `read` the entries of `/etc` that a run with `need` uses and `read` does not hold yet (SEC-101): the listed entries and
/// the files that links of the certificate folders and the `Include` chain of `ssh_config` lead to outside of what `read` covers.
pub fn add_etc(read: &mut Vec<PathBuf>, need: etc::Need) {
    for entry in etc::Etc::system().read(need, read) {
        if !read.contains(&entry) {
            read.push(entry);
        }
    }
}

/// Put the private folder `home` in the environment of `cmd` as the home and the temporary folder, so a program
/// that wants a cache or a configuration finds an empty one that is its own (it must be in the policy's `write`).
pub fn private_home(cmd: &mut Command, home: &Path) {
    for name in ["HOME", "USERPROFILE", "TMPDIR", "TEMP", "TMP", "XDG_DATA_HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME"] {
        cmd.env(name, home);
    }
}

/// pandoc asked something that needs no file (`--version`, `--print-default-data-file`): it writes nothing.
/// It gets no user data folder: `--print-default-data-file` prints pandoc's own file, never one from there (SEC-060, tested).
pub fn pandoc_query(pandoc: &Path) -> Policy {
    version_query(pandoc)
}

/// A program asked only for its version (`curl --version`, `pandoc --version`): the system and its own folders, nothing written,
/// no network, a short CPU budget.
pub fn version_query(program: &Path) -> Policy {
    Policy { budget: Budget { cpu_secs: Some(QUERY_SECS), ..Budget::default() }, ..base(program) }
}

/// `curl --version` or the probe of a git (SEC-101): the program's own folders and the entries of `/etc` that every run reads, nothing
/// written, no network, a short CPU budget. [`version_query`] is the same for the programs that read `/etc`.
pub fn narrow_version_query(program: &Path) -> Policy {
    Policy { budget: Budget { cpu_secs: Some(QUERY_SECS), ..Budget::default() }, ..narrow_base(program, etc::Need::BASE) }
}

/// The Word import (IMP-035): pandoc reads the Word file `input` (the tagged copy is in `work`), the Lua filter and
/// the system, and writes in `work`, the import's temporary folder (the pictures, the note, its own home). `limit`
/// is the time the import allows; the CPU budget is the same.
pub fn pandoc_import(pandoc: &Path, input: &Path, filter: &Path, work: &Path, limit: Duration) -> Policy {
    let mut p = base(pandoc);
    p.read.extend([input.to_path_buf(), filter.to_path_buf()]);
    p.write.push(work.to_path_buf());
    p.budget = Budget { cpu_secs: Some(limit.as_secs().max(1)), ..Budget::default() };
    p
}

/// The Word export (DOCX-002): pandoc reads the system, the vault (the pictures of the note, which the filter vets,
/// SEC-038), the folders `pictures` of the web pictures that Shale wrote, and its work folder `work` (the note, the
/// filter, the reference document, the bibliography), and writes only in `work`.
pub fn pandoc_export(pandoc: &Path, vault: &Path, pictures: &[PathBuf], work: &Path, limit: Duration) -> Policy {
    let mut p = base(pandoc);
    p.read.push(vault.to_path_buf());
    p.read.extend(pictures.iter().cloned());
    p.write.push(work.to_path_buf());
    p.budget = Budget { cpu_secs: Some(limit.as_secs().max(1)), ..Budget::default() };
    p
}

/// What a run of ffmpeg or ffprobe is for, which decides its budget (MEDIA-032).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaRun {
    /// ffprobe for the length and size, or for the sound of a file (MEDIA-026): ends by itself within seconds
    Probe,
    /// the first frame of a video (MEDIA-009): one picture, ends by itself within seconds
    Thumbnail,
    /// the frames or the sound of a player (MEDIA-009, MEDIA-026): runs as long as the file plays, so no CPU limit
    Playback,
}

/// The CPU seconds of a probe or a thumbnail (MEDIA-032): they take a fraction of a second, even a 4K first frame with threads.
const MEDIA_ONE_SHOT_CPU_SECS: u64 = 10;
/// The address space of a probe or a thumbnail: glibc reserves 64 MiB of address space per thread for its heap, and a
/// decoder runs a thread for each core, so a limit must leave room for a machine of many cores (MEDIA-032).
const MEDIA_ONE_SHOT_ADDRESS_SPACE: u64 = 4 << 30;
/// The address space of a playback: the same, and the frames of an 8K video in flight (MEDIA-032).
const MEDIA_PLAYBACK_ADDRESS_SPACE: u64 = 8 << 30;

/// The budget of a run of ffmpeg or ffprobe (MEDIA-032): CPU seconds for a run that must end by itself, address space for
/// every run, no file that may be written (ffmpeg writes to pipes only).
pub fn media_budget(run: MediaRun) -> Budget {
    match run {
        MediaRun::Probe | MediaRun::Thumbnail => Budget { cpu_secs: Some(MEDIA_ONE_SHOT_CPU_SECS), file_size: Some(0), address_space: Some(MEDIA_ONE_SHOT_ADDRESS_SPACE) },
        MediaRun::Playback => Budget { cpu_secs: None, file_size: Some(0), address_space: Some(MEDIA_PLAYBACK_ADDRESS_SPACE) },
    }
}

/// ffmpeg or ffprobe (MEDIA-009): reads the one file `input` and the system, writes nothing (its output is a pipe), within
/// the budget of what `run` is for (MEDIA-032).
pub fn media(program: &Path, input: &Path, run: MediaRun) -> Policy {
    let mut p = base(program);
    p.read.push(std::path::absolute(input).unwrap_or_else(|_| input.to_path_buf()));
    p.budget = media_budget(run);
    p
}

/// The recorder's ffmpeg (DEV-019): reads the system, writes in the folder `out` of the clip, takes frames on a pipe.
pub fn recorder(program: &Path, out: &Path) -> Policy {
    let mut p = base(program);
    p.write.push(std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf()));
    // the frames come from the screen (gdigrab on Windows), which an AppContainer cannot see
    p.desktop = true;
    p
}

// ---------------------------------------------------------------- the Mermaid layout helper (SEC-064)

/// The folders of the system that hold the fonts the layout helper measures text with (MERM-021), read-only. Most are
/// below the system folders of [`system_read`] already; they are named here so the policy says what it is for.
pub fn font_folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = ["/usr/share/fonts", "/usr/local/share/fonts", "/var/cache/fontconfig"].map(PathBuf::from).to_vec();
    if cfg!(target_os = "macos") {
        folders.extend(["/System/Library/Fonts", "/Library/Fonts"].map(PathBuf::from));
    }
    if cfg!(windows) {
        folders.extend(std::env::var_os("SystemRoot").map(|root| PathBuf::from(root).join("Fonts")));
    }
    folders
}

/// The environment of the layout helper (the crate's font cache home is set by the caller, MERM-021).
const MERMAID_ENV: [&str; 10] = ["PATH", "LANG", "LANGUAGE", "LC_ALL", "LC_CTYPE", "TZ", "SystemRoot", "TEMP", "TMP", "XDG_CACHE_HOME"];

/// What the helper may use up: 4 CPU seconds (the parent kills it at 2 s of wall time, MERM-019), 4 GiB of address
/// space (the fonts are mapped) and files of 16 MiB (its font cache).
const MERMAID_CPU_SECS: u64 = 4;
const MERMAID_ADDRESS_SPACE: u64 = 4 << 30;
const MERMAID_FILE_SIZE: u64 = 16 << 20;

/// `shale --mermaid-layout` (SEC-064, MERM-019): reads the system, the system fonts and its own install folder, writes
/// only `cache_home`, the folder the crate keeps the copies of the fonts it measured in (MERM-021); no network, no
/// unix sockets, a clean environment, no vault, no note and no key. `exe` is Shale's own executable.
pub fn mermaid_layout(exe: &Path, cache_home: &Path) -> Policy {
    let mut p = base(exe);
    p.read.extend(font_folders());
    p.read.push(cache_home.to_path_buf());
    p.write.push(cache_home.to_path_buf());
    p.env = Env::Clean(MERMAID_ENV.iter().map(std::ffi::OsString::from).collect());
    p.budget = Budget { cpu_secs: Some(MERMAID_CPU_SECS), file_size: Some(MERMAID_FILE_SIZE), address_space: Some(MERMAID_ADDRESS_SPACE) };
    p
}

// ---------------------------------------------------------------- extension helpers (EXT-031)

/// `read` without `/Volumes`, which macOS lists among the system folders: it holds the person's other drives and disk images,
/// so only a program of theirs that sits there (its install folder, kept separately) may read it (EXT-069).
fn without_volumes(read: Vec<PathBuf>) -> Vec<PathBuf> {
    read.into_iter().filter(|r| r != Path::new("/Volumes")).collect()
}

/// An extension's helper process `shale-source-<id>` (EXT-001, EXT-031): reads the system (not `/Volumes`) and its own install folder
/// (`exe`'s), reads and writes only its data folder `data` (`<data>/shale/addons/<id>/`, EXT-022); no vault, no note,
/// no configuration or key of Shale, no unix socket, no other process (the seccomp filter), an empty environment (the
/// caller adds the few variables a helper gets). The network is the manifest's `capabilities.network` (EXT-009):
/// `network` allows it, `ports` narrows it to those TCP ports where the system can name ports (none: any port).
pub fn extension_helper(exe: &Path, data: &Path, network: bool, ports: &[u16]) -> Policy {
    let mut p = base(exe);
    // a helper writes its own folder and `/dev/null` only: not a folder that a test's stand-in program is allowed (EXT-031)
    p.write.retain(|w| w == Path::new("/dev/null"));
    p.read = without_volumes(p.read);
    let data = std::path::absolute(data).unwrap_or_else(|_| data.to_path_buf());
    p.read.push(data.clone());
    p.write.push(data.clone());
    // on Windows the container's permission on this folder is kept for good, not given and taken off per run (EXT-068)
    p.kept.push(data);
    // on macOS the narrow profile: a list of Mach services and the network outbound only (EXT-079)
    #[cfg(any(target_os = "macos", test))]
    {
        p.macos_helper = true;
    }
    p.network = network;
    p.ports = if network { ports.to_vec() } else { Vec::new() };
    p.env = Env::Clean(Vec::new());
    p
}

// ---------------------------------------------------------------- GnuPG (SEC-060, SEC-043, SEC-053)

/// What `gpgconf --list-dirs` says about the GnuPG of a home: the folders that a confined `gpg` or `gpgsm` needs
/// besides the system's. A folder that is not there is left out when the program starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GnupgDirs {
    /// `GNUPGHOME`
    pub home: PathBuf,
    /// where the agent, `dirmngr` and `keyboxd` of that home keep their sockets (`/run/user/<uid>/gnupg`, or
    /// `/run/user/<uid>/gnupg/d.<hash>` for a home that is not the default one; the home itself where there is none)
    pub socket: PathBuf,
    /// where the GnuPG programs live (`bindir`, `libexecdir`, `libdir`) and its data (`datadir`)
    pub install: Vec<PathBuf>,
}

/// The variables of Shale's environment that a GnuPG run gets: where programs are, the language and the clock, and what
/// Windows needs to start any program. `GNUPGHOME` and `TMPDIR` are set by the caller.
const GNUPG_ENV: [&str; 9] = ["PATH", "LANG", "LANGUAGE", "LC_ALL", "LC_CTYPE", "LC_MESSAGES", "TZ", "SystemRoot", "TEMP"];

/// What a run on the person's own keys also gets: the session that the agent tells its pinentry about (`gpg` sends the
/// display, the terminal and the session type along with a request; reading a mail in a throw-away home asks nothing,
/// so it gets none of them), and the place Windows keeps GnuPG's home.
const GNUPG_OWN_ENV: [&str; 6] = ["DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "GPG_TTY", "XDG_SESSION_TYPE", "APPDATA"];

/// What a GnuPG run of either kind may touch: the system, GnuPG's install folders, the files it is named (`inputs`, a
/// signature that Shale wrote in a private folder) and writes in `temp` (its status file, its `TMPDIR`), the home
/// `dirs.home` and the socket folder of that home; `/dev/null` is writable; no network.
fn gnupg_base(program: &Path, dirs: &GnupgDirs, inputs: &[PathBuf], temp: &Path, env: &[&[&str]]) -> Policy {
    let mut p = base(program);
    p.read.extend(dirs.install.iter().cloned());
    p.read.extend(inputs.iter().cloned());
    p.write.extend([temp.to_path_buf(), dirs.home.clone(), dirs.socket.clone()]);
    p.read.extend([dirs.home.clone(), dirs.socket.clone()]);
    // opt in to unix sockets (SEC-060): gpg talks to its gpg-agent (and the agent to dirmngr and keyboxd) over sockets, in a throw-away home as well;
    // only those of its socket folder (SEC-B13 I-14), everything else of the desktop is hidden from it
    p.unix_sockets = vec![dirs.socket.clone()];
    // and, on macOS, to make them: a run that finds no agent starts one in this sandbox (a throw-away home always does), which binds its
    // sockets in the same folder and takes the connections to them; the profile names bind and accept for that folder and no other
    #[cfg(any(target_os = "macos", test))]
    {
        p.listen_sockets = vec![dirs.socket.clone()];
    }
    p.env = Env::Clean(env.iter().flat_map(|names| names.iter()).map(std::ffi::OsString::from).collect());
    p
}

/// The folders in which GnuPG makes the socket folder of a home (`gnupg/d.<hash>` in the runtime folder of the person).
/// `gpgconf --list-dirs` makes it when it is not there and falls back to the home itself when it may not, so the query
/// may write there: the run that follows then finds the same folder.
fn gnupg_runtime_dirs() -> Vec<PathBuf> {
    let xdg: Vec<PathBuf> = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()).map(|d| PathBuf::from(d).join("gnupg")).into_iter().collect();
    #[cfg(unix)]
    {
        // SAFETY: `getuid` takes no argument and cannot fail
        let uid = unsafe { libc::getuid() };
        [format!("/run/user/{uid}/gnupg"), format!("/var/run/user/{uid}/gnupg")].map(PathBuf::from).into_iter().chain(xdg).collect()
    }
    #[cfg(not(unix))]
    xdg
}

/// A GnuPG program asked what it is (`--version`) or where its folders are (`gpgconf --list-dirs`): reads the system
/// and the program's folders, writes only the folder that GnuPG keeps its socket folders in (it makes the one of a
/// home there), 20 CPU seconds; `HOME` is kept, which names the default `GNUPGHOME`.
pub fn gnupg_query(program: &Path) -> Policy {
    let mut p = base(program);
    p.write.extend(gnupg_runtime_dirs());
    p.env = Env::Clean(GNUPG_ENV.iter().chain(&GNUPG_OWN_ENV).chain(&["HOME", "USERPROFILE", "GNUPGHOME"]).map(std::ffi::OsString::from).collect());
    p.budget = Budget { cpu_secs: Some(QUERY_SECS), ..Budget::default() };
    p
}

/// Reading a message in a throw-away home (SEC-043, SEC-044): `dirs.home` is the copy of the public certificates that
/// Shale made, and the person's own `GNUPGHOME` is not named at all, so nothing that a mail says (a `--homedir`
/// smuggled in, an include, a key server) reaches it. The agent and `dirmngr` of the throw-away home are started by
/// this run and so are confined as it is: no network, no pinentry, no display in the environment.
pub fn gnupg_verify(program: &Path, dirs: &GnupgDirs, inputs: &[PathBuf], temp: &Path) -> Policy {
    gnupg_base(program, dirs, inputs, temp, &[&GNUPG_ENV])
}

/// A run on the person's own keys (sign, decrypt, encrypt, list): reads and writes their `GNUPGHOME` (the trust
/// database, the random seed, the lock files) and the socket folder of their agent, no network. The agent, `dirmngr`
/// and `keyboxd` are started unconfined first (`gpgconf --launch`), because the agent starts the pinentry window and
/// must not be confined with `gpg`, which only talks to it over a socket; `dirmngr` is the one that fetches
/// revocation lists, so the run itself has no need of a network.
pub fn gnupg_own(program: &Path, dirs: &GnupgDirs, inputs: &[PathBuf], temp: &Path) -> Policy {
    gnupg_base(program, dirs, inputs, temp, &[&GNUPG_ENV, &GNUPG_OWN_ENV])
}

#[cfg(test)]
#[path = "policies_tests.rs"]
mod tests;
