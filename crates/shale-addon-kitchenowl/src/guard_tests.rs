//! The guards of the crate (KOW-012): no HTTP client, socket, program, file or environment of its own, no login set, nothing printed,
//! and a method that changes something only in `call.rs`. The check reads the sources that are no tests, without their comments.

use std::fs;
use std::path::PathBuf;

fn sources() -> Vec<(String, String)> {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    for entry in fs::read_dir(src).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".rs") && !name.ends_with("_tests.rs") && name != "fake_server.rs" {
            let text = fs::read_to_string(entry.path()).unwrap();
            let code = text.lines().filter(|l| !l.trim_start().starts_with("//"));
            out.push((name, code.collect::<Vec<_>>().join("\n")));
        }
    }
    out
}

// spec: KOW-012
#[test]
fn kow_012_the_crate_reaches_the_server_only_through_the_host_and_only_reads() {
    let files = sources();
    assert!(files.len() >= 11, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    let banned = ["std::net", "TcpStream", "std::process", "std::fs", "std::env::var", "reqwest", "ureq", "curl", "Authorization", "println!", "eprintln!", "unsafe ", "PATCH"];
    for (name, text) in &files {
        for word in banned {
            assert!(!text.contains(word), "{name} uses {word}");
        }
        if name != "call.rs" {
            for method in ["POST", "PUT", "DELETE"] {
                assert!(!text.contains(method), "{name} uses {method}");
            }
        }
    }
}

// spec: KOW-024
#[test]
fn kow_024_the_only_writing_requests_are_the_three_forms() {
    let files = sources();
    let (_, call) = files.iter().find(|f| f.0 == "call.rs").expect("call.rs");
    for (method, path) in [("POST", "shoppinglist/{list}/add-item-by-name"), ("PUT", "shoppinglist/{list}/item/{item}"), ("DELETE", "shoppinglist/{list}/item\"")] {
        assert_eq!(call.matches(&format!("\"{method}\"")).count(), 1, "{method}");
        assert!(call.contains(path), "{path}");
    }
    assert_eq!(call.matches("shoppinglist/").count(), 3, "no other path");
    // nobody else builds a request with a body
    for (name, text) in files.iter().filter(|f| f.0 != "call.rs") {
        assert!(!text.contains("body: Some("), "{name} sends a body");
    }
}
