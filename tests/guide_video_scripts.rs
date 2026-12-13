//! `scripts/guide-video.sh` and `scripts/promote-video.sh` (DEV-145, DEV-146, #1263): the review takes outside the repository, their
//! manifests, and the promotion of a take into the guide's clips.
//!
//! The tests use stand-ins for the program (`SHALE`: it writes the files a recording run writes and logs its arguments and profile)
//! and for ffmpeg, and run on the display of the session (`SHALE_REGEN_DISPLAY=host`, which the stand-in never opens), so no window
//! and no encoder is needed. Linux only: the scripts are bash.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};
use test_dir::TestDir;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn executable(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The program as a recording run sees it: it logs its arguments and the profile it got, and (by `FAKE_MODE`) records or fails.
const FAKE_SHALE: &str = r#"#!/bin/sh
echo "args $*" >> "$FAKE_LOG"
echo "env HOME=$HOME XDG_CONFIG_HOME=$XDG_CONFIG_HOME TZ=$TZ NOW=$SHALE_FAKE_NOW BUS=${DBUS_SESSION_BUS_ADDRESS:-none}" >> "$FAKE_LOG"
while [ $# -gt 0 ]; do
    case $1 in
        --record) video=$2; shift ;;
        --result) result=$2; shift ;;
        --events) events=$2; shift ;;
    esac
    shift
done
if [ "$FAKE_MODE" = fail ]; then
    echo '{"version":1,"ok":false,"failure":"expected @A"}' > "$result"
    echo "partial" > "$video.part"
    echo png > "${video%.webm}-failed.png"
    echo "script: step 2 failed" >&2
    exit 4
fi
echo '{"version":1,"ok":true}' > "$result"
echo '{"format":"shale-events","version":1}' > "$events"
printf 'webm bytes of the take' > "$video"
echo "record: 281 frames (9.4 s) to $video" >&2
"#;

struct Setup {
    dir: TestDir,
    shale: PathBuf,
}

impl Setup {
    fn new(tag: &str) -> Setup {
        let dir = TestDir::new(&format!("guide-video-{tag}"));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let shale = dir.join("shale");
        executable(&shale, FAKE_SHALE);
        // newer than the sources: the script refuses a program that is older (BUILD-019)
        std::fs::File::options().write(true).open(&shale).unwrap().set_modified(SystemTime::now() + Duration::from_secs(3600)).unwrap();
        executable(&dir.join("bin").join("ffmpeg"), "#!/bin/sh\nexit 0\n");
        Setup { dir, shale }
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("log")).unwrap_or_default()
    }

    fn run(&self, args: &[&str], envs: &[(&str, &str)]) -> Output {
        let path = format!("{}:{}", self.dir.join("bin").display(), std::env::var("PATH").unwrap_or_default());
        let mut cmd = Command::new("bash");
        cmd.arg(root().join("scripts/guide-video.sh")).args(args);
        cmd.env("PATH", path).env("HOME", self.dir.join("home")).env("SHALE", &self.shale).env("SHALE_REGEN_DISPLAY", "host").env("FAKE_LOG", self.dir.join("log")).env("FAKE_MODE", "pass");
        cmd.env_remove("SHALE_REVIEW_DIR").env_remove("XDG_VIDEOS_DIR");
        for (k, v) in envs {
            cmd.env(k, v);
        }
        cmd.output().expect("bash runs")
    }
}

fn stdout_lines(out: &Output) -> Vec<String> {
    String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect()
}

/// The recipe names of `docs/screenshots/videos.conf`.
fn recipe_names() -> Vec<String> {
    let text = std::fs::read_to_string(root().join("docs/screenshots/videos.conf")).unwrap();
    text.lines().filter_map(|l| l.trim().strip_prefix('[')?.strip_suffix(']').map(str::to_string)).collect()
}

// spec: DEV-145
#[test]
fn dev_145_list_names_the_recipes_and_an_unknown_name_is_refused() {
    let s = Setup::new("list");
    let out = s.run(&["--list"], &[]);
    assert_eq!(stdout_lines(&out), recipe_names(), "{}", String::from_utf8_lossy(&out.stderr));
    let out = s.run(&["no-such-video"], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("no recipe named no-such-video"));
}

