//! Finding the external programs Shale can use (BUILD-018): ffmpeg (MEDIA-010) and pandoc
//! (IMP-036). A window program often has a shorter `PATH` than a shell (macOS apps get none of
//! the shell's), so after `PATH` the usual places are searched too.

use crate::sandbox::{self, Policy};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

mod brokered;
pub use brokered::bases as socket_bases;
/// The mark of a brokered command on Windows, which the trampoline takes out of the program's environment (#1250).
#[cfg(windows)]
pub use brokered::RUN_VAR as BROKER_RUN_VAR;

/// Why a program is started without a [`Policy`] (SEC-060): the start names its reason, and a test keeps a
/// program from being started without one (no file may say `NotYetConfined`: every start has a policy or a reason).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// the opener of the system (`xdg-open`, `open`, the file manager): it hands a file or an address to the person's own programs
    // a Windows test build starts no opener program (it uses `ShellExecuteW`, and a test records instead)
    #[cfg(not(all(windows, test)))]
    OpensForTheUser,
    /// Shale replaces or starts itself again (the updater, the relaunch)
    InstallsShale,
    /// a message program of the desktop (`zenity`, `kdialog`, `xmessage`, `osascript`) that shows one text at the end of the program, when the window could not open (BUILD-080): it reads no file and gets the text as an argument
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    ShowsMessage,
    /// a second Shale that a `--keys` script of the UI tests starts (`shale mcp`, DEV-104): our own binary, in the fence of the test run
    ScriptSecondProcess,
    /// a tool of the person's own that needs their home and their keys (`ssh-keygen`, `ssh-add`, `secret-tool`, the host key probe)
    UsersOwnTool,
    /// a setting of the system (`reg`, `xcode-select`, `taskkill`)
    SystemSetting,
    /// the benchmark harness (`shale bench`, BUILD-038), developer tooling that runs `git` on its own scratch repositories
    #[cfg(feature = "bench")]
    DevTool,
    /// the program of the trampoline (Windows: `sandbox/windows.rs`, which has lowered its own token before it starts it; Linux: `sandbox/confine_exec.rs`, a fresh image of Shale that has confined itself first): the confinement is the trampoline's
    #[cfg(any(windows, target_os = "linux"))]
    InsideTrampoline,
    /// a test's stand-in or probe
    #[cfg(test)]
    TestOnly,
}

/// A command for the external program `program` that runs inside the sandbox of `policy` (SEC-060): the files and
/// the network it may use, a budget and a clean environment where the policy says so. Where the system cannot
/// confine it (SEC-061), the program runs as it is and the first such start of a session raises a notice; where the
/// system's sandbox is there but cannot take the policy (macOS), the program does not run and a notice says why.
/// Every start of an external program in Shale's own code is made with this or with [`unconfined`] and not
/// with `Command::new`; `tests/confined_programs.rs` and `tests/no_console_window.rs` check it. On Windows
/// a program with a window (the release build is of the "windows" subsystem, BUILD-042) that starts a console
/// program gets a console window flashing up for each run unless `CREATE_NO_WINDOW` is set (BUILD-043),
/// which both do.
pub fn confined(program: impl AsRef<OsStr>, policy: &Policy) -> Command {
    let launch = sandbox::launch(program.as_ref(), policy);
    let mut cmd = Command::new(&launch.program);
    cmd.args(&launch.args);
    hide_console(&mut cmd);
    let armed = sandbox::arm(&mut cmd, policy, launch.wrapped);
    if let Some(why) = sandbox::refused_start(program.as_ref(), policy) {
        sandbox::notice::session().refused_start(program.as_ref(), &why);
    } else if !armed {
        sandbox::notice::session().unconfined_start(program.as_ref(), &sandbox::unconfined_reason(policy));
    } else if sandbox::sockets_reachable(policy) {
        sandbox::notice::session().sockets_reachable_start(program.as_ref(), sandbox::HIDING_MISSING);
    }
    cmd
}

/// What a confined program that needs the network may reach (SEC-067, SEC-071, ADR-0065): the connection broker of its run is
/// given this and nothing else.
#[derive(Clone, Debug)]
pub struct Link {
    /// who asks, for the connection log (the connector or the program)
    pub who: String,
    /// the hosts and ports the run may connect to, with the rules of the grant (own server, public only)
    pub grant: crate::grant::Grant,
    /// the system's proxy for the run, which the broker alone talks to and keeps the credentials of (ADR-0065 5.9)
    pub proxy: Option<ProxyLink>,
    /// the most bytes the run may move, both ways
    pub budget: u64,
}

/// The upstream proxy of a [`Link`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyLink {
    pub host: String,
    pub port: u16,
    /// the value of a `Proxy-Authorization` header (`Basic …`), when the proxy's address carries a login
    pub authorization: Option<String>,
}

impl Link {
    /// A link for `who` with the default byte budget (2 GiB) and no proxy.
    pub fn new(who: impl Into<String>, grant: crate::grant::Grant) -> Link {
        Link { who: who.into(), grant, proxy: None, budget: crate::netlimits::RUN_BUDGET }
    }
}

