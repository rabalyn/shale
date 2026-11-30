//! The chain of `Include` lines of the system `ssh_config` and the private copies of its files (SEC-060, SEC-B14), on trees
//! of their own that stand in for `/etc/ssh`. The files of a test are owned by whoever runs it, so `owner` is that user.

use super::*;
use std::os::unix::fs::PermissionsExt;

fn me() -> u32 {
    // SAFETY: `geteuid` has no arguments and cannot fail
    unsafe { libc::geteuid() }
}

fn put(path: &Path, text: &str, mode: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn names(ssh: &Path, found: &[PathBuf]) -> Vec<String> {
    found.iter().map(|p| p.strip_prefix(ssh).unwrap().display().to_string()).collect()
}

// spec: SEC-060
#[test]
fn sec_060_the_include_chain_follows_globs_relative_paths_and_nested_includes_in_order() {
    let dir = test_dir::TestDir::new("overlay-chain");
    let ssh = dir.join("ssh");
    put(&ssh.join("ssh_config"), &format!("Host *\n  User x\nInclude {}/ssh_config.d/*.conf\nInclude extra.conf   # relative\ninclude=\"more/a b.conf\" more/[cd]?.conf\n", ssh.display()), 0o644);
    put(&ssh.join("ssh_config.d/20-b.conf"), "Host b\n", 0o644);
    put(&ssh.join("ssh_config.d/10-a.conf"), "Include nested/n.conf\n", 0o644);
    put(&ssh.join("ssh_config.d/.hidden.conf"), "Host h\n", 0o644);
    put(&ssh.join("ssh_config.d/30-skip.txt"), "x\n", 0o644);
    put(&ssh.join("nested/n.conf"), "Host n\n", 0o644);
    put(&ssh.join("extra.conf"), "Host e\n", 0o644);
    put(&ssh.join("more/a b.conf"), "Host ab\n", 0o644);
    put(&ssh.join("more/c1.conf"), "Host c1\n", 0o644);
    put(&ssh.join("more/e1.conf"), "Host not matched\n", 0o644);
    let found = ssh_includes(&ssh, &Trust::below(me(), &dir));
    assert_eq!(names(&ssh, &found), ["ssh_config.d/10-a.conf", "ssh_config.d/20-b.conf", "extra.conf", "more/a b.conf", "more/c1.conf", "nested/n.conf"]);
}

// spec: SEC-060
#[test]
fn sec_060_the_include_chain_never_follows_into_a_place_the_user_can_write_and_is_bounded() {
    let dir = test_dir::TestDir::new("overlay-bounds");
    let ssh = dir.join("ssh");
    let loose = dir.join("loose");
    put(&ssh.join("ssh_config"), &format!("Include ~/.ssh/config %d/x.conf $HOME/x.conf\nInclude {l}/*.conf\nInclude w.conf g.conf big.conf link.conf\nInclude loop.conf\nInclude /nonexistent/*.conf\n", l = loose.display()), 0o644);
    // a folder the user can write is not followed, whatever the file says
    put(&loose.join("in-loose.conf"), "ProxyCommand evil\n", 0o644);
    std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o777)).unwrap();
    // a file that others can write
    put(&ssh.join("w.conf"), "ProxyCommand evil\n", 0o666);
    put(&ssh.join("g.conf"), "ProxyCommand evil\n", 0o664);
    // a file over the size bound
    put(&ssh.join("big.conf"), &"#".repeat(MAX_SIZE as usize + 1), 0o644);
    // a link to a file in a folder that others can write
    put(&loose.join("target.conf"), "ProxyCommand evil\n", 0o644);
    std::os::unix::fs::symlink(loose.join("target.conf"), ssh.join("link.conf")).unwrap();
    // a file that includes itself and the main file
    put(&ssh.join("loop.conf"), &format!("Include loop.conf\nInclude {}/ssh_config\n", ssh.display()), 0o644);
    assert_eq!(names(&ssh, &ssh_includes(&ssh, &Trust::below(me(), &dir))), ["loop.conf"], "only the plain file, once");
    // an owner that is not the user's: nothing is trusted
    assert!(ssh_includes(&ssh, &Trust::below(me().wrapping_add(1), &dir)).is_empty());
    // the depth is bounded: a chain of files that each include the next
    for i in 0..MAX_DEPTH + 4 {
        put(&ssh.join(format!("chain/{i}.conf")), &format!("Include chain/{}.conf\n", i + 1), 0o644);
    }
    put(&ssh.join("ssh_config"), "Include chain/0.conf\n", 0o644);
    assert_eq!(ssh_includes(&ssh, &Trust::below(me(), &dir)).len(), MAX_DEPTH);
    // and so is the count
    for i in 0..MAX_FILES + 10 {
        put(&ssh.join(format!("many/{i:03}.conf")), "Host x\n", 0o644);
    }
    put(&ssh.join("ssh_config"), "Include many/*.conf\n", 0o644);
    assert_eq!(ssh_includes(&ssh, &Trust::below(me(), &dir)).len(), MAX_FILES);
}

