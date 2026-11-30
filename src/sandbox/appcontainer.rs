//! The decisions of the Windows AppContainer backend (SEC-060, SEC-061, ADR-0054 "AppContainer (SEC-B14)"), all of
//! them pure so every system tests them: which mode a policy gets (an AppContainer, the low integrity level of the
//! first trampoline, or no confinement), which permissions the AppContainer's SID needs on which paths, which
//! capabilities its token carries, which working directory the program gets, how a command line is quoted, and
//! the lease ledger that decides when a permission added for one run may be taken off again. The Win32 calls that
//! carry the decisions out are in `sandbox/windows.rs`; only Windows uses this file outside the tests.

use super::trampoline::{below_strictly, resolve};
use super::{Policy, Support, Target};
use std::path::{Component, Path, PathBuf};

/// The name of the one AppContainer profile of Shale (per user, made once, reused): 64 characters at most, of
/// letters, digits, `.`, `-` and `_`.
#[cfg(windows)]
pub const PROFILE: &str = "Shale.Confined";

/// The pseudo device that the policies name for `/dev/null` (a program may write it): it is no Windows path.
const NULL_DEVICE: &str = "/dev/null";

/// A capability of the AppContainer's token. Only the network ones exist; there is no capability for files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    /// `internetClient`: outgoing connections to the internet (not to this computer, not to the local network)
    InternetClient,
    /// `privateNetworkClientServer`: connections to the local network (home and work networks), not to the internet
    PrivateNetworkClientServer,
}

impl Capability {
    /// The SID of the capability, which is the same on every computer (`S-1-15-3-1`).
    pub fn sid(self) -> &'static str {
        match self {
            Capability::InternetClient => "S-1-15-3-1",
            Capability::PrivateNetworkClientServer => "S-1-15-3-3",
        }
    }
}

/// The capabilities `policy` needs (SEC-060): none without the network; with it `internetClient` for the public internet
/// and `privateNetworkClientServer` (alone: least permission) for a server of the local network, by the address
/// the request is pinned to (`policy.target`). A loopback target has no capability that helps; [`decide`] gives it the low
/// integrity level before this is asked.
pub fn capabilities(policy: &Policy) -> Vec<Capability> {
    match (policy.network, policy.target) {
        (false, _) => vec![],
        (true, Target::Private) => vec![Capability::PrivateNetworkClientServer],
        (true, Target::Public | Target::Loopback) => vec![Capability::InternetClient],
    }
}

/// One permission that the AppContainer's SID gets on a path for the time of a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub path: PathBuf,
    /// read and run only (`false`), or also make, change and delete files (`true`)
    pub write: bool,
    /// the permission is inherited by what is in the folder (`true`), or is for this file or folder alone
    pub tree: bool,
}

impl Grant {
    /// The word for the command line of the trampoline: `read`, `read-tree`, `write`, `write-tree`.
    pub fn kind(&self) -> &'static str {
        match (self.write, self.tree) {
            (false, false) => "read",
            (false, true) => "read-tree",
            (true, false) => "write",
            (true, true) => "write-tree",
        }
    }

    /// The inverse of [`Grant::kind`].
    pub fn from_kind(kind: &str, path: PathBuf) -> Option<Grant> {
        let (write, tree) = match kind {
            "read" => (false, false),
            "read-tree" => (false, true),
            "write" => (true, false),
            "write-tree" => (true, true),
            _ => return None,
        };
        Some(Grant { path, write, tree })
    }
}

/// What the decision knows about this computer; every part is given, so a test makes up any computer.
pub struct Facts<'a> {
    /// `std::env::temp_dir()`: the only place a write permission may be given
    pub temp: &'a Path,
    /// the profile folder of the person (`C:\Users\<name>`)
    pub profile: &'a Path,
    /// the folders that every AppContainer may read already (`ALL APPLICATION PACKAGES` has read and execute there by
    /// default): the Windows folder and the Program Files folders
    pub system_roots: &'a [PathBuf],
    /// whether a path is there
    pub exists: &'a dyn Fn(&Path) -> bool,
    /// whether a path is a folder
    pub is_dir: &'a dyn Fn(&Path) -> bool,
    /// the program as a file (`None` when it was not found)
    pub program: Option<&'a Path>,
    /// the folders of the program's install (`policies::install_dirs`), which may be read as a whole
    pub install: &'a [PathBuf],
    /// why the AppContainer cannot be used on this computer (its profile could not be made), when it cannot
    pub unavailable: Option<&'a str>,
}

