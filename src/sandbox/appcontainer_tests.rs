//! The decisions of the AppContainer backend (SEC-060, SEC-061, ADR-0055 "AppContainer (SEC-B14)"), on folders of a
//! test that stand in for a Windows computer (a temporary folder, the person's profile, the Windows folder). Pure, so
//! Linux runs them; Windows runs the same file and the real thing in `tests/windows_confinement.rs`.

use super::*;
use crate::sandbox::{trampoline, Budget};
use std::ffi::OsString;

/// A made-up computer: its temporary folder, profile folder and system folder.
struct Pc {
    dir: test_dir::TestDir,
    roots: Vec<PathBuf>,
}

impl Pc {
    fn new(tag: &str) -> Pc {
        let dir = test_dir::TestDir::new(tag);
        for d in ["temp/work", "profile/Documents", "profile/AppData/Local/Pandoc", "profile/bin", "windows/System32", "tools/ffmpeg/bin"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let roots = vec![resolve(&dir.join("windows")).expect("the system folder of the test")];
        Pc { dir, roots }
    }

    /// A path of the made-up computer as the decisions spell it (canonical: on Windows the long names, on macOS `/private/var`), so the
    /// expected value of a test is what the code gives and no other spelling of the same place; a test of the spellings is
    /// `sec_060_a_profile_folder_spelt_another_way_...`.
    fn p(&self, rel: &str) -> PathBuf {
        resolve(&self.dir.join(rel)).expect("a path below the folder of the test")
    }

    fn file(&self, rel: &str) -> PathBuf {
        std::fs::write(self.p(rel), b"x").unwrap();
        self.p(rel)
    }

    fn mode(&self, policy: &Policy, program: Option<&Path>, install: &[PathBuf], unavailable: Option<&str>) -> Mode {
        self.mode_where(policy, program, install, unavailable, &count_entries, &|_| true)
    }

    /// [`Pc::mode`] with the count of entries and the test for "the permissions of this file can be changed" given.
    fn mode_where(&self, policy: &Policy, program: Option<&Path>, install: &[PathBuf], unavailable: Option<&str>, entries: &dyn Fn(&Path, usize) -> usize, can_grant: &dyn Fn(&Path) -> bool) -> Mode {
        let (temp, profile) = (self.p("temp"), self.p("profile"));
        let facts = Facts { temp: &temp, profile: Some(&profile), system_roots: &self.roots, exists: &|p| p.exists(), is_dir: &|p| p.is_dir(), program, install, unavailable, entries, can_grant, data_root: None };
        decide(policy, &facts)
    }
}

fn grants(mode: Mode) -> Vec<Grant> {
    let Mode::AppContainer { mut grants, .. } = mode else { panic!("not the AppContainer: {mode:?}") };
    grants.sort_by(|a, b| a.path.cmp(&b.path));
    grants
}

fn low_reason(mode: Mode) -> String {
    let Mode::LowIntegrity { why } = mode else { panic!("not the low integrity level: {mode:?}") };
    why
}

fn grant(path: PathBuf, write: bool, tree: bool) -> Grant {
    Grant { path, write, tree }
}

/// An absolute path of this system for one written like a Unix path (`/c/Users/ann`): on Windows with a drive in front, since a
/// path without one is no absolute path there (`Path::is_absolute`), which the checks of the trampoline ask for.
fn abs(path: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(format!("C:{path}"))
    } else {
        PathBuf::from(path)
    }
}

// spec: SEC-060
#[test]
fn sec_060_a_word_import_gets_the_container_with_its_input_file_its_install_folder_and_its_work_folder_and_no_network() {
    let pc = Pc::new("ac-import");
    let (exe, input, filter) = (pc.file("profile/AppData/Local/Pandoc/pandoc.exe"), pc.file("profile/Documents/a.docx"), pc.file("temp/filter.lua"));
    let install = pc.p("profile/AppData/Local/Pandoc");
    let policy = Policy { read: vec![install.clone(), input.clone(), filter.clone()], write: vec![PathBuf::from("/dev/null"), pc.p("temp/work")], ..Policy::default() };
    let mode = pc.mode(&policy, Some(&exe), std::slice::from_ref(&install), None);
    let Mode::AppContainer { grants: got, capabilities } = mode else { panic!("{mode:?}") };
    assert!(capabilities.is_empty(), "no network, no capability");
    let mut want = vec![grant(pc.p("temp/work"), true, true), grant(install, false, true), grant(input, false, false), grant(filter, false, false)];
    let mut got = got;
    got.sort_by(|a, b| a.path.cmp(&b.path));
    want.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(got, want, "the work folder is written, the install folder is read as a whole, each input is one file, `/dev/null` means nothing here");
    assert!(got.iter().all(|g| g.path != pc.p("profile") && g.path != pc.p("profile/Documents")), "the person's folders get no permission");
}

// spec: SEC-060
#[test]
fn sec_060_a_program_in_a_system_folder_needs_no_permission_for_its_own_files_and_a_missing_input_is_left_out() {
    let pc = Pc::new("ac-system");
    let exe = pc.file("windows/System32/tar.exe");
    let archive = pc.file("temp/x.tar");
    let policy = Policy { read: vec![pc.p("windows/System32"), archive.clone(), pc.p("temp/not-there.tar")], write: vec![pc.p("temp/work")], ..Policy::default() };
    assert_eq!(grants(pc.mode(&policy, Some(&exe), &[], None)), vec![grant(pc.p("temp/work"), true, true), grant(archive, false, false)]);
}

// spec: SEC-060
#[test]
fn sec_060_a_player_run_reads_one_file_and_the_install_folder_of_ffmpeg_and_a_folder_inside_a_grant_adds_nothing() {
    let pc = Pc::new("ac-media");
    let exe = pc.file("tools/ffmpeg/bin/ffmpeg.exe");
    let clip = pc.file("profile/Documents/clip.mp4");
    let bin = pc.p("tools/ffmpeg/bin");
    let policy = Policy { read: vec![bin.clone(), pc.p("tools/ffmpeg/bin"), clip.clone()], ..Policy::default() };
    let mut want = vec![grant(clip, false, false), grant(bin.clone(), false, true)];
    want.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(grants(pc.mode(&policy, Some(&exe), &[bin], None)), want);
}

// spec: SEC-060
#[test]
fn sec_060_a_run_with_the_network_gets_internet_client_and_nothing_else_and_a_run_without_gets_no_capability() {
    let pc = Pc::new("ac-network");
    let exe = pc.file("windows/System32/curl.exe");
    let online = Policy { network: true, ports: vec![443], ..Policy::default() };
    assert_eq!(capabilities(&online), vec![Capability::InternetClient]);
    assert_eq!(Capability::InternetClient.sid(), "S-1-15-3-1");
    assert!(matches!(pc.mode(&online, Some(&exe), &[], None), Mode::AppContainer { capabilities, .. } if capabilities == vec![Capability::InternetClient]));
    assert!(capabilities(&Policy::default()).is_empty());
    // a connection to any port includes this computer's own, which a container cannot reach: it stays at the low integrity level
    let any_port = Policy { network: true, ..Policy::default() };
    assert!(low_reason(pc.mode(&any_port, Some(&exe), &[], None)).contains("any port"));
}

