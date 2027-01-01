//! Git sync against real `git` and local bare repositories in temporary folders.

use super::*;
use std::fs;

pub(crate) const STAMP: &str = "2026-11-14 1200";

/// The Shale executable that cargo built for the tests: a bin target is built in a folder above the
/// test binary (`target/debug/shale`); `SHALE_ENV_TESTS_BIN` names another.
pub(crate) fn shale_binary() -> PathBuf {
    if let Some(p) = std::env::var_os("SHALE_ENV_TESTS_BIN") {
        return PathBuf::from(p);
    }
    let exe = std::env::current_exe().unwrap();
    let name = if cfg!(windows) { "shale.exe" } else { "shale" };
    exe.ancestors().skip(1).map(|d| d.join(name)).find(|c| c.is_file() && *c != exe).unwrap_or_else(|| panic!("the shale executable is not built above {} (cargo test builds it)", exe.display()))
}

/// A temporary folder with a hermetic git: no user or system configuration, branch `main`.
pub(crate) struct Env {
    pub(crate) root: test_dir::TestDir,
    pub(crate) git: Git,
}

impl Env {
    /// A hermetic git without Git LFS (`hide_lfs`), so the tests behave the same on machines with
    /// and without git-lfs (SYNC-016).
    pub(crate) fn new(tag: &str) -> Env {
        Env::build(tag, false)
    }

    /// A hermetic git with the real git-lfs, or None (and a printed note) without it (BUILD-018).
    pub(crate) fn lfs(tag: &str) -> Option<Env> {
        if crate::dataflow::skip_without("git-lfs", Git::default().lfs_version().is_some()) {
            return None;
        }
        Some(Env::build(tag, true))
    }

    pub(crate) fn build(tag: &str, lfs: bool) -> Env {
        let root = test_dir::TestDir::new(&format!("git-{tag}"));
        let env = [
            ("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" }),
            ("GIT_CONFIG_NOSYSTEM", "1"),
            ("GIT_CONFIG_COUNT", "3"),
            ("GIT_CONFIG_KEY_0", "init.defaultBranch"),
            ("GIT_CONFIG_VALUE_0", "main"),
            ("GIT_CONFIG_KEY_1", "protocol.file.allow"),
            ("GIT_CONFIG_VALUE_1", "always"),
            // Git for Windows converts line endings by default; the tests compare exact bytes
            ("GIT_CONFIG_KEY_2", "core.autocrlf"),
            ("GIT_CONFIG_VALUE_2", "false"),
        ];
        let mut git = Git { program: "git".into(), env: env.iter().map(|(k, v)| (OsString::from(k), OsString::from(v))).collect() };
        if !lfs {
            hide_lfs(&mut git);
        }
        Env { root, git }
    }

    /// Run git for test setup; panics on failure.
    pub(crate) fn git(&self, dir: &Path, a: &[&str]) -> String {
        let a: Vec<&OsStr> = a.iter().map(OsStr::new).collect();
        let o = self.git.run(dir, &a).unwrap();
        assert!(o.ok, "git {a:?} failed: {}", o.stderr);
        o.text()
    }

    pub(crate) fn bare(&self) -> PathBuf {
        let p = self.root.join("remote.git");
        fs::create_dir_all(&p).unwrap();
        self.git(&p, &["init", "--quiet", "--bare"]);
        p
    }

    /// An empty folder (not a repository yet).
    pub(crate) fn folder(&self, name: &str) -> PathBuf {
        let p = self.root.join(name);
        fs::create_dir_all(&p).unwrap();
        p
    }

    /// A new repository (trusted: Shale made it) whose `origin` is `remote`, for the tests that need a remote and no sync.
    #[cfg(target_os = "linux")]
    pub(crate) fn repo_with_origin(&self, name: &str, remote: &Path) -> PathBuf {
        let p = self.folder(name);
        self.git.ok(&p, &[OsStr::new("init"), OsStr::new("--quiet")]).unwrap();
        self.git.ok(&p, &[OsStr::new("remote"), OsStr::new("add"), OsStr::new(REMOTE), remote.as_os_str()]).unwrap();
        p
    }

    pub(crate) fn opts(&self, host: &str) -> Options {
        Options { commit_prefix: String::new(), commit_suffix: String::new(), host: host.into(), stamp: STAMP.into(), holding: None, private_folders: vec![], failed: Default::default() }
    }
}