/// How a start is confined.
#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    /// in the AppContainer: the files the policy names are readable and writable through `grants`, the network through the capabilities
    AppContainer { grants: Vec<Grant>, capabilities: Vec<Capability> },
    /// at the low integrity level (the first trampoline, writes only), and why not in the AppContainer
    LowIntegrity { why: String },
    /// not at all, and why: the notice names it
    Unconfined { why: String },
}

/// The paths of a policy that mean something on Windows: absolute ones, and not the `/dev/null` that the policies of
/// the other systems put in.
pub fn meaningful(paths: &[PathBuf]) -> Vec<PathBuf> {
    paths.iter().filter(|p| p.is_absolute() && p.as_path() != Path::new(NULL_DEVICE)).cloned().collect()
}

/// Why `policy`'s write folders (the meaningful ones) stop every kind of confinement, when they do: the low integrity
/// label and the AppContainer's permission both stay on a folder after the run until it is cleaned up, and the label
/// lets every low process of the computer write there, so only a folder below the temporary folder may get one.
pub fn write_reason(write: &[PathBuf], temp: &Path) -> Option<String> {
    (!super::trampoline::labels_allowed(write, temp))
        .then(|| "not confined: its write folder is not a temporary folder, and the low integrity label that lets it write there would stay on that folder for every program of low integrity".to_string())
}

/// `path` is `root` or lies below it, compared by components without regard to case (file names on Windows).
pub fn under(path: &Path, root: &Path) -> bool {
    let (mut p, mut r) = (path.components().map(lower), root.components().map(lower));
    loop {
        match (r.next(), p.next()) {
            (None, _) => return true,
            (Some(a), Some(b)) if a == b => {}
            _ => return false,
        }
    }
}

fn lower(c: Component) -> String {
    c.as_os_str().to_string_lossy().to_lowercase()
}

/// Whether a permission for a whole folder on `path` would reach too much: the folder is, or holds, the person's
/// profile folder, or is a drive root, or is one of the folders directly in the profile (Documents, Desktop,
/// Downloads, the vault of a person who keeps it there). A permission on a folder goes onto every file in it, one by
/// one, so it is for the install folder of a program and for the folders Shale made, not for the person's.
pub fn too_broad(path: &Path, profile: &Path) -> bool {
    let normal = path.components().filter(|c| matches!(c, Component::Normal(_))).count();
    normal == 0 || under(profile, path) || path.parent().is_some_and(|p| under(p, profile) && under(profile, p))
}

