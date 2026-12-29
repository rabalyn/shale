//! Hidden roots (SEC-060, SEC-B13 I-14, Linux). Landlock does not govern `connect()` to a unix socket with a *path*, so a
//! program that may make a unix socket at all (the policies with a non-empty `unix_sockets` allowlist: gpg, git
//! remotes, everything with a network) could reach the session's D-Bus, the system bus, `docker.sock`, X11, a tmux or
//! an editor's server socket. What cannot be seen cannot be connected to: such a program gets a mount namespace of its
//! own (inside a user namespace) in which the places that hold those sockets are **hidden roots** (`/run`, `/var/run`,
//! `/tmp`, the home, `$XDG_RUNTIME_DIR`): a fresh, empty tmpfs covers each one, and only what the policy names is bound
//! back below it, read-only for a `read` path, read-write for a `write` path and for an allowed socket. Landlock stays
//! in force and its rules are tied to inodes, so the binds of the same inodes keep working; hiding takes away only
//! what Landlock cannot, the sockets.
//!
//! Everything that allocates is done before the fork ([`Plan::build`]); [`Plan::apply`] runs between the fork and the
//! exec and makes system calls only. A system that does not allow the namespaces (user namespaces off, for example
//! Ubuntu's AppArmor restriction) is found out once by a probe child ([`hiding_works`]); [`decide`] then says whether to
//! hide, and [`crate::sandbox::support`] and the notice say that the desktop's sockets are reachable.

use super::Policy;
use std::collections::BTreeMap;
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};

/// What a policy gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hiding {
    /// the policy allows no unix socket: the seccomp filter refuses them, nothing to hide
    Unused,
    /// the policy allows some sockets and the roots are hidden
    Hidden,
    /// the policy allows some sockets and this system has no namespaces for it: every socket of the person is reachable
    Open,
}

/// The decision, from whether the policy allows a socket and whether the system can make the namespaces.
pub fn decide(allows_sockets: bool, namespaces_work: bool) -> Hiding {
    match (allows_sockets, namespaces_work) {
        (false, _) => Hiding::Unused,
        (true, true) => Hiding::Hidden,
        (true, false) => Hiding::Open,
    }
}

/// What the policy gets on this system.
pub fn hiding_of(policy: &Policy) -> Hiding {
    decide(!policy.unix_sockets.is_empty(), hiding_works())
}

/// `uid gid` maps that keep the user and the group the same inside a new user namespace.
pub fn id_maps() -> (Vec<u8>, Vec<u8>) {
    // SAFETY: `getuid` and `getgid` take no argument and cannot fail
    let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
    (format!("{uid} {uid} 1\n").into_bytes(), format!("{gid} {gid} 1\n").into_bytes())
}

/// Write `text` into the file `path` (a NUL-terminated name) with system calls only; whether it was all written.
pub fn write_proc(path: &[u8], text: &[u8]) -> bool {
    // SAFETY: `path` ends with NUL; `text` is valid for its length; the descriptor is closed again
    unsafe {
        let fd = libc::open(path.as_ptr().cast(), libc::O_WRONLY | libc::O_CLOEXEC);
        if fd < 0 {
            return false;
        }
        let written = libc::write(fd, text.as_ptr().cast(), text.len());
        libc::close(fd);
        usize::try_from(written).is_ok_and(|n| n == text.len())
    }
}

/// Write the id maps of a fresh user namespace (the group map needs `setgroups` off first); whether all three writes
/// worked.
///
/// This only works in a process that is dumpable: in one that is not, `/proc/self/{setgroups,uid_map,gid_map}` belong to
/// root and the program would run as the unmapped user 65534 (which cannot even make the mount points of the hidden
/// roots). Shale itself is not dumpable (no core dump holds a secret, SEC-019), and a forked child of it is not either
/// (the flag is inherited), nor can the parent write the child's maps (`/proc/<child>/uid_map` belongs to root too). So
/// nothing of Shale's makes itself dumpable: the child of Shale only executes a fresh image of Shale
/// ([`super::confine_exec`]), which holds no secret and is dumpable like any new program, and that image writes the maps.
pub fn write_maps(uid_map: &[u8], gid_map: &[u8]) -> bool {
    let setgroups = write_proc(b"/proc/self/setgroups\0", b"deny");
    let uid = write_proc(b"/proc/self/uid_map\0", uid_map);
    let gid = write_proc(b"/proc/self/gid_map\0", gid_map);
    setgroups && uid && gid
}

