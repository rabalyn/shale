//! The template catalogue test ground against the real LuaLaTeX of the container (TEX-062, TEX-063,
//! #706, #707). Ignored unless asked for, and kept out of the `tex_env` suite of `land.sh` on
//! purpose: that suite is selected by the name filter `tex_env`, and neither this module's path nor
//! the test's name contains it. Run it with `scripts/tex-catalogue.sh run` (`fetch` and `image` come
//! first), see `tests/tex-catalogue/README.md`.
//!
//! One thesis-shaped note (`catalogue_tests.rs::SAMPLE_NOTE`) is exported through every kind of
//! every set under `SHALE_TEX_CATALOGUE` with the real writer and `compile_with_set`, and so is the
//! starter note (`starters/<kind>.md`) of every kind that has one. Every result is collected; the
//! files, the fit matrix and `summary.md` are written to `target/tex-catalogue-out/`.

use super::catalogue_tests::*;
use super::compile_tests::container_engine;
use super::fit::fit;
use super::pdf_text::page_texts;
use super::sets::*;
use super::sets_env_tests::{mounted_root, patient};
use super::writer::*;
use super::writer_tests::vault_in;
use crate::pdf::export::ExportOptions;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The result of one note exported as one kind of one set.
struct Row {
    set: String,
    kind: String,
    /// `sample`, `required` (only the required fields set, TEX-100) or `starter`.
    note: &'static str,
    ok: bool,
    pages: usize,
    error: String,
}

/// A note of the fit matrix: its name, its text and the set and kind it is made for (the sample: none).
type NoteFor = (String, String, Option<(String, String)>);

/// A note to export: `sample` or `starter`, its text and the values of the kind's fields it does not give.
struct Note<'a> {
    label: &'static str,
    text: &'a str,
    given: &'a BTreeMap<String, String>,
}

/// Where the fetched sets are: `SHALE_TEX_CATALOGUE`, else `target/tex-catalogue` (a relative
/// path is the checkout's).
fn catalogue_dir() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest.join(std::env::var("SHALE_TEX_CATALOGUE").unwrap_or_else(|_| "target/tex-catalogue".into()))
}

/// Copy a folder with everything in it (the sets are made by `fetch` from folders of any size).
fn copy_all(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (src, dest) = (entry.path(), to.join(entry.file_name()));
        if entry.file_type().unwrap().is_dir() {
            copy_all(&src, &dest);
        } else {
            std::fs::copy(&src, &dest).unwrap();
        }
    }
}

/// The first line of an error that says what went wrong, without a table's pipes.
fn one_line(text: &str) -> String {
    text.lines().find(|l| !l.trim().is_empty()).unwrap_or("").replace('|', "/").chars().take(200).collect()
}

/// Export `text` as one kind of a set and compile it; the files go to `out` as `<kind><tag>.…`.
fn export_kind(vault: &crate::vault::Vault, set: &SetInfo, kind_id: &str, kind: &KindManifest, out: &Path, n: &Note) -> Row {
    let mut row = Row { set: set.id.clone(), kind: kind_id.to_string(), note: n.label, ok: false, pages: 0, error: String::new() };
    let name = if n.label == "sample" { kind_id.to_string() } else { format!("{kind_id}.{}", n.label) };
    let opts = ExportOptions { toc: true, ..ExportOptions::for_note() };
    let request = Request { vault, rel: Path::new("Beispiel.md"), text: n.text, opts: &opts, set, kind, fields: n.given, fonts: None };
    let doc = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| write(&request))) {
        Ok(Ok(doc)) => doc,
        Ok(Err(e)) => {
            row.error = format!("the writer failed: {}", one_line(&e));
            return row;
        }
        Err(_) => {
            row.error = "the writer panicked".into();
            return row;
        }
    };
    let _ = std::fs::write(out.join(format!("{name}.tex")), &doc.tex);
    let owned: Vec<(&str, &[u8])> = doc.files.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    match compile_with_set(&container_engine(&mounted_root()), set, "main.tex", &doc.tex, &owned, patient()) {
        Ok(compiled) => {
            let pdf = compiled.output.pdf;
            let _ = std::fs::write(out.join(format!("{name}.pdf")), &pdf);
            let texts = page_texts(pdf.clone());
            let _ = std::fs::write(out.join(format!("{name}.log-tail.txt")), compiled.output.warnings.join("\n"));
            row.pages = texts.len();
            row.ok = row.pages > 0;
            if !row.ok {
                row.error = "the PDF has no page".into();
            }
            render(&out.join(format!("{name}.pdf")), &out.join(&name), "1", "3");
            if n.label == "sample" {
                // the sample's title has a ß: a font that reads it as the capital sharp s prints "GröSSe" (TEX-106)
                let found: Vec<String> = texts.iter().take(6).flat_map(|t| sharp_s_problems(t)).collect();
                if !found.is_empty() {
                    row.ok = false;
                    row.error = one_line(&found.join(", "));
                }
            }
            if n.label == "required" {
                // nothing the person left empty may show on a page (TEX-100)
                let found: Vec<String> = texts.iter().take(6).flat_map(|t| empty_field_problems(t, current_year())).collect();
                if !found.is_empty() {
                    row.ok = false;
                    row.error = one_line(&found.join(", "));
                }
            }
        }
        Err(e) => {
            let _ = std::fs::write(out.join(format!("{name}.log-tail.txt")), &e.log_tail);
            let first = e.problems.first().map(|p| format!("{} ({})", p.message, p.missing.clone().unwrap_or_default())).unwrap_or_default();
            row.error = one_line(&if first.is_empty() { e.headline.clone() } else { format!("{}: {first}", e.headline) });
        }
    }
    row
}