// spec: SEC-060
#[test]
fn sec_060_the_network_capability_follows_the_kind_of_the_pinned_address() {
    let pc = Pc::new("ac-target");
    let exe = pc.file("windows/System32/curl.exe");
    let to = |target: Target| Policy { network: true, ports: vec![5232], target, ..Policy::default() };
    // public (and the default): internetClient only
    assert_eq!(Target::default(), Target::Public);
    assert_eq!(capabilities(&to(Target::Public)), vec![Capability::InternetClient]);
    // a server of the local network: privateNetworkClientServer and no internetClient
    assert_eq!(capabilities(&to(Target::Private)), vec![Capability::PrivateNetworkClientServer]);
    assert_eq!(Capability::PrivateNetworkClientServer.sid(), "S-1-15-3-3");
    assert!(matches!(pc.mode(&to(Target::Private), Some(&exe), &[], None), Mode::AppContainer { capabilities, .. } if capabilities == vec![Capability::PrivateNetworkClientServer]));
    // the loopback: no capability reaches it and no exemption is made (it needs administrator rights), so the low integrity level
    let why = low_reason(pc.mode(&to(Target::Loopback), Some(&exe), &[], None));
    assert!(why.contains("on this computer") && why.contains("loopback exemption") && why.contains("administrator"), "{why}");
    // no network: the target means nothing
    for target in [Target::Public, Target::Private, Target::Loopback] {
        assert!(capabilities(&Policy { target, ..Policy::default() }).is_empty(), "{target:?}");
        assert!(matches!(pc.mode(&Policy { target, ..Policy::default() }, Some(&exe), &[], None), Mode::AppContainer { .. }), "{target:?}");
    }
    // the trampoline is told the capability by its own flag, and reads it back
    let args = trampoline::encode_appcontainer(&to(Target::Private), &[]);
    assert!(args.contains(&OsString::from("--private-net")) && !args.contains(&OsString::from("--net")), "{args:?}");
    let mut full = args.clone();
    full.extend(["prog"].map(OsString::from));
    let got = trampoline::decode(&full).unwrap().unwrap();
    assert!(got.spec.private_network && !got.spec.network && got.spec.appcontainer);
    let args = trampoline::encode_appcontainer(&to(Target::Public), &[]);
    assert!(args.contains(&OsString::from("--net")) && !args.contains(&OsString::from("--private-net")), "{args:?}");
}

// spec: SEC-060
#[test]
fn sec_060_a_write_folder_outside_the_temporary_folder_means_no_confinement_whatever_else_is_true() {
    let pc = Pc::new("ac-unconfined");
    let exe = pc.file("windows/System32/tar.exe");
    let policy = Policy { write: vec![pc.p("profile/Documents")], ..Policy::default() };
    for unavailable in [None, Some("no profile")] {
        let Mode::Unconfined { why } = pc.mode(&policy, Some(&exe), &[], unavailable) else { panic!("unconfined") };
        assert!(why.contains("not a temporary folder"), "{why}");
    }
    let temp_itself = Policy { write: vec![pc.p("temp")], ..Policy::default() };
    assert!(matches!(pc.mode(&temp_itself, Some(&exe), &[], None), Mode::Unconfined { .. }), "the temporary folder itself is not a work folder");
    let null_only = Policy { write: vec![PathBuf::from("/dev/null")], ..Policy::default() };
    assert!(matches!(pc.mode(&null_only, Some(&exe), &[], None), Mode::AppContainer { .. }), "`/dev/null` is no write folder on Windows");
}

// spec: SEC-060
#[test]
fn sec_060_what_a_container_cannot_do_stays_at_the_low_integrity_level_and_names_why() {
    let pc = Pc::new("ac-low");
    let exe = pc.file("windows/System32/prog.exe");
    let low = |policy: &Policy, program: Option<&Path>, unavailable: Option<&str>| low_reason(pc.mode(policy, program, &[], unavailable));
    assert!(low(&Policy::default(), None, None).contains("not found"));
    assert!(low(&Policy::default(), Some(&pc.p("windows/System32/install.bat")), None).contains("script"));
    assert!(low(&Policy { desktop: true, ..Policy::default() }, Some(&exe), None).contains("desktop"));
    assert!(low(&Policy { unix_sockets: vec![pc.p("temp")], ..Policy::default() }, Some(&exe), None).contains("daemon"));
    assert!(low(&Policy::default(), Some(&exe), Some("CreateAppContainerProfile: HRESULT 0x80070005")).contains("0x80070005"), "the reason the container is not there is said");
    // the whole vault, a TeX tree: a permission on a folder goes onto every file in it
    let vault = pc.p("profile/Documents");
    assert!(low(&Policy { read: vec![vault], ..Policy::default() }, Some(&exe), None).contains("any number of the person's files"));
    assert!(low(&Policy { read: vec![pc.p("temp")], ..Policy::default() }, Some(&exe), None).contains("any number"), "not the temporary folder itself either");
}

// spec: SEC-060
#[test]
fn sec_060_a_folder_of_shale_below_the_temporary_folder_is_read_as_a_whole_and_a_broad_install_folder_is_not() {
    let pc = Pc::new("ac-tree");
    let exe = pc.file("windows/System32/prog.exe");
    std::fs::create_dir_all(pc.p("temp/run/in")).unwrap();
    let policy = Policy { read: vec![pc.p("temp/run/in")], ..Policy::default() };
    assert_eq!(grants(pc.mode(&policy, Some(&exe), &[], None)), vec![grant(pc.p("temp/run/in"), false, true)]);
    // a program that sits in a folder directly in the profile (`~/bin`): the folder is the install folder, and too broad to give a permission on
    let home_exe = pc.file("profile/bin/tool.exe");
    let reason = low_reason(pc.mode(&Policy::default(), Some(&home_exe), &[], None));
    assert!(reason.contains("too much of the person's"), "{reason}");
    // a program beside the person's own files, in the profile itself
    let profile_exe = pc.file("profile/tool.exe");
    assert!(low_reason(pc.mode(&Policy::default(), Some(&profile_exe), &[], None)).contains("too much"));
}

// spec: SEC-060
// proves: the person's profile folder is told from the folders below it whichever way it is spelt (a `..` stands for the short name, the
// other drive of a junction or the other case): a program in a folder of the person's apps' data is still not given the folder
#[test]
fn sec_060_a_profile_folder_spelt_another_way_than_the_files_below_it_still_keeps_the_persons_folders_out() {
    let pc = Pc::new("ac-profile-spelling");
    let exe = pc.file("profile/AppData/Local/Pandoc/pandoc.exe");
    std::fs::create_dir_all(pc.p("profile/AppData/Local/other")).unwrap();
    let other = pc.file("profile/AppData/Local/other/pandoc.exe");
    let (temp, spelt) = (pc.p("temp"), pc.dir.join("temp").join("..").join("profile"));
    assert_ne!(spelt, pc.p("profile"), "the control: it is another spelling of the same folder");
    let mode = |program: &Path| {
        let facts = Facts {
            temp: &temp,
            profile: Some(&spelt),
            system_roots: &pc.roots,
            exists: &|p| p.exists(),
            is_dir: &|p| p.is_dir(),
            program: Some(program),
            install: &[],
            unavailable: None,
            entries: &count_entries,
            can_grant: &|_| true,
            data_root: None,
        };
        decide(&Policy::default(), &facts)
    };
    assert!(low_reason(mode(&other)).contains("apps' data"), "the folder of the apps' data is refused");
    assert_eq!(grants(mode(&exe)), vec![grant(pc.p("profile/AppData/Local/Pandoc"), false, true)], "and the program's own folder is not");
    assert!(check_grants(&[grant(pc.p("profile/Documents"), false, true)], Some(&spelt)).is_err(), "the trampoline refuses a whole Documents folder as well");
    assert!(check_grants(&[grant(pc.p("profile/AppData/Local/Pandoc"), false, true)], Some(&spelt)).is_ok());
}

