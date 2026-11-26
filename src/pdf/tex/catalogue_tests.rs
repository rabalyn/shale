//! The template catalogue test ground without a container (TEX-061, TEX-062, #706): what
//! `tests/tex-catalogue/<id>/upstream.toml` says, the one thesis-shaped sample note every template
//! is exported with, and the filling of the fields of a kind. `catalogue_env_tests.rs` runs the
//! export against the real LuaLaTeX.

use super::sets::*;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Whether the export of a fixture must work.
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Expect {
    #[serde(rename = "pass")]
    Pass,
    #[serde(rename = "known-fail")]
    KnownFail,
}

/// `tests/tex-catalogue/<id>/upstream.toml`: where the template comes from and what of it is copied
/// into the set. The files of the template are fetched by `scripts/tex-catalogue.sh fetch`, never
/// committed.
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub(super) struct Upstream {
    pub name: String,
    /// A git repository at a pinned commit ...
    pub repo: Option<String>,
    pub commit: Option<String>,
    /// ... or a pinned archive (latextemplates.com serves its templates so) with its sha256;
    /// `copy` paths are then relative to the unzipped root.
    pub zip: Option<String>,
    pub sha256: Option<String>,
    /// ... or none of them: the template is a TeX Live package of this name (listed in `packages`).
    pub ctan: Option<String>,
    /// Pairs of a path in the repository and a path in the set: files or folders of any type.
    #[serde(default)]
    pub copy: Vec<[String; 2]>,
    /// `.ins` files (paths in the set after the copy) that docstrip runs in their folder.
    #[serde(default)]
    pub ins: Vec<String>,
    /// TeX Live packages the template needs beyond the image.
    #[serde(default)]
    pub packages: Vec<String>,
    pub expect: Expect,
    /// The template's own sample PDF: a URL or a path in the repository.
    #[serde(default)]
    pub reference_pdf: Option<String>,
    #[serde(default)]
    pub notes: String,
}

/// A path that stays inside the folder it is joined to: not absolute, no `..`.
fn stays_inside(path: &str) -> bool {
    !path.is_empty() && !path.starts_with('/') && !path.contains('\\') && Path::new(path).components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir))
}

impl Upstream {
    pub(super) fn parse(text: &str) -> Result<Upstream, String> {
        let u: Upstream = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let hex = |s: &str, len: usize| s.len() == len && s.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'));
        let address = |s: &str| s.starts_with("https://") || s.starts_with("http://");
        match (&u.repo, &u.commit, &u.zip, &u.sha256, &u.ctan) {
            // the class comes from TeX Live (`packages`): nothing is fetched and nothing copied
            (None, None, None, None, Some(name)) => {
                if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c)) {
                    return Err(format!("ctan {name:?} is not a package name"));
                }
                if !u.copy.is_empty() || !u.ins.is_empty() {
                    return Err("a ctan fixture has nothing to copy: the package comes from TeX Live".into());
                }
            }
            (Some(repo), Some(commit), None, None, None) => {
                if !address(repo) {
                    return Err(format!("repo {repo:?} is not an address"));
                }
                if !hex(commit, 40) {
                    return Err(format!("commit {commit:?} is not a full, pinned sha (40 lower-case hex digits)"));
                }
            }
            (None, None, Some(zip), Some(sha), _) => {
                if !address(zip) {
                    return Err(format!("zip {zip:?} is not an address"));
                }
                if !hex(sha, 64) {
                    return Err(format!("sha256 {sha:?} is not a checksum (64 lower-case hex digits)"));
                }
            }
            _ => return Err("give either repo and commit, or zip and sha256 (the archive's checksum, which may name a CTAN zip), or only ctan (a TeX Live package)".into()),
        }
        for [from, to] in &u.copy {
            if !stays_inside(from) || !stays_inside(to) {
                return Err(format!("copy {from:?} -> {to:?}: a path is absolute or has .."));
            }
        }
        for p in u.ins.iter().chain(u.reference_pdf.iter().filter(|r| !r.contains("://"))) {
            if !stays_inside(p) {
                return Err(format!("path {p:?} is absolute or has .."));
            }
        }
        if let Some(p) = u.packages.iter().find(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c))) {
            return Err(format!("package {p:?} is not a TeX Live package name"));
        }
        Ok(u)
    }
}

/// `tests/tex-catalogue/`: the committed adapters.
pub(super) fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tex-catalogue")
}

