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
/// It reads its standard input to the end, so a script that hands it the list of the recipes would lose the recipes after it.
const FAKE_SHALE: &str = r#"#!/bin/sh
cat > /dev/null
echo "args $*" >> "$FAKE_LOG"
echo "env HOME=$HOME XDG_CONFIG_HOME=$XDG_CONFIG_HOME TZ=$TZ NOW=$SHALE_FAKE_NOW BUS=${DBUS_SESSION_BUS_ADDRESS:-none}" >> "$FAKE_LOG"
echo "prog $0 [$(ls "$(dirname "$0")" 2>/dev/null | tr '\n' ' ')]" >> "$FAKE_LOG"
cfg="$XDG_CONFIG_HOME/shale/config.toml"
echo "config keep=${SHALE_KEEP_CONFIG:-no} mode=$(stat -c %a "$cfg" 2>/dev/null || echo none) text=$(tr '\n' '~' < "$cfg" 2>/dev/null)" >> "$FAKE_LOG"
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
        // the recipes as they are, but recorded on this computer with the stand-in: the real fence would build an image and start containers
        let real = std::fs::read_to_string(root().join("docs/screenshots/videos.conf")).unwrap();
        let fenced = ["fence", "stacks", "secrets", "mount", "addons"];
        let plain: String = real.lines().filter(|l| !l.split_once('=').is_some_and(|(k, _)| fenced.contains(&k.trim()))).map(|l| format!("{l}\n")).collect();
        std::fs::write(dir.join("videos.conf"), plain).unwrap();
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
        cmd.env("SHALE_GUIDE_VIDEO_RECIPES", self.dir.join("videos.conf")).env_remove("SHALE_REVIEW_DIR").env_remove("XDG_VIDEOS_DIR");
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
fn dev_145_a_take_says_how_long_its_picture_stands_still_and_warns_above_two_seconds() {
    let s = Setup::new("still");
    let review = s.dir.join("review");
    // one stretch that ends, and one that goes on to the end of the 281 frames (9.37 s)
    let lines = |second: &str| {
        format!("#!/bin/sh\ncat >&2 <<'END'\n[freezedetect @ 0x1] lavfi.freezedetect.freeze_start: 1\n[freezedetect @ 0x1] lavfi.freezedetect.freeze_duration: 1.5\n[freezedetect @ 0x1] lavfi.freezedetect.freeze_end: 2.5\n[freezedetect @ 0x1] lavfi.freezedetect.freeze_start: {second}\nEND\n")
    };
    for (second, report, warns) in [("6.9", "standstill: 4.0 s of 9.4 s, longest 2.5 s", true), ("8.4", "standstill: 2.5 s of 9.4 s, longest 1.5 s", false)] {
        executable(&s.dir.join("bin").join("ffmpeg"), &lines(second));
        let out = s.run(&["link-completion"], &[("SHALE_REVIEW_DIR", review.to_str().unwrap())]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && err.contains(report), "{report} in {err}");
        assert_eq!(err.contains("warning: the picture stands still"), warns, "{err}");
        assert_eq!(stdout_lines(&out).len(), 1, "stdout names only the take");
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
    assert!(args.contains("--record-limit 120"), "the recipe's `limit`: {args}");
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

// ---- the fence, stacks, settings, secrets and add-ons of a recipe (DEV-222, DEV-174, #1347) ----

/// The fence script as the script calls it (`SHALE_GUIDE_VIDEO_UI_ENV`): it logs its arguments, lists the stacks, and makes the files a
/// recording run makes in the folder it was given with `--out`, where the program of the container would see `/out`.
const FAKE_UI_ENV: &str = r#"#!/bin/sh
echo "ui-env $*" >> "$FAKE_LOG"
if [ "$1" = stacks ]; then echo "mail caldav forgejo paperless zammad xwiki matrix feeds"; exit 0; fi
while [ $# -gt 0 ]; do
    case $1 in
        --out) out=$2; shift ;;
        --config) echo "fence-config $(tr '\n' '~' < "$2")" >> "$FAKE_LOG"; shift ;;
        --) shift; break ;;
    esac
    shift
done
echo "args $*" >> "$FAKE_LOG"
while [ $# -gt 0 ]; do
    case $1 in
        --record) video=$2; shift ;;
        --result) result=$2; shift ;;
        --events) events=$2; shift ;;
    esac
    shift
