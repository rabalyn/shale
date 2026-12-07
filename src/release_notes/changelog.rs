//! The changelog of the program (UPD-031): `CHANGELOG.md` of the build, packed by `build.rs` into
//! one deflated block that the executable holds once (BUILD-044, a `static`), unpacked and cut
//! into its versions only when the notes are shown.

/// The deflated `CHANGELOG.md` (zlib), as `build.rs` made it.
static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/changelog.z"));

/// The most the unpacked text may have: the changelog is some 360 KB; a bigger result would mean a damaged block.
const MAX_UNPACKED: usize = 16 * 1024 * 1024;

/// The name of the section of the changes that no version has yet.
pub const UNRELEASED: &str = "Unreleased";

/// One version of the changelog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    /// `0.8.2`, or [`UNRELEASED`].
    pub version: String,
    /// The day it was released, as the changelog says (`2026-11-26`).
    pub date: Option<String>,
    /// What the section says, without its heading line.
    pub body: String,
}

/// The changelog of this build, unpacked; empty when the block cannot be unpacked.
pub fn text() -> String {
    unpack(PACKED)
}

fn unpack(packed: &[u8]) -> String {
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(packed, MAX_UNPACKED).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default()
}

/// The sections of `text`, newest first as the file has them. The link list at the end of the file
/// (`[0.8.2]: https://…`) is not part of any section.
pub fn sections(text: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut body: Vec<&str> = Vec::new();
    let mut open: Option<(String, Option<String>)> = None;
    fn close(open: &mut Option<(String, Option<String>)>, body: &mut Vec<&str>, out: &mut Vec<Section>) {
        if let Some((version, date)) = open.take() {
            out.push(Section { version, date, body: body.join("\n").trim().to_string() });
        }
        body.clear();
    }
    for line in text.lines() {
        if let Some(head) = heading(line) {
            close(&mut open, &mut body, &mut out);
            open = Some(head);
        } else if open.is_some() {
            if is_link_definition(line) {
                // the list of links at the end of the file: the last section ends before it
                close(&mut open, &mut body, &mut out);
            } else {
                body.push(line);
            }
        }
    }
    close(&mut open, &mut body, &mut out);
    out
}

/// `## [0.8.2] - 2026-11-26` or `## [Unreleased]`: the version and its date.
fn heading(line: &str) -> Option<(String, Option<String>)> {
    let rest = line.strip_prefix("## [")?;
    let (version, after) = rest.split_once(']')?;
    let date = after.trim().strip_prefix('-').map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
    Some((version.trim().to_string(), date))
}

/// `[0.8.2]: https://…` (a link definition of the footer).
fn is_link_definition(line: &str) -> bool {
    line.strip_prefix('[').and_then(|r| r.split_once("]: ")).is_some_and(|(label, url)| !label.contains(']') && !url.contains(' '))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "# Changelog\n\nintro\n\n## [Unreleased]\n\n### Added\n\n- new thing (#12)\n\n## [0.8.2] - 2026-11-26\n\n- a fix\n\n## [0.8.1] - 2026-11-25\n\n- older\n\n[Unreleased]: https://example.org/compare/v0.8.2...HEAD\n[0.8.2]: https://example.org/compare/v0.8.1...v0.8.2\n";

    // spec: UPD-031
    #[test]
    fn upd_031_the_sections_are_cut_at_their_headings_and_the_link_list_belongs_to_none() {
        let s = sections(SAMPLE);
        let names: Vec<_> = s.iter().map(|s| (s.version.as_str(), s.date.as_deref())).collect();
        assert_eq!(names, [(UNRELEASED, None), ("0.8.2", Some("2026-11-26")), ("0.8.1", Some("2026-11-25"))]);
        assert_eq!(s[0].body, "### Added\n\n- new thing (#12)");
        assert_eq!(s[1].body, "- a fix");
        assert_eq!(s[2].body, "- older", "the link list is not the last section's text");
    }

    // spec: UPD-031
    #[test]
    fn upd_031_the_packed_changelog_of_the_build_unpacks_and_has_the_versions_of_the_file() {
        let text = text();
        assert_eq!(text, std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("CHANGELOG.md")).unwrap(), "the block is the file of this build");
        let s = sections(&text);
        assert_eq!(s[0].version, UNRELEASED);
        assert!(s.iter().any(|s| s.version == "0.1.0"), "every version is in it, the skipped ones too");
        assert!(s.iter().all(|s| !s.body.contains("]: https://")), "no link list in any section");
    }

    // spec: UPD-031
    #[test]
    fn upd_031_a_damaged_block_unpacks_to_nothing() {
        assert_eq!(unpack(b"not deflated"), "");
        assert_eq!(unpack(&[]), "");
        assert!(sections("").is_empty());
    }
}
