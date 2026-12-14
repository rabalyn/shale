//! The template catalogue test ground without a container (TEX-061, TEX-062, #706): what
//! `crates/shale-addon-latex/sets/<id>/upstream.toml` says, the one thesis-shaped sample note every template
//! is exported with, and the filling of the fields of a kind. `catalogue_env_tests.rs` runs the
//! export against the real LuaLaTeX.

use super::catalogue::{self, Entry, Raw};
use super::sets::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(super) use super::catalogue::{Expect, Upstream};

/// `crates/shale-addon-latex/sets/`: the committed adapters, which are the package data of the LaTeX add-on (EXT-272).
pub(super) fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/shale-addon-latex/sets")
}

/// The ids of the fixture folders under `root` (the ones with an `upstream.toml` and a `set.toml`: TU Darmstadt's entry is no fixture), sorted.
pub(super) fn fixture_ids(root: &Path) -> Vec<String> {
    let mut ids: Vec<String> = std::fs::read_dir(root)
        .map(|rd| rd.filter_map(|e| e.ok()).filter(|e| e.path().join("upstream.toml").is_file() && e.path().join("set.toml").is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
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

pub(super) use super::newdoc::starter_files;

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

/// The values of the fields of `kind` that the front matter does not give and that are required, and
/// nothing else: every optional field stays empty and keeps only the default of the kind (TEX-100).
pub(super) fn fill_required_fields(kind: &KindManifest) -> BTreeMap<String, String> {
    let required: Vec<&str> = kind.fields.iter().filter(|f| f.required).map(|f| f.key.as_str()).collect();
    fill_fields(kind).into_iter().filter(|(k, _)| required.contains(&k.as_str())).collect()
}

/// The sample note with only a title and an author in its front matter: no subtitle and no date (TEX-100).
pub(super) fn required_note() -> String {
    SAMPLE_NOTE.lines().filter(|l| !l.starts_with("subtitle:") && !l.starts_with("date:")).collect::<Vec<_>>().join("\n") + "\n"
}

/// What a page must not say when only the required fields are set (TEX-100): a template's own error
/// text for a field left empty, a label with nothing after it, a year that is neither this one nor the next.
/// `text` is the text of a page.
pub(super) fn empty_field_problems(text: &str, this_year: u32) -> Vec<String> {
    let flat: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let mut found: Vec<String> = ["notspecified", "required!", "ThemaB"].iter().filter(|w| flat.contains(*w)).map(|w| format!("the text has {w:?}")).collect();
    // a year that is neither this one nor the next (a degree date may roll over) was written into the adapter
    for year in 2024..=2040u32 {
        if year != this_year && year != this_year + 1 && flat.contains(&year.to_string()) {
            found.push(format!("the text has the fixed year {year}"));
        }
    }
    found
}

/// A text that prints the sample's "Größe", "Maße" or "Straße" with a capital SS (a T1 font under LuaLaTeX), TEX-106, TEX-108.
pub(super) fn sharp_s_problems(text: &str) -> Vec<String> {
    // the text comes in glyph runs with a space after each: compare with the white space taken out
    let compact: String = text.split_whitespace().collect();
    ["GröSSe", "MaSSe", "StraSSe"].iter().filter(|w| compact.contains(**w)).map(|w| format!("\"{w}\" for a ß")).collect()
}

/// The current year (UTC), from the clock, without a date library.
pub(super) fn current_year() -> u32 {
    let days = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0) as i64;
    // civil-from-days (Howard Hinnant): the year of a day count since 1970-01-01
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2)) as u32
}

/// The `.bib` file of the sample note: the one of the sample thesis (`src/testdata/tex/thesis/`)
/// and a third entry with ß words (TEX-108), which the last chapter cites.
pub(super) const SAMPLE_BIB: &str = include_str!("../../testdata/tex/catalogue/refs.bib");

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

# Anhang: Größe und Maße {#sec:appendix}

Zur Straße der Größe siehe [@weiss2020].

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