/// Whether an ordinary user may make the user, mount and network namespaces and change the propagation of `/` in them:
/// tried once in a fresh image of Shale that does nothing else ([`super::confine_exec`]; a restriction such as Ubuntu's
/// AppArmor lets `unshare` pass but takes the rights of the new namespace away, so the mount fails). A fresh image, not a
/// fork: Shale is not dumpable, and a fork of it could not write the id maps.
pub fn hiding_works() -> bool {
    static WORKS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WORKS.get_or_init(probe)
}

fn probe() -> bool {
    let Some(exe) = super::confine_exec::own_image() else { return false };
    let mut cmd = crate::program::unconfined(exe, crate::program::Why::InstallsShale);
    cmd.args(super::confine_exec::prefix(true)).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    crate::program::spawn(&mut cmd).and_then(|mut child| child.wait()).is_ok_and(|status| status.success())
}

/// What the probe image does: the namespaces, their id maps (written by `write`) and the propagation of `/`, the same as
/// the start of a confined program. A namespace whose maps cannot be written is not used (SEC-060). Only for a process
/// that has no other thread (`unshare` of a user namespace needs that).
pub fn namespaces_work(write: fn(&[u8], &[u8]) -> bool) -> bool {
    let (uid_map, gid_map) = id_maps();
    // SAFETY: `unshare` takes flags only; `mount` is given a null source and type and a NUL-terminated path
    unsafe {
        libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNS | libc::CLONE_NEWNET) == 0 && write(&uid_map, &gid_map) && libc::mount(std::ptr::null(), c"/".as_ptr(), std::ptr::null(), libc::MS_REC | libc::MS_PRIVATE, std::ptr::null()) == 0
    }
}

/// The places that hold the sockets of a desktop session, before they are resolved: `/run`, `/var/run`, `/tmp`, the
/// home, the runtime folder of the session, the system's temp folder (`$TMPDIR`: a program there makes its sockets as in
/// `/tmp`; below another root the outer one covers it), and `extra` (the test hook).
fn root_candidates(homes: Vec<PathBuf>, runtime: Option<PathBuf>, temp: Option<PathBuf>, extra: Vec<PathBuf>) -> Vec<PathBuf> {
    ["/run", "/var/run", "/tmp"].into_iter().map(PathBuf::from).chain(homes).chain(runtime).chain(temp).chain(extra).collect()
}

/// The temp folder as a root: absolute and at least one folder deep (a `TMPDIR` of `/` would hide the whole system).
fn temp_root(temp: PathBuf) -> Option<PathBuf> {
    (temp.is_absolute() && temp.components().count() >= 2).then_some(temp)
}

/// `roots` (all resolved) without the duplicates and without any that lies below another: the outermost one covers it.
/// Ordered by depth, outermost first.
fn collapse(mut roots: Vec<PathBuf>) -> Vec<PathBuf> {
    roots.sort_by_key(|r| (r.components().count(), r.clone()));
    roots.dedup();
    let mut out: Vec<PathBuf> = vec![];
    for r in roots {
        if !out.iter().any(|o| r.starts_with(o)) {
            out.push(r);
        }
    }
    out
}

/// The hidden roots of this system: the candidates that exist as folders, links resolved (`/var/run` is `/run` on most
/// systems and is then one root), the outermost only.
pub fn hidden_roots() -> Vec<PathBuf> {
    let homes: Vec<PathBuf> = std::env::var_os("HOME").map(PathBuf::from).into_iter().chain(crate::userdirs::home_dir()).filter(|h| h.is_absolute()).collect();
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|h| !h.is_empty()).map(PathBuf::from).filter(|h| h.is_absolute());
    let candidates = root_candidates(homes, runtime, temp_root(std::env::temp_dir()), test_roots());
    collapse(candidates.into_iter().filter_map(|c| std::fs::canonicalize(c).ok()).filter(|c| c.is_dir()).collect())
}

/// What a [`Step`] makes.
enum Kind {
    Dir,
    File,
    /// a symbolic link with this text, as it is on the real system
    Link(CString),
}

/// One file, folder or link to make on the tmpfs before something is bound onto it.
struct Step {
    path: CString,
    kind: Kind,
    /// the permissions of the real folder: a program may check them (gpg takes `/run/user/<uid>` for the folder of its
    /// sockets only when it is the user's and private)
    mode: libc::mode_t,
}

/// One bind mount of a place of the policy back below a hidden root. In the new mount namespace, before any root is
/// covered, the place is opened (`O_PATH`) into `fd`; that descriptor is the source: `/proc/self/fd/<n>`. (A descriptor
/// opened before the `unshare` belongs to the old mount namespace, and a bind from it is refused with `EINVAL`.)
struct Bind {
    fd: AtomicI32,
    /// what is opened (the place itself, or the copy that goes over it)
    source: CString,
    target: CString,
    dir: bool,
    /// the flags of the read-only remount (the bind's own flags are kept: a remount that drops one is refused)
    remount: Option<libc::c_ulong>,
}

