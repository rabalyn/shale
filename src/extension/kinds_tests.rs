//! EXT-455 (#1599): what each add-on sends is accepted by the host in the kind it is sent in. The kinds are one table of the protocol
//! (`shale_source_protocol::FROM_ADDON`): here the host's check is held against it, and so are the sends in the add-ons' own sources.

use super::check::{check, Checked};
use serde_json::json;
use shale_source_protocol::framing::Message;
use shale_source_protocol::{kind_from_addon, Kind, FROM_ADDON};
use std::collections::HashSet;
use std::path::Path;

// spec: EXT-455
#[test]
fn ext_455_the_host_accepts_every_method_of_the_table_in_its_kind_and_no_other_way() {
    let accounts = HashSet::new();
    for sent in FROM_ADDON {
        let request = check(Message::request(1, sent.method, json!({})), &accounts);
        let notification = check(Message::notification(sent.method, json!({})), &accounts);
        // (the params are empty: a refusal of them is no refusal of the method)
        let unknown = |r: &Result<Checked, _>| matches!(r, Err(shale_source_protocol::validate::ValidationError { field, .. }) if field == "method");
        let (right, wrong) = match sent.kind {
            Kind::Request => (request, notification),
            Kind::Notification => (notification, request),
        };
        assert!(!unknown(&right), "{}: the host does not take it as the {:?} the table says", sent.method, sent.kind);
        assert!(unknown(&wrong), "{}: the host takes it as the other kind too", sent.method);
    }
}

/// Every send of a method named by its constant in `text`: the constant and the kind it is sent in. The method is the first or the second argument.
fn sends(text: &str) -> Vec<(String, Kind)> {
    let mut found = Vec::new();
    for (call, kind) in [(".notify(", Kind::Notification), (".request(", Kind::Request), (".call(", Kind::Request), ("request_with(", Kind::Request), ("request_async(", Kind::Request), ("request_now(", Kind::Request)] {
        for (at, _) in text.match_indices(call) {
            let constant = text[at + call.len()..].split(',').take(2).find_map(|argument| {
                let name = argument.trim().rsplit("::").next().unwrap_or("").trim_end_matches(')');
                FROM_ADDON.iter().any(|s| s.constant == name).then(|| name.to_string())
            });
            found.extend(constant.map(|c| (c, kind)));
        }
    }
    found
}

fn sources(folder: &Path, into: &mut Vec<String>) {
    for entry in std::fs::read_dir(folder).expect("a source folder").flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            sources(&path, into);
        } else if name.ends_with(".rs") && !name.ends_with("_tests.rs") && name != "tests.rs" {
            let text = std::fs::read_to_string(&path).expect("a source file");
            into.push(text.split("\n#[cfg(test)]\nmod tests {").next().unwrap_or_default().to_string());
        }
    }
}

// spec: EXT-455, EXT-171
#[test]
fn ext_455_every_add_on_sends_each_method_in_the_kind_the_host_takes() {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("crates")).expect("the crates").flatten() {
        if !entry.file_name().to_string_lossy().starts_with("shale-addon-") {
            continue;
        }
        let mut texts = Vec::new();
        sources(&entry.path().join("src"), &mut texts);
        for text in texts {
            for (constant, kind) in sends(&text) {
                let sent = FROM_ADDON.iter().find(|s| s.constant == constant).expect("a method of the table");
                assert_eq!(kind_from_addon(sent.method), Some(kind), "{:?} sends {constant} as a {kind:?}", entry.file_name());
                found.push((entry.file_name().to_string_lossy().into_owned(), constant));
            }
        }
    }
    // the guard of the guard: the sends it is about are seen, the one of the sign-in above all
    for (addon, constant) in [("shale-addon-matrix", "ACCOUNT_SESSION"), ("shale-addon-matrix", "CHAT_UPDATE"), ("shale-addon-forge", "HTTP_REQUEST"), ("shale-addon-latex", "PROGRESS"), ("shale-addon-caldav", "CHANGES")] {
        assert!(found.iter().any(|(a, c)| a == addon && c == constant), "{addon} {constant}: {found:?}");
    }
}