// spec: TEX-061, TEX-080
#[test]
fn tex_061_an_upstream_description_with_an_unpinned_commit_or_an_escaping_path_is_refused() {
    let with = |extra: &str, commit: &str| format!("name = \"x\"\nrepo = \"https://example.test/a/b\"\ncommit = \"{commit}\"\nexpect = \"pass\"\n{extra}");
    let sha = "650a5804bda34a368c26e7dcce55d42133a52169";
    let ok = Upstream::parse(&with("copy = [[\"a\", \"tex/a\"]]\nins = [\"tex/a.ins\"]\npackages = [\"setspace\"]\nreference_pdf = \"https://example.test/main.pdf\"\n", sha)).unwrap();
    assert_eq!((ok.copy.len(), ok.expect), (1, Expect::Pass));
    assert_eq!(Upstream::parse(&with("", sha).replace("pass", "known-fail")).unwrap().expect, Expect::KnownFail);
    // the other source form: a pinned archive with its checksum
    let sum = "a".repeat(64);
    // a repository may name the checksum of its archive too (TU Darmstadt does)
    assert_eq!(Upstream::parse(&with(&format!("sha256 = \"{sum}\"\n"), sha)).unwrap().sha256.as_deref(), Some(sum.as_str()));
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
    for bad in ["copy = [[\"../a\", \"tex/a\"]]", "copy = [[\"a\", \"/etc\"]]", "copy = [[\"a\", \"tex/../../b\"]]", "ins = [\"../x.ins\"]", "reference_pdf = \"/etc/passwd\"", "packages = [\"a b\"]", "sha256 = \"abc\"", "unknown = 1"] {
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
    let dir = test_dir::TestDir::new("starter-files");
    std::fs::create_dir_all(dir.join("starters")).unwrap();
    std::fs::write(dir.join("starters/thesis.md"), "# T").unwrap();
    std::fs::write(dir.join("starters/refs.bib"), "@book{a}").unwrap();
    assert_eq!(starter_files(&dir), vec![("refs.bib".to_string(), b"@book{a}".to_vec())], "the .bib, not the note");
    assert!(starter_files(&dir.join("none")).is_empty());
}

/// A starter with every placeholder value of its front matter (`key: <Label>`) filled in (TEX-090).
pub(super) fn filled(text: &str) -> String {
    let line = |l: &str| match l.split_once(": ") {
        Some((key, value)) if super::fit::is_placeholder(value) => format!("{key}: Filled in"),
        _ => l.to_string(),
    };
    text.lines().map(line).collect::<Vec<_>>().join("\n") + "\n"
}

// spec: TEX-061, TEX-063, TEX-090
#[test]
fn tex_061_every_starter_note_of_a_fixture_is_made_for_its_own_kind() {
    let root = fixtures_dir();
    let mut seen = 0;
    for id in fixture_ids(&root) {
        let set = read_set(&id, &root.join(&id)).unwrap();
        for (kind_id, text) in starters(&root.join(&id)) {
            let kind = &set.kinds.iter().find(|(k, _)| *k == kind_id).unwrap_or_else(|| panic!("{id}: starters/{kind_id}.md has no kind {kind_id}")).1;
            // its placeholders are still to be filled in (TEX-090); filled in, it is made for its kind
            assert_eq!(super::fit::fit(&filled(&text), &id, &kind_id, kind, &set.settings), super::fit::Fit::MadeFor, "{id}/{kind_id}: the starter is made for its kind");
            seen += 1;
        }
    }
    assert!(seen >= 2, "the HsH fixtures have a starter each");
}

/// A string that lives as long as the program, for a broken entry of a test.
fn leaked(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

// spec: TEX-080
#[test]
fn tex_080_every_entry_of_the_catalogue_parses_and_is_the_adapter_of_its_fixture() {
    let (raws, entries) = (catalogue::raw(), catalogue::entries());
    let errors: Vec<String> = raws.iter().map(Entry::parse).filter_map(Result::err).collect();
    assert!(errors.is_empty() && entries.len() == raws.len(), "every entry parses: {errors:?}");
    assert_eq!(entries[0].id, "tuda", "TU Darmstadt is the first entry");
    let mut ids: Vec<&str> = entries.iter().map(|e| e.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), entries.len(), "the ids are unique");
    // the entries after TU Darmstadt are the fixtures that have a catalogue.toml, and their files are the fixture's
    let root = fixtures_dir();
    let offered: Vec<String> = fixture_ids(&root).into_iter().filter(|id| root.join(id).join("catalogue.toml").is_file()).collect();
    let mut from_fixtures: Vec<String> = entries.iter().skip(1).map(|e| e.id.clone()).collect();
    from_fixtures.sort();
    assert_eq!(from_fixtures, offered, "an adapter is offered when it has a catalogue.toml");
    assert!(!offered.iter().any(|id| id == "netd-tud" || id == "ut-thesis"), "no licence, no offer (#729)");
    let names_in = |dir: &Path| -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir).map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        names.sort();
        names
    };
    for e in entries.iter().skip(1) {
        let dir = root.join(&e.id);
        let mut kind_files: Vec<String> = e.kinds.iter().map(|(k, _)| format!("{k}.toml")).collect();
        kind_files.sort();
        assert_eq!(names_in(&dir.join("kinds")), kind_files, "{}: the kinds of the folder", e.id);
        for (k, text) in &e.kinds {
            assert_eq!(std::fs::read_to_string(dir.join("kinds").join(format!("{k}.toml"))).unwrap(), *text, "{}/{k}", e.id);
        }
        let mut wrapper_files: Vec<String> = e.wrappers.iter().map(|(w, _)| w.to_string()).collect();
        wrapper_files.sort();
        assert_eq!(names_in(&dir.join("tex")), wrapper_files, "{}: the wrapper files of the folder", e.id);
        for (w, text) in &e.wrappers {
            assert_eq!(std::fs::read_to_string(dir.join("tex").join(w)).unwrap(), *text, "{}/{w}", e.id);
        }
        let mut starter_files: Vec<String> = e.starters.iter().map(|(n, _)| n.to_string()).collect();
        starter_files.sort();
        assert_eq!(names_in(&dir.join("starters")), starter_files, "{}: the starters of the folder", e.id);
        for (n, text) in &e.starters {
            assert_eq!(std::fs::read_to_string(dir.join("starters").join(n)).unwrap(), *text, "{}/starters/{n}", e.id);
        }
        assert_eq!(Upstream::parse(&std::fs::read_to_string(dir.join("upstream.toml")).unwrap()).unwrap(), e.upstream, "{}: upstream.toml", e.id);
        assert!(e.upstream.expect == Expect::Pass, "{}: only an adapter that exports is offered", e.id);
    }
    // what a person is shown and what a set starts with
    let tuda = catalogue::entry("tuda").unwrap();
    assert_eq!((tuda.kinds.len(), tuda.offer.logo_file.as_deref(), tuda.offer.signature.as_deref(), tuda.settings.accent.as_str(), tuda.is_adapter()), (11, Some("tuda_logo"), Some("tudapub.cls"), "9c", false));
    assert!(tuda.upstream.sha256.is_some() && tuda.readme_text().contains("corporate design portal"));
    let hsh = catalogue::entry("hsh-thesis").unwrap();
    let accent = hsh.offer.accent.as_ref().unwrap();
    assert_eq!((accent.label.as_str(), accent.options.len(), hsh.settings.accent.as_str(), hsh.offer.logo_file.is_none(), hsh.is_adapter()), ("Fakultät", 7, "4", true, true));
    assert!((hsh.settings.author.is_empty() && hsh.settings.department.is_empty()), "the fixture's Jane Doe is not shipped");
    assert!(hsh.readme_text().contains("Hochschule Hannover") && hsh.readme_text().contains("CC BY-SA") && hsh.readme_text().contains("fakultät"), "{}", hsh.readme_text());
    // every archive an entry downloads is pinned by its checksum (a TeX Live package downloads none)
    for e in entries {
        assert!(e.upstream.ctan.is_some() || e.upstream.sha256.is_some(), "{} pins its archive", e.id);
    }
    assert_eq!(catalogue::entry("mitthesis").unwrap().upstream.ctan.as_deref(), Some("mitthesis"));
    assert!(catalogue::entry("nothing").is_none());
    let packages = catalogue::packages();
    assert!(packages.contains(&"glossaries") && packages.contains(&"mitthesis") && packages.windows(2).all(|w| w[0] < w[1]), "sorted, without duplicates: {packages:?}");
}

