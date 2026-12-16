//! The policies of pandoc, ffmpeg and the recorder (SEC-060): what each reads and writes (pure, on every system), and
//! the real programs against the kernel (Linux with Landlock; they skip with a printed note where the program or
//! Landlock is missing).

use super::*;
use crate::sandbox::Env;

const MINUTE: Duration = Duration::from_secs(120);

fn reads(p: &Policy, path: &str) -> bool {
    p.read.iter().any(|r| r == Path::new(path))
}

/// What the policy lets a program write, without the folders that other tests' stand-ins write in.
fn writes(p: &Policy) -> Vec<&Path> {
    let standins = test_writes();
    p.write.iter().filter(|w| !standins.contains(w)).map(PathBuf::as_path).collect()
}

fn is_clean(p: &Policy) -> bool {
    match &p.env {
        Env::Clean(names) => names.iter().all(|n| n != "HOME" && n != "USERPROFILE") && names.iter().any(|n| n == "PATH") && names.iter().any(|n| n == "GHCRTS"),
        Env::Inherit => false,
    }
}

// spec: SEC-060
#[test]
fn sec_060_the_import_of_a_word_file_reads_that_file_the_filter_and_the_system_and_writes_in_its_temporary_folder_only() {
    let dir = test_dir::TestDir::new("policy-import");
    let (docx, filter, work) = (dir.join("in/a.docx"), dir.join("work/filter.lua"), dir.join("work"));
    let p = pandoc_import(Path::new("/usr/bin/pandoc"), &docx, &filter, &work, MINUTE);
    assert!(p.read.contains(&docx) && p.read.contains(&filter) && reads(&p, "/usr"), "{:?}", p.read);
    assert!(!p.read.iter().any(|r| docx.starts_with(r) && r != &docx), "not the folder of the Word file, so no other file beside it: {:?}", p.read);
    assert_eq!(writes(&p), [Path::new("/dev/null"), work.as_path()]);
    assert!(!p.network && p.ports.is_empty(), "no network");
    assert_eq!(p.budget.cpu_secs, Some(120), "the CPU budget is the time limit of the import");
    assert!(is_clean(&p), "a clean environment: {:?}", p.env);
    assert!(!p.read.iter().any(|r| r == Path::new("/") || r == Path::new("/home") || r == Path::new("/tmp")));
}

// spec: SEC-060, SEC-038
#[test]
fn sec_060_the_export_to_a_word_file_reads_the_vault_and_its_work_folder_and_writes_in_the_work_folder_only() {
    let dir = test_dir::TestDir::new("policy-export");
    let (vault, work, pictures) = (dir.join("vault"), dir.join("work"), dir.join("web-pictures"));
    let p = pandoc_export(Path::new("/usr/bin/pandoc"), &vault, std::slice::from_ref(&pictures), &work, Duration::from_secs(60));
    assert!(p.read.contains(&vault) && p.read.contains(&pictures) && reads(&p, "/usr"));
    assert_eq!(writes(&p), [Path::new("/dev/null"), work.as_path()], "the vault is read, never written");
    assert!(!p.network && p.ports.is_empty());
    assert_eq!(p.budget.cpu_secs, Some(60));
    assert!(is_clean(&p));
    // a query (`--version`, the default reference document) writes nothing and reads no file of the person's
    let q = pandoc_query(Path::new("/usr/bin/pandoc"));
    assert_eq!(writes(&q), [Path::new("/dev/null")]);
    assert!(!q.network && !q.read.contains(&vault) && is_clean(&q) && q.budget.cpu_secs.is_some());
}

// spec: SEC-060
#[test]
fn sec_060_ffmpeg_and_ffprobe_read_the_one_file_and_write_nothing_and_the_recorder_writes_in_the_folder_of_its_clip() {
    let dir = test_dir::TestDir::new("policy-media");
    let video = dir.join("clips/a.mp4");
    let m = media(Path::new("/usr/bin/ffmpeg"), &video, MediaRun::Playback);
    assert!(m.read.contains(&video) && reads(&m, "/usr"));
    assert!(!m.read.contains(&dir.join("clips")), "only the file, not its folder");
    assert_eq!(writes(&m), [Path::new("/dev/null")]);
    assert!(!m.network && is_clean(&m) && m.budget.cpu_secs.is_none(), "a long clip may play for hours: no CPU budget");
    let out = dir.join("out");
    let r = recorder(Path::new("/usr/bin/ffmpeg"), &out);
    assert_eq!(writes(&r), [Path::new("/dev/null"), out.as_path()]);
    assert!(!r.network && is_clean(&r) && reads(&r, "/usr"));
}

// spec: SEC-060
#[test]
fn sec_060_the_install_folder_of_a_program_and_its_data_are_read_and_a_link_is_followed() {
    let dir = test_dir::TestDir::new("policy-install");
    let (bin, data) = (dir.join("pandoc-3/bin"), dir.join("pandoc-3/share/pandoc"));
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(bin.join("pandoc"), b"x").unwrap();
    let dirs = install_dirs(&bin.join("pandoc"));
    assert!(dirs.contains(&bin) && dirs.contains(&data), "{dirs:?}");
    assert!(!dirs.iter().any(|d| d == &dir.to_path_buf() || d == Path::new("/")), "not the folder above the install: {dirs:?}");
    assert!(install_dirs(Path::new("no-such-program-sec060")).is_empty());
    #[cfg(unix)]
    {
        let links = dir.join("links");
        std::fs::create_dir_all(&links).unwrap();
        std::os::unix::fs::symlink(bin.join("pandoc"), links.join("pandoc")).unwrap();
        let dirs = install_dirs(&links.join("pandoc"));
        assert!(dirs.contains(&links) && dirs.contains(&bin.canonicalize().unwrap()), "{dirs:?}");
    }
}

