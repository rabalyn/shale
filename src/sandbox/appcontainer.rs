//! The decisions of the Windows AppContainer backend (SEC-060, SEC-061, ADR-0055 "AppContainer (SEC-B14)"), all of
//! them pure so every system tests them: which mode a policy gets (an AppContainer, the low integrity level of the
//! first trampoline, or no confinement), which permissions the AppContainer's SID needs on which paths, which
//! capabilities its token carries, which working directory the program gets, how a command line is quoted, and
//! the lease ledger that decides when a permission added for one run may be taken off again. The Win32 calls that
//! carry the decisions out are in `sandbox/windows.rs`; only Windows uses this file outside the tests.

use super::trampoline::{below_strictly, resolve};
use super::{Policy, Support, Target};
use std::path::{Component, Path, PathBuf};

/// The name of the AppContainer profile of every confined program but an extension helper (per user, made once,
/// reused): 64 characters at most, of letters, digits, `.`, `-` and `_`.
pub const PROFILE: &str = "Shale.Confined";

/// The name of an extension helper's profile is this and its id (EXT-078).
const ADDON_PROFILE_PREFIX: &str = "Shale.Addon.";

/// The longest name `CreateAppContainerProfile` takes.
const PROFILE_NAME_MAX: usize = 64;

/// The profile name of the extension `id` (EXT-078): `Shale.Addon.<id>`. The id is a folder name of an extension (`a-z`,
/// `0-9`, `-`, `_`), so the name has only characters a profile name may have; an id that makes the name longer than the
/// system takes (64) is refused rather than shortened, since a shortened name could be the same for two extensions.
pub fn addon_profile_name(id: &str) -> Result<String, String> {
    if !plain_id(id) {
        return Err(format!("the extension id {id:?} is no folder name of an extension, so it has no AppContainer profile"));
    }
    let name = format!("{ADDON_PROFILE_PREFIX}{id}");
    if name.len() > PROFILE_NAME_MAX {
        return Err(format!("the extension id {id} is too long for an AppContainer profile name ({} characters at most)", PROFILE_NAME_MAX - ADDON_PROFILE_PREFIX.len()));
    }
    Ok(name)
}

/// The profile for the kept folders `keep` (EXT-078): Shale's shared one when there is none, else the one of the extension
/// whose data folder it is (`Shale.Addon.<id>`, the id being the folder's name). More than one kept folder has no single
/// extension and is refused.
fn profile_for(keep: &[PathBuf]) -> Result<String, String> {
    match keep {
        [] => Ok(PROFILE.to_string()),
        [folder] => addon_profile_name(&folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        _ => Err("it keeps the folders of more than one extension, so it has no AppContainer profile of its own".to_string()),
    }
}

/// The AppContainer profile `policy` runs in (see [`profile_for`]).
pub fn profile_of(policy: &Policy) -> Result<String, String> {
    profile_for(&kept_of(policy))
}

/// The check the trampoline makes of the profile it runs in (`--profile`, EXT-078; an empty name is the shared one): exactly
/// the profile of the one folder it keeps, so a start cannot be made to use the SID of an extension whose data folder it
/// does not keep. Returns the name to use.
pub fn check_profile(profile: &str, keep: &[PathBuf]) -> Result<String, String> {
    let expected = profile_for(keep)?;
    if (profile.is_empty() && expected == PROFILE) || profile == expected {
        Ok(expected)
    } else {
        Err(format!("the profile {profile} is not the one of the folder it keeps ({expected})"))
    }
}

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
    /// the profile folder of the person (`C:\Users\<name>`); `None` when it is not known (a service account), and
    /// an empty path counts as not known: without it nothing says which folders are the person's (SEC-060)
    pub profile: Option<&'a Path>,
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
    /// how many entries (files and folders, links not followed) lie below a folder, counted only up to the given
    /// number plus one (see [`count_entries`]); a permission on a folder goes onto every one of them
    pub entries: &'a dyn Fn(&Path, usize) -> usize,
    /// whether the person may change the list of permissions of a file (it is a file of theirs on a drive they can
    /// write the permissions of); a read-only share, another owner or a network drive without it says no
    pub can_grant: &'a dyn Fn(&Path) -> bool,
    /// Shale's data folder (`userdirs::data_dir()`), which the folders of `Policy::kept` must lie in (see [`kept_refusal`]);
    /// `None` when it is not known
    pub data_root: Option<&'a Path>,
}