// spec: TEX-080, EXT-273
#[test]
fn ext_273_the_recipe_of_an_entry_carries_every_field_a_set_is_made_of() {
    let tuda = catalogue::entry("tuda").unwrap();
    let r = tuda.recipe().unwrap();
    assert_eq!((r.id.as_str(), r.name.as_str(), r.signature.as_deref(), r.version_class.as_deref(), r.logo_file.as_deref(), r.adapter), ("tuda", tuda.name(), Some("tudapub.cls"), Some("tudapub"), Some("tuda_logo"), false));
    assert_eq!((r.version, r.kinds.len(), r.readme.as_str()), (tuda.version(), 11, tuda.readme_text().as_str()));
    assert_eq!(toml::from_str::<SetSettings>(&r.settings).unwrap(), tuda.settings, "the settings go as the text a set's settings.toml has");
    let hsh = catalogue::entry("hsh-thesis").unwrap().recipe().unwrap();
    let accent = hsh.accent.as_ref().unwrap();
    assert_eq!((hsh.adapter, hsh.copy.is_empty(), hsh.wrappers.len(), hsh.starters.is_empty(), accent.label.as_str(), accent.options.len()), (true, false, 1, false, "Fakultät", 7));
    // the entry that needs docstrip from its `ins` list and one that is a TeX Live package
    assert_eq!(catalogue::entry("tudscr").unwrap().recipe().unwrap().ins, ["tex/tudscr/tudscr.ins"]);
    assert_eq!(catalogue::entry("mitthesis").unwrap().recipe().unwrap().packages.len(), catalogue::entry("mitthesis").unwrap().upstream.packages.len());
    // every entry of the catalogue makes a recipe that the protocol accepts
    for e in catalogue::entries() {
        e.recipe().unwrap_or_else(|why| panic!("{}: {why}", e.id));
    }
}