// spec: SEC-060
#[test]
fn sec_060_the_data_folders_of_a_pandoc_are_found_for_a_relocatable_a_system_and_a_cabal_layout_and_none() {
    let dir = test_dir::TestDir::new("policy-data-layouts");
    // relocatable: <root>/bin/pandoc and <root>/share/pandoc
    let reloc = dir.join("reloc");
    std::fs::create_dir_all(reloc.join("bin")).unwrap();
    std::fs::create_dir_all(reloc.join("share").join("pandoc")).unwrap();
    assert_eq!(pandoc_data_under(&reloc), vec![reloc.join("share").join("pandoc")]);
    // a prefix like /usr: share/pandoc is the data, a sibling folder of other programs is not
    let prefix = dir.join("prefix");
    std::fs::create_dir_all(prefix.join("share").join("pandoc").join("data")).unwrap();
    std::fs::create_dir_all(prefix.join("share").join("doc").join("pandoc-extra")).unwrap();
    assert_eq!(pandoc_data_under(&prefix), vec![prefix.join("share").join("pandoc")]);
    // cabal and stack: share/<arch>-<os>-ghc-<version>/pandoc-<version>, and not a folder of another package
    let cabal = dir.join("cabal");
    let tuple = cabal.join("share").join("x86_64-linux-ghc-9.6.7");
    std::fs::create_dir_all(tuple.join("pandoc-3.11")).unwrap();
    std::fs::create_dir_all(tuple.join("other-1.0")).unwrap();
    std::fs::create_dir_all(cabal.join("share").join("misc").join("pandoc-fake")).unwrap();
    assert_eq!(pandoc_data_under(&cabal), vec![tuple.join("pandoc-3.11")]);
    // none: a pandoc with its data embedded has no folder, and a missing root gives nothing
    let bare = dir.join("bare");
    std::fs::create_dir_all(bare.join("bin")).unwrap();
    assert!(pandoc_data_under(&bare).is_empty());
    assert!(pandoc_data_under(&dir.join("missing")).is_empty());
    // the install folders of a program name them, for the binary of each layout
    std::fs::create_dir_all(cabal.join("bin")).unwrap();
    std::fs::write(cabal.join("bin").join("pandoc"), b"x").unwrap();
    let dirs = install_dirs(&cabal.join("bin").join("pandoc"));
    assert!(dirs.contains(&tuple.join("pandoc-3.11")), "{dirs:?}");
    let dirs = install_dirs(&bare.join("bin").join("missing"));
    assert!(!dirs.iter().any(|d| d.starts_with(bare.join("share"))), "{dirs:?}");
}

// spec: SEC-060
#[test]
fn sec_060_the_persons_pandoc_user_data_folder_is_never_an_install_data_folder_even_for_a_pandoc_in_their_local_bin() {
    let dir = test_dir::TestDir::new("policy-data-user");
    let home = dir.join("home");
    let local = home.join(".local");
    let canary = local.join("share").join("pandoc");
    for d in [local.join("bin"), canary.clone(), home.join(".pandoc"), home.join("share").join("pandoc")] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(canary.join("canary.lua"), b"x").unwrap();
    // a fake pandoc in ~/.local/bin: root ~/.local, whose share/pandoc is the person's own folder
    let user = user_data_dirs(Some(&home), None);
    assert_eq!(user, vec![canary.clone(), home.join(".pandoc")]);
    assert!(pandoc_data_under_with(&local, Some(&home), &user).is_empty());
    // XDG_DATA_HOME elsewhere: that folder is the user folder and is not granted, ~/.local/share/pandoc is no longer one
    let (xroot, xdg) = (dir.join("xroot"), dir.join("xroot").join("share"));
    std::fs::create_dir_all(xdg.join("pandoc")).unwrap();
    let user = user_data_dirs(Some(&home), Some(&xdg));
    assert_eq!(user, vec![xdg.join("pandoc"), home.join(".pandoc")]);
    assert!(pandoc_data_under_with(&xroot, Some(&home), &user).is_empty());
    assert_eq!(pandoc_data_under_with(&local, Some(&home), &user), vec![canary.clone()], "no longer the user folder (and so install data again)");
    // a relative XDG_DATA_HOME is ignored, as pandoc does
    assert_eq!(user_data_dirs(Some(&home), Some(Path::new("rel"))), user_data_dirs(Some(&home), None));
    // ~/.pandoc is never granted, whatever the root
    assert!(!pandoc_data_under_with(&home, Some(&home), &user).contains(&home.join(".pandoc")));
    // a root that is the home itself (~/bin/pandoc, ~/share/pandoc) gets nothing
    assert!(pandoc_data_under_with(&home, Some(&home), &user).is_empty());
    // a system prefix keeps its share/pandoc; a link into the user folder is dropped by its real path
    let prefix = dir.join("usr");
    std::fs::create_dir_all(prefix.join("share").join("pandoc")).unwrap();
    assert_eq!(pandoc_data_under_with(&prefix, Some(&home), &user_data_dirs(Some(&home), None)), vec![prefix.join("share").join("pandoc")]);
    #[cfg(unix)]
    {
        let linked = dir.join("linked");
        std::fs::create_dir_all(linked.join("share")).unwrap();
        std::os::unix::fs::symlink(&canary, linked.join("share").join("pandoc")).unwrap();
        assert!(pandoc_data_under_with(&linked, Some(&home), &user_data_dirs(Some(&home), None)).is_empty());
    }
    // the cabal tuple folder below ~/.local is install data and stays
    let tuple = local.join("share").join("x86_64-linux-ghc-9.6.7").join("pandoc-3.11");
    std::fs::create_dir_all(&tuple).unwrap();
    assert_eq!(pandoc_data_under_with(&local, Some(&home), &user_data_dirs(Some(&home), None)), vec![tuple]);
}