pub(crate) fn write(vault: &Path, rel: &str, text: &str) {
    let p = vault.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    crate::fsutil::write_atomic(&p, text.as_bytes()).unwrap();
}

pub(crate) fn read(vault: &Path, rel: &str) -> String {
    crate::fsutil::read_to_string(vault.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// No file in the working tree (outside .git) contains conflict markers.
pub(crate) fn assert_no_markers(dir: &Path) {
    for e in fs::read_dir(dir).unwrap() {
        let e = e.unwrap();
        if e.file_name() == ".git" {
            continue;
        }
        if e.file_type().unwrap().is_dir() {
            assert_no_markers(&e.path());
        } else if let Ok(t) = crate::fsutil::read_to_string(e.path()) {
            assert!(!t.contains("<<<<<<<") && !t.contains(">>>>>>>"), "conflict markers in {}", e.path().display());
        }
    }
}

// spec: SEC-031
#[test]
fn sec_031_a_token_as_the_user_name_of_an_address_is_refused_and_never_shown() {
    let token = "ghp_0123456789abcdefghijABCDEFGHIJ012345";
    assert!(check_url(&format!("https://{token}@github.com/me/notes.git")).unwrap_err().contains("access token"));
    assert!(check_url("https://0123456789abcdef0123456789abcdef01234567@forge.example.com/me/notes.git").is_err());
    check_url("https://alice@forge.example.com/me/notes.git").unwrap();
    check_url("git@github.com:me/notes.git").unwrap();
    // an address that was set outside Shale shows no token
    assert_eq!(hide_passwords(&format!("fatal: https://{token}@github.com/me/notes.git denied")), "fatal: https://***@github.com/me/notes.git denied");
    assert_eq!(hide_passwords("https://alice@forge.example.com/x"), "https://alice@forge.example.com/x");
    assert_eq!(hide_passwords("https://alice:pw@forge.example.com/x"), "https://alice:***@forge.example.com/x");
}

// spec: SYNC-004
#[test]
fn only_plain_remote_urls_are_accepted() {
    for ok in [
        "https://github.com/me/notes.git",
        "https://me@host/x",
        "http://localhost/x",
        "http://127.0.0.1:8080/x",
        "git://[::1]/x",
        "ssh://git@host:22/x.git",
        "file:///srv/x.git",
        "git@github.com:me/notes.git",
        "host:notes",
        if cfg!(windows) { r"C:\srv\git\notes.git" } else { "/srv/git/notes.git" },
    ] {
        assert!(check_url(ok).is_ok(), "{ok}");
    }
    for bad in ["", "-uhelp", "--upload-pack=touch /tmp/x", "ext::sh -c id", "fd::17", "notes", "relative/path", "https://host/a b", "https://host/\nx", "ftp:x/../::y"] {
        assert!(check_url(bad).is_err(), "{bad:?}");
    }
}

// spec: SYNC-004
#[test]
fn a_folder_path_may_have_spaces_an_address_may_not() {
    for ok in [
        // a Unix path is absolute on Unix only; the Windows forms below are checked on every system
        if cfg!(windows) { r"C:\Users\Ada\Dropbox\My notes.git" } else { "/Users/ada/Library/CloudStorage/Dropbox/My notes.git" },
        if cfg!(windows) { r"  C:\srv\my notes\x.git  " } else { "  /srv/my notes/x.git  " },
        r"C:\Users\Ada\OneDrive - Company\notes.git",
        "C:/Users/Ada/OneDrive - Company/notes.git",
        r"\\server\my share\notes.git",
        "file:///srv/my%20notes/x.git",
    ] {
        assert!(check_url(ok).is_ok(), "{ok}");
    }
    for bad in [
        "https://host/my notes.git",
        "https://host /x.git",
        "ssh://git@host/my notes.git",
        "git@host:my notes.git",
        "host:my notes",
        "file:///srv/my notes/x.git",
        "ext::sh -c id /srv/a b",
        "/srv/my\nnotes.git",
        "/srv/my\tnotes.git",
        "/srv/a\0b",
        "C:\\a\u{7}b",
        "- /srv/x y",
        "-C /srv/x y",
        "--upload-pack=x /srv/a b",
    ] {
        assert!(check_url(bad).is_err(), "{bad:?}");
    }
    assert!(check_url("https://host/my notes.git").unwrap_err().contains("spaces"));
}

// spec: SEC-010
#[test]
fn an_address_with_a_password_or_without_encryption_is_refused() {
    for bad in ["https://user:token@host/x.git", "ssh://git:secret@host/x", "https://:token@host/x", "user:secret@host:notes.git"] {
        let e = check_url(bad).unwrap_err();
        assert!(e.contains("password") && e.contains("credential helper"), "{bad}: {e}");
    }
    for bad in ["http://host/x", "git://example.com/x", "HTTP://host/x", "http://localhost.evil.com/x", "http://localhost@evil.com/x"] {
        let e = check_url(bad).unwrap_err();
        assert!(e.contains("unencrypted"), "{bad}: {e}");
    }
    // a user name alone is fine
    assert!(check_url("ssh://git@host/x.git").is_ok());
    assert!(check_url("https://user@host/x.git").is_ok());
}

// spec: SEC-010
#[test]
fn a_password_in_an_existing_remote_is_hidden_when_shown() {
    assert_eq!(hide_passwords("https://user:tok3n@host/x.git"), "https://user:***@host/x.git");
    assert_eq!(hide_passwords("fatal: unable to access 'https://u:p@h:8443/a/b.git/': Could not resolve host"), "fatal: unable to access 'https://u:***@h:8443/a/b.git/': Could not resolve host");
    assert_eq!(hide_passwords("https://user@host/x.git and /srv/x.git"), "https://user@host/x.git and /srv/x.git");
    assert!(!hide_passwords("a https://x:y@h/ b ssh://q:r@s/").contains(":y@"));
}

// spec: SYNC-001
#[test]
fn git_runs_without_a_shell_prompts_or_inherited_repository_variables() {
    let c = Git::default().command(Path::new("/v"), args!["status"]);
    let (program, args) = crate::program::real_program_and_args(&c);
    // a wrapped start names the program as a path (`resolve`), a plain one by its name
    assert_eq!(Path::new(&program).file_stem(), Some(OsStr::new("git")), "{program:?}");
    assert_eq!(args[args.len() - 3..], ["-C", "/v", "status"]);
    let envs: Vec<_> = c.get_envs().collect();
    for v in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        assert!(envs.contains(&(OsStr::new(v), None)), "{v} not removed");
    }
    assert!(envs.contains(&(OsStr::new("GIT_TERMINAL_PROMPT"), Some(OsStr::new("0")))));
    // stdin is closed: a git that reads it gets nothing (the hash of the empty blob)
    let o = Git::default().run(no_hooks_dir(), args!["hash-object", "--stdin"]).unwrap();
    assert_eq!(o.text(), "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391", "{}", o.stderr);
}

// spec: SYNC-008
#[test]
fn conflict_copy_names() {
    let none = |_: &Path| false;
    assert_eq!(conflict_name(Path::new("a/Note.md"), STAMP, none), PathBuf::from("a/Note (conflict 2026-11-14 1200).md"));
    assert_eq!(conflict_name(Path::new("Plan.excalidraw.md"), STAMP, none), PathBuf::from("Plan (conflict 2026-11-14 1200).excalidraw.md"));
    assert_eq!(conflict_name(Path::new("v1.2 notes.md"), STAMP, none), PathBuf::from("v1.2 notes (conflict 2026-11-14 1200).md"));
    assert_eq!(conflict_name(Path::new(".gitignore"), STAMP, none), PathBuf::from(".gitignore (conflict 2026-11-14 1200)"));
    let first = PathBuf::from("Note (conflict 2026-11-14 1200).md");
    assert_eq!(conflict_name(Path::new("Note.md"), STAMP, |p| p == first), PathBuf::from("Note (conflict 2026-11-14 1200 2).md"));
}

// spec: BUILD-018
#[test]
fn the_computer_has_a_name_for_commit_messages() {
    let h = host_name();
    assert!(!h.is_empty() && !h.contains('\n') && h == h.trim(), "{h:?}");
}

/// 70 bytes that are no text and no pointer.
pub(crate) fn media(seed: u8) -> Vec<u8> {
    (0..70u8).map(|i| i.wrapping_mul(7).wrapping_add(seed) | 0x80).collect()
}

/// The LFS object file in a bare remote's store.
pub(crate) fn remote_object(remote: &Path, oid: &str) -> PathBuf {
    remote.join("lfs").join("objects").join(&oid[..2]).join(&oid[2..4]).join(oid)
}

/// The pointer stored in a commit for a path, None if the blob is not a pointer.
pub(crate) fn stored_pointer(env: &Env, vault: &Path, rev_path: &str) -> Option<lfs::Pointer> {
    let o = env.git.run(vault, args!["cat-file", "blob", rev_path]).unwrap();
    assert!(o.ok, "{rev_path}: {}", o.stderr);
    lfs::parse_pointer(&o.stdout)
}

/// The routes of a vault (SYNC-096).
pub(crate) const V: lfs::Routes = lfs::Routes::Vault;

// spec: SYNC-096
#[test]
fn sync_096_a_vault_sends_pdfs_and_pictures_to_lfs_too_a_site_only_media_and_svg_never() {
    let vault = lfs::patterns(V);
    for e in ["pdf", "png", "jpg", "jpeg", "webp", "gif", "bmp", "mp3", "mp4"] {
        for p in [format!("*.{e}"), format!("*.{}", e.to_ascii_uppercase())] {
            assert!(vault.contains(&p), "{p}");
        }
    }
    assert!(!vault.iter().any(|p| p.to_ascii_lowercase().contains("svg")), "SVG is text and stays plain git (VAULT-049)");
    assert!(!vault.iter().any(|p| p.to_ascii_lowercase().contains("md")), "no note");
    let mut unique = vault.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), vault.len(), "no pattern twice");
    // the repository of a published site keeps pictures and PDFs as plain files: the server that builds the site has no smudge (SITE-069)
    assert_eq!(lfs::patterns(lfs::Routes::Site), lfs::media_patterns());
    assert!(!lfs::patterns(lfs::Routes::Site).contains(&"*.png".to_string()));
    let site = lfs::with_block("", lfs::Routes::Site).unwrap();
    assert!(site.contains("*.mp3 filter=lfs") && !site.contains("*.png") && !site.contains("*.pdf"));
}

