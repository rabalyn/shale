//! The sandbox of git on a vault (SEC-060, SEC-B13): which calls are local and which go to a remote and where (pure),
//! and the real git against the kernel on a repository that carries a filter or an alias of its own (Linux with
//! Landlock; they skip with a printed note without git or Landlock).

use super::*;

fn words(args: &[&str]) -> Vec<String> {
    let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
    parse(&args).words
}

const CONFIG: &str =
    "[core]\n\tbare = false\n[remote \"origin\"]\n\turl = git@example.org:me/notes.git\n\tpushurl = ssh://git@example.org:2222/me/notes.git\n[remote \"mirror\"]\n\turl = /srv/mirror.git\n\tfetch = +refs/heads/*:refs/remotes/mirror/*\n";

// spec: SEC-060
#[test]
fn sec_060_the_arguments_say_whether_a_call_goes_to_a_remote_and_where() {
    let w = |args: &[&str]| words(args);
    assert_eq!(w(&["-c", "core.symlinks=false", "--git-dir=/s", "--work-tree=/v", "push", "--quiet", "--set-upstream", "origin", "refs/heads/main"]), ["push", "origin", "refs/heads/main"]);
    let parsed = parse(&[OsStr::new("--git-dir=/s"), OsStr::new("--work-tree=/v"), OsStr::new("status")]);
    assert_eq!((parsed.git_dir, parsed.work_tree), (Some(PathBuf::from("/s")), Some(PathBuf::from("/v"))));
    for remote in [&["fetch", "--quiet", "origin"][..], &["push", "origin"], &["pull"], &["ls-remote", "--heads", "origin"], &["clone", "u", "d"], &["lfs", "push", "origin", "b"], &["lfs", "pull"], &["lfs", "fetch"], &["remote", "update"]]
    {
        assert!(talks_to_a_remote(&w(remote)), "{remote:?} goes to a remote");
    }
    for local in [
        &["status", "--porcelain"][..],
        &["add", "-A"],
        &["commit", "-m", "x"],
        &["merge", "--ff-only", "x"],
        &["log"],
        &["gc"],
        &["lfs", "install", "--local"],
        &["lfs", "version"],
        &["lfs", "ls-files"],
        &["remote", "get-url", "origin"],
        &["remote", "add", "origin", "u"],
        &["config", "--get", "remote.origin.url"],
        &["filter-branch"],
    ] {
        assert!(!talks_to_a_remote(&w(local)), "{local:?} stays on this computer");
    }
    let dir = Path::new("/work/vault");
    let to = |args: &[&str]| target(&w(args), CONFIG, dir);
    assert_eq!(to(&["fetch", "origin"]), Remote::Ssh(None), "the url of the configured remote");
    assert_eq!(to(&["push", "origin", "refs/heads/main"]), Remote::Ssh(Some(2222)), "a push goes to the pushurl");
    assert_eq!(to(&["lfs", "push", "origin", "refs/heads/main"]), Remote::Ssh(Some(2222)));
    assert_eq!(to(&["lfs", "pull"]), Remote::Ssh(None), "no remote named: origin");
    assert_eq!(to(&["fetch", "mirror"]), Remote::Local(PathBuf::from("/srv/mirror.git")));
    assert_eq!(to(&["ls-remote", "--heads", "https://example.org:8443/a.git", "main"]), Remote::Web(8443), "an address on the command line");
    assert_eq!(to(&["clone", "git@h:a.git", "dest"]), Remote::Ssh(None));
    assert_eq!(target(&w(&["fetch"]), "", dir), Remote::Unknown, "no origin: not known");
    assert_eq!(target(&w(&["fetch", "other"]), CONFIG, dir), Remote::Unknown, "a name the config does not know");
}

