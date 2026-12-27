//! What a confined curl and git read of `/etc` (SEC-101, #1246): the lists of each policy written out in full, what no policy
//! of them reads, and the links and includes that lead out of the listed places, on layouts of Fedora, Debian, Arch, NixOS and
//! macOS built in a folder of their own.

use super::*;
use crate::sandbox::curl::{curl_with, Fetch};
use crate::sandbox::policies::git::{self, GitRun, Remote};
use crate::sandbox::Policy;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::time::Duration;

// ---------------------------------------------------------------- the lists of each policy

/// The entries below `root` of a list of names.
fn under(root: &str, names: &[&str]) -> BTreeSet<PathBuf> {
    names.iter().map(|n| Path::new(root).join(n)).collect()
}

/// `read` below the `/etc` of this system, as the names below it, sorted and without duplicates.
fn below_etc(p: &Policy) -> BTreeSet<String> {
    let root = root(cfg!(target_os = "macos"));
    p.read.iter().filter_map(|r| r.strip_prefix(root).ok()).map(|r| r.to_string_lossy().replace('\\', "/")).filter(|r| !r.is_empty()).collect()
}

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// The five policies of a git run on a vault, with the system's own `gitconfig` of the machine left out of the environment.
struct Policies {
    local: Policy,
    probe: Policy,
    web: Policy,
    ssh: Policy,
    lfs_web: Policy,
    lfs_ssh: Policy,
}

fn git_policies(dir: &Path) -> Policies {
    let env = |name: &str| -> Option<OsString> { (name == "GIT_CONFIG_SYSTEM").then(|| OsString::from("/dev/null")) };
    let (vault, temp) = (dir.join("vault"), dir.join("tmp"));
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &temp, env: &env };
    let lfs = |remote: &Remote| {
        let mut p = git::remote(&run, remote);
        git::lfs_transfer(&mut p, &run);
        p
    };
    Policies {
        local: git::local(&run),
        probe: git::probe(Path::new("/usr/bin/git"), None),
        web: git::remote(&run, &Remote::Web(443)),
        ssh: git::remote(&run, &Remote::Ssh(None)),
        lfs_web: lfs(&Remote::Web(443)),
        lfs_ssh: lfs(&Remote::Ssh(None)),
    }
}

fn fetch(url: &str) -> Fetch<'_> {
    Fetch { url, output_dir: None, timeout: Duration::from_secs(30), max_bytes: None, read_also: &[] }
}

const TLS_NAMES: [&str; 13] =
    ["ssl/certs", "ssl/cert.pem", "ssl/ca-bundle.pem", "ssl/openssl.cnf", "pki/tls/certs", "pki/tls/cert.pem", "pki/tls/openssl.cnf", "pki/tls/openssl.d", "pki/ca-trust", "ca-certificates", "crypto-policies", "gnutls", "pkcs11"];

// spec: SEC-101
#[test]
fn sec_101_the_entries_of_each_policy_are_listed_in_full_for_linux_and_macos() {
    let base = ["ld.so.cache", "ld.so.preload", "ld-musl-x86_64.path", "ld-musl-aarch64.path", "locale.alias", "localtime"];
    let with = |more: &[&str]| -> Vec<String> { base.iter().chain(more).map(|s| s.to_string()).collect() };
    let git = ["gitconfig", "gitattributes"];
    let ssh = [
        "ssh/ssh_config",
        "ssh/ssh_config.d",
        "ssh/ssh_known_hosts",
        "ssh/ssh_known_hosts2",
        "ssh/crypto.conf",
        "ssh/crypto",
        "crypto-policies",
        "ssl/openssl.cnf",
        "pki/tls/openssl.cnf",
        "pki/tls/openssl.d",
        "passwd",
        "group",
        "nsswitch.conf",
    ];
    let lookup = ["resolv.conf", "hosts", "nsswitch.conf", "host.conf", "gai.conf", "services"];
    let cases: [(&str, Need, Vec<String>); 8] = [
        ("curl download", Need::CURL, with(&TLS_NAMES)),
        ("curl version", Need::BASE, with(&[])),
        ("git local", Need::GIT, with(&git)),
        ("git probe", Need::BASE, with(&[])),
        ("git over http", Need::GIT_WEB, with(&[&git[..], &TLS_NAMES[..]].concat())),
        ("git over ssh", Need::GIT_SSH, with(&[&git[..], &ssh[..]].concat())),
        ("lfs over http", Need { names: true, ..Need::GIT_WEB }, with(&[&git[..], &TLS_NAMES[..], &lookup[..]].concat())),
        ("lfs over ssh", Need { names: true, tls: true, ..Need::GIT_SSH }, with(&[&git[..], &ssh[..], &TLS_NAMES[..], &lookup[..]].concat())),
    ];
    for (what, need, list) in cases {
        let list: Vec<&str> = list.iter().map(String::as_str).collect();
        let want: BTreeSet<PathBuf> = entries(need, false).into_iter().collect();
        assert_eq!(want, under("/etc", &list), "{what}: the list for Linux");
        let want: BTreeSet<PathBuf> = entries(need, true).into_iter().collect();
        assert_eq!(want, under("/private/etc", &list), "{what}: the list for macOS");
    }
}