done
video=$out${video#/out}; result=$out${result#/out}; events=$out${events#/out}
if [ "$FAKE_MODE" = fail ]; then
    echo '{"version":1,"ok":false,"failure":"expected @A"}' > "$result"
    echo png > "${video%.webm}-failed.png"
    echo "script: step 2 failed" >&2
    exit 4
fi
echo '{"version":1,"ok":true}' > "$result"
echo '{"format":"shale-events","version":1}' > "$events"
printf 'webm bytes of the take' > "$video"
echo "record: 281 frames (9.4 s) to /out/video.webm" >&2
"#;

/// A copy of the script beside `conf` and the `fixtures` (paths below `docs/screenshots/fixtures/`, with their text), run with `args` and `envs`.
fn run_repo(s: &Setup, conf: &str, fixtures: &[(&str, &str)], args: &[&str], envs: &[(&str, &str)]) -> Output {
    let repo = s.dir.join("repo");
    for d in ["scripts", "docs/screenshots/fixtures", "src"] {
        std::fs::create_dir_all(repo.join(d)).unwrap();
    }
    std::fs::copy(root().join("scripts/guide-video.sh"), repo.join("scripts/guide-video.sh")).unwrap();
    std::fs::write(repo.join("docs/screenshots/videos.conf"), conf).unwrap();
    for (rel, text) in fixtures {
        let path = repo.join("docs/screenshots/fixtures").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let path = format!("{}:{}", s.dir.join("bin").display(), std::env::var("PATH").unwrap_or_default());
    let mut cmd = Command::new("bash");
    cmd.arg(repo.join("scripts/guide-video.sh")).args(args).env("PATH", path).env("HOME", s.dir.join("home")).env("SHALE", &s.shale).env("SHALE_REGEN_DISPLAY", "host");
    cmd.env("SHALE_REVIEW_DIR", s.dir.join("review")).env("FAKE_LOG", s.dir.join("log")).env("FAKE_MODE", "pass");
    for unset in ["SHALE_ADDONS_DIR", "SHALE_GUIDE_VIDEO_UI_ENV", "SHALE_UI_ENV_DRY_RUN"] {
        cmd.env_remove(unset);
    }
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("bash runs")
}

/// The fence script of the test: [`FAKE_UI_ENV`] in a file.
fn fake_fence(s: &Setup) -> PathBuf {
    let path = s.dir.join("fake-ui-env.sh");
    executable(&path, FAKE_UI_ENV);
    path
}

/// A folder of built add-on helpers: latex (with its manifest and a data folder), typst and one that no recipe names.
fn addons_folder(s: &Setup, ids: &[&str]) -> PathBuf {
    let dir = s.dir.join("addons");
    std::fs::create_dir_all(&dir).unwrap();
    for id in ids {
        executable(&dir.join(format!("shale-source-{id}")), "#!/bin/sh\n");
        std::fs::write(dir.join(format!("shale-source-{id}.toml")), format!("id = \"{id}\"\n")).unwrap();
    }
    std::fs::create_dir_all(dir.join("shale-source-latex.sets")).unwrap();
    std::fs::write(dir.join("shale-source-latex.sets/index.toml"), "").unwrap();
    dir
}

/// The names in the folder of the program, from a `prog` line of the stand-in: `<program> [<names>]`.
fn listing_of(prog: &str) -> std::collections::BTreeSet<&str> {
    let (_, names) = prog.split_once(" [").expect("a prog line");
    names.trim_end_matches(']').split_whitespace().collect()
}

/// What the stand-in program or fence logged, line by line, for the lines that start with `prefix `.
fn logged(s: &Setup, prefix: &str) -> Vec<String> {
    s.log().lines().filter_map(|l| l.strip_prefix(&format!("{prefix} ")).map(str::to_string)).collect()
}

const FENCED: &str = "[fenced]\ntitle = T\nfeature = F\nspec = DEV-222\nsize = 1280x720\nfence = yes\nstacks = mail caldav\nlimit = 90\noverlay = keys\nvault = fixtures/v\nview = open:A.md\nenv = SHALE_FAKE_NOW=2026-11-16T08:30:00 FIX={fixtures}/x PATH={fixtures}/bin:/usr/bin:/bin\nsteps = pace:step=1|open:{fixtures}/f.txt|wait:1\n";

/// The recipe `[name]` with the keys every review recipe has, and `extra` lines.
fn recipe(name: &str, extra: &str) -> String {
    format!("[{name}]\ntitle = T\nfeature = F\nspec = DEV-222\nsteps = wait:1\n{extra}\n")
}

// spec: DEV-222
#[test]
fn dev_222_a_fenced_recipe_is_recorded_through_the_fence_with_the_paths_inside_and_gives_the_same_take() {
    let s = Setup::new("fence-take");
    let fence = fake_fence(&s);
    let fixtures = [("v/A.md", "# A\n"), ("f.txt", "x")];
    let out = run_repo(&s, FENCED, &fixtures, &[], &[("SHALE_GUIDE_VIDEO_UI_ENV", fence.to_str().unwrap())]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    let take = PathBuf::from(stdout_lines(&out).remove(0));
    for f in ["video.webm", "events.jsonl", "result.json", "run.log", "manifest.json"] {
        assert!(take.join(f).is_file(), "{f} is in the take");
    }
    let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(take.join("manifest.json")).unwrap()).unwrap();
    assert_eq!((manifest["frames"].as_u64(), manifest["overlay"].as_str(), manifest["size"].as_str()), (Some(281), Some("keys"), Some("1280x720")));
    // the same arguments of the program as outside, with the paths of the container
    assert_eq!(
        logged(&s, "args"),
        ["--record /out/video.webm --size 1280x720 --result /out/result.json --events /out/events.jsonl --events-content --view open:A.md --keys pace:step=1|open:/fixtures/f.txt|wait:1 --record-limit 90 --overlay keys --vault /vault"]
    );
    let fence_line = logged(&s, "ui-env").into_iter().find(|l| l.starts_with("run ")).expect("the run");
    let words: Vec<&str> = fence_line.split(' ').collect();
    let after = |flag: &str| words.iter().position(|w| *w == flag).map(|i| words[i + 1]).unwrap_or_else(|| panic!("{flag} in {fence_line}"));
    assert_eq!(after("--out"), take.to_str().unwrap(), "only the take's folder is the output");
    assert_eq!(after("--shale"), s.shale.to_str().unwrap());
    assert!(fence_line.contains("--stacks mail caldav"), "{fence_line}");
    assert!(fence_line.contains("--env FIX=/fixtures/x") && fence_line.contains("--env PATH=/fixtures/bin:/usr/bin:/bin:/usr/local/bin"), "{fence_line}");
    assert!(fence_line.contains("--env SHALE_FAKE_NOW=2026-11-16T08:30:00") && fence_line.contains("--env TZ=UTC"), "{fence_line}");
    assert!(words.iter().any(|w| w.ends_with(":/fixtures")), "the copy of the fixtures is mounted: {fence_line}");
    // the vault is a copy outside the repository, never the fixture itself
    let vault = after("--vault");
    assert!(vault.ends_with("/v") && !Path::new(vault).starts_with(s.dir.join("repo")), "{vault}");
    assert!(logged(&s, "prog").is_empty(), "the program of this computer did not run: {}", s.log());
}

// spec: DEV-222
#[test]
fn dev_222_a_fenced_take_that_fails_keeps_what_a_failed_take_keeps() {
    let s = Setup::new("fence-fail");
    let fence = fake_fence(&s);
    let fixtures = [("v/A.md", "# A\n"), ("f.txt", "x")];
    let out = run_repo(&s, FENCED, &fixtures, &[], &[("SHALE_GUIDE_VIDEO_UI_ENV", fence.to_str().unwrap()), ("FAKE_MODE", "fail")]);
    assert_eq!(out.status.code(), Some(1));
    let take = PathBuf::from(stdout_lines(&out).remove(0));
    for kept in ["result.json", "run.log", "video-failed.png"] {
        assert!(take.join(kept).is_file(), "{kept}");
    }
    assert!(!take.join("video.webm").exists() && !take.join("manifest.json").exists());
    assert!(String::from_utf8_lossy(&out.stderr).contains("fenced FAILED"), "{}", String::from_utf8_lossy(&out.stderr));
}

// spec: DEV-222
#[test]
fn dev_222_the_real_fence_script_gets_the_stack_config_and_secrets_and_the_secret_is_on_no_command_line() {
    let s = Setup::new("fence-dry");
    let conf = recipe("mailer", "stacks = paperless\nconfig = c.toml\nsecrets = s.txt");
    let secret = "pw-of-the-test-stack-4711";
    let secrets_text = format!("# test credentials of the stack only\nshale-paperless|http://localhost:18100|admin|{secret}\n");
    let fixtures: [(&str, &str); 2] = [("c.toml", "toolbar_size = 120\n"), ("s.txt", secrets_text.as_str())];
    let ui_env = root().join("tests/ui-env/ui-env.sh");
    let out = run_repo(&s, &conf, &fixtures, &[], &[("SHALE_GUIDE_VIDEO_UI_ENV", ui_env.to_str().unwrap()), ("SHALE_UI_ENV_DRY_RUN", "1")]);
    // the dry run starts nothing, so the take has no video; its log is the engine command
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
    let take = PathBuf::from(stdout_lines(&out).remove(0));
    let command = std::fs::read_to_string(take.join("run.log")).unwrap();
    let lines: Vec<&str> = command.lines().collect();
    let repo_fixtures = s.dir.join("repo").canonicalize().unwrap().join("docs/screenshots/fixtures");
    for want in [
        "shale-ui-net".to_string(),
        "UI_ENV_FORWARD=18100=paperless:8000".to_string(),
        "SHALE_KEEP_CONFIG=1".to_string(),
        format!("{}:/seed/config.toml:ro", repo_fixtures.join("c.toml").display()),
        format!("{}:/seed/secrets:ro", repo_fixtures.join("s.txt").display()),
        format!("{}:/out:rw", take.display()),
        "--read-only".to_string(),
        "/out/video.webm".to_string(),
        "--events-content".to_string(),
    ] {
        assert!(lines.contains(&want.as_str()), "{want} in {command}");
    }
    let setup = lines.iter().find(|l| l.contains("exec \"$@\"")).expect("the setup script");
    assert!(setup.contains("/usr/local/bin/seed-secrets /seed/secrets") && setup.find("seed-secrets").unwrap() < setup.find("exec \"$@\"").unwrap(), "{setup}");
    let all = format!("{command}{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!all.contains(secret), "the value is on no command line, in no log and not on the screen");
}

// spec: DEV-222
#[test]
fn dev_222_a_recipe_that_asks_for_something_that_is_not_there_is_refused_before_any_take() {
    let fixtures = [("c.toml", "x = 1\n"), ("s.txt", "a|b|c|d\n"), ("bad.txt", "# fine\n\na|b|c|d\na|b|topsecretvalue\n")];
    let cases: [(&str, &str); 9] = [
        ("fence = no", "fence = no is not known"),
        ("stacks = mail nonesuch", "nonesuch is not a known stack"),
        ("config = missing.toml", "there is no file docs/screenshots/fixtures/missing.toml"),
        ("config = ../vault/x.toml", "not a file below docs/screenshots/fixtures/"),
        ("config = /etc/passwd", "not a file below docs/screenshots/fixtures/"),
        ("secrets = s.txt", "secrets needs the fence"),
        ("secrets = bad.txt\nfence = yes", "line 4 of"),
        ("secrets = nope.txt\nfence = yes", "there is no file docs/screenshots/fixtures/nope.txt"),
        ("addons = La.Tex", "is no add-on id"),
    ];
    for (n, &(key, message)) in cases.iter().enumerate() {
        let s = Setup::new(&format!("refuse-{n}"));
        let fence = fake_fence(&s);
        let conf = format!("{}{}", recipe("good", ""), recipe("bad", key));
        let out = run_repo(&s, &conf, &fixtures, &[], &[("SHALE_GUIDE_VIDEO_UI_ENV", fence.to_str().unwrap())]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{key}: {err}");
        assert!(err.contains("[bad]") && err.contains(message), "{key}: {err}");
        assert!(!err.contains("topsecretvalue"), "a value is never printed: {err}");
        assert!(stdout_lines(&out).is_empty() && logged(&s, "args").is_empty(), "{key}: no take is made");
        assert!(std::fs::read_dir(s.dir.join("review")).map_or(true, |mut d| d.next().is_none()), "{key}: no folder of a take");
    }
    // a missing fence script is told, not a failed take
    let s = Setup::new("refuse-no-fence");
    let none = s.dir.join("none.sh");
    let out = run_repo(&s, &recipe("a", "fence = yes"), &fixtures, &[], &[("SHALE_GUIDE_VIDEO_UI_ENV", none.to_str().unwrap())]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("the fence script") && stdout_lines(&out).is_empty());
}

// spec: DEV-222
#[test]
fn dev_222_a_recipe_without_the_new_keys_is_recorded_as_before_and_a_config_is_the_profiles_settings_file() {
    let s = Setup::new("plain-host");
    let fence = fake_fence(&s);
    let out = run_repo(&s, &recipe("plain", ""), &[], &[], &[("SHALE_GUIDE_VIDEO_UI_ENV", fence.to_str().unwrap())]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let take = stdout_lines(&out).remove(0);
    assert_eq!(logged(&s, "args"), [format!("--record {take}/video.webm --size 1920x1080 --result {take}/result.json --events {take}/events.jsonl --events-content --keys wait:1")]);
    assert!(logged(&s, "ui-env").is_empty(), "the fence is not asked: {}", s.log());
    assert_eq!(logged(&s, "config"), ["keep=no mode=none text="], "no settings file, as before");
    let prog = &logged(&s, "prog")[0];
    assert!(prog.starts_with(&format!("{} [", s.shale.display())), "the program is the one of SHALE: {prog}");
    // a `config` is the settings file of the fresh profile, owner-only, and the run keeps it
    let s = Setup::new("config-host");
    let settings = "[keybindings]\n\"capture.open\" = [\"Ctrl+Alt+C\"]\n";
    let out = run_repo(&s, &recipe("c", "config = k.toml"), &[("k.toml", settings)], &[], &[]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(logged(&s, "config"), ["keep=1 mode=600 text=[keybindings]~\"capture.open\" = [\"Ctrl+Alt+C\"]~"]);
}

// spec: DEV-145, DEV-222
#[test]
fn dev_222_every_recipe_is_recorded_when_the_program_reads_its_standard_input() {
    let s = Setup::new("all-recipes");
    let fence = fake_fence(&s);
    let conf = format!("{}{}{}", recipe("one", ""), recipe("two", "fence = yes"), recipe("three", ""));
    let out = run_repo(&s, &conf, &[], &[], &[("SHALE_GUIDE_VIDEO_UI_ENV", fence.to_str().unwrap())]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(stdout_lines(&out).len(), 3, "{}", String::from_utf8_lossy(&out.stderr));
}

// spec: DEV-174
#[test]
fn dev_174_a_take_on_this_computer_runs_a_program_folder_with_exactly_the_named_add_ons_and_switches_them_on() {
    let s = Setup::new("addons-host");
    let helpers = addons_folder(&s, &["latex", "typst", "other"]);
    let envs = [("SHALE_ADDONS_DIR", helpers.to_str().unwrap())];
    let out = run_repo(&s, &recipe("a", "addons = latex typst\nconfig = k.toml"), &[("k.toml", "theme = 1\n")], &[], &envs);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let prog = logged(&s, "prog").remove(0);
    let path = prog.split_once(" [").unwrap().0;
    assert!(path.ends_with("/program-a/shale"), "{path}");
    let found = listing_of(&prog);
    let want = std::collections::BTreeSet::from(["shale", "shale-source-latex", "shale-source-latex.toml", "shale-source-latex.sets", "shale-source-typst", "shale-source-typst.toml"]);
    assert_eq!(found, want, "the program and exactly the named add-ons, with their manifests and data folders");
    assert!(!Path::new(path).exists(), "the folder is gone after the take");
    // a script run does not switch on what ships switched on: the list is written, in front of the recipe's own settings
    assert_eq!(logged(&s, "config"), ["keep=1 mode=600 text=enabled_addons = [\"latex\", \"typst\"]~theme = 1~"]);
    // without SHALE_ADDONS_DIR the helpers are those beside the program
    let s = Setup::new("addons-beside");
    for id in ["latex", "typst"] {
        executable(&s.dir.join(format!("shale-source-{id}")), "#!/bin/sh\n");
        std::fs::write(s.dir.join(format!("shale-source-{id}.toml")), "").unwrap();
    }
    let out = run_repo(&s, &recipe("a", "addons = typst"), &[], &[], &[]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let prog = logged(&s, "prog").remove(0);
    assert_eq!(listing_of(&prog), std::collections::BTreeSet::from(["shale", "shale-source-typst", "shale-source-typst.toml"]), "{prog}");
}

// spec: DEV-174
#[test]
fn dev_174_a_missing_helper_names_the_package_and_a_config_with_its_own_list_is_refused_before_any_take() {
    let s = Setup::new("addons-missing");
    let helpers = addons_folder(&s, &["latex"]);
    let envs = [("SHALE_ADDONS_DIR", helpers.to_str().unwrap())];
    let out = run_repo(&s, &recipe("a", "addons = latex typst"), &[], &[], &envs);
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("[a]") && err.contains("cargo build -p shale-addon-typst") && !err.contains("shale-addon-latex"), "{err}");
    assert!(stdout_lines(&out).is_empty() && s.log().is_empty(), "no take is made");
    // a recipe that names no add-on is recorded, whatever the other ones need
    let conf = format!("{}{}", recipe("plain", ""), recipe("a", "addons = latex typst"));
    let only = run_repo(&s, &conf, &[], &["plain"], &envs);
    assert!(only.status.success(), "{}", String::from_utf8_lossy(&only.stderr));
    assert_eq!(stdout_lines(&only).len(), 1);
    // the add-ons are switched on by the key: a settings file that does it as well would name the list twice
    let out = run_repo(&s, &recipe("b", "addons = latex\nconfig = k.toml"), &[("k.toml", "theme = 1\nenabled_addons = [\"zammad\"]\n")], &[], &envs);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("names enabled_addons itself"), "{}", String::from_utf8_lossy(&out.stderr));
}

// spec: DEV-174
#[test]
fn dev_174_in_the_fence_each_named_helper_is_mounted_read_only_next_to_the_program_and_nothing_else() {
    let s = Setup::new("addons-fence");
    let fence = fake_fence(&s);
    let helpers = addons_folder(&s, &["latex", "typst", "other"]);
    let envs = [("SHALE_GUIDE_VIDEO_UI_ENV", fence.to_str().unwrap()), ("SHALE_ADDONS_DIR", helpers.to_str().unwrap())];
    let out = run_repo(&s, &recipe("a", "fence = yes\naddons = latex"), &[], &[], &envs);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let line = logged(&s, "ui-env").into_iter().find(|l| l.starts_with("run ")).unwrap();
    let mounts: Vec<&str> = line.split(" --mount ").skip(1).map(|m| m.split(' ').next().unwrap()).collect();
    let mut want: Vec<String> = ["shale-source-latex", "shale-source-latex.toml", "shale-source-latex.sets"].iter().map(|f| format!("{}/{f}:/usr/local/bin/{f}:ro", helpers.display())).collect();
    let mut have: Vec<String> = mounts.iter().map(|m| m.to_string()).collect();
    want.sort();
    have.sort();
    assert_eq!(have, want, "{line}");
    assert!(!line.contains("typst") && !line.contains("other"), "{line}");
    assert_eq!(logged(&s, "fence-config"), ["enabled_addons = [\"latex\"]~"]);
    assert!(logged(&s, "prog").is_empty(), "the program of this computer did not run");
}

// spec: DEV-222, DEV-174, DEV-146
#[test]
fn dev_222_promotion_refuses_a_recipe_that_needs_the_fence_or_add_ons() {
    let (dir, repo) = promote_setup("fence");
    let before = std::fs::read_to_string(repo.join("docs/screenshots/clips.conf")).unwrap();
    std::fs::write(repo.join("docs/screenshots/videos.conf"), "[calm]\nsize = 1280x720\nsteps = wait:1\nstacks = mail\naddons = latex\n\n[plain]\nsize = 1280x720\nsteps = wait:1\n").unwrap();
    let take = make_take(&dir, 100, "calm", "1280x720");
    let out = promote(&repo, &take, "calm-clip", "Editor");
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("[calm] uses stacks,addons") && err.contains("regen-clips.sh"), "{err}");
    assert!(!repo.join("docs/userguide/z_media/clips/calm-clip.webm").exists());
    assert_eq!(std::fs::read_to_string(repo.join("docs/screenshots/clips.conf")).unwrap(), before);
    // a recipe without them is promoted as before
    let take = make_take(&dir, 100, "plain", "1280x720");
    assert!(promote(&repo, &take, "plain-clip", "Editor").status.success());
}
