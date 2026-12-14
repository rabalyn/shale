//! The policies of the TeX programs that are not a compile and of the TeX Live install (SEC-060, SEC-B13), and the
//! real `tar` against the kernel: an archive that names a file outside its folder cannot make one.

use super::engine::{Engine, Kind};
use super::tool_policy::*;
use crate::sandbox::Env;
use std::path::{Path, PathBuf};
use std::time::Duration;
use test_dir::TestDir;

/// A TeX Live tree below `dir`: `bin/x/` and `texmf-dist/`, and the engine for its programs.
fn tree(dir: &Path) -> Engine {
    let bin = dir.join("bin").join("x");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(dir.join("texmf-dist")).unwrap();
    Engine::new(Kind::Managed, bin)
}

// spec: SEC-060
#[test]
fn sec_060_a_tex_program_reads_the_system_and_the_tree_and_writes_only_what_it_is_given() {
    let dir = TestDir::new("tool-policy");
    let (root, work) = (dir.join("texlive"), dir.join("work"));
    let engine = tree(&root);
    let home = dir.join("home");
    std::fs::create_dir_all(home.join(".texlive2026")).unwrap();
    std::fs::create_dir_all(home.join("Documents")).unwrap();
    let p = engine_tool(&engine, &Tool { write: std::slice::from_ref(&work), ..Tool::default() }, Some(&home));
    for must in [root.clone(), engine.bin_dir.clone(), PathBuf::from("/usr"), home.join(".texlive2026"), home.join("texmf")] {
        assert!(p.read.contains(&must), "{} is read: {:?}", must.display(), p.read);
    }
    assert!(!p.read.iter().any(|r| r == &home || r.starts_with(home.join("Documents"))), "the home itself is not read");
    assert_eq!(p.write, [work, PathBuf::from("/dev/null")], "only the work folder");
    assert!(!p.network && p.ports.is_empty(), "no network");
    let Env::Clean(names) = &p.env else { panic!("a clean environment") };
    assert!(names.iter().any(|n| n == "PATH") && !names.iter().any(|n| n == "https_proxy"), "no proxy where there is no network");
}

// spec: SEC-060
#[test]
fn sec_060_tlmgr_writes_its_tree_and_a_private_folder_and_connects_to_the_mirror_only() {
    let dir = TestDir::new("tool-policy-tlmgr");
    let (root, tmp) = (dir.join("texlive"), dir.join("tmp"));
    let engine = tree(&root);
    let ports = mirror_ports("https://mirror.example.org/tlnet");
    let p = engine_tool(&engine, &Tool { write: std::slice::from_ref(&root), tmp: Some(&tmp), ports: &ports, timeout: Some(Duration::from_secs(60)) }, None);
    assert_eq!(p.write, [root, tmp, PathBuf::from("/dev/null")]);
    assert!(p.network && p.ports == [443], "{:?}", p.ports);
    assert_eq!(p.budget.cpu_secs, Some(75));
    let Env::Clean(names) = &p.env else { panic!("a clean environment") };
    assert!(names.iter().any(|n| n == "https_proxy") && names.iter().any(|n| n == "TMPDIR"));
}

// spec: SEC-060
#[test]
fn sec_060_the_ports_of_a_mirror_are_its_own_and_those_of_https() {
    assert_eq!(mirror_ports("https://mirror.example.org/tlnet"), [443]);
    assert_eq!(mirror_ports("https://mirror.example.org:8443/tlnet"), [443, 8443]);
    assert_eq!(mirror_ports("http://127.0.0.1:3000/tlnet"), [80, 443, 3000]);
    assert_eq!(mirror_ports("ftp://mirror.example.org/tlnet"), [80, 443], "an address that names no port gets the two of the web");
}

