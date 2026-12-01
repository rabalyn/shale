//! The layout helper of the Mermaid diagrams as a program (MERM-019, SEC-064): `shale --mermaid-layout` reads one
//! request on its standard input and writes one answer on its standard output, with no window, no vault and no
//! instance lock, and it keeps its font cache where the app says (MERM-021).

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn shale() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_shale"))
}

/// Run the helper with `request` on its input and `cache` as its cache home; its answer as JSON.
fn helper(request: &serde_json::Value, cache: &std::path::Path) -> serde_json::Value {
    let mut child = Command::new(shale()).arg("--mermaid-layout").env("XDG_CACHE_HOME", cache).env("HOME", cache).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("the helper starts");
    child.stdin.take().unwrap().write_all(request.to_string().as_bytes()).unwrap();
    let out = child.wait_with_output().expect("the helper ends");
    assert!(out.status.success(), "{:?}", out.status);
    serde_json::from_slice(&out.stdout).expect("an answer in JSON")
}

fn colors() -> serde_json::Value {
    let c = |r: u8, g: u8, b: u8| serde_json::json!([r, g, b, 255]);
    serde_json::json!({
        "dark": false, "background": c(255, 255, 255), "text": c(0, 0, 0), "node_fill": c(238, 241, 248), "node_border": c(123, 136, 168),
        "line": c(74, 85, 104), "cluster_fill": c(247, 247, 232), "cluster_border": c(170, 170, 51), "note_fill": c(255, 245, 173),
        "note_border": c(170, 170, 51), "label_bg": [255, 255, 255, 230]
    })
}

// spec: MERM-019
#[test]
fn merm_019_the_helper_program_answers_a_request_with_a_paint_list() {
    let dir = test_dir::TestDir::new("mermaid-helper-ok");
    let answer = helper(&serde_json::json!({"text": "flowchart LR\n  A[Start] --> B[End]\n", "colors": colors()}), dir.path());
    let list = answer.get("Drawn").expect("a diagram");
    assert!(list["width"].as_f64().unwrap() > 10.0 && !list["items"].as_array().unwrap().is_empty());
    assert!(answer.to_string().contains("Start"));
}

// spec: MERM-019, MERM-020
#[test]
fn merm_019_the_helper_program_says_why_a_diagram_is_not_drawn() {
    let dir = test_dir::TestDir::new("mermaid-helper-gap");
    let answer = helper(&serde_json::json!({"text": "flowchart TD\n  A --> B\n  B ~~~ C\n", "colors": colors()}), dir.path());
    assert!(answer["Failed"].as_str().is_some_and(|why| why.contains("~~~")), "{answer}");
    let answer = helper(&serde_json::json!("not a request"), dir.path());
    assert!(answer["Failed"].as_str().is_some_and(|why| why.contains("not readable")), "{answer}");
}

// spec: MERM-021
#[test]
fn merm_021_the_helper_keeps_its_fonts_in_the_cache_home_it_is_given_and_not_in_a_hidden_folder_of_the_home() {
    let dir = test_dir::TestDir::new("mermaid-helper-cache");
    let (cache, home) = (dir.path().join("cache"), dir.path().join("home"));
    std::fs::create_dir_all(&home).unwrap();
    let mut child = Command::new(shale()).arg("--mermaid-layout").env("XDG_CACHE_HOME", &cache).env("HOME", &home).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let request = serde_json::json!({"text": "flowchart LR\n  A[Start] --> B[End]\n", "colors": colors()});
    child.stdin.take().unwrap().write_all(request.to_string().as_bytes()).unwrap();
    assert!(child.wait().unwrap().success());
    assert!(!home.join(".cache").exists(), "nothing in the hidden cache folder of the home");
    // a machine without any font has nothing to copy; where there is one, it is in the cache home
    let copied = cache.join("mmdr").join("font-cache");
    assert!(!copied.exists() || std::fs::read_dir(copied).unwrap().count() % 2 == 0, "a font and its meta file together");
}
