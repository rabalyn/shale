//! The policies of git on the vault's repositories (SEC-060, SEC-B13): what the local and the remote operations read,
//! write and connect to (pure, on every system). The real git against the kernel is in `git/confine_tests.rs`.

use super::*;
use crate::sandbox::Env;
use std::collections::HashMap;

/// `fs::canonicalize` without the verbatim prefix (`\\?\`) of Windows, the form the policies use.
fn canon(p: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(p).map(crate::fsutil::plain_path)
}

fn lookup(vars: &[(&str, &Path)]) -> impl Fn(&str) -> Option<OsString> {
    // never the system's own `/etc/gitconfig` of the machine the test runs on
    let mut map: HashMap<String, OsString> = HashMap::from([("GIT_CONFIG_SYSTEM".to_string(), OsString::from("/dev/null"))]);
    map.extend(vars.iter().map(|(k, v)| (k.to_string(), v.as_os_str().to_os_string())));
    move |name: &str| map.get(name).cloned()
}

fn has(list: &[PathBuf], path: &Path) -> bool {
    list.iter().any(|p| p == path)
}

/// A home with a git configuration that includes another file and names an ignore file.
fn home_with_config(tag: &str) -> test_dir::TestDir {
    let home = test_dir::TestDir::new(tag);
    std::fs::write(home.join(".gitconfig"), format!("[user]\n\tname = t\n[include]\n\tpath = work.conf\n[includeIf \"gitdir:~/work/\"]\n\tpath = {}\n[core]\n\texcludesFile = ~/.gitignore_global\n", home.join("elsewhere.conf").display()))
        .unwrap();
    std::fs::write(home.join("work.conf"), "[include]\n\tpath = nested.conf\n").unwrap();
    home
}

// spec: SEC-060
#[test]
fn sec_060_git_local_reads_the_system_and_the_persons_git_files_and_writes_the_vault_and_its_temporary_folder_only() {
    let dir = test_dir::TestDir::new("policy-git-local");
    let home = home_with_config("policy-git-home");
    let (vault, store, temp) = (dir.join("vault"), dir.join("store"), dir.join("tmp"));
    let env = lookup(&[("HOME", home.path())]);
    let stores = [store.clone()];
    let p = local(&GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &stores, temp: &temp, env: &env });
    // the system, and of `/etc` its entries and not the folder (SEC-101)
    let etc = crate::sandbox::policies::etc::root(cfg!(target_os = "macos"));
    assert!(has(&p.read, Path::new("/usr")) && has(&p.read, &etc.join("gitconfig")) && has(&p.read, &etc.join("localtime")), "the system: {:?}", p.read);
    assert!(!has(&p.read, Path::new("/etc")) && !has(&p.read, Path::new("/private/etc")), "never /etc whole: {:?}", p.read);
    for file in [".gitconfig", "work.conf", "nested.conf", "elsewhere.conf", ".gitignore_global"] {
        assert!(has(&p.read, &home.join(file)), "the configuration file {file} is read: {:?}", p.read);
    }
    assert!(has(&p.read, &home.join(".config").join("git")), "the folder of git in the configuration folder");
    let standins = crate::sandbox::policies::test_writes();
    let written: Vec<&Path> = p.write.iter().filter(|w| !standins.contains(w)).map(PathBuf::as_path).collect();
    assert_eq!(written, [Path::new("/dev/null"), vault.as_path(), store.as_path(), temp.as_path()], "the vault, the history store and the temporary folder, and nothing of the person's home");
    assert!(!p.network && p.ports.is_empty(), "no network");
    assert!(!has(&p.read, &home.join(".ssh")) && !p.read.contains(&home.to_path_buf()), "no ssh keys, not the home: {:?}", p.read);
    assert_eq!(p.env, Env::Inherit, "the person's own variables reach git: the policy is about files and network");
}

// spec: SEC-101
#[test]
fn sec_101_git_reads_the_certificate_files_that_the_persons_configuration_names_and_not_the_repositorys() {
    let dir = test_dir::TestDir::new("policy-git-ca");
    let home = test_dir::TestDir::new("policy-git-ca-home");
    let (vault, temp) = (dir.join("vault"), dir.join("tmp"));
    std::fs::write(
        home.join(".gitconfig"),
        format!(
            "[http]\n\tsslCAInfo = {ca}\n\tsslCAPath = ~/cas\n[http \"https://git.corp\"]\n\tsslCert = {cert}\n\tsslKey = {key}\n[core]\n\tattributesFile = {attr}\n\texcludesFile = ~/ignore\n",
            ca = home.join("ca.pem").display(),
            cert = home.join("client.pem").display(),
            key = home.join("client.key").display(),
            attr = home.join("attributes").display()
        ),
    )
    .unwrap();
    // the repository's own configuration names more, and none of it widens the sandbox: a vault is not trusted to do that
    std::fs::create_dir_all(vault.join(".git")).unwrap();
    std::fs::write(vault.join(".git").join("config"), format!("[http]\n\tsslCAInfo = {0}/theirs.pem\n[core]\n\tattributesFile = {0}/theirs.attr\n", dir.display())).unwrap();
    let env = lookup(&[("HOME", home.path())]);
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &temp, env: &env };
    let tls_files = ["ca.pem", "cas", "client.pem", "client.key"];
    for (what, p, tls) in [("local", local(&run), false), ("ssh", remote(&run, &Remote::Ssh(None)), false), ("https", remote(&run, &Remote::Web(443)), true), ("unknown", remote(&run, &Remote::Unknown), true)] {
        for file in ["attributes", "ignore"] {
            assert!(has(&p.read, &home.join(file)), "{what}: {file} named by the person's configuration is read: {:?}", p.read);
        }
        // the person's TLS key is for the runs that use https: a filter of a repository runs in a local run and could copy it into the vault
        for file in tls_files {
            assert_eq!(has(&p.read, &home.join(file)), tls, "{what}: {file}: {:?}", p.read);
        }
        assert!(!p.read.iter().any(|r| r.starts_with(dir.join("theirs.pem")) || r.starts_with(dir.join("theirs.attr"))), "{what}: the repository's configuration widens nothing: {:?}", p.read);
    }
}