/// [`confined`] for a program that needs the network (SEC-067, SEC-071): the program gets **no network and no resolver**; Shale
/// starts the connection broker of this run (confined itself, `shale --broker`), which resolves, checks every connection against
/// `link` and splices the bytes. The command is given back with the endpoint of the broker (a socket path) for the caller to put
/// into the program's proxy setting (`socks5h://localhost/<path>`). Keep the command until the program has ended: the broker ends
/// with it. If the broker cannot start the error says why and the program does not run: there is no fallback to the network
/// (ADR-0065 5.6). Windows has the same broker (#1250).
pub fn confined_net(program: impl AsRef<OsStr>, policy: &Policy, link: &Link) -> Result<(Command, PathBuf), String> {
    let exe = std::env::current_exe().map_err(|e| format!("the connection broker cannot be started: Shale's own program is not found ({e})"))?;
    confined_net_with(&exe, program, policy, link)
}

/// [`confined_net`] with the program of the broker given (a test points it at a file that is not there).
pub fn confined_net_with(broker_exe: &Path, program: impl AsRef<OsStr>, policy: &Policy, link: &Link) -> Result<(Command, PathBuf), String> {
    let run = brokered::start_with(broker_exe, link)?;
    let mut cmd = confined(program, &sandbox::policies::broker::through(policy, &run.endpoint));
    // the sandbox sees no proxy variable: the system's proxy is the broker's business
    for name in sandbox::curl::PROXY_VARS.iter().chain(&["HTTP_PROXY", "GIT_PROXY_COMMAND"]) {
        cmd.env_remove(name);
    }
    brokered::attach(&mut cmd, &run);
    let endpoint = run.endpoint.clone();
    Ok((cmd, endpoint))
}

/// A command for `program` that runs with all the rights of the person, for the reason `why` (SEC-060). Like
/// [`confined`], it hides the console window on Windows (BUILD-043).
pub fn unconfined(program: impl AsRef<OsStr>, why: Why) -> Command {
    tracing::trace!(?why, "a program is started without a sandbox");
    let mut cmd = Command::new(program);
    hide_console(&mut cmd);
    cmd
}

#[cfg(windows)]
fn hide_console(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_: &mut Command) {}

/// The one exception to [`command`] (BUILD-043): a command that starts Shale itself again after
/// an update, or after a crash (the crash window and "Start again", CRASH-005, CRASH-007). The new Shale is a program with a window of its own and no console to hide (a debug
/// build keeps the console it is started with, BUILD-042); on macOS the program is `open`.
pub fn relaunch_command(program: impl AsRef<OsStr>) -> Command {
    Command::new(program)
}

/// Start `cmd`. A program file that was written a moment ago can be "text file busy" (Unix
/// `ETXTBSY`) while another thread's `fork` still holds it open for writing, which test stand-ins
/// (pretend gpg, lualatex, ffprobe) run into under load; that passes within milliseconds, so it
/// is tried again for a short while (#232, #316). Every start of an external program goes through
/// here.
pub fn spawn(cmd: &mut Command) -> std::io::Result<Child> {
    // Windows: the run of a brokered command ends with the process it starts (`brokered::end_with`, #1250)
    #[cfg(windows)]
    if let Some(run) = brokered::run_of(cmd).map_err(std::io::Error::other)? {
        let mut child = cmd.spawn()?;
        if let Err(why) = brokered::end_with(&run, &child) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::other(why));
        }
        return Ok(child);
    }
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if tries < 100 && is_busy(&e) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            r => return r,
        }
    }
}

#[cfg(unix)]
fn is_busy(e: &std::io::Error) -> bool {
    e.raw_os_error() == Some(libc::ETXTBSY)
}

#[cfg(not(unix))]
fn is_busy(_: &std::io::Error) -> bool {
    false
}

/// Where programs of the user's are often installed but a window program's `PATH` lacks them.
const USUAL_DIRS: [&str; 3] = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"];

/// The folders searched for a program: `PATH`, the usual places, then `extra` (the places of one
/// program, such as the Windows install folders of pandoc).
pub fn search_dirs(extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    dirs.extend(USUAL_DIRS.iter().map(PathBuf::from));
    dirs.extend(extra.iter().cloned());
    dirs
}

/// `path` (a `PATH` value) without its empty and relative entries: such an entry means the current folder, which for a
/// program that runs in a vault is a folder of data from outside (SEC-083). The order of the rest stays.
pub fn clean_path(path: &OsStr) -> std::ffi::OsString {
    let kept: Vec<PathBuf> = std::env::split_paths(path).filter(|d| d.is_absolute()).collect();
    std::env::join_paths(kept).unwrap_or_default()
}

/// The first file called `name` (with `.exe` on Windows) in `dirs`. An empty or relative folder
/// (a `PATH` entry such as `` or `.`) is skipped: it would mean the current folder (SEC-049).
pub fn find_in(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    dirs.iter().filter(|d| d.is_absolute()).map(|d| d.join(&file)).find(|p| p.is_file())
}

