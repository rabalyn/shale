//! The GitHub community files: issue forms, CONTRIBUTING.md and CODE_OF_CONDUCT.md (FORGE-017,
//! FORGE-018, FORGE-019).

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(rel: &str) -> String {
    fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Decode the `%XX` escapes of a markdown link target (a space is written `%20`); a `%` not
/// followed by two hex digits stays as it is.
fn percent_decode(target: &str) -> String {
    let bytes = target.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (bytes[i], hex) {
            (b'%', Some(b)) => {
                out.push(b);
                i += 3;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The relative targets of the markdown links `](target)` in `text`, without `#anchor`, with
/// `%XX` escapes decoded to the path they name.
fn relative_links(text: &str) -> Vec<String> {
    text.split("](").skip(1).filter_map(|rest| rest.split(')').next()).filter(|t| !t.starts_with("http://") && !t.starts_with("https://") && !t.starts_with('#')).map(|t| percent_decode(t.split('#').next().unwrap_or(t))).collect()
}

#[test]
fn forge_018_a_link_with_percent_20_resolves_to_the_file_with_a_space() {
    let links = relative_links("see [guide](docs/userguide/Translating%20Shale.md#top) and [x](a%zzb.md)");
    assert_eq!(links, vec!["docs/userguide/Translating Shale.md".to_string(), "a%zzb.md".to_string()]);
    assert!(root().join(&links[0]).exists(), "the file with the space exists");
}

fn assert_links_resolve(file: &str) {
    let links = relative_links(&read(file));
    assert!(!links.is_empty(), "{file} has no relative links");
    let missing: Vec<&String> = links.iter().filter(|l| !Path::new(&root()).join(l).exists()).collect();
    assert!(missing.is_empty(), "{file} links to missing files: {missing:?}");
}

#[test]
fn forge_017_the_issue_forms_label_bugs_and_features_and_send_security_reports_away() {
    let bug = read(".github/ISSUE_TEMPLATE/bug.yml");
    assert!(bug.contains("name: Bug report"));
    assert!(bug.lines().any(|l| l.trim() == "labels: [bug]"), "bug.yml must label `bug`");
    let feature = read(".github/ISSUE_TEMPLATE/feature.yml");
    assert!(feature.contains("name: Feature request"));
    assert!(feature.lines().any(|l| l.trim() == "labels: [kind/feature]"), "feature.yml must label `kind/feature`");
    let config = read(".github/ISSUE_TEMPLATE/config.yml");
    assert!(config.contains("blank_issues_enabled: true"));
    assert!(config.contains("https://github.com/rabalyn/shale/security/advisories/new"));
}

#[test]
fn forge_018_contributing_links_resolve() {
    assert_links_resolve("CONTRIBUTING.md");
}

#[test]
fn forge_018_contributing_names_the_rules_and_the_landing() {
    let text = read("CONTRIBUTING.md");
    for needle in ["Refs #N", "scripts/land.sh", "SHOULD BE", "-D warnings", "CODE_OF_CONDUCT.md", "SECURITY.md", "GPL-3.0-or-later", "docs/changelog-pending"] {
        assert!(text.contains(needle), "CONTRIBUTING.md does not mention {needle}");
    }
}

#[test]
fn forge_019_code_of_conduct_links_resolve() {
    // The code of conduct may have no relative link; an empty list is fine here.
    let links = relative_links(&read("CODE_OF_CONDUCT.md"));
    for l in links {
        assert!(root().join(&l).exists(), "CODE_OF_CONDUCT.md links to missing {l}");
    }
}

#[test]
fn forge_019_the_code_of_conduct_says_how_to_report() {
    let text = read("CODE_OF_CONDUCT.md");
    assert!(text.contains("https://github.com/rabalyn/shale/security/advisories/new"));
    assert!(text.contains("Report content"));
    assert!(text.contains("confidential"));
}
