//! The user guide vault (`docs/userguide`, DEV-018) keeps up with the program: every feature
//! section of `docs/FEATURES.md` has a guide note, every setting is in the settings reference,
//! and the guide is a good vault itself (no red links, no missing pictures).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn guide() -> PathBuf {
    root().join("docs/userguide")
}

/// Every file of the guide (folders that start with a dot are Shale's own and skipped).
fn guide_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')) {
            continue;
        }
        if path.is_dir() {
            guide_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn notes() -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    guide_files(&guide(), &mut files);
    files.into_iter().filter(|p| p.extension().is_some_and(|e| e == "md")).map(|p| (p.clone(), fs::read_to_string(p).unwrap())).collect()
}

/// The values of the `features:` list in the front matter of a note.
fn features_of(text: &str) -> Vec<String> {
    let Some(rest) = text.strip_prefix("---\n") else { return vec![] };
    let Some((front, _)) = rest.split_once("\n---\n") else { return vec![] };
    let mut out = vec![];
    let mut inside = false;
    for line in front.lines() {
        if line.starts_with("features:") {
            inside = true;
        } else if inside {
            match line.trim_start().strip_prefix("- ") {
                Some(v) => out.push(v.trim().trim_matches('"').to_string()),
                None => inside = false,
            }
        }
    }
    out
}

/// The `## ` headings of FEATURES.md outside code fences: the feature sections.
fn feature_sections(text: &str) -> Vec<String> {
    let mut fenced = false;
    let mut out = vec![];
    for line in text.lines() {
        if line.starts_with("```") {
            fenced = !fenced;
        } else if !fenced {
            if let Some(h) = line.strip_prefix("## ") {
                out.push(h.trim().to_string());
            }
        }
    }
    out
}

// spec: DEV-018
#[test]
fn dev_018_every_feature_section_of_the_features_doc_has_a_guide_note() {
    let sections = feature_sections(&fs::read_to_string(root().join("docs/FEATURES.md")).unwrap());
    assert!(sections.len() > 10 && sections.iter().any(|s| s == "Git sync"), "the sections of FEATURES.md are read");
    let covered: BTreeSet<String> = notes().iter().flat_map(|(_, t)| features_of(t)).collect();
    let missing: Vec<&String> = sections.iter().filter(|s| !covered.contains(*s)).collect();
    assert!(missing.is_empty(), "docs/FEATURES.md has sections without a note in docs/userguide (add the note, with the exact heading in its front matter `features:` list): {missing:?}");
    let unknown: Vec<&String> = covered.iter().filter(|c| !sections.contains(c)).collect();
    assert!(unknown.is_empty(), "a guide note claims a FEATURES.md section that does not exist (renamed?): {unknown:?}");
}

/// The fields (`pub name:`) of `pub struct <name>` in a source file.
fn fields_of(source: &str, name: &str) -> Vec<String> {
    let start = source.find(&format!("pub struct {name} {{")).unwrap_or_else(|| panic!("struct {name} not found"));
    let mut out = vec![];
    for line in source[start..].lines().skip(1).take_while(|l| *l != "}") {
        if let Some(f) = line.trim().strip_prefix("pub ").and_then(|l| l.split_once(':')).map(|(f, _)| f) {
            out.push(f.to_string());
        }
    }
    out
}