/// The program `chosen` by the user when it is a file, else the first `name` found in `dirs`.
/// A `chosen` path that is no file finds nothing (it is not silently replaced by another program).
pub fn locate_chosen(chosen: &str, name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    let chosen = chosen.trim();
    if chosen.is_empty() {
        return find_in(name, dirs);
    }
    let p = Path::new(chosen);
    p.is_file().then(|| p.to_path_buf())
}

/// What a test sees of a start made by [`confined`]: the program that runs and its arguments, whether or not the system
/// wrapped it. Linux and Windows start Shale itself (`--confine-exec [options] -- <program> <arguments…>`), macOS starts
/// `sandbox-exec -p <profile> <program> <arguments…>`, and a system without a sandbox (or a start that is unconfined)
/// runs the program as it is.
#[cfg(test)]
pub fn real_program_and_args(cmd: &Command) -> (std::ffi::OsString, Vec<std::ffi::OsString>) {
    use std::ffi::OsString;
    let args: Vec<OsString> = cmd.get_args().map(OsString::from).collect();
    let program = cmd.get_program().to_os_string();
    if args.first().map(OsString::as_os_str) == Some(OsStr::new("--confine-exec")) {
        if let Some(dashes) = args.iter().position(|a| a == "--") {
            if let Some(real) = args.get(dashes + 1) {
                return (real.clone(), args[dashes + 2..].to_vec());
            }
        }
    }
    #[cfg(target_os = "macos")]
    if args.first().map(OsString::as_os_str) == Some(OsStr::new("-p")) && program.to_str().is_some_and(|p| p.ends_with("sandbox-exec")) && args.len() >= 3 {
        return (args[2].clone(), args[3..].to_vec());
    }
    (program, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> test_dir::TestDir {
        test_dir::TestDir::new(&format!("program-{tag}"))
    }

    // spec: SEC-083
    #[test]
    fn sec_083_clean_path_drops_empty_and_relative_entries_and_keeps_the_order() {
        let d = temp("clean-path");
        let (a, b) = (d.join("a"), d.join("b"));
        let dirty = std::env::join_paths([a.clone(), PathBuf::from("bin"), b.clone()]).unwrap();
        assert_eq!(std::env::split_paths(&clean_path(&dirty)).collect::<Vec<_>>(), vec![a.clone(), b.clone()]);
        // an empty entry means the current folder
        let sep = if cfg!(windows) { ";" } else { ":" };
        let mut with_empty = a.clone().into_os_string();
        with_empty.push(format!("{sep}{sep}."));
        with_empty.push(sep);
        with_empty.push(b.as_os_str());
        assert_eq!(std::env::split_paths(&clean_path(&with_empty)).collect::<Vec<_>>(), vec![a, b]);
        assert!(clean_path(OsStr::new("")).is_empty());
    }

    // spec: SEC-049
    #[cfg(unix)]
    #[test]
    fn sec_049_an_empty_or_relative_folder_is_not_searched() {
        let d = temp("relative-path");
        let here = std::env::current_dir().unwrap();
        // a file in a relative folder is not found, one in an absolute folder is
        let rel = d.strip_prefix(&here).map(Path::to_path_buf).unwrap_or_else(|_| PathBuf::from("."));
        std::fs::write(d.join("sec049tool"), "x").unwrap();
        assert_eq!(find_in("sec049tool", &[PathBuf::new(), PathBuf::from("."), rel]), None);
        assert_eq!(find_in("sec049tool", &[PathBuf::new(), d.to_path_buf()]), Some(d.join("sec049tool")));
    }

    // spec: IMP-036
    #[test]
    fn the_search_looks_in_path_then_the_usual_places_then_the_extra_ones() {
        let dirs = search_dirs(&[PathBuf::from("/extra/place")]);
        let at = |p: &str| dirs.iter().position(|d| d == Path::new(p));
        assert!(at("/usr/bin") < at("/extra/place") && at("/extra/place").is_some());
        assert!(at("/opt/homebrew/bin").is_some() && at("/usr/local/bin").is_some());
        if let Some(first) = std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).next()) {
            assert_eq!(dirs[0], first, "PATH comes first");
        }
    }

    // spec: IMP-036
    #[test]
    fn a_program_is_found_in_a_folder_or_by_its_chosen_path() {
        let dir = temp("find");
        let name = if cfg!(windows) { "tool.exe" } else { "tool" };
        assert_eq!(find_in("tool", &[dir.to_path_buf()]), None);
        crate::fsutil::create_new(&dir.join(name), b"x").unwrap();
        assert_eq!(find_in("tool", &[PathBuf::from("/does/not/exist"), dir.to_path_buf()]), Some(dir.join(name)));
        let dirs = [dir.to_path_buf()];
        assert_eq!(locate_chosen("", "tool", &dirs), Some(dir.join(name)), "empty: search");
        assert_eq!(locate_chosen(&dir.join(name).to_string_lossy(), "tool", &[]), Some(dir.join(name)), "a chosen file is used");
        assert_eq!(locate_chosen(&dir.join("other").to_string_lossy(), "tool", &dirs), None, "a chosen path that is no file is not replaced by the search");
    }
}
