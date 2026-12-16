use super::launch::{requested, restart_plan, window_plan, Own, AFTER_CRASH_ARG, WINDOW_ARG, WITHOUT_TABS_ARG};
use super::*;
use crate::update::install::RESTARTED;
use crate::update::kind::InstallKind;
use std::ffi::OsString;

// spec: CRASH-011
#[test]
fn crash_011_only_a_normal_window_takes_part() {
    assert!(takes_part(false, false), "the normal window");
    assert!(!takes_part(true, false), "--screenshot and --record");
    assert!(!takes_part(false, true), "--keys");
    assert!(!takes_part(true, true));
    // a run that is not guarded is not wrapped at all: its panic goes on as it always did, and no report is written
    let tmp = test_dir::TestDir::new("crash-011-unguarded");
    let dir = tmp.join("crashes");
    let went_on = std::panic::catch_unwind(|| guard_in(&dir, false, || -> u8 { panic!("not ours") }));
    assert!(went_on.is_err(), "the panic of an unguarded run reaches its caller");
    assert!(crash_report::list(&dir).is_empty() && !dir.exists());
    // a callback that is not at a border of the window (no hook installed) is simply run: its value comes back and its panic goes on
    assert_eq!(border(|| 4u8), 4);
    assert!(std::panic::catch_unwind(|| border(|| -> u8 { panic!("not ours either") })).is_err());
    assert!(!dir.exists(), "and no report was written");
    // a guarded run that returns gives its value and writes nothing
    assert!(matches!(guard_in(&dir, true, || 5), Guarded::Done(5)));
    assert!(!dir.exists());
}

// spec: CRASH-002
#[test]
fn crash_002_the_text_of_a_panic_is_its_message_for_the_three_kinds_of_payload() {
    let of = |f: fn()| payload_text(&*std::panic::catch_unwind(f).unwrap_err());
    assert_eq!(of(|| panic!("a static message")), "a static message");
    let n = 7;
    let formatted = std::panic::catch_unwind(move || panic!("formatted {n}")).unwrap_err();
    assert_eq!(payload_text(&*formatted), "formatted 7");
    assert_eq!(of(|| std::panic::panic_any(42u8)), "the program panicked without a message");
}

