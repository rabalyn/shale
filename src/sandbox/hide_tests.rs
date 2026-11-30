//! The pure parts of the hidden roots (SEC-060, SEC-B13 I-14): which roots there are, what is bound back below them, the
//! decision when the system has no namespaces, the texts of the support line, and the scan that keeps the test hook out of
//! a release build. The real thing against the kernel is in `sandbox_tests.rs`.

use super::*;
use crate::sandbox::{imp, Policy};

fn p(s: &str) -> PathBuf {
    PathBuf::from(s)
}

// spec: SEC-060
#[test]
fn sec_060_a_policy_with_sockets_is_hidden_from_the_desktop_where_namespaces_work_and_is_open_where_they_do_not() {
    assert_eq!(decide(false, true), Hiding::Unused, "no socket allowed: the seccomp filter refuses them, nothing to hide");
    assert_eq!(decide(false, false), Hiding::Unused);
    assert_eq!(decide(true, true), Hiding::Hidden);
    assert_eq!(decide(true, false), Hiding::Open, "user namespaces are off: the C5 behaviour, and the support line says so");
    assert_eq!(hiding_of(&Policy::default()), Hiding::Unused, "a policy without a socket is never hidden, whatever the system does");
}

// spec: SEC-060
#[test]
fn sec_060_the_hidden_roots_are_run_tmp_the_home_and_the_runtime_folder_and_the_outermost_covers_the_rest() {
    let all = root_candidates(vec![p("/home/u")], Some(p("/run/user/1000")), Some(p("/var/tmp/t")), vec![p("/x/extra")]);
    assert_eq!(all, [p("/run"), p("/var/run"), p("/tmp"), p("/home/u"), p("/run/user/1000"), p("/var/tmp/t"), p("/x/extra")]);
    // the temp folder (`TMPDIR`): below /tmp or the home it is covered by that root, elsewhere it is a root of its own, `/` is none
    let roots = collapse(vec![p("/run"), p("/tmp"), p("/home/u"), p("/var/tmp/t"), p("/tmp/shale-land-tmp-1"), p("/home/u/.cache/t")]);
    assert_eq!(roots, [p("/run"), p("/tmp"), p("/home/u"), p("/var/tmp/t")]);
    assert_eq!(temp_root(p("/")), None);
    assert_eq!(temp_root(p("relative")), None);
    assert_eq!(temp_root(p("/var/tmp/t")), Some(p("/var/tmp/t")));
    let roots = collapse(vec![p("/run/user/1000"), p("/home/u"), p("/run"), p("/tmp"), p("/run"), p("/tmp/x/hidden")]);
    assert_eq!(roots, [p("/run"), p("/tmp"), p("/home/u")], "the runtime folder lies below /run, a folder below /tmp is covered with it, a duplicate is one");
    // the real list: `/var/run` is a link to `/run` on most systems and is then not a root of its own; the roots are resolved folders
    let real = hidden_roots();
    assert!(real.iter().all(|r| r.is_absolute() && r.is_dir() && std::fs::canonicalize(r).unwrap() == *r), "{real:?}");
    assert!(real.iter().zip(real.iter().skip(1)).all(|(a, b)| !b.starts_with(a)), "no root below another: {real:?}");
    if let Ok(tmp) = std::fs::canonicalize("/tmp") {
        assert!(real.iter().any(|r| tmp.starts_with(r)), "/tmp is covered: {real:?}");
    }
}

// spec: SEC-060
#[test]
fn sec_060_below_a_hidden_root_only_the_places_of_the_policy_and_its_sockets_are_bound_back() {
    let dir = test_dir::TestDir::new("hide-plan");
    let root = std::fs::canonicalize(dir.path()).unwrap();
    for d in ["lib", "lib/sub", "data", "work", "run/agent", "elsewhere"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    std::fs::write(root.join("conf"), "c").unwrap();
    let socket = root.join("run/agent/s.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let policy = Policy {
        read: vec![root.join("lib"), root.join("lib/sub"), root.join("conf"), root.join("missing"), p("/usr")],
        write: vec![root.join("work"), root.join("lib/sub")],
        unix_sockets: vec![socket.clone(), root.join("run/agent")],
        ..Policy::default()
    };
    let plan = Plan::build(&policy, std::slice::from_ref(&root));
    let bound = plan.bound();
    let has = |rel: &str| bound.contains(&root.join(rel));
    assert!(has("lib") && has("conf") && has("work"), "what the policy names is bound back: {bound:?}");
    assert!(has("lib/sub"), "a folder inside a read folder that is written is bound again, read-write: {bound:?}");
    assert!(has("run/agent"), "the socket folder: {bound:?}");
    assert!(!bound.contains(&socket), "a socket inside a folder that is bound read-write is seen through it: {bound:?}");
    assert!(!has("data") && !has("elsewhere") && !has("missing"), "the rest, and what is not there, is not: {bound:?}");
    assert!(!bound.iter().any(|b| b == Path::new("/usr")), "a place outside the roots needs nothing: {bound:?}");
    // a root that is itself a place of the policy is bound back whole
    let whole = Plan::build(&Policy { read: vec![root.clone()], ..Policy::default() }, std::slice::from_ref(&root));
    assert_eq!(whole.bound(), std::slice::from_ref(&root));
    // a link in the name is followed to the real place
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("data"), root.join("link")).unwrap();
        let through = Plan::build(&Policy { read: vec![root.join("link")], ..Policy::default() }, std::slice::from_ref(&root));
        assert_eq!(through.bound(), [root.join("data")]);
    }
}