// spec: SEC-101
#[test]
fn sec_101_the_version_query_of_curl_reads_one_more_file_on_macos_and_writes_nothing() {
    let _plain = without_scan();
    let (other, mac) = (crate::sandbox::curl::version_policy(false), crate::sandbox::curl::version_policy(true));
    let more: Vec<&PathBuf> = mac.read.iter().filter(|p| !other.read.contains(p)).collect();
    assert_eq!(more, [Path::new("/private/etc/ssl/openssl.cnf")]);
    assert_eq!((mac.read.len(), &mac.write), (other.read.len() + 1, &other.write));
    assert_eq!(other.read, crate::sandbox::policies::narrow_version_query(Path::new("curl")).read);
}

// spec: SEC-101
#[test]
fn sec_101_every_policy_of_curl_and_git_reads_its_entries_and_never_etc_or_a_folder_above_it() {
    let _plain = without_scan();
    let dir = test_dir::TestDir::new("etc-policies");
    let g = git_policies(&dir);
    let curl = curl_with(&fetch("https://example.org/"), &|_| None);
    let version = crate::sandbox::curl::version_policy(cfg!(target_os = "macos"));
    let base = ["ld.so.cache", "ld.so.preload", "ld-musl-x86_64.path", "ld-musl-aarch64.path", "locale.alias", "localtime"];
    let tls = TLS_NAMES;
    let plus = |more: &[&str]| -> BTreeSet<String> { base.iter().chain(more).map(|s| s.to_string()).collect() };
    let ssh_only = ["ssh/ssh_config", "ssh/ssh_config.d", "ssh/ssh_known_hosts", "ssh/ssh_known_hosts2", "ssh/crypto.conf", "ssh/crypto", "passwd", "group", "nsswitch.conf"];
    let lookup = ["resolv.conf", "hosts", "nsswitch.conf", "host.conf", "gai.conf", "services"];
    assert_eq!(below_etc(&curl), plus(&tls), "curl download");
    // Apple's curl reads the settings of its TLS library to say which version it is
    assert_eq!(below_etc(&version), plus(if cfg!(target_os = "macos") { &["ssl/openssl.cnf"] } else { &[] }), "curl version");
    assert_eq!(below_etc(&g.local), plus(&["gitconfig", "gitattributes"]), "git local");
    assert_eq!(below_etc(&g.probe), plus(&[]), "git probe");
    assert_eq!(below_etc(&g.web), plus(&[&["gitconfig", "gitattributes"][..], &tls[..]].concat()), "git over http");
    assert_eq!(below_etc(&g.ssh), plus(&[&["gitconfig", "gitattributes", "crypto-policies", "ssl/openssl.cnf", "pki/tls/openssl.cnf", "pki/tls/openssl.d"][..], &ssh_only[..]].concat()), "git over ssh");
    assert_eq!(below_etc(&g.lfs_web), plus(&[&["gitconfig", "gitattributes"][..], &tls[..], &lookup[..]].concat()), "lfs over http");
    let lfs_ssh = [&["gitconfig", "gitattributes", "crypto-policies", "ssl/openssl.cnf", "pki/tls/openssl.cnf", "pki/tls/openssl.d"][..], &ssh_only[..], &tls[..], &lookup[..]].concat();
    assert_eq!(below_etc(&g.lfs_ssh), plus(&lfs_ssh), "lfs over ssh");
    assert!(names(&["ld.so.cache"]).is_subset(&below_etc(&version)), "the loader's cache is read by every run");
    for (what, p) in [("curl", &curl), ("curl version", &version), ("local", &g.local), ("probe", &g.probe), ("http", &g.web), ("ssh", &g.ssh), ("lfs http", &g.lfs_web), ("lfs ssh", &g.lfs_ssh)] {
        for etc in ["/etc", "/private/etc"] {
            assert!(!p.read.iter().any(|r| Path::new(etc).starts_with(r)), "{what} reads {etc} or a folder above it: {:?}", p.read);
        }
    }
}