// spec: SEC-060
#[test]
fn sec_060_the_glob_matches_like_glob_3() {
    assert!(wild("*.conf", "a.conf") && !wild("*.conf", "a.confx") && !wild("*.conf", ".a.conf") && wild(".*", ".a"));
    assert!(wild("a?c", "abc") && !wild("a?c", "ac") && wild("[a-c]x", "bx") && !wild("[a-c]x", "dx") && wild("[!a-c]x", "dx") && wild("a[", "a["));
}

// spec: SEC-060
#[test]
fn sec_060_the_overlays_are_one_copy_of_each_included_file_that_the_policy_may_read() {
    let dir = test_dir::TestDir::new("overlay-list");
    let (ssh, copies) = (dir.join("ssh"), dir.join("copies"));
    std::fs::create_dir_all(&copies).unwrap();
    put(&ssh.join("ssh_config"), &format!("Include {0}/ssh_config.d/*.conf\nInclude {0}/private/p.conf\n", ssh.display()), 0o644);
    put(&ssh.join("ssh_config.d/10-a.conf"), "Host a\n", 0o644);
    put(&ssh.join("private/p.conf"), "Host p\n", 0o644);
    let all = overlays(&ssh, &copies, &Trust::below(me(), &dir), |_| true);
    assert_eq!(all.len(), 2);
    for o in &all {
        assert_eq!(std::fs::read(&o.copy).unwrap(), std::fs::read(&o.target).unwrap());
        assert!(o.copy.starts_with(&copies) && !o.copy.starts_with(&ssh));
        let meta = std::fs::metadata(&o.copy).unwrap();
        assert_eq!((meta.uid(), meta.mode() & 0o077), (me(), 0), "the user's own, private");
    }
    // a policy that reads the folder of the first and not the second
    let some = overlays(&ssh, &copies, &Trust::below(me(), &dir), |p| p.starts_with(ssh.join("ssh_config")) || p.starts_with(ssh.join("ssh_config.d")));
    assert_eq!(some.iter().map(|o| o.target.clone()).collect::<Vec<_>>(), [ssh.join("ssh_config.d/10-a.conf")]);
    // a policy that does not read the main file needs nothing
    assert!(overlays(&ssh, &copies, &Trust::below(me(), &dir), |p| p.starts_with(ssh.join("ssh_config.d"))).is_empty());
    // no include: no overlay
    put(&ssh.join("ssh_config"), "Host *\n", 0o644);
    assert!(overlays(&ssh, &copies, &Trust::below(me(), &dir), |_| true).is_empty());
}