// spec: DEV-018
#[test]
fn dev_018_every_setting_is_in_the_settings_reference() {
    let reference = fs::read_to_string(guide().join("Settings reference.md")).unwrap();
    let mut missing = vec![];
    let mut seen = 0;
    for (file, structs) in [
        ("src/config.rs", &["Config", "MailAccount", "CacheRetention", "ThemeCfg", "SidebarCfg", "RightViewCfg", "InterfaceCfg", "TroubleshootCfg", "WidthsCfg"][..]),
        ("src/vault_state.rs", &["VaultSettings", "SyncSettings", "VaultState", "SavedTab"][..]),
    ] {
        let source = fs::read_to_string(root().join(file)).unwrap();
        for s in structs {
            for f in fields_of(&source, s) {
                // `other` keeps what a newer Shale wrote, `read_only` is a flag of the loaded file, `base` the bytes it was loaded from (CFG-095), and `legacy`
                // (the flattened old per-vault keys) and the `legacy_…` fields only move old values into the vault (CFG-008): none is a setting;
                // `interface`, `troubleshoot` and `widths` are flattened too, their fields (`InterfaceCfg`: `dark_canvas`, `language`; `TroubleshootCfg`: `input_log`;
                // `WidthsCfg`: `left_sidebar_width`, …) are the keys
                if ["other", "read_only", "base", "legacy", "interface", "troubleshoot", "widths"].contains(&f.as_str()) || f.starts_with("legacy_") {
                    continue;
                }
                seen += 1;
                // the key alone, or as the end of a dotted path: `font_size`, `sync.enabled`, `caches.picture_days`, `mail_accounts[].host`
                if !reference.contains(&format!("`{f}`")) && !reference.contains(&format!(".{f}`")) {
                    missing.push(format!("{s}.{f} ({file})"));
                }
            }
        }
    }
    assert!(seen > 50, "the settings fields are read ({seen})");
    assert!(missing.is_empty(), "settings that are not in docs/userguide/Settings reference.md (write the key in backticks, its default and where it is changed): {missing:?}");
}

/// Text without its inline code spans (links in code are examples, not links).
fn without_code(line: &str) -> String {
    line.split('`').enumerate().filter(|(i, _)| i % 2 == 0).map(|(_, s)| s).collect::<Vec<_>>().join(" ")
}

/// The targets of the `[[…]]` links and `![[…]]` embeds of a note, outside code.
fn link_targets(text: &str) -> Vec<String> {
    let mut fenced = false;
    let mut out = vec![];
    for line in text.lines() {
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        for part in without_code(line).split("[[").skip(1) {
            if let Some((inner, _)) = part.split_once("]]") {
                let target = inner.split(['|', '#']).next().unwrap_or("").trim();
                out.push(target.to_string());
            }
        }
    }
    out
}

// spec: DEV-018
#[test]
fn dev_018_the_guide_has_no_red_links_and_every_embedded_picture_exists() {
    let mut files = Vec::new();
    guide_files(&guide(), &mut files);
    // what a link by name finds: the file name, and for notes the name without `.md` (LINK-002), any case
    let names: BTreeSet<String> = files
        .iter()
        .flat_map(|p| {
            let n = p.file_name().unwrap().to_string_lossy().to_lowercase();
            let stem = n.strip_suffix(".md").map(str::to_string);
            [Some(n), stem]
        })
        .flatten()
        .collect();
    let mut red = vec![];
    for (path, text) in notes() {
        for t in link_targets(&text) {
            if !t.is_empty() && !t.contains('/') && !names.contains(&t.to_lowercase()) {
                red.push(format!("[[{t}]] in {}", path.strip_prefix(guide()).unwrap().display()));
            }
        }
    }
    assert!(red.is_empty(), "red links in the user guide (a note or picture is missing): {red:?}");
}

// spec: DEV-018, DEV-007
#[test]
fn dev_018_the_guide_is_a_vault_of_its_own_and_holds_the_screenshots() {
    assert!(guide().join("Start here.md").is_file(), "the start note");
    assert!(!guide().join(".git").exists(), "the guide is no git repository of its own");
    let settings = fs::read_to_string(guide().join(".shale/settings.json")).unwrap();
    assert!(settings.contains("\"enabled\": false"), "git sync of the guide vault is off: it lives inside the Shale repository");
    // the one home of the pictures (DEV-007): no copy next to the recipes
    assert!(guide().join("z_media/screenshots/editor.webp").is_file());
    let stray: Vec<_> = fs::read_dir(root().join("docs/screenshots")).unwrap().filter_map(|e| e.ok()).filter(|e| e.path().extension().is_some_and(|x| x == "png" || x == "webp")).collect();
    assert!(stray.is_empty(), "pictures belong in docs/userguide/z_media/screenshots, not in docs/screenshots: {stray:?}");
}