// spec: SEC-060
#[test]
fn sec_060_git_reads_what_the_variables_of_the_person_name_and_the_programs_of_its_path() {
    let dir = test_dir::TestDir::new("policy-git-vars");
    let (bin, helper, key) = (dir.join("tools"), dir.join("shale"), dir.join("keys").join("id"));
    let ssh_cmd = OsString::from(format!("ssh -i '{}' -o IdentitiesOnly=yes -o BatchMode=yes -o 'UserKnownHostsFile={}'", key.display(), dir.join("keys").join("hosts").display()));
    let env = move |name: &str| match name {
        "PATH" => Some(std::env::join_paths([bin.clone(), PathBuf::from("relative")]).unwrap()),
        "GIT_ASKPASS" | "SSH_ASKPASS" => Some(helper.clone().into_os_string()),
        "GIT_SSH_COMMAND" => Some(ssh_cmd.clone()),
        "GIT_CONFIG_GLOBAL" | "GIT_CONFIG_SYSTEM" => Some(OsString::from("/dev/null")),
        _ => None,
    };
    let temp = dir.join("tmp");
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &dir.join("v"), git_dirs: &[], temp: &temp, env: &env };
    let p = local(&run);
    assert!(has(&p.read, &dir.join("tools")), "git starts git-lfs and the credential helpers from PATH");
    assert!(!p.read.iter().any(|r| r == Path::new("relative")), "a relative PATH entry is left out (SEC-049)");
    assert!(has(&p.read, &dir.join("shale")), "the askpass helper is Shale itself: it runs inside git's sandbox");
    assert!(!has(&p.read, &key), "the keys of an ssh command are for the remote operations");
    let r = remote(&run, &Remote::Ssh(None));
    assert!(has(&r.read, &key) && has(&r.read, &dir.join("keys").join("hosts")), "the key and known_hosts file that Shale's ssh command names: {:?}", r.read);
}

// spec: SYNC-110
#[test]
fn sync_110_git_reads_the_certificate_files_the_person_names_for_a_server_with_a_ca_of_their_own() {
    let dir = test_dir::TestDir::new("policy-git-ca");
    let (info, path, file, folder) = (dir.join("ca").join("one.crt"), dir.join("ca").join("hashed"), dir.join("ca").join("two.crt"), dir.join("ca").join("dir"));
    let env = move |name: &str| match name {
        "GIT_SSL_CAINFO" => Some(info.clone().into_os_string()),
        "GIT_SSL_CAPATH" => Some(path.clone().into_os_string()),
        "SSL_CERT_FILE" => Some(file.clone().into_os_string()),
        "SSL_CERT_DIR" => Some(folder.clone().into_os_string()),
        "HOME" => Some(OsString::from("relative-home")),
        _ => None,
    };
    let temp = dir.join("tmp");
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &dir.join("v"), git_dirs: &[], temp: &temp, env: &env };
    for p in [local(&run), remote(&run, &Remote::Web(3443))] {
        for named in ["one.crt", "hashed", "two.crt", "dir"] {
            assert!(has(&p.read, &dir.join("ca").join(named)), "{named} is read: {:?}", p.read);
        }
        assert!(!has(&p.write, &dir.join("ca")), "and only read");
    }
}

// spec: SEC-060
#[test]
fn sec_060_git_remote_operations_use_the_network_to_the_remotes_port_and_read_ssh_files() {
    let dir = test_dir::TestDir::new("policy-git-remote");
    let home = test_dir::TestDir::new("policy-git-remote-home");
    let (vault, temp) = (dir.join("vault"), dir.join("tmp"));
    let env = lookup(&[("HOME", home.path())]);
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &temp, env: &env };
    let ssh = remote(&run, &Remote::Ssh(None));
    assert!(ssh.network);
    assert_eq!(ssh.ports, [22, 80, 443], "ssh, and the web ports");
    assert!(has(&ssh.read, &home.join(".ssh")), "config, keys and known_hosts");
    assert!(has(&ssh.write, &home.join(".ssh").join("known_hosts")) && !has(&ssh.write, &home.join(".ssh")), "known_hosts may grow, the keys cannot be changed: {:?}", ssh.write);
    assert!(has(&ssh.write, &vault) && has(&ssh.write, &temp), "and the local policy");
    assert_eq!(remote(&run, &Remote::Ssh(Some(2222))).ports, [80, 443, 2222]);
    assert_eq!(remote(&run, &Remote::Web(443)).ports, [80, 443]);
    assert_eq!(remote(&run, &Remote::Web(3000)).ports, [80, 443, 3000]);
    let bare = dir.join("remote.git");
    std::fs::create_dir_all(bare.join("objects")).unwrap();
    std::fs::write(bare.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let local = remote(&run, &Remote::Local(bare.clone()));
    assert!(!local.network, "a remote in a folder of this computer needs no network");
    let real = canon(&bare).unwrap();
    assert!(has(&local.read, &real) && has(&local.write, &real), "but its folder is read and written (a push)");
    assert!(!has(&local.read, &home.join(".ssh")));
    let unknown = remote(&run, &Remote::Unknown);
    assert!(unknown.network && unknown.ports.is_empty(), "an address that is not understood may go to any port");
}

