//! The command line of the Windows trampoline (SEC-060, ADR-0055): `shale --confine-exec [--write <folder>]…
//! [--memory <bytes>] [--cpu <seconds>] -- <program> <arguments…>` for the low integrity level, and
//! `shale --confine-exec --appcontainer [--net] [--grant <kind> <path>]… [--profile <name>] [--keep <folder>]… [--memory <bytes>] [--cpu <seconds>] --
//! <program> <arguments…>` for the AppContainer (ADR-0055, SEC-B14: the permissions the container's SID gets, the folders
//! whose permission stays (EXT-068), and whether it has the network). `std::process::Command` cannot start a program
//! with a token of its own, so [`crate::program::confined`] starts Shale again with these arguments and the
//! trampoline lowers its own token before it starts the program (`sandbox/windows.rs`). Pure text and paths, so
//! every system tests the encoding; only Windows uses it outside the tests.

use super::appcontainer::{self, Grant};
use super::Policy;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The first argument of a trampoline start.
pub const FLAG: &str = "--confine-exec";

/// What the trampoline is told about the policy: the folders it may write in and the limits that a job object keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spec {
    pub write: Vec<PathBuf>,
    /// run in the AppContainer (and not at the low integrity level)
    pub appcontainer: bool,
    /// neither the container nor the low integrity level: only the job object (its limits, and the end of what the program leaves
    /// behind). For a program that cannot start in them (the program of the msys shell, see `appcontainer::msys_program`)
    pub job_only: bool,
    /// the AppContainer profile to run in (`Shale.Addon.<id>` for an extension helper, EXT-078); empty means Shale's shared one
    pub profile: String,
    /// the AppContainer has the `internetClient` capability
    pub network: bool,
    /// the AppContainer has the `privateNetworkClientServer` capability (a server of the local network)
    pub private_network: bool,
    /// the permissions the AppContainer's SID gets for the run
    pub grants: Vec<Grant>,
    /// the folders whose permission for the AppContainer's SID stays after the run: the trampoline checks it is there at
    /// each start and puts it back when it is missing (`Policy::kept`, EXT-068)
    pub keep: Vec<PathBuf>,
    /// the memory one process may commit, in bytes
    pub memory: Option<u64>,
    /// the CPU seconds all processes of the job may use up
    pub cpu_secs: Option<u64>,
}

/// A decoded trampoline start: the program and its arguments.
#[derive(Debug, PartialEq, Eq)]
pub struct Invocation {
    pub spec: Spec,
    pub program: OsString,
    pub args: Vec<OsString>,
}

/// Whether the trampoline may label the write folders `write` low: only a folder below `temp` (not `temp` itself),
/// by canonical paths, so a `..`, a link out of `temp` or a sibling of it does not pass. The label stays and lets every
/// process of low integrity write there (a browser's renderer, say), so a folder of the person's (the vault, the
/// keys, a TeX tree) never gets it. A folder that does not exist yet counts by its nearest existing parent.
pub fn labels_allowed(write: &[PathBuf], temp: &Path) -> bool {
    write.iter().all(|w| below_strictly(w, temp))
}

/// Whether `path` lies below `temp` and is not `temp` itself, by canonical paths (see [`labels_allowed`]).
pub fn below_strictly(path: &Path, temp: &Path) -> bool {
    let Ok(temp) = temp.canonicalize() else { return false };
    let temp = crate::fsutil::plain_path(temp);
    resolve(path).is_some_and(|r| r != temp && r.starts_with(&temp))
}

/// `path` as the system sees it: canonical, or its nearest existing parent canonical with the rest after it. `None`
/// for a path whose rest holds a `..` (or a root or empty path with nothing to resolve).
pub fn resolve(path: &Path) -> Option<PathBuf> {
    let (mut rest, mut cur) = (Vec::new(), path.to_path_buf());
    loop {
        if let Ok(real) = cur.canonicalize() {
            let mut out = crate::fsutil::plain_path(real);
            out.extend(rest.iter().rev());
            return Some(out);
        }
        rest.push(cur.file_name()?.to_owned());
        cur = cur.parent()?.to_path_buf();
    }
}

/// The write paths of a policy that mean something on Windows: the `/dev/null` pseudo device that the Linux and macOS
/// policies list (it is `C:\dev\null` there, which is no temporary folder and would keep every program unconfined)
/// and every path that is not absolute on this system are dropped.
pub fn windows_writes(write: &[PathBuf]) -> Vec<PathBuf> {
    write.iter().filter(|w| w.as_path() != Path::new("/dev/null") && w.is_absolute()).cloned().collect()
}