/// The levels of the ATX headings of a note, outside front matter, code fences and math blocks.
fn heading_levels(text: &str) -> Vec<usize> {
    let body = match text.strip_prefix("---\n").and_then(|r| r.split_once("\n---\n")) {
        Some((_, body)) => body,
        None => text,
    };
    let mut fence: Option<&str> = None;
    let mut math = false;
    let mut out = vec![];
    for line in body.lines() {
        let t = line.trim_start();
        if let Some(open) = fence {
            if t.starts_with(open) {
                fence = None;
            }
        } else if math {
            if t.starts_with("$$") {
                math = false;
            }
        } else if t.starts_with("```") {
            fence = Some("```");
        } else if t.starts_with("~~~") {
            fence = Some("~~~");
        } else if t.starts_with("$$") {
            // a one-line `$$ … $$` block opens and closes at once
            math = t.matches("$$").count() == 1;
        } else {
            let hashes = line.chars().take_while(|c| *c == '#').count();
            if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
                out.push(hashes);
            }
        }
    }
    out
}

// spec: DEV-018
#[test]
fn dev_018_the_headings_of_every_guide_note_start_at_level_1_and_skip_no_level() {
    let mut bad = vec![];
    let mut with_headings = 0;
    for (path, text) in notes() {
        let levels = heading_levels(&text);
        if levels.is_empty() {
            continue;
        }
        with_headings += 1;
        let name = path.strip_prefix(guide()).unwrap().display().to_string();
        if levels.iter().min() != Some(&1) {
            bad.push(format!("{name}: the highest heading is level {}, not 1", levels.iter().min().unwrap()));
        }
        // a heading may be at most one level deeper than the one before it
        let mut prev = levels[0];
        for l in &levels {
            if *l > prev + 1 {
                bad.push(format!("{name}: a level {l} heading follows level {prev}"));
                break;
            }
            prev = *l;
        }
    }
    assert!(with_headings > 10, "the headings of the guide are read ({with_headings})");
    assert!(bad.is_empty(), "headings of the user guide must start at level 1 and skip no level: {bad:?}");
}

// spec: EDIT-153
#[test]
fn edit_153_the_guide_has_a_note_for_the_formula_builder_and_its_screenshot() {
    let note = fs::read_to_string(guide().join("Formulas and the formula builder.md")).unwrap();
    for part in ["Formula…", "note.formula", "Symbols", "Structures", "placeholder", "Tab", "Shift+Tab", "Insert as LaTeX", "Insert as SVG", "rewrites that file in place", "formula SVG", "ordinary image", "![[formula-builder.webp]]"] {
        assert!(note.contains(part), "the note of the formula builder says {part:?}");
    }
    for part in ["Copy as text", "Copy as image", "Edit formula…", "Used in", "Finding a formula in the search", "finds a formula SVG by the TeX inside it"] {
        assert!(note.contains(part), "the note of the formula builder says {part:?}");
    }
    assert!(fs::read_to_string(guide().join("Start here.md")).unwrap().contains("[[Formulas and the formula builder]]"), "the start note links it");
    assert!(fs::read_to_string(guide().join("Editor.md")).unwrap().contains("[[Formulas and the formula builder]]"), "the editor note links it");
    assert!(guide().join("z_media/screenshots/formula-builder.webp").is_file(), "the picture of the open builder");
    let recipes = fs::read_to_string(root().join("docs/screenshots/recipes.conf")).unwrap();
    assert!(recipes.contains("[formula-builder]"), "a recipe makes the picture");
    let features = fs::read_to_string(root().join("docs/FEATURES.md")).unwrap();
    assert!(features.contains("z_media/screenshots/formula-builder.webp") && features.contains("EDIT-147"), "FEATURES shows the picture");
    assert!(fs::read_to_string(root().join("README.md")).unwrap().contains("formula builder"));
    assert!(fs::read_to_string(guide().join("Keyboard shortcuts.md")).unwrap().contains("`note.formula`"), "the keys reference lists the action");
}