/// The most entries a tree permission may go onto (SEC-060): an install folder is a few thousand files, the
/// person's own folder that a program happens to sit in is more.
pub const MAX_TREE_ENTRIES: usize = 20_000;

/// The number of entries (files and folders; a link counts as one and is not followed) below `dir`, counted until it
/// is more than `limit`, so a huge folder is not walked to its end. Returns at most `limit + 1`.
pub fn count_entries(dir: &Path, limit: usize) -> usize {
    let mut count = 0;
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            count += 1;
            if count > limit {
                return limit + 1;
            }
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                todo.push(e.path());
            }
        }
    }
    count
}

/// How a start is confined.
#[derive(Debug, PartialEq, Eq)]
pub enum Mode {
    /// in the AppContainer: the files the policy names are readable and writable through `grants`, the network through the capabilities
    AppContainer { grants: Vec<Grant>, capabilities: Vec<Capability> },
    /// at the low integrity level (the first trampoline, writes only), and why not in the AppContainer
    LowIntegrity { why: String },
    /// in a job object alone (its limits, and the end of what the program leaves behind): no container, no low integrity level. For
    /// the program of the msys shell, which cannot start in either, and why
    JobOnly { why: String },
    /// not at all, and why: the notice names it
    Unconfined { why: String },
}

/// The paths of a policy that mean something on Windows: absolute ones, and not the `/dev/null` that the policies of
/// the other systems put in (one rule for both kinds of start: [`super::trampoline::windows_writes`], SEC-B13).
pub fn meaningful(paths: &[PathBuf]) -> Vec<PathBuf> {
    super::trampoline::windows_writes(paths)
}

/// Why `policy`'s write folders (the meaningful ones) stop every kind of confinement, when they do: the low integrity
/// label and the AppContainer's permission both stay on a folder after the run until it is cleaned up, and the label
/// lets every low process of the computer write there, so only a folder below the temporary folder may get one.
pub fn write_reason(write: &[PathBuf], temp: &Path) -> Option<String> {
    (!super::trampoline::labels_allowed(write, temp))
        .then(|| "not confined: its write folder is not a temporary folder, and the low integrity label that lets it write there would stay on that folder for every program of low integrity".to_string())
}

/// The write folders of `policy` that are kept folders (`Policy::kept`, EXT-068): the meaningful ones only.
pub fn kept_of(policy: &Policy) -> Vec<PathBuf> {
    meaningful(&policy.write).into_iter().filter(|w| policy.kept.contains(w)).collect()
}

/// Whether `id` is a folder name of an extension: `a-z`, `0-9`, `-` and `_` (the rule of `ProcessLauncher::new`).
fn plain_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Why `path` may not be a kept folder, when it may not (EXT-068). A kept folder keeps the AppContainer's permission for
/// good (it is not taken off when the run ends), so it must be a folder that Shale itself made for one program and that
/// holds nothing of the person's: exactly `<data>/shale/addons/<id>` below Shale's data folder `data_root`, compared by
/// canonical paths (a link or junction out of it, a `..`, a sibling, a deeper folder and the `addons` folder itself all
/// fail) and without regard to case.
pub fn kept_refusal(path: &Path, data_root: Option<&Path>) -> Option<String> {
    let no = |what: &str| Some(format!("its folder {} {what}", path.display()));
    if !path.is_absolute() {
        return no("is not an absolute path");
    }
    let Some(root) = data_root.filter(|r| r.components().next().is_some()) else { return no("cannot be checked: Shale's data folder is not known") };
    let (Some(real), Some(addons)) = (resolve(path), resolve(&root.join("shale").join("addons"))) else { return no("cannot be resolved to a folder") };
    let id = real.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let direct = real.parent().is_some_and(|p| under(p, &addons) && under(&addons, p));
    if direct && plain_id(&id) {
        None
    } else {
        no("is not a folder `shale/addons/<id>` of Shale's data folder, so it may not keep a permission")
    }
}

