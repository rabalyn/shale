//! `scripts/pages-assemble.sh` (BUILD-051, BUILD-052, BUILD-053, rabalyn/shale#831): the whole Pages site from the
//! release files, run against a fake `gh` that serves releases from a folder, with fake version sites. Unix only: the
//! script is POSIX `sh` with `tar` (GNU or BSD), `du` (GNU's `-b`, or the file sizes added up) and `sha256sum`.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use test_dir::TestDir;

#[path = "../src/test_exec.rs"]
mod test_exec;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const KEYMAP: &str = "<!doctype html>\n<title>keymap</title>\n";

/// The fake GitHub: `releases/<tag>/<asset>`, a `tags` list (what `gh release list` prints), the number of open
/// issues about the size, and a log of the issues that were created.
struct Fake {
    dir: TestDir,
}

impl Fake {
    fn new(tag: &str) -> Fake {
        let dir = TestDir::new(&format!("pages-assemble-{tag}"));
        fs::create_dir_all(dir.join("gh/releases")).unwrap();
        fs::write(dir.join("gh/tags"), "").unwrap();
        fs::write(dir.join("gh/open"), "0\n").unwrap();
        fs::write(dir.join("keymap.html"), KEYMAP).unwrap();
        fs::write(dir.join("archive.toml"), "# the archive\narchived = []\n").unwrap();
        test_exec::write_script(
            &dir.join("bin/gh"),
            r#"#!/bin/sh
F="$FAKE_GH"
case "$1 $2" in
  "release list") cat "$F/tags" ;;
  "release view") [ -d "$F/releases/$3" ] || { echo "release not found" >&2; exit 1; }; ls "$F/releases/$3" ;;
  "release download")
    tag=$3; shift 3; dest=""; pats=""
    while [ $# -gt 0 ]; do
      case $1 in --pattern) pats="$pats $2"; shift 2 ;; --dir) dest=$2; shift 2 ;; *) shift ;; esac
    done
    [ -z "${FAKE_GH_FAIL_DOWNLOAD:-}" ] || { echo "download failed" >&2; exit 1; }
    mkdir -p "$dest"; for p in $pats; do cp "$F/releases/$tag/$p" "$dest/"; done ;;
  "attestation verify")
    case " $* " in *" --help "*) [ -z "${FAKE_GH_NO_ATTESTATION:-}" ] || exit 1; exit 0 ;; esac
    echo "$*" >> "$F/verified"
    [ ! -f "$F/bad-attestation" ] || [ "$(basename "$3")" != "$(cat "$F/bad-attestation")" ] ;;
  "issue list") [ "$(cat "$F/open")" != fail ] || { echo "no token" >&2; exit 1; }; cat "$F/open" ;;
  "issue create")
    shift 2; title=""; body=""
    while [ $# -gt 0 ]; do
      case $1 in --title) title=$2; shift 2 ;; --body-file) body=$2; shift 2 ;; *) shift ;; esac
    done
    echo "$title" >> "$F/created.titles"; cp "$body" "$F/created.md" ;;
  *) echo "fake gh: $*" >&2; exit 2 ;;