// spec: EDIT-141
#[test]
fn edit_141_the_guide_has_a_note_for_find_and_replace_and_its_screenshot() {
    let note = fs::read_to_string(guide().join("Find and replace in a note.md")).unwrap();
    for part in [
        "Ctrl+F",
        "Ctrl+H",
        "F3",
        "Cmd+F",
        "Cmd+Option+F",
        "Cmd+G",
        "Match case",
        "Whole word",
        "Regular expression",
        "In selection",
        "Replace all",
        "one undo step",
        "`$1`",
        "${name}",
        "note.replace",
        "Editor",
        "`/`, `n` and `N`",
        "![[find-bar.webp]]",
    ] {
        assert!(note.contains(part), "the note of find and replace says {part:?}");
    }
    assert!(fs::read_to_string(guide().join("Start here.md")).unwrap().contains("[[Find and replace in a note]]"), "the start note links it");
    assert!(fs::read_to_string(guide().join("Editor.md")).unwrap().contains("[[Find and replace in a note]]"), "the editor note links it");
    assert!(guide().join("z_media/screenshots/find-bar.webp").is_file(), "the picture of the open bar");
    let recipes = fs::read_to_string(root().join("docs/screenshots/recipes.conf")).unwrap();
    assert!(recipes.contains("[find-bar]"), "a recipe makes the picture");
    let features = fs::read_to_string(root().join("docs/FEATURES.md")).unwrap();
    assert!(features.contains("z_media/screenshots/find-bar.webp") && features.contains("## Find and replace in a note"), "FEATURES shows the picture");
    assert!(fs::read_to_string(root().join("README.md")).unwrap().contains("Find and replace in the open note"));
    let keys = fs::read_to_string(guide().join("Keyboard shortcuts.md")).unwrap();
    assert!(keys.contains("Ctrl+H (macOS: Cmd+Opt+F)") && keys.contains("Ctrl+F, F3 / Shift+F3"), "the keys reference lists find and replace");
}

// spec: CHAT-014
#[test]
fn chat_014_the_guide_has_a_page_for_matrix_at_northfield_university_that_chat_and_start_here_link() {
    let page = fs::read_to_string(guide().join("Matrix at Northfield University.md")).unwrap();
    for part in
        ["matrix.northfield.example", "login.northfield.example", "recovery key", "Never choose \"reset\"", "Archive this room automatically", "Sign out", "Matrix in general", "Sign in with the older single", "Read-only", "on by default"]
    {
        assert!(page.contains(part), "the page says {part:?}");
    }
    for note in ["Chat.md", "Start here.md", "Glossary.md"] {
        assert!(fs::read_to_string(guide().join(note)).unwrap().contains("[[Matrix at Northfield University]]"), "{note} links the page");
    }
    assert!(fs::read_to_string(root().join("README.md")).unwrap().contains("It is the Matrix add-on"), "the README names the add-on");
}

// spec: DEV-048
#[test]
fn dev_048_the_glossary_links_every_note_that_names_a_feature() {
    let all = notes();
    let note = |name: &str| all.iter().find(|(p, _)| p.file_name().is_some_and(|n| n == name)).unwrap_or_else(|| panic!("docs/userguide/{name}")).1.clone();
    let links: BTreeSet<String> = link_targets(&note("Glossary.md")).into_iter().collect();
    let missing: Vec<String> = all.iter().filter(|(_, t)| !features_of(t).is_empty()).map(|(p, _)| p.file_stem().unwrap().to_string_lossy().to_string()).filter(|n| !links.contains(n)).collect();
    assert!(missing.is_empty(), "the Glossary does not link these notes, which name features in their front matter: {missing:?}");
    for entry in ["Start here.md", "Keyboard shortcuts.md"] {
        assert!(link_targets(&note(entry)).iter().any(|t| t == "Glossary"), "{entry} does not link the Glossary");
    }
}