// spec: SEC-061
#[test]
fn sec_061_the_support_line_says_that_the_desktops_sockets_are_reachable_where_user_namespaces_are_off() {
    let ok = imp::support_of(7, true, true, true);
    assert_eq!(ok.missing, None, "{ok:?}");
    assert!(ok.how.contains("the desktop's sockets hidden") && ok.describe().starts_with("confined (Landlock ABI 7"), "{}", ok.describe());
    let off = imp::support_of(7, false, false, true);
    assert_eq!(off.describe(), "partly confined (Landlock ABI 7, abstract sockets and signals scoped, unix sockets refused; unix sockets of the desktop are reachable: user namespaces are off)");
    assert!(off.files && off.network, "the files and the network are still kept");
    let old = imp::support_of(3, false, false, true);
    let missing = old.missing.unwrap();
    assert!(missing.contains("the network is not stopped") && missing.ends_with("user namespaces are off"), "both reasons: {missing}");
    assert!(!old.network);
}

// spec: SEC-060
#[test]
fn sec_060_the_roots_cannot_be_changed_in_a_release_build_by_an_env_var_a_setting_or_a_flag() {
    let source = include_str!("hide.rs");
    let (production, rest) = source.split_once("// === test hook ===").expect("the hook has its marker");
    // before the marker (the whole of the production code) nothing names the hook's state or its entry point
    for name in ["TEST_HIDDEN", "hide_in_tests", "HiddenInTests", "test_hook"] {
        assert!(!production.contains(name), "{name} is in the production code of hide.rs");
    }
    // and the hook itself is compiled in test builds only
    let hook: Vec<&str> = rest.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("///") && !l.starts_with("//")).collect();
    for (i, line) in hook.iter().enumerate() {
        if line.starts_with("pub use") || line.starts_with("mod test_hook") || line.starts_with("fn test_roots") {
            let attribute = hook[..i].iter().rev().find(|l| l.starts_with("#[")).unwrap_or(&"");
            assert!(attribute.starts_with("#[cfg(test)]") || attribute.starts_with("#[cfg(not(test))]") || attribute.starts_with("#[path"), "`{line}` has no test-only attribute: {attribute}");
        }
    }
    // the list of the roots reads two variables by name, `HOME` and `XDG_RUNTIME_DIR` (the system's temp folder, `TMPDIR`, comes through `std::env::temp_dir`), and nothing else
    let roots_fn = production.split("pub fn hidden_roots()").nth(1).and_then(|f| f.split("\n}\n").next()).expect("hidden_roots");
    let vars: Vec<&str> = roots_fn.split("var_os(\"").skip(1).filter_map(|s| s.split('"').next()).collect();
    assert_eq!(vars, ["HOME", "XDG_RUNTIME_DIR"], "{roots_fn}");
    assert!(!production.contains("env::var(") && !production.contains("cfg!(feature"), "no other variable and no feature flag");
    // the other crate-wide sources do not call the hook either
    let sandbox = include_str!("../sandbox.rs");
    assert!(!sandbox.contains("hide_in_tests"), "sandbox.rs does not use the hook");
}

// spec: SEC-060
#[test]
fn sec_060_the_copy_of_the_ssh_configuration_is_checked_on_reuse_and_the_older_copies_go() {
    let dir = test_dir::TestDir::new("hide-sshconf");
    let (real, root) = (dir.join("ssh_config.d"), dir.join("copies"));
    std::fs::create_dir_all(&real).unwrap();
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(real.join("10-a.conf"), "Host a\n  User x\n").unwrap();
    let first = Plan::private_copy_for_tests(&real, &root).unwrap();
    assert_eq!(std::fs::read(first.join("10-a.conf")).unwrap(), b"Host a\n  User x\n");
    assert_eq!(Plan::private_copy_for_tests(&real, &root).unwrap(), first, "the same content is the same copy");
    // a tampered copy (changed text, an added file) is made again from the real files
    std::fs::write(first.join("10-a.conf"), "ProxyCommand evil\n").unwrap();
    std::fs::write(first.join("99-evil.conf"), "ProxyCommand evil\n").unwrap();
    let again = Plan::private_copy_for_tests(&real, &root).unwrap();
    assert_eq!(again, first);
    assert_eq!(std::fs::read(again.join("10-a.conf")).unwrap(), b"Host a\n  User x\n");
    assert!(!again.join("99-evil.conf").exists(), "the added file is gone");
    // another content: a new copy, and the old one is removed
    std::fs::write(real.join("20-b.conf"), "Host b\n").unwrap();
    let next = Plan::private_copy_for_tests(&real, &root).unwrap();
    assert_ne!(next, first);
    assert!(!first.exists(), "the older copy is removed");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
}