// spec: SEC-083
#[test]
fn sec_083_a_run_over_https_gets_nothing_of_ssh_and_one_over_ssh_or_to_an_unknown_address_does() {
    let dir = test_dir::TestDir::new("policy-git-https-ssh");
    let home = dir.join("home");
    let (key, hosts) = (dir.join("keys").join("id"), home.join(".ssh").join("known_hosts"));
    let command = PathBuf::from(format!("ssh -i '{}'", key.display()));
    let env = lookup(&[("HOME", &home), ("GIT_SSH_COMMAND", &command)]);
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &dir.join("vault"), git_dirs: &[], temp: &dir.join("tmp"), env: &env };
    for (kind, given) in [(Remote::Web(443), false), (Remote::Web(3000), false), (Remote::Ssh(None), true), (Remote::Unknown, true)] {
        let p = remote(&run, &kind);
        assert_eq!((has(&p.read, &home.join(".ssh")), has(&p.read, &key), has(&p.write, &hosts)), (given, given, given), "{kind:?}: {p:?}");
        assert!(has(&p.read, &home.join(".gitconfig")), "{kind:?}: the person's git configuration is read as before");
    }
}

// spec: SEC-060
#[test]
fn sec_060_a_proxy_or_a_per_host_ssh_setting_lets_a_remote_operation_use_any_port() {
    let dir = test_dir::TestDir::new("policy-git-elsewhere");
    let temp = dir.join("tmp");
    let plain = test_dir::TestDir::new("policy-git-elsewhere-plain");
    std::fs::create_dir_all(plain.join(".ssh")).unwrap();
    std::fs::write(plain.join(".ssh").join("config"), "# Port 2222\nHost *\n\tIdentitiesOnly yes\n").unwrap();
    let ports = |vars: &[(&str, &Path)]| {
        let env = lookup(vars);
        remote(&GitRun { program: Path::new("/usr/bin/git"), dir: &dir.join("v"), git_dirs: &[], temp: &temp, env: &env }, &Remote::Ssh(None)).ports
    };
    assert_eq!(ports(&[("HOME", plain.path())]), [22, 80, 443], "an ssh config without a port or a proxy keeps the port");
    for (setting, text) in
        [("Port", "Host git\n\tPort 2222\n"), ("ProxyCommand", "Host *\n\tProxyCommand nc %h %p\n"), ("ProxyJump", "Host x\n\tProxyJump bastion\n"), ("Include", "Include conf.d/*\n"), ("Match", "Match host x\n\tUser u\n")]
    {
        let home = test_dir::TestDir::new("policy-git-elsewhere-home");
        std::fs::create_dir_all(home.join(".ssh")).unwrap();
        std::fs::write(home.join(".ssh").join("config"), text).unwrap();
        assert!(ports(&[("HOME", home.path())]).is_empty(), "{setting} in ~/.ssh/config: any port");
    }
    let proxy = Path::new("http://proxy.example:3128");
    assert!(ports(&[("HOME", plain.path()), ("https_proxy", proxy)]).is_empty(), "a proxy variable");
    assert!(ports(&[("HOME", plain.path()), ("GIT_SSH", Path::new("/opt/ssh-wrapper"))]).is_empty(), "another ssh program");
    let configured = test_dir::TestDir::new("policy-git-elsewhere-config");
    std::fs::write(configured.join(".gitconfig"), "[url \"ssh://git@host:2200/\"]\n\tinsteadOf = gh:\n").unwrap();
    assert!(ports(&[("HOME", configured.path())]).is_empty(), "an insteadOf rewrite can send an address to another port");
}