// spec: DEV-145
#[test]
fn dev_145_a_take_is_a_folder_outside_the_repository_with_its_video_log_result_events_and_manifest() {
    let s = Setup::new("take");
    let review = s.dir.join("review");
    let out = s.run(&["link-completion"], &[("SHALE_REVIEW_DIR", review.to_str().unwrap())]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let takes = stdout_lines(&out);
    assert_eq!(takes.len(), 1, "{takes:?}");
    let take = PathBuf::from(&takes[0]);
    assert_eq!(take.parent().unwrap().canonicalize().unwrap(), review.canonicalize().unwrap());
    let folder = take.file_name().unwrap().to_string_lossy().into_owned();
    let stamp = folder.strip_prefix("link-completion-").unwrap_or_else(|| panic!("{folder}"));
    let (date, time) = stamp.split_once('-').unwrap();
    assert!(date.len() == 8 && time.len() == 6 && (date.to_string() + time).chars().all(|c| c.is_ascii_digit()), "{folder}: UTC yyyymmdd-hhmmss");
    assert!(!take.starts_with(root()), "outside the repository");
    for f in ["video.webm", "events.jsonl", "result.json", "run.log", "manifest.json"] {
        assert!(take.join(f).is_file(), "{f} is in the take");
    }

    let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(take.join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["version"], 1);
    assert_eq!(manifest["name"], "link-completion");
    assert_eq!(manifest["feature"], "Notes and links");
    assert_eq!(manifest["spec"], serde_json::json!(["EDIT-001"]));
    assert_eq!((manifest["size"].as_str(), manifest["frames"].as_u64()), (Some("1920x1080"), Some(281)));
    assert!(manifest["title"].as_str().is_some_and(|t| !t.is_empty()));
    assert!(manifest["build"].as_str().is_some_and(|b| b.len() == 12 && b.chars().all(|c| c.is_ascii_hexdigit())), "{manifest}");
    let head = Command::new("git").args(["rev-parse", "HEAD"]).current_dir(root()).output();
    if let Some(head) = head.ok().filter(|o| o.status.success()) {
        let head = String::from_utf8_lossy(&head.stdout).trim().to_string();
        let commit = manifest["commit"].as_str().unwrap();
        assert!(commit == head || commit == format!("{head}-dirty"), "{commit} vs {head}");
    }
    if let Ok(sum) = Command::new("sha256sum").arg(take.join("video.webm")).output() {
        let want = String::from_utf8_lossy(&sum.stdout).split_whitespace().next().unwrap_or_default().to_string();
        assert_eq!(manifest["video_sha256"].as_str(), Some(want.as_str()));
    }
}

// spec: DEV-145
#[test]
fn dev_145_the_recording_gets_the_recipe_the_event_log_with_content_the_result_and_a_fresh_profile() {
    let s = Setup::new("args");
    let review = s.dir.join("review");
    let out = s.run(&["preview-toggle"], &[("SHALE_REVIEW_DIR", review.to_str().unwrap()), ("DBUS_SESSION_BUS_ADDRESS", "unix:path=/run/user/1/bus")]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let take = stdout_lines(&out).remove(0);
    let log = s.log();
    let args = log.lines().find_map(|l| l.strip_prefix("args ")).unwrap();
    for want in [format!("--record {take}/video.webm"), "--size 1920x1080".into(), format!("--result {take}/result.json"), format!("--events {take}/events.jsonl --events-content"), "--keys pace:step=".into()] {
        assert!(args.contains(&want), "{want} in {args}");
    }
    assert!(!args.contains("--record-limit"), "a recipe without `limit` keeps the default");
    let env = log.lines().find_map(|l| l.strip_prefix("env ")).unwrap();
    let home = s.dir.join("home");
    assert!(!env.contains(home.to_str().unwrap()), "the person's home is not the profile of the take: {env}");
    assert!(env.contains("TZ=UTC") && env.contains("NOW=2026-11-15T10:00:00") && env.contains("BUS=none"), "{env}");
}

// spec: DEV-145
#[test]
fn dev_145_a_take_that_fails_keeps_its_result_log_and_failed_picture_but_no_video_and_no_manifest() {
    let s = Setup::new("fail");
    let review = s.dir.join("review");
    let out = s.run(&["link-completion"], &[("SHALE_REVIEW_DIR", review.to_str().unwrap()), ("FAKE_MODE", "fail")]);
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
    let take = PathBuf::from(stdout_lines(&out).remove(0));
    for kept in ["result.json", "run.log", "video-failed.png"] {
        assert!(take.join(kept).is_file(), "{kept}");
    }
    for gone in ["video.webm", "video.webm.part", "manifest.json"] {
        assert!(!take.join(gone).exists(), "{gone}");
    }
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("link-completion FAILED") && err.contains("script: step 2 failed"), "{err}");
}

// spec: DEV-145
#[test]
fn dev_145_the_review_folder_is_shale_review_in_the_videos_folder_and_never_in_the_repository() {
    let s = Setup::new("folder");
    // no videos folder named: $HOME/Videos (the tool prints $HOME when there is none)
    executable(&s.dir.join("bin").join("xdg-user-dir"), &format!("#!/bin/sh\necho {}\n", s.dir.join("home").display()));
    let out = s.run(&["preview-toggle"], &[]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let take = PathBuf::from(stdout_lines(&out).remove(0));
    assert_eq!(take.parent().unwrap(), s.dir.join("home").join("Videos").join("shale-review").canonicalize().unwrap());
    // a videos folder of the person's own
    let movies = s.dir.join("Movies");
    executable(&s.dir.join("bin").join("xdg-user-dir"), &format!("#!/bin/sh\necho {}\n", movies.display()));
    let out = s.run(&["preview-toggle"], &[]);
    let take = PathBuf::from(stdout_lines(&out).remove(0));
    assert_eq!(take.parent().unwrap(), movies.join("shale-review").canonicalize().unwrap(), "{}", String::from_utf8_lossy(&out.stderr));
    // inside the repository: refused before anything is made
    let inside = root().join("target").join("review-must-not-exist");
    let out = s.run(&["preview-toggle"], &[("SHALE_REVIEW_DIR", inside.to_str().unwrap())]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("inside the repository"));
    assert!(!inside.exists());
}

// spec: DEV-144, DEV-145
#[test]
fn dev_144_a_recipe_with_a_limit_asks_for_a_longer_recording() {
    let s = Setup::new("limit");
    // a copy of the script beside its own recipes, with one that has `limit`
    let repo = s.dir.join("repo");
    std::fs::create_dir_all(repo.join("scripts")).unwrap();
    std::fs::create_dir_all(repo.join("docs/screenshots/fixtures")).unwrap();
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::copy(root().join("scripts/guide-video.sh"), repo.join("scripts/guide-video.sh")).unwrap();
    std::fs::write(repo.join("docs/screenshots/videos.conf"), "[long]\ntitle = Long\nfeature = F\nspec = DEV-144, DEV-145\nsize = 1920x1080\nlimit = 600\nsteps = wait:1\n").unwrap();
    let path = format!("{}:{}", s.dir.join("bin").display(), std::env::var("PATH").unwrap_or_default());
    let out = Command::new("bash")
        .arg(repo.join("scripts/guide-video.sh"))
        .env("PATH", path)
        .env("HOME", s.dir.join("home"))
        .env("SHALE", &s.shale)
        .env("SHALE_REGEN_DISPLAY", "host")
        .env("SHALE_REVIEW_DIR", s.dir.join("review"))
        .env("FAKE_LOG", s.dir.join("log"))
        .env("FAKE_MODE", "pass")
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(s.log().contains("--record-limit 600"), "{}", s.log());
    let take = stdout_lines(&out).remove(0);
    let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(Path::new(&take).join("manifest.json")).unwrap()).unwrap();
    assert_eq!(manifest["spec"], serde_json::json!(["DEV-144", "DEV-145"]));
}

/// Runs a copy of the script beside a recipe file of its own; returns the output and the test setup.
fn run_with_recipe(s: &Setup, conf: &str) -> Output {
    let repo = s.dir.join("repo");
    std::fs::create_dir_all(repo.join("scripts")).unwrap();
    std::fs::create_dir_all(repo.join("docs/screenshots/fixtures")).unwrap();
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::copy(root().join("scripts/guide-video.sh"), repo.join("scripts/guide-video.sh")).unwrap();
    std::fs::write(repo.join("docs/screenshots/videos.conf"), conf).unwrap();
    let path = format!("{}:{}", s.dir.join("bin").display(), std::env::var("PATH").unwrap_or_default());
    Command::new("bash")
        .arg(repo.join("scripts/guide-video.sh"))
        .env("PATH", path)
        .env("HOME", s.dir.join("home"))
        .env("SHALE", &s.shale)
        .env("SHALE_REGEN_DISPLAY", "host")
        .env("SHALE_REVIEW_DIR", s.dir.join("review"))
        .env("FAKE_LOG", s.dir.join("log"))
        .env("FAKE_MODE", "pass")
        .output()
        .unwrap()
}

// spec: DEV-159
#[test]
fn dev_159_overlay_keys_adds_the_option_and_the_manifest_field_and_any_other_value_is_refused() {
    let s = Setup::new("overlay");
    let out = run_with_recipe(&s, "[plain]\nsteps = wait:1\n\n[keys]\nsteps = wait:1\noverlay = keys\n");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let takes = stdout_lines(&out);
    assert_eq!(takes.len(), 2, "{takes:?}");
    let log = s.log();
    let runs: Vec<&str> = log.lines().filter(|l| l.starts_with("args ")).collect();
    assert!(!runs[0].contains("--overlay"), "{}", runs[0]);
    assert!(runs[1].contains("--overlay keys"), "{}", runs[1]);
    let manifest = |take: &str| -> serde_json::Value { serde_json::from_str(&std::fs::read_to_string(Path::new(take).join("manifest.json")).unwrap()).unwrap() };
    assert!(manifest(&takes[0]).get("overlay").is_none());
    assert_eq!(manifest(&takes[1])["overlay"], "keys");

    // any other value: an error of the recipe, and no take at all
    let s = Setup::new("overlay-bad");
    let out = run_with_recipe(&s, "[plain]\nsteps = wait:1\n\n[bad]\nsteps = wait:1\noverlay = mouse\n");
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("guide-video: [bad]: overlay = mouse is not known"), "{err}");
    assert!(stdout_lines(&out).is_empty() && s.log().is_empty() && std::fs::read_dir(s.dir.join("review")).map_or(true, |mut d| d.next().is_none()), "no take is made");
}