esac
"#,
        );
        Fake { dir }
    }

    fn gh(&self) -> PathBuf {
        self.dir.join("bin/gh")
    }

    /// A release `tag` (with its `v`) that is listed; `site` is its guide: `Some(bytes of the one big file)`, or none
    /// for a release from before the site file.
    fn release(&self, tag: &str, site: Option<usize>) {
        let tags = self.dir.join("gh/tags");
        let mut text = fs::read_to_string(&tags).unwrap();
        text.push_str(&format!("{tag}\n"));
        fs::write(&tags, text).unwrap();
        let rel = self.dir.join("gh/releases").join(tag);
        fs::create_dir_all(&rel).unwrap();
        fs::write(rel.join(format!("shale-{}-linux-x86_64.tar.gz", &tag[1..])), "x").unwrap();
        let Some(size) = site else { return };
        let version = &tag[1..];
        let src = self.dir.join(format!("site-{version}"));
        fs::create_dir_all(src.join("note")).unwrap();
        fs::write(src.join("index.html"), format!("<!doctype html>\nguide {version}\n")).unwrap();
        fs::write(src.join("note/index.html"), "note\n").unwrap();
        fs::write(src.join("big.bin"), vec![0u8; size]).unwrap();
        self.pack(&src, version);
    }

    fn pack(&self, src: &Path, version: &str) {
        let rel = self.dir.join("gh/releases").join(format!("v{version}"));
        let file = format!("shale-userguide-site-{version}.tar.gz");
        let tar = Command::new("tar").arg("-C").arg(src).arg("-czf").arg(rel.join(&file)).arg(".").output().unwrap();
        assert!(tar.status.success());
        let sum = Command::new("sha256sum").arg(&file).current_dir(&rel).output().unwrap();
        assert!(sum.status.success());
        fs::write(rel.join(format!("{file}.sha256")), sum.stdout).unwrap();
    }

    fn archive(&self, text: &str) {
        fs::write(self.dir.join("archive.toml"), text).unwrap();
    }

    fn run(&self, limit: u64, env: &[(&str, &str)]) -> Output {
        self.run_with(limit, env, &[])
    }

    /// The preview of `main` (BUILD-057): the file that the job `preview` makes, `size` bytes of `big.bin` in it.
    fn preview(&self, size: usize) -> PathBuf {
        let src = self.dir.join("preview-src");
        fs::create_dir_all(src.join("note")).unwrap();
        fs::write(src.join("index.html"), "<!doctype html>\nguide dev\n").unwrap();
        fs::write(src.join("note/index.html"), "note dev\n").unwrap();
        fs::write(src.join("big.bin"), vec![0u8; size]).unwrap();
        let file = self.dir.join("shale-userguide-site-dev.tar.gz");
        let tar = Command::new("tar").arg("-C").arg(&src).arg("-czf").arg(&file).arg(".").output().unwrap();
        assert!(tar.status.success());
        file
    }

    /// `run` with more arguments for the script (`--preview <file>`).
    fn run_with(&self, limit: u64, env: &[(&str, &str)], extra: &[&str]) -> Output {
        let mut c = Command::new("sh");
        c.arg(Path::new(ROOT).join("scripts/pages-assemble.sh")).arg("--out").arg(self.dir.join("site")).arg("--keymap").arg(self.dir.join("keymap.html")).arg("--archive").arg(self.dir.join("archive.toml")).args(extra);
        c.env("GH", self.gh()).env("FAKE_GH", self.dir.join("gh")).env("GITHUB_REPOSITORY", "owner/repo").env("SHALE_PAGES_LIMIT_BYTES", limit.to_string()).env_remove("GITHUB_STEP_SUMMARY");
        for (k, v) in env {
            c.env(k, v);
        }
        c.output().unwrap()
    }

    fn site(&self, path: &str) -> PathBuf {
        self.dir.join("site").join(path)
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.site(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn created(&self) -> Vec<String> {
        fs::read_to_string(self.dir.join("gh/created.titles")).map(|t| t.lines().map(String::from).collect()).unwrap_or_default()
    }
}

fn said(run: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr))
}

const BIG: u64 = 1 << 30;

/// An archive in `file` whose one member is named `../escape.html`, made with the options that GNU and BSD `tar` (macOS) both have:
/// the file is `escape.html` beside a folder of `work`, taken by its relative name, and `-P` keeps the `..`.
fn escaping_tar(work: &Path, file: &Path) -> Output {
    let beside = work.join("escape-source");
    fs::create_dir_all(&beside).unwrap();
    fs::write(beside.join("escape.html"), "x").unwrap();
    let inner = beside.join("inner");
    fs::create_dir_all(&inner).unwrap();
    Command::new("tar").arg("-C").arg(&inner).arg("-czPf").arg(file).arg("../escape.html").output().unwrap()
}