// spec: SEC-060
#[test]
fn sec_060_the_address_of_a_remote_says_where_the_operation_goes() {
    let dir = Path::new("/work/vault");
    let of = |u: &str| Remote::of_url(u, dir);
    assert_eq!(of("https://example.org/a/b.git"), Remote::Web(443));
    assert_eq!(of("https://user:pw@example.org:8443/a.git"), Remote::Web(8443));
    assert_eq!(of("http://127.0.0.1:3000/a.git"), Remote::Web(3000));
    assert_eq!(of("git://example.org/a.git"), Remote::Web(9418));
    assert_eq!(of("ssh://git@example.org/a.git"), Remote::Ssh(None));
    assert_eq!(of("ssh://git@example.org:2222/a.git"), Remote::Ssh(Some(2222)));
    assert_eq!(of("ssh://git@[::1]/a.git"), Remote::Ssh(None));
    assert_eq!(of("git@example.org:user/a.git"), Remote::Ssh(None));
    assert_eq!(of("example.org:a.git"), Remote::Ssh(None));
    assert_eq!(of("ftp://example.org/a.git"), Remote::Unknown);
    assert_eq!(of(""), Remote::Unknown);
    // folders: never the network
    assert_eq!(of("../remote.git"), Remote::Local(dir.join("../remote.git")));
    assert_eq!(of("remote.git"), Remote::Local(dir.join("remote.git")));
    let abs = std::env::temp_dir().join("remote.git");
    assert_eq!(of(&abs.to_string_lossy()), Remote::Local(abs.clone()));
    assert_eq!(of("file:///srv/git/a.git"), Remote::Local(PathBuf::from("/srv/git/a.git")));
    assert_eq!(of("file:///C:/srv/a.git"), Remote::Local(PathBuf::from("C:/srv/a.git")));
    assert_eq!(of("file:///srv/a%20b.git"), Remote::Unknown, "an escaped address is not guessed at");
}

// spec: SEC-060
#[test]
fn sec_060_the_files_of_an_ssh_command_are_found_quoted_or_not() {
    // absolute paths: with a drive on Windows, where a path without one is not absolute
    let d = if cfg!(windows) { "C:" } else { "" };
    let (id, hosts, config, wrap) = (format!("{d}/k/id"), format!("{d}/k/hosts"), format!("{d}/c/config"), format!("{d}/opt/wrap/ssh"));
    assert_eq!(ssh_command_files(&format!("ssh -i '{id}' -o IdentitiesOnly=yes -o BatchMode=yes -o 'UserKnownHostsFile={hosts}'")), [PathBuf::from(&id), PathBuf::from(&hosts)]);
    assert_eq!(ssh_command_files(&format!("ssh -F {config} -i \"{id}\"")), [PathBuf::from(&config), PathBuf::from(&id)]);
    assert!(ssh_command_files("ssh -i relative/id").is_empty(), "only absolute paths");
    assert_eq!(ssh_command_files(&format!("{wrap} -i {id}")), [PathBuf::from(&wrap), PathBuf::from(&id)], "a program named by its path is run");
}

// spec: SEC-060
#[test]
fn sec_060_a_probe_of_git_reads_only_the_system_and_its_own_folders() {
    let dir = test_dir::TestDir::new("policy-git-probe");
    let p = probe(Path::new("/usr/bin/git"), Some(dir.path()));
    assert!(has(&p.read, dir.path()) && has(&p.read, Path::new("/usr")));
    let standins = crate::sandbox::policies::test_writes();
    assert_eq!(p.write.iter().filter(|w| !standins.contains(w)).count(), 1, "only /dev/null");
    assert!(!p.network);
    // the root of a relocatable install: `<root>/bin/git` reads `<root>` (libexec, templates), but never the top of a file system
    let root = test_dir::TestDir::new("policy-git-root");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::write(root.join("bin").join("git"), "x").unwrap();
    assert!(has(&probe(&root.join("bin").join("git"), None).read, root.path()), "{:?}", probe(&root.join("bin").join("git"), None).read);
    assert!(!probe(Path::new("/bin/git"), None).read.iter().any(|r| r == Path::new("/")));
}