/// The mode of a start of `policy` (the program is `facts.program`). In this order: a write folder that is not a
/// temporary folder means no confinement (as before); then everything that an AppContainer cannot do means the low
/// integrity level, each with its reason; else the AppContainer with the permissions it needs.
pub fn decide(policy: &Policy, f: &Facts) -> Mode {
    let write = meaningful(&policy.write);
    if let Some(why) = write_reason(&write, f.temp) {
        return Mode::Unconfined { why };
    }
    let low = |why: &str| Mode::LowIntegrity { why: why.to_string() };
    if let Some(e) = f.unavailable {
        return Mode::LowIntegrity { why: format!("AppContainer is not available ({e})") };
    }
    let Some(exe) = f.program else { return low("the program was not found") };
    if !exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("com")) {
        return low("it is a script (.bat, .cmd), which needs cmd.exe and the person's files");
    }
    if policy.desktop {
        return low("it uses the desktop (the screen), which an AppContainer has no access to");
    }
    if !policy.unix_sockets.is_empty() {
        return low("it talks to a daemon of the person (an agent), whose socket on Windows is a loopback connection that an AppContainer cannot make");
    }
    if policy.network && policy.target == Target::Loopback {
        return low("its server is on this computer (127.0.0.1, ::1), which an AppContainer cannot connect to without a loopback exemption that needs administrator rights");
    }
    if policy.network && policy.ports.is_empty() {
        return low("it may connect to any port, which includes this computer itself, and an AppContainer cannot connect to it");
    }
    let mut grants: Vec<Grant> = Vec::new();
    let add = |grants: &mut Vec<Grant>, path: PathBuf, write: bool, tree: bool| match grants.iter_mut().find(|g| g.path == path && g.tree == tree) {
        Some(g) => g.write |= write,
        None => grants.push(Grant { path, write, tree }),
    };
    for w in write.iter().filter(|w| (f.exists)(w)) {
        let real = resolve(w).unwrap_or_else(|| w.clone());
        add(&mut grants, real.clone(), true, (f.is_dir)(&real));
    }
    let exe_real = resolve(exe).unwrap_or_else(|| exe.to_path_buf());
    let mut install: Vec<PathBuf> = f.install.iter().filter_map(|d| resolve(d)).collect();
    install.extend(exe_real.parent().map(Path::to_path_buf));
    let system = |p: &Path| f.system_roots.iter().any(|r| under(p, r));
    // the program's own folder is read as a whole, unless the system's folders already let every AppContainer read it
    let mut reads: Vec<PathBuf> = exe_real.parent().map(Path::to_path_buf).into_iter().collect();
    reads.extend(meaningful(&policy.read).iter().filter(|r| (f.exists)(r)).filter_map(|r| resolve(r)));
    for real in reads {
        let covered = system(&real) || grants.iter().any(|g| g.tree && under(&real, &g.path));
        if covered {
            continue;
        }
        if !(f.is_dir)(&real) {
            add(&mut grants, real, false, false);
        } else if below_strictly(&real, f.temp) || install.contains(&real) {
            if too_broad(&real, f.profile) {
                return Mode::LowIntegrity { why: format!("it needs to read {}, a folder that holds too much of the person's to give a permission on it", real.display()) };
            }
            add(&mut grants, real, false, true);
        } else {
            return Mode::LowIntegrity { why: format!("it reads the folder {}, which may hold any number of the person's files (a permission on a folder goes onto each file in it)", real.display()) };
        }
    }
    Mode::AppContainer { grants, capabilities: capabilities(policy) }
}

/// The check the trampoline makes again of what it is told to grant (the arguments come from Shale itself, but a
/// permission on the person's files is not made on the strength of a command line alone): every path absolute, and
/// no permission for a whole folder on a broad one (the profile, a drive, Documents). That the write folders lie
/// below the temporary folder is decided by [`decide`]; the trampoline's own environment is the program's (a
/// private temporary folder), so it cannot say where the temporary folder of Shale is.
pub fn check_grants(grants: &[Grant], profile: &Path) -> Result<(), String> {
    for g in grants {
        if !g.path.is_absolute() {
            return Err(format!("{} is not an absolute path", g.path.display()));
        }
        if g.tree && too_broad(&g.path, profile) {
            return Err(format!("{} holds too much of the person's to give a permission on it", g.path.display()));
        }
    }
    Ok(())
}

/// The working directory of the program: `cwd` when the AppContainer may enter it (it lies below a permission or a
/// system folder), else the first folder it may write in, else the program's own folder. A working directory that an
/// AppContainer cannot open can keep the program from starting.
pub fn child_cwd(cwd: &Path, grants: &[Grant], system_roots: &[PathBuf], exe: &Path) -> PathBuf {
    let ok = |p: &Path| system_roots.iter().any(|r| under(p, r)) || grants.iter().any(|g| (g.tree || p == g.path) && under(p, &g.path));
    if ok(cwd) {
        return cwd.to_path_buf();
    }
    grants.iter().find(|g| g.write && g.tree).map(|g| g.path.clone()).or_else(|| exe.parent().map(Path::to_path_buf)).unwrap_or_else(|| cwd.to_path_buf())
}