// spec: BUILD-051
#[test]
fn build_051_the_versions_are_unpacked_below_guide_and_the_keymap_stays_at_the_root() {
    let f = Fake::new("folders");
    f.release("v0.2.0", Some(10));
    f.release("v0.3.0", Some(10));
    f.release("v0.4.0-rc.1", Some(10)); // a check tag is no release of the guide
    let run = f.run(BIG, &[]);
    assert!(run.status.success(), "{}", said(&run));
    assert_eq!(f.read("index.html"), KEYMAP, "the keymap is the root page, untouched");
    assert_eq!(f.read("guide/0.3.0/index.html"), "<!doctype html>\nguide 0.3.0\n");
    assert_eq!(f.read("guide/0.2.0/note/index.html"), "note\n");
    assert!(f.site("guide/0.3.0/big.bin").is_file());
    assert!(!f.site("guide/0.4.0-rc.1").exists() && !f.site("guide/0.4.0").exists(), "a check tag has no folder");
    let mut names: Vec<String> = fs::read_dir(f.site("guide")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["0.2.0", "0.3.0", "index.html", "latest", "versions.html", "versions.json"]);
    assert!(f.created().is_empty(), "far below the limit: no issue");
}

// spec: BUILD-051
#[test]
fn build_051_a_release_without_the_site_file_is_left_out_but_a_bad_checksum_or_download_stops_the_script() {
    // a release from before the site file is left out with a note; the others stay
    let f = Fake::new("legacy");
    f.release("v0.1.0", None);
    f.release("v0.2.0", Some(10));
    let run = f.run(BIG, &[]);
    assert!(run.status.success(), "{}", said(&run));
    assert!(said(&run).contains("0.1.0 has no shale-userguide-site-0.1.0.tar.gz"), "{}", said(&run));
    assert!(!f.site("guide/0.1.0").exists() && f.site("guide/0.2.0/index.html").is_file());
    // a changed file does not match its checksum: nothing is deployed
    let f = Fake::new("sum");
    f.release("v0.2.0", Some(10));
    fs::write(f.dir.join("gh/releases/v0.2.0/shale-userguide-site-0.2.0.tar.gz.sha256"), format!("{}  shale-userguide-site-0.2.0.tar.gz\n", "0".repeat(64))).unwrap();
    let run = f.run(BIG, &[]);
    assert!(!run.status.success() && said(&run).contains("FAILED"), "{}", said(&run));
    // a download that fails is no reason to leave the version out: the script stops
    let f = Fake::new("download");
    f.release("v0.2.0", Some(10));
    let run = f.run(BIG, &[("FAKE_GH_FAIL_DOWNLOAD", "1")]);
    assert!(!run.status.success() && !f.site("guide/versions.json").exists(), "{}", said(&run));
    // a file with a path outside its folder
    let f = Fake::new("escape");
    f.release("v0.2.0", Some(10));
    let rel = f.dir.join("gh/releases/v0.2.0");
    let tar = escaping_tar(&f.dir, &rel.join("shale-userguide-site-0.2.0.tar.gz"));
    assert!(tar.status.success(), "{}", said(&tar));
    let sum = Command::new("sha256sum").arg("shale-userguide-site-0.2.0.tar.gz").current_dir(&rel).output().unwrap();
    fs::write(rel.join("shale-userguide-site-0.2.0.tar.gz.sha256"), sum.stdout).unwrap();
    let run = f.run(BIG, &[]);
    assert!(!run.status.success() && said(&run).contains("outside its folder"), "{}", said(&run));
}