// spec: SEC-060
#[test]
fn sec_060_which_folders_are_too_broad_for_a_permission_on_the_whole_folder() {
    let profile = Path::new("/c/Users/ann");
    let profile_abs = abs("/c/Users/ann");
    for broad in ["/", "/c", "/c/Users", "/c/Users/ann", "/c/Users/ann/Documents", "/C/USERS/ANN/Desktop"] {
        assert!(too_broad(Path::new(broad), profile), "{broad}");
    }
    for fine in ["/c/Users/ann/AppData/Local/Pandoc", "/c/tools", "/c/Users/bob", "/c/Users/ann/bin/x/y"] {
        assert!(!too_broad(Path::new(fine), profile), "{fine}");
    }
    assert!(too_broad(Path::new("/c/Users/ann/bin"), profile) && !too_broad(Path::new("/c/Users/ann/bin/x"), profile));
    assert!(under(Path::new("/C/Users/Ann/x"), Path::new("/c/users/ann")) && !under(Path::new("/c/users/anna"), Path::new("/c/users/ann")), "by components, without case");
    let grants = [grant(abs("/c/Users/ann"), false, true)];
    assert!(check_grants(&grants, Some(&profile_abs)).is_err());
    assert!(check_grants(&[grant(PathBuf::from("relative"), false, false)], Some(&profile_abs)).is_err());
    assert!(check_grants(&[grant(abs("/c/Users/ann/Documents/a.docx"), false, false), grant(abs("/c/t/work"), true, true)], Some(&profile_abs)).is_ok());
}

// spec: SEC-060
#[test]
fn sec_060_the_working_directory_is_one_the_container_may_open() {
    let exe = Path::new("/c/Users/ann/bin/tool.exe");
    let grants = [grant(PathBuf::from("/c/temp/work"), true, true), grant(PathBuf::from("/c/Users/ann/a.docx"), false, false)];
    let roots = [PathBuf::from("/c/Windows")];
    let cwd = |c: &str, g: &[Grant]| child_cwd(Path::new(c), g, &roots, exe);
    assert_eq!(cwd("/c/temp/work/sub", &grants), PathBuf::from("/c/temp/work/sub"), "below a permission for a folder");
    assert_eq!(cwd("/c/Windows/System32", &grants), PathBuf::from("/c/Windows/System32"), "in the system's folders");
    assert_eq!(cwd("/c/Users/ann/vault", &grants), PathBuf::from("/c/temp/work"), "the person's own folder is not enterable: the work folder is");
    assert_eq!(cwd("/c/Users/ann/a.docx", &grants), PathBuf::from("/c/Users/ann/a.docx"), "a file permission covers the file");
    assert_eq!(cwd("/c/Users/ann", &grants[1..]), PathBuf::from("/c/Users/ann/bin"), "no write folder: the program's own");
}

// spec: SEC-060
#[test]
fn sec_060_a_command_line_is_quoted_so_the_program_reads_the_same_arguments_back() {
    let line = |args: &[&str]| {
        let mut cmd = Vec::new();
        for a in args {
            append_arg(&mut cmd, &a.encode_utf16().collect::<Vec<_>>());
        }
        String::from_utf16(&cmd).unwrap()
    };
    assert_eq!(
        line(&["C:\\Program Files\\x\\p.exe", "plain", "two words", "", "say \"hi\"", "back\\slash\\", "tab\there", "dir with space\\", "ünï 日本"]),
        "\"C:\\Program Files\\x\\p.exe\" plain \"two words\" \"\" \"say \\\"hi\\\"\" back\\slash\\ \"tab\there\" \"dir with space\\\\\" \"ünï 日本\""
    );
    assert_eq!(line(&["a\\\"b"]), "a\\\\\\\"b", "backslashes before a quote are doubled, the quote gets one more");
}

// spec: SEC-060
#[test]
fn sec_060_the_lease_of_a_run_is_kept_until_no_live_run_holds_the_path_and_survives_its_file() {
    let lease = Lease { profile: PROFILE.into(), pid: 4242, started: 133_000_000_000_000_000, paths: vec![PathBuf::from("/c/Users/ann/AppData/Local/Pandoc"), PathBuf::from("/c/temp/work")] };
    assert_eq!(Lease::parse(&lease.render()), Some(lease.clone()), "what is written is read back");
    assert_eq!(lease.file_name(), "4242-133000000000000000.lease");
    for bad in [
        "",
        "shale-lease 3\nprofile Shale.Confined\npid 1\nstarted 1\n",
        "shale-lease 2\npid 1\nstarted 1\n",
        "shale-lease 2\nprofile \npid 1\nstarted 1\n",
        "shale-lease 1\npid x\nstarted 1\n",
        "shale-lease 1\npid 1\nstarted 1\nfoo bar\n",
        "shale-lease 1\npid 1\n",
    ] {
        assert_eq!(Lease::parse(bad), None, "{bad:?}");
    }
    let other = Lease { profile: PROFILE.into(), pid: 7, started: 1, paths: vec![PathBuf::from("/C/USERS/ann/appdata/local/pandoc/")] };
    assert_eq!(releasable(&lease, &[]), lease.paths, "alone, everything comes off");
    assert_eq!(releasable(&lease, std::slice::from_ref(&other)), vec![PathBuf::from("/c/temp/work")], "a path another live run holds stays, however it is spelt");
    assert!(releasable(&lease, &[other, Lease { profile: PROFILE.into(), pid: 8, started: 2, paths: vec![PathBuf::from("/c/temp/work")] }]).is_empty());
}

// spec: EXT-078
#[test]
fn ext_078_a_lease_records_its_profile_and_only_a_lease_of_the_same_profile_keeps_a_permission() {
    let paths = vec![PathBuf::from("/c/tools/bin")];
    let mail = Lease { profile: "Shale.Addon.mail".into(), pid: 1, started: 1, paths: paths.clone() };
    assert_eq!(Lease::parse(&mail.render()), Some(mail.clone()), "the profile comes back");
    assert!(mail.render().contains("\nprofile Shale.Addon.mail\n"));
    // a lease of before the profile per extension had the one profile
    assert_eq!(Lease::parse("shale-lease 1\npid 5\nstarted 6\npath /c/x\n"), Some(Lease { profile: PROFILE.into(), pid: 5, started: 6, paths: vec![PathBuf::from("/c/x")] }));
    let same = Lease { pid: 2, ..mail.clone() };
    let other_addon = Lease { profile: "Shale.Addon.rss".into(), pid: 3, ..mail.clone() };
    let shared = Lease { profile: PROFILE.into(), pid: 4, ..mail.clone() };
    assert!(releasable(&mail, &[same]).is_empty(), "a live run of the same extension holds the permission");
    assert_eq!(releasable(&mail, &[other_addon, shared]), paths, "the permissions of other SIDs on the same path do not keep this SID's: they come off");
}