// spec: SEC-060
#[test]
fn sec_060_no_pandoc_policy_reads_a_user_data_folder_and_a_private_home_moves_it_into_the_work_folder() {
    let dir = test_dir::TestDir::new("policy-user-data");
    let pandoc = dir.join("bin").join("pandoc");
    let user = dir.join("share").join("pandoc");
    let (input, filter, work) = (dir.join("in.docx"), dir.join("f.lua"), dir.join("work"));
    let policies = [pandoc_query(&pandoc), pandoc_import(&pandoc, &input, &filter, &work, MINUTE), pandoc_export(&pandoc, &dir.join("vault"), &[], &work, MINUTE)];
    for p in &policies {
        assert!(!p.read.iter().any(|r| user.starts_with(r) && !system_read().contains(r)), "{:?}", p.read);
        assert!(!writes(p).iter().any(|w| user.starts_with(w)));
    }
    // the import and the export start pandoc with a private home: its user data folder is `<home>/pandoc`, in the work folder
    let mut cmd = Command::new("x");
    private_home(&mut cmd, &work.join("home"));
    let xdg = cmd.get_envs().find(|(k, _)| *k == "XDG_DATA_HOME").and_then(|(_, v)| v).map(PathBuf::from);
    assert_eq!(xdg, Some(work.join("home")));
}

// spec: SEC-060
#[test]
fn sec_060_a_private_home_is_the_home_and_the_temporary_folder_of_the_command() {
    let mut cmd = Command::new("x");
    private_home(&mut cmd, Path::new("/some/home"));
    let env: std::collections::HashMap<_, _> = cmd.get_envs().map(|(k, v)| (k.to_string_lossy().into_owned(), v.map(|v| v.to_string_lossy().into_owned()))).collect();
    for name in ["HOME", "TMPDIR", "TEMP", "TMP", "XDG_DATA_HOME"] {
        assert_eq!(env[name].as_deref(), Some("/some/home"), "{name}");
    }
}

// spec: SEC-060
#[cfg(unix)]
#[test]
fn sec_060_a_folder_allowed_for_a_stand_in_is_gone_from_the_policies_built_after_the_guard_is_dropped() {
    let dir = test_dir::TestDir::new("policy-guard");
    let folder = dir.join("records");
    let guard = allow_writes_in_tests(&folder);
    assert!(pandoc_query(Path::new("/usr/bin/pandoc")).write.contains(&folder), "while the guard lives");
    drop(guard);
    assert!(!pandoc_query(Path::new("/usr/bin/pandoc")).write.contains(&folder), "after it, no policy has the folder");
    assert!(!media(Path::new("/usr/bin/ffmpeg"), &dir.join("a.mp4"), MediaRun::Probe).write.contains(&folder));
}

// spec: SEC-060, SEC-062
#[test]
fn sec_060_no_policy_of_a_program_on_outside_files_allows_a_unix_socket() {
    // the opt-in is for a program that talks to a daemon of the person (gpg-agent, the askpass socket of git, the
    // resolver of curl where its system has one); none of the programs below does, so each is blocked
    let (p, v, w, f, d) = (Path::new("/usr/bin/pandoc"), Path::new("vault"), Path::new("work"), Path::new("filter.lua"), Duration::from_secs(5));
    assert!(Policy::default().unix_sockets.is_empty(), "the default is blocked");
    assert!(pandoc_query(p).unix_sockets.is_empty(), "pandoc, asked a question");
    assert!(pandoc_import(p, Path::new("a.docx"), f, w, d).unix_sockets.is_empty(), "pandoc, import");
    assert!(pandoc_export(p, v, &[], w, d).unix_sockets.is_empty(), "pandoc, export");
    assert!(media(Path::new("/usr/bin/ffmpeg"), Path::new("a.mp4"), MediaRun::Probe).unix_sockets.is_empty(), "ffmpeg and ffprobe");
    assert!(recorder(Path::new("/usr/bin/ffmpeg"), w).unix_sockets.is_empty(), "the recorder");
    // gpg talks to gpg-agent over a socket, in a throw-away home too; asking gpgconf a question does not
    let dir = test_dir::TestDir::new("policy-sockets");
    let dirs = gnupg_dirs(&dir);
    assert!(gnupg_query(p).unix_sockets.is_empty(), "gpg or gpgconf asked a question");
    assert_eq!(gnupg_verify(p, &dirs, &[], w).unix_sockets, std::slice::from_ref(&dirs.socket), "gpg in a throw-away home: its agent, in its socket folder and nowhere else");
    assert_eq!(gnupg_own(p, &dirs, &[], w).unix_sockets, std::slice::from_ref(&dirs.socket), "gpg on the person's keys: their agent");
    // the agent that a run starts itself listens there (macOS names bind and accept), and a question makes no agent
    assert_eq!(gnupg_verify(p, &dirs, &[], w).listen_sockets, std::slice::from_ref(&dirs.socket), "a throw-away home starts its agent in the run");
    assert_eq!(gnupg_own(p, &dirs, &[], w).listen_sockets, std::slice::from_ref(&dirs.socket), "a run that finds no agent starts one");
    assert!(gnupg_query(p).listen_sockets.is_empty());
    // git: the remote operations use ssh-agent and the askpass channel; a local one and a probe do not
    use crate::sandbox::policies::git::{self, GitRun, Remote};
    let env = |_: &str| -> Option<std::ffi::OsString> { None };
    let run = GitRun { program: Path::new("/usr/bin/git"), dir: v, git_dirs: &[], temp: w, env: &env };
    assert!(git::local(&run).unix_sockets.is_empty(), "git, local");
    assert!(git::probe(Path::new("/usr/bin/git"), None).unix_sockets.is_empty(), "git, a probe");
    assert!(!git::remote(&run, &Remote::Ssh(None)).unix_sockets.is_empty(), "git over ssh: ssh-agent and the askpass socket");
    assert!(!git::remote(&run, &Remote::Web(443)).unix_sockets.is_empty(), "git over https: the credential helper's askpass socket");
    assert!(!git::remote(&run, &Remote::Unknown).unix_sockets.is_empty(), "git to an address that is not known");
}

