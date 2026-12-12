//! Puts the manifest of the add-on next to its helper (EXT-106): `shale-source-xwiki.toml` beside `shale-source-xwiki` in
//! `target/<profile>/` (or `target/<triple>/<profile>/`), the folder the host looks in for a shipped helper in a development build and
//! the folder the packaging scripts copy the helper from. The host reads the sinks from that file, so they are known before the
//! helper runs. A helper that ships with the app has no package folder, so the text of each `[[templates]]` file is written into the copy
//! of the manifest as the entry's `text` (EXT-127); `manifest.toml` itself keeps only the `file`. No dependency: only the standard library.

use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=manifest.toml");
    println!("cargo:rerun-if-changed=templates");
    println!("cargo:rerun-if-changed=build.rs");
    let dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    // OUT_DIR is `<profile folder>/build/<package>-<hash>/out` (the old layout of cargo's build folder) or
    // `<profile folder>/build/<package>/<hash>/out` (the new one): either way the profile folder, the one with the binaries, is the
    // parent of the nearest ancestor called `build`
    let profile = out.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(|b| b.parent()).expect("OUT_DIR is below the profile folder");
    let manifest = std::fs::read_to_string(dir.join("manifest.toml")).expect("read manifest.toml");
    std::fs::write(profile.join("shale-source-xwiki.toml"), with_template_texts(&manifest, &dir)).expect("write the manifest next to the helper");
}

/// `manifest` with `text = '''…'''` after each `file = "templates/<id>.md"` line, the text of that file of the package (a TOML literal string:
/// nothing in it is an escape).
fn with_template_texts(manifest: &str, package: &Path) -> String {
    let mut out = String::with_capacity(manifest.len() * 2);
    for line in manifest.split_inclusive('\n') {
        out.push_str(line);
        let Some(file) = line.trim().strip_prefix("file = \"").and_then(|r| r.strip_suffix('"')) else { continue };
        if !file.starts_with("templates/") {
            continue;
        }
        let text = std::fs::read_to_string(package.join(file)).unwrap_or_else(|e| panic!("the template {file} cannot be read: {e}"));
        assert!(!text.contains("'''"), "{file} has three single quotes in a row, which a TOML literal string cannot hold");
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("text = '''");
        out.push_str(&text);
        out.push_str("'''\n");
    }
    out
}