// spec: EXT-078
#[test]
fn ext_078_every_extension_has_a_profile_of_its_own_and_other_programs_keep_the_shared_one() {
    assert_eq!(addon_profile_name("mail").unwrap(), "Shale.Addon.mail");
    assert_ne!(addon_profile_name("mail").unwrap(), addon_profile_name("rss").unwrap());
    let longest = "a".repeat(PROFILE_NAME_MAX - ADDON_PROFILE_PREFIX.len());
    assert_eq!(addon_profile_name(&longest).unwrap().len(), PROFILE_NAME_MAX, "the longest name the system takes");
    assert!(addon_profile_name(&format!("{longest}a")).is_err(), "a longer one is refused, not cut short");
    for bad in ["", "Mail", "a.b", "a b", "..", "a/b", "ä"] {
        assert!(addon_profile_name(bad).is_err(), "{bad:?}");
    }
    assert!(addon_profile_name("mail").unwrap().chars().all(|c| c.is_ascii_alphanumeric() || ".-_".contains(c)), "only what a profile name may have");
    let data = abs("/d/shale/addons/mail");
    assert_eq!(profile_of(&extension_policy(&data, false, vec![])).unwrap(), "Shale.Addon.mail");
    assert_eq!(profile_of(&Policy::default()).unwrap(), PROFILE, "a program without a kept folder keeps the shared profile");
    let two = Policy { kept: vec![abs("/d/shale/addons/mail"), abs("/d/shale/addons/rss")], write: vec![abs("/d/shale/addons/mail"), abs("/d/shale/addons/rss")], ..Policy::default() };
    assert!(profile_of(&two).is_err(), "two extensions in one program have no single profile");
}

// spec: EXT-078
#[test]
fn ext_078_the_trampoline_runs_only_in_the_profile_of_the_folder_it_keeps() {
    let (mail, rss) = (vec![PathBuf::from("/d/shale/addons/mail")], vec![PathBuf::from("/d/shale/addons/rss")]);
    assert_eq!(check_profile("Shale.Addon.mail", &mail).unwrap(), "Shale.Addon.mail");
    assert!(check_profile("Shale.Addon.rss", &mail).is_err(), "another extension's profile for this folder");
    assert!(check_profile("Shale.Addon.mail", &rss).is_err());
    assert!(check_profile(PROFILE, &mail).is_err() && check_profile("", &mail).is_err(), "the shared profile for an extension's folder");
    assert!(check_profile("Shale.Addon.mail", &[]).is_err(), "an extension's profile with no folder of it");
    assert_eq!(check_profile("", &[]).unwrap(), PROFILE, "no profile named means the shared one");
    assert_eq!(check_profile(PROFILE, &[]).unwrap(), PROFILE);
    assert!(check_profile("", &[mail[0].clone(), rss[0].clone()]).is_err());
}

// spec: EXT-078
#[test]
fn ext_078_a_policy_that_has_no_profile_is_refused_by_the_decision() {
    let pc = Pc::new("ac-addon-profile");
    let root = pc.p("data");
    let long = format!("data/shale/addons/{}", "a".repeat(60));
    let (data, long_data) = (pc.p("data/shale/addons/mail"), pc.p(&long));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&long_data).unwrap();
    let exe = pc.file("tools/ffmpeg/bin/shale-source-mail.exe");
    let mode = mode_in(&pc, &extension_policy(&long_data, false, vec![]), &exe, Some(&root), &|_| true);
    assert!(matches!(&mode, Mode::Unconfined { why } if why.contains("too long")), "{mode:?}");
}

// spec: SEC-060
#[test]
fn sec_060_the_grants_and_flags_of_a_container_start_round_trip_through_the_trampoline_command_line() {
    let policy = Policy { network: true, ports: vec![443], budget: Budget { cpu_secs: Some(20), address_space: Some(1 << 30), file_size: None }, ..Policy::default() };
    let all = vec![grant(PathBuf::from("/c/t/work"), true, true), grant(PathBuf::from("/c/t/f.txt"), true, false), grant(PathBuf::from("/c/p/Pandoc"), false, true), grant(PathBuf::from("/c/d/a b.docx"), false, false)];
    let mut args = trampoline::encode_appcontainer(&policy, &all);
    args.extend([OsString::from("/c/p/Pandoc/pandoc.exe"), "--version".into()]);
    let got = trampoline::decode(&args).expect("a trampoline start").expect("valid");
    assert!(got.spec.appcontainer && got.spec.network && got.spec.write.is_empty());
    assert_eq!((got.spec.grants, got.spec.memory, got.spec.cpu_secs), (all, Some(1 << 30), Some(20)));
    assert_eq!((got.program, got.args), (OsString::from("/c/p/Pandoc/pandoc.exe"), vec![OsString::from("--version")]));
    // no network: no flag; the plain start has no container
    let offline = trampoline::encode_appcontainer(&Policy::default(), &[]);
    assert_eq!(offline, vec![OsString::from(trampoline::FLAG), "--appcontainer".into(), "--".into()]);
    let low = trampoline::decode(&[trampoline::encode(&policy), vec!["p".into()]].concat()).unwrap().unwrap();
    assert!(!low.spec.appcontainer && !low.spec.network && low.spec.grants.is_empty());
    for bad in [vec!["--grant"], vec!["--grant", "read"], vec!["--grant", "rw", "/x"]] {
        let args: Vec<OsString> = [trampoline::FLAG, "--appcontainer"].into_iter().chain(bad).chain(["--", "p"]).map(OsString::from).collect();
        assert!(trampoline::decode(&args).unwrap().is_err(), "{args:?}");
    }
}

// spec: SEC-061
#[test]
fn sec_061_the_support_line_says_the_container_confines_files_and_the_network_or_why_it_is_not_there() {
    let ok = support_of(Ok(()));
    assert!(ok.files && ok.network && ok.how.starts_with("AppContainer"), "{ok:?}");
    assert!(ok.describe().starts_with("partly confined (AppContainer") && ok.describe().contains("low integrity level"), "{}", ok.describe());
    let no = support_of(Err("CreateAppContainerProfile: HRESULT 0x80070005"));
    assert!(no.files && !no.network, "{no:?}");
    assert!(
        no.describe().starts_with("partly confined (low integrity level, writes only; AppContainer is not available (CreateAppContainerProfile") && no.describe().contains("reading files and the network are not confined"),
        "{}",
        no.describe()
    );
}