/// The ids of the fixture folders under `root` (the ones with an `upstream.toml`), sorted.
pub(super) fn fixture_ids(root: &Path) -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(root).map(|rd| rd.filter_map(|e| e.ok()).filter(|e| e.path().join("upstream.toml").is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    ids.sort();
    ids
}

/// The starter notes of a fixture (`starters/<kind>.md`): the kind's id and the text, sorted.
pub(super) fn starters(set_dir: &Path) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = std::fs::read_dir(set_dir.join("starters"))
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "md")).filter_map(|p| Some((p.file_stem()?.to_string_lossy().into_owned(), std::fs::read_to_string(&p).ok()?))).collect())
        .unwrap_or_default();
    found.sort();
    found
}

/// The other files of a fixture's `starters/` folder (a `refs.bib`, a picture): name and bytes, sorted.
/// They go into the vault of the starter export, so what a starter names is found.
pub(super) fn starter_files(set_dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found: Vec<(String, Vec<u8>)> = std::fs::read_dir(set_dir.join("starters"))
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_none_or(|x| x != "md")).filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), std::fs::read(&p).ok()?))).collect())
        .unwrap_or_default();
    found.sort();
    found
}

/// The front matter keys the note gives; every other field of a kind is filled by [`fill_fields`].
pub(super) const COMMON_KEYS: &[&str] = &["title", "subtitle", "author", "date"];

/// The values of the fields of `kind` that the note's front matter does not give: the first choice of
/// a field with `choices` (TEX-065), else `Sample <label>` (a field with a default that is not required
/// keeps its default); the characters TeX would take for code are left out of the label).
pub(super) fn fill_fields(kind: &KindManifest) -> BTreeMap<String, String> {
    kind.fields
        .iter()
        .filter(|f| !COMMON_KEYS.contains(&f.key.as_str()))
        // an optional field with a default keeps it: the default is a value the template accepts
        .filter(|f| f.required || f.default.is_empty() || !f.choices.is_empty())
        .map(|f| {
            if let Some(first) = f.choices.first() {
                return (f.key.clone(), first.clone());
            }
            let label = if f.label.is_empty() { &f.key } else { &f.label };
            let plain: String = label.chars().map(|c| if c.is_alphanumeric() || " :()-.".contains(c) { c } else { ' ' }).collect();
            (f.key.clone(), format!("Sample {}", plain.trim()))
        })
        .collect()
}

/// The `.bib` file of the sample note: the one of the sample thesis (`src/testdata/tex/thesis/`).
pub(super) const SAMPLE_BIB: &str = include_str!("../../testdata/tex/thesis/refs.bib");

/// The one thesis-shaped note every template is exported with: headings of three levels,
/// paragraphs, a list, a table, a figure and an equation with labels, references, citations, a
/// footnote, inline code, a code block and German umlauts.
pub(super) const SAMPLE_NOTE: &str = "---
title: Käse, Größe und Ärger
subtitle: Eine Probearbeit für Vorlagen
author: Ada Lovelace
date: 28. Februar 2027
language: de
bibliography: refs.bib
---
# Einleitung {#sec:intro}

Wie @knuth1984 zeigt, lohnt sich Literate Programming [@lamport1994, S. 12]. Die Übersicht steht in @sec:method, das Bild in @fig:plot, die Tabelle in @tbl:runs und die Formel in @eq:energy.[^note]

## Ziel der Arbeit

Das Ziel ist eine Probe aller Bausteine mit `let x = 1;` im Text und Umlauten wie Ä, Ö, Ü, ä, ö, ü und ß.

### Aufbau

- erster Punkt
- zweiter Punkt mit **Fettdruck** und *Kursivschrift*
- dritter Punkt

# Methode {#sec:method}

Die Läufe sind in @tbl:runs zusammengefasst, das Ergebnis zeigt @fig:plot [@knuth1984; @lamport1994].