// spec: DEV-059
#[test]
fn dev_059_the_guide_has_a_sample_thesis_and_a_note_that_explains_it() {
    let sample = guide().join("Thesis sample");
    let read = |name: &str| fs::read_to_string(sample.join(name)).unwrap_or_else(|e| panic!("Thesis sample/{name}: {e}"));
    // the top note has the properties of the thesis and the blocks and markers of the lists
    let top = read("Thesis sample.md");
    for want in ["bibliography: sample.bib", "language: en", "```abbreviations", "```glossary", "<!-- shale: list-of-abbreviations -->", "<!-- shale: list-of-glossary -->"] {
        assert!(top.contains(want), "the top note has {want:?}");
    }
    // the parts: front matter, an appendix, three chapters with the features of the thesis syntax
    for (name, part) in [("Abstract.md", "abstract"), ("Declaration.md", "declaration"), ("About this sample.md", "preface"), ("Appendix A.md", "appendix")] {
        assert!(read(name).contains(&format!("thesis-part: {part}")), "{name} is {part}");
    }
    let chapters: String = ["01 Introduction.md", "02 Method.md", "03 Results.md"].iter().map(|n| read(n)).collect();
    for want in [
        "[@knuth1984, p. 97]",
        "[see @ahrens2017]",
        "[@knuth1984; @lamport1994]",
        "[-@knuth1984]",
        "{#fig:speed}",
        "{#tbl:summary}",
        "{#eq:speed}",
        "{#sec:method}",
        "@fig:speed",
        "@tbl:summary",
        "@eq:speed",
        "@sec:method",
        "@abbr:pdf",
        "@gls:vault",
    ] {
        assert!(chapters.contains(want), "the chapters use {want}");
    }
    assert!(!chapters.to_lowercase().contains("lorem ipsum"), "real sample content");
    assert!(sample.join("thesis-sample-speed.png").is_file() && read("sample.bib").matches("\n@").count() + 1 >= 4, "the picture and the bibliography");
    // the note links the sample and is linked from the start note, the editor, the PDF note and the glossary
    let note = fs::read_to_string(guide().join("Writing a thesis.md")).unwrap();
    for part in ["[[Thesis sample]]", "![[thesis-sample-reading.webp]]", "![[thesis-sample-bar.webp]]", "Thesis (KOMA-Script)", "TU Darmstadt", "Word", "Limits", "thesis bar"] {
        assert!(note.contains(part), "the note Writing a thesis says {part:?}");
    }
    for entry in ["Start here.md", "Editor.md", "PDF.md", "Glossary.md"] {
        assert!(link_targets(&fs::read_to_string(guide().join(entry)).unwrap()).iter().any(|t| t == "Writing a thesis"), "{entry} links Writing a thesis");
    }
    for picture in ["thesis-sample-reading", "thesis-sample-bar"] {
        assert!(guide().join(format!("z_media/screenshots/{picture}.webp")).is_file(), "the picture {picture}");
        assert!(fs::read_to_string(root().join("docs/screenshots/recipes.conf")).unwrap().contains(&format!("[{picture}]")), "a recipe makes {picture}");
    }
}

// spec: EDIT-163
#[test]
fn edit_163_the_guide_has_a_note_on_callouts_with_every_type_and_it_is_linked() {
    let all = notes();
    let note = |name: &str| all.iter().find(|(p, _)| p.file_name().is_some_and(|n| n == name)).unwrap_or_else(|| panic!("docs/userguide/{name}")).1.clone();
    let callouts = note("Callouts.md");
    for kind in ["note", "abstract", "info", "todo", "tip", "success", "question", "warning", "failure", "danger", "bug", "example", "quote"] {
        assert!(callouts.lines().any(|l| l.starts_with(&format!("> [!{kind}]"))), "the note shows a live {kind} callout");
    }
    for alias in ["summary", "tldr", "hint", "important", "check", "done", "help", "faq", "caution", "attention", "fail", "missing", "error", "cite"] {
        assert!(callouts.contains(&format!("`{alias}`")), "the note lists the alias {alias}");
    }
    assert!(callouts.contains("Folding changes the file"), "the note says folding writes the file");
    for pic in ["callouts-reading.webp", "callouts-editor.webp"] {
        assert!(callouts.contains(&format!("![[{pic}]]")), "the note embeds {pic}");
    }
    for entry in ["Start here.md", "Editor.md", "Reading view.md", "Glossary.md"] {
        assert!(link_targets(&note(entry)).iter().any(|t| t == "Callouts"), "{entry} does not link Callouts");
    }
}