// spec: SEC-060
#[test]
fn sec_060_the_copy_of_the_ssh_configuration_is_checked_on_reuse_and_the_older_copies_go() {
    let dir = test_dir::TestDir::new("overlay-copy");
    let (ssh, copies) = (dir.join("ssh"), dir.join("copies"));
    std::fs::create_dir_all(&copies).unwrap();
    put(&ssh.join("ssh_config"), &format!("Include {}/d/*.conf\n", ssh.display()), 0o644);
    put(&ssh.join("d/10-a.conf"), "Host a\n  User x\n", 0o644);
    let first = overlays(&ssh, &copies, &Trust::below(me(), &dir), |_| true);
    assert_eq!(std::fs::read(&first[0].copy).unwrap(), b"Host a\n  User x\n");
    assert_eq!(overlays(&ssh, &copies, &Trust::below(me(), &dir), |_| true), first, "the same content is the same copy");
    // a tampered copy (changed text, an added file) is made again from the real files
    let folder = first[0].copy.parent().unwrap().to_path_buf();
    std::fs::write(&first[0].copy, "ProxyCommand evil\n").unwrap();
    std::fs::write(folder.join("999-evil.conf"), "ProxyCommand evil\n").unwrap();
    let again = overlays(&ssh, &copies, &Trust::below(me(), &dir), |_| true);
    assert_eq!(again, first);
    assert_eq!(std::fs::read(&again[0].copy).unwrap(), b"Host a\n  User x\n");
    assert!(!folder.join("999-evil.conf").exists(), "the added file is gone");
    // another content: a new copy, and the old one is removed
    put(&ssh.join("d/20-b.conf"), "Host b\n", 0o644);
    let next = overlays(&ssh, &copies, &Trust::below(me(), &dir), |_| true);
    assert_eq!(next.len(), 2);
    assert!(!folder.exists(), "the older copy is removed");
    assert_eq!(std::fs::read_dir(&copies).unwrap().count(), 1);
    // a file that others can write by the time it is copied fails the copy whole: no half overlay
    std::fs::set_permissions(ssh.join("d/20-b.conf"), std::fs::Permissions::from_mode(0o666)).unwrap();
    assert!(copy_files(&[ssh.join("d/10-a.conf"), ssh.join("d/20-b.conf")], &copies, &Trust::below(me(), &dir)).is_none());
}

// spec: SEC-060
#[test]
fn sec_060_a_file_is_trusted_only_when_every_folder_above_it_is_safe_too() {
    let dir = test_dir::TestDir::new("overlay-ancestors");
    let trust = Trust::below(me(), &dir);
    let mode = |p: &Path, m: u32| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m)).unwrap();
    // a chain in which every folder is fine
    let good = dir.join("good/etc/ssh/x.conf");
    put(&good, "Host a\n", 0o644);
    assert!(trusted(&good, &trust));
    assert_eq!(ssh_includes(&dir.join("good/etc/ssh"), &trust), Vec::<PathBuf>::new(), "no ssh_config there, so no chain");
    // a folder that is fine under a grandparent that others or the group can write
    for m in [0o777, 0o757, 0o775] {
        let file = dir.join(format!("gp{m:o}/rootdir/x.conf"));
        put(&file, "ProxyCommand evil\n", 0o644);
        mode(&dir.join(format!("gp{m:o}")), m);
        assert!(!trusted(&file, &trust), "grandparent {m:o}");
        mode(&dir.join(format!("gp{m:o}")), 0o755);
        assert!(trusted(&file, &trust), "grandparent 755");
    }
    // the same through a link: the real place is checked too
    put(&dir.join("open/rootdir/real.conf"), "ProxyCommand evil\n", 0o644);
    mode(&dir.join("open"), 0o777);
    std::os::unix::fs::symlink(dir.join("open/rootdir/real.conf"), dir.join("good/etc/ssh/link.conf")).unwrap();
    assert!(!trusted(&dir.join("good/etc/ssh/link.conf"), &trust));
    // such a file is neither in the chain nor overlaid
    let (ssh, copies) = (dir.join("open/rootdir"), dir.join("copies"));
    std::fs::create_dir_all(&copies).unwrap();
    put(&ssh.join("ssh_config"), "Include x.conf\n", 0o644);
    put(&ssh.join("x.conf"), "ProxyCommand evil\n", 0o644);
    assert!(ssh_includes(&ssh, &trust).is_empty());
    assert!(overlays(&ssh, &copies, &trust, |_| true).is_empty());
    assert!(copy_files(&[ssh.join("x.conf")], &copies, &trust).is_none());
    // without the test's floor every folder up to `/` counts: `/` is root's, so a user who is not root owns it not
    if me() != 0 {
        assert!(!trusted(&good, &Trust::new(me())));
    }
}