// spec: SEC-060
#[test]
fn sec_060_a_remote_folder_named_by_the_repository_is_granted_only_when_it_is_a_repository_that_is_safe_to_write() {
    let dir = test_dir::TestDir::new("policy-git-folder");
    let home = dir.join("home");
    let (vault, temp) = (home.join("notes"), dir.join("tmp"));
    std::fs::create_dir_all(vault.join(".git")).unwrap();
    for sub in [".ssh", ".gnupg", "plain", "elsewhere"] {
        std::fs::create_dir_all(home.join(sub)).unwrap();
    }
    // the settings folder of Shale, and repositories inside the vault, ~/.ssh and there: still not to be written
    let shale_config = crate::userdirs::config_dir().unwrap().join("shale");
    std::fs::create_dir_all(&shale_config).unwrap();
    let make_bare = |p: &Path| {
        std::fs::create_dir_all(p.join("objects")).unwrap();
        std::fs::write(p.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    };
    make_bare(&vault.join("inner.git"));
    make_bare(&home.join(".ssh").join("trap.git"));
    make_bare(&shale_config.join("trap.git"));
    let good = home.join("elsewhere").join("remote.git");
    make_bare(&good);
    let work_tree = home.join("elsewhere").join("clone");
    make_bare(&work_tree.join(".git"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&home, dir.join("link-to-home")).unwrap();
        std::os::unix::fs::symlink(&good, dir.join("link-to-repo")).unwrap();
    }
    let env = lookup(&[("HOME", home.as_path())]);
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &temp, env: &env };
    let granted = |url: &Path| {
        let p = remote(&run, &Remote::Local(url.to_path_buf()));
        assert!(!p.network, "a folder remote never gets the network");
        let real = canon(url).ok();
        // the vault is written anyway, so only the read rule tells a grant of the remote: the folder of a bare repository, or the git directory of a work tree
        let granted = real.as_ref().is_some_and(|r| has(&p.read, r) || has(&p.read, &r.join(".git")));
        let both = real.as_ref().is_some_and(|r| (has(&p.read, r) && has(&p.write, r)) || (has(&p.read, &r.join(".git")) && has(&p.write, &r.join(".git"))));
        assert!(!granted || both, "read and write go together");
        assert!(!has(&p.write, &home) && !p.write.iter().any(|w| w == Path::new("/")), "{:?}", p.write);
        granted
    };
    for (what, url) in [
        ("the home", home.clone()),
        ("the top of the file system", PathBuf::from("/")),
        ("the vault", vault.clone()),
        ("a repository inside the vault", vault.join("inner.git")),
        ("~/.ssh", home.join(".ssh")),
        ("a repository inside ~/.ssh", home.join(".ssh").join("trap.git")),
        ("~/.gnupg", home.join(".gnupg")),
        ("the settings folder of Shale", shale_config.clone()),
        ("a repository inside the settings of Shale", shale_config.join("trap.git")),
        ("a folder that is no repository", home.join("plain")),
        ("a folder that does not exist", home.join("missing.git")),
        ("the parent of the home", dir.to_path_buf()),
    ] {
        assert!(!granted(&url), "{what} is refused");
    }
    #[cfg(unix)]
    assert!(!granted(&dir.join("link-to-home")), "a link to the home is the home");
    assert!(granted(&good), "a bare repository elsewhere is granted");
    assert!(granted(&work_tree), "so is a work tree with a .git");
    assert!(!has(&remote(&run, &Remote::Local(work_tree.clone())).read, &canon(&work_tree).unwrap()), "but not the files of the work tree");
    #[cfg(unix)]
    assert!(granted(&dir.join("link-to-repo")), "a link to a good repository is that repository");
    // a relative folder is taken from the vault
    let relative = remote(&run, &Remote::Local(PathBuf::from("../elsewhere/remote.git")));
    assert!(has(&relative.write, &canon(&good).unwrap()));
}

// spec: SEC-060
#[test]
fn sec_060_a_remote_folder_that_is_a_work_tree_grants_its_git_directory_only() {
    let dir = test_dir::TestDir::new("policy-git-gitdir");
    let home = dir.join("home");
    let (vault, temp) = (home.join("notes"), dir.join("tmp"));
    std::fs::create_dir_all(vault.join(".git")).unwrap();
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    let shale_data = crate::userdirs::data_dir().unwrap().join("shale");
    std::fs::create_dir_all(&shale_data).unwrap();
    let make_git_dir = |p: &Path| {
        std::fs::create_dir_all(p.join("objects")).unwrap();
        std::fs::write(p.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    };
    let env = lookup(&[("HOME", home.as_path())]);
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &temp, env: &env };
    let real = |p: &Path| canon(p).unwrap();
    let folder = |url: &Path| remote_folder(&run, url);
    // a work tree with a `.git` folder: the git directory, and not the work tree
    let tree = dir.join("tree");
    make_git_dir(&tree.join(".git"));
    std::fs::write(tree.join("note.md"), "secret").unwrap();
    assert_eq!(folder(&tree), Ok(real(&tree.join(".git"))));
    // a bare repository keeps its folder
    let bare = dir.join("bare.git");
    make_git_dir(&bare);
    assert_eq!(folder(&bare), Ok(real(&bare)));
    // a `.git` file whose `gitdir:` line leads to a folder elsewhere (a relative path counts from the work tree, an absolute one is taken as it is)
    let store = dir.join("store").join("tree.git");
    make_git_dir(&store);
    let linked = dir.join("linked");
    std::fs::create_dir_all(&linked).unwrap();
    std::fs::write(linked.join(".git"), "gitdir: ../store/tree.git\n").unwrap();
    assert_eq!(folder(&linked), Ok(real(&store)));
    let absolute = dir.join("absolute");
    std::fs::create_dir_all(&absolute).unwrap();
    std::fs::write(absolute.join(".git"), format!("gitdir: {}\n", store.display())).unwrap();
    assert_eq!(folder(&absolute), Ok(real(&store)));
    // the git directory must pass the refusals itself: a `.git` file that names the home, `~/.ssh`, Shale's data, the vault, the top, or no repository at all
    for (what, target) in [
        ("the home", home.clone()),
        ("~/.ssh", home.join(".ssh")),
        ("the data of Shale", shale_data.clone()),
        ("the vault", vault.clone()),
        ("the vault's git directory", vault.join(".git")),
        ("the top of the file system", PathBuf::from("/")),
        ("a folder that is no git directory", dir.join("store")),
    ] {
        let tree = dir.join(format!("trap-{}", what.chars().filter(|c| c.is_alphanumeric()).collect::<String>()));
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join(".git"), format!("gitdir: {}\n", target.display())).unwrap();
        let answer = folder(&tree);
        assert!(answer.is_err(), "a .git file that leads to {what} is refused: {answer:?}");
    }
    // a `.git` that is a link to the home is the home; a `.git` file with no `gitdir:` line, or an empty one, is no repository
    #[cfg(unix)]
    {
        let sneaky = dir.join("sneaky");
        std::fs::create_dir_all(&sneaky).unwrap();
        std::os::unix::fs::symlink(&home, sneaky.join(".git")).unwrap();
        assert!(folder(&sneaky).is_err(), "a link to the home");
    }
    for (name, text) in [("nogitdir", "hello\n"), ("empty", "gitdir:\n")] {
        let tree = dir.join(name);
        std::fs::create_dir_all(&tree).unwrap();
        std::fs::write(tree.join(".git"), text).unwrap();
        assert!(folder(&tree).is_err(), "{name}");
    }
    // and the policy grants exactly that folder
    let p = remote(&run, &Remote::Local(linked.clone()));
    assert!(has(&p.read, &real(&store)) && has(&p.write, &real(&store)) && !has(&p.write, &real(&linked)), "{:?}", p.write);
}

