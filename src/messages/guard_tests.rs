//! Every message goes through the one function (NOTIF-180): no other code adds to the messages.

use std::path::{Path, PathBuf};

/// Where the messages may be added: the module itself, and the one function of the window.
const MAY: &[&str] = &["messages", "app/say.rs"];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

// spec: NOTIF-180
#[test]
fn notif_180_no_code_adds_a_message_past_the_one_function() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![];
    sources(&src, &mut files);
    let mut bad = vec![];
    for file in files {
        let rel = file.strip_prefix(&src).unwrap();
        if MAY.iter().any(|m| rel.starts_with(m)) {
            continue;
        }
        for (i, line) in crate::fsutil::read_to_string(&file).unwrap().lines().enumerate() {
            let direct = ["self.toasts.push(", "app.toasts.push(", "self.toasts.add(", "app.toasts.add("];
            if direct.iter().any(|d| line.contains(d)) {
                bad.push(format!("{}:{}", rel.display(), i + 1));
            }
        }
    }
    assert!(bad.is_empty(), "a message is added with ShaleApp::toast or ShaleApp::say: {bad:?}");
}