// spec: TEX-080, EXT-273
#[test]
fn ext_273_a_set_that_is_no_entry_is_recognised_from_the_recipes_of_the_entries_with_a_signature() {
    let known = catalogue::recognisable();
    assert_eq!(known.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["tuda"], "only an entry with a signature file can be recognised");
    assert_eq!(known[0], catalogue::entry("tuda").unwrap().recipe().unwrap());
    // what is sent stays within what a request may carry
    assert!(known.len() <= shale_source_protocol::MAX_RECIPES && known.iter().map(shale_source_protocol::TemplateRecipe::text_bytes).sum::<usize>() <= shale_source_protocol::MAX_RECIPE_BYTES);
}

// spec: TEX-080
#[test]
fn tex_080_an_entry_that_is_broken_is_refused() {
    let good = *catalogue::raw().iter().find(|r| r.id == "hsh-thesis").unwrap();
    assert!(Entry::parse(&good).is_ok());
    let upstream = good.upstream;
    let refused: Vec<(&str, Raw)> = vec![
        ("a name that is no folder", Raw { id: "Bad Id", ..good }),
        ("a repository that is not on github.com", Raw { upstream: leaked(upstream.replace("https://github.com/", "https://gitlab.example/")), ..good }),
        ("an archive without a pinned checksum", Raw { upstream: leaked(upstream.lines().filter(|l| !l.starts_with("sha256")).collect::<Vec<_>>().join("\n")), ..good }),
        ("an upstream.toml that does not parse", Raw { upstream: "name = \"x\"\n", ..good }),
        ("no description", Raw { catalogue: "licence = \"MIT\"\n", ..good }),
        ("an unknown key", Raw { catalogue: leaked(format!("{}\nunknown = 1\n", good.catalogue.replace("[accent]", "extra = 1\n[accent]"))), ..good }),
        ("an accent that is not one of the options", Raw { settings: "accent = \"9\"\n", ..good }),
        ("kinds that use the accent and no accent to start with", Raw { catalogue: "description = \"d\"\nlicence = \"l\"\n", settings: "accent = \"\"\n", ..good }),
        ("no document kind", Raw { kinds: &[], ..good }),
        ("a kind that does not parse", Raw { kinds: &[("thesis", "name = 1")], ..good }),
        ("a wrapper in a folder", Raw { wrappers: &[("tex/a.sty", "x")], ..good }),
        ("a wrapper that upstream also copies", Raw { upstream: leaked(upstream.replace("tex/abschlussarbeiten/tex\"", "tex/hsh-thesis.sty\"")), ..good }),
        ("a logo file that is no name", Raw { catalogue: leaked(format!("logo_file = \"a b\"\n{}", good.catalogue)), ..good }),
        ("settings that do not check", Raw { settings: "accent = \"4 4\"\n", ..good }),
    ];
    for (what, raw) in refused {
        assert!(Entry::parse(&raw).is_err(), "{what} is refused");
    }
    // the person's name and department never ship
    let with_name = Entry::parse(&Raw { settings: "accent = \"4\"\nauthor = \"Jane Doe\"\ndepartment = \"X\"\n", ..good }).unwrap();
    assert!(with_name.settings.author.is_empty() && with_name.settings.department.is_empty());
}