/// The check the trampoline makes of the folders it is told to keep a permission on ([`kept_refusal`] of each).
pub fn check_kept(keep: &[PathBuf], data_root: Option<&Path>) -> Result<(), String> {
    keep.iter().try_for_each(|k| kept_refusal(k, data_root).map_or(Ok(()), Err))
}

/// The bits of an access entry's flags (`ACE_HEADER::AceFlags`): passed on to files, passed on to folders, and "for the
/// children only".
const ACE_OBJECT_INHERIT: u32 = 0x1;
const ACE_CONTAINER_INHERIT: u32 = 0x2;
const ACE_INHERIT_ONLY: u32 = 0x8;

/// Whether an allow entry with the access `mask` and the flags `flags` already gives the permission `need` on the folder
/// itself and passes it on to what is in it: every right of `need`, inherited by files and by folders, and not for the
/// children only. A kept folder whose entry fails this is given the entry again at the next launch (EXT-068).
pub fn entry_covers(mask: u32, flags: u32, need: u32) -> bool {
    let both = ACE_OBJECT_INHERIT | ACE_CONTAINER_INHERIT;
    mask & need == need && flags & both == both && flags & ACE_INHERIT_ONLY == 0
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

/// Why a permission for the whole install folder `path` of a program (`stem` is its file name without the extension) may
/// not be given, when it may not (SEC-060, SEC-B14). Outside the person's profile (Program Files, `C:\tools`) only
/// [`too_broad`] counts. Below it a folder is the program's own install only when it is a known package layout
/// (`scoop\apps\<x>`, `AppData\Local\Programs\<x>`, `AppData\Local\Pandoc`,
/// `AppData\Local\Microsoft\WinGet\Packages\<x>`) or a folder of its path below the profile is named like the
/// program (`pandoc*`, `ffmpeg-7\bin`, without regard to case). Never `AppData` itself, its `Local`, `Roaming` and
/// `LocalLow` and the folders directly in them (browser profiles, Shale's own data), whatever they are called; and
/// Documents, Desktop, Downloads and OneDrive only for a folder below one that is named like the program. A permission on
/// a folder is written onto every file in it, one by one, so a program that sits in the wrong folder is not
/// given one: it runs at the low integrity level instead.
pub fn install_refusal(path: &Path, stem: &str, profile: &Path) -> Option<String> {
    let broad = || Some(format!("it needs to read {}, a folder that holds too much of the person's to give a permission on it", path.display()));
    if too_broad(path, profile) {
        return broad();
    }
    if !under(path, profile) {
        return None;
    }
    let rel: Vec<String> = path.components().skip(profile.components().count()).map(lower).collect();
    let at = |i: usize| rel.get(i).map(String::as_str);
    let layout = (at(0) == Some("scoop") && at(1) == Some("apps") && rel.len() >= 3)
        || (at(0) == Some("appdata") && at(1) == Some("local") && at(2) == Some("programs") && rel.len() >= 4)
        || (at(0) == Some("appdata") && at(1) == Some("local") && at(2) == Some("pandoc"))
        || (at(0) == Some("appdata") && at(1) == Some("local") && at(2) == Some("microsoft") && at(3) == Some("winget") && at(4) == Some("packages") && rel.len() >= 6);
    if layout {
        return None;
    }
    if at(0) == Some("appdata") && rel.len() <= 3 {
        return Some(format!("it needs to read {}, a folder of the apps' data (browser profiles, Shale's own files), to give a permission on it", path.display()));
    }
    let stem = stem.to_lowercase();
    // the folders of the person's own files count only below the folder that is named like the program
    let personal = at(0).is_some_and(|c| matches!(c, "documents" | "desktop" | "downloads") || c.starts_with("onedrive"));
    let named = !stem.is_empty() && rel.iter().skip(usize::from(personal)).any(|c| names_program(c, &stem));
    if named {
        return None;
    }
    let place = if personal { "a folder of the person's own files" } else { "a folder that is not the program's own install" };
    Some(format!("it needs to read {}, {place} (not named like the program and not a package manager's folder), to give a permission on it", path.display()))
}

/// Whether a lower-case folder name `c` is the program's own: the stem itself, or the stem followed by a separator or
/// a version (`-`, `_`, `.`, a space or a digit), so `ffmpeg-7.1` and `curl8` are but `target`, `tarot-notes`,
/// `curly-hair-photos` and `github-backup` are not (SEC-060). The path granted is the whole path, so the folder that
/// matches is the granted folder itself or one of its parents, never a sibling.
fn names_program(c: &str, stem: &str) -> bool {
    c.strip_prefix(stem).is_some_and(|rest| rest.chars().next().is_none_or(|n| matches!(n, '-' | '_' | '.' | ' ') || n.is_ascii_digit()))
}

/// The profile folder when it is known, resolved the way the paths below it are (canonical, without the `\\?\` prefix): an
/// empty path is no profile (it would make only drive roots too broad). A profile that is spelt another way than the files
/// in it (a short `RUNNER~1` name, a link or junction to another drive, a `..`) would otherwise not be "above" them, and the
/// folders of the person's own would pass for ones outside the profile.
fn known_profile(profile: Option<&Path>) -> Option<PathBuf> {
    profile.filter(|p| p.components().next().is_some()).map(|p| resolve(p).unwrap_or_else(|| p.to_path_buf()))
}

/// The mode of a start of `policy` (the program is `facts.program`). In this order: a write folder that is not a
/// temporary folder means no confinement (as before); then everything that an AppContainer cannot do means the low
/// integrity level, each with its reason; else the AppContainer with the permissions it needs. A kept folder (EXT-068) is
/// not among those permissions, which come off when the run ends: the trampoline keeps its entry in place (`Spec::keep`).
pub fn decide(policy: &Policy, f: &Facts) -> Mode {
    let kept = kept_of(policy);
    let write: Vec<PathBuf> = meaningful(&policy.write).into_iter().filter(|w| !kept.contains(w)).collect();
    if let Some(why) = write_reason(&write, f.temp) {
        return Mode::Unconfined { why };
    }
    // a kept folder is no temporary folder and gets no label: it keeps a permission of the container's SID instead, which
    // only the extension's own data folder may have (EXT-068)
    if let Some(why) = kept.iter().find_map(|k| kept_refusal(k, f.data_root)) {
        return Mode::Unconfined { why };
    }
    if let Err(why) = profile_of(policy) {
        return Mode::Unconfined { why };
    }
    // a run through the connection broker is the exception: git over https runs in the container (its msys shell is not needed for
    // it, #1250), and git fails where it would need the shell rather than reach the network unconfined
    if let Some(why) = msys_program(f.program).filter(|_| policy.broker_endpoint.is_none()) {
        return Mode::JobOnly { why };
    }
    let low = |why: &str| Mode::LowIntegrity { why: why.to_string() };
    if let Some(e) = f.unavailable {
        return Mode::LowIntegrity { why: format!("AppContainer is not available ({e})") };
    }
    let Some(profile) = known_profile(f.profile) else { return low("AppContainer not available: the profile folder is unknown") };
    let profile = profile.as_path();
    let Some(exe) = f.program else { return low("the program was not found") };
    if let Some(why) = program_refusal(policy, exe, f) {
        return low(&why);
    }
    let mut kept_real: Vec<PathBuf> = Vec::new();
    for k in &kept {
        let real = resolve(k).unwrap_or_else(|| k.clone());
        if !(f.exists)(&real) || !(f.is_dir)(&real) {
            return low(&format!("its folder {} is not there", real.display()));
        }
        if !(f.can_grant)(&real) {
            return cannot_grant(&real);
        }
        kept_real.push(real);
    }
    let mut grants: Vec<Grant> = Vec::new();
    let add = |grants: &mut Vec<Grant>, path: PathBuf, write: bool, tree: bool| match grants.iter_mut().find(|g| g.path == path && g.tree == tree) {
        Some(g) => g.write |= write,
        None => grants.push(Grant { path, write, tree }),
    };
    for w in write.iter().filter(|w| (f.exists)(w)) {
        let real = resolve(w).unwrap_or_else(|| w.clone());
        let tree = (f.is_dir)(&real);
        if !tree && !(f.can_grant)(&real) {
            return cannot_grant(&real);
        }
        add(&mut grants, real, true, tree);
    }
    // the broker's socket (#1250), and that of the askpass channel (SEC-122): connecting needs `FILE_WRITE_DATA` on the socket file and nothing of its folder; the broker made it
    // as this user in Shale's private folder, so its permissions can be changed (a socket file is a reparse point, which the check of
    // `can_grant` does not open), and a grant that fails all the same stops the run in the trampoline
    for endpoint in own_sockets(policy) {
        add(&mut grants, endpoint.clone(), true, false);
    }
    let exe_real = resolve(exe).unwrap_or_else(|| exe.to_path_buf());
    let stem = exe.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut install: Vec<PathBuf> = f.install.iter().filter_map(|d| resolve(d)).collect();
    install.extend(exe_real.parent().map(Path::to_path_buf));
    // the system folders are spelt as the paths below them are (the environment may give a short or differently cased name)
    let system_roots: Vec<PathBuf> = f.system_roots.iter().map(|r| resolve(r).unwrap_or_else(|| r.clone())).collect();
    let system = |p: &Path| system_roots.iter().any(|r| under(p, r));
    // the program's own folder is read as a whole, unless the system's folders already let every AppContainer read it
    let mut reads: Vec<PathBuf> = exe_real.parent().map(Path::to_path_buf).into_iter().collect();
    reads.extend(meaningful(&policy.read).iter().filter(|r| (f.exists)(r)).filter_map(|r| resolve(r)));
    let lent: Vec<PathBuf> = policy.lent.iter().filter_map(|l| resolve(l)).collect();
    for real in reads {
        let covered = system(&real) || grants.iter().any(|g| g.tree && under(&real, &g.path)) || kept_real.iter().any(|k| under(&real, k));
        if covered {
            continue;
        }
        if !(f.is_dir)(&real) {
            if !(f.can_grant)(&real) {
                return cannot_grant(&real);
            }
            add(&mut grants, real, false, false);
        } else if lent.contains(&real) {
            if let Some(why) = lent_refusal(&real, profile) {
                return Mode::LowIntegrity { why };
            }
            add(&mut grants, real, false, true);
        } else if below_strictly(&real, f.temp) || install.contains(&real) {
            let refusal = if below_strictly(&real, f.temp) {
                too_broad(&real, profile).then(|| format!("it needs to read {}, a folder that holds too much of the person's to give a permission on it", real.display()))
            } else {
                install_refusal(&real, &stem, profile)
            };
            if let Some(why) = refusal {
                return Mode::LowIntegrity { why };
            }
            if !below_strictly(&real, f.temp) && (f.entries)(&real, MAX_TREE_ENTRIES) > MAX_TREE_ENTRIES {
                return Mode::LowIntegrity { why: format!("it needs to read {}, a folder with more than {MAX_TREE_ENTRIES} files in it, to give a permission on each of them", real.display()) };
            }
            add(&mut grants, real, false, true);
        } else {
            return Mode::LowIntegrity { why: format!("it reads the folder {}, which may hold any number of the person's files (a permission on a folder goes onto each file in it)", real.display()) };
        }
    }
    Mode::AppContainer { grants, capabilities: capabilities(policy) }
}

/// The sockets of Shale's own that a run may connect to from the container: of its connection broker and of the askpass channel.
fn own_sockets(policy: &Policy) -> impl Iterator<Item = &PathBuf> {
    policy.broker_endpoint.iter().chain(&policy.askpass_endpoint)
}

/// Why the folder `path` of [`Policy::lent`] gets no permission, when it gets none (SEC-121): it must be the object folder of a git
/// repository (named `objects`, with `HEAD` beside it), which holds only what git made, and no broad folder.
fn lent_refusal(path: &Path, profile: &Path) -> Option<String> {
    let objects = path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("objects")) && path.parent().is_some_and(|p| p.join("HEAD").is_file());
    (!objects || too_broad(path, profile)).then(|| format!("{} is not the object folder of a git repository, so it gets no permission", path.display()))
}