/// The arguments for `policy` up to and including the `--` (the program follows, then the caller's arguments).
/// `read` and `network` have no part in it: low integrity confines neither. A write path that is no Windows path
/// (`/dev/null`) is left out.
pub fn encode(policy: &Policy) -> Vec<OsString> {
    let mut args = vec![OsString::from(FLAG)];
    for w in windows_writes(&policy.write) {
        args.extend([OsString::from("--write"), w.into_os_string()]);
    }
    args.extend(limits(policy));
    args.push("--".into());
    args
}

/// The arguments for an AppContainer start of `policy` with the permissions `grants` and the capabilities that the
/// policy's network needs, up to and including the `--`.
pub fn encode_appcontainer(policy: &Policy, grants: &[Grant]) -> Vec<OsString> {
    let mut args = vec![OsString::from(FLAG), "--appcontainer".into()];
    // an extension helper runs in a profile of its own (EXT-078); the shared one is the default and needs no argument
    if let Ok(profile) = appcontainer::profile_of(policy) {
        if profile != appcontainer::PROFILE {
            args.extend([OsString::from("--profile"), profile.into()]);
        }
    }
    for c in appcontainer::capabilities(policy) {
        args.push(
            match c {
                appcontainer::Capability::InternetClient => "--net",
                appcontainer::Capability::PrivateNetworkClientServer => "--private-net",
            }
            .into(),
        );
    }
    for g in grants {
        args.extend([OsString::from("--grant"), g.kind().into(), g.path.clone().into_os_string()]);
    }
    for k in appcontainer::kept_of(policy) {
        args.extend([OsString::from("--keep"), k.into_os_string()]);
    }
    args.extend(limits(policy));
    args.push("--".into());
    args
}

/// The arguments for a start of `policy` in the job object alone (no container, no low integrity level, no label), up to and
/// including the `--`.
pub fn encode_job_only(policy: &Policy) -> Vec<OsString> {
    let mut args = vec![OsString::from(FLAG), "--job-only".into()];
    args.extend(limits(policy));
    args.push("--".into());
    args
}

/// The job object's limits of the budget.
fn limits(policy: &Policy) -> Vec<OsString> {
    let mut args = vec![];
    if let Some(n) = policy.budget.address_space {
        args.extend([OsString::from("--memory"), n.to_string().into()]);
    }
    if let Some(n) = policy.budget.cpu_secs {
        args.extend([OsString::from("--cpu"), n.to_string().into()]);
    }
    args
}

/// `None` when `args` (the arguments after the program name) is no trampoline start; else the start, or what is wrong with it.
pub fn decode(args: &[OsString]) -> Option<Result<Invocation, String>> {
    if args.first().map(OsString::as_os_str) != Some(OsStr::new(FLAG)) {
        return None;
    }
    Some(parse(&args[1..]))
}