| Lauf | Zeit |
|------|------|
| 1 | 3,2 |
| 2 | 4,1 |
: Laufzeiten {#tbl:runs}

![[plot.png|Ergebnisse des Laufs]]{#fig:plot}

$$ E = mc^2 $$ {#eq:energy}

```rust
fn main() {
    println!(\"Hallo, Welt\");
}
```

# Schluss

Zum Schluss: Käse macht glücklich.

[^note]: Eine Fußnote mit Größe und Übermut.
";

/// A small blue PNG for the figure of the sample note.
pub(super) fn sample_plot() -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(160, 90, image::Rgba([30, 120, 200, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
    png.into_inner()
}

// spec: TEX-061
#[test]
fn tex_061_every_committed_fixture_is_a_readable_set_with_an_upstream_description() {
    let root = fixtures_dir();
    let ids = fixture_ids(&root);
    assert!(!ids.is_empty(), "no fixture under {}", root.display());
    for id in ids {
        let dir = root.join(&id);
        let text = std::fs::read_to_string(dir.join("upstream.toml")).unwrap();
        let up = Upstream::parse(&text).unwrap_or_else(|e| panic!("{id}: upstream.toml: {e}"));
        assert!(!up.name.is_empty(), "{id}: a name");
        let set = read_set(&id, &dir).unwrap_or_else(|e| panic!("{id}: {e}"));
        assert!(set.problems.is_empty(), "{id}: kinds that do not parse: {:?}", set.problems);
        assert!(!set.kinds.is_empty(), "{id}: no kind in kinds/");
        // the adapter holds no upstream file: what upstream.toml copies is made by `fetch`
        for [_, to] in &up.copy {
            assert!(!dir.join(to).exists(), "{id}: {to} is an upstream file and must not be committed");
        }
        for (kind_id, kind) in &set.kinds {
            assert!(KindManifest::parse(&std::fs::read_to_string(dir.join("kinds").join(format!("{kind_id}.toml"))).unwrap()).is_ok(), "{id}/{kind_id}");
            assert!(kind.fields.iter().any(|f| f.key == "title"), "{id}/{kind_id}: a title field");
        }
    }
}

// spec: TEX-061
#[test]
fn tex_061_an_upstream_description_with_an_unpinned_commit_or_an_escaping_path_is_refused() {
    let with = |extra: &str, commit: &str| format!("name = \"x\"\nrepo = \"https://example.test/a/b\"\ncommit = \"{commit}\"\nexpect = \"pass\"\n{extra}");
    let sha = "650a5804bda34a368c26e7dcce55d42133a52169";
    let ok = Upstream::parse(&with("copy = [[\"a\", \"tex/a\"]]\nins = [\"tex/a.ins\"]\npackages = [\"setspace\"]\nreference_pdf = \"https://example.test/main.pdf\"\n", sha)).unwrap();
    assert_eq!((ok.copy.len(), ok.expect), (1, Expect::Pass));
    assert_eq!(Upstream::parse(&with("", sha).replace("pass", "known-fail")).unwrap().expect, Expect::KnownFail);
    // the other source form: a pinned archive with its checksum
    let sum = "a".repeat(64);
    let zipped = |extra: &str| format!("name = \"x\"\nexpect = \"pass\"\nzip = \"https://latextemplates.com/downloads/a.zip\"\nsha256 = \"{sum}\"\n{extra}");
    let z = Upstream::parse(&zipped("copy = [[\"main.tex\", \"tex/main.tex\"]]\n")).unwrap();
    assert_eq!((z.repo.is_none(), z.zip.is_some(), z.copy.len()), (true, true, 1));
    assert!(Upstream::parse(&zipped("").replace(&sum, "abc")).is_err(), "a short checksum");
    assert!(Upstream::parse(&zipped("").replace(&format!("sha256 = \"{sum}\"\n"), "")).is_err(), "a zip without its checksum");
    assert!(Upstream::parse(&zipped("repo = \"https://example.test/a\"\ncommit = \"650a5804bda34a368c26e7dcce55d42133a52169\"\n")).is_err(), "both forms at once");
    assert!(Upstream::parse(&zipped("copy = [[\"../x\", \"t\"]]\n")).is_err(), "an escaping path");
    assert!(Upstream::parse("name = \"x\"\nexpect = \"pass\"\n").is_err(), "no source");
    // the third form: a TeX Live package, nothing fetched
    let ctan = |extra: &str| format!("name = \"x\"\nexpect = \"known-fail\"\nctan = \"mitthesis\"\npackages = [\"mitthesis\"]\n{extra}");
    assert_eq!(Upstream::parse(&ctan("")).unwrap().ctan.as_deref(), Some("mitthesis"));
    assert!(Upstream::parse(&ctan("copy = [[\"a\", \"tex/a\"]]\n")).is_err(), "nothing to copy from TeX Live");
    assert!(Upstream::parse(&ctan("repo = \"https://example.test/a\"\ncommit = \"650a5804bda34a368c26e7dcce55d42133a52169\"\n")).is_err(), "ctan and a repository");
    assert!(Upstream::parse(&ctan("").replace("mitthesis\"\npackages", "a b\"\npackages")).is_err(), "a name with a space");
    assert!(Upstream::parse(&with("", "main")).is_err(), "a branch is not pinned");
    assert!(Upstream::parse(&with("", &sha[..7])).is_err(), "a short sha is not pinned");
    for bad in ["copy = [[\"../a\", \"tex/a\"]]", "copy = [[\"a\", \"/etc\"]]", "copy = [[\"a\", \"tex/../../b\"]]", "ins = [\"../x.ins\"]", "reference_pdf = \"/etc/passwd\"", "packages = [\"a b\"]", "unknown = 1"] {
        assert!(Upstream::parse(&with(bad, sha)).is_err(), "{bad} is refused");
    }
}

// spec: TEX-062, TEX-065
#[test]
fn tex_062_the_sample_note_has_every_construct_and_the_fields_are_filled() {
    for want in ["\n# ", "\n## ", "\n### ", "\n- ", "{#tbl:runs}", "![[plot.png|", "{#fig:plot}", "{#eq:energy}", "@fig:plot", "[@lamport1994", "[^note]:", "`let x = 1;`", "```rust", "bibliography: refs.bib", "Käse", "ß"] {
        assert!(SAMPLE_NOTE.contains(want), "the sample note has {want:?}");
    }
    assert!(SAMPLE_BIB.contains("@article{knuth1984") && SAMPLE_BIB.contains("@book{lamport1994"), "the keys the note cites");
    assert!(sample_plot().starts_with(b"\x89PNG"));
    let kind = KindManifest::parse(
        "name = \"x\"\nmapping = \"book\"\nclass = \"scrbook\"\n[[fields]]\nkey = \"title\"\ncommand = \"title\"\nrequired = true\n[[fields]]\nkey = \"betreuer\"\nlabel = \"Betreuer:in (Firma) & Co\"\ncommand = \"Betreuer\"\nrequired = true\n[[fields]]\nkey = \"matr\"\ncommand = \"Matr\"\n[[fields]]\nkey = \"type\"\ncommand = \"Type\"\nrequired = true\nchoices = [\"BA\", \"SA\"]\n[[fields]]\nkey = \"year\"\ncommand = \"Year\"\ndefault = \"2027\"\n",
    )
    .unwrap();
    let filled = fill_fields(&kind);
    assert_eq!(filled.get("betreuer").map(String::as_str), Some("Sample Betreuer:in (Firma)   Co"), "a required field the note cannot give");
    assert_eq!(filled.get("matr").map(String::as_str), Some("Sample matr"), "the key when there is no label");
    assert!(!filled.contains_key("title"), "the front matter gives the title");
    assert_eq!(filled.get("type").map(String::as_str), Some("BA"), "a field with choices gets the first one");
    assert!(!filled.contains_key("year"), "an optional field with a default keeps it");
}

// spec: TEX-062
#[test]
fn tex_062_the_files_next_to_the_starter_notes_are_found_for_the_vault_of_the_starter_export() {
    let dir = std::env::temp_dir().join(format!("shale-starter-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("starters")).unwrap();
    std::fs::write(dir.join("starters/thesis.md"), "# T").unwrap();
    std::fs::write(dir.join("starters/refs.bib"), "@book{a}").unwrap();
    assert_eq!(starter_files(&dir), vec![("refs.bib".to_string(), b"@book{a}".to_vec())], "the .bib, not the note");
    assert!(starter_files(&dir.join("none")).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

// spec: TEX-061, TEX-063
#[test]
fn tex_061_every_starter_note_of_a_fixture_is_made_for_its_own_kind() {
    let root = fixtures_dir();
    let mut seen = 0;
    for id in fixture_ids(&root) {
        let set = read_set(&id, &root.join(&id)).unwrap();
        for (kind_id, text) in starters(&root.join(&id)) {
            let kind = &set.kinds.iter().find(|(k, _)| *k == kind_id).unwrap_or_else(|| panic!("{id}: starters/{kind_id}.md has no kind {kind_id}")).1;
            assert_eq!(super::fit::fit(&text, &id, &kind_id, kind, &set.settings), super::fit::Fit::MadeFor, "{id}/{kind_id}: the starter is made for its kind");
            seen += 1;
        }
    }
    assert!(seen >= 2, "the HsH fixtures have a starter each");
}