/// Why a run of `exe` under `policy` cannot be in the container, when it cannot for the program or for what the policy asks of the
/// network and the desktop: a shim, the gnupg programs, a script, the desktop, a daemon's socket, a loopback server, any port.
fn program_refusal(policy: &Policy, exe: &Path, f: &Facts) -> Option<String> {
    if let Some(why) = shim_program(exe, f.exists) {
        return Some(why);
    }
    if let Some(why) = gnupg_program(exe) {
        return Some(why);
    }
    if !exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("com")) {
        return Some("it is a script (.bat, .cmd), which needs cmd.exe and the person's files".to_string());
    }
    if policy.desktop {
        return Some("it uses the desktop (the screen), which an AppContainer has no access to".to_string());
    }
    if policy.unix_sockets.iter().any(|s| !own_sockets(policy).any(|own| own == s)) {
        return Some("it talks to a daemon of the person (an agent), whose socket on Windows is a loopback connection that an AppContainer cannot make".to_string());
    }
    if policy.network && policy.target == Target::Loopback {
        return Some(
            "its server, or the proxy it goes through (the proxy is on this machine), is on this computer (127.0.0.1, ::1), which an AppContainer cannot connect to without a loopback exemption that needs administrator rights".to_string(),
        );
    }
    if policy.network && policy.ports.is_empty() {
        return Some("it may connect to any port, which includes this computer itself, and an AppContainer cannot connect to it".to_string());
    }
    None
}