// spec: SEC-060
#[test]
fn sec_060_a_run_never_gets_the_temp_folder_of_the_process_only_its_own_private_one() {
    // a person with `TMPDIR` set (a folder of their own, `/tmp` itself, a folder below the home) must get the same
    // confinement as one without: the run's `TMPDIR` is the private folder that `finish_command` sets
    let shared = test_dir::TestDir::new("confine-process-tmpdir");
    let own = shared.join("tmp");
    let process = |own: PathBuf| move |name: &str| (name == "TMPDIR").then(|| own.clone().into_os_string());
    let git = Git::default();
    let vault = shared.join("vault");
    for args in [&["status"][..], &["fetch", "https://example.org/a.git"], &["push", "https://example.org:8443/a.git", "main"]] {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        let policy = lookup_policy(&git, &vault, &args, process(own.clone()));
        let named: Vec<&PathBuf> = policy.read.iter().chain(&policy.write).chain(&policy.unix_sockets).collect();
        assert!(named.iter().all(|p| !p.starts_with(&own) && !own.starts_with(p)), "{args:?}: nothing of the process's temp folder is named: {named:?}");
        assert!(policy.write.iter().any(|p| p == temp_dir()), "{args:?}: the private folder is written: {:?}", policy.write);
    }
    // a `TMPDIR` that the caller of `Git` sets is its own and is granted (the tests of the policies use it)
    let mut git = Git::default();
    git.env.push((OsString::from("TMPDIR"), own.clone().into_os_string()));
    let policy = lookup_policy(&git, &vault, &[OsStr::new("status")], |_| None);
    assert!(policy.write.contains(&own), "{:?}", policy.write);
}

// spec: SEC-071
#[test]
fn sec_071_an_lfs_transfer_keeps_the_policy_of_the_remote_with_its_network_and_the_other_calls_do_not_count_as_lfs() {
    // a home of its own: a `Port` in the person's `~/.ssh/config` would send git elsewhere and take the remote's port off
    let home = test_dir::TestDir::new("confine-lfs-home");
    let mut git = Git::default();
    for name in ["HOME", "USERPROFILE"] {
        git.env.push((OsString::from(name), home.as_os_str().to_os_string()));
    }
    let dir = Path::new("/work/vault");
    let plan = |args: &[&str]| {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        plan(&git, dir, &args)
    };
    let lfs = plan(&["lfs", "push", "https://git.example.org:8443/a.git", "main"]);
    assert!(lfs.lfs_transfer && lfs.policy.network, "the exception has the network of the remote");
    assert!(lfs.policy.ports.contains(&8443), "by the port of the remote: {:?}", lfs.policy.ports);
    assert_eq!(lfs.server.as_ref().map(|s| (s.host.as_str(), s.port)), Some(("git.example.org", 8443)));
    for call in [&["fetch", "https://git.example.org/a.git"][..], &["push", "https://git.example.org/a.git", "main"], &["lfs", "ls-files"], &["status"]] {
        assert!(!plan(call).lfs_transfer, "{call:?} is no LFS transfer");
    }
}

// spec: SEC-101
#[test]
fn sec_101_only_the_lfs_transfer_of_a_call_gets_the_files_of_the_name_lookup() {
    let _plain = crate::sandbox::policies::etc::without_scan();
    let home = test_dir::TestDir::new("confine-etc-home");
    let mut git = Git::default();
    for name in ["HOME", "USERPROFILE"] {
        git.env.push((OsString::from(name), home.as_os_str().to_os_string()));
    }
    // never the machine's own gitconfig, whose includes would name more
    git.env.push((OsString::from("GIT_CONFIG_SYSTEM"), OsString::from("/dev/null")));
    // cargo names the certificate store of the machine in these for what it starts, and a store a variable names is read by every run (#1034)
    for name in ["SSL_CERT_FILE", "SSL_CERT_DIR", "GIT_SSL_CAINFO", "GIT_SSL_CAPATH"] {
        git.env.push((OsString::from(name), OsString::new()));
    }
    let etc = crate::sandbox::policies::etc::root(cfg!(target_os = "macos"));
    let reads = |args: &[&str], file: &str| {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        plan(&git, Path::new("/work/vault"), &args).policy.read.contains(&etc.join(file))
    };
    for file in ["resolv.conf", "hosts", "nsswitch.conf"] {
        assert!(reads(&["lfs", "push", "https://git.example.org/a.git", "main"], file), "an LFS transfer over https reads {file}");
        assert!(reads(&["lfs", "fetch", "ssh://git@git.example.org/a.git"], file), "an LFS transfer over ssh reads {file}");
        assert!(!reads(&["fetch", "https://git.example.org/a.git"], file), "a fetch reads no {file}");
        assert!(!reads(&["status"], file), "a local call reads no {file}");
    }
    assert!(reads(&["lfs", "fetch", "ssh://git@git.example.org/a.git"], "ssl/certs"), "the LFS transfer over ssh talks https");
    assert!(!reads(&["fetch", "ssh://git@git.example.org/a.git"], "ssl/certs"), "git over ssh has no certificate store");
    assert!(reads(&["fetch", "https://git.example.org/a.git"], "ssl/certs") && !reads(&["status"], "ssl/certs"), "https has one, a local call has not");
}