// spec: EDIT-162
#[test]
fn edit_162_the_guide_explains_the_custom_types_and_the_settings_reference_lists_the_key() {
    let all = notes();
    let note = |name: &str| all.iter().find(|(p, _)| p.file_name().is_some_and(|n| n == name)).unwrap_or_else(|| panic!("docs/userguide/{name}")).1.clone();
    let callouts = note("Callouts.md");
    for part in ["# Your own types", "Settings → Vault → Callout types", "callout_types", "built-in types always win", "Add a type"] {
        assert!(callouts.contains(part), "the note Callouts says {part:?}");
    }
    assert!(note("Settings reference.md").contains("`callout_types`") && note("Settings reference.md").contains("[[Callouts#Your own types]]"));
    assert!(link_targets(&note("Vault settings.md")).iter().any(|t| t == "Callouts"));
}

// spec: CLIP-069
#[test]
fn clip_069_the_guide_has_a_web_clipper_note_with_its_pictures_and_the_settings_reference_lists_the_keys() {
    let note = fs::read_to_string(guide().join("Web clipper.md")).unwrap();
    for part in [
        "Installing it",
        "Browsers for the web clipper",
        "Readable images only",
        "All images",
        "Where clips go",
        "clip vault",
        "clip folder",
        "What a clip contains",
        "Left out, always",
        "Firefox and Chrome differ in the context menu",
        "greyed out in Firefox",
        "hidden in Chromium-based browsers",
        "Save page to Shale with Import dialog",
        "Show the Import dialog",
        "Paste as Markdown",
        "![[clipper-settings.webp]]",
        "![[web-clip-note.webp]]",
        "![[web-clip-modes.webp]]",
    ] {
        assert!(note.contains(part), "the note Web clipper says {part:?}");
    }
    // linked from where people start, from the notes it builds on, and by the glossary
    for from in ["Start here.md", "Import.md", "Background work.md", "Glossary.md", "Settings reference.md"] {
        assert!(link_targets(&fs::read_to_string(guide().join(from)).unwrap()).iter().any(|t| t == "Web clipper"), "{from} links the note Web clipper");
    }
    // the settings reference lists the clip target, its revision and the per-vault setting
    let reference = fs::read_to_string(guide().join("Settings reference.md")).unwrap();
    for key in ["`clipper.vault`", "`clipper.folder`", "`clipper.rev`", "`clipper.show_import_dialog`", "Browsers for the web clipper"] {
        assert!(reference.contains(key), "the settings reference lists {key}");
    }
    // the pictures: their files, their recipes and FEATURES.md show them
    let recipes = fs::read_to_string(root().join("docs/screenshots/recipes.conf")).unwrap();
    let features = fs::read_to_string(root().join("docs/FEATURES.md")).unwrap();
    for picture in ["clipper-settings", "web-clip-note", "web-clip-modes"] {
        assert!(guide().join(format!("z_media/screenshots/{picture}.webp")).is_file(), "the picture {picture}.webp");
        assert!(recipes.contains(&format!("[{picture}]")), "a recipe makes {picture}");
        assert!(features.contains(&format!("screenshots/{picture}.webp")), "FEATURES shows {picture}");
    }
}

// spec: CLIP-070
#[test]
fn clip_070_the_known_limits_are_in_the_guide_and_on_the_settings_page_of_the_extension() {
    let note = fs::read_to_string(guide().join("Web clipper.md")).unwrap();
    let page = fs::read_to_string(root().join("extension/settings.html")).unwrap();
    for limit in ["iframes", "canvas", "closed shadow roots", "Flatpak", "Snap", "keypad that shows its digits as ordinary text", "Form fields are never saved"] {
        assert!(note.contains(limit), "the guide names the limit {limit:?}");
        assert!(page.contains(limit), "the settings page names the limit {limit:?}");
    }
    // the way to make Firefox as a Snap work is in the guide (the preference), the page only says that it works
    assert!(note.contains("widget.use-xdg-desktop-portal.native-messaging"));
}

/// The one picture of the guide that stays a PNG: the figure of the sample thesis, which is exported to Word (DEV-007).
const PNG_EXCEPTION: &str = "Thesis sample/thesis-sample-speed.png";

/// The pictures of the guide: every file with a picture extension below `docs/userguide`.
fn guide_pictures() -> Vec<PathBuf> {
    let mut files = Vec::new();
    guide_files(&guide(), &mut files);
    files.retain(|p| p.extension().is_some_and(|e| ["png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff"].contains(&e.to_string_lossy().to_lowercase().as_str())));
    files.sort();
    files
}