/// Everything that [`Plan::apply`] needs, made before the fork.
pub struct Plan {
    roots: Vec<CString>,
    steps: Vec<Step>,
    binds: Vec<Bind>,
}

fn cstring(path: &Path) -> Option<CString> {
    CString::new(path.as_os_str().as_bytes()).ok()
}

/// What a place of the policy is, once looked at.
struct Place {
    real: PathBuf,
    dir: bool,
    write: bool,
}

fn open_place(path: &Path, write: bool) -> Option<Place> {
    let name = cstring(path)?;
    // SAFETY: `name` is a NUL-terminated path; `O_PATH` opens the place itself, nothing is read from it
    let fd = unsafe { libc::open(name.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    // SAFETY: `open` returned a new descriptor that nothing else owns
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    // the place as the kernel has it (no link left in it), through the descriptor
    let real = std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd())).ok().filter(|r| r.is_absolute())?;
    // SAFETY: `stat` is plain data that `fstat` fills for the open descriptor
    let dir = unsafe {
        let mut stat: libc::stat = std::mem::zeroed();
        libc::fstat(fd.as_raw_fd(), &mut stat) == 0 && (stat.st_mode & libc::S_IFMT) == libc::S_IFDIR
    };
    Some(Place { real, dir, write })
}

/// What must be made on the tmpfs so that `path`, **as the policy wrote it**, resolves again: each link of it that lies
/// below a root (the tmpfs covers it, but the places are bound back at their resolved names, so the link would be gone and
/// the path would end in nothing), followed through the links it leads to; each as the link's path and its text. A person whose `TMPDIR`, or any folder of a policy, goes through a link in
/// their home would else hand the confined program a name that does not exist inside (SEC-060).
fn links_on_the_way(path: &Path, roots: &[PathBuf]) -> Vec<(PathBuf, PathBuf)> {
    use std::path::Component;
    let part = |c: Component| match c {
        Component::Normal(n) => Some(n.to_owned()),
        Component::ParentDir => Some("..".into()),
        _ => None,
    };
    let mut out = vec![];
    let mut todo: Vec<std::ffi::OsString> = path.components().rev().filter_map(part).collect();
    let (mut at, mut hops) = (PathBuf::from("/"), 0);
    while let Some(name) = todo.pop() {
        if name == ".." {
            at.pop();
            continue;
        }
        let next = at.join(&name);
        match std::fs::read_link(&next) {
            Ok(text) if hops < 40 => {
                hops += 1;
                if roots.iter().any(|r| next.starts_with(r)) {
                    out.push((next, text.clone()));
                }
                if text.is_absolute() {
                    at = PathBuf::from("/");
                }
                todo.extend(text.components().rev().filter_map(part));
            }
            _ => at = next,
        }
    }
    out
}

/// The steps for `below` (a path below `root`): its folders, then its last part as `last`.
fn chain_steps(steps: &mut BTreeMap<(usize, PathBuf), Kind>, root: &Path, below: &Path, last: impl Fn() -> Kind) {
    let mut at = root.to_path_buf();
    let rest = below.strip_prefix(root).unwrap_or(Path::new(""));
    let parts: Vec<_> = rest.components().collect();
    for (i, part) in parts.iter().enumerate() {
        at.push(part);
        steps.insert((at.components().count(), at.clone()), if i + 1 < parts.len() { Kind::Dir } else { last() });
    }
}

/// The mount flags of the file system `path` is on that a read-only remount of a bind must keep.
fn kept_flags(path: &CString) -> libc::c_ulong {
    // SAFETY: `statvfs` is plain data that the call fills for a valid path
    let flag = unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut st) != 0 {
            return 0;
        }
        st.f_flag as libc::c_ulong
    };
    flag & (libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC | libc::MS_NOATIME | libc::MS_NODIRATIME | libc::MS_RELATIME)
}