/// The 11 kinds of the TU Darmstadt entry, for tests of the writer, the sets and the dialogs.
pub(super) fn tuda_kinds() -> &'static [(&'static str, &'static str)] {
    &catalogue::entry("tuda").unwrap().kinds
}

// spec: TEX-100
#[test]
fn tex_100_the_required_only_run_sets_only_the_required_fields_and_gives_no_subtitle_or_date() {
    let kind = KindManifest::parse(
        "name = \"x\"\nmapping = \"book\"\nclass = \"scrbook\"\n[[fields]]\nkey = \"title\"\ncommand = \"title\"\nrequired = true\n[[fields]]\nkey = \"betreuer\"\ncommand = \"Betreuer\"\nrequired = true\n[[fields]]\nkey = \"matr\"\ncommand = \"Matr\"\n[[fields]]\nkey = \"type\"\ncommand = \"Type\"\nchoices = [\"BA\", \"SA\"]\n",
    )
    .unwrap();
    let filled = fill_required_fields(&kind);
    assert_eq!(filled.keys().map(String::as_str).collect::<Vec<_>>(), vec!["betreuer"], "only the required field the front matter does not give");
    let note = required_note();
    assert!(note.contains("title: ") && note.contains("author: ") && !note.contains("subtitle:") && !note.contains("date:"));
    assert!(note.contains("# Einleitung"), "the body is the sample's");
}

// spec: TEX-100
#[test]
fn tex_100_a_page_that_says_an_error_text_or_a_fixed_year_is_found() {
    assert!(empty_field_problems("Master thesis, Hagenberg", 2026).is_empty());
    assert_eq!(empty_field_problems("Place of study not specified!", 2026).len(), 1);
    assert_eq!(empty_field_problems("Year of submission: 2029", 2026).len(), 1);
    assert!(empty_field_problems("Year of submission: 2027", 2026).is_empty(), "the next year may come from a rolled-over date");
    assert!(empty_field_problems("Year of submission: 2029", 2029).is_empty());
    assert_eq!(empty_field_problems("Thema B:", 2026).len(), 1);
    assert!((2026..2200).contains(&current_year()));
}

// spec: TEX-108
#[test]
fn tex_108_the_sample_has_a_sharp_s_in_its_last_heading_and_in_the_bibliography_and_a_capital_ss_is_found() {
    let last = SAMPLE_NOTE.lines().rfind(|l| l.starts_with("# ")).unwrap();
    assert!(last.contains("Größe") && last.contains("Maße"), "the last heading: {last}");
    assert!(SAMPLE_NOTE.contains("[@weiss2020]") && SAMPLE_BIB.contains("@book{weiss2020"), "the cited entry");
    assert!(SAMPLE_BIB.contains("Größe der Maße") && SAMPLE_BIB.contains("Straßenkunde"));
    assert!(sharp_s_problems("Die Größe, die Maße").is_empty());
    assert_eq!(sharp_s_problems("Gr\u{f6} SSe der Ma SSe").len(), 2, "a word split by the glyph runs is found");
    for (page, word) in [("Anhang: GröSSe", "GröSSe"), ("Die MaSSe", "MaSSe"), ("StraSSenkunde", "StraSSe")] {
        assert_eq!(sharp_s_problems(page), vec![format!("\"{word}\" for a ß")], "{page}");
    }
}

/// The kind `kind_id` of the fixture `id`, read from `crates/shale-addon-latex/sets/`.
fn fixture_kind(id: &str, kind_id: &str) -> KindManifest {
    let root = fixtures_dir();
    read_set(id, &root.join(id)).unwrap().kinds.into_iter().find(|(k, _)| k == kind_id).unwrap_or_else(|| panic!("{id} has no kind {kind_id}")).1
}