// spec: SEC-060
#[test]
fn sec_060_the_installer_writes_its_tree_its_folder_and_a_private_temporary_folder_and_reads_no_home() {
    let (inst, target, tmp) = (Path::new("/work/installer"), Path::new("/data/shale/texlive.partial"), Path::new("/work/tmp"));
    let p = installer(inst, Path::new("/work/texlive.profile"), target, tmp, "https://mirror.example.org/tlnet", Duration::from_secs(60));
    assert!(p.read.contains(&PathBuf::from("/work/texlive.profile")), "the profile is read");
    assert_eq!(p.write, [target.to_path_buf(), inst.to_path_buf(), tmp.to_path_buf(), PathBuf::from("/dev/null")]);
    assert!(p.read.contains(&inst.to_path_buf()) && p.read.contains(&PathBuf::from("/usr")));
    assert!(p.read.iter().all(|r| !r.starts_with("/home") && !r.starts_with("/Users")), "no home: {:?}", p.read);
    assert!(p.network && p.ports == [443]);
    // a program that is only asked whether it works has nothing to write and no network
    let q = probe(Duration::from_secs(20));
    assert!(!q.network && q.write == [PathBuf::from("/dev/null")]);
}

// ---------------------------------------------------------------- the real installer

// spec: SEC-060
#[test]
#[ignore = "downloads TeX Live from the internet (about 100 MB, minutes): cargo test -- --ignored sec_060_a_real_install"]
fn sec_060_a_real_install_of_tex_live_works_with_curl_tar_install_tl_and_tlmgr_in_the_sandbox() {
    use super::install::{install, Env as InstallEnv, Handle};
    let data = TestDir::new("real-install");
    let env = InstallEnv { data: data.to_path_buf(), repository: super::engine::DEFAULT_REPOSITORY.to_string(), latex: None };
    let done = install(&env, &Handle::default(), &|| {}).unwrap_or_else(|e| panic!("the install failed in the sandbox: {e}"));
    let root = super::engine::managed_root(&data);
    assert!(root.join("bin").is_dir(), "{done:?}");

    // the Settings check and the font names database, confined, against the tree that was just installed (the install above
    // built the database with the engine of a test build, which is not confined: it is thrown away and built again here)
    use std::time::Instant;
    fn find(dir: &Path, starts: &str, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                find(&p, starts, out);
            } else if e.file_name().to_string_lossy().starts_with(starts) {
                out.push(p);
            }
        }
    }
    let names = |root: &Path| {
        let mut v = vec![];
        find(root, "luaotfload-names", &mut v);
        v
    };
    let wipe = |root: &Path| {
        let mut v = vec![];
        find(root, "luaotfload-names", &mut v);
        for f in v {
            let _ = std::fs::remove_file(f);
        }
    };
    let bin = super::engine::managed_bin_dir(&root).expect("a bin folder");
    let engine = Engine { confine: true, ..Engine::new(Kind::Managed, bin) };
    wipe(&root);
    assert!(names(&root).is_empty());
    // the install and update path: `luaotfload-tool --update` with the tree as its write folder
    let t = Instant::now();
    let mut update = engine.tool("luaotfload-tool", &Tool { write: std::slice::from_ref(&root), timeout: Some(Duration::from_secs(1800)), ..Tool::default() });
    update.arg("--update");
    let run = crate::proc_run::run(update, Duration::from_secs(1800), None, |_| {}).unwrap();
    assert!(run.success(), "luaotfload-tool failed in the sandbox: {}", run.tail_text());
    assert!(!names(&root).is_empty(), "the font names database was built in the tree of the TeX");
    eprintln!("TIMING luaotfload-tool --update confined: {:?}", t.elapsed());
    // the Settings check path: the probe, then the font names database where the next compile (the add-on's helper, EXT-280) copies it from; the compile itself runs in the
    // sandbox of the add-on's helper and is tested in its crate
    wipe(&root);
    let t = Instant::now();
    let engine = super::engine::probe(engine).unwrap_or_else(|e| panic!("the check of the TeX failed in the sandbox: {e}"));
    eprintln!("TIMING probe confined: {:?}", t.elapsed());
    let t = Instant::now();
    let work = test_dir::TestDir::new("tool-policy-fonts");
    wipe(&root);
    assert!(super::confine::ensure_font_names(&engine, &work, None), "the font names database is built in the sandbox of the host's own tools");
    eprintln!("TIMING font names database confined: {:?}", t.elapsed());
    assert!(!names(&root).is_empty(), "the font names database of the TeX was built where the next compile copies it from");
}

#[cfg(target_os = "linux")]
mod kernel {
    use super::*;
    use crate::program::{confined, unconfined, Why};

    // ---------------------------------------------------------------- tar against the kernel