/// What the system can say for itself (SEC-061), from whether the AppContainer profile could be made.
pub fn support_of(profile: Result<(), &str>) -> Support {
    match profile {
        Ok(()) => Support {
            files: true,
            network: true,
            how: "AppContainer: files outside the policy and the network refused".into(),
            missing: Some(
                "some programs run at the low integrity level (writes only) or without confinement: git and gpg on the person's own files and daemons, a program that reads a whole folder of the person's, the screen recorder (ADR-0054)"
                    .into(),
            ),
        },
        Err(e) => Support {
            files: true,
            network: false,
            how: "low integrity level, writes only".into(),
            missing: Some(format!("AppContainer is not available ({e}); reading files and the network are not confined: a program can read what the person can and use the network")),
        },
    }
}

// ---------------------------------------------------------------- the command line

/// Add `arg` to the command line `cmd` of a Windows program the way the C runtime reads it back (the rules of
/// `CommandLineToArgvW`, the ones `std::process::Command` follows): quotes round an argument that is empty or has a
/// space or a tab; a `"` gets a backslash, and the backslashes before it or before the closing quote are doubled.
pub fn append_arg(cmd: &mut Vec<u16>, arg: &[u16]) {
    let quote = arg.is_empty() || arg.iter().any(|&c| c == u16::from(b' ') || c == u16::from(b'\t'));
    if !cmd.is_empty() {
        cmd.push(u16::from(b' '));
    }
    if quote {
        cmd.push(u16::from(b'"'));
    }
    let mut backslashes = 0;
    for &c in arg {
        if c == u16::from(b'\\') {
            backslashes += 1;
        } else {
            if c == u16::from(b'"') {
                cmd.extend(std::iter::repeat_n(u16::from(b'\\'), backslashes + 1));
            }
            backslashes = 0;
        }
        cmd.push(c);
    }
    if quote {
        cmd.extend(std::iter::repeat_n(u16::from(b'\\'), backslashes));
        cmd.push(u16::from(b'"'));
    }
}

// ---------------------------------------------------------------- the leases

/// A run's claim on the permissions it added: who holds them and for which paths. One file per run in Shale's own
/// folder; the permission on a path comes off only when no live run holds it (two runs may use the same install
/// folder at once), and a run that died leaves its claim behind for the next run to clean up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lease {
    pub pid: u32,
    /// the creation time of the process (a `FILETIME`), so a process id used again by another process does not keep a claim alive
    pub started: u64,
    pub paths: Vec<PathBuf>,
}

const LEASE_HEADER: &str = "shale-lease 1";

impl Lease {
    pub fn render(&self) -> String {
        let mut out = format!("{LEASE_HEADER}\npid {}\nstarted {}\n", self.pid, self.started);
        for p in &self.paths {
            out.push_str(&format!("path {}\n", p.display()));
        }
        out
    }

    /// `None` for a text that is no lease.
    pub fn parse(text: &str) -> Option<Lease> {
        let mut lines = text.lines();
        if lines.next()? != LEASE_HEADER {
            return None;
        }
        let pid = lines.next()?.strip_prefix("pid ")?.parse().ok()?;
        let started = lines.next()?.strip_prefix("started ")?.parse().ok()?;
        let paths = lines.map(|l| l.strip_prefix("path ").map(PathBuf::from)).collect::<Option<Vec<_>>>()?;
        Some(Lease { pid, started, paths })
    }

    /// The file name of the lease of the process.
    pub fn file_name(&self) -> String {
        format!("{}-{}.lease", self.pid, self.started)
    }
}

/// The key that two spellings of one path share: without case and without a closing separator.
fn key(p: &Path) -> String {
    p.to_string_lossy().to_lowercase().trim_end_matches(['\\', '/']).to_string()
}

/// The paths of `mine` that no lease of `live` holds: the permissions that may come off when `mine` ends.
pub fn releasable(mine: &Lease, live: &[Lease]) -> Vec<PathBuf> {
    mine.paths.iter().filter(|p| !live.iter().any(|l| l.paths.iter().any(|q| key(q) == key(p)))).cloned().collect()
}

#[cfg(test)]
#[path = "appcontainer_tests.rs"]
mod tests;