// spec: CRASH-002
#[test]
fn crash_002_a_guarded_run_that_panics_gives_a_crashed_run_with_a_report_of_its_message() {
    let tmp = test_dir::TestDir::new("crash-002-guarded");
    let dir = tmp.join("crashes");
    let Guarded::Crashed(crashed) = guard_in(&dir, true, || -> u8 { panic!("the lamp {}", "broke") }) else { panic!("a panic is a crash") };
    let file = crashed.report().expect("the report is written");
    let report = crash_report::load(&dir, file).expect("and it is a report");
    assert_eq!(report.message, "the lamp broke");
    assert_eq!(report.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(crash_report::list(&dir), vec![file.to_path_buf()]);
    // a report that cannot be written (the folder is a file) is told, and the crash goes on without one
    let blocked = tmp.join("blocked");
    crate::fsutil::write_atomic(&blocked, b"a file").unwrap();
    let Guarded::Crashed(none) = guard_in(&blocked.join("crashes"), true, || -> u8 { panic!("again") }) else { panic!("a panic is a crash") };
    assert!(none.report().is_none());
}

fn own(appimage: Option<&str>) -> Own {
    Own { exe: PathBuf::from("/opt/shale/shale"), appimage: appimage.map(PathBuf::from) }
}

// spec: CRASH-005
#[test]
fn crash_005_the_crash_window_is_started_with_its_internal_argument_and_the_report() {
    let report = Path::new("/data/shale/crashes/crash-000000000100-1.txt");
    let plan = window_plan(&own(None), report);
    assert_eq!((plan.program.as_path(), plan.args.clone()), (Path::new("/opt/shale/shale"), vec![OsString::from(WINDOW_ARG), report.as_os_str().to_os_string()]));
    // from an AppImage the program is the file of the AppImage, not the executable inside the mount that goes away with the crashed program
    assert_eq!(window_plan(&own(Some("/home/ann/Shale.AppImage")), report).program, PathBuf::from("/home/ann/Shale.AppImage"));
    // the argument is read back as the report to show, and only exactly so
    let args = |list: &[&str]| list.iter().map(|a| a.to_string()).collect::<Vec<_>>();
    assert_eq!(requested(&args(&["--crash-window", "/x/r.txt"])), Some(PathBuf::from("/x/r.txt")));
    for other in [&["--crash-window"][..], &["--crash-window", "a", "b"], &["--restarted"], &["/x/r.txt"], &[], &["--vault", "--crash-window"]] {
        assert_eq!(requested(&args(other)), None, "{other:?}");
    }
}

// spec: CRASH-007
#[test]
fn crash_007_start_again_is_the_restart_of_an_update_for_every_kind_of_install() {
    let restarted = OsString::from(RESTARTED);
    // a report that could not be read: the start still says that it comes from the crash window, with no run to name
    let after = [OsString::from(AFTER_CRASH_ARG), OsString::from("unknown")];
    let kinds =
        [InstallKind::LinuxInstalled { prefix: PathBuf::from("/opt/shale"), user_default: false }, InstallKind::LinuxPortable { dir: PathBuf::from("/opt/shale"), whole: true }, InstallKind::Windows { dir: PathBuf::from("/opt/shale") }];
    for kind in &kinds {
        let plan = restart_plan(&own(None), kind, false, None);
        assert_eq!(plan.args, vec![restarted.clone(), after[0].clone(), after[1].clone()], "{kind:?}: it waits for the old Shale to let go of the lock, and hands nothing to one that crashed");
        assert!(plan.program.starts_with("/opt/shale"), "{kind:?}: {}", plan.program.display());
    }
    // a macOS bundle is started with `open`, the options after `--args`
    let bundle = InstallKind::MacApp { bundle: PathBuf::from("/Applications/Shale.app") };
    let plan = restart_plan(&own(None), &bundle, false, None);
    assert_eq!((plan.program, plan.args), (PathBuf::from("open"), vec![OsString::from("-n"), OsString::from("/Applications/Shale.app"), OsString::from("--args"), restarted.clone(), after[0].clone(), after[1].clone()]));
    // an install that an update never replaces (a package, a cargo build) is still started again, from the running program
    for kind in [InstallKind::PackageManaged, InstallKind::Development] {
        let plan = restart_plan(&own(None), &kind, false, None);
        assert_eq!((plan.program, plan.args), (PathBuf::from("/opt/shale/shale"), vec![restarted.clone(), after[0].clone(), after[1].clone()]), "{kind:?}");
    }
    // from an AppImage: the AppImage
    let plan = restart_plan(&own(Some("/home/ann/Shale.AppImage")), &InstallKind::PackageManaged, false, None);
    assert_eq!((plan.program, plan.args), (PathBuf::from("/home/ann/Shale.AppImage"), vec![restarted, after[0].clone(), after[1].clone()]));
}

// spec: CRASH-008
#[test]
fn crash_008_the_start_without_tabs_adds_its_option_to_the_restart() {
    for kind in [InstallKind::PackageManaged, InstallKind::MacApp { bundle: PathBuf::from("/Applications/Shale.app") }] {
        let with = restart_plan(&own(None), &kind, true, None);
        let without = restart_plan(&own(None), &kind, false, None);
        assert_eq!(with.args.last(), Some(&OsString::from(WITHOUT_TABS_ARG)));
        assert_eq!(with.args[..with.args.len() - 1], without.args[..], "{kind:?}: the rest is the restart as it is");
        assert!(!without.args.contains(&OsString::from(WITHOUT_TABS_ARG)), "the plain start does not drop the tabs");
    }
}

// spec: CRASH-008
#[test]
fn crash_008_the_old_tab_list_is_kept_as_a_complete_copy_before_the_tabs_are_dropped() {
    let tmp = test_dir::TestDir::new("crash-008-copy");
    let copies = tmp.join("tab-copies");
    let state = serde_json::json!({ "version": 2, "panes": [{ "tabs": [{ "kind": "note", "path": "A.md" }] }], "tabs": [] });
    let vault = tmp.join("My vault");
    let path = tabs::keep_copy(&copies, &vault, &state, 1_234).expect("the copy is written");
    let text = crate::fsutil::read_to_string(&path).unwrap();
    let back: serde_json::Value = serde_json::from_str(&text).expect("it is whole JSON");
    assert_eq!(back["state"], state, "the whole list is in the copy");
    assert_eq!(back["vault"], vault.display().to_string());
    assert!(path.starts_with(&copies) && !path.starts_with(&*tmp.join("My vault")), "the copy is outside every vault");
    // a second copy of the same second is another file, and the first is as it was
    let second = tabs::keep_copy(&copies, &vault, &serde_json::json!({ "other": true }), 1_234).unwrap();
    assert_ne!(second, path);
    assert_eq!(crate::fsutil::read_to_string(&path).unwrap(), text);
    // a copy that cannot be written is an error: the caller then keeps the tabs
    let blocked = tmp.join("blocked");
    crate::fsutil::write_atomic(&blocked, b"a file").unwrap();
    assert!(tabs::keep_copy(&blocked.join("tab-copies"), &vault, &state, 1).is_err());
    // the request is taken once, and only by the thread that asked
    assert!(!tabs::take_without_tabs());
    tabs::ask_without_tabs();
    assert!(!std::thread::spawn(tabs::take_without_tabs).join().unwrap(), "another thread does not see it");
    assert!(tabs::take_without_tabs() && !tabs::take_without_tabs());
}

// spec: CRASH-007
#[test]
fn crash_007_a_start_from_the_crash_window_tells_which_run_crashed() {
    let after = |kind: &InstallKind, tabs| restart_plan(&own(None), kind, tabs, Some(1_765_900_000)).args;
    let option = [OsString::from(AFTER_CRASH_ARG), OsString::from("1765900000")];
    assert_eq!(after(&InstallKind::PackageManaged, false), [OsString::from(RESTARTED), option[0].clone(), option[1].clone()], "it is the restart of an update with the option after it");
    let mac = InstallKind::MacApp { bundle: PathBuf::from("/Applications/Shale.app") };
    assert_eq!(after(&mac, true)[2..], [OsString::from("--args"), OsString::from(RESTARTED), option[0].clone(), option[1].clone(), OsString::from(WITHOUT_TABS_ARG)], "after `--args` on macOS, the option of the tabs last");
    // without a run to name (a report that could not be read) the option says so: nothing that holds the lock can be told from the crashed one
    assert_eq!(restart_plan(&own(None), &InstallKind::PackageManaged, false, None).args, [OsString::from(RESTARTED), OsString::from(AFTER_CRASH_ARG), OsString::from("unknown")]);
}

// spec: CRASH-001
#[test]
fn crash_001_every_end_of_a_crash_goes_through_the_one_function_that_runs_no_exit_handler() {
    // the end itself is tried in a child process (app/crash_process_tests.rs); here only that every end of a crash goes through it
    let module: String = include_str!("mod.rs").lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
    assert_eq!(module.matches("process::exit").count(), 0, "no crash path calls the exit that runs handlers");
    assert_eq!(module.matches("end_now(EXIT_CODE)").count(), 1, "one place ends a crash");
}