/// A repository tree for `promote-video.sh`: its own copy of the script, a clips file, a recipe and a guide note.
fn promote_setup(tag: &str) -> (TestDir, PathBuf) {
    let dir = TestDir::new(&format!("promote-video-{tag}"));
    let repo = dir.join("repo");
    for d in ["scripts", "docs/screenshots", "docs/userguide/z_media/clips"] {
        std::fs::create_dir_all(repo.join(d)).unwrap();
    }
    std::fs::copy(root().join("scripts/promote-video.sh"), repo.join("scripts/promote-video.sh")).unwrap();
    std::fs::write(repo.join("docs/screenshots/clips.conf"), "# clips\n\n[old-clip]\nsize = 1280x720\nsteps = wait:1\nnote = Editor\n").unwrap();
    std::fs::write(
        repo.join("docs/screenshots/videos.conf"),
        "[calm]\ntitle = Calm\nfeature = F\nspec = DEV-140\nsize = 1280x720\nview = open:Welcome.md\nsteps = pace:step=18|say:Hi|type:abc\nlimit = 120\n\n[other]\nsize = 1280x720\nsteps = wait:9\n",
    )
    .unwrap();
    std::fs::write(repo.join("docs/userguide/Editor.md"), "# Editor\n").unwrap();
    (dir, repo)
}