#[cfg(target_os = "linux")]
mod real {
    use super::*;
    use crate::proc_run::{self, Run};

    fn landlock() -> bool {
        if !crate::sandbox::available() {
            eprintln!("skipping: this kernel has no Landlock");
        }
        crate::sandbox::available()
    }

    fn pandoc() -> Option<PathBuf> {
        let found = crate::import::docx::locate("");
        if found.is_none() {
            eprintln!("skipping: pandoc is not installed here");
        }
        found
    }

    fn ffmpeg() -> Option<PathBuf> {
        let found = crate::program::find_in("ffmpeg", &crate::program::search_dirs(&[]));
        if found.is_none() {
            eprintln!("skipping: ffmpeg is not installed here");
        }
        found
    }

    const CANARY: &[u8] = b"SHALE-CANARY-4f7c1d2e";

    fn refs(a: &[std::ffi::OsString]) -> Vec<&std::ffi::OsStr> {
        a.iter().map(|s| s.as_os_str()).collect()
    }

    fn run_confined(program: &Path, policy: &Policy, args: &[&std::ffi::OsStr], cwd: &Path) -> Run {
        let mut cmd = crate::program::confined(program, policy);
        cmd.args(args).current_dir(cwd);
        private_home(&mut cmd, cwd);
        proc_run::run(cmd, Duration::from_secs(60), None, |_| {}).unwrap()
    }