// spec: SEC-060
#[test]
fn sec_060_a_probe_run_gets_no_configuration_and_a_neutral_folder_whatever_the_caller_set() {
    let mut cmd = std::process::Command::new("git");
    cmd.env("GIT_CONFIG_GLOBAL", "/home/x/.gitconfig").env("GIT_CONFIG_COUNT", "1").env("GIT_CONFIG_PARAMETERS", "'a.b=c'").current_dir(std::env::temp_dir());
    quiet_probe(&mut cmd);
    let envs: HashMap<_, _> = cmd.get_envs().map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned()))).collect();
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    assert_eq!(envs["GIT_CONFIG_GLOBAL"].as_deref(), Some(null));
    assert_eq!(envs["GIT_CONFIG_SYSTEM"].as_deref(), Some(null));
    assert_eq!(envs["GIT_CONFIG_NOSYSTEM"].as_deref(), Some("1"));
    assert_eq!(envs["GIT_CONFIG_COUNT"], None, "removed, not set");
    assert_eq!(envs["GIT_CONFIG_PARAMETERS"], None);
    #[cfg(unix)]
    assert_eq!(cmd.get_current_dir(), Some(Path::new("/")));
}

// spec: SEC-060
#[cfg(unix)]
#[test]
fn sec_060_a_gitconfig_that_is_a_link_and_the_files_it_includes_are_read_by_their_real_paths_on_a_mac() {
    // dotfiles: `~/.gitconfig` is a link; its include is next to the real file
    let dir = test_dir::TestDir::new("git-dotfiles");
    let (home, dotfiles) = (dir.join("home"), dir.join("dotfiles"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&dotfiles).unwrap();
    std::fs::write(dotfiles.join("extra"), "[user]\n\tname = x\n").unwrap();
    std::fs::write(dotfiles.join("gitconfig"), "[include]\n\tpath = ~/inc\n").unwrap();
    std::fs::write(home.join("inc-target"), "[user]\n\temail = x@y\n").unwrap();
    std::os::unix::fs::symlink(dotfiles.join("gitconfig"), home.join(".gitconfig")).unwrap();
    std::os::unix::fs::symlink(home.join("inc-target"), home.join("inc")).unwrap();
    let (temp, vault) = (dir.join("tmp"), dir.join("vault"));
    let env = lookup(&[("HOME", &home)]);
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &temp, env: &env };
    let p = local(&run);
    // the policy names the link and the include's link; the launch on macOS adds the real path of each (`sbpl::with_real`)
    let real = |p: &Path| crate::sandbox::sbpl::with_real(p);
    for named in [home.join(".gitconfig"), home.join("inc")] {
        assert!(p.read.contains(&named), "{named:?} is read");
        let all = real(&named);
        assert!(all.len() == 2 && all[1] == canon(&named).unwrap(), "{named:?} also by its real path: {all:?}");
    }
}

// spec: SEC-071
#[test]
fn sec_071_the_server_of_a_remote_is_its_host_and_port_for_the_grant_of_the_broker() {
    let dir = Path::new("/work/vault");
    let at = |url: &str| Server::of_url(url, dir);
    let server = |host: &str, port: u16, ssh: bool| Some(Server { host: host.to_string(), port, ssh });
    assert_eq!(at("https://github.com/o/r.git"), server("github.com", 443, false));
    assert_eq!(at("https://user:token@git.example.org:8443/o/r.git"), server("git.example.org", 8443, false), "a login is not the host");
    assert_eq!(at("http://192.168.1.5:3000/o/r.git"), server("192.168.1.5", 3000, false));
    assert_eq!(at("ssh://git@host.example/o/r.git"), server("host.example", 22, true));
    assert_eq!(at("ssh://git@host.example:2222/o/r.git"), server("host.example", 2222, true));
    assert_eq!(at("git@github.com:o/r.git"), server("github.com", 22, true), "the scp form");
    assert_eq!(at("ssh://git@[fd00::5]:2200/r"), server("fd00::5", 2200, true));
    for none in ["git://host.example/r.git", "/srv/git/r.git", "file:///srv/git/r.git", "../r.git", "", "ftp://host.example/r"] {
        assert_eq!(at(none), None, "{none:?} has no server a proxy setting reaches");
    }
}