// spec: SYNC-098
#[test]
fn sync_098_the_block_of_an_older_shale_gets_the_pictures_and_pdfs_and_nothing_else_changes() {
    let dir = test_dir::TestDir::new("lfs-refresh");
    let old = lfs::with_block("# mine\n*.md text eol=lf\n", lfs::Routes::Site).unwrap();
    crate::fsutil::write_atomic(&dir.join(".gitattributes"), format!("{old}# after\n*.txt text\n").as_bytes()).unwrap();
    // spec: PERF-086
    assert!(lfs::refresh_block(&TreeLock::default().hold(), &dir).unwrap(), "it says that it wrote");
    let now = crate::fsutil::read_to_string(dir.join(".gitattributes")).unwrap();
    assert_eq!(now, format!("{}# after\n*.txt text\n", lfs::with_block("# mine\n*.md text eol=lf\n", V).unwrap()), "only Shale's block changed");
    assert!(now.contains("*.png filter=lfs") && now.contains("*.PDF filter=lfs") && now.contains("*.mp3 filter=lfs"));
    // current: nothing is written (the file keeps its modification time)
    let before = fs::metadata(dir.join(".gitattributes")).unwrap().modified().unwrap();
    assert!(!lfs::refresh_block(&TreeLock::default().hold(), &dir).unwrap());
    assert_eq!(crate::fsutil::read_to_string(dir.join(".gitattributes")).unwrap(), now);
    assert_eq!(fs::metadata(dir.join(".gitattributes")).unwrap().modified().unwrap(), before);
    // no block of Shale's (the user's own LFS lines, or none): left alone
    for own in ["*.psd filter=lfs diff=lfs merge=lfs -text\n", "", "*.md text\n"] {
        crate::fsutil::write_atomic(&dir.join(".gitattributes"), own.as_bytes()).unwrap();
        lfs::refresh_block(&TreeLock::default().hold(), &dir).unwrap();
        assert_eq!(crate::fsutil::read_to_string(dir.join(".gitattributes")).unwrap(), own);
    }
    fs::remove_file(dir.join(".gitattributes")).unwrap();
    lfs::refresh_block(&TreeLock::default().hold(), &dir).unwrap();
    assert!(!dir.join(".gitattributes").exists());
    // a block without its end is no block (the setup reports it, SYNC-017): left alone
    let broken = "# shale-media-begin\n*.mp3 filter=lfs\n";
    crate::fsutil::write_atomic(&dir.join(".gitattributes"), broken.as_bytes()).unwrap();
    lfs::refresh_block(&TreeLock::default().hold(), &dir).unwrap();
    assert_eq!(crate::fsutil::read_to_string(dir.join(".gitattributes")).unwrap(), broken);
}