/// A take of `bytes` bytes of the recipe `name` at `size`.
fn make_take(dir: &TestDir, bytes: usize, name: &str, size: &str) -> PathBuf {
    let take = dir.join("take");
    std::fs::create_dir_all(&take).unwrap();
    std::fs::write(take.join("video.webm"), vec![7u8; bytes]).unwrap();
    std::fs::write(take.join("manifest.json"), format!("{{\"version\":1,\"name\":\"{name}\",\"title\":\"T\",\"feature\":\"F\",\"spec\":[],\"commit\":\"abc\",\"build\":\"def\",\"size\":\"{size}\",\"frames\":9,\"video_sha256\":\"0\"}}\n"))
        .unwrap();
    take
}

fn promote(repo: &Path, take: &Path, clip: &str, note: &str) -> Output {
    Command::new("bash").arg(repo.join("scripts/promote-video.sh")).arg(take).arg(clip).arg(note).output().expect("bash runs")
}

// spec: DEV-146
#[test]
fn dev_146_a_promoted_take_is_a_clip_of_the_guide_with_its_recipe_and_note_in_clips_conf() {
    let (dir, repo) = promote_setup("ok");
    let take = make_take(&dir, 4000, "calm", "1280x720");
    let out = promote(&repo, &take, "calm-clip", "Editor");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read(repo.join("docs/userguide/z_media/clips/calm-clip.webm")).unwrap().len(), 4000);
    let conf = std::fs::read_to_string(repo.join("docs/screenshots/clips.conf")).unwrap();
    let section = conf.split("[calm-clip]\n").nth(1).unwrap_or_else(|| panic!("{conf}"));
    assert_eq!(section, "size = 1280x720\nview = open:Welcome.md\nsteps = pace:step=18|say:Hi|type:abc\nnote = Editor\n", "the recipe without title, feature, spec and limit, and the note");
    assert!(conf.starts_with("# clips\n\n[old-clip]"), "what was there stays");
    assert!(String::from_utf8_lossy(&out.stderr).contains("![[calm-clip.webm]]"), "it says how to embed the clip");
}

