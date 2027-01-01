//! The managed TeX Live (TEX-002, TEX-003): the profile, the progress lines, the guard of the
//! removal, and the whole install against a pretend repository (a local web server that serves a
//! pretend `install-tl`, Unix only); and one ignored test that really installs TeX Live from the
//! default repository (`cargo test -- --ignored tex_install`, needs the network, takes minutes).

use super::engine::{managed_root, partial_root};
use super::install::*;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

fn temp(tag: &str) -> TestDir {
    TestDir::new(&format!("tex-install-{tag}"))
}

// spec: TEX-002
#[test]
fn the_sizes_shown_before_a_download_are_the_measured_ones() {
    // ADR-0019: 94 MB of packages and 5.5 MB for the installer, 330 MB installed
    assert_eq!((DOWNLOAD_MB, DISK_MB), (100, 330));
}

// spec: TEX-002
#[test]
fn the_profile_moves_every_path_into_the_managed_folder_and_keeps_the_rest() {
    let root = Path::new("/home/u/.local/share/shale/texlive.partial");
    let p = profile(root, "aarch64-linux");
    // a folder with spaces (macOS: ~/Library/Application Support) is written as it is: the value of a profile line runs to its end
    let spaced = profile(Path::new("/Users/u/Library/Application Support/shale/texlive.partial"), "universal-darwin");
    assert!(spaced.lines().any(|l| l == "TEXDIR /Users/u/Library/Application Support/shale/texlive.partial"), "{spaced}");
    assert!(spaced.lines().any(|l| l == "TEXMFHOME /Users/u/Library/Application Support/shale/texlive.partial/home/texmf"), "{spaced}");
    assert!(!p.contains("/opt/texlive"), "no path of the test image is left:\n{p}");
    for key in ["TEXDIR", "TEXMFLOCAL", "TEXMFSYSCONFIG", "TEXMFSYSVAR", "TEXMFCONFIG", "TEXMFHOME", "TEXMFVAR"] {
        let line = p.lines().find(|l| l.starts_with(&format!("{key} "))).unwrap_or_else(|| panic!("{key} in the profile"));
        assert!(line[key.len() + 1..].starts_with("/home/u/.local/share/shale/texlive.partial"), "{line}");
    }
    assert!(p.lines().any(|l| l == "selected_scheme scheme-infraonly"));
    assert_eq!(p.lines().filter(|l| l.starts_with("binary_")).collect::<Vec<_>>(), ["binary_aarch64-linux 1"], "the binaries of this platform only");
    for l in ["tlpdbopt_install_docfiles 0", "tlpdbopt_install_srcfiles 0", "instopt_adjustpath 0", "tlpdbopt_desktop_integration 0", "tlpdbopt_file_assocs 0"] {
        assert!(p.lines().any(|x| x == l), "{l}: no docs, no sources, and nothing added to the system");
    }
    // a Windows path is written with forward slashes
    assert!(profile(Path::new("C:\\Users\\u\\AppData\\Roaming\\shale\\texlive.partial"), "windows").contains("TEXDIR C:/Users/u/AppData/Roaming/shale/texlive.partial"));
    assert_eq!(profile(root, "x86_64-linux").lines().count(), include_str!("../../../assets/tex/texlive.profile").lines().count(), "no line is added or lost");
}

// spec: TEX-002
#[test]
fn the_package_list_is_the_file_of_assets_tex_without_comments() {
    let list = packages();
    assert!(list.contains(&"luatex") && list.contains(&"biber") && list.contains(&"koma-script"));
    assert!(list.iter().all(|p| !p.contains('#') && !p.contains(' ')));
}

// spec: TEX-105, SEC-106
#[test]
fn only_the_default_repository_is_asked_again_and_only_a_failed_connection_counts() {
    assert_eq!(resolve_tries(super::engine::DEFAULT_REPOSITORY), MIRROR_TRIES);
    assert_eq!(resolve_tries(&format!(" {}/ ", super::engine::DEFAULT_REPOSITORY)), MIRROR_TRIES);
    for own in ["https://texlive.home.rabalyn.de/tlnet", "http://127.0.0.1:8080/tlnet"] {
        assert_eq!(resolve_tries(own), 1, "{own}: one server, asking again changes nothing");
    }
    for yes in [
        // SEC-106: a curl of a TeX tool goes through the broker, whose failed connection is exit 97 with the SOCKS reply
        "curl: (97) cannot complete SOCKS5 connection to a.example. (5)",
        "curl: (97) cannot complete SOCKS5 connection to a.example. (4)",
        "the repository https://mirror.ctan.org/x could not be reached: curl: (7) Failed to connect to ctan.ebinger.cc port 443",
        "curl: (6) Could not resolve host: a.example",
        "curl: (28) Connection timed out",
        "curl: (22) The requested URL returned error: 503",
        "the repository https://mirror.ctan.org/x did not answer",
        "tlmgr: ... Failed to connect to a.example",
    ] {
        assert!(is_unreachable(yes), "{yes}");
    }
    for no in [
        "curl: (97) cannot complete SOCKS5 connection to a.example. (2)",
        "curl: (22) The requested URL returned error: 404",
        "tlmgr: package foo not present in repository",
        "tlmgr failed (exit code 1): no space left",
        "older than the local installation",
    ] {
        assert!(!is_unreachable(no), "{no}");
    }
}

// spec: TEX-105
#[test]
fn the_error_after_several_tries_says_that_trying_again_may_help() {
    assert!(after_tries("it failed".into(), 3).contains("tried 3 times") && after_tries("it failed".into(), 3).contains("trying again may help"));
    assert_eq!(after_tries("it failed".into(), 1), "it failed", "a repository that is not asked again gets no such hint");
}

// spec: TEX-002, SEC-040
#[test]
fn only_https_and_http_repositories_of_this_computer_are_accepted() {
    assert_eq!(check_repository(" https://mirror.ctan.org/systems/texlive/tlnet/ "), Ok("https://mirror.ctan.org/systems/texlive/tlnet"));
    assert_eq!(check_repository("http://127.0.0.1:8080/tlnet"), Ok("http://127.0.0.1:8080/tlnet"));
    assert_eq!(check_repository("http://localhost/tlnet"), Ok("http://localhost/tlnet"));
    assert_eq!(check_repository("http://[::1]:8080/tlnet"), Ok("http://[::1]:8080/tlnet"));
    // a mirror of another computer is reached over https only (SEC-040)
    for plain in ["http://mirror.ctan.org/systems/texlive/tlnet", "http://127.0.0.1.example.org/tlnet", "http://localhost.example.org/tlnet", "http://127.0.0.1@example.org/tlnet"] {
        assert!(check_repository(plain).is_err(), "{plain:?}");
    }
    for bad in ["", "ftp://x/tlnet", "file:///tmp/tlnet", "/tmp/tlnet", "https://", "https://a b/c", "https://a\n/c", "-o https://x", "http://-x"] {
        assert!(check_repository(bad).is_err(), "{bad:?}");
    }
}

// spec: TEX-002
#[test]
fn progress_lines_of_install_tl_and_tlmgr_give_a_count_and_a_name() {
    assert_eq!(parse_progress("[ 12/134, 00:03/00:20] install: koma-script [1234k]"), Some((12, 134, "koma-script".into())));
    assert_eq!(parse_progress("[1/52, ??:??/??:??] install: luatex.x86_64-linux [4096k]"), Some((1, 52, "luatex.x86_64-linux".into())));
    assert_eq!(parse_progress("[003/134] update: biber"), Some((3, 134, "biber".into())));
    // install-tl's own lines
    assert_eq!(parse_progress("Installing [3/3, time/total: 00:01/00:04]: texlive.infra.x86_64-linux [143k]"), Some((3, 3, "texlive.infra.x86_64-linux".into())));
    assert_eq!(parse_progress("  [ 2/9] 12many"), Some((2, 9, "12many".into())));
    assert_eq!(parse_progress("[ 2/9]"), None, "no name: nothing to show");
    for no in ["", "install: koma-script", "Installing: texlive.infra", "Time used for installing the packages: 00:02", "[x/y] install: a", "[12] install: a", "Installing: [1/2] a", "[ ??/?? ] install: a"] {
        assert_eq!(parse_progress(no), None, "{no:?}");
    }
}