// spec: SYNC-100
#[test]
fn sync_100_the_convert_needs_a_vault_that_stores_files_with_lfs() {
    let Some(env) = Env::lfs("lfs-convert-needs") else { return };
    let v = env.folder("v");
    env.git(&v, &["init", "--quiet"]);
    crate::fsutil::write_atomic(&v.join("Photo.png"), &media(11)).unwrap();
    env.git(&v, &["add", "."]);
    env.git(&v, &["-c", "user.name=t", "-c", "user.email=t@x", "commit", "--quiet", "-m", "x"]);
    let (opts, tree) = (env.opts("t"), TreeLock::default());
    let e = lfs::convert_documents(&env.git, &v, &opts, &tree).unwrap_err();
    assert!(e.contains("does not store files with Git LFS yet"), "{e}");
    assert_eq!(lfs::plain_documents(&env.git, &v).unwrap().files, ["Photo.png"], "the count does not care");
    let plain = Env::new("lfs-convert-hidden");
    assert!(lfs::convert_documents(&plain.git, &v, &opts, &tree).unwrap_err().contains("Git LFS"), "without git-lfs it says so");
    assert!(lfs::plain_documents(&plain.git, &v).unwrap_err().contains("Git LFS"));
}

// spec: SYNC-017
#[test]
fn shales_block_keeps_the_users_lines_and_is_written_the_same_every_time() {
    let block = lfs::with_block("", V).unwrap();
    assert!(block.starts_with("# shale-media-begin\n") && block.ends_with("# shale-media-end\n"));
    let all: Vec<&str> = crate::media::media_extensions().chain(lfs::document_extensions()).collect();
    assert_eq!(block.lines().count(), 2 + 2 * all.len());
    for e in all {
        assert!(block.contains(&format!("\n*.{e} filter=lfs diff=lfs merge=lfs -text\n")), "{e}");
        assert!(block.contains(&format!("\n*.{} filter=lfs diff=lfs merge=lfs -text\n", e.to_ascii_uppercase())), "{e}");
    }
    let mine = "# mine\n*.md text eol=lf\n";
    let once = lfs::with_block(mine, V).unwrap();
    assert!(once.starts_with(mine) && once.ends_with(&block));
    assert_eq!(lfs::with_block(&once, V).unwrap(), once, "writing it again changes nothing");
    // lines before and after the block, and a last line without a newline, are kept
    let both = format!("first\n{block}last");
    assert_eq!(lfs::with_block(&both, V).unwrap(), both);
    assert_eq!(lfs::with_block("no newline", V).unwrap(), format!("no newline\n\n{block}"));
    // a block without its end is not guessed at
    assert!(lfs::with_block("# shale-media-begin\n*.mp3 filter=lfs\n", V).unwrap_err().contains("shale-media-end"));
    assert!(lfs::has_block(&once) && !lfs::has_block(mine));
    assert!(lfs::uses_lfs(&once) && !lfs::uses_lfs(mine) && !lfs::uses_lfs("# *.mp3 filter=lfs\n"));
}