// spec: TEX-101, TEX-102
#[test]
fn tex_101_no_kind_of_the_catalogue_has_a_default_that_is_a_year() {
    let root = fixtures_dir();
    let mut seen = 0;
    for id in fixture_ids(&root) {
        for (kind_id, kind) in read_set(&id, &root.join(&id)).unwrap().kinds {
            for f in &kind.fields {
                let chars: Vec<char> = f.default.chars().collect();
                let year = chars.windows(4).any(|w| w.iter().all(char::is_ascii_digit) && (w[0] == '1' || w[0] == '2'));
                assert!(!year, "{id}/{kind_id}: the default of {} ({:?}) has a fixed year", f.key, f.default);
                seen += 1;
            }
        }
    }
    assert!(seen > 50, "the fields of every fixture were looked at");
}

// spec: TEX-101
#[test]
fn tex_101_the_fields_a_template_cannot_do_without_are_required() {
    // the templates print an error text, a lone label or a broken sentence for each of these
    let needed: &[(&str, &[&str])] = &[
        ("hagenberg", &["programme", "place", "reviewer"]),
        ("hsh-thesis", &["department", "programme"]),
        ("mitthesis", &["department", "degree", "reviewer", "reviewer_title"]),
        ("iodhbwm", &["course"]),
        ("uni-stuttgart-dissertation", &["birthplace", "faculty", "department", "reviewer", "second_reviewer", "examdate"]),
    ];
    for (id, keys) in needed {
        let kind = fixture_kind(id, "thesis");
        for key in *keys {
            let field = kind.fields.iter().find(|f| f.key == *key).unwrap_or_else(|| panic!("{id}: no field {key}"));
            assert!(field.required, "{id}: {key} is required");
        }
    }
    // and the ones that may stay empty are not
    for (id, key) in [("hsh-thesis", "group"), ("hsh-thesis", "matrikelnummer"), ("mitthesis", "acceptor"), ("hagenberg", "subtitle")] {
        let kind = fixture_kind(id, "thesis");
        if let Some(field) = kind.fields.iter().find(|f| f.key == key) {
            assert!(!field.required, "{id}: {key} may stay empty");
        }
    }
}

// spec: TEX-102
#[test]
fn tex_102_iodhbwm_has_a_subtitle_and_its_own_second_topic() {
    let kind = fixture_kind("iodhbwm", "thesis");
    let command = |key: &str| kind.fields.iter().find(|f| f.key == key).and_then(|f| f.command.clone());
    assert_eq!(command("subtitle").as_deref(), Some("DhbwSubtitle"), "the subtitle follows the title");
    assert_eq!(command("second_title").as_deref(), Some("DhbwSecondTitle"), "Thema B is a field of its own");
}

// spec: TEX-103
#[test]
fn tex_103_the_kinds_whose_class_loads_hyperref_without_options_hide_the_frames_of_links() {
    for id in ["tudothesis", "scientific-thesis", "tudscr", "uni-stuttgart-dissertation"] {
        let kind = fixture_kind(id, "thesis");
        assert!(kind.before_class.iter().any(|l| l.contains("PassOptionsToPackage{hidelinks}{hyperref}")), "{id}: links have no frames");
    }
}

// spec: TEX-104
#[test]
fn tex_104_the_wrappers_that_end_a_cover_with_a_blank_page_or_list_the_contents_in_themselves_say_otherwise() {
    let wrapper = |id: &str, file: &str| std::fs::read_to_string(fixtures_dir().join(id).join("tex").join(file)).unwrap();
    assert!(wrapper("scientific-thesis", "sthesis-shale.sty").contains("\\vskip 2cm"), "the affirmation is not pushed to a page of its own");
    assert!(wrapper("kaobook", "kaobook-shale.sty").contains("\\unsettoc{toc}{totoc}"), "the contents are not listed in themselves");
    assert!(wrapper("hagenberg", "hgb-shale.sty").contains("\\AtBeginDocument{\\frontmatter}"), "the affidavit is front matter");
    let dissertation = fixture_kind("uni-stuttgart-dissertation", "thesis");
    assert!(dissertation.preamble.iter().any(|l| l.contains("\\let\\cleardoublepage\\clearpage")), "no blank page after the title page");
    assert!(!fixture_kind("mitthesis", "thesis").options.iter().any(|o| o == "twoside"), "MIT's thesis is one-sided");
}