/// The chunks of a WebP file as (four-character code, payload); panics when it is no RIFF WebP file.
fn webp_chunks(path: &Path) -> Vec<([u8; 4], Vec<u8>)> {
    let bytes = fs::read(path).unwrap();
    assert!(bytes.len() >= 20 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP", "{} is no WebP file", path.display());
    let mut chunks = Vec::new();
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let end = (at + 8 + size).min(bytes.len());
        chunks.push((bytes[at..at + 4].try_into().unwrap(), bytes[at + 8..end].to_vec()));
        at += 8 + size + (size & 1);
    }
    chunks
}

// spec: DEV-007
#[test]
fn dev_007_every_picture_of_the_guide_is_a_lossless_webp() {
    let pictures = guide_pictures();
    assert!(pictures.len() > 100, "the guide has its pictures");
    let hint = "convert it with `docs/screenshots/regen.sh --encode <file.png>` (lossless WebP, DEV-007)";
    for p in &pictures {
        let rel = p.strip_prefix(guide()).unwrap().display().to_string();
        if p.strip_prefix(guide()).unwrap() == Path::new(PNG_EXCEPTION) {
            // the one picture of a sample that is exported to Word: older Word versions cannot show WebP
            assert!(fs::read(p).unwrap().starts_with(b"\x89PNG"), "{rel} is a PNG file");
            continue;
        }
        assert!(p.extension().is_some_and(|e| e == "webp"), "{rel} is not a WebP picture: {hint}");
        let chunks = webp_chunks(p);
        let first = &chunks[0].0;
        assert!(first == b"VP8L" || first == b"VP8X", "{rel}: the first chunk is {:?}, not VP8L or VP8X: {hint}", String::from_utf8_lossy(first));
        assert!(chunks.iter().any(|(c, _)| c == b"VP8L"), "{rel} is not lossless (no VP8L chunk): {hint}");
        assert!(chunks.iter().all(|(c, _)| c != b"VP8 " && c != b"ANMF"), "{rel} holds a lossy or animated frame: {hint}");
    }
}

// spec: DEV-007
#[test]
fn dev_007_a_picture_of_the_guide_stores_alpha_only_when_a_pixel_is_not_opaque() {
    for p in guide_pictures().into_iter().filter(|p| p.extension().is_some_and(|e| e == "webp")) {
        let chunks = webp_chunks(&p);
        let alpha_flag = match chunks.iter().find(|(c, _)| c == b"VP8X") {
            Some((_, head)) => head[0] & 0x10 != 0,
            // VP8L: the signature byte, then 14 + 14 bits of size and the bit `alpha_is_used`
            None => chunks[0].1[4] & 0x10 != 0,
        };
        if alpha_flag {
            let img = image::open(&p).unwrap().to_rgba8();
            assert!(img.pixels().any(|px| px.0[3] != 255), "{} stores an alpha channel, but every pixel is opaque", p.display());
        }
    }
}

// spec: BUILD-044
#[test]
fn build_044_the_pictures_of_the_guide_cost_at_most_12_mib_and_none_more_than_200_kib() {
    let mut total = 0;
    for p in guide_pictures() {
        let size = fs::metadata(&p).unwrap().len();
        assert!(size <= 200 * 1024, "{} is {size} bytes: a picture of the guide stays below 200 KiB (BUILD-044)", p.display());
        total += size;
    }
    assert!(total <= 12 * 1024 * 1024, "the pictures of the guide are {total} bytes, over the 12 MiB of BUILD-044");
}

