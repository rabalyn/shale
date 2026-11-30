//! The decisions of the AppContainer backend (SEC-060, SEC-061, ADR-0054 "AppContainer (SEC-B14)"), on folders of a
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
        let roots = vec![dir.join("windows")];
        Pc { dir, roots }
    }

    fn p(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    fn file(&self, rel: &str) -> PathBuf {
        std::fs::write(self.p(rel), b"x").unwrap();
        self.p(rel)
    }

    fn mode(&self, policy: &Policy, program: Option<&Path>, install: &[PathBuf], unavailable: Option<&str>) -> Mode {
        let (temp, profile) = (self.p("temp"), self.p("profile"));
        let facts = Facts { temp: &temp, profile: &profile, system_roots: &self.roots, exists: &|p| p.exists(), is_dir: &|p| p.is_dir(), program, install, unavailable };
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
#[test]
fn sec_060_which_folders_are_too_broad_for_a_permission_on_the_whole_folder() {
    let profile = Path::new("/c/Users/ann");
    for broad in ["/", "/c", "/c/Users", "/c/Users/ann", "/c/Users/ann/Documents", "/C/USERS/ANN/Desktop"] {
        assert!(too_broad(Path::new(broad), profile), "{broad}");
    }
    for fine in ["/c/Users/ann/AppData/Local/Pandoc", "/c/tools", "/c/Users/bob", "/c/Users/ann/bin/x/y"] {
        assert!(!too_broad(Path::new(fine), profile), "{fine}");
    }
    assert!(too_broad(Path::new("/c/Users/ann/bin"), profile) && !too_broad(Path::new("/c/Users/ann/bin/x"), profile));
    assert!(under(Path::new("/C/Users/Ann/x"), Path::new("/c/users/ann")) && !under(Path::new("/c/users/anna"), Path::new("/c/users/ann")), "by components, without case");
    let grants = [grant(PathBuf::from("/c/Users/ann"), false, true)];
    assert!(check_grants(&grants, profile).is_err());
    assert!(check_grants(&[grant(PathBuf::from("relative"), false, false)], profile).is_err());
    assert!(check_grants(&[grant(PathBuf::from("/c/Users/ann/Documents/a.docx"), false, false), grant(PathBuf::from("/c/t/work"), true, true)], profile).is_ok());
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
    let lease = Lease { pid: 4242, started: 133_000_000_000_000_000, paths: vec![PathBuf::from("/c/Users/ann/AppData/Local/Pandoc"), PathBuf::from("/c/temp/work")] };
    assert_eq!(Lease::parse(&lease.render()), Some(lease.clone()), "what is written is read back");
    assert_eq!(lease.file_name(), "4242-133000000000000000.lease");
    for bad in ["", "shale-lease 2\npid 1\nstarted 1\n", "shale-lease 1\npid x\nstarted 1\n", "shale-lease 1\npid 1\nstarted 1\nfoo bar\n", "shale-lease 1\npid 1\n"] {
        assert_eq!(Lease::parse(bad), None, "{bad:?}");
    }
    let other = Lease { pid: 7, started: 1, paths: vec![PathBuf::from("/C/USERS/ann/appdata/local/pandoc/")] };
    assert_eq!(releasable(&lease, &[]), lease.paths, "alone, everything comes off");
    assert_eq!(releasable(&lease, std::slice::from_ref(&other)), vec![PathBuf::from("/c/temp/work")], "a path another live run holds stays, however it is spelt");
    assert!(releasable(&lease, &[other, Lease { pid: 8, started: 2, paths: vec![PathBuf::from("/c/temp/work")] }]).is_empty());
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