// spec: SEC-101
#[test]
fn sec_101_no_policy_reads_the_secrets_of_etc_and_only_an_lfs_transfer_reads_the_resolver_files() {
    let _plain = without_scan();
    let dir = test_dir::TestDir::new("etc-secrets");
    let g = git_policies(&dir);
    let curl = curl_with(&fetch("https://example.org/"), &|_| None);
    let root = root(cfg!(target_os = "macos"));
    let reads = |p: &Policy, name: &str| p.read.iter().any(|r| root.join(name).starts_with(r));
    let all = [("curl", &curl), ("local", &g.local), ("probe", &g.probe), ("http", &g.web), ("ssh", &g.ssh), ("lfs http", &g.lfs_web), ("lfs ssh", &g.lfs_ssh)];
    for (what, p) in all {
        for secret in ["shadow", "ssl/private", "pki/tls/private", "ssh/ssh_host_ed25519_key", "ssh/ssh_host_rsa_key", "ssh/sshd_config", "krb5.conf", "sudoers"] {
            assert!(!reads(p, secret), "{what} reads {secret}");
        }
        let lfs = what.starts_with("lfs");
        for file in ["resolv.conf", "hosts", "host.conf", "gai.conf", "services"] {
            assert_eq!(reads(p, file), lfs, "{what}: {file}");
        }
        assert_eq!(reads(p, "passwd"), what.ends_with("ssh"), "{what}: passwd is for ssh");
    }
}

// spec: SEC-101
#[test]
fn sec_101_the_base_of_curl_and_git_is_the_system_without_etc_and_the_wide_base_keeps_it() {
    let narrow = crate::sandbox::policies::system_read_without_etc();
    let wide = crate::sandbox::policies::system_read();
    assert!(narrow.len() < wide.len() && narrow.iter().all(|p| wide.contains(p)), "made from the wide list by leaving entries out");
    assert!(wide.iter().filter(|p| is_etc(p)).count() >= 1, "the wide list holds /etc, which pandoc and the others keep");
    assert!(narrow.iter().all(|p| !is_etc(p)), "{narrow:?}");
    assert!(narrow.contains(&PathBuf::from("/usr")), "the libraries stay");
    assert!(is_etc(Path::new("/etc")) && is_etc(Path::new("/private/etc")) && !is_etc(Path::new("/etc/ssl")) && !is_etc(Path::new("/")));
}

// ---------------------------------------------------------------- links and includes (layouts)

#[cfg(unix)]
mod layouts {
    use super::*;
    use std::os::unix::fs::symlink;

    fn me() -> u32 {
        // SAFETY: `geteuid` has no arguments and cannot fail
        unsafe { libc::geteuid() }
    }

