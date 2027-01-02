//! `shale --native-host` (CLIP-001, CLIP-002, CLIP-007, CLIP-008): the real program as a browser starts it, with
//! no window, no vault and no running Shale. The folders of the user are redirected to a temporary one, which
//! the program finds through the XDG variables (so these tests are for Linux and macOS, where HOME decides).

#![cfg(unix)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use test_dir::TestDir;

/// The fixed IDs of the extension (src/clip/host.rs, extension/manifest.json).
const CHROMIUM_ID: &str = "gnledefjkhlpbppbhegggahkpcmopolp";
const FIREFOX_ID: &str = "web-clipper@shale.rabalyn.de";

const CLIP: &str = r#"{"version":1,"scope":"page","url":"https://example.org/a#top","title":"A","html":"<p>x</p>"}"#;

fn data_dir(home: &Path) -> std::path::PathBuf {
    // `dirs` on Linux reads XDG_DATA_HOME; on macOS it is below HOME
    if cfg!(target_os = "macos") {
        home.join("home/Library/Application Support/shale")
    } else {
        home.join("data/shale")
    }
}

/// Start the program with `args` as a browser would, feed it `input` and wait for its end.
fn start(home: &Path, args: &[&str], input: &[u8]) -> Output {
    // the program's private temp folders go into the test's own folder, not the run's (DEV-055)
    std::fs::create_dir_all(home.join("tmp")).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_shale"))
        .args(args)
        // no display at all: a run that tried to open a window would fail
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_STATE_HOME", home.join("state"))
        // the host tells a running Shale of a new clip: with this set it would ask the socket of the person's own (CLI-015)
        .env_remove("XDG_RUNTIME_DIR")
        .env("HOME", home.join("home"))
        .env("TMPDIR", home.join("tmp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // (a caller that is refused is answered at once: the program can be gone before the input is written)
    if let Err(e) = child.stdin.take().unwrap().write_all(input) {
        assert_eq!(e.kind(), std::io::ErrorKind::BrokenPipe, "{e}");
    }
    child.wait_with_output().unwrap()
}

fn framed(body: &str) -> Vec<u8> {
    let mut out = (body.len() as u32).to_ne_bytes().to_vec();
    out.extend_from_slice(body.as_bytes());
    out
}

/// The JSON of the one reply on standard output.
fn reply(out: &Output) -> serde_json::Value {
    let length = u32::from_ne_bytes(out.stdout[..4].try_into().unwrap()) as usize;
    assert_eq!(out.stdout.len(), 4 + length, "one reply and nothing else on stdout: {}", String::from_utf8_lossy(&out.stdout));
    serde_json::from_slice(&out.stdout[4..]).unwrap()
}

fn spooled(home: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(data_dir(home).join("clips")).map(|d| d.map(|e| e.unwrap().path()).collect()).unwrap_or_default()
}

// spec: CLIP-001, CLIP-008
#[test]
fn clip_001_a_chromium_start_writes_the_clip_into_the_spool_and_needs_no_shale() {
    let home = TestDir::new("native-host-chromium");
    let origin = format!("chrome-extension://{CHROMIUM_ID}/");
    let out = start(&home, &[&origin], &framed(CLIP));
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(reply(&out)["ok"], true);
    let files = spooled(&home);
    assert_eq!(files.len(), 1);
    assert_eq!(std::fs::read_to_string(&files[0]).unwrap(), CLIP);
    // nothing of a running Shale: no instance lock, no socket, no settings file, no window
    let entries: Vec<String> = std::fs::read_dir(data_dir(&home)).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(entries, ["clips"]);
    assert!(!home.join("config").exists());
    assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
}

// spec: CLIP-001, CLIP-002
#[test]
fn clip_001_a_firefox_start_and_the_flag_do_the_same() {
    let home = TestDir::new("native-host-firefox");
    let manifest = home.join("shale_clipper.json");
    let out = start(&home, &[manifest.to_str().unwrap(), FIREFOX_ID], &framed(CLIP));
    assert_eq!((out.status.code(), reply(&out)["ok"].clone()), (Some(0), serde_json::Value::Bool(true)), "{}", String::from_utf8_lossy(&out.stderr));
    // started by a wrapper that puts the flag in front of the browser's own arguments
    let origin = format!("chrome-extension://{CHROMIUM_ID}/");
    let out = start(&home, &["--native-host", &origin, "--parent-window=1234"], &framed(r#"{"version":1,"type":"hello"}"#));
    let hello = reply(&out);
    assert_eq!((out.status.code(), hello["ok"].clone(), hello["target"].is_null(), hello["vaults"].clone()), (Some(0), serde_json::Value::Bool(true), true, serde_json::json!([])), "{hello}");
    assert_eq!(spooled(&home).len(), 1, "a hello writes no file");
}

// spec: CLIP-002
#[test]
fn clip_002_another_or_a_missing_caller_gets_ok_false_and_writes_nothing() {
    let home = TestDir::new("native-host-caller");
    let other = "chrome-extension://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb/";
    // with the flag in front, whatever follows is the browser's own: none, another extension's, or nonsense
    for args in [&["--native-host"][..], &["--native-host", other], &["--native-host", "something"], &["--native-host", "x.json", "other@example.org"]] {
        let out = start(&home, args, &framed(CLIP));
        assert_eq!((out.status.code(), reply(&out)["ok"].clone()), (Some(0), serde_json::Value::Bool(false)), "{args:?}");
    }
    // a browser's start for another extension is a host start too, and is refused
    let out = start(&home, &[other], &framed(CLIP));
    assert_eq!((out.status.code(), reply(&out)["ok"].clone()), (Some(0), serde_json::Value::Bool(false)));
    assert!(spooled(&home).is_empty());
    assert!(!data_dir(&home).exists(), "not even the data folder is made");
}

// spec: CLIP-003
#[test]
fn clip_003_a_message_that_is_not_a_clip_is_answered_with_ok_false_and_the_program_ends() {
    let home = TestDir::new("native-host-bad");
    let origin = format!("chrome-extension://{CHROMIUM_ID}/");
    let out = start(&home, &[&origin], &framed("nonsense"));
    assert_eq!((out.status.code(), reply(&out)["ok"].clone()), (Some(0), serde_json::Value::Bool(false)));
    // a length over the limit, and no body at all
    let out = start(&home, &[&origin], &(70u32 * 1024 * 1024).to_ne_bytes());
    assert_eq!((out.status.code(), reply(&out)["error"].clone()), (Some(0), serde_json::json!("message too large")));
    // nobody sent anything
    let out = start(&home, &[&origin], &[]);
    assert_eq!((out.status.code(), out.stdout.len()), (Some(1), 0));
    assert!(spooled(&home).is_empty());
}
