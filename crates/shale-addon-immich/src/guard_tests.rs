//! The guards of the crate (IMM-001): no HTTP client, socket, program, file or environment of its own, no login set, nothing printed.
//! The check reads the sources that are no tests, without their comments.

use std::fs;
use std::path::PathBuf;

fn sources() -> Vec<(String, String)> {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    for entry in fs::read_dir(src).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".rs") && !name.ends_with("_tests.rs") && name != "fake_server.rs" {
            let text = fs::read_to_string(entry.path()).unwrap();
            let code = text.lines().take_while(|l| !l.trim_start().starts_with("#[cfg(test)]")).filter(|l| !l.trim_start().starts_with("//"));
            out.push((name, code.collect::<Vec<_>>().join("\n")));
        }
    }
    out
}

// spec: IMM-001
#[test]
fn imm_001_the_crate_reaches_the_server_only_through_the_host() {
    let files = sources();
    assert!(files.len() >= 10, "{:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    for (name, text) in &files {
        for banned in ["std::net", "TcpStream", "std::process", "std::fs", "std::env::var", "reqwest", "ureq", "curl", "Authorization", "println!", "eprintln!", "unsafe "] {
            assert!(!text.contains(banned), "{name} uses {banned}");
        }
    }
}