// spec: TEX-002
#[test]
fn the_progress_bar_runs_from_nothing_to_all_through_the_stages() {
    let at = |stage, done, total| Progress { stage, done, total, package: String::new() }.fraction();
    let marks = [
        at(Stage::Starting, 0, 0),
        at(Stage::Download, 0, 0),
        at(Stage::Unpack, 0, 0),
        at(Stage::Base, 0, 80),
        at(Stage::Base, 40, 80),
        at(Stage::Base, 80, 80),
        at(Stage::Packages, 1, 50),
        at(Stage::Packages, 25, 50),
        at(Stage::Packages, 50, 50),
        at(Stage::Fonts, 0, 0),
        at(Stage::Fonts, 1, 1),
    ];
    assert!(marks.windows(2).all(|w| w[0] <= w[1]), "never goes back: {marks:?}");
    assert_eq!((marks[0], *marks.last().unwrap()), (0.0, 1.0));
    assert_eq!(at(Stage::Update, 5, 10), 0.5);
    assert_eq!(at(Stage::Packages, 99, 50), at(Stage::Packages, 50, 50), "a count past the total does not overshoot");
    let p = Progress { stage: Stage::Packages, done: 31, total: 52, package: "koma-script".into() };
    assert_eq!(p.text(), "Installing the packages: koma-script (31 of 52)");
    assert_eq!(Progress { stage: Stage::Download, ..Progress::default() }.text(), "Downloading the installer");
    assert!(Progress { stage: Stage::Fonts, ..Progress::default() }.text().contains("font cache"));
    assert_eq!(Progress { stage: Stage::Base, done: 2, total: 9, package: String::new() }.text(), "Installing the base of TeX Live (2 of 9)");
}

// spec: TEX-002
#[test]
fn a_missing_perl_is_said_clearly() {
    let e = check_perl_program("shale-no-such-perl").unwrap_err();
    assert!(e.contains("install perl first"), "{e}");
}

// spec: TEX-003
#[test]
fn only_the_exact_managed_folder_may_be_removed() {
    let data = temp("guard");
    let root = managed_root(&data);
    std::fs::create_dir_all(root.join("bin")).unwrap();
    assert_eq!(removable(&data, &root), Ok(()));
    assert!(removable(&data, &partial_root(&data)).is_err(), "not there");
    for other in [data.to_path_buf(), data.join("shale"), data.join("shale").join("mail"), root.join("bin"), data.join("shale").join("texlive2"), PathBuf::from("/"), PathBuf::from("/home"), root.join("..")] {
        let why = removable(&data, &other).unwrap_err();
        assert!(why.contains("not the folder of the managed TeX Live"), "{other:?}: {why}");
    }
    // a file in its place
    let other_data = temp("guard-file");
    std::fs::create_dir_all(other_data.join("shale")).unwrap();
    std::fs::write(managed_root(&other_data), "x").unwrap();
    assert!(removable(&other_data, &managed_root(&other_data)).unwrap_err().contains("not a plain folder"));
}

#[cfg(unix)]
pub(crate) mod fake {
    use super::*;
    use crate::pdf::tex::compile_tests::fake::{script, Fake};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    // spec: TEX-003
    #[test]
    fn a_link_is_never_followed_out_of_the_data_folder() {
        let data = temp("links");
        let outside = temp("links-outside");
        std::fs::write(outside.join("precious.txt"), "keep me").unwrap();
        // the folder itself is a link
        std::fs::create_dir_all(data.join("shale")).unwrap();
        symlink(&outside, managed_root(&data)).unwrap();
        let why = remove(&data).unwrap_err();
        assert!(why.contains("not a plain folder"), "{why}");
        assert!(outside.join("precious.txt").is_file(), "nothing outside was touched");
        std::fs::remove_file(managed_root(&data)).unwrap();
        // a link in the place of <data>/shale
        std::fs::remove_dir_all(data.join("shale")).unwrap();
        std::fs::create_dir_all(outside.join("texlive")).unwrap();
        symlink(&outside, data.join("shale")).unwrap();
        assert!(remove(&data).is_err());
        assert!(outside.join("texlive").is_dir(), "the link to the folder was not followed");
        // a link inside the tree: removed as a link, its target stays
        std::fs::remove_file(data.join("shale")).unwrap();
        std::fs::create_dir_all(managed_root(&data).join("bin")).unwrap();
        symlink(&outside, managed_root(&data).join("bin").join("linked")).unwrap();
        remove(&data).unwrap();
        assert!(outside.join("precious.txt").is_file(), "the target of a link inside the tree stays");
    }

    // spec: TEX-003
    #[test]
    fn remove_deletes_the_managed_folder_and_an_old_partial_one_and_nothing_else() {
        let data = temp("remove");
        std::fs::create_dir_all(managed_root(&data).join("texmf-dist")).unwrap();
        std::fs::write(managed_root(&data).join("texmf-dist").join("a.sty"), "x").unwrap();
        std::fs::create_dir_all(partial_root(&data)).unwrap();
        std::fs::create_dir_all(data.join("shale").join("mail")).unwrap();
        std::fs::write(data.join("shale").join("mail").join("keep.txt"), "mail").unwrap();
        std::fs::write(data.join("shale").join("config.json"), "{}").unwrap();
        remove(&data).unwrap();
        assert!(!managed_root(&data).exists() && !partial_root(&data).exists());
        assert!(data.join("shale").join("mail").join("keep.txt").is_file() && data.join("shale").join("config.json").is_file(), "everything else stays");
        assert!(remove(&data).unwrap_err().contains("not a plain folder"), "nothing to remove is said, not hidden");
    }

    // ---------------------------------------------------------------- a pretend repository

    /// What the pretend web server answers to a path.
    enum Reply {
        Body(Vec<u8>),
        Redirect(String),
        NotFound,
        /// The connection is closed with no answer: a mirror that is down (curl says "Empty reply from server").
        Drop,
    }

    /// One pretend server of the hub: how it answers, and the paths it was asked for.
    type Server = (Box<dyn Fn(&str) -> Reply + Send>, Arc<Mutex<Vec<String>>>);