// spec: SYNC-017, MEDIA-001, SYNC-096
#[test]
fn the_lfs_patterns_cover_exactly_the_extensions_that_have_a_player() {
    // one list (#206): every pattern is a media file that gets a player, in lower and upper case ...
    let patterns = lfs::media_patterns();
    for p in &patterns {
        let name = p.replace('*', "file");
        assert!(crate::media::is_media(Path::new(&name)), "{p} has no player");
    }
    // ... and every extension with a player is routed to LFS, in both cases
    let mut want: Vec<String> = Vec::new();
    for e in ["mp3", "ogg", "oga", "opus", "flac", "m4a", "aac", "wav", "mp4", "m4v", "mov", "webm", "mkv", "avi", "ogv"] {
        assert!(crate::media::is_media(Path::new(&format!("x.{e}"))), "{e}");
        want.push(format!("*.{e}"));
        want.push(format!("*.{}", e.to_ascii_uppercase()));
    }
    let mut got = patterns;
    got.sort();
    want.sort();
    assert_eq!(got, want);
}

// spec: SYNC-101, SYNC-017
#[test]
fn sync_101_the_media_patterns_have_no_folder_so_they_cover_addons_shared_below_any_addons_folder() {
    let env = Env::new("sync101-shared");
    let v = env.root.join("vault");
    fs::create_dir_all(&v).unwrap();
    env.git(&v, &["init", "--quiet"]);
    crate::fsutil::write_atomic(&v.join(".gitattributes"), lfs::with_block("", V).unwrap().as_bytes()).unwrap();
    // the addons folder is a setting (ADDON-001): its name is not in any pattern, so a renamed one is covered as well
    for folder in ["addons", "Quellen/Import"] {
        for file in ["shared/a.pdf", "shared/b.PNG", "shared/c.mp4"] {
            let path = format!("{folder}/{file}");
            assert!(env.git(&v, &["check-attr", "filter", "--", &path]).trim_end().ends_with("filter: lfs"), "{path}");
        }
    }
    assert!(env.git(&v, &["check-attr", "filter", "--", "addons/shared/note.md"]).trim_end().ends_with("filter: unspecified"), "text stays plain git");
}