// spec: BUILD-051
#[test]
fn build_051_a_file_without_a_valid_attestation_is_left_out_and_without_gh_attestation_the_check_is_skipped() {
    let f = Fake::new("attest");
    f.release("v0.2.0", Some(10));
    f.release("v0.3.0", Some(10));
    let run = f.run(BIG, &[]);
    assert!(run.status.success(), "{}", said(&run));
    // every file is verified against this repository and its release workflow
    let verified = fs::read_to_string(f.dir.join("gh/verified")).unwrap();
    assert_eq!(verified.lines().count(), 2);
    assert!(verified.contains("--repo owner/repo --signer-workflow owner/repo/.github/workflows/build.yml --deny-self-hosted-runners"), "{verified}");
    // one that fails is left out with a message, the other stays
    fs::write(f.dir.join("gh/bad-attestation"), "shale-userguide-site-0.2.0.tar.gz").unwrap();
    let run = f.run(BIG, &[]);
    assert!(run.status.success(), "{}", said(&run));
    assert!(said(&run).contains("0.2.0 is left out") && said(&run).contains("no valid attestation"), "{}", said(&run));
    assert!(!f.site("guide/0.2.0").exists() && f.site("guide/0.3.0/index.html").is_file());
    assert!(f.read("guide/versions.json").contains("\"latest\":\"0.3.0\"") && !f.read("guide/versions.json").contains("0.2.0"));
    // a gh without the command: a note, nothing is checked
    let run = f.run(BIG, &[("FAKE_GH_NO_ATTESTATION", "1")]);
    assert!(run.status.success() && said(&run).contains("has no `attestation` command"), "{}", said(&run));
    assert!(f.site("guide/0.2.0/index.html").is_file());
}

// spec: BUILD-051
#[test]
fn build_051_a_link_in_a_site_file_stops_the_script() {
    let f = Fake::new("link");
    f.release("v0.2.0", Some(10));
    let src = f.dir.join("site-0.2.0");
    std::os::unix::fs::symlink("index.html", src.join("alias.html")).unwrap();
    f.pack(&src, "0.2.0");
    let run = f.run(BIG, &[]);
    assert!(!run.status.success() && said(&run).contains("symbolic or a hard link"), "{}", said(&run));
}

// spec: BUILD-052
#[test]
fn build_052_versions_json_and_the_redirects_name_the_newest_first_and_an_archived_version_is_left_out() {
    let f = Fake::new("json");
    for v in ["v0.9.0", "v0.10.0", "v0.2.0"] {
        f.release(v, Some(10));
    }
    // a number is not a text: 0.10.0 is newer than 0.9.0
    f.archive("# the list\narchived = [\n  \"0.2.0\", # too old\n]\n");
    let run = f.run(BIG, &[("SHALE_GUIDE_URL", "https://example.org/shale/guide/")]);
    assert!(run.status.success(), "{}", said(&run));
    assert!(said(&run).contains("0.2.0 is archived, left out"));
    assert!(!f.site("guide/0.2.0").exists());
    assert_eq!(f.read("guide/versions.json"), "{\"latest\":\"0.10.0\",\"versions\":[{\"version\":\"0.10.0\",\"path\":\"0.10.0/\"},{\"version\":\"0.9.0\",\"path\":\"0.9.0/\"}]}\n");
    let index = f.read("guide/index.html");
    assert!(index.contains("url=0.10.0/") && index.contains("href=\"https://example.org/shale/guide/0.10.0/\""), "{index}");
    let latest = f.read("guide/latest/index.html");
    assert!(latest.contains("url=../0.10.0/"), "{latest}");
    let list = f.read("guide/versions.html");
    assert!(list.contains("<a href=\"0.10.0/\">Version 0.10.0</a> (latest)") && list.contains("<a href=\"0.9.0/\">Version 0.9.0</a></li>") && !list.contains("0.2.0"), "{list}");
    assert_eq!(f.read("index.html"), KEYMAP);
}

// spec: BUILD-052
#[test]
fn build_052_without_a_site_file_the_guide_folder_holds_a_notice() {
    let f = Fake::new("none");
    f.release("v0.1.0", None);
    let run = f.run(BIG, &[]);
    assert!(run.status.success(), "{}", said(&run));
    assert!(said(&run).contains("no release has a user guide site yet"));
    assert_eq!(f.read("guide/versions.json"), "{\"latest\":null,\"versions\":[]}\n");
    assert!(f.read("guide/index.html").contains("comes with the next release") && !f.read("guide/index.html").contains("refresh"));
    assert_eq!(f.read("index.html"), KEYMAP);
}