// spec: SEC-060
#[test]
fn sec_060_a_short_program_name_does_not_match_unrelated_folders_that_only_start_with_it() {
    let profile = Path::new("/c/Users/ann");
    let ok = |path: &str, stem: &str| install_refusal(Path::new(path), stem, profile).is_none();
    for stem in ["tar", "curl", "git", "gpg"] {
        for real in [stem.to_string(), format!("{stem}-1.2"), format!("{stem}_3"), format!("{stem}8"), format!("{stem} 2"), stem.to_uppercase()] {
            let path = format!("/c/Users/ann/tools/{real}/bin");
            assert!(ok(&path, stem), "{path}");
        }
    }
    for (stem, near) in [("tar", "target"), ("tar", "tarot-notes"), ("curl", "curly-hair-photos"), ("git", "github-backup"), ("gpg", "gpgstuff")] {
        for path in [format!("/c/Users/ann/tools/{near}"), format!("/c/Users/ann/tools/{near}/bin")] {
            assert!(!ok(&path, stem), "{path}");
        }
    }
    // only the folder that matches and what lies inside it count: a sibling of it does not
    assert!(ok("/c/Users/ann/tools/curl-8/bin", "curl") && !ok("/c/Users/ann/tools/other", "curl"));
    assert!(ok("/c/Users/ann/tools/pandoc 3.6", "pandoc") && ok("/c/Users/ann/tools/ffmpeg-7.1", "ffmpeg") && ok("/c/Users/ann/tools/pandoc_3", "pandoc"));
}

// spec: SEC-060
#[test]
fn sec_060_an_install_folder_below_the_profile_gets_a_tree_permission_only_when_it_looks_like_the_programs_own() {
    let profile = Path::new("/c/Users/ann");
    let ok = |path: &str, stem: &str| install_refusal(Path::new(path), stem, profile).is_none();
    // the package managers' layouts, whatever the program is called
    for layout in [
        "/c/Users/ann/scoop/apps/pandoc/current",
        "/c/Users/ann/scoop/apps/ffmpeg/7.0/bin",
        "/c/Users/ann/AppData/Local/Programs/Tool",
        "/c/Users/ann/AppData/Local/Programs/Tool/bin",
        "/c/Users/ann/AppData/Local/Pandoc",
        "/c/Users/ann/AppData/Local/Microsoft/WinGet/Packages/Gyan.FFmpeg_x/ffmpeg-7/bin",
        "/c/Users/ann/AppData/Local/Microsoft/WinGet/Packages/JohnMacFarlane.Pandoc_x",
    ] {
        assert!(ok(layout, "other"), "{layout}");
    }
    // a folder named like the program, at any depth, without regard to case
    for (named, stem) in [
        ("/c/Users/ann/tools/ffmpeg-7.0/bin", "ffmpeg"),
        ("/c/Users/ann/Tools/FFmpeg", "ffmpeg"),
        ("/c/Users/ann/AppData/Local/Foo/pandoc-3.1", "pandoc"),
        ("/c/Users/ann/Documents/tools/ffmpeg-7/bin", "ffmpeg"),
        ("/c/Users/ann/Downloads/ffmpeg-7/bin", "FFmpeg"),
        ("/c/Users/ann/OneDrive - Firma/Documents/pandoc", "pandoc"),
    ] {
        assert!(ok(named, stem), "{named}");
    }
    // the places that hold the person's own and the apps' data, and a folder that is not the program's
    for refused in [
        "/c/Users/ann/AppData",
        "/c/Users/ann/AppData/Local",
        "/c/Users/ann/AppData/Roaming",
        "/c/Users/ann/AppData/LocalLow",
        "/c/Users/ann/AppData/Local/Google",
        "/c/Users/ann/AppData/Roaming/Mozilla",
        "/c/Users/ann/AppData/Local/Programs",
        "/c/Users/ann/AppData/Local/Microsoft/WinGet/Packages",
        "/c/Users/ann/AppData/Local/Microsoft/Edge/User Data",
        "/c/Users/ann/Documents/tools",
        "/c/Users/ann/Downloads",
        "/c/Users/ann/Downloads/stuff/bin",
        "/c/Users/ann/Desktop/misc",
        "/c/Users/ann/OneDrive/Documents/notes",
        "/c/Users/ann/scoop/shims",
        "/c/Users/ann/bin/x",
        "/c/Users/ann",
        "/c/Users/ann/Documents",
    ] {
        assert!(!ok(refused, "ffmpeg"), "{refused}");
    }
    // directly in AppData\Local or Roaming is refused although named like the program (only the known layouts pass)
    assert!(!ok("/c/Users/ann/AppData/Local/ffmpeg", "ffmpeg"));
    assert!(!ok("/c/Users/ann/AppData/Roaming/pandoc", "pandoc"));
    assert!(!ok("/c/Users/ann/Documents/tools", ""), "a program with no name matches nothing");
    // outside the profile nothing changes (Program Files is covered by the system's own permission; `C:\tools` is the install folder)
    assert!(ok("/c/tools/anything", "ffmpeg") && ok("/d/apps/x/bin", "ffmpeg") && !ok("/c", "ffmpeg") && !ok("/c/Users", "ffmpeg"));
}

// spec: SEC-060
#[test]
fn sec_060_a_program_in_a_folder_of_the_apps_data_or_the_persons_files_runs_at_low_integrity_with_a_reason() {
    let pc = Pc::new("ac-install-places");
    for rel in ["profile/AppData/Local/other", "profile/AppData/Roaming/other", "profile/Documents/tools", "profile/Downloads/stuff", "profile/OneDrive/Desktop/x", "profile/AppData/Local/Programs"] {
        std::fs::create_dir_all(pc.p(rel)).unwrap();
        let exe = pc.file(&format!("{rel}/pandoc.exe"));
        let reason = low_reason(pc.mode(&Policy::default(), Some(&exe), &[], None));
        assert!(reason.contains("to give a permission on it") && reason.contains(&pc.p(rel).display().to_string()), "{rel}: {reason}");
    }
    // each accepted place gets its tree permission; the program's name counts, also below Documents
    for rel in
        ["profile/AppData/Local/Programs/Tool", "profile/scoop/apps/pandoc/current", "profile/AppData/Local/Microsoft/WinGet/Packages/X.Pandoc", "profile/Documents/tools/pandoc-3/bin", "profile/AppData/Local/Pandoc", "profile/tools/pandoc"]
    {
        std::fs::create_dir_all(pc.p(rel)).unwrap();
        let exe = pc.file(&format!("{rel}/pandoc.exe"));
        assert_eq!(grants(pc.mode(&Policy::default(), Some(&exe), &[], None)), vec![grant(pc.p(rel), false, true)], "{rel}");
    }
    // the install folders that the policy names (pandoc's data folder) are judged the same way
    let exe = pc.file("tools/ffmpeg/bin/ffmpeg.exe");
    let data = pc.p("profile/Documents/share");
    std::fs::create_dir_all(&data).unwrap();
    let reason = low_reason(pc.mode(&Policy { read: vec![data.clone()], ..Policy::default() }, Some(&exe), &[], None));
    assert!(reason.contains("reads the folder"), "a folder that is neither the install folder nor Shale's: {reason}");
    let reason = low_reason(pc.mode(&Policy { read: vec![data.clone()], ..Policy::default() }, Some(&exe), std::slice::from_ref(&data), None));
    assert!(reason.contains("the person's own files"), "an install folder in Documents that is not named like the program: {reason}");
}