// spec: SYNC-022
#[test]
fn pointer_files_are_recognised_and_other_files_are_not() {
    let oid = "4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393";
    let text = format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize 12345\n");
    assert_eq!(lfs::parse_pointer(text.as_bytes()), Some(lfs::Pointer { oid: oid.into(), size: 12345 }));
    assert_eq!(lfs::parse_pointer(&media(1)), None);
    assert_eq!(lfs::parse_pointer(b"version https://git-lfs.github.com/spec/v1\noid sha256:abc\nsize 1\n"), None);
    assert_eq!(lfs::parse_pointer(b"just a note\n"), None);
    assert_eq!(lfs::parse_pointer(&vec![b'x'; 2000]), None);
}

// spec: SYNC-099
#[test]
fn sync_099_the_one_pointer_check_finds_pointers_by_content_not_by_name_and_words_never_the_pointer_text() {
    let dir = test_dir::TestDir::new("sync099-pointer-of");
    crate::fsutil::write_atomic(&dir.join("a.png"), lfs::test_pointer(4_000_000).as_bytes()).unwrap();
    crate::fsutil::write_atomic(&dir.join("real.png"), &media(1)).unwrap();
    crate::fsutil::write_atomic(&dir.join("big.png"), &[b'x'; 2000]).unwrap();
    assert_eq!(lfs::pointer_of(&dir.join("a.png")).map(|p| p.size), Some(4_000_000));
    assert_eq!((lfs::pointer_of(&dir.join("real.png")), lfs::pointer_of(&dir.join("big.png")), lfs::pointer_of(&dir.join("none.png")), lfs::pointer_of(dir.path())), (None, None, None, None));
    assert_eq!(lfs::not_downloaded_words(&dir.join("a.png")).as_deref(), Some("“a.png” is not downloaded (4 MB): download it in Shale first"));
    assert_eq!(lfs::not_downloaded_words(&dir.join("real.png")), None);
}