// spec: SEC-071
#[test]
fn sec_071_git_needs_the_version_that_keeps_the_path_of_the_socks_proxy() {
    assert_eq!(version_of("git version 2.56.1\n"), Some([2, 56, 1]));
    assert_eq!(version_of("git version 2.45.2.windows.1"), Some([2, 45, 2]));
    assert_eq!(version_of("git version 2.39"), Some([2, 39, 0]));
    assert_eq!(version_of("something else"), None);
    assert!(check_version_text("git version 2.47.0").is_ok() && check_version_text("git version 2.56.1").is_ok() && check_version_text("git version 3.0.0").is_ok());
    assert!(check_version_text("git version 2.46.2").is_err(), "the release before the fix");
    let old = check_version_text("git version 2.39.2").unwrap_err();
    assert!(old.contains("2.39.2") && old.contains("2.47.0") && old.contains("update git"), "{old}");
    assert!(check_version_text("").unwrap_err().contains("2.47.0"));
}

// spec: SEC-071
#[test]
fn sec_071_git_over_https_gets_the_socks_proxy_of_the_broker_socket_and_no_resolved_address() {
    // Windows (#1250): the device path of the socket, as it is (git does not decode it)
    let (socket, expected) = if cfg!(windows) {
        (r"C:\Users\a\AppData\Local\Temp\shale-broker-a\1-0\s.sock", r"http.proxy=socks5h://localhost/\?/C:/Users/a/AppData/Local/Temp/shale-broker-a/1-0/s.sock")
    } else {
        ("/run/shale-broker/1-0/s.sock", "http.proxy=socks5h://localhost/run/shale-broker/1-0/s.sock")
    };
    let setting = proxy_setting(Path::new(socket));
    assert_eq!(setting, expected, "socks5h: the broker resolves");
    assert!(!setting.to_ascii_lowercase().contains("resolve"), "{setting}");
}

// spec: SEC-071
#[test]
fn sec_071_git_through_the_broker_gets_the_proxy_and_on_windows_does_not_ask_the_folders_above_for_their_drive() {
    let socket = std::env::temp_dir().join("shale-broker-a").join("s.sock");
    let mut cmd = std::process::Command::new("git");
    through_broker(&mut cmd, &socket);
    let args: Vec<&std::ffi::OsStr> = cmd.get_args().collect();
    assert_eq!(args, [std::ffi::OsStr::new("-c"), std::ffi::OsStr::new(&proxy_setting(&socket))]);
    let across = cmd.get_envs().find(|(k, _)| *k == "GIT_DISCOVERY_ACROSS_FILESYSTEM").and_then(|(_, v)| v);
    assert_eq!(across, cfg!(windows).then_some(std::ffi::OsStr::new("1")), "only the AppContainer of Windows cannot read the folders above (#1250)");
}

// spec: SEC-076
#[test]
fn sec_076_git_over_ssh_runs_the_relay_as_proxy_command_and_ssh_keeps_checking_the_host_key_by_name() {
    let (exe, socket) = (Path::new("/opt/Shale App/shale"), Path::new("/run/shale-broker/1-0/s.sock"));
    let command = relay_ssh_command("ssh -i /home/u/.ssh/id_ed25519", exe, socket).unwrap();
    assert_eq!(command, "ssh -i /home/u/.ssh/id_ed25519 -o ProxyJump=none -o 'ProxyCommand=\"/opt/Shale App/shale\" --relay /run/shale-broker/1-0/s.sock %h %p'");
    // `%h` is the name ssh was asked for, and the host key check is not touched: no `StrictHostKeyChecking`, no `HostKeyAlias`
    assert!(command.contains("%h %p") && !command.contains("HostKeyAlias") && !command.contains("StrictHostKeyChecking") && !command.contains("UserKnownHostsFile"));
    // a program path that a shell would read differently is refused
    for bad in ["/opt/it's/shale", "/opt/\"x\"/shale", "/opt/$HOME/shale", "/opt/`x`/shale"] {
        assert_eq!(relay_ssh_command("ssh", Path::new(bad), socket), None, "{bad}");
    }
}

// spec: SEC-103, SEC-076
#[test]
fn sec_103_the_ssh_command_quotes_a_socket_path_that_is_no_plain_word() {
    let exe = Path::new("/opt/shale");
    let socket = Path::new("/home/Jane Doe/ü;&(x)~#/s.sock");
    let command = relay_ssh_command("ssh", exe, socket).unwrap();
    assert_eq!(command, "ssh -o ProxyJump=none -o 'ProxyCommand=\"/opt/shale\" --relay \"/home/Jane Doe/ü;&(x)~#/s.sock\" %h %p'");
    // what no quotes of this command line keep as it is, is refused and nothing is run
    for bad in ["/tmp/o'x/s.sock", "/tmp/\"x\"/s.sock", "/tmp/$x/s.sock", "/tmp/`x`/s.sock", "/tmp/a%h/s.sock", "/tmp/a!b/s.sock", "/tmp/a\\b/s.sock", "/tmp/a\nb/s.sock"] {
        assert_eq!(relay_ssh_command("ssh", exe, Path::new(bad)), None, "{bad:?}");
    }
}