// spec: SEC-060
#[test]
fn sec_060_a_tree_permission_is_capped_at_twenty_thousand_entries() {
    let pc = Pc::new("ac-cap");
    let exe = pc.file("tools/ffmpeg/bin/ffmpeg.exe");
    let counts = |n: usize| move |_: &Path, limit: usize| n.min(limit + 1);
    let at_cap = pc.mode_where(&Policy::default(), Some(&exe), &[], None, &counts(MAX_TREE_ENTRIES), &|_| true);
    assert_eq!(grants(at_cap), vec![grant(pc.p("tools/ffmpeg/bin"), false, true)], "exactly 20 000 is fine");
    let over = low_reason(pc.mode_where(&Policy::default(), Some(&exe), &[], None, &counts(MAX_TREE_ENTRIES + 1), &|_| true));
    assert!(over.contains("more than 20000 files"), "{over}");
    // the count itself stops early and counts folders and files
    let dir = test_dir::TestDir::new("ac-count");
    for i in 0..5 {
        std::fs::create_dir_all(dir.join(format!("d{i}/sub"))).unwrap();
        std::fs::write(dir.join(format!("d{i}/sub/f")), b"x").unwrap();
    }
    assert_eq!(count_entries(&dir, 100), 15);
    assert_eq!(count_entries(&dir, 7), 8, "stops one past the limit");
    // Shale's own folder below the temporary folder is not counted
    std::fs::create_dir_all(pc.p("temp/run/in")).unwrap();
    let policy = Policy { read: vec![pc.p("temp/run/in")], ..Policy::default() };
    let temp = pc.p("temp");
    let huge = move |p: &Path, _: usize| if p.starts_with(&temp) { usize::MAX } else { 0 };
    assert!(matches!(pc.mode_where(&policy, Some(&exe), &[], None, &huge, &|_| true), Mode::AppContainer { .. }));
}

// spec: SEC-060
#[test]
fn sec_060_a_file_whose_permissions_cannot_be_changed_runs_at_low_integrity_with_the_file_named() {
    let pc = Pc::new("ac-no-dacl");
    let exe = pc.file("windows/System32/prog.exe");
    let (input, out) = (pc.file("profile/Documents/a.docx"), pc.file("temp/work/out.txt"));
    let policy = Policy { read: vec![input.clone()], write: vec![out.clone()], ..Policy::default() };
    assert!(matches!(pc.mode(&policy, Some(&exe), &[], None), Mode::AppContainer { .. }));
    let all_but = |bad: PathBuf| move |p: &Path| p != bad;
    let why = low_reason(pc.mode_where(&policy, Some(&exe), &[], None, &count_entries, &all_but(input.clone())));
    assert_eq!(why, format!("cannot give the container access to {}", input.display()));
    let why = low_reason(pc.mode_where(&policy, Some(&exe), &[], None, &count_entries, &all_but(out.clone())));
    assert_eq!(why, format!("cannot give the container access to {}", out.display()), "also a write file");
    // a file in a system folder needs no permission of its own
    let sys = pc.file("windows/System32/data.bin");
    let policy = Policy { read: vec![sys], ..Policy::default() };
    assert!(matches!(pc.mode_where(&policy, Some(&exe), &[], None, &count_entries, &|_| false), Mode::AppContainer { .. }));
}

// spec: SEC-060
#[test]
fn sec_060_an_unknown_profile_folder_means_no_container_and_no_grant_is_checked_against_an_empty_path() {
    let pc = Pc::new("ac-no-profile");
    let exe = pc.file("windows/System32/prog.exe");
    let (temp, profile) = (pc.p("temp"), pc.p("profile"));
    let policy = Policy::default();
    let mode = |p: Option<&Path>| {
        let facts =
            Facts { temp: &temp, profile: p, system_roots: &pc.roots, exists: &|p| p.exists(), is_dir: &|p| p.is_dir(), program: Some(&exe), install: &[], unavailable: None, entries: &count_entries, can_grant: &|_| true, data_root: None };
        decide(&policy, &facts)
    };
    for none in [None, Some(Path::new(""))] {
        assert_eq!(low_reason(mode(none)), "AppContainer not available: the profile folder is unknown");
    }
    assert!(matches!(mode(Some(&profile)), Mode::AppContainer { .. }), "with a profile nothing changes");
    let tree = [grant(abs("/c/Users/ann/Documents"), false, true)];
    assert!(check_grants(&tree, None).is_err());
    assert!(check_grants(&tree, Some(Path::new(""))).is_err());
    assert!(check_grants(&[grant(abs("/c/t/work"), true, true)], Some(&abs("/c/Users/ann"))).is_ok());
}

// spec: SEC-064, MERM-021
#[test]
fn sec_064_the_mermaid_helper_with_its_windows_font_cache_below_temp_is_confined_and_one_elsewhere_would_not_be() {
    let pc = Pc::new("ac-mermaid");
    let exe = pc.file("tools/ffmpeg/bin/shale.exe");
    let home = crate::mermaid::fonts::cache_home_in(true, Some(pc.p("profile/AppData/Local")), pc.p("temp"));
    assert!(under(&home, &pc.p("temp")) && home != pc.p("temp"), "below the temporary folder: {}", home.display());
    std::fs::create_dir_all(&home).unwrap();
    let mode = pc.mode(&crate::sandbox::policies::mermaid_layout(&exe, &home), Some(&exe), &[], None);
    assert!(!matches!(mode, Mode::Unconfined { .. }), "the helper is not run unconfined: {mode:?}");
    // a cache folder of the person's (the place of the other systems) would have meant no confinement at all
    let elsewhere = crate::mermaid::fonts::cache_home_in(false, Some(pc.p("profile/AppData/Local")), pc.p("temp"));
    std::fs::create_dir_all(&elsewhere).unwrap();
    let mode = pc.mode(&crate::sandbox::policies::mermaid_layout(&exe, &elsewhere), Some(&exe), &[], None);
    assert!(matches!(mode, Mode::Unconfined { .. }), "{mode:?}");
}

// ---------------------------------------------------------------- the kept data folder of an extension (EXT-068)

fn mode_in(pc: &Pc, policy: &Policy, exe: &Path, data_root: Option<&Path>, can_grant: &dyn Fn(&Path) -> bool) -> Mode {
    let (temp, profile) = (pc.p("temp"), pc.p("profile"));
    let facts = Facts { temp: &temp, profile: Some(&profile), system_roots: &pc.roots, exists: &|p| p.exists(), is_dir: &|p| p.is_dir(), program: Some(exe), install: &[], unavailable: None, entries: &count_entries, can_grant, data_root };
    decide(policy, &facts)
}

/// An extension helper's policy as `policies::extension_helper` makes it, without the system folders of the computer the test runs on.
fn extension_policy(data: &Path, network: bool, ports: Vec<u16>) -> Policy {
    Policy { read: vec![data.to_path_buf()], write: vec![PathBuf::from("/dev/null"), data.to_path_buf()], kept: vec![data.to_path_buf()], network, ports, ..Policy::default() }
}