// spec: SYNC-020, VAULT-018
#[test]
fn the_download_asks_for_one_file_and_the_path_stays_in_the_vault() {
    let args = |p: &str| lfs::include_pattern(Path::new(p));
    assert_eq!(args("Music/Song.mp3").unwrap(), "Music/Song.mp3");
    assert_eq!(args("./a/./b.ogg").unwrap(), "a/b.ogg");
    // glob characters match themselves, they do not widen the include
    assert_eq!(args("Live [2024] *.mp3").unwrap(), "Live ?2024? ?.mp3");
    for bad in ["../Outside.mp3", "a/../../x.mp3", "/etc/passwd", "", "."] {
        assert!(args(bad).is_err(), "{bad}");
    }
    assert!(args("../x").unwrap_err().contains("not a file in the vault"));
    // `always`: only when the vault says so and the repository uses LFS
    let dir = test_dir::TestDir::new("pull-after");
    fs::create_dir_all(&dir).unwrap();
    use crate::vault_state::LfsDownload::{Always, OnDemand};
    assert!(!lfs::pull_after_sync(&Always, &dir), "no LFS lines, nothing to pull");
    write(&dir, ".gitattributes", "*.mp3 filter=lfs diff=lfs merge=lfs -text\n");
    assert!(lfs::pull_after_sync(&Always, &dir));
    assert!(!lfs::pull_after_sync(&OnDemand, &dir), "on demand is the default");
}

// spec: DATA-019
#[test]
fn data_019_the_lfs_transfer_runs_without_the_tree_lock_and_the_replacing_of_files_holds_it() {
    let tree = TreeLock::default();
    let order = std::cell::RefCell::new(vec![]);
    let got = lfs::transfer_then_replace(
        &tree,
        || {
            // the person's saves need this lock: it must be free for as long as the objects come in
            order.borrow_mut().push(("transfer", tree.try_hold().is_some()));
            Ok(7)
        },
        |_, n| {
            order.borrow_mut().push(("replace", tree.try_hold().is_none()));
            assert_eq!(n, 7, "what the transfer brought is handed on");
            Ok(())
        },
    );
    assert_eq!(got, Ok(()));
    assert_eq!(*order.borrow(), [("transfer", true), ("replace", true)], "free during the transfer, held while the files are replaced");
    assert!(tree.try_hold().is_some(), "and let go at the end");
    // a transfer that failed replaces nothing
    let mut replaced = false;
    let got = lfs::transfer_then_replace(
        &tree,
        || Err::<(), _>("offline".to_string()),
        |_, ()| {
            replaced = true;
            Ok(())
        },
    );
    assert_eq!((got, replaced), (Err("offline".to_string()), false));
}