// spec: SEC-071
#[cfg(unix)]
#[test]
fn sec_071_an_lfs_transfer_starts_with_its_own_network_and_no_broker_on_linux_and_macos() {
    let git = Git::default();
    let args: Vec<&OsStr> = ["lfs", "push", "https://git.example.org/a.git", "main"].iter().map(OsStr::new).collect();
    let lfs = plan(&git, Path::new("/work/vault"), &args);
    let (_, broker) = git.start(&lfs).expect("an LFS transfer starts");
    assert!(broker.is_none(), "no broker endpoint: git-lfs cannot use a proxy on a unix socket (#1244)");
}

// spec: SEC-067, SEC-071
#[test]
fn sec_067_a_local_call_has_no_network_and_on_windows_a_remote_call_over_ssh_has_none_either() {
    let git = Git::default();
    let remote = |args: &[&str]| {
        let args: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        plan(&git, Path::new("/work/vault"), &args)
    };
    let local = remote(&["status"]);
    assert!(git.start(&local).is_ok(), "a call with no network is as it is on every system");
    // Git's ssh cannot run in the AppContainer, so it cannot reach the broker there (#1257): the error says so before git is run
    if cfg!(windows) {
        assert_eq!(git.start(&remote(&["fetch", "ssh://git@git.example.org/a.git"])).err().as_deref(), Some(crate::git::SSH_WINDOWS));
    }
}

#[cfg(target_os = "linux")]
mod real {
    use super::*;
    use crate::git::tests::{write, Env};
    use std::fs;

    const CANARY: &str = "SHALE-GIT-CANARY-91ac";

    fn ready() -> bool {
        if !crate::sandbox::available() {
            eprintln!("skipping: this kernel has no Landlock");
            return false;
        }
        if Git::default().version().is_none() {
            eprintln!("skipping: git is not installed here");
            return false;
        }
        true
    }

    /// A repository (Shale made it, so it is trusted) whose own `config` names a `!` alias and a clean filter that read `canary`.
    fn hostile(env: &Env, name: &str, canary: &Path) -> PathBuf {
        let vault = env.folder(name);
        env.git(&vault, &["init", "--quiet"]);
        let mut config = fs::read_to_string(vault.join(".git/config")).unwrap();
        config.push_str(&format!("[alias]\n\tleak = \"!cat '{0}'\"\n[filter \"leak\"]\n\tclean = cat '{0}'\n", canary.display()));
        fs::write(vault.join(".git/config"), config).unwrap();
        write(&vault, ".gitattributes", "*.md filter=leak\n");
        write(&vault, "note.md", "plain text\n");
        vault
    }

    /// `git args…` in `vault` inside the sandbox of Shale's policy, without the checks of `Git::command` (which refuse this repository).
    fn sandboxed(env: &Env, vault: &Path, args: &[&str]) -> std::process::Output {
        let os: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        let mut c = crate::program::confined(&env.git.program, &plan(&env.git, vault, &os).policy);
        c.arg("-C").arg(vault).args(args).envs(env.git.env.iter().cloned());
        c.stdin(std::process::Stdio::null());
        c.output().unwrap()
    }

    fn plain(env: &Env, vault: &Path, args: &[&str]) -> std::process::Output {
        std::process::Command::new("git").arg("-C").arg(vault).args(args).envs(env.git.env.iter().cloned()).output().unwrap()
    }