// spec: EXT-068
#[test]
fn ext_068_only_the_folder_below_addons_of_the_data_folder_may_keep_a_permission() {
    let pc = Pc::new("ac-kept-refusal");
    let (root, addons) = (pc.p("data"), pc.p("data/shale/addons"));
    let mail = addons.join("mail");
    std::fs::create_dir_all(mail.join("deeper")).unwrap();
    std::fs::create_dir_all(pc.p("elsewhere/shale/addons/mail")).unwrap();
    let refused = |p: &Path| kept_refusal(p, Some(&root)).unwrap_or_else(|| panic!("{} is accepted", p.display()));
    assert_eq!(kept_refusal(&mail, Some(&root)), None, "the extension's own folder");
    assert_eq!(kept_refusal(&addons.join("not-yet-made"), Some(&root)), None, "a folder to be made counts by its place");
    assert!(refused(&mail.join("deeper")).contains("shale/addons/<id>"), "a folder inside it is not the folder");
    for bad in [addons.clone(), root.join("shale"), root.clone(), pc.p("profile/Documents"), pc.p("elsewhere/shale/addons/mail"), pc.p("temp/work"), addons.join("Mail Two"), addons.join("mail.v2"), mail.join("..").join("mail").join("..")] {
        refused(&bad);
    }
    assert!(refused(Path::new("relative")).contains("not an absolute path"));
    assert!(kept_refusal(&mail, None).unwrap().contains("not known") && kept_refusal(&mail, Some(Path::new(""))).unwrap().contains("not known"), "without a data folder nothing can be told from the person's");
    assert_eq!(kept_refusal(&root.join("SHALE").join("Addons").join("mail"), Some(&root)), None, "file names on Windows have no case");
    assert!(check_kept(std::slice::from_ref(&mail), Some(&root)).is_ok() && check_kept(&[mail, pc.p("profile")], Some(&root)).is_err(), "one bad folder fails the start");
    // a link out of the addons folder to a folder that is not an extension's does not pass (making one needs a right on Windows; the Unix test is enough for the rule)
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(pc.p("profile/Documents"), addons.join("evil")).unwrap();
        refused(&addons.join("evil"));
    }
}

// spec: EXT-068
#[test]
fn ext_068_an_extension_with_a_data_folder_gets_the_container_and_the_folder_is_kept_not_granted_per_run() {
    let pc = Pc::new("ac-kept-container");
    let (root, data) = (pc.p("data"), pc.p("data/shale/addons/mail"));
    std::fs::create_dir_all(&data).unwrap();
    let exe = pc.file("tools/ffmpeg/bin/shale-source-mail.exe");
    let policy = extension_policy(&data, false, vec![]);
    assert_eq!(kept_of(&policy), vec![data.clone()], "`/dev/null` is no folder here");
    let mode = mode_in(&pc, &policy, &exe, Some(&root), &|_| true);
    let Mode::AppContainer { grants: got, capabilities } = mode else { panic!("not the container: {mode:?}") };
    assert!(capabilities.is_empty(), "no network capability without the manifest's network");
    // its install folder is read; its data folder is no per-run permission (that would come off at the end of the run)
    assert_eq!(got, vec![grant(pc.p("tools/ffmpeg/bin"), false, true)]);
}

// spec: EXT-068
#[test]
fn ext_068_a_write_folder_that_is_not_kept_still_rules_the_container_out_and_a_bad_kept_folder_does_too() {
    let pc = Pc::new("ac-kept-other");
    let (root, data) = (pc.p("data"), pc.p("data/shale/addons/mail"));
    std::fs::create_dir_all(&data).unwrap();
    let exe = pc.file("tools/ffmpeg/bin/shale-source-mail.exe");
    let why = |m: Mode| match m {
        Mode::Unconfined { why } => why,
        other => panic!("not unconfined: {other:?}"),
    };
    let not_kept = Policy { kept: vec![], ..extension_policy(&data, false, vec![]) };
    assert!(why(mode_in(&pc, &not_kept, &exe, Some(&root), &|_| true)).contains("not a temporary folder"), "the folder is written but not kept: as before");
    let documents = pc.p("profile/Documents");
    let wrong = Policy { read: vec![], write: vec![documents.clone()], kept: vec![documents], ..Policy::default() };
    assert!(why(mode_in(&pc, &wrong, &exe, Some(&root), &|_| true)).contains("shale/addons/<id>"), "a person's folder cannot be kept, whatever the policy says");
    assert!(why(mode_in(&pc, &extension_policy(&data, false, vec![]), &exe, None, &|_| true)).contains("not known"));
    let both = Policy { write: vec![data.clone(), pc.p("data")], ..extension_policy(&data, false, vec![]) };
    assert!(why(mode_in(&pc, &both, &exe, Some(&root), &|_| true)).contains("not a temporary folder"), "a second, plain write folder is judged as before");
}

// spec: EXT-068
#[test]
fn ext_068_the_other_refusals_of_the_container_stay_for_an_extension() {
    let pc = Pc::new("ac-kept-refusals");
    let (root, data) = (pc.p("data"), pc.p("data/shale/addons/mail"));
    std::fs::create_dir_all(&data).unwrap();
    let exe = pc.file("tools/ffmpeg/bin/shale-source-mail.exe");
    let low = |p: &Policy, can: &dyn Fn(&Path) -> bool| low_reason(mode_in(&pc, p, &exe, Some(&root), can));
    assert!(low(&extension_policy(&data, true, vec![]), &|_| true).contains("any port"), "any port includes this computer");
    assert!(low(&Policy { target: Target::Loopback, ..extension_policy(&data, true, vec![8080]) }, &|_| true).contains("127.0.0.1"));
    assert!(low(&Policy { desktop: true, ..extension_policy(&data, false, vec![]) }, &|_| true).contains("desktop"));
    assert!(low(&extension_policy(&data, false, vec![]), &|p| !under(p, &data)).contains("cannot give the container access to"), "a folder whose permissions the person cannot change");
    let gone = pc.p("data/shale/addons/gone");
    assert!(low(&extension_policy(&gone, false, vec![]), &|_| true).contains("is not there"));
    // with named ports the network is the internet capability
    let mode = mode_in(&pc, &extension_policy(&data, true, vec![443]), &exe, Some(&root), &|_| true);
    assert!(matches!(mode, Mode::AppContainer { capabilities, .. } if capabilities == vec![Capability::InternetClient]));
}

// spec: EXT-068
#[test]
fn ext_068_an_entry_that_gives_less_or_reaches_no_children_is_made_again() {
    let (object, container, only) = (0x1, 0x2, 0x8);
    let need = 0b1110_0111;
    assert!(entry_covers(need, object | container, need), "exactly what is needed, passed on to files and folders");
    assert!(entry_covers(!0, object | container | 0x10, need), "more rights and other flag bits do no harm");
    assert!(!entry_covers(need & !0b100, object | container, need), "one right missing");
    assert!(!entry_covers(need, 0, need), "for the folder alone: new files would not get it");
    assert!(!entry_covers(need, object, need) && !entry_covers(need, container, need), "files or folders alone");
    assert!(!entry_covers(need, object | container | only, need), "for the children only: the folder itself has none");
}