    /// A picture, as the PNG bytes.
    fn png() -> Vec<u8> {
        let mut out = Vec::new();
        image::DynamicImage::new_rgb8(4, 4).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    // spec: SEC-060, SEC-038, SEC-062
    #[test]
    fn sec_060_pandoc_cannot_read_a_picture_outside_the_vault_even_when_the_filter_is_bypassed() {
        if !landlock() {
            return;
        }
        let Some(pandoc) = pandoc() else { return };
        let outer = test_dir::TestDir::new("policy-real-export");
        let (vault, work, secret) = (outer.join("vault"), outer.join("work"), outer.join("secret"));
        for d in [&vault, &work, &secret] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(vault.join("in.png"), png()).unwrap();
        std::fs::write(secret.join("canary.png"), png()).unwrap();
        // no filter: pandoc is given the pictures as they are, the way a hole in the filter would
        std::fs::write(work.join("note.md"), format!("![in](in.png)\n\n![out]({})\n", secret.join("canary.png").display())).unwrap();
        let media = |docx: &Path| -> Vec<String> { crate::unpack::read_zip_files(&crate::fsutil::read(docx).unwrap()).unwrap().into_iter().map(|(n, _)| n).filter(|n| n.starts_with("word/media/")).collect() };
        let args = |out: &Path| -> Vec<std::ffi::OsString> { vec![work.join("note.md").into(), "-t".into(), "docx".into(), format!("--resource-path={}", vault.display()).into(), "-o".into(), out.into()] };
        // control: with the secret folder readable, both pictures are in the Word file
        let mut open = pandoc_export(&pandoc, &vault, &[], &work, MINUTE);
        open.read.push(secret.clone());
        let (a, control) = (args(&work.join("control.docx")), work.join("control.docx"));
        let run = run_confined(&pandoc, &open, &refs(&a), &work);
        assert!(run.success(), "{run:?}");
        assert_eq!(media(&control).len(), 2, "the control run reads both pictures");
        // the policy of the export: the one of the vault only
        let closed = pandoc_export(&pandoc, &vault, &[], &work, MINUTE);
        let (a, out) = (args(&work.join("out.docx")), work.join("out.docx"));
        let run = run_confined(&pandoc, &closed, &refs(&a), &work);
        assert!(run.success(), "pandoc goes on without the picture it cannot read: {run:?}");
        assert_eq!(media(&out).len(), 1, "only the picture of the vault");
        // nothing was written outside the work folder
        assert!(!vault.join("out.docx").exists() && !secret.join("out.docx").exists());
    }

    // spec: SEC-060, SEC-038
    #[test]
    fn sec_060_pandoc_of_the_import_without_its_sandbox_option_still_cannot_read_a_file_outside_its_policy() {
        if !landlock() {
            return;
        }
        let Some(pandoc) = pandoc() else { return };
        let outer = test_dir::TestDir::new("policy-real-import");
        let (work, secret) = (outer.join("work"), outer.join("secret"));
        for d in [&work, &secret] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(secret.join("canary.txt"), CANARY).unwrap();
        let (input, filter) = (work.join("in.md"), work.join("filter.lua"));
        std::fs::write(&input, "Hello\n").unwrap();
        std::fs::write(&filter, "return {}\n").unwrap();
        // `--include-before-body` reads a file of its own accord: what `--sandbox` forbids and the policy forbids too
        let a: Vec<std::ffi::OsString> = vec![input.clone().into(), "-s".into(), "-t".into(), "html".into(), format!("--include-before-body={}", secret.join("canary.txt").display()).into(), "-o".into(), work.join("out.html").into()];
        let refs: Vec<&std::ffi::OsStr> = a.iter().map(|s| s.as_os_str()).collect();
        let mut open = pandoc_import(&pandoc, &input, &filter, &work, MINUTE);
        open.read.push(secret.join("canary.txt"));
        let run = run_confined(&pandoc, &open, &refs, &work);
        assert!(run.success() && std::fs::read(work.join("out.html")).unwrap().windows(CANARY.len()).any(|w| w == CANARY), "the control run reads the file: {run:?}");
        std::fs::remove_file(work.join("out.html")).unwrap();
        let closed = pandoc_import(&pandoc, &input, &filter, &work, MINUTE);
        let run = run_confined(&pandoc, &closed, &refs, &work);
        assert!(!run.success(), "pandoc cannot read the file: {run:?}");
        assert!(!work.join("out.html").exists() || !std::fs::read(work.join("out.html")).unwrap().windows(CANARY.len()).any(|w| w == CANARY), "no canary in the result");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_ffmpeg_cannot_follow_a_list_to_a_file_outside_its_policy() {
        if !landlock() {
            return;
        }
        let Some(ffmpeg) = ffmpeg() else { return };
        let outer = test_dir::TestDir::new("policy-real-ffmpeg");
        let (secret, given) = (outer.join("secret"), outer.join("given"));
        for d in [&secret, &given] {
            std::fs::create_dir_all(d).unwrap();
        }
        let canary = secret.join("canary.wav");
        std::fs::write(&canary, crate::media::testdata::wav_bytes(6, 18, 0.5)).unwrap();
        let list = given.join("list.txt");
        std::fs::write(&list, format!("file '{}'\n", canary.display())).unwrap();
        let args: Vec<std::ffi::OsString> = ["-hide_banner", "-loglevel", "error", "-nostdin", "-protocol_whitelist", "file", "-f", "concat", "-safe", "0", "-i"]
            .map(Into::into)
            .into_iter()
            .chain([list.clone().into_os_string(), "-f".into(), "wav".into(), "-".into()])
            .collect();
        let go = |policy: &Policy| {
            let mut cmd = crate::program::confined(&ffmpeg, policy);
            cmd.args(&args).stdin(std::process::Stdio::null());
            cmd.output().unwrap()
        };
        let mut open = media(&ffmpeg, &list, MediaRun::Probe);
        open.read.push(canary.clone());
        let free = go(&open);
        assert!(free.status.success() && free.stdout.len() > 1000, "the control run follows the list: {}", String::from_utf8_lossy(&free.stderr));
        let closed = go(&media(&ffmpeg, &list, MediaRun::Probe));
        assert!(!closed.status.success(), "{}", String::from_utf8_lossy(&closed.stderr));
        assert!(closed.stdout.is_empty() || closed.stdout.len() < 100, "no sound of the file came out: {} bytes", closed.stdout.len());
    }

    // spec: SEC-060
    #[test]
    fn sec_060_a_confined_pandoc_uses_no_user_data_folder_of_the_person_and_its_private_home_holds_its_own() {
        if !landlock() {
            return;
        }
        let Some(pandoc) = pandoc() else { return };
        let outer = test_dir::TestDir::new("policy-real-userdata");
        let (vault, work, xdg) = (outer.join("vault"), outer.join("work"), outer.join("xdg"));
        // the person's user data folder (`$XDG_DATA_HOME/pandoc`) with a template of theirs
        let (user, own) = (xdg.join("pandoc"), work.join("home"));
        for d in [&vault, &user.join("templates"), &own] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(user.join("templates").join("default.plain"), [CANARY, b" $body$\n"].concat()).unwrap();
        std::fs::write(user.join("reference.docx"), CANARY).unwrap();
        std::fs::write(work.join("note.md"), "Hello\n").unwrap();
        // pandoc converts the note with its default template, with `XDG_DATA_HOME` as given (a private home or the person's)
        let convert = |policy: &Policy, data_home: &Path| -> (Run, String) {
            let out = work.join("out.txt");
            let _ = std::fs::remove_file(&out);
            let mut cmd = crate::program::confined(&pandoc, policy);
            cmd.args([work.join("note.md").as_os_str(), "-s".as_ref(), "-t".as_ref(), "plain".as_ref(), "-o".as_ref(), out.as_os_str()]).current_dir(&work);
            private_home(&mut cmd, &own);
            cmd.env("XDG_DATA_HOME", data_home);
            let run = proc_run::run(cmd, Duration::from_secs(60), None, |_| {}).unwrap();
            (run, std::fs::read_to_string(&out).unwrap_or_default())
        };
        // control: with the person's folder readable and named, pandoc uses the template there
        let mut open = pandoc_export(&pandoc, &vault, &[], &work, MINUTE);
        open.read.push(user.clone());
        let (run, text) = convert(&open, &xdg);
        assert!(run.success() && text.contains("SHALE-CANARY"), "the control run reads the user data folder: {run:?} {text:?}");
        // the export's policy and its private home: the person's folder is neither named nor readable
        let closed = pandoc_export(&pandoc, &vault, &[], &work, MINUTE);
        let (run, text) = convert(&closed, &own);
        assert!(run.success() && text.contains("Hello") && !text.contains("SHALE-CANARY"), "{run:?} {text:?}");
        // even when pandoc were pointed at the person's folder, the policy keeps it out
        let (_, text) = convert(&closed, &xdg);
        assert!(!text.contains("SHALE-CANARY"), "{text:?}");
        // the default reference document of a query is pandoc's own, whatever the user data folder holds
        let out = work.join("ref.docx");
        let mut cmd = crate::program::confined(&pandoc, &pandoc_query(&pandoc));
        cmd.args(["--print-default-data-file", "reference.docx"]).env("XDG_DATA_HOME", &xdg).current_dir(&work);
        let printed = proc_run::run_to_file(cmd, std::fs::File::create(&out).unwrap(), Duration::from_secs(60), None).unwrap();
        assert!(printed.success() && std::fs::read(&out).unwrap().starts_with(b"PK"), "{printed:?}");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_pandoc_converts_a_note_with_unix_sockets_refused() {
        if !landlock() {
            return;
        }
        let Some(pandoc) = pandoc() else { return };
        let dir = test_dir::TestDir::new("policy-real-nosock");
        let (input, filter) = (dir.join("in.md"), dir.join("filter.lua"));
        std::fs::write(&input, "Hello *world*\n").unwrap();
        std::fs::write(&filter, "return {}\n").unwrap();
        let policy = pandoc_import(&pandoc, &input, &filter, &dir, MINUTE);
        assert!(policy.unix_sockets.is_empty());
        let a: Vec<std::ffi::OsString> = vec![input.into(), "-t".into(), "html".into(), "-o".into(), dir.join("out.html").into()];
        let run = run_confined(&pandoc, &policy, &refs(&a), &dir);
        assert!(run.success(), "{run:?}");
        assert!(std::fs::read_to_string(dir.join("out.html")).unwrap().contains("<em>world</em>"));
    }

    // spec: SEC-060
    #[test]
    fn sec_060_curl_reaches_a_local_server_by_name_with_unix_sockets_refused() {
        if !landlock() {
            return;
        }
        let Some(curl) = crate::program::find_in("curl", &crate::program::search_dirs(&[])) else {
            eprintln!("skipping: curl is not installed here");
            return;
        };
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = crate::test_net::accept(&listener).unwrap();
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            s.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\nok").unwrap();
        });
        let dir = test_dir::TestDir::new("policy-real-curl");
        // the network on (any port) and no unix socket: the name `localhost` must still resolve
        let policy = Policy { read: system_read(), write: vec![dir.to_path_buf(), PathBuf::from("/dev/null")], network: true, env: clean_env(), ..Policy::default() };
        let url = std::ffi::OsString::from(format!("http://localhost:{port}/"));
        let run = run_confined(&curl, &policy, &[std::ffi::OsStr::new("-sS"), std::ffi::OsStr::new("-4"), url.as_os_str()], &dir);
        server.join().unwrap();
        assert!(run.success() && run.tail_text().trim() == "ok", "{run:?}");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_the_player_still_probes_and_decodes_a_file_under_its_policy() {
        if !landlock() {
            return;
        }
        let Some(tools) = crate::media::ffmpeg::locate() else {
            eprintln!("skipping: ffmpeg and ffprobe are not installed here");
            return;
        };
        let dir = test_dir::TestDir::new("policy-real-play");
        let wav = dir.join("a.wav");
        std::fs::write(&wav, crate::media::testdata::wav_bytes(6, 18, 1.0)).unwrap();
        let length = tools.audio_length(&wav).expect("ffprobe reads the file under its policy");
        assert!(length.is_some_and(|l| (0.9..1.1).contains(&l)), "{length:?}");
    }

    // spec: SEC-060
    #[test]
    fn sec_060_the_recorder_writes_its_clip_in_its_folder_and_nowhere_else() {
        if !landlock() {
            return;
        }
        let Some(ffmpeg) = ffmpeg() else { return };
        let dir = test_dir::TestDir::new("policy-real-recorder");
        let (out, elsewhere) = (dir.join("clips"), dir.join("elsewhere"));
        for d in [&out, &elsewhere] {
            std::fs::create_dir_all(d).unwrap();
        }
        let policy = recorder(&ffmpeg, &out);
        let make = |to: &Path| {
            let mut cmd = crate::program::confined(&ffmpeg, &policy);
            cmd.args(["-y", "-loglevel", "error", "-f", "lavfi", "-i", "color=c=red:s=16x16:d=0.2", "-f", "webm"]).arg(to).stdin(std::process::Stdio::null());
            cmd.output().unwrap()
        };
        // no encoder of VP8 here: fall back to what ffmpeg does with the container only
        let ok = make(&out.join("a.webm"));
        if !ok.status.success() && String::from_utf8_lossy(&ok.stderr).contains("ncoder") {
            eprintln!("skipping: this ffmpeg has no VP8 encoder");
            return;
        }
        assert!(ok.status.success() && out.join("a.webm").is_file(), "{}", String::from_utf8_lossy(&ok.stderr));
        assert!(!make(&elsewhere.join("b.webm")).status.success() && !elsewhere.join("b.webm").exists());
    }

    // spec: SEC-060
    #[test]
    fn sec_060_git_local_and_probe_and_gpgconf_questions_work_with_unix_sockets_refused() {
        if !landlock() {
            return;
        }
        let dir = test_dir::TestDir::new("policy-real-nosock-git");
        let (vault, temp) = (dir.join("vault"), dir.join("tmp"));
        for d in [&vault, &temp] {
            std::fs::create_dir_all(d).unwrap();
        }
        let Some(git) = crate::program::find_in("git", &crate::program::search_dirs(&[])) else {
            eprintln!("skipping the git part: git is not installed here");
            return;
        };
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        let env = |name: &str| -> Option<std::ffi::OsString> {
            match name {
                "HOME" => Some(home.clone().into_os_string()),
                "GIT_CONFIG_SYSTEM" => Some("/dev/null".into()),
                _ => None,
            }
        };
        let run = crate::sandbox::policies::git::GitRun { program: &git, dir: &vault, git_dirs: &[], temp: &temp, env: &env };
        let local = crate::sandbox::policies::git::local(&run);
        assert!(local.unix_sockets.is_empty(), "git local is blocked");
        let a = |args: &[&str]| -> Vec<std::ffi::OsString> { args.iter().map(std::ffi::OsString::from).collect() };
        let init = a(&["init", "-q", "-b", "main"]);
        let r = run_confined(&git, &local, &refs(&init), &vault);
        assert!(r.success(), "git init: {r:?}");
        let status = a(&["status", "--porcelain"]);
        let r = run_confined(&git, &local, &refs(&status), &vault);
        assert!(r.success(), "git status: {r:?}");
        let probe = crate::sandbox::policies::git::probe(&git, None);
        assert!(probe.unix_sockets.is_empty(), "the probe is blocked");
        let version = a(&["--version"]);
        let r = run_confined(&git, &probe, &refs(&version), &dir);
        assert!(r.success(), "git --version: {r:?}");
        // gpgconf --list-dirs only computes names
        if let Some(gpgconf) = crate::program::find_in("gpgconf", &crate::program::search_dirs(&[])) {
            let query = gnupg_query(&gpgconf);
            assert!(query.unix_sockets.is_empty(), "asking gpgconf what it is or where its folders are makes no socket");
            let list = a(&["--list-dirs"]);
            let r = run_confined(&gpgconf, &query, &refs(&list), &dir);
            assert!(r.success() && r.tail_text().contains("homedir:"), "gpgconf --list-dirs: {r:?}");
            let version = a(&["--version"]);
            let r = run_confined(&gpgconf, &query, &refs(&version), &dir);
            assert!(r.success(), "gpgconf --version: {r:?}");
        } else {
            eprintln!("skipping the gpgconf part: gpgconf is not installed here");
        }
    }
}

fn gnupg_dirs(dir: &test_dir::TestDir) -> GnupgDirs {
    GnupgDirs { home: dir.join("home"), socket: dir.join("run/gnupg/d.abc"), install: vec![dir.join("lib/gnupg"), dir.join("share/gnupg")] }
}

fn keeps(p: &Policy, name: &str) -> bool {
    matches!(&p.env, Env::Clean(names) if names.iter().any(|n| n == name))
}

// spec: SEC-060, SEC-043
#[test]
fn sec_060_reading_a_message_in_a_throw_away_home_touches_that_home_its_socket_folder_and_the_private_folder_only() {
    let dir = test_dir::TestDir::new("policy-gpg-verify");
    let dirs = gnupg_dirs(&dir);
    let (sig, temp) = (dir.join("tmp/signature"), dir.join("tmp"));
    let p = gnupg_verify(Path::new("/usr/bin/gpgsm"), &dirs, std::slice::from_ref(&sig), &temp);
    assert_eq!(writes(&p), [Path::new("/dev/null"), temp.as_path(), dirs.home.as_path(), dirs.socket.as_path()]);
    for read in [&sig, &dirs.home, &dirs.socket, &dirs.install[0], &dirs.install[1]] {
        assert!(p.read.contains(read), "{read:?} in {:?}", p.read);
    }
    assert!(reads(&p, "/usr") && reads(&p, "/etc"), "the system and the install folder of the program");
    assert!(!p.network && p.ports.is_empty(), "no key server, no dirmngr fetch (SEC-043)");
    assert!(!p.read.iter().any(|r| r == Path::new("/home") || r == Path::new("/") || r == Path::new("/run")), "{:?}", p.read);
    // no display, no terminal: nothing in a throw-away home asks for a passphrase
    for name in ["PATH", "LANG", "LC_ALL", "TZ"] {
        assert!(keeps(&p, name), "{name}");
    }
    for name in ["DISPLAY", "WAYLAND_DISPLAY", "GPG_TTY", "HOME", "GNUPGHOME", "SSH_AUTH_SOCK"] {
        assert!(!keeps(&p, name), "{name} is not passed on to the run, the caller sets GNUPGHOME");
    }
}

// spec: SEC-060, SEC-053
#[test]
fn sec_060_a_run_on_the_persons_own_keys_touches_their_home_the_socket_folder_of_the_agent_and_its_private_folder_only() {
    let dir = test_dir::TestDir::new("policy-gpg-own");
    let dirs = gnupg_dirs(&dir);
    let temp = dir.join("tmp");
    let p = gnupg_own(Path::new("/usr/bin/gpg"), &dirs, &[], &temp);
    assert_eq!(writes(&p), [Path::new("/dev/null"), temp.as_path(), dirs.home.as_path(), dirs.socket.as_path()], "the home (trust database, random seed, locks), the sockets of the agent, keyboxd and dirmngr, the run's folder");
    assert!(p.read.contains(&dirs.home) && p.read.contains(&dirs.socket) && reads(&p, "/usr"));
    assert!(!p.network && p.ports.is_empty(), "no network: dirmngr is a process of its own");
    // the pinentry lives in the agent, which tells it the session that `gpg` names: so the session reaches `gpg`
    for name in ["PATH", "LANG", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY", "GPG_TTY"] {
        assert!(keeps(&p, name), "{name}");
    }
    for name in ["HOME", "SSH_AUTH_SOCK", "AWS_SECRET_ACCESS_KEY", "SHALE_TOKEN"] {
        assert!(!keeps(&p, name), "{name} stays with Shale");
    }
    // a different home is a different policy: nothing of the first one is left in it
    let other = GnupgDirs { home: dir.join("other"), ..dirs.clone() };
    assert!(!gnupg_own(Path::new("/usr/bin/gpg"), &other, &[], &temp).write.contains(&dirs.home));
}

// spec: SEC-060
#[test]
fn sec_060_asking_gnupg_what_it_is_or_where_its_folders_are_writes_only_where_gnupg_makes_socket_folders() {
    let p = gnupg_query(Path::new("/usr/bin/gpgconf"));
    assert!(writes(&p).iter().all(|w| *w == Path::new("/dev/null") || w.ends_with("gnupg")), "only the folders that GnuPG keeps its sockets in: {:?}", writes(&p));
    assert!(!p.network && p.budget.cpu_secs.is_some());
    assert!(keeps(&p, "HOME") && keeps(&p, "GNUPGHOME"), "the default home is named by them");
}

// spec: SEC-064, MERM-021
#[test]
fn sec_064_the_mermaid_helper_reads_the_system_and_its_fonts_and_writes_only_its_font_cache() {
    let dir = test_dir::TestDir::new("policy-mermaid");
    let (exe, cache) = (dir.join("bin/shale"), dir.join("cache/shale/mermaid"));
    let p = mermaid_layout(&exe, &cache);
    assert!(reads(&p, "/usr") && reads(&p, "/etc"), "the system, which holds the system fonts");
    assert!(font_folders().iter().all(|f| p.read.contains(f)), "every font folder is read: {:?}", p.read);
    assert!(font_folders().contains(&PathBuf::from("/usr/share/fonts")));
    assert!(p.read.contains(&dir.join("bin")), "its own install folder, to run: {:?}", p.read);
    assert_eq!(writes(&p), [Path::new("/dev/null"), cache.as_path()], "the font cache is the only place it writes");
    assert!(!p.network && p.ports.is_empty() && p.unix_sockets.is_empty(), "no network and no unix sockets");
    assert!(!p.read.iter().any(|r| r == Path::new("/") || r == Path::new("/home") || r == Path::new("/tmp")), "no home, no vault: {:?}", p.read);
    assert_eq!(p.budget.cpu_secs, Some(4));
    assert_eq!(p.budget.address_space, Some(4 << 30));
    assert_eq!(p.budget.file_size, Some(16 << 20));
}

// spec: SEC-064
#[test]
fn sec_064_the_mermaid_helper_gets_a_clean_environment_with_only_the_cache_home_of_shale() {
    let p = mermaid_layout(Path::new("/usr/bin/shale"), Path::new("/c"));
    let Env::Clean(names) = &p.env else { panic!("a clean environment") };
    for kept in ["PATH", "XDG_CACHE_HOME"] {
        assert!(names.iter().any(|n| n == kept), "{kept}");
    }
    for never in ["HOME", "USERPROFILE", "XDG_DATA_HOME", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS", "SHALE_EXTENSION_KEY"] {
        assert!(!names.iter().any(|n| n == never), "{never}");
    }
}

// spec: EXT-068, EXT-031, EXT-079
#[test]
fn ext_068_the_helper_policy_keeps_its_data_folder_and_nothing_else() {
    let dir = test_dir::TestDir::new("policy-ext-kept");
    let data = crate::extension::launch::work_dir(dir.as_ref(), "mail");
    let p = extension_helper(&dir.join("bin").join("shale-source-mail"), &data, false, &[]);
    assert_eq!(p.kept, vec![data.clone()], "the data folder alone is kept");
    assert!(p.kept.iter().all(|k| p.write.contains(k)), "a kept folder is a write folder too");
    assert!(!p.read.iter().any(|r| r == Path::new("/Volumes")), "no other drives");
    assert!(p.macos_helper, "the macOS profile is the narrow one (EXT-079)");
    assert!(!super::base(Path::new("tool")).macos_helper, "no other program has it");
    // the trust services are the Matrix launcher's to add (`chat::broker::BrokeredLauncher`, EXT-079): a helper gets none of them by its policy
    assert!(!p.macos_tls);
}

// spec: EXT-069
#[test]
fn ext_069_a_helper_does_not_read_the_volumes_folder_of_macos() {
    let mut read: Vec<PathBuf> = SYSTEM_READ.iter().chain(&MACOS_READ).map(PathBuf::from).collect();
    assert!(read.iter().any(|r| r == Path::new("/Volumes")), "the system folders of macOS list it");
    read.push(PathBuf::from("/Users/ann/bin"));
    let kept = without_volumes(read);
    assert!(!kept.iter().any(|r| r == Path::new("/Volumes")));
    assert!(kept.iter().any(|r| r == Path::new("/System")) && kept.iter().any(|r| r == Path::new("/Users/ann/bin")), "everything else stays: {kept:?}");
}

// spec: MEDIA-032
#[test]
fn media_032_a_probe_and_a_thumbnail_have_a_cpu_budget_and_every_run_an_address_space_budget_and_no_file() {
    for run in [MediaRun::Probe, MediaRun::Thumbnail] {
        let b = media_budget(run);
        assert_eq!(b.cpu_secs, Some(MEDIA_ONE_SHOT_CPU_SECS), "{run:?}");
        assert_eq!(MEDIA_ONE_SHOT_CPU_SECS, 10);
        assert_eq!(b.address_space, Some(4 << 30), "{run:?}");
        assert_eq!(b.file_size, Some(0), "{run:?}");
    }
    let play = media_budget(MediaRun::Playback);
    assert_eq!(play.cpu_secs, None, "a playback has no CPU limit");
    assert_eq!(play.address_space, Some(8 << 30));
    assert_eq!(play.file_size, Some(0));
    for run in [MediaRun::Probe, MediaRun::Thumbnail, MediaRun::Playback] {
        let p = media(Path::new("/usr/bin/ffmpeg"), Path::new("a.mp4"), run);
        let want = media_budget(run);
        assert_eq!((p.budget.cpu_secs, p.budget.file_size, p.budget.address_space), (want.cpu_secs, want.file_size, want.address_space), "{run:?}");
    }
}
