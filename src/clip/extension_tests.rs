//! Tests of the browser extension's files (`extension/`, CLIP-002, CLIP-016, CLIP-030) that need no browser: the
//! manifest's permissions, the fixed IDs that the native host checks, and the one rule about the selection. The
//! behaviour of the scripts is tested in a real Chromium by `tests/ext-env/`.

use super::host::{CHROMIUM_EXTENSION_ID, FIREFOX_EXTENSION_ID};
use serde_json::Value;
use std::path::PathBuf;

fn extension_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("extension")
}

fn manifest() -> Value {
    serde_json::from_str(&std::fs::read_to_string(extension_dir().join("manifest.json")).unwrap()).unwrap()
}

fn strings(v: &Value) -> Vec<String> {
    let mut all: Vec<String> = v.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()).collect();
    all.sort();
    all
}

#[test]
fn clip_016_the_extension_is_manifest_v3_and_asks_for_exactly_four_permissions_and_all_sites_as_optional() {
    let m = manifest();
    assert_eq!(m["manifest_version"], 3);
    assert_eq!(strings(&m["permissions"]), ["activeTab", "contextMenus", "nativeMessaging", "scripting"]);
    assert_eq!(strings(&m["optional_host_permissions"]), ["<all_urls>"]);
    // no always-on script, no standing access to any site, nothing else that opens the extension up
    for key in ["content_scripts", "host_permissions", "optional_permissions", "web_accessible_resources", "externally_connectable", "devtools_page", "omnibox", "commands"] {
        assert!(m.get(key).is_none(), "the manifest must not have {key}");
    }
}

#[test]
fn clip_002_the_fixed_ids_of_the_extension_are_the_ones_the_native_host_checks() {
    let m = manifest();
    // Chromium takes the ID from the key: the SHA-256 of the DER of the public key, 16 bytes, written with a to p
    let key = crate::mail::base64_decode(m["key"].as_str().unwrap().as_bytes());
    assert!(!key.is_empty(), "the key is base64");
    let digest = crate::mail::oauth::sha256(&key);
    let id: String = digest[..16].iter().flat_map(|b| [(b >> 4), (b & 15)]).map(|n| char::from(b'a' + n)).collect();
    assert_eq!(id, CHROMIUM_EXTENSION_ID);
    assert_eq!(m["browser_specific_settings"]["gecko"]["id"], FIREFOX_EXTENSION_ID);
}

#[test]
fn clip_079_the_vendored_readability_is_the_file_that_its_record_pins_and_needs_no_other_file() {
    let vendor = extension_dir().join("vendor");
    let record: Value = serde_json::from_str(&std::fs::read_to_string(vendor.join("readability.json")).unwrap()).unwrap();
    assert_eq!(record["license"], "Apache-2.0");
    assert_eq!(record["name"], "@mozilla/readability");
    let bytes = std::fs::read(vendor.join(record["file"].as_str().unwrap())).unwrap();
    assert_eq!(crate::pdf::tex::archive::sha256_hex(&bytes), record["sha256"].as_str().unwrap(), "Readability.js is not the file that vendor/readability.json pins");
    assert_eq!(bytes.len() as u64, record["bytes"].as_u64().unwrap());
    // the licence is next to it, and it is the Apache licence of Mozilla's file
    let licence = std::fs::read_to_string(vendor.join(record["licenseFile"].as_str().unwrap())).unwrap();
    assert!(licence.contains("Apache License, Version 2.0"), "{licence}");
    // Apache-2.0 section 4(a): the licence text itself ships with it, as pinned
    let text = std::fs::read(vendor.join(record["licenseText"].as_str().unwrap())).unwrap();
    assert_eq!(crate::pdf::tex::archive::sha256_hex(&text), record["licenseTextSha256"].as_str().unwrap());
    assert!(String::from_utf8(text).unwrap().contains("TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION"));
    // it is a plain script that runs on its own: no import, no require, nothing it loads
    let source = String::from_utf8(bytes).unwrap();
    for word in ["import ", "require(", "importScripts", "fetch(", "XMLHttpRequest", "eval(", "new Function"] {
        assert!(!source.contains(word), "Readability.js has `{word}`");
    }
    // the only files in the folder are the library, its licence and the record
    let mut names: Vec<String> = std::fs::read_dir(&vendor).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    assert_eq!(names, ["Apache-2.0.txt", "Readability-LICENSE.md", "Readability.js", "readability.json"]);
}

#[test]
fn clip_030_no_script_of_the_extension_reads_the_text_the_browser_makes_of_a_selection() {
    let mut scripts = 0;
    for entry in std::fs::read_dir(extension_dir()).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "js") {
            scripts += 1;
            let source = std::fs::read_to_string(&path).unwrap();
            assert!(!source.contains("selectionText"), "{} reads selectionText", path.display());
        }
    }
    assert!(scripts >= 3, "the scripts of the extension were found");
}