// spec: BUILD-057
#[test]
fn build_057_the_preview_is_unpacked_to_guide_dev_with_the_checks_of_a_release_file() {
    let f = Fake::new("preview");
    f.release("v0.2.0", Some(10));
    let file = f.preview(10);
    let run = f.run_with(BIG, &[], &["--preview", file.to_str().unwrap()]);
    assert!(run.status.success(), "{}", said(&run));
    assert_eq!(f.read("guide/dev/index.html"), "<!doctype html>\nguide dev\n");
    assert_eq!(f.read("guide/dev/note/index.html"), "note dev\n");
    assert_eq!(f.read("guide/0.2.0/index.html"), "<!doctype html>\nguide 0.2.0\n", "the release stays");
    assert_eq!(f.read("index.html"), KEYMAP, "the keymap is untouched");
    // no attestation is asked of the preview: only the release file was verified
    assert_eq!(fs::read_to_string(f.dir.join("gh/verified")).unwrap().lines().count(), 1);
    // a link in the preview stops the script like one in a release file
    let src = f.dir.join("preview-src");
    std::os::unix::fs::symlink("index.html", src.join("alias.html")).unwrap();
    let linked = f.dir.join("linked.tar.gz");
    let tar = Command::new("tar").arg("-C").arg(&src).arg("-czf").arg(&linked).arg(".").output().unwrap();
    assert!(tar.status.success());
    let run = f.run_with(BIG, &[], &["--preview", linked.to_str().unwrap()]);
    assert!(!run.status.success() && said(&run).contains("symbolic or a hard link"), "{}", said(&run));
}

// spec: BUILD-052
#[test]
fn build_052_the_preview_is_listed_last_and_latest_stays_the_newest_release() {
    let f = Fake::new("preview-list");
    for v in ["v0.9.0", "v0.10.0"] {
        f.release(v, Some(10));
    }
    let file = f.preview(10);
    let run = f.run_with(BIG, &[("SHALE_GUIDE_URL", "https://example.org/shale/guide/")], &["--preview", file.to_str().unwrap()]);
    assert!(run.status.success(), "{}", said(&run));
    // the shape of the releases is the old one, the preview is one more entry at the end with a flag the old script ignores
    assert_eq!(f.read("guide/versions.json"), "{\"latest\":\"0.10.0\",\"versions\":[{\"version\":\"0.10.0\",\"path\":\"0.10.0/\"},{\"version\":\"0.9.0\",\"path\":\"0.9.0/\"},{\"version\":\"dev\",\"path\":\"dev/\",\"unreleased\":true}]}\n");
    let list = f.read("guide/versions.html");
    let (newest, dev) = (list.find("Version 0.10.0").unwrap(), list.find("href=\"dev/\"").unwrap());
    assert!(newest < list.find("Version 0.9.0").unwrap() && list.find("Version 0.9.0").unwrap() < dev, "{list}");
    assert!(list.contains("(latest)") && list.contains("unreleased"), "{list}");
    // /guide/ and /guide/latest/ still lead to the newest release
    assert!(f.read("guide/index.html").contains("url=0.10.0/") && f.read("guide/latest/index.html").contains("url=../0.10.0/"));
}

