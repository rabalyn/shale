//! EXT-075 (#1044, ADR-0056 decision d): no add-on module of the `shale` binary uses another add-on
//! module. The test reads the sources of `src/`, finds every `crate::<path>` (also inside `use
//! crate::{...}` groups) and checks, for each file that belongs to an add-on, that no path names
//! a module of another add-on. A use *of* an add-on by the core (the app, the settings) is not checked
//! here: the core may know its add-ons until they leave the binary. The one exception is the core git
//! service, which names no add-on at all (EXT-093).
//!
//! One list, [`ADDONS`], is the map of the add-ons-to-be (spec row EXT-075). A use of the core by
//! an add-on is free; a share between two add-ons goes into a core module.

use std::path::{Path, PathBuf};

/// The add-ons-to-be: the name and the modules of `src/` (`a::b` is the module `b` of `a`, with
/// everything below it) that belong to it. Everything else is core.
///
/// - Matrix and the chat code are one add-on: the chat views draw what the Matrix backend gives.
/// - Of the calendar, only CalDAV is an add-on, and it left the host (EXT-199): what is left here is the keyring side of the old settings'
///   record (`passwords`, until the move of EXT-196 has run everywhere) and the host-side suite of the add-on (`addon_caldav`);
///   the `.ics` store and the month, week and day views are core.
/// - git itself (`git`: running git, file history, ignore rules, LFS, the lock, credentials, trust,
///   install and detect, the hosts' API, the history purge) is core (EXT-070); the git sync add-on
///   (`gitsync`: the sync cycle, its schedule and action, the wizard, move in and out) stands on it (EXT-071, EXT-093).
/// - Typst (`pdf::typst`) and the LaTeX templates (`pdf::tex`) are the engines; the PDF export
///   around them is core.
const ADDONS: &[(&str, &[&str])] = &[
    ("matrix-chat", &["chat", "matrix"]),
    ("mail", &["mail"]),
    ("caldav", &["addon_caldav", "calendar::passwords"]),
    ("social", &["social"]),
    ("zammad", &["addon_zammad"]),
    ("paperless", &["dms"]),
    ("git-sync", &["gitsync"]),
    ("site-publish", &["site_export"]),
    ("xwiki", &["addon_xwiki", "xwiki_env_tests"]),
    ("dokuwiki", &["addon_dokuwiki"]),
    ("typst", &["pdf::typst"]),
    ("latex", &["pdf::tex"]),
];

/// The add-on a module path (`["chat", "archive", "ui"]`) belongs to; none for the core.
fn addon_of(module: &[&str]) -> Option<&'static str> {
    ADDONS.iter().find(|(_, mods)| mods.iter().any(|m| module.starts_with(&m.split("::").collect::<Vec<_>>()[..]))).map(|(name, _)| *name)
}

/// The module of a file of `src/` (`chat/archive/ui.rs` is `chat::archive::ui`, `mail.rs` and `mail/mod.rs` are `mail`).
fn module_of(rel: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = rel.trim_end_matches(".rs").split('/').collect();
    if parts.last() == Some(&"mod") {
        parts.pop();
    }
    parts
}

/// The text without its comment lines.
fn code(text: &str) -> String {
    text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

/// Every path that follows `crate::` in `text`, with the groups of `use crate::{a::b, c}` spread
/// out (`["a", "b"]`, `["c"]`).
fn crate_paths(text: &str) -> Vec<Vec<String>> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(at) = find(&chars, i, "crate::") {
        // `crate::` must start a path: not the end of another word (`my_crate::`)
        let starts = at == 0 || !(chars[at - 1].is_alphanumeric() || chars[at - 1] == '_' || chars[at - 1] == ':');
        i = at + "crate::".len();
        if starts {
            let mut j = i;
            tree(&chars, &mut j, &[], &mut out);
            i = i.max(j.min(chars.len()));
        }
    }
    out
}

fn find(chars: &[char], from: usize, needle: &str) -> Option<usize> {
    let n: Vec<char> = needle.chars().collect();
    (from..chars.len().saturating_sub(n.len() - 1)).find(|&i| chars[i..i + n.len()] == n[..])
}

