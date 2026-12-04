//! EXT-040: the generic services live in core modules and no core module imports a source module
//! for them. The test reads the sources of `src/` and looks for the old paths.

use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// (file relative to `src/` with `/`, the lines of code without comment lines)
fn sources() -> Vec<(String, Vec<String>)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files
        .into_iter()
        .map(|p| {
            let rel = p.strip_prefix(&src).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
            let text = std::fs::read_to_string(&p).unwrap();
            (rel, text.lines().filter(|l| !l.trim_start().starts_with("//")).map(String::from).collect())
        })
        .collect()
}

/// The lines outside `inside` (a folder of `src/`, or a file) that contain one of `needles`.
fn users_outside(inside: &[&str], needles: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for (rel, lines) in sources() {
        if rel == "core_services_tests.rs" || inside.iter().any(|i| rel == *i || rel.starts_with(&format!("{i}/"))) {
            continue;
        }
        for (n, l) in lines.iter().enumerate() {
            if needles.iter().any(|x| l.contains(x)) {
                found.push(format!("{rel}:{}: {}", n + 1, l.trim()));
            }
        }
    }
    found
}

// spec: EXT-040
#[test]
fn ext_040_nothing_outside_the_mail_code_uses_the_mail_sign_in_or_the_helpers_that_lived_in_mail() {
    let found = users_outside(&["mail", "mail.rs", "script_live.rs"], &["mail::oauth::", "mail::imap_client::base64", "mail::base64_decode", "mail::compose::random_hex", "mail::store::today_string"]);
    assert!(found.is_empty(), "these use mail code for a generic service (digest, encoding, random, today, oauth_loopback):\n{}", found.join("\n"));
}

// spec: EXT-040
#[test]
fn ext_040_nothing_outside_the_social_code_uses_its_html_to_markdown_or_its_image_cache() {
    let found = users_outside(&["social", "social.rs"], &["social::markup", "social::images", "social::download", "social::MAX_MEDIA_BYTES"]);
    assert!(found.is_empty(), "these use social code for a generic service (html_markdown, image_cache, media_download):\n{}", found.join("\n"));
}

// spec: EXT-040
#[test]
fn ext_040_the_secrets_layer_and_the_core_service_modules_name_no_source_module() {
    let core = ["secrets.rs", "digest.rs", "encoding.rs", "random.rs", "oauth_loopback.rs", "html_markdown.rs", "image_cache.rs", "media_download.rs", "today.rs", "time.rs"];
    let mut found = Vec::new();
    for (rel, lines) in sources() {
        if !core.contains(&rel.as_str()) {
            continue;
        }
        let sources = ["mail", "social", "matrix", "calendar", "chat"];
        for (n, l) in lines.iter().enumerate() {
            if sources.iter().any(|s| l.contains(&format!("crate::{s}::")) || l.contains(&format!("super::{s}::")) || l.contains(&format!("use crate::{s};"))) || l.contains("super::super::") {
                found.push(format!("{rel}:{}: {}", n + 1, l.trim()));
            }
        }
    }
    assert!(found.is_empty(), "a core module imports a source module:\n{}", found.join("\n"));
}

// spec: EXT-041
#[test]
fn ext_041_no_module_outside_the_calendar_code_imports_calendar_time() {
    let found = users_outside(&["calendar", "calendar.rs"], &["calendar::time", "calendar::{time", "super::time::", "super::time;"]);
    assert!(found.is_empty(), "the clock and the time zones are `crate::time`, not `calendar::time`:\n{}", found.join("\n"));
}

// spec: EXT-041
#[test]
fn ext_041_the_clock_module_moved_out_of_the_calendar_folder() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    assert!(src.join("time.rs").is_file() && !src.join("calendar").join("time.rs").exists());
    assert!(sources().iter().filter(|(rel, _)| rel != "core_services_tests.rs").all(|(_, lines)| lines.iter().all(|l| !l.contains("calendar::time"))), "nothing names the old path any more, not even the calendar code");
}