    /// One member of a ustar archive: the name is split into prefix and name where it is longer than 100 bytes.
    fn member(name: &str, data: &[u8]) -> Vec<u8> {
        let (prefix, short) = if name.len() > 100 {
            let at = name[..name.len() - 1].rmatch_indices('/').map(|(i, _)| i).find(|&i| name.len() - i - 1 <= 100 && i <= 155).expect("a name that splits");
            (&name[..at], &name[at + 1..])
        } else {
            ("", name)
        };
        let mut h = [0u8; 512];
        let mut put = |at: usize, text: &str| h[at..at + text.len()].copy_from_slice(text.as_bytes());
        put(0, short);
        put(100, "0000644\0");
        put(108, "0000765\0"); // uid 501, as in the archive of install-tl
        put(116, "0000000\0");
        put(124, &format!("{:011o}\0", data.len()));
        put(136, "00000000000\0");
        put(148, "        ");
        put(156, "0");
        put(257, "ustar\0");
        put(263, "00");
        put(345, prefix);
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        h[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        let mut out = h.to_vec();
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
        out
    }

    fn archive(members: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out: Vec<u8> = members.iter().flat_map(|(n, d)| member(n, d)).collect();
        out.extend_from_slice(&[0u8; 1024]);
        out
    }

    /// Run `tar -xP` (names are kept as they are: the program's own refusal of `..` and `/` is set aside) on `archive`
    /// into `into`, in the sandbox or not.
    fn unpack(archive: &Path, into: &Path, sandbox: bool) {
        let mut cmd = if sandbox { confined("tar", &tar(archive, into, Duration::from_secs(60))) } else { unconfined("tar", Why::TestOnly) };
        cmd.arg("-xPf").arg(archive).arg("-C").arg(into).arg("--no-same-owner");
        let _ = cmd.output().expect("tar is there");
    }

    // spec: TEX-002
    #[test]
    fn tex_002_root_in_a_container_without_the_owner_of_the_archive_unpacks_the_installer() {
        let dir = TestDir::new("tar-owner");
        let (file, into) = (dir.join("a.tar"), dir.join("unpack"));
        std::fs::create_dir(&into).unwrap();
        std::fs::write(&file, archive(&[("install-tl-20260101/install-tl", b"fine")])).unwrap();
        // root in a user namespace that has no other user
        let as_root = |program: &str| {
            let mut cmd = unconfined("unshare", Why::TestOnly);
            cmd.arg("--map-root-user").arg(program);
            cmd
        };
        if !as_root("true").output().is_ok_and(|o| o.status.success()) {
            eprintln!("skipping: no unshare, or no user namespaces here");
            return;
        }
        let out = as_root("tar").args(crate::pdf::tex::install::unpack_args(&file, &into)).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(std::fs::read_to_string(into.join("install-tl")).unwrap(), "fine");
    }

    // spec: SEC-060, SEC-062
    #[test]
    fn sec_060_tar_in_the_sandbox_cannot_write_outside_the_folder_it_unpacks_into() {
        if unconfined("tar", Why::TestOnly).arg("--version").output().is_err() || !crate::sandbox::available() {
            eprintln!("skipping: no tar, or this kernel has no Landlock");
            return;
        }
        let dir = TestDir::new("tar-escape");
        let (into, abs_dir) = (dir.join("unpack"), dir.join("absolute"));
        let (into_free, abs_free) = (dir.join("unpack-free"), dir.join("absolute-free"));
        for d in [&into, &abs_dir, &into_free, &abs_free] {
            std::fs::create_dir_all(d).unwrap();
        }
        let abs_name = |d: &Path| d.join("abs.txt").to_string_lossy().trim_start_matches('/').to_string();
        // a member that climbs out of the folder, one with an absolute name (the leading slash is added back below), one that is fine
        let make = |abs: &Path| archive(&[("ok.txt", b"fine"), ("../escape.txt", b"out"), (&format!("/{}", abs_name(abs)), b"abs")]);
        let (sandboxed, free) = (dir.join("a.tar"), dir.join("b.tar"));
        std::fs::write(&sandboxed, make(&abs_dir)).unwrap();
        std::fs::write(&free, make(&abs_free)).unwrap();
        // without the sandbox the names are followed (so the test shows something)
        unpack(&free, &into_free, false);
        assert!(dir.join("escape.txt").exists() && abs_free.join("abs.txt").exists(), "tar -P writes outside when nothing stops it");
        std::fs::remove_file(dir.join("escape.txt")).unwrap();
        // in the sandbox it cannot
        unpack(&sandboxed, &into, true);
        assert!(!dir.join("escape.txt").exists(), "no file next to the folder");
        assert!(!abs_dir.join("abs.txt").exists(), "no file at the absolute name");
        assert_eq!(std::fs::read_to_string(into.join("ok.txt")).unwrap(), "fine", "what belongs in the folder is unpacked");
    }
}

// spec: SEC-060
#[test]
fn sec_060_every_policy_with_network_may_open_unix_sockets_for_name_resolution() {
    // names may be resolved over a unix socket (nss-resolve, nscd): a confined program with the network but no
    // unix socket can fail to resolve a host (measured: curl without read access to /run/systemd/resolve). Every constructor is listed, so a
    // new policy with a network is tested here; the exceptions have a reason.
    use crate::sandbox::curl::{self, Fetch};
    use crate::sandbox::policies::git::{self, GitRun, Remote};
    let dir = TestDir::new("tool-policy-sockets");
    let (root, tmp, vault) = (dir.join("texlive"), dir.join("tmp"), dir.join("vault"));
    let engine = tree(&root);
    let ports = mirror_ports("https://mirror.example.org/tlnet");
    let env = |_: &str| -> Option<std::ffi::OsString> { None };
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: &vault, git_dirs: &[], temp: &tmp, env: &env };
    let fetch = Fetch { url: "https://example.org/", output_dir: None, timeout: Duration::from_secs(5), max_bytes: None, read_also: &[] };
    let gnupg = crate::sandbox::policies::GnupgDirs::default();
    let all = [
        ("curl", curl::curl(&fetch)),
        ("curl to this computer", curl::curl(&Fetch { url: "http://127.0.0.1:3000/", ..fetch })),
        ("tlmgr and other TeX tools with a mirror", engine_tool(&engine, &Tool { write: std::slice::from_ref(&root), tmp: Some(&tmp), ports: &ports, timeout: None }, None)),
        ("the TeX Live installer", installer(Path::new("install-tl"), Path::new("p"), &root, &tmp, "https://mirror.example.org/tlnet", Duration::from_secs(5))),
        ("a TeX tool with no ports", engine_tool(&engine, &Tool::default(), None)),
        ("tar", curl::tar(Path::new("a.tar"), &tmp, Duration::from_secs(5))),
        ("a probe", probe(Duration::from_secs(5))),
        ("git local", git::local(&run)),
        ("git probe", git::probe(Path::new("/usr/bin/git"), None)),
        ("git over ssh", git::remote(&run, &Remote::Ssh(None))),
        ("git over https", git::remote(&run, &Remote::Web(443))),
        ("git to an unknown address", git::remote(&run, &Remote::Unknown)),
        ("git to a folder", git::remote(&run, &Remote::Local(vault.clone()))),
        ("gpg in a throw-away home", crate::sandbox::policies::gnupg_verify(Path::new("/usr/bin/gpg"), &gnupg, &[], &tmp)),
        ("gpg on the person's keys", crate::sandbox::policies::gnupg_own(Path::new("/usr/bin/gpg"), &gnupg, &[], &tmp)),
        ("gpgconf", crate::sandbox::policies::gnupg_query(Path::new("/usr/bin/gpgconf"))),
    ];
    let mut with_network = 0;
    for (name, p) in &all {
        if p.network {
            with_network += 1;
            let resolver = curl::resolver_sockets();
            assert!(resolver.iter().all(|s| p.unix_sockets.contains(s)), "{name} has the network and so needs the resolver's socket: {:?} of {:?}", p.unix_sockets, resolver);
        }
    }
    assert!(with_network >= 7, "the list holds the policies with a network: {with_network}");
    // the exception to "no network, no socket": the agent of gpg (a socket of the person's, not a name server)
    let sockets_without_network: Vec<&str> = all.iter().filter(|(_, p)| !p.network && !p.unix_sockets.is_empty()).map(|(n, _)| *n).collect();
    assert_eq!(sockets_without_network, ["gpg in a throw-away home", "gpg on the person's keys"], "only the agent of gpg needs a socket without a network");
}