/// Why `program` runs in the job object alone, when it is the program of the msys shell: a run of it starts `sh.exe` for a remote in
/// a folder, an ssh command, a hook or a credential helper, and msys makes a directory object in `\\BaseNamedObjects`, which an
/// AppContainer is refused (`0xC0000022`); the lfs program resolves `.git` against parents the container may not look at. What this
/// leaves unconfined: the program reads what the person can, writes where the person can, and uses the network (as before the
/// container existed); the job still ends what it leaves behind and keeps the budget.
fn msys_program(program: Option<&Path>) -> Option<String> {
    let stem = program?.file_stem()?.to_string_lossy().to_lowercase();
    matches!(stem.as_str(), "git" | "git-lfs").then(|| "its msys shell cannot start in an AppContainer (it needs the global object names), and its lfs part looks at the folders above the repository".to_string())
}

/// Why `program` may not run in the container when it is a shim (SEC-060): a small program that only starts the real one, which
/// lies in another folder (`<scoop>\apps\<x>`, `...\chocolatey\lib\<x>\tools`) that the container is not given, so the real program
/// would be refused its own files. Scoop's shim has a `<name>.shim` file beside it in a folder `shims`; Chocolatey's lies in
/// `chocolatey\bin` (case does not matter in either).
fn shim_program(program: &Path, exists: &dyn Fn(&Path) -> bool) -> Option<String> {
    let folder = program.parent()?;
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
    let chocolatey = name(folder).as_deref() == Some("bin") && folder.parent().and_then(name).as_deref() == Some("chocolatey");
    let scoop = name(folder).as_deref() == Some("shims") && exists(&program.with_extension("shim"));
    (chocolatey || scoop).then(|| format!("{} is a shim that starts the real program from another folder, which the container is not given", program.display()))
}

