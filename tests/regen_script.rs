//! `docs/screenshots/regen.sh` refuses a `shale` binary that is older than the sources (BUILD-019,
//! #85). Linux only: the script is bash and uses `find -newer` and `xvfb-run`.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};
use test_dir::TestDir;

/// A stand-in for the program with this modification time.
fn fake_shale(tag: &str, modified: SystemTime) -> (TestDir, PathBuf) {
    let dir = TestDir::new(&format!("regen-{tag}"));
    let path = dir.join("shale");
    std::fs::write(&path, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(modified).unwrap();
    (dir, path)
}

fn regen(shale: &Path, args: &[&str]) -> Output {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    Command::new("bash").arg(root.join("docs/screenshots/regen.sh")).args(args).env("SHALE", shale).env("SHALE_REGEN_DISPLAY", "host").output().expect("bash runs")
}

// spec: BUILD-019
#[test]
fn build_019_regen_refuses_a_binary_that_is_older_than_the_sources() {
    let (_old_dir, old) = fake_shale("old", SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000));
    let run = regen(&old, &["no-such-recipe"]);
    let err = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{err}");
    assert!(err.contains("is older than") && err.contains("build it again"), "{err}");
}

// spec: BUILD-019
#[test]
fn build_019_regen_accepts_a_binary_that_is_newer_than_the_sources() {
    let (_new_dir, new) = fake_shale("new", SystemTime::now() + Duration::from_secs(3600));
    let run = regen(&new, &["no-such-recipe"]);
    let err = String::from_utf8_lossy(&run.stderr);
    assert!(!err.contains("is older than"), "{err}");
    assert!(err.contains("no recipe named no-such-recipe"), "it got past the check of the age: {err}");
}

/// Whether `ffmpeg` can encode WebP; a test that needs it says so when it skips.
fn have_webp_encoder() -> bool {
    let ok = Command::new("ffmpeg").args(["-hide_banner", "-encoders"]).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("libwebp"));
    if !ok {
        eprintln!("skipping: ffmpeg with libwebp is not installed");
    }
    ok
}

/// The picture of the encode tests: 64 x 48 pixels, a gradient and, for `alpha`, a transparent corner.
fn test_picture(alpha: bool) -> image::RgbaImage {
    image::RgbaImage::from_fn(64, 48, |x, y| image::Rgba([(x * 4) as u8, (y * 5) as u8, ((x + y) * 2) as u8, if alpha && x < 8 && y < 8 { 0 } else { 255 }]))
}

// spec: DEV-007
#[test]
fn dev_007_encode_makes_a_lossless_webp_with_the_same_pixels_and_the_same_bytes_every_time() {
    if !have_webp_encoder() {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = TestDir::new("regen-encode");
    let mut first_bytes = Vec::new();
    for round in 0..2 {
        for (name, alpha) in [("opaque", false), ("clear", true)] {
            let png = dir.join(format!("{name}.png"));
            test_picture(alpha).save(&png).unwrap();
            let run = Command::new("bash").arg(root.join("docs/screenshots/regen.sh")).arg("--encode").arg(&png).output().expect("bash runs");
            let err = String::from_utf8_lossy(&run.stderr);
            assert!(run.status.success(), "{err}");
            assert!(!png.exists(), "the PNG is removed after the pixel check");
            let webp = dir.join(format!("{name}.webp"));
            let bytes = std::fs::read(&webp).unwrap();
            assert!(bytes.windows(4).any(|w| w == b"VP8L") && !bytes.windows(4).any(|w| w == b"VP8 "), "{name} is lossless");
            let got = image::open(&webp).unwrap().to_rgba8();
            for (g, w) in got.pixels().zip(test_picture(alpha).pixels()) {
                assert!(g.0[3] == w.0[3] && (g.0[3] == 0 || g.0 == w.0), "{name}: pixels differ: {g:?} vs {w:?}");
            }
            if round == 0 {
                first_bytes.push(bytes);
            } else {
                assert_eq!(first_bytes[usize::from(alpha)], bytes, "{name}: two runs give the same bytes");
            }
        }
    }
}

// spec: DEV-007
#[test]
fn dev_007_a_missing_webp_encoder_is_said_in_words_before_any_picture_is_made() {
    use std::os::unix::fs::PermissionsExt;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = TestDir::new("regen-no-webp");
    // an ffmpeg that knows no encoder, found before the real one
    let fake = dir.join("ffmpeg");
    std::fs::write(&fake, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap_or_default());
    let (_d, shale) = fake_shale("no-webp", SystemTime::now() + Duration::from_secs(3600));
    let run = Command::new("bash").arg(root.join("docs/screenshots/regen.sh")).arg("editor").env("SHALE", &shale).env("SHALE_REGEN_DISPLAY", "host").env("PATH", path).output().expect("bash runs");
    let err = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "{err}");
    assert!(err.contains("ffmpeg with libwebp is missing"), "{err}");
}

// spec: DEV-007
#[test]
fn dev_007_every_recipe_that_is_named_gives_its_picture_even_when_a_program_reads_its_input() {
    use std::os::unix::fs::PermissionsExt;
    if !have_webp_encoder() {
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (dir, shale) = fake_shale("names", SystemTime::now() + Duration::from_secs(3600));
    test_picture(false).save(dir.join("made.png")).unwrap();
    // `shale --screenshot <file> ...`, which reads its input to the end as ffmpeg does
    std::fs::write(&shale, format!("#!/bin/sh\ncat >/dev/null\ncp '{}' \"$2\"\n", dir.join("made.png").display())).unwrap();
    std::fs::set_permissions(&shale, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::File::options().write(true).open(&shale).unwrap().set_modified(SystemTime::now() + Duration::from_secs(3600)).unwrap();
    let out = dir.join("pictures");
    let names = ["keybindings", "keymap-linux-none", "keymap-linux-ctrl-shift"];
    let run = Command::new("bash").arg(root.join("docs/screenshots/regen.sh")).args(names).env("SHALE", &shale).env("SHALE_REGEN_DISPLAY", "host").env("OUT", &out).output().expect("bash runs");
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    for name in names {
        assert!(out.join(format!("{name}.webp")).is_file(), "{name} was left out: {}", String::from_utf8_lossy(&run.stdout));
    }
}