// spec: DEV-146
#[test]
fn dev_146_promotion_refuses_a_video_over_the_clip_limit_or_pixel_limit_and_changes_nothing() {
    let (dir, repo) = promote_setup("limits");
    let before = std::fs::read_to_string(repo.join("docs/screenshots/clips.conf")).unwrap();
    for (bytes, size, reason) in [(1_000_000, "1280x720", "stays below 1000000"), (999_999, "1920x1080", "at most 1280x720")] {
        let take = make_take(&dir, bytes, "calm", size);
        let out = promote(&repo, &take, "calm-clip", "Editor");
        assert_eq!(out.status.code(), Some(1), "{bytes} {size}");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("promote-video:") && err.contains(reason), "{err}");
    }
    assert!(!repo.join("docs/userguide/z_media/clips/calm-clip.webm").exists());
    assert_eq!(std::fs::read_to_string(repo.join("docs/screenshots/clips.conf")).unwrap(), before);
    // a video just under the limit passes
    let take = make_take(&dir, 999_999, "calm", "1280x720");
    assert!(promote(&repo, &take, "calm-clip", "Editor").status.success());
}

// spec: DEV-146
#[test]
fn dev_146_promotion_refuses_a_missing_note_a_bad_or_taken_name_and_a_folder_that_is_no_take() {
    let (dir, repo) = promote_setup("refuse");
    let before = std::fs::read_to_string(repo.join("docs/screenshots/clips.conf")).unwrap();
    let take = make_take(&dir, 100, "calm", "1280x720");
    let missing_note = promote(&repo, &take, "calm-clip", "No such note");
    assert!(String::from_utf8_lossy(&missing_note.stderr).contains("the guide note No such note does not exist"), "{}", String::from_utf8_lossy(&missing_note.stderr));
    let bad_name = promote(&repo, &take, "../evil", "Editor");
    assert!(String::from_utf8_lossy(&bad_name.stderr).contains("is not valid"));
    let taken = promote(&repo, &take, "old-clip", "Editor");
    assert!(String::from_utf8_lossy(&taken.stderr).contains("exists already"));
    let other = TestDir::new("promote-video-unknown");
    let unknown_recipe = make_take(&other, 100, "gone", "1280x720");
    let gone = promote(&repo, &unknown_recipe, "gone-clip", "Editor");
    assert!(String::from_utf8_lossy(&gone.stderr).contains("not in docs/screenshots/videos.conf"));
    let not_a_take = dir.join("empty");
    std::fs::create_dir_all(&not_a_take).unwrap();
    let none = promote(&repo, &not_a_take, "x-clip", "Editor");
    assert!(String::from_utf8_lossy(&none.stderr).contains("has no video.webm"));
    for out in [missing_note, bad_name, taken, gone, none] {
        assert_eq!(out.status.code(), Some(1));
    }
    assert_eq!(std::fs::read_to_string(repo.join("docs/screenshots/clips.conf")).unwrap(), before);
    assert_eq!(std::fs::read_dir(repo.join("docs/userguide/z_media/clips")).unwrap().count(), 0);
}