/// The size in pixels of a picture of the guide, read from the file header: a WebP (VP8L: 14 bits of width - 1 and
/// of height - 1 after the signature byte; VP8X: 24 bits each at offsets 4 and 7 of the chunk) or the PNG exception (IHDR).
fn picture_size(path: &Path) -> (u32, u32) {
    if path.extension().is_some_and(|e| e == "png") {
        let b = fs::read(path).unwrap();
        return (u32::from_be_bytes(b[16..20].try_into().unwrap()), u32::from_be_bytes(b[20..24].try_into().unwrap()));
    }
    let chunks = webp_chunks(path);
    let (code, p) = &chunks[0];
    if code == b"VP8X" {
        let le24 = |i: usize| u32::from(p[i]) | u32::from(p[i + 1]) << 8 | u32::from(p[i + 2]) << 16;
        (le24(4) + 1, le24(7) + 1)
    } else {
        assert!(code == b"VP8L", "{} is no VP8L or VP8X WebP", path.display());
        let bits = u32::from_le_bytes(p[1..5].try_into().unwrap());
        ((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1)
    }
}

// spec: BUILD-044
#[test]
fn build_044_no_picture_of_the_guide_is_larger_than_1920_by_1200_pixels() {
    for p in guide_pictures() {
        let (w, h) = picture_size(&p);
        assert!(w <= 1920 && h <= 1200, "{} is {w} x {h} pixels: a picture of the guide stays within 1920 x 1200 (BUILD-044); use a smaller `size =` in its recipe or crop it", p.display());
    }
}

/// The `size = WxH` lines of a recipe file as (section, width, height).
fn recipe_sizes(file: &str) -> Vec<(String, u32, u32)> {
    let mut section = String::new();
    let mut out = Vec::new();
    for line in fs::read_to_string(root().join(file)).unwrap().lines() {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.to_string();
        } else if let Some(v) = line.strip_prefix("size = ") {
            let (w, h) = v.trim().split_once('x').unwrap_or_else(|| panic!("{file}: [{section}] size `{v}` is not WxH"));
            out.push((section.clone(), w.parse().unwrap(), h.parse().unwrap()));
        }
    }
    out
}

// spec: BUILD-044
#[test]
fn build_044_no_recipe_asks_for_a_picture_or_a_clip_beyond_its_pixel_limit() {
    let pictures = recipe_sizes("docs/screenshots/recipes.conf");
    assert!(pictures.len() > 20, "the recipes have their sizes");
    for (name, w, h) in pictures {
        assert!(w <= 1920 && h <= 1200, "recipes.conf [{name}] asks for {w}x{h}: a picture stays within 1920x1200 (BUILD-044)");
    }
    let clips = recipe_sizes("docs/screenshots/clips.conf");
    assert!(!clips.is_empty(), "the clip recipes have their sizes");
    for (name, w, h) in clips {
        assert!(w <= 1280 && h <= 720, "clips.conf [{name}] asks for {w}x{h}: a clip is at most 1280x720 (BUILD-044)");
    }
}

// spec: BUILD-044
#[test]
fn build_044_the_clips_and_sounds_of_the_guide_cost_at_most_1_mib_each_and_3_mib_together() {
    let mut files = Vec::new();
    for dir in ["z_media/clips", "z_media/sounds"] {
        let dir = guide().join(dir);
        if dir.is_dir() {
            guide_files(&dir, &mut files);
        }
    }
    assert!(!files.is_empty(), "the guide has clips and sounds");
    let mut total = 0;
    for p in &files {
        let size = fs::metadata(p).unwrap().len();
        assert!(size <= 1024 * 1024, "{} is {size} bytes: a clip or sound of the guide stays below 1 MiB (BUILD-044); make it shorter or smaller", p.display());
        total += size;
    }
    assert!(total <= 3 * 1024 * 1024, "the clips and sounds of the guide are {total} bytes, over the 3 MiB of BUILD-044");
}

// spec: PPL-011
#[test]
fn ppl_011_the_guide_explains_the_colours_of_people_and_the_settings_reference_lists_the_key() {
    let all = notes();
    let note = |name: &str| all.iter().find(|(p, _)| p.file_name().is_some_and(|n| n == name)).unwrap_or_else(|| panic!("docs/userguide/{name}")).1.clone();
    let people = note("Tags and people.md");
    for part in ["# Colours of people", "`colour`", "Automatic", "person-colours.json", "Settings → Vault → Person colours", "`person_colours`"] {
        assert!(people.contains(part), "the note Tags and people says {part:?}");
    }
    assert!(note("Settings reference.md").contains("`person_colours`") && note("Settings reference.md").contains("[[Tags and people#Colours of people]]"));
    assert!(note("Data usage and caches.md").contains("person-colours.json"));
}
