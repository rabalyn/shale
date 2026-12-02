use super::*;
use crate::mermaid::theme::Colors;
use crate::program::Why;
use std::process::Command;

/// The variable that tells the test child of this file what to be.
const CHILD: &str = "SHALE_MERMAID_TEST_CHILD";

/// A child of the test program itself, running only `child` below as `mode` (portable: no `sleep`, no `cat`).
fn spawn_child(mode: &str) -> Child {
    let exe = std::env::current_exe().expect("the test program");
    let mut cmd: Command = program::unconfined(exe, Why::TestOnly);
    cmd.args(["--exact", "mermaid::run::tests::child", "--nocapture"]).env(CHILD, mode).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    program::spawn(&mut cmd).expect("the child starts")
}

/// Not a test of its own: the body of the children above. Without the variable it does nothing.
#[test]
fn child() {
    match std::env::var(CHILD).as_deref() {
        Ok("sleep") => std::thread::sleep(Duration::from_secs(60)),
        Ok("echo") => {
            let mut input = String::new();
            std::io::stdin().read_to_string(&mut input).unwrap();
            println!("echo:{input}");
        }
        Ok("flood") => {
            let line = "x".repeat(1000);
            for _ in 0..4000 {
                println!("{line}");
            }
        }
        _ => {}
    }
}

// spec: MERM-019
#[test]
fn merm_019_a_helper_that_runs_past_the_limit_is_killed_and_the_wait_ends_at_the_limit() {
    let start = Instant::now();
    let r = collect(spawn_child("sleep"), b"{}".to_vec(), MAX_ANSWER, Duration::from_millis(400));
    assert_eq!(r, Err(Failure::TimedOut));
    assert!(start.elapsed() < Duration::from_secs(20), "the child was killed, not waited for: {:?}", start.elapsed());
    assert!(Failure::TimedOut.reason().contains("2 seconds"), "{}", Failure::TimedOut.reason());
}

// spec: MERM-019
#[test]
fn merm_019_the_request_goes_in_and_the_answer_comes_out() {
    let out = collect(spawn_child("echo"), b"hello helper".to_vec(), MAX_ANSWER, Duration::from_secs(60)).expect("answered");
    assert!(String::from_utf8_lossy(&out).contains("echo:hello helper"), "{}", String::from_utf8_lossy(&out));
}

// spec: MERM-019
#[test]
fn merm_019_an_answer_over_the_size_limit_is_refused() {
    assert_eq!(collect(spawn_child("flood"), Vec::new(), 1000, Duration::from_secs(60)), Err(Failure::TooBig));
}

// spec: MERM-019
#[test]
fn merm_019_a_helper_that_ends_in_error_is_a_failure_with_its_status() {
    // without a mode the child is a test that passes; run as the helper, it is refused by the test harness (status 1)
    let exe = std::env::current_exe().unwrap();
    let mut cmd = program::unconfined(exe, Why::TestOnly);
    cmd.arg("--no-such-option").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let r = collect(program::spawn(&mut cmd).unwrap(), Vec::new(), MAX_ANSWER, Duration::from_secs(60));
    assert!(matches!(&r, Err(Failure::Broken(why)) if why.contains("ended")), "{r:?}");
}

// spec: MERM-019
#[test]
fn merm_019_a_helper_that_cannot_start_and_a_text_that_is_too_long_are_lines_under_the_code_block() {
    let dir = test_dir::TestDir::new("mermaid-run-nostart");
    let req = Request { text: "flowchart TD\nA-->B".to_string(), colors: Colors::light() };
    let Response::Failed(why) = run(&dir.path().join("no-such-shale"), &req, dir.path(), TIMEOUT) else { panic!("failed") };
    assert!(why.contains("did not start"), "{why}");
    let long = Request { text: "x".repeat(limits::MAX_TEXT_BYTES + 1), colors: Colors::light() };
    let Response::Failed(why) = run(&dir.path().join("no-such-shale"), &long, dir.path(), TIMEOUT) else { panic!("failed") };
    assert!(why.contains("KiB"), "the limit is checked before the helper is started: {why}");
}

// spec: MERM-019
#[test]
fn merm_019_a_helper_that_does_not_answer_with_json_is_a_failure() {
    let dir = test_dir::TestDir::new("mermaid-run-nonsense");
    let req = Request { text: "flowchart TD\nA-->B".to_string(), colors: Colors::light() };
    // the test program as the helper: it does not know the argument and ends with an error
    let Response::Failed(why) = run(&std::env::current_exe().unwrap(), &req, dir.path(), Duration::from_secs(60)) else { panic!("failed") };
    assert!(why.contains("could not be drawn"), "{why}");
}

// spec: MERM-021
#[test]
fn merm_021_the_helper_gets_the_cache_folder_of_shale_in_place_of_the_hidden_one() {
    let dir = test_dir::TestDir::new("mermaid-run-cache");
    let mut cmd = program::unconfined("x", Why::TestOnly);
    fonts::set_cache_home(&mut cmd, dir.path());
    let env: Vec<_> = cmd.get_envs().collect();
    assert!(env.iter().any(|(k, v)| *k == "XDG_CACHE_HOME" && *v == Some(dir.path().as_os_str())), "{env:?}");
}