/// A page that prints the sample's "Größe" or "Maße" with a capital SS (a T1 font under LuaLaTeX), TEX-106.
fn sharp_s_problems(page: &str) -> Vec<String> {
    ["GröSSe", "MaSSe", "StraSSe"].iter().filter(|w| page.contains(**w)).map(|w| format!("\"{w}\" for a ß")).collect()
}

/// Pictures of the first pages (50 dpi) when `pdftoppm` is there.
fn render(pdf: &Path, prefix: &Path, first: &str, last: &str) {
    let _ = std::process::Command::new("pdftoppm").args(["-r", "50", "-f", first, "-l", last, "-png"]).arg(pdf).arg(prefix).output();
}

// spec: TEX-062, TEX-063, TEX-100, TEX-101, TEX-102, TEX-104, TEX-106
#[test]
#[ignore = "needs the container and the fetched sets: scripts/tex-catalogue.sh fetch, image, run"]
fn tex_catalogue_tex_062_exports_the_sample_note_through_every_kind_of_every_fetched_set() {
    crate::env_lock::hold();
    let fetched = catalogue_dir();
    let only: Vec<String> = std::env::var("SHALE_TEX_CATALOGUE_ONLY").map(|v| v.split(',').filter(|s| !s.is_empty()).map(String::from).collect()).unwrap_or_default();
    let ids: Vec<String> = fixture_ids(&fetched).into_iter().filter(|id| only.is_empty() || only.contains(id)).collect();
    assert!(!ids.is_empty(), "no fetched set in {}: run scripts/tex-catalogue.sh fetch", fetched.display());

    // the sets live in a vault under the folder the container mounts, so the compile finds their files
    let root = test_dir::TestDir::new_in(&mounted_root(), "catalogue");
    let vault = vault_in(&root.join("vault"), &[("Beispiel.md", SAMPLE_NOTE.as_bytes()), ("refs.bib", SAMPLE_BIB.as_bytes()), ("plot.png", &sample_plot())]);
    let out_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tex-catalogue-out");
    let _ = std::fs::remove_dir_all(&out_root);

    let (mut rows, mut failed, mut sets, mut about) = (Vec::<Row>::new(), Vec::<String>::new(), Vec::<(SetInfo, bool)>::new(), Vec::<String>::new());
    // the notes: the sample and every starter, as (name, text, the set/kind it is made for)
    let mut notes: Vec<NoteFor> = vec![("sample".into(), SAMPLE_NOTE.into(), None)];
    for id in &ids {
        let up = Upstream::parse(&std::fs::read_to_string(fetched.join(id).join("upstream.toml")).unwrap()).unwrap_or_else(|e| panic!("{id}: upstream.toml: {e}"));
        let must_pass = up.expect == Expect::Pass;
        about.push(format!("- {id}: {} ({}) {}", up.name, if must_pass { "expect pass" } else { "known-fail" }, up.notes.replace('\n', " ")));
        let dir = root.join("sets").join(id);
        copy_all(&fetched.join(id), &dir);
        let out = out_root.join(id);
        std::fs::create_dir_all(&out).unwrap();
        if fetched.join(id).join("reference.pdf").is_file() {
            render(&fetched.join(id).join("reference.pdf"), &out.join("reference"), "1", "1");
        }
        let set = match read_set(id, &dir) {
            Ok(set) => set,
            Err(e) => {
                rows.push(Row { set: id.clone(), kind: "-".into(), note: "sample", ok: false, pages: 0, error: format!("the set cannot be read: {}", one_line(&e)) });
                if must_pass {
                    failed.push(format!("{id}: the set cannot be read: {e}"));
                }
                continue;
            }
        };
        for problem in &set.problems {
            rows.push(Row { set: id.clone(), kind: "-".into(), note: "sample", ok: false, pages: 0, error: one_line(problem) });
            if must_pass {
                failed.push(format!("{id}: {problem}"));
            }
        }
        for (kind_id, text) in starters(&fetched.join(id)) {
            // the fit of a starter is of the note once its placeholders are filled in (TEX-090)
            notes.push((format!("{id}/{kind_id}.starter"), filled(&text), Some((id.clone(), kind_id))));
        }
        sets.push((set, must_pass));
    }

    for (set, must_pass) in &sets {
        let out = out_root.join(&set.id);
        for (kind_id, kind) in &set.kinds {
            let mut results = vec![export_kind(&vault, set, kind_id, kind, &out, &Note { label: "sample", text: SAMPLE_NOTE, given: &fill_fields(kind) })];
            // only the required fields set, the optional ones empty (TEX-100)
            results.push(export_kind(&vault, set, kind_id, kind, &out, &Note { label: "required", text: &required_note(), given: &fill_required_fields(kind) }));
            if let Some((_, text)) = starters(&fetched.join(&set.id)).into_iter().find(|(k, _)| k == kind_id) {
                // the starter's own vault: its `refs.bib` and the like, not the sample's
                let extra = starter_files(&fetched.join(&set.id));
                let mut files: Vec<(&str, &[u8])> = vec![("Beispiel.md", text.as_bytes())];
                files.extend(extra.iter().map(|(n, b)| (n.as_str(), b.as_slice())));
                let starter_vault = vault_in(&root.join("starter-vault"), &files);
                // a starter's front matter has every field: nothing is filled in
                results.push(export_kind(&starter_vault, set, kind_id, kind, &out, &Note { label: "starter", text: &text, given: &BTreeMap::new() }));
            }
            for row in results {
                println!("{}/{kind_id} ({}): {} ({} pages) {}", set.id, row.note, if row.ok { "ok" } else { "FAIL" }, row.pages, row.error);
                if !row.ok && *must_pass {
                    failed.push(format!("{}/{kind_id} ({}): {}", set.id, row.note, row.error));
                }
                rows.push(row);
            }
        }
    }

    // the fit matrix: every note against every kind of every set
    let columns: Vec<(&SetInfo, &String, &KindManifest)> = sets.iter().flat_map(|(s, _)| s.kinds.iter().map(move |(k, m)| (s, k, m))).collect();
    let mut matrix = String::from("| note |");
    for (s, k, _) in &columns {
        let _ = write!(matrix, " {}/{k} |", s.id);
    }
    matrix.push_str("\n|---|");
    matrix.push_str(&"---|".repeat(columns.len()));
    matrix.push('\n');
    for (name, text, made_for) in &notes {
        let _ = write!(matrix, "| {name} |");
        for (s, k, m) in &columns {
            let result = fit(text, &s.id, k, m, &s.settings);
            let _ = write!(matrix, " {} |", result.text().replace('|', "/"));
            let own = made_for.as_ref().is_some_and(|(ms, mk)| *ms == s.id && mk == *k);
            if own != (result == super::fit::Fit::MadeFor) {
                failed.push(format!("{name} against {}/{k}: {}", s.id, result.text()));
            }
        }
        matrix.push('\n');
    }

    let mut summary = format!("# Template catalogue\n\n{}\n\n## Exports\n\n", about.join("\n"));
    summary.push_str("| set | kind | note | result | pages | first error |\n|---|---|---|---|---|---|\n");
    for r in &rows {
        let _ = writeln!(summary, "| {} | {} | {} | {} | {} | {} |", r.set, r.kind, r.note, if r.ok { "ok" } else { "fail" }, r.pages, r.error);
    }
    let _ = write!(summary, "\n## Fit of a note to a kind\n\n{matrix}");
    std::fs::write(out_root.join("summary.md"), &summary).unwrap();
    println!("{summary}");

    assert!(failed.is_empty(), "see target/tex-catalogue-out/summary.md:\n{}", failed.join("\n"));
}