// spec: DATA-019
#[test]
fn data_019_a_file_that_changed_during_the_download_is_never_replaced() {
    let dir = test_dir::TestDir::new("lfs-changed");
    let media = test_dir::TestDir::new("lfs-changed-store");
    let abs = dir.join("Song.mp3");
    let held = TreeLock::for_vault(&dir).hold();
    // the person put their own bytes in its place while the objects came in: no store is even asked for
    crate::fsutil::write_atomic(&abs, b"mine, typed meanwhile").unwrap();
    assert_eq!(lfs::place(&held, &dir, &media, Path::new("Song.mp3")), Ok(false));
    assert_eq!(crate::fsutil::read(&abs).unwrap(), b"mine, typed meanwhile");
    // a file that is gone is not made again
    fs::remove_file(&abs).unwrap();
    assert_eq!(lfs::place(&held, &dir, &media, Path::new("Song.mp3")), Ok(false));
    assert!(!abs.exists());
}

// spec: DATA-019
#[test]
fn data_019_the_whole_vault_download_writes_only_files_that_are_still_pointers() {
    let dir = test_dir::TestDir::new("lfs-pull-all-paths");
    crate::fsutil::write_atomic(&dir.join("a.mp3"), lfs::test_pointer(10).as_bytes()).unwrap();
    crate::fsutil::write_atomic(&dir.join("edited.mp3"), b"typed by the person").unwrap();
    crate::fsutil::write_atomic(&dir.join("odd [1].mp3"), lfs::test_pointer(10).as_bytes()).unwrap();
    // `deleted.mp3` is listed by git but the person deleted it during the download
    let listed = "a.mp3\nedited.mp3\ndeleted.mp3\nodd [1].mp3\n\n";
    assert_eq!(lfs::pointers_among(&dir, listed.as_bytes()), [PathBuf::from("a.mp3"), PathBuf::from("odd [1].mp3")]);
    assert!(lfs::pointers_among(&dir, b"edited.mp3\ndeleted.mp3\n").is_empty());
}

// spec: SYNC-146, SYNC-145
#[test]
fn sync_146_the_two_writes_of_the_sync_before_its_commit_refuse_the_guard_of_another_vault_and_write_nothing() {
    let (a, b) = (test_dir::TestDir::new("sync-146-steps-a"), test_dir::TestDir::new("sync-146-steps-b"));
    let old = lfs::with_block("# mine\n*.md text eol=lf\n", lfs::Routes::Site).unwrap();
    crate::fsutil::write_atomic(&a.join(".gitattributes"), old.as_bytes()).unwrap();
    let other = TreeLock::for_vault(&b).hold();
    // the break: take the call of `covers` out of `refresh_block` and `settle_hidden_names`
    assert!(lfs::refresh_block(&other, &a).is_err());
    assert!(settle_hidden_names(&other, &a, &|_| false).is_err());
    assert_eq!(crate::fsutil::read_to_string(a.join(".gitattributes")).unwrap(), old, "nothing was written");
    drop(other);
    let own = TreeLock::for_vault(&a).hold();
    lfs::refresh_block(&own, &a).unwrap();
    assert_ne!(crate::fsutil::read_to_string(a.join(".gitattributes")).unwrap(), old, "the block of the vault's own lock is brought up to date");
    settle_hidden_names(&own, &a, &|_| false).unwrap();
}

// spec: EXT-517
#[test]
fn ext_517_a_conflict_copy_and_a_numbered_copy_keep_an_ending_of_two_parts() {
    use super::{conflict_name, numbered_name_exact};
    use std::path::{Path, PathBuf};
    let dir = Path::new("d");
    for (name, ending) in [("Plan.drawio.xml", ".drawio.xml"), ("Plan.DrawIO.XML", ".DrawIO.XML"), ("Plan.excalidraw.md", ".excalidraw.md"), ("Plan.xml", ".xml")] {
        let path = dir.join(name);
        assert_eq!(conflict_name(&path, "S", |_| false), dir.join(format!("Plan (conflict S){ending}")), "{name}");
        let taken: PathBuf = dir.join(format!("Plan (old){ending}"));
        assert_eq!(numbered_name_exact(&path, "old", |p| p == taken), dir.join(format!("Plan (old 2){ending}")), "{name}");
    }
}