fn ident(chars: &[char], i: &mut usize) -> Option<String> {
    let start = *i;
    while *i < chars.len() && (chars[*i].is_alphanumeric() || chars[*i] == '_') {
        *i += 1;
    }
    (*i > start).then(|| chars[start..*i].iter().collect())
}

/// One path or one `{...}` group at `i`, below `prefix`; the finished paths go to `out`.
fn tree(chars: &[char], i: &mut usize, prefix: &[String], out: &mut Vec<Vec<String>>) {
    let mut path = prefix.to_vec();
    loop {
        while *i < chars.len() && chars[*i].is_whitespace() {
            *i += 1;
        }
        if *i < chars.len() && chars[*i] == '{' {
            *i += 1;
            loop {
                tree(chars, i, &path, out);
                while *i < chars.len() && chars[*i].is_whitespace() {
                    *i += 1;
                }
                match chars.get(*i) {
                    Some(',') => *i += 1,
                    Some('}') => {
                        *i += 1;
                        return;
                    }
                    _ => return,
                }
            }
        }
        match ident(chars, i) {
            Some(id) => path.push(id),
            None => break,
        }
        if chars.get(*i) == Some(&':') && chars.get(*i + 1) == Some(&':') {
            *i += 2;
        } else {
            break;
        }
    }
    if path.len() > prefix.len() {
        out.push(path);
    }
}

/// The lines-worth of findings in one file: for a file of the add-on `owner`, the paths that name a
/// module of another add-on, as `"<owner> uses <other>: crate::..."`. Nothing for a file of the core.
fn cross_uses(rel: &str, text: &str) -> Vec<String> {
    let module = module_of(rel);
    let Some(owner) = addon_of(&module) else { return Vec::new() };
    let mut found = Vec::new();
    for path in crate_paths(&code(text)) {
        let p: Vec<&str> = path.iter().map(String::as_str).collect();
        if let Some(other) = addon_of(&p).filter(|o| *o != owner) {
            found.push(format!("{rel}: the add-on {owner} uses the add-on {other}: crate::{}", p.join("::")));
        }
    }
    found.sort();
    found.dedup();
    found
}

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

// spec: EXT-075
#[test]
fn ext_075_the_scanner_finds_a_use_of_another_add_on_in_every_form() {
    let fixture = "use crate::mail::ui::full_date;\nuse crate::{social::feed_ui, chat::{archive, view}};\nlet x = crate::addon_caldav::parse(a);\n// crate::addon_zammad::x in a comment\nuse crate::calendar::ics;\nuse crate::time;\nuse crate::chat::state;\n";
    let found = cross_uses("social/note.rs", fixture);
    assert_eq!(
        found,
        [
            "social/note.rs: the add-on social uses the add-on caldav: crate::addon_caldav::parse",
            "social/note.rs: the add-on social uses the add-on mail: crate::mail::ui::full_date",
            "social/note.rs: the add-on social uses the add-on matrix-chat: crate::chat::archive",
            "social/note.rs: the add-on social uses the add-on matrix-chat: crate::chat::state",
            "social/note.rs: the add-on social uses the add-on matrix-chat: crate::chat::view",
        ],
        "its own module, the core (the `.ics` calendar, time) and a comment are free"
    );
    // a file of the core is not checked, a file of an add-on may name its own modules
    assert!(cross_uses("app.rs", fixture).is_empty());
    assert!(cross_uses("chat/archive/ui.rs", "use crate::chat::state;\nuse crate::matrix::hub;\n").is_empty(), "the Matrix and chat code are one add-on");
    assert!(cross_uses("pdf/typst/book.rs", "use crate::pdf::tex::blocks;\n").len() == 1, "Typst and LaTeX are two");
    assert!(cross_uses("pdf/export.rs", "use crate::pdf::tex::blocks;\n").is_empty(), "the PDF export around the engines is core");
}