impl Plan {
    /// The plan for `policy` with the hidden `roots` (resolved, outermost only). A place of the policy that is not there,
    /// or is not below a root, needs nothing; one that equals a root is bound back whole.
    pub fn build(policy: &Policy, roots: &[PathBuf]) -> Plan {
        let mut wanted: BTreeMap<PathBuf, Place> = BTreeMap::new();
        let mut steps: BTreeMap<(usize, PathBuf), Kind> = BTreeMap::new();
        let all = policy.read.iter().map(|p| (p, false)).chain(policy.write.iter().map(|p| (p, true))).chain(policy.unix_sockets.iter().map(|p| (p, true)));
        for (path, write) in all {
            let Some(place) = open_place(path, write) else { continue };
            // the name as written must resolve inside too: the links of it below a root are made on the tmpfs
            for (link, text) in links_on_the_way(path, roots) {
                if let (Some(root), Some(text)) = (roots.iter().find(|r| link.starts_with(r)), cstring(&text)) {
                    chain_steps(&mut steps, root, &link, || Kind::Link(text.clone()));
                }
            }
            if !roots.iter().any(|r| place.real.starts_with(r)) {
                continue;
            }
            match wanted.get_mut(&place.real) {
                Some(have) => have.write |= write,
                None => {
                    wanted.insert(place.real.clone(), place);
                }
            }
        }
        // outermost first; a place inside one that is bound with the same right (or more) is seen through it
        let mut order: Vec<&Place> = wanted.values().collect();
        order.sort_by_key(|p| (p.real.components().count(), p.real.clone()));
        let mut kept: Vec<&Place> = vec![];
        for p in order {
            if !kept.iter().any(|k| k.dir && p.real.starts_with(&k.real) && (k.write || !p.write)) {
                kept.push(p);
            }
        }
        let mut binds = vec![];
        for p in kept {
            let Some(root) = roots.iter().find(|r| p.real.starts_with(r)) else { continue };
            // the folders between the root and the place, then the place itself
            chain_steps(&mut steps, root, &p.real, || if p.dir { Kind::Dir } else { Kind::File });
            let Some(target) = cstring(&p.real) else { continue };
            let remount = (!p.write).then(|| libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | kept_flags(&target));
            binds.push(Bind { fd: AtomicI32::new(-1), source: target.clone(), target, dir: p.dir, remount });
        }
        for over in Self::config_overlays(policy) {
            // after the others: they lie outside every root, so nothing is made for them on a tmpfs
            let (Some(source), Some(target)) = (cstring(&over.copy), cstring(&over.target)) else { continue };
            let kept = kept_flags(&source);
            binds.push(Bind { fd: AtomicI32::new(-1), source, target, dir: false, remount: Some(libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY | kept) });
        }
        let steps = steps
            .into_iter()
            .filter_map(|((_, path), kind)| {
                use std::os::unix::fs::PermissionsExt;
                let mode = std::fs::metadata(&path).map_or(0o755, |m| m.permissions().mode() & 0o777);
                cstring(&path).map(|path| Step { path, kind, mode })
            })
            .collect();
        Plan { roots: roots.iter().filter_map(|r| cstring(r)).collect(), steps, binds }
    }

    /// A program in the user namespace sees every file of the real root as owned by nobody, and `ssh` refuses a configuration
    /// file it includes unless root or the user owns it: `/etc/ssh/ssh_config.d/*.conf` (a link into `/usr/lib/systemd` on a
    /// system with systemd's ssh proxy) would end every ssh run with "Bad owner or permissions". Where the policy reads the
    /// system `ssh_config`, a copy made by the user (the same text, owned by the user, read only) of each root-owned file of
    /// its `Include` chain goes over the file in the new namespace (see [`super::overlay`]; the copies are made once, named by a
    /// hash of their content, and kept in a private folder). Git and gpg check no owner of a system configuration file (SEC-060).
    fn config_overlays(policy: &Policy) -> Vec<super::overlay::Overlay> {
        let ssh_dir = Path::new("/etc/ssh");
        if !policy.read.iter().any(|r| ssh_dir.join("ssh_config").starts_with(r)) {
            return vec![];
        }
        let Ok(copies) = crate::fsutil::private_temp_root("shale-sshconf") else { return vec![] };
        super::overlay::overlays(ssh_dir, &copies, &super::overlay::Trust::new(0), |p| policy.read.iter().any(|r| p.starts_with(r)))
    }

    /// The places that are bound back, for the tests.
    #[cfg(test)]
    pub fn bound(&self) -> Vec<PathBuf> {
        self.binds.iter().map(|b| PathBuf::from(std::ffi::OsStr::from_bytes(b.target.to_bytes()))).collect()
    }