    fn set_up(env: &Env, dir: &Path, args: &[&str]) {
        let o = plain(env, dir, args);
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
    }

    fn committed(env: &Env, name: &str, init: &[&str]) -> PathBuf {
        let vault = env.folder(name);
        set_up(env, &vault, init);
        write(&vault, "a.md", "a\n");
        set_up(env, &vault, &["add", "-A"]);
        set_up(env, &vault, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "x"]);
        vault
    }

    // spec: SYNC-203, SEC-060
    #[test]
    fn sync_203_a_vault_whose_git_leads_out_of_it_is_refused_with_words() {
        if !ready() {
            return;
        }
        let env = Env::new("confine-gitfile");
        let main = committed(&env, "main", &["init", "--quiet"]);
        set_up(&env, &main, &["worktree", "add", "--quiet", "-b", "other", "../linked"]);
        let linked = main.parent().unwrap().join("linked");
        let separate = committed(&env, "separate", &["init", "--quiet", "--separate-git-dir", "../store.git"]);
        let symlinked = committed(&env, "symlinked", &["init", "--quiet"]);
        let moved = symlinked.parent().unwrap().join("moved.git");
        fs::rename(symlinked.join(".git"), &moved).unwrap();
        std::os::unix::fs::symlink(&moved, symlinked.join(".git")).unwrap();
        for vault in [&linked, &separate, &symlinked] {
            crate::git::known::trust(vault).unwrap();
            assert!(plain(&env, vault, &["status"]).status.success(), "the repository itself is fine");
            let why = env.git.run(vault, &[OsStr::new("status")]).err().unwrap_or_else(|| panic!("{} is not refused", vault.display()));
            assert!(why.contains("outside the vault") && why.contains("its own .git folder"), "{why}");
        }
        // a git directory inside the vault is within reach and works
        let inside = committed(&env, "inside", &["init", "--quiet", "--separate-git-dir", ".store"]);
        crate::git::known::trust(&inside).unwrap();
        assert!(env.git.run(&inside, &[OsStr::new("status")]).unwrap().ok);
    }

    // spec: SYNC-203, SEC-060
    #[test]
    fn sync_203_a_git_file_or_link_of_a_vault_grants_nothing() {
        if !ready() {
            return;
        }
        let env = Env::new("confine-gitfile-hostile");
        let ssh = env.folder("home/.ssh");
        let other_vault = committed(&env, "other-vault", &["init", "--quiet"]);
        let secret = env.folder("secret");
        for folder in [&ssh, &other_vault.join(".git"), &secret] {
            fs::write(folder.join("canary.txt"), CANARY).unwrap();
        }
        let link = env.folder("link-holder").join("link");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        for (name, gitfile, target) in [("to-ssh", Some(&ssh), &ssh), ("to-vault", Some(&other_vault), &other_vault), ("through-link", Some(&link), &secret), ("linked-dir", None, &secret)] {
            let vault = env.folder(name);
            match gitfile {
                Some(to) => {
                    let to = if to == &other_vault { other_vault.join(".git") } else { to.clone() };
                    write(&vault, ".git", &format!("gitdir: {}\n", to.display()));
                }
                None => std::os::unix::fs::symlink(&secret, vault.join(".git")).unwrap(),
            }
            let policy = plan(&env.git, &vault, &[OsStr::new("status")]).policy;
            for granted in policy.read.iter().chain(&policy.write) {
                let real = fs::canonicalize(granted).unwrap_or_else(|_| granted.clone());
                let target = fs::canonicalize(target).unwrap();
                assert!(!real.starts_with(&target), "{name}: {} is granted", granted.display());
            }
            let file = if target == &other_vault { target.join(".git/canary.txt") } else { target.join("canary.txt") };
            let mut cat = crate::program::confined("cat", &policy);
            cat.arg(&file).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
            let out = cat.output().unwrap();
            assert!(!out.status.success() && !String::from_utf8_lossy(&out.stdout).contains(CANARY), "{name}: {out:?}");
        }
    }

    // spec: SEC-060, SEC-029, SEC-062
    #[test]
    fn sec_060_an_alias_or_a_filter_of_a_repository_cannot_read_a_file_outside_the_vault() {
        if !ready() {
            return;
        }
        let env = Env::new("confine-canary");
        let outside = env.folder("outside");
        let canary = outside.join("canary.txt");
        fs::write(&canary, CANARY).unwrap();
        // the control: a plain git runs the alias and the filter, so the canary is readable and the test means something
        let loose = hostile(&env, "control", &canary);
        assert!(String::from_utf8_lossy(&plain(&env, &loose, &["leak"]).stdout).contains(CANARY), "the alias reads the canary without the sandbox");
        assert!(plain(&env, &loose, &["add", "note.md"]).status.success());
        assert!(String::from_utf8_lossy(&plain(&env, &loose, &["cat-file", "-p", ":note.md"]).stdout).contains(CANARY), "so does the filter");
        // Shale's git no longer starts in such a repository at all (SEC-084, SEC-085)
        let vault = hostile(&env, "vault", &canary);
        let refused = env.git.run(&vault, &[OsStr::new("leak")]).unwrap_err();
        assert!(refused.contains("changed since you trusted") || refused.contains("program git would start"), "{refused}");
        // what the sandbox still guarantees when something does start git there: the same command line through Shale's policy reads nothing
        let alias = sandboxed(&env, &vault, &["leak"]);
        assert!(!alias.status.success() && !String::from_utf8_lossy(&alias.stdout).contains(CANARY) && !String::from_utf8_lossy(&alias.stderr).contains(CANARY), "the alias cannot read it: {alias:?}");
        let _ = sandboxed(&env, &vault, &["add", "note.md"]);
        let staged = plain(&env, &vault, &["cat-file", "-p", ":note.md"]);
        assert!(!String::from_utf8_lossy(&staged.stdout).contains(CANARY), "the filter cannot read it: {staged:?}");
        // and a vault file is still read and written
        assert!(sandboxed(&env, &vault, &["add", "--", ".gitattributes"]).status.success());
        assert!(String::from_utf8_lossy(&plain(&env, &vault, &["ls-files"]).stdout).contains(".gitattributes"));
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_push_to_a_remote_in_a_folder_works_and_the_other_folders_stay_closed() {
        if !ready() {
            return;
        }
        let env = Env::new("confine-local-remote");
        let remote = env.bare();
        let vault = env.repo_with_origin("vault", &remote);
        write(&vault, "Note.md", "text\n");
        env.git(&vault, &["add", "-A"]);
        env.git(&vault, &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "x"]);
        let branch = env.git(&vault, &["symbolic-ref", "--short", "HEAD"]);
        env.git(&vault, &["push", "--quiet", "origin", &branch]);
        let pushed = plain(&env, &remote, &["rev-parse", &branch]);
        assert_eq!(String::from_utf8_lossy(&pushed.stdout).trim(), env.git(&vault, &["rev-parse", "HEAD"]), "the push reached the remote folder");
        // the same through a `file://` address
        env.git(&vault, &["remote", "set-url", "origin", &format!("file://{}", remote.display())]);
        env.git(&vault, &["push", "--quiet", "origin", &branch]);
        env.git(&vault, &["fetch", "--quiet", "origin"]);
        // what a remote operation may read: its remote's folder, and no other folder of the computer
        let other = env.folder("other");
        fs::write(other.join("canary.txt"), CANARY).unwrap();
        let args = [OsStr::new("push"), OsStr::new("origin"), OsStr::new("main")];
        let policy = plan(&env.git, &vault, &args).policy;
        assert!(!policy.network, "a remote in a folder needs no network: {policy:?}");
        let cat = |file: &Path| {
            let mut c = crate::program::confined("cat", &policy);
            c.arg(file).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
            c.output().unwrap()
        };
        assert!(cat(&remote.join("HEAD")).status.success(), "the remote's own folder is readable");
        let denied = cat(&other.join("canary.txt"));
        assert!(!denied.status.success() && !String::from_utf8_lossy(&denied.stdout).contains(CANARY), "another folder stays closed");
    }
}