// spec: EXT-075, EXT-070
#[test]
fn ext_075_the_map_names_modules_that_exist() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (name, mods) in ADDONS {
        for m in *mods {
            let rel: PathBuf = m.split("::").collect();
            assert!(src.join(&rel).is_dir() || src.join(&rel).with_extension("rs").is_file(), "the add-on {name} names the module {m}, which is not in src/");
        }
    }
}

// spec: EXT-075, EXT-071, EXT-093
#[test]
fn ext_075_no_add_on_module_uses_another_add_on() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut found = Vec::new();
    for p in files {
        let rel = p.strip_prefix(&src).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
        found.extend(cross_uses(&rel, &std::fs::read_to_string(&p).unwrap()));
    }
    assert!(found.is_empty(), "an add-on uses another add-on; move what they share into the core (EXT-073):\n{}", found.join("\n"));
}

/// The paths of a file of the core git service (`git.rs`, `git/`) that name a module of any add-on, as
/// `"<file>: the core git service uses the add-on <name>: crate::..."`. Nothing for any other file.
fn core_git_uses(rel: &str, text: &str) -> Vec<String> {
    let module = module_of(rel);
    if module.first() != Some(&"git") {
        return Vec::new();
    }
    let mut found = Vec::new();
    for path in crate_paths(&code(text)) {
        let p: Vec<&str> = path.iter().map(String::as_str).collect();
        if let Some(addon) = addon_of(&p) {
            found.push(format!("{rel}: the core git service uses the add-on {addon}: crate::{}", p.join("::")));
        }
    }
    found.sort();
    found.dedup();
    found
}

// spec: EXT-093, EXT-071
#[test]
fn ext_093_the_scanner_finds_the_git_service_naming_an_add_on_and_site_publish_naming_git_sync() {
    let fixture = "use crate::chat::archive::notes::kind_of;\nuse crate::{addon_zammad::account, history::Reason};\nlet p = crate::gitsync::wizard::CONNECT;\nuse crate::git::history;\nuse crate::registry;\n// crate::mail::x in a comment\n";
    assert_eq!(
        core_git_uses("git/purge.rs", fixture),
        [
            "git/purge.rs: the core git service uses the add-on git-sync: crate::gitsync::wizard::CONNECT",
            "git/purge.rs: the core git service uses the add-on matrix-chat: crate::chat::archive::notes::kind_of",
            "git/purge.rs: the core git service uses the add-on zammad: crate::addon_zammad::account",
        ]
    );
    assert!(core_git_uses("git.rs", "use crate::mail::db;\n").len() == 1, "the file of the module is checked too");
    assert!(core_git_uses("history/state.rs", fixture).is_empty(), "other core files are not checked");
    assert!(core_git_uses("gitsync/wizard/ui.rs", fixture).is_empty(), "the add-on is not the core git service");
    // site publish is an add-on of its own: it may not use git sync, only the core git API
    let found = cross_uses("site_export/publish.rs", "use crate::git::{self, Git};\nuse crate::gitsync::wizard::diagnose;\n");
    assert_eq!(found, ["site_export/publish.rs: the add-on site-publish uses the add-on git-sync: crate::gitsync::wizard::diagnose"]);
    // and git sync stands on the core git API: it may name the core, not another add-on
    assert!(cross_uses("gitsync/wizard/ui.rs", "use crate::git::history;\nuse crate::app::ShaleApp;\n").is_empty());
    assert_eq!(cross_uses("gitsync/wizard/ui.rs", "use crate::site_export::publish;\n").len(), 1);
}

// spec: EXT-093, EXT-070
#[test]
fn ext_093_the_core_git_service_names_no_add_on() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut found = Vec::new();
    let mut seen = 0;
    for p in files {
        let rel = p.strip_prefix(&src).unwrap().components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
        seen += usize::from(module_of(&rel).first() == Some(&"git"));
        found.extend(core_git_uses(&rel, &std::fs::read_to_string(&p).unwrap()));
    }
    assert!(seen >= 40, "the files of the core git service are found ({seen})");
    assert!(found.is_empty(), "the core git service names an add-on; register what it needs (EXT-092) or move it into the core:\n{}", found.join("\n"));
}