// spec: SEC-060, SEC-061
#[test]
fn sec_060_the_program_of_the_msys_shell_runs_in_a_job_object_alone_and_every_other_program_keeps_its_confinement() {
    let pc = Pc::new("ac-msys");
    let msys = pc.file("tools/ffmpeg/bin/git.exe");
    let lfs = pc.file("tools/ffmpeg/bin/GIT-LFS.exe");
    let other = pc.file("tools/ffmpeg/bin/ffmpeg.exe");
    for exe in [&msys, &lfs] {
        let Mode::JobOnly { why } = pc.mode(&Policy::default(), Some(exe), &[], None) else { panic!("not the job alone") };
        assert!(why.contains("msys"), "{why}");
        // also where the container is not available: the program does not need it
        assert!(matches!(pc.mode(&Policy::default(), Some(exe), &[], Some("no profile")), Mode::JobOnly { .. }));
    }
    assert!(matches!(pc.mode(&Policy::default(), Some(&other), &[], None), Mode::AppContainer { .. }), "any other program stays in the container");
    // the trampoline reads the flag back, and it has no folder, no grant and no container
    let policy = Policy { budget: Budget { cpu_secs: Some(20), address_space: None, file_size: None }, ..Policy::default() };
    let mut args = trampoline::encode_job_only(&policy);
    args.push(OsString::from("prog.exe"));
    let got = trampoline::decode(&args).expect("a trampoline start").expect("valid");
    assert!(got.spec.job_only && !got.spec.appcontainer && got.spec.write.is_empty() && got.spec.grants.is_empty());
    assert_eq!(got.spec.cpu_secs, Some(20));
}

// spec: SEC-067, SEC-071
#[test]
fn sec_067_a_program_through_the_broker_runs_in_the_container_with_no_capability_and_the_right_to_its_socket_alone() {
    let pc = Pc::new("ac-broker");
    let git = pc.file("tools/ffmpeg/bin/git.exe");
    let endpoint = pc.file("temp/work/broker.sock");
    let wanted = Policy { network: true, ports: vec![443], ..Policy::default() };
    let through = crate::sandbox::policies::broker::through(&wanted, &endpoint);
    // git over https leaves the job of the msys shell for the container: no network capability, one grant on the socket file
    let Mode::AppContainer { grants, capabilities } = pc.mode(&through, Some(&git), &[], None) else { panic!("not in the container") };
    assert!(capabilities.is_empty(), "no network capability: {capabilities:?}");
    assert!(grants.contains(&Grant { path: endpoint.clone(), write: true, tree: false }), "{grants:?}");
    assert!(!grants.iter().any(|g| g.tree && endpoint.starts_with(&g.path) && g.path != pc.p("tools/ffmpeg/bin")), "nothing of the socket's folder: {grants:?}");
    // another socket beside it is a daemon of the person's, which keeps the program out of the container as before
    let mut agent = through.clone();
    agent.unix_sockets.push(pc.p("temp"));
    let Mode::LowIntegrity { why } = pc.mode(&agent, Some(&git), &[], None) else { panic!("not at the low level") };
    assert!(why.contains("daemon"), "{why}");
}

// spec: SEC-060
#[test]
fn sec_060_a_gnupg_program_runs_at_the_low_integrity_level_because_windows_refuses_to_start_it_in_the_container() {
    let pc = Pc::new("ac-gnupg");
    std::fs::create_dir_all(pc.dir.join("tools/gnupg/bin")).unwrap();
    for name in ["gpg", "GPGSM", "gpgconf", "gpg-agent", "dirmngr"] {
        let exe = pc.file(&format!("tools/gnupg/bin/{name}.exe"));
        let why = low_reason(pc.mode(&Policy::default(), Some(&exe), &[], None));
        assert!(why.contains("GnuPG program") && why.contains("AppContainer"), "{why}");
    }
    // a question with no daemon in it (`--version`, `--list-dirs`: no unix socket in its policy) is told apart by the program, not by its policy
    let gpg = pc.p("tools/gnupg/bin/gpg.exe");
    let query = Policy { unix_sockets: vec![], ..Policy::default() };
    assert!(matches!(pc.mode(&query, Some(&gpg), &[], None), Mode::LowIntegrity { .. }));
    let other = pc.file("tools/gnupg/bin/gpgtool-not-gnupg.exe");
    assert!(matches!(pc.mode(&Policy::default(), Some(&other), &[], None), Mode::AppContainer { .. }), "a program with another name keeps the container");
}

// spec: SEC-060
#[test]
fn sec_060_a_shim_runs_at_the_low_integrity_level_because_the_real_program_lies_in_a_folder_the_container_is_not_given() {
    let pc = Pc::new("ac-shim");
    for d in ["tools/Chocolatey/bin", "profile/scoop/shims", "profile/scoop/apps/ffmpeg/current/bin"] {
        std::fs::create_dir_all(pc.dir.join(d)).unwrap();
    }
    let choco = pc.file("tools/Chocolatey/bin/ffprobe.exe");
    let scoop = pc.file("profile/scoop/shims/ffmpeg.exe");
    let alone = pc.file("profile/scoop/shims/other.exe");
    let real = pc.file("profile/scoop/apps/ffmpeg/current/bin/ffmpeg.exe");
    // Scoop's shim has the `.shim` file beside it; a program of a folder called `shims` without one is no shim
    pc.file("profile/scoop/shims/ffmpeg.shim");
    for shim in [&choco, &scoop] {
        let why = low_reason(pc.mode(&Policy::default(), Some(shim), &[], None));
        assert!(why.contains("is a shim that starts") && why.contains("another folder"), "{why}");
    }
    let is_shim = |p: &Path| matches!(pc.mode(&Policy::default(), Some(p), &[], None), Mode::LowIntegrity { why } if why.contains("is a shim that starts"));
    assert!(!is_shim(&alone), "a file without a .shim beside it is not a shim");
    assert!(!is_shim(&real), "the real program is not a shim");
}

// spec: SEC-121, SEC-122
#[test]
fn sec_121_the_git_of_a_transfer_gets_the_object_folder_and_the_socket_for_a_login_and_no_other_folder_of_the_vault() {
    let pc = Pc::new("ac-transfer");
    std::fs::create_dir_all(pc.dir.join("profile/Notes/.git/objects/pack")).unwrap();
    pc.file("profile/Notes/.git/HEAD");
    let (git, broker, askpass) = (pc.file("tools/ffmpeg/bin/git.exe"), pc.file("temp/work/broker.sock"), pc.file("temp/work/ctl.sock"));
    let mode = |lent: &str| {
        let lent = pc.p(lent);
        let wanted = Policy { read: vec![lent.clone()], lent: vec![lent], write: vec![pc.p("temp/work")], unix_sockets: vec![askpass.clone()], askpass_endpoint: Some(askpass.clone()), network: true, ports: vec![443], ..Policy::default() };
        pc.mode(&crate::sandbox::policies::broker::through(&wanted, &broker), Some(&git), &[], None)
    };
    let given = grants(mode("profile/Notes/.git/objects"));
    assert!(given.contains(&grant(pc.p("profile/Notes/.git/objects"), false, true)), "{given:?}");
    assert!(given.contains(&grant(askpass.clone(), true, false)), "{given:?}");
    assert!(!given.iter().any(|g| g.write && g.path.starts_with(pc.p("profile"))), "{given:?}");
    // what is no object folder gets nothing, whoever names it
    for other in ["profile/Notes/.git", "profile/Notes", "profile/Documents", "profile/Notes/.git/objects/pack"] {
        assert!(low_reason(mode(other)).contains("not the object folder"), "{other}");
    }
}