fn parse(args: &[OsString]) -> Result<Invocation, String> {
    let mut spec = Spec::default();
    let mut i = 0;
    while i < args.len() {
        let opt = args[i].to_str().unwrap_or("");
        if opt == "--" {
            let program = args.get(i + 1).ok_or("no program after --")?;
            return Ok(Invocation { spec, program: program.clone(), args: args[i + 2..].to_vec() });
        }
        match opt {
            "--appcontainer" => {
                spec.appcontainer = true;
                i += 1;
                continue;
            }
            "--job-only" => {
                spec.job_only = true;
                i += 1;
                continue;
            }
            "--private-net" => {
                spec.private_network = true;
                i += 1;
                continue;
            }
            "--net" => {
                spec.network = true;
                i += 1;
                continue;
            }
            "--grant" => {
                let kind = args.get(i + 1).and_then(|k| k.to_str()).ok_or("--grant has no kind")?;
                let path = args.get(i + 2).ok_or("--grant has no path")?;
                spec.grants.push(Grant::from_kind(kind, PathBuf::from(path)).ok_or_else(|| format!("unknown kind of grant {kind}"))?);
                i += 3;
                continue;
            }
            _ => {}
        }
        let value = args.get(i + 1).ok_or_else(|| format!("{opt} has no value"))?;
        let number = || value.to_str().and_then(|v| v.parse::<u64>().ok()).ok_or_else(|| format!("{opt} needs a number"));
        match opt {
            "--write" => spec.write.push(PathBuf::from(value)),
            "--keep" => spec.keep.push(PathBuf::from(value)),
            "--profile" => spec.profile = value.to_str().ok_or("--profile needs a name")?.to_string(),
            "--memory" => spec.memory = Some(number()?),
            "--cpu" => spec.cpu_secs = Some(number()?),
            _ => return Err(format!("unknown option {}", args[i].to_string_lossy())),
        }
        i += 2;
    }
    Err("no -- before the program".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox::Budget;

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    // spec: SEC-060
    #[test]
    fn sec_060_the_trampoline_arguments_round_trip_a_policy_a_program_and_awkward_arguments() {
        let dir = test_dir::TestDir::new("trampoline-args");
        let (a, b) = (dir.join("with space"), dir.join("quote und ümlaut ö"));
        let policy = Policy { write: vec![a.clone(), b.clone()], budget: Budget { cpu_secs: Some(20), address_space: Some(1 << 30), file_size: Some(5) }, ..Policy::default() };
        let mut args = encode(&policy);
        let awkward = ["plain", "two words", "say \"hi\"", "back\\slash\\", "--write", "--", "", "ünï 日本", "a=b"];
        args.push("prog name".into());
        args.extend(awkward.iter().map(OsString::from));
        let got = decode(&args).expect("a trampoline start").expect("valid");
        assert_eq!(got.spec, Spec { write: vec![a, b], memory: Some(1 << 30), cpu_secs: Some(20), ..Spec::default() });
        assert_eq!(got.program, OsString::from("prog name"));
        assert_eq!(got.args, os(&awkward), "the caller's arguments come through untouched, also those that look like options");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_the_dev_null_device_and_relative_paths_are_no_write_folders_on_windows() {
        let dir = test_dir::TestDir::new("trampoline-devnull");
        let (temp, work, other) = (dir.join("temp"), dir.join("temp").join("work"), dir.join("other"));
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let null = PathBuf::from("/dev/null");
        assert_eq!(windows_writes(&[work.clone(), null.clone(), PathBuf::from("relative"), PathBuf::new()]), vec![work.clone()]);
        assert!(labels_allowed(&windows_writes(&[work.clone(), null.clone()]), &temp), "/dev/null does not make a temporary folder fail");
        assert!(!labels_allowed(&windows_writes(&[work.clone(), null.clone(), other.clone()]), &temp), "a folder outside temp still fails");
        let policy = Policy { write: vec![null, work.clone()], ..Policy::default() };
        let args = encode(&policy);
        assert!(!args.iter().any(|a| a == "/dev/null"), "the trampoline is not given /dev/null: {args:?}");
        assert_eq!(args, os(&[FLAG, "--write", &work.to_string_lossy(), "--"]));
    }

    // spec: SEC-060
    #[test]
    fn sec_060_only_folders_below_the_temporary_folder_may_get_the_permanent_low_label() {
        let dir = test_dir::TestDir::new("trampoline-labels");
        let (temp, sibling) = (dir.join("temp"), dir.join("temp-sibling"));
        std::fs::create_dir_all(temp.join("work")).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        let ok = |w: &[PathBuf]| labels_allowed(w, &temp);
        assert!(ok(&[temp.join("work")]), "a subfolder passes");
        assert!(ok(&[temp.join("work"), temp.join("not").join("there").join("yet")]), "a folder to be made below temp passes");
        assert!(ok(&[]), "no write folder, nothing to label");
        assert!(!ok(std::slice::from_ref(&temp)), "temp itself fails");
        assert!(!ok(std::slice::from_ref(&sibling)) && !ok(&[temp.join("work"), sibling.clone()]), "a sibling fails, and one bad folder fails all");
        assert!(!ok(&[temp.join("work").join("..").join("..").join("temp-sibling")]), "a `..` out of temp fails");
        assert!(!ok(&[temp.join("work").join("..")]) && !ok(&[temp.join("gone").join("..").join("..")]), "`..` is not resolved by text");
        assert!(!ok(&[PathBuf::from("relative")]) && !ok(&[PathBuf::new()]), "a relative or empty path fails");
        assert!(!labels_allowed(&[temp.join("work")], &dir.join("no-such-temp")), "a temp that cannot be resolved fails");
        // a link out of temp (making one needs a right on Windows; the Unix test is enough for the rule)
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&sibling, temp.join("link")).unwrap();
            assert!(!ok(&[temp.join("link")]) && !ok(&[temp.join("link").join("new")]), "a link out of temp fails, also for a folder below it");
        }
    }

    // spec: EXT-068
    #[test]
    fn ext_068_a_kept_folder_goes_to_the_trampoline_as_keep_and_not_as_a_grant_and_comes_back_the_same() {
        let dir = test_dir::TestDir::new("trampoline-keep");
        let data = dir.join("data").join("shale").join("addons").join("mail");
        let bin = dir.join("bin");
        let policy = Policy { read: vec![data.clone()], write: vec![PathBuf::from("/dev/null"), data.clone()], kept: vec![data.clone()], network: true, ports: vec![443], ..Policy::default() };
        let grants = [Grant { path: bin.clone(), write: false, tree: true }];
        let mut args = encode_appcontainer(&policy, &grants);
        assert!(args.windows(2).any(|w| w[0] == "--keep" && w[1] == data.as_os_str()), "{args:?}");
        assert!(!args.windows(3).any(|w| w[0] == "--grant" && w[2] == data.as_os_str()), "a kept folder is no permission of the run: {args:?}");
        args.push("helper.exe".into());
        let got = decode(&args).expect("a trampoline start").expect("valid");
        assert_eq!(got.spec.keep, vec![data], "the folder comes through");
        assert_eq!(got.spec.grants, grants.to_vec());
        assert!(got.spec.appcontainer && got.spec.network);
        // a write folder that is not kept is not passed on, and the option needs its value
        let plain = Policy { write: vec![dir.join("w")], ..Policy::default() };
        assert!(decode(&encode_appcontainer(&plain, &[]).into_iter().chain([OsString::from("p")]).collect::<Vec<_>>()).unwrap().unwrap().spec.keep.is_empty());
        assert!(decode(&os(&[FLAG, "--appcontainer", "--keep"])).expect("a trampoline start").is_err());
    }

    // spec: EXT-078
    #[test]
    fn ext_078_an_extension_helper_goes_to_the_trampoline_with_its_own_profile_and_others_without_one() {
        let dir = test_dir::TestDir::new("trampoline-profile");
        let data = dir.join("data").join("shale").join("addons").join("mail");
        let policy = Policy { read: vec![data.clone()], write: vec![data.clone()], kept: vec![data.clone()], ..Policy::default() };
        let mut args = encode_appcontainer(&policy, &[]);
        assert!(args.windows(2).any(|w| w[0] == "--profile" && w[1] == "Shale.Addon.mail"), "{args:?}");
        args.push("helper.exe".into());
        let got = decode(&args).expect("a trampoline start").expect("valid");
        assert_eq!(got.spec.profile, "Shale.Addon.mail");
        assert_eq!(appcontainer::check_profile(&got.spec.profile, &got.spec.keep), Ok("Shale.Addon.mail".to_string()));
        // any other confined program has no argument and so the shared profile
        let plain = encode_appcontainer(&Policy::default(), &[]);
        assert!(!plain.iter().any(|a| a == "--profile"), "{plain:?}");
        let got = decode(&plain.into_iter().chain([OsString::from("p")]).collect::<Vec<_>>()).unwrap().unwrap();
        assert_eq!(appcontainer::check_profile(&got.spec.profile, &got.spec.keep), Ok(appcontainer::PROFILE.to_string()));
        assert!(decode(&os(&[FLAG, "--appcontainer", "--profile"])).expect("a trampoline start").is_err(), "the option needs its value");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_policy_without_folders_or_limits_encodes_to_the_bare_flag_and_a_bad_start_is_an_error() {
        assert_eq!(encode(&Policy::default()), os(&[FLAG, "--"]));
        assert!(decode(&os(&["--other"])).is_none() && decode(&[]).is_none(), "any other start is not the trampoline");
        for bad in [vec![FLAG], vec![FLAG, "--"], vec![FLAG, "--write"], vec![FLAG, "--cpu", "x", "--", "p"], vec![FLAG, "--memory", "-1", "--", "p"], vec![FLAG, "--nope", "1", "--", "p"], vec![FLAG, "--write", "w", "p"]] {
            assert!(decode(&os(&bad)).expect("a trampoline start").is_err(), "{bad:?}");
        }
    }
}