/// Why `program` runs at the low integrity level and not in the container when it is a GnuPG program (SEC-060, SEC-B14): the
/// system refuses to start it in an AppContainer (`CreateProcess` fails with "Illegal System DLL Relocation", error 623, for
/// `gpg`, `gpgsm` and `gpgconf` of GnuPG 2.5 for Windows), so a start there gave no output and the exit code 125 and the person saw a
/// blank version. This is for the runs that
/// only ask a question (`--version`, `--list-dirs`).
fn gnupg_program(program: &Path) -> Option<String> {
    const NAMES: [&str; 9] = ["gpg", "gpgsm", "gpgconf", "gpgv", "gpg-agent", "gpg-connect-agent", "dirmngr", "keyboxd", "scdaemon"];
    let stem = program.file_stem()?.to_string_lossy().to_lowercase();
    NAMES.contains(&stem.as_str()).then(|| format!("{} is a GnuPG program, which Windows refuses to start in an AppContainer (\"Illegal System DLL Relocation\")", program.display()))
}

/// The low integrity level for a run whose file the container cannot be given access to, decided before the start.
fn cannot_grant(file: &Path) -> Mode {
    Mode::LowIntegrity { why: format!("cannot give the container access to {}", file.display()) }
}

/// The check the trampoline makes again of what it is told to grant (the arguments come from Shale itself, but a
/// permission on the person's files is not made on the strength of a command line alone): every path absolute, and
/// no permission for a whole folder on a broad one (the profile, a drive, Documents). That the write folders lie
/// below the temporary folder is decided by [`decide`]; the trampoline's own environment is the program's (a
/// private temporary folder), so it cannot say where the temporary folder of Shale is.
pub fn check_grants(grants: &[Grant], profile: Option<&Path>) -> Result<(), String> {
    let Some(profile) = known_profile(profile) else { return Err("the profile folder is unknown, so no folder can be told from the person's".into()) };
    for g in grants {
        if !g.path.is_absolute() {
            return Err(format!("{} is not an absolute path", g.path.display()));
        }
        if g.tree && too_broad(&g.path, &profile) {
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
                "some programs run at the low integrity level (writes only) or without confinement: git (in a job object alone: its msys shell cannot start in the container) and gpg on the person's own files and daemons, a program that reads a whole folder of the person's, the screen recorder".into(),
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
    /// the AppContainer profile whose SID holds the permissions (EXT-078): a permission of one profile never keeps one of another
    pub profile: String,
    pub pid: u32,
    /// the creation time of the process (a `FILETIME`), so a process id used again by another process does not keep a claim alive
    pub started: u64,
    pub paths: Vec<PathBuf>,
}

const LEASE_HEADER: &str = "shale-lease 2";
/// Leases written before the profile per extension (EXT-078) had one profile, [`PROFILE`].
const LEASE_HEADER_V1: &str = "shale-lease 1";

impl Lease {
    pub fn render(&self) -> String {
        let mut out = format!("{LEASE_HEADER}\nprofile {}\npid {}\nstarted {}\n", self.profile, self.pid, self.started);
        for p in &self.paths {
            out.push_str(&format!("path {}\n", p.display()));
        }
        out
    }

    /// `None` for a text that is no lease.
    pub fn parse(text: &str) -> Option<Lease> {
        let mut lines = text.lines();
        let profile = match lines.next()? {
            LEASE_HEADER_V1 => PROFILE.to_string(),
            LEASE_HEADER => lines.next()?.strip_prefix("profile ").filter(|p| !p.is_empty())?.to_string(),
            _ => return None,
        };
        let pid = lines.next()?.strip_prefix("pid ")?.parse().ok()?;
        let started = lines.next()?.strip_prefix("started ")?.parse().ok()?;
        let paths = lines.map(|l| l.strip_prefix("path ").map(PathBuf::from)).collect::<Option<Vec<_>>>()?;
        Some(Lease { profile, pid, started, paths })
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

/// The paths of `mine` that no lease of `live` for the same profile holds: the permissions that may come off when `mine`
/// ends (a lease of another profile holds a permission of another SID, EXT-078).
pub fn releasable(mine: &Lease, live: &[Lease]) -> Vec<PathBuf> {
    mine.paths.iter().filter(|p| !live.iter().any(|l| l.profile == mine.profile && l.paths.iter().any(|q| key(q) == key(p)))).cloned().collect()
}

#[cfg(test)]
#[path = "appcontainer_tests.rs"]
mod tests;