// spec: SEC-103, SEC-076
#[cfg(unix)]
#[test]
fn sec_103_ssh_hands_the_relay_the_socket_path_as_one_argument() {
    use std::os::unix::fs::PermissionsExt;
    let dir = test_dir::TestDir::new("ssh-odd");
    let folder = dir.join("Jane Doe ü;&(x)~#");
    std::fs::create_dir(&folder).unwrap();
    // stands in for `shale --relay`: it writes down its arguments, one to a line
    let (exe, got) = (folder.join("relay"), folder.join("got"));
    std::fs::write(&exe, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$(dirname \"$0\")/got\"\n").unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let socket = folder.join("s.sock");
    let command = relay_ssh_command("ssh -F /dev/null", &exe, &socket).unwrap();
    // as git runs `GIT_SSH_COMMAND`: a shell reads the line, then ssh reads the option and starts a shell for it
    std::process::Command::new("sh").arg("-c").arg(format!("{command} host.invalid true")).env("SHELL", "/bin/sh").stdin(std::process::Stdio::null()).output().unwrap();
    let got = std::fs::read_to_string(&got).unwrap_or_default();
    assert_eq!(got, format!("--relay\n{}\nhost.invalid\n22\n", socket.display()));
}

// spec: SEC-083
#[test]
fn sec_083_a_run_over_https_keeps_what_ssh_needs_when_the_person_rewrites_addresses() {
    let dir = test_dir::TestDir::new("policy-git-rewrite");
    let (vault, rewrite) = (dir.join("vault"), "[url \"ssh://git@host/\"]\n\tinsteadOf = https://host/\n");
    let given = |home: &Path, more: &[(&str, &Path)]| {
        let env = lookup(&[&[("HOME", home)][..], more].concat());
        let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &dir.join("tmp"), env: &env };
        has(&remote(&run, &Remote::Web(443)).read, &home.join(".ssh"))
    };
    let home = |name: &str, config: &str| {
        let home = dir.join(name);
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join(".gitconfig"), config).unwrap();
        home
    };
    std::fs::create_dir_all(vault.join(".git")).unwrap();
    let plain = home("plain", "[user]\n\tname = x\n");
    assert!(!given(&plain, &[]), "the control: no rewrite, nothing of ssh");
    assert!(given(&home("rewrites", rewrite), &[]), "the person's own file");
    let included = dir.join("included");
    std::fs::write(&included, rewrite.replace("insteadOf", "pushInsteadOf")).unwrap();
    assert!(given(&home("includes", &format!("[include]\n\tpath = {}\n", included.display())), &[]), "a file it includes");
    let (count, key) = (PathBuf::from("1"), PathBuf::from("url.ssh://git@host/.insteadOf"));
    assert!(given(&plain, &[("GIT_CONFIG_COUNT", &count), ("GIT_CONFIG_KEY_0", &key)]), "a variable");
    std::fs::write(vault.join(".git").join("config"), rewrite).unwrap();
    assert!(given(&plain, &[]), "the repository's own config");
}

// spec: SEC-121, SEC-122
#[test]
fn sec_121_the_git_of_a_transfer_reads_the_objects_of_the_vault_and_writes_its_own_folder_only() {
    let dir = test_dir::TestDir::new("policy-git-transfer");
    let home = home_with_config("policy-git-transfer-home");
    let (vault, repo, temp) = (dir.join("vault"), dir.join("run").join("r"), dir.join("run").join("t"));
    let (objects, ca, socket) = (vault.join(".git").join("objects"), home.join("ca.pem"), dir.join("ctl.sock"));
    let path = home.join("bin");
    let env = lookup(&[("HOME", home.path()), ("PATH", &path)]);
    let vaults = [vault.clone()];
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &repo, git_dirs: &vaults, temp: &temp, env: &env };
    let standins = crate::sandbox::policies::test_writes();
    let written = |p: &Policy| -> Vec<PathBuf> { p.write.iter().filter(|w| !standins.contains(w)).cloned().collect() };
    let web = transfer(&run, &Remote::Web(443), &objects, std::slice::from_ref(&ca), Some(socket.clone()));
    assert_eq!(written(&web), [PathBuf::from("/dev/null"), repo.clone(), temp.clone()]);
    let of_the_vault: Vec<&PathBuf> = web.read.iter().filter(|r| r.starts_with(&vault) || vault.starts_with(r)).collect();
    assert_eq!(of_the_vault, [&objects], "of the vault the objects alone");
    let of_the_home: Vec<&PathBuf> = web.read.iter().filter(|r| r.starts_with(home.path())).collect();
    assert_eq!(of_the_home, [&ca], "of the person the certificate file alone: no configuration, no credentials, no folder of PATH");
    assert_eq!((web.unix_sockets.clone(), web.askpass_endpoint.clone(), web.lent.clone()), (vec![socket.clone()], Some(socket), vec![objects.clone()]));
    // over ssh what ssh needs comes with it, and no certificate file
    let ssh = transfer(&run, &Remote::Ssh(None), &objects, std::slice::from_ref(&ca), None);
    assert!(has(&ssh.read, &home.join(".ssh")) && !has(&ssh.read, &ca) && !has(&ssh.read, &home.join(".gitconfig")), "{:?}", ssh.read);
    assert_eq!(written(&ssh), [PathBuf::from("/dev/null"), repo, temp, home.join(".ssh").join("known_hosts")]);
}