    /// Make the namespace's tree: a new tmpfs over each root and the binds back. Runs between the fork and the exec,
    /// after `unshare` and the id maps: system calls only, nothing allocated. An error means the program must not
    /// start (a tree that is only partly built hides more, never less, but a root left uncovered would not).
    pub fn apply(&self) -> std::io::Result<()> {
        // SAFETY: only system calls on prepared, NUL-terminated names; the buffer is on the stack
        unsafe {
            // where the program stands now, to stand there again in the new tree (its working directory would else lead round the tmpfs)
            let mut cwd = [0u8; 4096];
            let have_cwd = !libc::getcwd(cwd.as_mut_ptr().cast(), cwd.len()).is_null();
            if libc::mount(std::ptr::null(), c"/".as_ptr(), std::ptr::null(), libc::MS_REC | libc::MS_PRIVATE, std::ptr::null()) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // first the places to bind back are opened, here in the new mount namespace and before any root is covered
            for bind in &self.binds {
                bind.fd.store(libc::open(bind.source.as_ptr(), libc::O_PATH | libc::O_CLOEXEC), Ordering::Relaxed);
            }
            for root in &self.roots {
                if libc::mount(c"tmpfs".as_ptr(), root.as_ptr(), c"tmpfs".as_ptr(), libc::MS_NOSUID | libc::MS_NODEV, c"mode=0755,size=1m,nr_inodes=4096".as_ptr().cast()) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            for step in &self.steps {
                match &step.kind {
                    Kind::Dir => {
                        libc::mkdir(step.path.as_ptr(), step.mode | 0o700);
                    }
                    Kind::File => {
                        let fd = libc::open(step.path.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600);
                        if fd >= 0 {
                            libc::close(fd);
                        }
                    }
                    Kind::Link(text) => {
                        libc::symlink(text.as_ptr(), step.path.as_ptr());
                    }
                }
            }
            for bind in &self.binds {
                let flags = libc::MS_BIND | if bind.dir { libc::MS_REC } else { 0 };
                let fd = bind.fd.load(Ordering::Relaxed);
                if fd < 0 {
                    continue;
                }
                // `/proc/self/fd/<fd>`, written into a buffer on the stack
                let mut source = [0u8; 32];
                source[..14].copy_from_slice(b"/proc/self/fd/");
                let (mut digits, mut count, mut n) = ([0u8; 12], 0, fd.unsigned_abs());
                loop {
                    digits[count] = b'0' + (n % 10) as u8;
                    count += 1;
                    n /= 10;
                    if n == 0 {
                        break;
                    }
                }
                for i in 0..count {
                    source[14 + i] = digits[count - 1 - i];
                }
                // a bind that fails leaves its place hidden: more is hidden, never less
                if libc::mount(source.as_ptr().cast(), bind.target.as_ptr(), std::ptr::null(), flags, std::ptr::null()) == 0 {
                    if let Some(flags) = bind.remount {
                        libc::mount(std::ptr::null(), bind.target.as_ptr(), std::ptr::null(), flags, std::ptr::null());
                    }
                }
            }
            if !have_cwd || libc::chdir(cwd.as_ptr().cast()) != 0 {
                libc::chdir(c"/".as_ptr());
            }
        }
        Ok(())
    }
}

// === test hook ===
/// The extra roots of the tests. Not a thing of a release build: the lines below are compiled in test builds only, and a
/// scan in the tests keeps it so.
#[cfg(not(test))]
fn test_roots() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(test)]
fn test_roots() -> Vec<PathBuf> {
    test_hook::roots()
}

#[cfg(test)]
pub use test_hook::{hide_in_tests, HiddenInTests};

#[cfg(test)]
mod test_hook {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    static TEST_HIDDEN: Mutex<Vec<(u64, PathBuf)>> = Mutex::new(Vec::new());
    static TEST_HIDDEN_ID: AtomicU64 = AtomicU64::new(0);

    /// The permission of [`hide_in_tests`]; dropping it takes back exactly that folder.
    #[must_use = "the folder is hidden only while the guard lives"]
    pub struct HiddenInTests(u64);

    impl Drop for HiddenInTests {
        fn drop(&mut self) {
            TEST_HIDDEN.lock().unwrap_or_else(|e| e.into_inner()).retain(|(id, _)| *id != self.0);
        }
    }

    /// Make `dir` a hidden root too for the policies armed from now on, until the guard is dropped (a test cannot make
    /// `/run/dbus`; it puts stand-in sockets in a folder of its own and hides that).
    pub fn hide_in_tests(dir: &Path) -> HiddenInTests {
        let id = TEST_HIDDEN_ID.fetch_add(1, Ordering::SeqCst);
        TEST_HIDDEN.lock().unwrap_or_else(|e| e.into_inner()).push((id, dir.to_path_buf()));
        HiddenInTests(id)
    }

    pub fn roots() -> Vec<PathBuf> {
        TEST_HIDDEN.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(_, d)| d.clone()).collect()
    }
}

#[cfg(test)]
#[path = "hide_tests.rs"]
mod tests;