// spec: BUILD-052
#[test]
fn build_052_without_a_release_the_guide_leads_to_the_preview() {
    let f = Fake::new("preview-only");
    f.release("v0.1.0", None);
    let file = f.preview(10);
    let run = f.run_with(BIG, &[("SHALE_GUIDE_URL", "https://example.org/shale/guide/")], &["--preview", file.to_str().unwrap()]);
    assert!(run.status.success(), "{}", said(&run));
    assert_eq!(f.read("guide/versions.json"), "{\"latest\":null,\"versions\":[{\"version\":\"dev\",\"path\":\"dev/\",\"unreleased\":true}]}\n");
    let index = f.read("guide/index.html");
    assert!(index.contains("url=dev/") && index.contains("href=\"https://example.org/shale/guide/dev/\"") && !index.contains("comes with the next release"), "{index}");
    assert!(f.read("guide/latest/index.html").contains("url=../dev/"));
    assert!(f.read("guide/versions.html").contains("href=\"dev/\""));
    assert!(f.site("guide/dev/index.html").is_file());
}

// spec: BUILD-057
#[test]
fn build_057_a_bad_preview_archive_stops_the_script() {
    let f = Fake::new("preview-bad");
    f.release("v0.2.0", Some(10));
    // a path outside its folder
    let evil = f.dir.join("evil.tar.gz");
    let tar = escaping_tar(&f.dir, &evil);
    assert!(tar.status.success(), "{}", said(&tar));
    let run = f.run_with(BIG, &[], &["--preview", evil.to_str().unwrap()]);
    assert!(!run.status.success() && said(&run).contains("outside its folder"), "{}", said(&run));
    assert!(!f.dir.join("escape.html").exists() && !f.site("guide/versions.json").exists(), "nothing was deployed");
    // no start page
    let bare = f.dir.join("bare");
    fs::create_dir_all(&bare).unwrap();
    fs::write(bare.join("a.html"), "x").unwrap();
    let noindex = f.dir.join("noindex.tar.gz");
    let tar = Command::new("tar").arg("-C").arg(&bare).arg("-czf").arg(&noindex).arg(".").output().unwrap();
    assert!(tar.status.success());
    let run = f.run_with(BIG, &[], &["--preview", noindex.to_str().unwrap()]);
    assert!(!run.status.success() && said(&run).contains("has no index.html"), "{}", said(&run));
    // a file that is not there
    let run = f.run_with(BIG, &[], &["--preview", f.dir.join("missing.tar.gz").to_str().unwrap()]);
    assert!(!run.status.success() && said(&run).contains("preview file") && said(&run).contains("is missing"), "{}", said(&run));
}

// spec: BUILD-057
#[test]
fn build_057_without_the_option_the_site_has_no_preview() {
    let f = Fake::new("no-preview");
    f.release("v0.2.0", Some(10));
    let run = f.run(BIG, &[]);
    assert!(run.status.success(), "{}", said(&run));
    assert!(!f.site("guide/dev").exists());
    assert_eq!(f.read("guide/versions.json"), "{\"latest\":\"0.2.0\",\"versions\":[{\"version\":\"0.2.0\",\"path\":\"0.2.0/\"}]}\n");
    assert!(!f.read("guide/versions.html").contains("href=\"dev/\"") && !said(&run).contains("preview"), "{}", said(&run));
}

/// Three versions of 400 000 bytes each: about 1.2 MB.
fn three(tag: &str) -> Fake {
    let f = Fake::new(tag);
    for v in ["v0.1.0", "v0.2.0", "v0.3.0"] {
        f.release(v, Some(400_000));
    }
    f
}