// spec: TEX-106
#[test]
fn tex_106_the_hsh_thesis_wrapper_loads_the_latin_modern_fonts_as_opentype_so_that_the_sharp_s_prints() {
    let wrapper = std::fs::read_to_string(fixtures_dir().join("hsh-thesis").join("tex").join("hsh-thesis.sty")).unwrap();
    assert!(wrapper.contains("\\usepackage{fontspec}"), "fontspec is not loaded");
    assert!(wrapper.contains("\\setmainfont{Latin Modern Roman}"), "the main font is T1's");
    assert!(wrapper.contains("\\setsansfont{Latin Modern Sans}") && wrapper.contains("\\setmonofont{Latin Modern Mono}"), "the sans or mono font is T1's");
}

/// The manifest of the tuda kind `id`.
fn tuda_kind(id: &str) -> (String, KindManifest) {
    let text = tuda_kinds().iter().find(|(k, _)| *k == id).unwrap_or_else(|| panic!("tuda has no kind {id}")).1;
    (text.to_string(), KindManifest::parse(text).unwrap_or_else(|e| panic!("{id}: {e}")))
}

// spec: TEX-093, TEX-094
#[test]
fn tex_093_the_one_page_kinds_of_tuda_have_limits_and_the_others_have_none() {
    for (id, pages) in [("poster", 1), ("sciposter", 1), ("announcement", 1), ("leaflet", 2)] {
        let (_, k) = tuda_kind(id);
        assert!(k.max_words >= 100, "{id}: a word limit");
        assert_eq!(k.max_pages, pages, "{id}");
    }
    for id in ["pub", "report", "exercise", "thesis", "phd", "beamer", "letter"] {
        let (_, k) = tuda_kind(id);
        assert_eq!((k.max_words, k.max_pages), (0, 0), "{id}: no limit");
    }
}

// spec: TEX-095
#[test]
fn tex_095_the_contents_of_the_tuda_documents_with_sections_have_a_number_column_that_grows() {
    for id in ["pub", "report", "exercise", "thesis", "phd"] {
        let (_, k) = tuda_kind(id);
        let line = k.preamble.iter().find(|l| l.contains("DeclareTOCStyleEntries[dynnumwidth]")).unwrap_or_else(|| panic!("{id}: dynnumwidth"));
        assert!(line.contains("section,subsection,subsubsection"), "{id}: {line}");
        assert_eq!(line.contains("chapter,"), k.mapping == Mapping::Book, "{id}: a chapter entry only where there are chapters");
    }
}

// spec: TEX-096
#[test]
fn tex_096_the_doctoral_cover_follows_the_language_of_the_document() {
    let (_, k) = tuda_kind("phd");
    let joined = k.preamble.join("\n");
    // only an English document gets the English cover: `{lang}` is `en` or `de` from the settings
    assert!(joined.contains("\\str_if_eq:nnT {{lang}} {en}"), "{joined}");
    assert!(joined.contains("cmd/maketitle/before") && joined.contains("\\bool_gset_false:N\\g__ptxcd_dr_bool") && joined.contains("cmd/maketitle/after") && joined.contains("Doctor~of~Natural~Sciences"), "{joined}");
    let english = SetSettings { language: Language::En, ..SetSettings::default() };
    let german = SetSettings { language: Language::De, ..SetSettings::default() };
    let line = k.preamble.iter().find(|l| l.contains("str_if_eq")).unwrap();
    assert!(k.preamble_lines(&english).iter().any(|l| l.contains("\\str_if_eq:nnT {en} {en}")), "{line}");
    assert!(k.preamble_lines(&german).iter().any(|l| l.contains("\\str_if_eq:nnT {de} {en}")), "{line}");
}

// spec: TEX-097
#[test]
fn tex_097_the_tuda_poster_has_its_logo_in_the_head_and_makes_room_for_the_department_logo() {
    let (_, k) = tuda_kind("poster");
    assert!(k.options.contains(&"logo=head".to_string()) && !k.options.iter().any(|o| o == "logo=body"), "{:?}", k.options);
    assert!(k.department_logo.iter().any(|l| l.contains("cmd/maketitle/after") && l.contains("\\vspace*{\\c_ptxcd_logoheight_dim}")), "{:?}", k.department_logo);
}