    /// The servers of the hub, by number; the hub's port.
    fn hub() -> &'static (u16, Arc<Mutex<Vec<Server>>>) {
        static HUB: std::sync::OnceLock<(u16, Arc<Mutex<Vec<Server>>>)> = std::sync::OnceLock::new();
        HUB.get_or_init(|| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let servers: Arc<Mutex<Vec<Server>>> = Arc::new(Mutex::new(vec![]));
            let shared = servers.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let servers = shared.clone();
                    std::thread::spawn(move || answer_one(stream, &servers));
                }
            });
            (port, servers)
        })
    }

    /// Answer one request of the hub: the first part of the path (`/s3`) names the server, the rest is what it is asked.
    fn answer_one(mut stream: std::net::TcpStream, servers: &Mutex<Vec<Server>>) {
        let mut buf = [0u8; 4096];
        let n = stream.read(&mut buf).unwrap_or(0);
        let first = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_string();
        let path = first.split_whitespace().nth(1).unwrap_or("");
        let Some((number, inner)) = path.strip_prefix("/s").and_then(|p| p.split_once('/')) else { return };
        let Ok(number) = number.parse::<usize>() else { return };
        let inner = format!("/{inner}");
        let reply = {
            let servers = servers.lock().unwrap();
            let Some((answer, log)) = servers.get(number) else { return };
            log.lock().unwrap().push(inner.clone());
            answer(&inner)
        };
        let (head, body) = match reply {
            Reply::Body(b) => (format!("HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n", b.len()), b),
            Reply::Redirect(to) => (format!("HTTP/1.0 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n"), vec![]),
            Reply::NotFound => ("HTTP/1.0 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string(), vec![]),
            Reply::Drop => return,
        };
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body);
    }

    /// A web server on 127.0.0.1 that answers each request with `answer(path)`; the paths asked for are recorded. It
    /// lives until the test process ends. Gives `http://127.0.0.1:<port>/s<n>/tlnet`. All servers of a test process
    /// share one port and differ in `/s<n>`, so a redirect from one to another stays on the same host and port, as the
    /// download's grant for a server of this computer allows (SEC-066).
    fn serve_with(answer: impl Fn(&str) -> Reply + Send + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
        let (port, servers) = hub();
        let asked = Arc::new(Mutex::new(vec![]));
        let mut servers = servers.lock().unwrap();
        servers.push((Box::new(answer), asked.clone()));
        (format!("http://127.0.0.1:{port}/s{}/tlnet", servers.len() - 1), asked)
    }

    /// A pretend repository (a mirror): `body` at `/tlnet/<archive>`, a checksum file at
    /// `/tlnet/<MIRROR_PROBE>`, 404 for the rest.
    pub(crate) fn serve(body: Vec<u8>) -> (String, Arc<Mutex<Vec<String>>>) {
        serve_with(move |path| {
            if path == format!("/tlnet/{}", installer_archive()) {
                Reply::Body(body.clone())
            } else if path == format!("/tlnet/{MIRROR_PROBE}") {
                Reply::Body(b"0123abcd  texlive.tlpdb\n".to_vec())
            } else {
                Reply::NotFound
            }
        })
    }

    /// A pretend `mirror.ctan.org`: each request is sent on to the next of `mirrors` (in turn,
    /// starting again after the last), with the path below `/tlnet` kept.
    fn redirector(mirrors: Vec<String>) -> (String, Arc<Mutex<Vec<String>>>) {
        let next = AtomicU32::new(0);
        serve_with(move |path| {
            let i = next.fetch_add(1, Ordering::SeqCst) as usize % mirrors.len();
            Reply::Redirect(format!("{}{}", mirrors[i], path.strip_prefix("/tlnet").unwrap_or(path)))
        })
    }

    /// The paths a server was asked for.
    fn paths(asked: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
        asked.lock().unwrap().clone()
    }

    /// The archive of a pretend installer: a folder with the perl script `install-tl`.
    fn installer(tag: &str, perl: &str) -> Vec<u8> {
        let dir = temp(&format!("archive-{tag}"));
        let inner = dir.join("install-tl-20260101");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(inner.join("install-tl"), perl).unwrap();
        let out = dir.join("a.tar.gz");
        let ok = std::process::Command::new("tar").arg("czf").arg(&out).arg("-C").arg(&dir).arg("install-tl-20260101").status().unwrap().success();
        assert!(ok, "tar made the archive");
        std::fs::read(&out).unwrap()
    }

    /// The start of every pretend program: `R` is the root of the TeX tree it lives in (`bin/<platform>/..`), whatever the
    /// folder is called now (the partial folder while `install-tl` runs, `texlive` afterwards).
    const ROOT_SH: &str = "R=$(cd \"$(dirname \"$0\")/../..\" && pwd)\n";
    const ROOT: &str = "#!/bin/sh\nR=$(cd \"$(dirname \"$0\")/../..\" && pwd)\n";

    /// A pretend `lualatex`: records its run in `order`, makes a log and a PDF; fails with the error a font that cannot be
    /// loaded gives (#362) while the number in `fontfail` is above 0 (counting it down on every run).
    const LUALATEX_OK: &str = "echo lualatex >> $R/order\nfor a; do last=$a; done\nstem=${last%.tex}\nif [ -f $R/fontfail ] && [ $(cat $R/fontfail) -gt 0 ]; then\n  echo $(( $(cat $R/fontfail) - 1 )) > $R/fontfail\n  echo '! Font \\TU/lmr/m/n/10 not loadable: Metric (TFM) file or installed font not found.' > $stem.log\n  exit 1\nfi\necho ok > $stem.log\necho '%PDF-1.5 pretend' > $stem.pdf\n";

    /// A pretend `lualatex` that fails with an error that is no font problem.
    const LUALATEX_BROKEN: &str = "echo lualatex >> $R/order\nfor a; do last=$a; done\nstem=${last%.tex}\necho '! Undefined control sequence.' > $stem.log\nexit 1\n";

    /// A pretend `luaotfload-tool`: records its arguments in `order` and `luaotfload.calls`.
    const LUAOTFLOAD_OK: &str = "echo \"luaotfload-tool $*\" >> $R/order\necho \"$*\" >> $R/luaotfload.calls\n";

    /// A pretend `luaotfload-tool` that fails.
    const LUAOTFLOAD_BROKEN: &str = "echo \"luaotfload-tool $*\" >> $R/order\necho 'luaotfload | db : the database is broken' >&2\nexit 1\n";

    /// The perl of a pretend `install-tl`: reads TEXDIR and the platform from the profile, prints progress
    /// lines, makes `bin/<platform>/` with a `tlmgr` (records its arguments in `tlmgr.args` and every run in
    /// `tlmgr.calls`, prints progress), a `luaotfload-tool`, a `lualatex` and a `biber`. `middle` is perl run
    /// after the first progress line.
    fn install_tl(middle: &str, tlmgr: &str) -> String {
        install_tl_with(middle, tlmgr, LUALATEX_OK, LUAOTFLOAD_OK)
    }

    fn install_tl_with(middle: &str, tlmgr: &str, lualatex: &str, luaotfload: &str) -> String {
        format!(
            r##"use strict; use File::Path qw(make_path);
my ($profile, $repo, $dir, $plat);
for (my $i = 0; $i < @ARGV; $i++) {{ $profile = $ARGV[$i+1] if $ARGV[$i] eq '-profile'; $repo = $ARGV[$i+1] if $ARGV[$i] eq '-repository'; }}
open(my $p, '<', $profile) or die "no profile";
while (<$p>) {{ chomp; $dir = $1 if /^TEXDIR (.*)$/; $plat = $1 if /^binary_(\S+) 1/; }}
$| = 1;
print "[ 1/2, ??:??/??:??] install: amsfonts [10k]\n";
make_path($dir);
{middle}
print "[ 2/2, ??:??/??:??] install: babel [20k]\n";
sub wr {{ my ($f, $t) = @_; open(my $h, '>', $f) or die; print $h $t; close $h; chmod 0755, $f; }}
make_path("$dir/bin/$plat");
open(my $a, '>', "$dir/install.args") or die; print $a "@ARGV\n"; close $a;
wr("$dir/bin/$plat/tlmgr", q~{ROOT}echo "$@" > $R/tlmgr.args
echo "$@" >> $R/tlmgr.calls
{tlmgr}
~);
wr("$dir/bin/$plat/luaotfload-tool", q~{ROOT}{luaotfload}~);
wr("$dir/bin/$plat/lualatex", q~{ROOT}{lualatex}~);
wr("$dir/bin/$plat/biber", "#!/bin/sh\nexit 0\n");
"##
        )
    }

    const GOOD_TLMGR: &str = "echo '[1/2, ??:??/??:??] install: koma-script [1k]'\necho '[2/2, ??:??/??:??] install: biber [1k]'";

    fn env(data: &Path, repository: &str) -> Env {
        // the test document is compiled by the LaTeX add-on, in process, on the fake TeX the install made
        Env { data: data.to_path_buf(), repository: repository.to_string(), latex: Some(super::super::test_addon::addon(&data.join("addon-data"))) }
    }

    // spec: TEX-002
    #[test]
    fn an_install_downloads_unpacks_installs_the_list_moves_the_folder_into_place_and_tries_it() {
        let data = temp("full");
        let (repo, asked) = serve(installer("full", &install_tl("", GOOD_TLMGR)));
        let handle = Handle::default();
        let notified = AtomicU32::new(0);
        let done = install(&env(&data, &repo), &handle, &|| {
            notified.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        assert_eq!(done, Done { warning: None, mirrors: vec![repo.clone()] }, "the pretend TeX compiles the test document, and the one mirror is named");
        assert_eq!(paths(&asked), [format!("/tlnet/{MIRROR_PROBE}"), format!("/tlnet/{}", installer_archive())], "the mirror was resolved and the installer downloaded from it, nothing else");
        let root = managed_root(&data);
        assert!(root.join("bin").is_dir() && !partial_root(&data).exists(), "moved into place, no partial folder left");
        let args = std::fs::read_to_string(root.join("install.args")).unwrap();
        assert!(args.contains("-no-interaction") && args.contains(&format!("-repository {repo}")) && args.contains("-profile"), "install-tl got the profile and the repository: {args}");
        let tlmgr = std::fs::read_to_string(root.join("tlmgr.args")).unwrap();
        let expected: Vec<&str> = ["--repository", repo.as_str(), "install"].into_iter().chain(packages()).collect();
        assert_eq!(tlmgr.split_whitespace().collect::<Vec<_>>(), expected, "tlmgr installs the packages of the list");
        assert_eq!(handle.progress().stage, Stage::Fonts, "the last stage is the font names database and the test document");
        assert_eq!(order(&root), ["luaotfload-tool --update", "lualatex"], "the font names database is built before the test document is compiled");
        assert!(notified.load(Ordering::SeqCst) >= 4, "the window was told about the progress");
        assert!(root.read_dir().unwrap().all(|e| e.unwrap().file_name() != "texlive.profile"), "the profile stays in the temporary folder");
        // a second install refuses: remove it first
        assert!(install(&env(&data, &repo), &Handle::default(), &|| {}).unwrap_err().contains("is there already"));
    }

    // spec: TEX-002
    #[test]
    fn progress_lines_reach_the_handle_while_the_installer_runs() {
        let data = temp("progress");
        // the pretend installer stays on its first line until the gate file is there (a fixed `sleep 2` was over before a
        // loaded machine had looked, #808); it gives up waiting after about a minute
        let gate_dir = temp("progress-gate");
        let gate = gate_dir.join("gate");
        let wait = format!("print \"[ 1/2, ??:??/??:??] install: amsfonts [10k]\\n\"; for (1..1200) {{ last if -e '{}'; select(undef, undef, undef, 0.05); }}", gate.display());
        let (repo, _) = serve(installer("progress", &install_tl(&wait, GOOD_TLMGR)));
        let handle = Handle::default();
        let h = handle.clone();
        let env = env(&data, &repo);
        let job = std::thread::spawn(move || install(&env, &h, &|| {}));
        let mut seen = None;
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            let p = handle.progress();
            if p.stage == Stage::Base && p.done == 1 {
                seen = Some(p);
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        std::fs::write(&gate, "").unwrap();
        assert_eq!(seen, Some(Progress { stage: Stage::Base, done: 1, total: 2, package: "amsfonts".into() }));
        assert!(job.join().unwrap().is_ok());
    }

    // spec: TEX-002
    #[test]
    fn cancel_kills_the_installer_and_removes_the_partial_folder() {
        let data = temp("cancel");
        let (repo, _) = serve(installer("cancel", &install_tl("sleep 60;", GOOD_TLMGR)));
        let handle = Handle::default();
        let h = handle.clone();
        let env = env(&data, &repo);
        let started = std::time::Instant::now();
        let job = std::thread::spawn(move || install(&env, &h, &|| {}));
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while std::time::Instant::now() < end {
            if handle.progress().stage == Stage::Base && handle.progress().done == 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(handle.progress().stage, Stage::Base, "the installer runs");
        handle.cancel();
        assert_eq!(job.join().unwrap().unwrap_err(), "cancelled");
        assert!(started.elapsed() < Duration::from_secs(30), "the sleeping installer was killed, not waited for");
        assert!(!partial_root(&data).exists() && !managed_root(&data).exists(), "nothing of the install is left");
    }

    // spec: TEX-002
    #[test]
    fn a_failed_installer_or_tlmgr_leaves_nothing_and_says_what_it_printed() {
        let data = temp("fail");
        let (repo, _) = serve(installer("fail", &install_tl("print STDERR \"disk is full\\n\"; exit 3;", GOOD_TLMGR)));
        let e = install(&env(&data, &repo), &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("install-tl failed (exit code 3)") && e.contains("disk is full"), "{e}");
        assert!(!partial_root(&data).exists() && !managed_root(&data).exists());
        let (repo, _) = serve(installer("fail2", &install_tl("", "echo 'tlmgr: package repository is down' >&2\nexit 1")));
        let e = install(&env(&data, &repo), &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("tlmgr failed") && e.contains("repository is down"), "{e}");
        assert!(!partial_root(&data).exists() && !managed_root(&data).exists(), "a failed tlmgr leaves no half-installed folder");
    }

    // spec: TEX-002
    #[test]
    fn a_failed_download_or_a_bad_address_stops_before_anything_is_installed() {
        let data = temp("download");
        let (repo, asked) = serve(vec![]);
        // no repository there: the mirror cannot be resolved
        let e = install(&env(&data, &format!("{repo}x")), &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("could not be reached"), "{e}");
        assert_eq!(asked.lock().unwrap().len(), 1);
        assert!(!partial_root(&data).exists());
        // a repository without the installer
        let (repo, asked) = serve_with(|path| if path.ends_with(MIRROR_PROBE) { Reply::Body(b"x".to_vec()) } else { Reply::NotFound });
        let e = install(&env(&data, &repo), &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("the download of") && e.contains("failed"), "{e}");
        assert_eq!(asked.lock().unwrap().len(), 2);
        assert!(!partial_root(&data).exists());
        let e = install(&env(&data, "not a url"), &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("is not a repository address"), "{e}");
        // an archive that is no archive
        let (repo, _) = serve(b"not a tar file".to_vec());
        let e = install(&env(&data, &repo), &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("could not be unpacked"), "{e}");
        assert!(!partial_root(&data).exists() && !managed_root(&data).exists());
    }

    /// What the pretend programs of the tree `root` ran, in order: `lualatex` and `luaotfload-tool <arguments>`.
    fn order(root: &Path) -> Vec<String> {
        std::fs::read_to_string(root.join("order")).unwrap_or_default().lines().map(str::to_string).collect()
    }

    /// The runs of the pretend `tlmgr` (its arguments, one line each).
    fn tlmgr_calls(root: &Path) -> Vec<String> {
        std::fs::read_to_string(root.join("tlmgr.calls")).unwrap_or_default().lines().map(str::to_string).collect()
    }

    /// The command line of the repair of the fonts on `mirror` (#362).
    fn reinstall_line(mirror: &str) -> String {
        format!("--repository {mirror} install --reinstall {}", FONT_PACKAGES.join(" "))
    }

    /// `middle` of a pretend `install-tl` that makes the first `n` runs of `lualatex` fail with a font error.
    fn font_fails(n: u32) -> String {
        format!("open(my $f, '>', \"$dir/fontfail\") or die; print $f \"{n}\\n\"; close $f;")
    }

    // spec: TEX-002
    #[test]
    fn an_install_whose_test_document_fails_is_installed_with_a_warning_that_names_the_mirror() {
        let data = temp("warning");
        let (repo, _) = serve(installer("warning", &install_tl_with("", GOOD_TLMGR, LUALATEX_BROKEN, LUAOTFLOAD_OK)));
        let done = install(&env(&data, &repo), &Handle::default(), &|| {}).unwrap();
        let w = done.warning.expect("a warning");
        assert!(w.contains(&format!("installed from the mirror {repo}, but the test document did not compile")) && w.contains("Undefined control sequence"), "{w}");
        assert_eq!(done.mirrors, std::slice::from_ref(&repo));
        assert!(managed_root(&data).join("bin").is_dir(), "the TeX Live is there");
        assert_eq!(order(&managed_root(&data)), ["luaotfload-tool --update", "lualatex"], "a failure that is no font problem is not repaired: no more runs");
        assert_eq!(tlmgr_calls(&managed_root(&data)).len(), 1, "nothing was installed again");
    }

    // spec: TEX-002
    #[test]
    fn a_font_that_cannot_be_loaded_is_repaired_from_a_fresh_mirror_and_then_the_test_document_compiles() {
        let data = temp("font-repair");
        let body = installer("font-repair", &install_tl_with(&font_fails(1), GOOD_TLMGR, LUALATEX_OK, LUAOTFLOAD_OK));
        let (a, _) = serve(body.clone());
        let (b, asked_b) = serve(body);
        // the redirector sends the install to the first mirror and the repair to the second
        let (redirect, asked) = redirector(vec![a.clone(), b.clone()]);
        let done = install(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap();
        assert_eq!(done, Done { warning: None, mirrors: vec![a.clone(), b.clone()] }, "no warning, and both mirrors are known");
        assert_eq!(done.source_text(), format!("from the mirrors {a} and {b}"));
        let root = managed_root(&data);
        assert_eq!(order(&root), ["luaotfload-tool --update", "lualatex", "luaotfload-tool --update --force", "lualatex"], "the database, the failed test document, the database again from scratch, the test document");
        assert_eq!(tlmgr_calls(&root).last().unwrap(), &reinstall_line(&b), "the font packages again, from the fresh mirror");
        assert_eq!(tlmgr_calls(&root).len(), 2);
        assert_eq!(paths(&asked).len(), 2, "the repository was resolved twice: for the install and for the repair");
        assert_eq!(paths(&asked_b), [format!("/tlnet/{MIRROR_PROBE}")], "the second mirror was only asked for the probe");
    }

    // spec: TEX-002
    #[test]
    fn the_font_repair_leaves_a_mirror_older_than_the_install_for_a_fresh_one_like_the_packages_do() {
        let data = temp("font-older");
        let (old, _) = serve(vec![]);
        let (new, _) = serve(vec![]);
        // tlmgr refuses to install anything again from the old mirror
        let tlmgr = format!("case \"$*\" in *{old}*--reinstall*) {OLDER} ;; esac\n{GOOD_TLMGR}");
        let (first, _) = serve(installer("font-older", &install_tl_with(&font_fails(1), &tlmgr, LUALATEX_OK, LUAOTFLOAD_OK)));
        let (redirect, _) = redirector(vec![first.clone(), old.clone(), new.clone()]);
        let done = install(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap();
        assert_eq!(done, Done { warning: None, mirrors: vec![first, new.clone()] }, "the old mirror was left, and is not named: no file came from it");
        let calls = tlmgr_calls(&managed_root(&data));
        assert_eq!(calls.len(), 3, "{calls:?}");
        assert_eq!((calls[1].clone(), calls[2].clone()), (reinstall_line(&old), reinstall_line(&new)));
    }

    // spec: TEX-002
    #[test]
    fn a_font_that_stays_unloadable_after_the_repair_is_a_warning_naming_both_mirrors_and_the_install_stays() {
        let data = temp("font-stays");
        let body = installer("font-stays", &install_tl_with(&font_fails(99), GOOD_TLMGR, LUALATEX_OK, LUAOTFLOAD_OK));
        let (a, _) = serve(body.clone());
        let (b, _) = serve(body);
        let (redirect, _) = redirector(vec![a.clone(), b.clone()]);
        let done = install(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap();
        let w = done.warning.expect("a warning");
        assert!(w.contains(&format!("installed from the mirrors {a} and {b}, but the test document did not compile")) && w.contains("not loadable") && w.contains("font names database"), "{w}");
        assert_eq!(order(&managed_root(&data)).iter().filter(|l| *l == "lualatex").count(), 2, "repaired once, not again and again");
        assert!(managed_root(&data).join("bin").is_dir() && !partial_root(&data).exists(), "the install is complete, only its test failed");
    }

    // spec: TEX-002
    #[test]
    fn a_repair_that_fails_and_a_luaotfload_tool_that_fails_are_warnings_never_an_install_failure() {
        let data = temp("repair-fails");
        // tlmgr installs the packages and refuses to install them again
        let tlmgr = format!("case \"$*\" in *--reinstall*) echo 'tlmgr: no network' >&2; exit 1 ;; esac\n{GOOD_TLMGR}");
        let (repo, _) = serve(installer("repair-fails", &install_tl_with(&font_fails(99), &tlmgr, LUALATEX_OK, LUAOTFLOAD_OK)));
        let done = install(&env(&data, &repo), &Handle::default(), &|| {}).unwrap();
        let w = done.warning.expect("a warning");
        assert!(w.contains("not loadable") && w.contains("could not be installed again") && w.contains("no network"), "{w}");
        assert_eq!(order(&managed_root(&data)), ["luaotfload-tool --update", "lualatex"], "no database rebuild after a failed reinstall");
        remove(&data).unwrap();
        // a luaotfload-tool that fails: the first LuaLaTeX run builds the database as well, so a test document that compiles is no warning
        let (repo, _) = serve(installer("tool-fails", &install_tl_with("", GOOD_TLMGR, LUALATEX_OK, LUAOTFLOAD_BROKEN)));
        let done = install(&env(&data, &repo), &Handle::default(), &|| {}).unwrap();
        assert_eq!(done.warning, None);
        assert_eq!(order(&managed_root(&data)), ["luaotfload-tool --update", "lualatex"]);
        remove(&data).unwrap();
        // … and when the test document fails too, what the tool said is part of the warning
        let (repo, _) = serve(installer("tool-fails2", &install_tl_with("", GOOD_TLMGR, LUALATEX_BROKEN, LUAOTFLOAD_BROKEN)));
        let w = install(&env(&data, &repo), &Handle::default(), &|| {}).unwrap().warning.expect("a warning");
        assert!(w.contains("Undefined control sequence") && w.contains("luaotfload-tool failed") && w.contains("the database is broken"), "{w}");
    }

    // spec: TEX-002
    #[test]
    fn the_font_packages_of_the_repair_are_in_the_package_list_and_in_the_script_of_the_test_image() {
        let list = packages();
        assert!(FONT_PACKAGES.iter().all(|p| list.contains(p)), "{FONT_PACKAGES:?}");
        let script = include_str!("../../../tests/tex-env/install-texlive.sh");
        assert!(script.contains(&format!("font_packages=\"{}\"", FONT_PACKAGES.join(" "))), "the image repairs the same packages");
    }

    // spec: TEX-003
    #[test]
    fn update_runs_tlmgr_update_self_all_with_progress_and_tries_the_result() {
        let f = Fake::new("update");
        let data = f.dir.join("data");
        let bin = managed_root(&data).join("bin").join("x86_64-linux");
        script(&bin, "lualatex", "for a; do last=$a; done\nstem=${last%.tex}\necho ok > $stem.log\necho '%PDF-1.5 pretend' > $stem.pdf");
        script(&bin, "biber", "exit 0");
        script(&bin, "tlmgr", &format!("echo \"$@\" > '{}/tlmgr.args'\necho '[1/3, ??:??/??:??] update: pdftex [5k]'\necho '[2/3, ??:??/??:??] update: biber [5k]'", f.dir.display()));
        let handle = Handle::default();
        let (repo, _) = serve(vec![]);
        let done = update(&env(&data, &format!("{repo}/")), &handle, &|| {}).unwrap();
        assert_eq!(done.warning, None, "a TeX Live without luaotfload-tool (it could not be started) still tries the test document");
        assert_eq!(done.mirrors, std::slice::from_ref(&repo));
        assert_eq!(std::fs::read_to_string(f.dir.join("tlmgr.args")).unwrap().trim(), format!("--repository {repo} update --self --all"));
        assert_eq!(handle.progress().stage, Stage::Fonts);
        // not installed: nothing to update
        assert!(update(&env(&f.dir.join("empty"), "https://example.org/tlnet"), &Handle::default(), &|| {}).unwrap_err().contains("no TeX Live programs"));
        // a failing tlmgr
        script(&bin, "tlmgr", "echo 'tlmgr: remote repository is newer than local' >&2\nexit 1");
        let e = update(&env(&data, &repo), &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("tlmgr failed") && e.contains("is newer than local"), "{e}");
    }

    /// A managed TeX Live that lacks `geometry` as long as `<dir>/installed` does not exist: its `kpsewhich` finds
    /// every file of the check list but `geometry.sty` until then, and its `tlmgr` records each run in `<dir>/calls`
    /// (and makes `installed` when it is asked to install something).
    fn lacking_geometry(f: &Fake) -> PathBuf {
        let data = f.dir.join("data");
        let bin = managed_root(&data).join("bin").join("x86_64-linux");
        script(&bin, "lualatex", "for a; do last=$a; done\nstem=${last%.tex}\necho ok > $stem.log\necho '%PDF-1.5 pretend' > $stem.pdf");
        script(&bin, "biber", "exit 0");
        script(&bin, "kpsewhich", &format!("for a; do [ \"$a\" = geometry.sty ] && [ ! -f '{0}/installed' ] || echo /texmf/$a; done", f.dir.display()));
        script(&bin, "tlmgr", &format!("echo \"$@\" >> '{0}/calls'\ncase \"$*\" in *' install '*) touch '{0}/installed' ;; esac", f.dir.display()));
        data
    }

    fn calls(f: &Fake) -> Vec<String> {
        std::fs::read_to_string(f.dir.join("calls")).unwrap_or_default().lines().map(String::from).collect()
    }

    // spec: TEX-052
    #[test]
    fn install_missing_runs_tlmgr_install_of_exactly_the_given_packages_on_one_mirror() {
        let f = Fake::new("install-missing");
        let data = lacking_geometry(&f);
        let (repo, asked) = serve(vec![]);
        let handle = Handle::default();
        let done = install_missing(&env(&data, &format!("{repo}/")), &["geometry".to_string(), "ulem".to_string()], &handle, &|| {}).unwrap();
        assert_eq!(calls(&f), [format!("--repository {repo} install geometry ulem")], "exactly these packages, nothing of the rest of the list, no update");
        assert_eq!(done, Done { warning: None, mirrors: vec![repo.clone()] });
        assert_eq!(paths(&asked), [format!("/tlnet/{MIRROR_PROBE}")], "the mirror was resolved, and nothing else was downloaded by Shale");
        assert_eq!(handle.progress().stage, Stage::Packages);
        // only packages of the list, and at least one
        let bad = install_missing(&env(&data, &repo), &["--all".to_string()], &Handle::default(), &|| {}).unwrap_err();
        assert!(bad.contains("not a package of Shale's list"), "{bad}");
        assert!(install_missing(&env(&data, &repo), &[], &Handle::default(), &|| {}).is_err());
        assert_eq!(calls(&f).len(), 1, "a refused name starts no tlmgr");
        // not installed
        assert!(install_missing(&env(&f.dir.join("empty"), &repo), &["geometry".to_string()], &Handle::default(), &|| {}).unwrap_err().contains("no TeX Live programs"));
    }

    // spec: TEX-083
    #[test]
    fn tex_083_the_packages_of_the_catalogue_may_be_installed_and_nothing_else() {
        let f = Fake::new("install-catalogue");
        let data = lacking_geometry(&f);
        let (repo, _) = serve(vec![]);
        // a package only a template of the catalogue needs (the HsH thesis: glossaries, biblatex-ieee) is taken ...
        let wanted: Vec<String> = crate::pdf::tex::catalogue::entry("hsh-thesis").unwrap().upstream.packages.clone();
        assert!(wanted.iter().any(|p| !packages().contains(&p.as_str())), "an HsH package that is not in Shale's own list: {wanted:?}");
        install_missing(&env(&data, &repo), &wanted, &Handle::default(), &|| {}).unwrap();
        assert_eq!(calls(&f), [format!("--repository {repo} install {}", wanted.join(" "))]);
        // ... a name that is in neither list is not
        let e = install_missing(&env(&data, &repo), &["not-a-catalogue-package".to_string()], &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("not a package of Shale's list"), "{e}");
        assert_eq!(calls(&f).len(), 1, "a refused name starts no tlmgr");
    }

    // spec: TEX-052
    #[test]
    fn install_missing_leaves_a_mirror_older_than_the_install_for_a_fresh_one_and_says_what_tlmgr_said_when_it_fails() {
        let f = Fake::new("install-missing-older");
        let data = f.dir.join("data");
        let bin = managed_root(&data).join("bin").join("x86_64-linux");
        script(&bin, "lualatex", "exit 0");
        script(&bin, "biber", "exit 0");
        let (new, _) = serve(vec![]);
        let (old, _) = serve(vec![]);
        script(&bin, "tlmgr", &format!("echo \"$@\" >> '{0}/calls'\ncase \"$*\" in *{old}*) {OLDER} ;; esac", f.dir.display()));
        let (redirect, _) = redirector(vec![old.clone(), new.clone()]);
        let done = install_missing(&env(&data, &redirect), &["geometry".to_string()], &Handle::default(), &|| {}).unwrap();
        assert_eq!(done.mirrors, [old.clone(), new.clone()], "the first mirror was older than the installation, the second one served it");
        assert_eq!(calls(&f), [format!("--repository {old} install geometry"), format!("--repository {new} install geometry")]);
        script(&bin, "tlmgr", "echo 'tlmgr: package repository is down' >&2\nexit 1");
        let e = install_missing(&env(&data, &new), &["geometry".to_string()], &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("tlmgr failed") && e.contains("repository is down"), "{e}");
    }

    // spec: TEX-003, TEX-053
    #[test]
    fn an_update_also_installs_the_packages_of_the_list_the_installation_lacks_and_only_then() {
        let f = Fake::new("update-missing");
        let data = lacking_geometry(&f);
        let (repo, _) = serve(vec![]);
        let done = update(&env(&data, &repo), &Handle::default(), &|| {}).unwrap();
        assert_eq!(done.warning, None);
        assert_eq!(calls(&f), [format!("--repository {repo} update --self --all"), format!("--repository {repo} install geometry")], "the update, then exactly the missing package");
        // nothing is missing any more: the next update only updates
        std::fs::remove_file(f.dir.join("calls")).unwrap();
        update(&env(&data, &repo), &Handle::default(), &|| {}).unwrap();
        assert_eq!(calls(&f), [format!("--repository {repo} update --self --all")]);
    }

    // spec: TEX-003
    #[test]
    fn an_update_builds_the_font_database_first_and_repairs_a_font_that_cannot_be_loaded_like_an_install() {
        let f = Fake::new("update-fonts");
        let data = f.dir.join("data");
        let root = managed_root(&data);
        let bin = root.join("bin").join("x86_64-linux");
        let tools = |lualatex: &str| {
            script(&bin, "lualatex", &format!("{ROOT_SH}{lualatex}"));
            script(&bin, "luaotfload-tool", &format!("{ROOT_SH}{LUAOTFLOAD_OK}"));
            script(&bin, "biber", "exit 0");
            script(&bin, "tlmgr", &format!("{ROOT_SH}echo \"$@\" >> $R/tlmgr.calls\n{GOOD_TLMGR}"));
        };
        // the root of the pretend tree is `$R`: script() puts its own shebang first, so the prelude has no shebang here
        tools(LUALATEX_OK);
        let (a, _) = serve(vec![]);
        let (b, _) = serve(vec![]);
        let (redirect, _) = redirector(vec![a.clone(), b.clone()]);
        let done = update(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap();
        assert_eq!(done, Done { warning: None, mirrors: vec![a.clone()] });
        assert_eq!(order(&root), ["luaotfload-tool --update", "lualatex"], "the database before the test document");
        // a font that cannot be loaded: repaired from the next mirror
        std::fs::remove_file(root.join("order")).unwrap();
        std::fs::write(root.join("fontfail"), "1\n").unwrap();
        let done = update(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap();
        assert_eq!(done.warning, None);
        assert_eq!(done.mirrors.len(), 2, "{:?}", done.mirrors);
        assert_eq!(order(&root), ["luaotfload-tool --update", "lualatex", "luaotfload-tool --update --force", "lualatex"]);
        assert_eq!(tlmgr_calls(&root).last().unwrap(), &reinstall_line(done.mirrors.last().unwrap()));
        // a font that stays unloadable: a warning that says "updated" and names the mirrors
        std::fs::write(root.join("fontfail"), "99\n").unwrap();
        let w = update(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap().warning.expect("a warning");
        assert!(w.starts_with("TeX Live is updated from the mirror") && w.contains("but the test document did not compile") && w.contains("not loadable"), "{w}");
        // a failure that is no font problem is not repaired
        tools(LUALATEX_BROKEN);
        std::fs::remove_file(root.join("order")).unwrap();
        let before = tlmgr_calls(&root).len();
        let w = update(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap().warning.expect("a warning");
        assert!(w.contains("Undefined control sequence"), "{w}");
        assert_eq!(tlmgr_calls(&root).len(), before + 1, "only the update itself");
    }

    /// What tlmgr says on a mirror older than the installation (Forgejo run #361, #320).
    const OLDER: &str = "echo 'tlmgr: Remote database at the mirror' >&2\necho '(revision 81147 of the texlive-scripts package)' >&2\necho 'seems to be older than the local installation' >&2\necho '(revision 81161 of texlive-scripts);' >&2\necho 'please use a different mirror and/or wait a day or two.' >&2\nexit 1";

    // spec: TEX-002
    #[test]
    fn a_redirector_is_resolved_to_one_mirror_that_every_step_of_the_install_uses() {
        // mirror.ctan.org sends each request somewhere else: install-tl and tlmgr must not get two
        let data = temp("one-mirror");
        let body = installer("one-mirror", &install_tl("", GOOD_TLMGR));
        let (a, asked_a) = serve(body.clone());
        let (b, asked_b) = serve(body);
        let (redirect, asked_redirect) = redirector(vec![a.clone(), b]);
        assert_eq!(resolve_mirror(&Handle::default(), &a), Ok(a.clone()), "a repository that does not redirect is its own mirror");
        asked_a.lock().unwrap().clear();
        install(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap();
        assert_eq!(paths(&asked_redirect), [format!("/tlnet/{MIRROR_PROBE}")], "the redirector is asked once");
        assert_eq!(paths(&asked_a), [format!("/tlnet/{MIRROR_PROBE}"), format!("/tlnet/{}", installer_archive())], "the installer comes from the mirror it chose");
        assert!(paths(&asked_b).is_empty(), "the other mirror is never used");
        let root = managed_root(&data);
        assert!(std::fs::read_to_string(root.join("install.args")).unwrap().trim_end().ends_with(&format!("-repository {a}")));
        assert!(std::fs::read_to_string(root.join("tlmgr.args")).unwrap().starts_with(&format!("--repository {a} install ")));
    }

    // spec: SEC-106
    #[test]
    fn sec_106_an_update_with_a_redirector_as_repository_downloads_from_the_mirror_it_names() {
        if !crate::test_net::curl_usable() {
            return;
        }
        let data = temp("update-redirector");
        let (mirror, asked_mirror) = serve_with(|path| {
            if path == format!("/tlnet/{MIRROR_PROBE}") {
                Reply::Body(b"0123abcd  texlive.tlpdb\n".to_vec())
            } else if path == "/tlnet/package" {
                Reply::Body(b"the package".to_vec())
            } else {
                Reply::NotFound
            }
        });
        let (redirect, asked_redirect) = redirector(vec![mirror.clone()]);
        let root = managed_root(&data);
        let bin = root.join("bin").join("x86_64-linux");
        // the tree's own stored repository is the redirector too
        std::fs::create_dir_all(root.join("tlpkg")).unwrap();
        std::fs::write(root.join("tlpkg").join("texlive.tlpdb"), format!("name 00texlive.installation\ndepend opt_location:{redirect}\n")).unwrap();
        std::fs::write(root.join(CONFINE_IN_TESTS), "").unwrap();
        script(&bin, "lualatex", "exit 0");
        script(&bin, "biber", "exit 0");
        script(&bin, "kpsewhich", "for a; do echo /texmf/$a; done");
        script(&bin, "luaotfload-tool", "exit 0");
        let tlmgr = "while [ $# -gt 0 ]; do [ \"$1\" = --repository ] && repo=$2; shift; done\n$TEXLIVE_DOWNLOAD_PROGRAM $TEXLIVE_DOWNLOAD_ARGS \"$R/package\" \"$repo/package\" || exit 1";
        script(&bin, "tlmgr", &format!("{ROOT_SH}{tlmgr}"));
        let env = Env { data: data.to_path_buf(), repository: redirect.clone(), latex: None };
        let done = update(&env, &Handle::default(), &|| {}).unwrap();
        assert_eq!(done, Done { warning: None, mirrors: vec![mirror.clone()] });
        assert_eq!(std::fs::read_to_string(root.join("package")).unwrap(), "the package", "tlmgr downloaded from the mirror");
        assert_eq!(paths(&asked_mirror), [format!("/tlnet/{MIRROR_PROBE}"), "/tlnet/package".to_string()]);
        assert_eq!(paths(&asked_redirect), [format!("/tlnet/{MIRROR_PROBE}")], "the redirector is asked once, to name the mirror");
    }

    // spec: TEX-002
    #[test]
    fn a_mirror_older_than_the_install_is_left_for_a_fresh_one() {
        let data = temp("older-install");
        let (new, _) = serve(vec![]);
        let (old, _) = serve(vec![]);
        // tlmgr finds every mirror but the new one older than the installation
        let tlmgr = format!("case \"$*\" in *{new}*) ;; *) {OLDER} ;; esac\n{GOOD_TLMGR}");
        let (first, _) = serve(installer("older-install", &install_tl("", &tlmgr)));
        // the install gets the first mirror, tlmgr's retries the old one and then the new one
        let (redirect, asked) = redirector(vec![first.clone(), old, new.clone()]);
        install(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap();
        assert_eq!(paths(&asked).len(), MIRROR_TRIES, "the first mirror, then a fresh one for each refused tlmgr run");
        let root = managed_root(&data);
        assert!(std::fs::read_to_string(root.join("install.args")).unwrap().trim_end().ends_with(&format!("-repository {first}")), "install-tl ran on the first mirror");
        assert!(std::fs::read_to_string(root.join("tlmgr.args")).unwrap().starts_with(&format!("--repository {new} install ")), "tlmgr installed from the new mirror");
    }

    // spec: TEX-003
    #[test]
    fn an_update_on_an_older_mirror_tries_a_fresh_one_a_few_times_and_then_says_why() {
        let f = Fake::new("older-update");
        let data = f.dir.join("data");
        let bin = managed_root(&data).join("bin").join("x86_64-linux");
        script(&bin, "lualatex", "for a; do last=$a; done\nstem=${last%.tex}\necho ok > $stem.log\necho '%PDF-1.5 pretend' > $stem.pdf");
        script(&bin, "biber", "exit 0");
        let (new, _) = serve(vec![]);
        let (old, _) = serve(vec![]);
        let runs = f.dir.join("runs");
        script(&bin, "tlmgr", &format!("echo run >> '{}'\ncase \"$*\" in *{old}*) {OLDER} ;; esac\necho \"$@\" > '{}/tlmgr.args'", runs.display(), f.dir.display()));
        // the redirector sends the first request to the old mirror, the next to the new one
        let (redirect, asked) = redirector(vec![old.clone(), new.clone()]);
        assert_eq!(update(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap().warning, None);
        assert_eq!(paths(&asked).len(), 2);
        assert_eq!(std::fs::read_to_string(f.dir.join("tlmgr.args")).unwrap().trim(), format!("--repository {new} update --self --all"));
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 2);
        // only old mirrors: MIRROR_TRIES runs, then tlmgr's words
        std::fs::remove_file(&runs).unwrap();
        let (redirect, asked) = redirector(vec![old.clone()]);
        let e = update(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("tlmgr failed") && e.contains("older than the local installation") && e.contains("different mirror"), "{e}");
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), MIRROR_TRIES);
        assert_eq!(paths(&asked).len(), MIRROR_TRIES);
        // any other failure is not tried again
        std::fs::remove_file(&runs).unwrap();
        script(&bin, "tlmgr", &format!("echo run >> '{}'\necho 'tlmgr: no space left' >&2\nexit 1", runs.display()));
        assert!(update(&env(&data, &new), &Handle::default(), &|| {}).unwrap_err().contains("no space left"));
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 1);
    }

    // spec: TEX-105
    #[test]
    fn a_redirector_that_sends_us_to_a_dead_mirror_is_asked_again() {
        // a mirror that is down: the connection is closed with no answer (a server of the hub, so that the redirect to it
        // stays on one host and port)
        let (dead, _) = serve_with(|_| Reply::Drop);
        let (good, _) = serve(vec![]);
        let (redirect, asked) = redirector(vec![dead.clone(), dead.clone(), good.clone()]);
        assert_eq!(resolve_mirror_tries(&Handle::default(), &redirect, MIRROR_TRIES), Ok(good.clone()), "the third mirror was alive");
        assert_eq!(paths(&asked).len(), MIRROR_TRIES);
        // asked once only: the dead mirror is the answer, without the hint of several tries
        let (redirect, asked) = redirector(vec![dead.clone(), good.clone()]);
        let e = resolve_mirror_tries(&Handle::default(), &redirect, 1).unwrap_err();
        assert!(e.contains("could not be reached") && !e.contains("trying again may help"), "{e}");
        assert_eq!(paths(&asked).len(), 1);
        // only dead mirrors: every try is used, then the error says that trying again may help
        let (redirect, asked) = redirector(vec![dead]);
        let e = resolve_mirror_tries(&Handle::default(), &redirect, MIRROR_TRIES).unwrap_err();
        assert!(e.contains("could not be reached") && e.contains("trying again may help"), "{e}");
        assert_eq!(paths(&asked).len(), MIRROR_TRIES);
        // a repository that is not there (404) is no connection failure: not asked again
        let (nothing, asked) = serve_with(|_| Reply::NotFound);
        assert!(resolve_mirror_tries(&Handle::default(), &nothing, MIRROR_TRIES).is_err());
        assert_eq!(paths(&asked).len(), 1);
    }

    // spec: TEX-105
    #[test]
    fn a_tlmgr_that_cannot_connect_is_run_again_on_a_fresh_mirror_but_an_unknown_package_is_not() {
        let f = Fake::new("unreachable-tlmgr");
        let data = lacking_geometry(&f);
        let bin = managed_root(&data).join("bin").join("x86_64-linux");
        let (good, _) = serve(vec![]);
        let (other, _) = serve(vec![]);
        let runs = f.dir.join("runs");
        let connect = "echo 'tlmgr: the repository could not be reached: curl: (7) Failed to connect to ctan.example port 443' >&2\nexit 1";
        // the first mirror cannot be connected to by tlmgr, the second can
        script(&bin, "tlmgr", &format!("echo run >> '{}'\ncase \"$*\" in *{other}*) {connect} ;; esac\necho \"$@\" >> '{}/calls'", runs.display(), f.dir.display()));
        let (redirect, _) = redirector(vec![other.clone(), good.clone()]);
        let done = install_missing(&env(&data, &redirect), &["geometry".to_string()], &Handle::default(), &|| {}).unwrap();
        assert_eq!(done.mirrors, vec![other, good.clone()]);
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 2, "one failed run, one that worked");
        assert_eq!(calls(&f), [format!("--repository {good} install geometry")]);
        // an unknown package is tlmgr's answer, not a mirror's: one run
        std::fs::remove_file(&runs).unwrap();
        script(&bin, "tlmgr", &format!("echo run >> '{}'\necho 'tlmgr: package geometry not present in repository' >&2\nexit 1", runs.display()));
        let (redirect, _) = redirector(vec![good.clone()]);
        let e = install_missing(&env(&data, &redirect), &["geometry".to_string()], &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("not present") && !e.contains("trying again may help"), "{e}");
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 1);
        // a repository that is its own mirror is not asked again
        std::fs::remove_file(&runs).unwrap();
        script(&bin, "tlmgr", &format!("echo run >> '{}'\n{connect}", runs.display()));
        assert!(install_missing(&env(&data, &good), &["geometry".to_string()], &Handle::default(), &|| {}).is_err());
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), 1);
        // a redirector whose every mirror cannot be connected to: all tries, then the hint
        std::fs::remove_file(&runs).unwrap();
        let (redirect, _) = redirector(vec![good.clone()]);
        let e = install_missing(&env(&data, &redirect), &["geometry".to_string()], &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("Failed to connect") && e.contains("trying again may help"), "{e}");
        assert_eq!(std::fs::read_to_string(&runs).unwrap().lines().count(), MIRROR_TRIES);
    }

    /// What `tlmgr` prints for packages a mirror in the middle of a sync gave damaged, and exits 0 (#362).
    const DAMAGED: &str = "echo 'TeXLive::TLUtils::check_file_and_remove: checksums differ for /tmp/x/xunicode.tar.xz:' >&2\necho 'TLPDB::_install_data: downloading did not succeed (check_file_and_remove failed) for https://mirror.example/tlnet/archive/xpatch.tar.xz' >&2\nexit 0";

    // spec: TEX-002
    #[test]
    fn packages_a_mirror_gave_damaged_are_got_from_a_fresh_mirror_though_tlmgr_exits_0() {
        let data = temp("damaged");
        let (good, _) = serve(vec![]);
        let (bad, _) = serve(vec![]);
        let tlmgr = format!("case \"$*\" in *{good}*) ;; *) {DAMAGED} ;; esac\n{GOOD_TLMGR}");
        let (first, _) = serve(installer("damaged", &install_tl("", &tlmgr)));
        let (redirect, _) = redirector(vec![first.clone(), bad, good.clone()]);
        let done = install(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap();
        assert_eq!(done, Done { warning: None, mirrors: vec![first, good.clone()] });
        let calls = tlmgr_calls(&managed_root(&data));
        assert_eq!(calls.len(), MIRROR_TRIES, "the first two mirrors were damaged: the list was run again on each next one, which skips what is there");
        assert!(calls[2].starts_with(&format!("--repository {good} install ")));
        let _ = std::fs::remove_dir_all(&data);
        // every mirror damaged: an error that names the packages and the mirrors, and nothing is left
        let tlmgr = format!("{DAMAGED}\n{GOOD_TLMGR}");
        let (first, _) = serve(installer("damaged2", &install_tl("", &tlmgr)));
        let (a, _) = serve(vec![]);
        let (b, _) = serve(vec![]);
        let (redirect, _) = redirector(vec![first.clone(), a.clone(), b.clone()]);
        let e = install(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap_err();
        assert!(e.contains("the mirror delivered damaged packages") && e.contains("xpatch") && e.contains("xunicode"), "{e}");
        assert!(e.contains(&first) && e.contains(&a) && e.contains(&b), "all {MIRROR_TRIES} mirrors are named: {e}");
        assert!(!partial_root(&data).exists() && !managed_root(&data).exists());
    }

    // spec: TEX-003
    #[test]
    fn an_update_and_a_font_repair_leave_a_mirror_with_damaged_packages_too() {
        let f = Fake::new("update-damaged");
        let data = f.dir.join("data");
        let root = managed_root(&data);
        let bin = root.join("bin").join("x86_64-linux");
        let (good, _) = serve(vec![]);
        let (bad, _) = serve(vec![]);
        script(&bin, "lualatex", &format!("{ROOT_SH}{LUALATEX_OK}"));
        script(&bin, "luaotfload-tool", &format!("{ROOT_SH}{LUAOTFLOAD_OK}"));
        script(&bin, "biber", "exit 0");
        script(&bin, "tlmgr", &format!("{ROOT_SH}echo \"$@\" >> $R/tlmgr.calls\ncase \"$*\" in *{good}*) ;; *) {DAMAGED} ;; esac"));
        let (redirect, _) = redirector(vec![bad.clone(), good.clone()]);
        let done = update(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap();
        assert_eq!(done, Done { warning: None, mirrors: vec![bad.clone(), good.clone()] }, "the update came from the second mirror");
        // the repair: the first mirror it gets is damaged again, the next one is good
        std::fs::write(root.join("fontfail"), "1\n").unwrap();
        let (redirect, _) = redirector(vec![good.clone(), bad, good.clone()]);
        let done = update(&env(&data, &redirect), &Handle::default(), &|| {}).unwrap();
        assert_eq!(done.warning, None);
        assert!(tlmgr_calls(&root).iter().filter(|c| c.contains("--reinstall")).count() == 2, "{:?}", tlmgr_calls(&root));
    }

    // spec: TEX-002
    #[test]
    fn a_redirect_that_does_not_end_at_a_repository_is_refused() {
        let (elsewhere, _) = serve_with(|_| Reply::Body(b"<html>".to_vec()));
        let (redirect, _) = serve_with(move |_| Reply::Redirect(format!("{elsewhere}/index.html")));
        let e = resolve_mirror(&Handle::default(), &redirect).unwrap_err();
        assert!(e.contains("which is no TeX Live repository"), "{e}");
    }
}

// ---------------------------------------------------------------- the real install

// spec: TEX-002, TEX-003, TEX-004
#[test]
#[ignore = "needs the network and takes minutes: installs the current TeX Live from the default repository"]
fn tex_install_the_managed_tex_live_installs_is_found_compiles_and_is_removed() {
    // a space in the path: the default on macOS (~/Library/Application Support)
    let data = temp("real tex test");
    // the default repository, what a person gets; SHALE_TEX_INSTALL_REPOSITORY tries another one
    let repository = std::env::var("SHALE_TEX_INSTALL_REPOSITORY").unwrap_or_else(|_| super::engine::DEFAULT_REPOSITORY.to_string());
    let env = Env { data: data.to_path_buf(), repository, latex: None };
    let handle = Handle::default();
    let started = std::time::Instant::now();
    let h = handle.clone();
    let done = install(&env, &h, &|| {}).unwrap_or_else(|e| panic!("the install failed: {e}"));
    let mirrors = done.source_text();
    eprintln!("tex_install: installed in {:.0} s, {mirrors}", started.elapsed().as_secs_f32());
    assert_eq!(done.warning, None, "the test document compiled right after the install ({mirrors})");
    let root = managed_root(&data);
    let size: u64 = {
        fn walk(d: &Path) -> u64 {
            std::fs::read_dir(d)
                .unwrap()
                .flatten()
                .map(|e| match e.file_type() {
                    Ok(t) if t.is_dir() => walk(&e.path()),
                    Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
                    _ => 0,
                })
                .sum()
        }
        walk(&root)
    };
    eprintln!("tex_install: {} MB on disk", size / 1_000_000);
    assert!(!partial_root(&data).exists());
    // found as the managed TeX, with every package of the list
    let d = super::engine::detect(Some(&data), Some("/nonexistent".as_ref()));
    let e = d.managed.as_ref().unwrap_or_else(|e| panic!("detection: {e}"));
    assert!(e.missing.is_empty(), "missing: {:?}", e.missing);
    assert!(d.selected(super::engine::TexChoice::Auto).is_ok());
    // a small document compiles (the install already ran the test document once; this is the fast second run)
    let compiled = test_dir::TestDir::new("tex-install-compile");
    let out = super::compile::compile_test_document(super::test_addon::compiler(&compiled, e)).unwrap_or_else(|e| panic!("{e}\n{}\n({mirrors})", e.log_tail));
    assert!(out.pdf.starts_with(b"%PDF") && out.runs >= 2, "{mirrors}");
    assert!(!out.font_cache_built, "the font cache was built by the install, not by this run ({mirrors})");
    // and it is removed
    remove(&data).unwrap();
    assert!(!root.exists());
}