// spec: BUILD-053
#[test]
fn build_053_at_80_percent_an_issue_names_the_oldest_versions_once() {
    let f = three("eighty");
    // the limit of 1.5 MB: the site is a little over 80 %
    let run = f.run(1_500_000, &[]);
    assert!(run.status.success(), "the deployment goes on at 80 %: {}", said(&run));
    assert!(f.site("guide/0.1.0/big.bin").is_file(), "nothing is dropped");
    assert_eq!(f.created().len(), 1, "{}", said(&run));
    assert!(f.created()[0].starts_with("GitHub Pages site size: 8"), "{:?}", f.created());
    let body = fs::read_to_string(f.dir.join("gh/created.md")).unwrap();
    // under 60 % (0.9 MB) it needs the oldest one to go, and only that one; the newest is never named
    assert!(body.contains("| 0.1.0 | 0.4 MB |") && !body.contains("| 0.2.0 |") && !body.contains("| 0.3.0 |"), "{body}");
    assert!(body.contains("docs/userguide-versions.toml") && body.contains("archived = [\"0.1.0\"]"), "{body}");
    assert!(body.contains("Nothing has been removed") && body.contains("60 %"), "{body}");
    // not again while one is open
    fs::write(f.dir.join("gh/open"), "1\n").unwrap();
    fs::remove_file(f.dir.join("gh/created.titles")).unwrap();
    let run = f.run(1_500_000, &[]);
    assert!(run.status.success() && f.created().is_empty(), "{}", said(&run));
    assert!(said(&run).contains("open already"), "{}", said(&run));
    // a failing gh does not fail a deployment that is under the limit
    fs::write(f.dir.join("gh/open"), "fail\n").unwrap();
    let run = f.run(1_500_000, &[]);
    assert!(run.status.success() && f.created().is_empty(), "{}", said(&run));
    assert!(said(&run).contains("could not look for an open issue"), "{}", said(&run));
}

// spec: BUILD-053
#[test]
fn build_053_above_the_limit_the_script_stops_and_drops_nothing() {
    let f = three("over");
    let run = f.run(1_000_000, &[]);
    assert_eq!(run.status.code(), Some(1), "{}", said(&run));
    assert!(said(&run).contains("above the limit") && said(&run).contains("no version is dropped"), "{}", said(&run));
    assert_eq!(f.created().len(), 1, "the issue is opened too");
    let body = fs::read_to_string(f.dir.join("gh/created.md")).unwrap();
    // the newest version is never in the list, so two are named to get under 60 % (0.57 MB)
    assert!(body.contains("| 0.1.0 |") && body.contains("| 0.2.0 |") && !body.contains("| 0.3.0 |"), "{body}");
    assert!(body.contains("archived = [\"0.1.0\", \"0.2.0\"]"), "{body}");
    for v in ["0.1.0", "0.2.0", "0.3.0"] {
        assert!(f.site(&format!("guide/{v}/big.bin")).is_file(), "{v} is still there");
    }
}

// spec: BUILD-053
#[test]
fn build_053_below_80_percent_nothing_is_opened() {
    let f = three("calm");
    let run = f.run(2_000_000, &[]);
    assert!(run.status.success(), "{}", said(&run));
    assert!(said(&run).contains("% of the limit") && f.created().is_empty());
    // the size line is also the job summary
    let summary = f.dir.join("summary.md");
    let run = f.run(2_000_000, &[("GITHUB_STEP_SUMMARY", summary.to_str().unwrap())]);
    assert!(run.status.success());
    assert!(fs::read_to_string(&summary).unwrap().contains("guide versions: 0.3.0 0.2.0 0.1.0"));
}

// spec: BUILD-053
#[test]
fn build_053_the_preview_counts_in_the_size_but_is_never_named_to_archive() {
    let f = three("preview-size");
    let file = f.preview(300_000);
    // 1.2 MB of releases and 0.3 MB of preview in a limit of 1.6 MB: 94 %, so the issue names the oldest releases only
    let run = f.run_with(1_600_000, &[], &["--preview", file.to_str().unwrap()]);
    assert!(run.status.success(), "{}", said(&run));
    assert!(said(&run).contains("and the preview"), "{}", said(&run));
    assert_eq!(f.created().len(), 1, "{}", said(&run));
    let body = fs::read_to_string(f.dir.join("gh/created.md")).unwrap();
    assert!(body.contains("| 0.1.0 |") && !body.contains("| dev |") && !body.contains("\"dev\""), "{body}");
    assert!(f.site("guide/dev/big.bin").is_file(), "nothing is dropped");
    // above the limit the preview alone can tip it, and it stops
    let run = f.run_with(1_400_000, &[], &["--preview", file.to_str().unwrap()]);
    assert_eq!(run.status.code(), Some(1), "{}", said(&run));
}