    fn put(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn link(target: &Path, at: &Path) {
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        symlink(target, at).unwrap();
    }

    /// The real form of a path of the test folder (which may be reached through a link of the system).
    fn real(p: &Path) -> PathBuf {
        crate::fsutil::plain_path(std::fs::canonicalize(p).unwrap())
    }

    /// An `/etc` at `dir/etc` and what a run with `need` reads of it, with `covered` as the folders the policy reads already.
    fn read(dir: &test_dir::TestDir, need: Need, covered: &[&str]) -> Vec<PathBuf> {
        let covered: Vec<PathBuf> = covered.iter().map(|c| dir.join(c)).collect();
        Etc::at(&dir.join("etc"), dir.path(), me()).read(need, &covered)
    }

    /// What `read` returns beyond the listed entries of `need`.
    fn extra(dir: &test_dir::TestDir, need: Need, covered: &[&str]) -> Vec<PathBuf> {
        let listed = entries_in(&dir.join("etc"), need);
        read(dir, need, covered).into_iter().filter(|p| !listed.contains(p)).collect()
    }

    // spec: SEC-101
    #[test]
    fn sec_101_fedora_links_inside_the_stores_lead_nowhere_new() {
        let dir = test_dir::TestDir::new("etc-fedora");
        let etc = dir.join("etc");
        put(&etc.join("pki/ca-trust/extracted/pem/tls-ca-bundle.pem"), "pem");
        link(&etc.join("pki/ca-trust/extracted/pem/tls-ca-bundle.pem"), &etc.join("pki/tls/certs/ca-bundle.crt"));
        link(Path::new("../pki/tls/certs"), &etc.join("ssl/certs"));
        link(Path::new("../pki/tls/certs/ca-bundle.crt"), &etc.join("ssl/cert.pem"));
        assert_eq!(extra(&dir, Need::CURL, &[]), Vec::<PathBuf>::new(), "ssl/certs is a link to pki/tls/certs, whose files lead into pki/ca-trust");
        assert!(read(&dir, Need::CURL, &[]).contains(&etc.join("ssl/certs")), "the link itself is the entry: Landlock follows it");
    }

    // spec: SEC-101
    #[test]
    fn sec_101_debian_links_into_the_system_folders_are_covered_by_them_and_not_added() {
        let dir = test_dir::TestDir::new("etc-debian");
        let etc = dir.join("etc");
        put(&dir.join("usr/share/ca-certificates/mozilla/Root.crt"), "pem");
        put(&etc.join("ssl/certs/ca-certificates.crt"), "bundle");
        link(&dir.join("usr/share/ca-certificates/mozilla/Root.crt"), &etc.join("ssl/certs/Root.pem"));
        link(Path::new("Root.pem"), &etc.join("ssl/certs/4f06f81d.0"));
        assert_eq!(extra(&dir, Need::CURL, &["usr"]), Vec::<PathBuf>::new(), "below /usr, which the policy reads");
        // where nothing covers the target, the file is added, never its folder
        assert_eq!(extra(&dir, Need::CURL, &[]), vec![real(&dir.join("usr/share/ca-certificates/mozilla/Root.crt"))]);
    }

    // spec: SEC-101
    #[test]
    fn sec_101_arch_links_into_the_listed_ca_certificates_folder_are_covered() {
        let dir = test_dir::TestDir::new("etc-arch");
        let etc = dir.join("etc");
        put(&etc.join("ca-certificates/extracted/tls-ca-bundle.pem"), "pem");
        link(Path::new("../../ca-certificates/extracted/tls-ca-bundle.pem"), &etc.join("ssl/certs/ca-certificates.crt"));
        link(Path::new("../ca-certificates/extracted/tls-ca-bundle.pem"), &etc.join("ssl/cert.pem"));
        assert_eq!(extra(&dir, Need::CURL, &[]), Vec::<PathBuf>::new());
    }

    // spec: SEC-101
    #[test]
    fn sec_101_nixos_links_through_etc_static_into_the_store_are_covered_by_nix() {
        let dir = test_dir::TestDir::new("etc-nixos");
        let etc = dir.join("etc");
        let bundle = dir.join("nix/store/xyz-nss-cacert/etc/ssl/certs/ca-bundle.crt");
        put(&bundle, "bundle");
        link(&bundle, &dir.join("nix/store/abc-etc/etc/ssl/certs/ca-bundle.crt"));
        link(&dir.join("nix/store/abc-etc/etc"), &etc.join("static"));
        link(Path::new("../static/ssl/certs"), &etc.join("ssl/certs"));
        assert_eq!(extra(&dir, Need::CURL, &["nix"]), Vec::<PathBuf>::new());
        assert_eq!(extra(&dir, Need::CURL, &[]), vec![real(&bundle)], "without /nix covered, the one file of the store is named, not the store");
        link(&bundle, &etc.join("ssl/cert.pem"));
        assert_eq!(extra(&dir, Need::CURL, &[]), Vec::<PathBuf>::new(), "a listed entry that leads to the same file covers it");
        assert_eq!(real(&etc.join("ssl/certs")), real(&dir.join("nix/store/abc-etc/etc/ssl/certs")), "the entry leads into the store");
    }

    // spec: SEC-101
    #[test]
    fn sec_101_macos_lists_are_below_private_etc() {
        let dir = test_dir::TestDir::new("etc-macos");
        let etc = dir.join("private/etc");
        put(&etc.join("ssl/cert.pem"), "bundle");
        link(Path::new("private/etc"), &dir.join("etc"));
        let read = Etc::at(&etc, dir.path(), me()).read(Need::GIT_WEB, &[]);
        assert!(read.contains(&etc.join("ssl/cert.pem")) && read.contains(&etc.join("gitconfig")) && read.contains(&etc.join("localtime")), "{read:?}");
        assert!(read.iter().all(|r| r.starts_with(&etc) && *r != etc), "every entry is below private/etc and none is it: {read:?}");
    }

    // spec: SEC-101
    #[test]
    fn sec_101_the_macos_profile_names_a_listed_link_and_the_real_place_it_leads_to() {
        use crate::sandbox::{sbpl, Policy};
        let dir = test_dir::TestDir::new("etc-profile");
        let etc = dir.join("etc");
        put(&dir.join("nix/store/abc-etc/etc/ssl/certs/ca-bundle.crt"), "bundle");
        link(&dir.join("nix/store/abc-etc/etc"), &etc.join("static"));
        link(Path::new("../static/ssl/certs"), &etc.join("ssl/certs"));
        let entry = etc.join("ssl/certs");
        // the profile is matched against the real path, so a link of /etc (nix-darwin's /etc/static, a macOS /etc itself) is named by both
        let both: Vec<PathBuf> = sbpl::with_real(&entry);
        assert!(both.contains(&entry) && both.contains(&real(&dir.join("nix/store/abc-etc/etc/ssl/certs"))), "{both:?}");
        let profile = sbpl::profile(&Policy { read: both, ..Policy::default() }).unwrap();
        assert!(profile.contains(&format!("(subpath \"{}\")", real(&dir.join("nix/store/abc-etc/etc/ssl/certs")).display())), "{profile}");
    }

    // spec: SEC-101
    #[test]
    fn sec_101_a_link_out_of_a_store_adds_its_target_file_and_never_its_folder_a_key_or_a_secret() {
        let dir = test_dir::TestDir::new("etc-out");
        let etc = dir.join("etc");
        put(&dir.join("srv/ca/corp.pem"), "corp");
        put(&dir.join("srv/ca/other.pem"), "other");
        put(&etc.join("ssl/private/host.key"), "KEY");
        put(&etc.join("shadow"), "root:x");
        put(&etc.join("ssh/ssh_host_ed25519_key"), "KEY");
        put(&etc.join("ssl/certs/ca-certificates.crt"), "bundle");
        link(&dir.join("srv/ca/corp.pem"), &etc.join("ssl/certs/corp.pem"));
        link(Path::new("corp.pem"), &etc.join("ssl/certs/abcd.0"));
        link(&dir.join("srv/ca"), &etc.join("ssl/certs/folder"));
        link(&etc.join("ssl/private/host.key"), &etc.join("ssl/certs/key.pem"));
        link(Path::new("../../shadow"), &etc.join("ssl/certs/shadow.pem"));
        link(&etc.join("ssh/ssh_host_ed25519_key"), &etc.join("ssl/certs/hostkey.pem"));
        link(&dir.join("srv/ca/missing.pem"), &etc.join("ssl/certs/dangling.pem"));
        assert_eq!(extra(&dir, Need::CURL, &[]), vec![real(&dir.join("srv/ca/corp.pem"))], "the one file, not srv/ca, not the key, not shadow, not a host key");
        // a store the run does not use is not looked at
        assert_eq!(extra(&dir, Need::GIT, &[]), Vec::<PathBuf>::new(), "a local git run has no certificates");
    }

    // spec: SEC-101
    #[test]
    fn sec_101_the_files_added_for_links_are_bounded_by_a_named_cap() {
        let dir = test_dir::TestDir::new("etc-cap");
        let etc = dir.join("etc");
        let many = MAX_ADDED + 10;
        for i in 0..many {
            put(&dir.join(format!("srv/c{i:04}.pem")), "pem");
            link(&dir.join(format!("srv/c{i:04}.pem")), &etc.join(format!("ssl/certs/c{i:04}.pem")));
        }
        assert_eq!(extra(&dir, Need::CURL, &[]).len(), MAX_ADDED, "at most MAX_ADDED files");
        assert_eq!(MAX_SCANNED, 4096, "entries looked at in the certificate folders and ssh_config.d");
    }

    // spec: SEC-101
    #[test]
    fn sec_101_the_include_chain_of_ssh_config_adds_the_files_outside_the_listed_places() {
        let dir = test_dir::TestDir::new("etc-include");
        let etc = dir.join("etc");
        put(&dir.join("srv/ssh/extra.conf"), "Host x\n");
        put(&etc.join("ssh/ssh_config"), &format!("Include {}/ssh/ssh_config.d/*.conf\nInclude {}/srv/ssh/extra.conf\nInclude local.conf\nInclude {}/ssh/sshd_config\n", etc.display(), dir.display(), etc.display()));
        put(&etc.join("ssh/ssh_config.d/10-a.conf"), "Host a\n");
        put(&etc.join("ssh/local.conf"), "Host l\n");
        put(&etc.join("ssh/sshd_config"), "PermitRootLogin no\n");
        // compared through the real paths: where the folder of a test is reached through a link (macOS) a file has two forms
        let reals = |got: Vec<PathBuf>| got.iter().map(|p| real(p)).collect::<std::collections::BTreeSet<_>>();
        let want = |files: &[PathBuf]| files.iter().map(|p| real(p)).collect::<std::collections::BTreeSet<_>>();
        let got = extra(&dir, Need::GIT_SSH, &[]);
        assert_eq!(reals(got), want(&[dir.join("srv/ssh/extra.conf"), etc.join("ssh/local.conf")]), "the files the chain names that no entry covers; not ssh_config.d (listed), not sshd_config");
        // an included file below a folder that the policy reads is covered
        assert_eq!(reals(extra(&dir, Need::GIT_SSH, &["srv"])), want(&[etc.join("ssh/local.conf")]));
        // a run without ssh does not look at ssh_config
        assert_eq!(extra(&dir, Need::GIT_WEB, &[]), Vec::<PathBuf>::new());
    }

    // spec: SEC-101
    #[test]
    fn sec_101_an_included_link_is_added_as_ssh_opens_it_and_as_the_real_file_where_that_is_not_covered() {
        let dir = test_dir::TestDir::new("etc-include-link");
        let etc = dir.join("etc");
        put(&dir.join("srv/a.conf"), "Host a\n");
        put(&dir.join("usr/lib/b.conf"), "Host b\n");
        link(&dir.join("srv/a.conf"), &etc.join("corp/a.conf"));
        link(&dir.join("usr/lib/b.conf"), &etc.join("corp/b.conf"));
        put(&etc.join("ssh/ssh_config"), &format!("Include {0}/corp/a.conf\nInclude {0}/corp/b.conf\n", etc.display()));
        let got = extra(&dir, Need::GIT_SSH, &["usr"]);
        assert!(got.contains(&etc.join("corp/a.conf")), "the path ssh opens, so that the overlay of the user namespace finds it readable: {got:?}");
        assert!(got.iter().any(|p| real(p) == real(&dir.join("srv/a.conf")) && !p.is_symlink()), "and the real file Landlock follows it to: {got:?}");
        assert!(got.contains(&etc.join("corp/b.conf")), "a link whose target is covered is still added as written: {got:?}");
        assert!(!got.iter().any(|p| real(p) == real(&dir.join("usr/lib/b.conf")) && !p.is_symlink()), "the covered real file is not added: {got:?}");
    }

    // spec: SEC-101
    #[test]
    fn sec_101_a_link_in_ssh_config_d_to_a_file_outside_is_added_and_one_to_a_host_key_is_not() {
        let dir = test_dir::TestDir::new("etc-sshd");
        let etc = dir.join("etc");
        put(&dir.join("srv/ssh/50-corp.conf"), "Host c\n");
        put(&etc.join("ssh/ssh_config"), "Host *\n");
        put(&etc.join("ssh/ssh_host_rsa_key"), "KEY");
        link(&dir.join("srv/ssh/50-corp.conf"), &etc.join("ssh/ssh_config.d/50-corp.conf"));
        link(&etc.join("ssh/ssh_host_rsa_key"), &etc.join("ssh/ssh_config.d/99-key.conf"));
        assert_eq!(extra(&dir, Need::GIT_SSH, &[]), vec![real(&dir.join("srv/ssh/50-corp.conf"))]);
    }

    // spec: SEC-101
    #[test]
    fn sec_101_the_listed_entries_do_not_depend_on_what_the_system_has() {
        let dir = test_dir::TestDir::new("etc-empty");
        for need in [Need::BASE, Need::CURL, Need::GIT_SSH, Need::LFS] {
            assert_eq!(read(&dir, need, &[]), entries_in(&dir.join("etc"), need), "nothing there: the same list");
        }
    }
}

// ---------------------------------------------------------------- the message of a missing store

// spec: SEC-101
#[test]
fn sec_101_a_missing_store_is_told_with_the_places_looked_at_and_the_variable_that_names_another() {
    let dir = test_dir::TestDir::new("etc-hint");
    let etc = Etc {
        root: dir.join("etc"),
        outside: vec![dir.join("usr/share/ca-certificates")],
        scan: false,
        #[cfg(unix)]
        trust: crate::sandbox::overlay::Trust::new(0),
    };
    let hint = etc.certificate_hint(false).expect("no store: a hint");
    for place in ["ssl/certs", "pki/tls/certs", "pki/ca-trust", "ca-certificates", "ssl/cert.pem"] {
        assert!(hint.contains(&dir.join("etc").join(place).display().to_string()), "{place} in {hint}");
    }
    assert!(hint.contains(&dir.join("usr/share/ca-certificates").display().to_string()) && hint.contains("SSL_CERT_FILE") && hint.contains("http.sslCAInfo"), "{hint}");
    assert_eq!(etc.certificate_hint(true), None, "a variable or a setting names a store: the failure is the server's");
    std::fs::create_dir_all(dir.join("etc/pki/tls/certs")).unwrap();
    assert_eq!(etc.certificate_hint(false), None, "a store is there (a curl with its own would not say so either)");
}

// spec: SEC-101
#[test]
fn sec_101_a_store_named_by_a_variable_or_by_the_persons_git_configuration_is_named_and_the_text_is_read_per_section() {
    let none = |_: &str| -> Option<String> { None };
    assert!(!store_named(&none, &[]));
    for var in ["SSL_CERT_FILE", "SSL_CERT_DIR", "CURL_CA_BUNDLE", "GIT_SSL_CAINFO", "GIT_SSL_CAPATH", "NIX_SSL_CERT_FILE"] {
        assert!(store_named(&|n: &str| (n == var).then(|| "/x".to_string()), &[]), "{var}");
        assert!(!store_named(&|n: &str| (n == var).then(String::new), &[]), "{var} empty names nothing");
    }
    assert!(config_names_store("[http]\n\tsslCAInfo = /etc/corp/ca.pem\n"));
    assert!(config_names_store("[http \"https://git.corp\"]\n\tsslCAPath = \"/etc/corp/ca\"\n"));
    assert!(!config_names_store("[core]\n\tsslCAInfo = /x\n"), "only the http section");
    assert!(!config_names_store("[http]\n\tsslCAInfo =\n\tproxy = x\n"), "an empty value names nothing");
    assert!(store_named(&none, &["[user]\n name = a\n".into(), "[http]\n sslcainfo = /x\n".into()]));
}

// spec: SEC-101
#[test]
fn sec_101_the_one_hint_function_adds_the_hint_only_after_exit_60_and_77_and_after_the_words() {
    for code in [0, 1, 6, 7, 28, 35, 97] {
        assert_eq!(with_store_hint(code, "words".into()), "words", "curl {code}");
    }
    for code in [60, 77] {
        let told = with_store_hint(code, "words.".into());
        match certificate_hint() {
            Some(hint) => assert_eq!(told, format!("words. {hint}")),
            None => assert_eq!(told, "words."),
        }
    }
}
