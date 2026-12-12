//! The keys of the interface languages (LANG-002, LANG-013, LANG-016, ADR-0071, #1216): the message keys the code asks for
//! (`tr("key")`, `tr_args("key", …)`, `tr_count("key", …)`) and the messages of `i18n/en.ftl` and `i18n/de.ftl` must agree.
//! The scan reads the production code of `src/` as text (comments and test modules left out); a key that is not a string
//! literal is not seen, so the code asks for a key with a literal.

mod rs_scan;

use rs_scan::{functions, production_sources, top_level_modules};
use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

/// Keys the language module reads itself, through a constant instead of a literal in a call: the name of a language file.
const RESERVED: &[&str] = &["language-name"];

/// The calls that take a key as their first argument.
const CALLS: &[&str] = &["tr(\"", "tr_args(\"", "tr_count(\"", "tr_all(\""];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The ids of the messages of a `.ftl` file (a line `id = …` in the first column), in file order.
fn message_ids(file: &str) -> Vec<String> {
    let text = fs::read_to_string(root().join("i18n").join(file)).unwrap();
    text.lines()
        .filter_map(|l| {
            let (id, _) = l.split_once('=')?;
            let id = id.trim_end();
            let ok = id.starts_with(|c: char| c.is_ascii_lowercase()) && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
            ok.then(|| id.to_string())
        })
        .collect()
}

/// The text of a production file without its comment lines and its test code: an inline `#[cfg(test)] mod x { … }` ends the
/// text, a `#[cfg(test)] mod x;` line is skipped, and any other `#[cfg(test)]` item (a function, an impl) is skipped up to
/// its closing brace, the code after it is still read.
fn code_lines(raw: &str) -> Vec<&str> {
    let lines: Vec<&str> = raw.lines().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if line.trim() == "#[cfg(test)]" {
            let next = lines.get(i + 1).map_or("", |n| n.trim_start());
            let is_mod = next.strip_prefix("pub(crate) ").or_else(|| next.strip_prefix("pub ")).unwrap_or(next).starts_with("mod ");
            if is_mod && next.trim_end().ends_with(';') {
                i += 2;
                continue;
            }
            if is_mod {
                break;
            }
            i += 1;
            let mut depth = 0i32;
            while i < lines.len() {
                let item = lines[i];
                depth += item.matches('{').count() as i32 - item.matches('}').count() as i32;
                i += 1;
                if depth <= 0 && (item.trim_end().ends_with('}') || item.trim_end().ends_with(';')) {
                    break;
                }
            }
            continue;
        }
        if !line.trim_start().starts_with("//") {
            out.push(line);
        }
        i += 1;
    }
    out
}

/// The key literals of the calls in one line.
fn keys_in(line: &str, found: &mut Vec<String>) {
    for call in CALLS {
        for (at, _) in line.match_indices(call) {
            if line[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                continue;
            }
            let rest = &line[at + call.len()..];
            if let Some(end) = rest.find('"') {
                found.push(rest[..end].to_string());
            }
        }
    }
}

/// Every key the production code asks for, with the file that does.
fn used_keys() -> Vec<(String, String)> {
    let mut found = vec![];
    for source in production_sources(&root(), "src") {
        let raw = fs::read_to_string(root().join(&source.rel)).unwrap();
        let mut keys = vec![];
        for line in code_lines(&raw) {
            keys_in(line, &mut keys);
        }
        found.extend(keys.into_iter().map(|k| (k, source.rel.clone())));
    }
    found
}

// spec: LANG-002
#[test]
fn lang_002_the_scan_sees_tr_args_and_tr_count_and_code_after_a_test_only_item() {
    let raw = "fn a() { crate::i18n::tr_args(\"k-args\", &[]); }\n#[cfg(test)]\npub(crate) fn t() {\n    tr(\"k-test\");\n}\nfn b() { i18n::tr_count(\"k-count\", 2); tr(\"k-tr\"); }\n";
    let mut found = vec![];
    for line in code_lines(raw) {
        keys_in(line, &mut found);
    }
    found.sort();
    assert_eq!(found, ["k-args", "k-count", "k-tr"]);
    // a call with a path in front and a key that is not a literal is counted as a call without a literal
    assert_eq!(calls_of("let t = |key: &str| crate::i18n::tr(key); crate::i18n::tr(\"a\"); tr(\"b\"); str(x);", "tr("), (3, 2));
}

// spec: LANG-002
#[test]
fn lang_002_keys_in_code_en_and_de_agree() {
    let (en, de) = (message_ids("en.ftl"), message_ids("de.ftl"));
    let (en_set, de_set): (BTreeSet<_>, BTreeSet<_>) = (en.iter().cloned().collect(), de.iter().cloned().collect());
    assert_eq!(en.len(), en_set.len(), "a key is twice in en.ftl");
    assert_eq!(de.len(), de_set.len(), "a key is twice in de.ftl");
    assert!(en.len() > 10, "the messages of en.ftl are found ({})", en.len());
    let used = used_keys();
    assert!(used.len() > 8, "the calls in the code are found ({})", used.len());
    let missing_in_en: Vec<_> = used.iter().filter(|(k, _)| !en_set.contains(k)).collect();
    assert!(missing_in_en.is_empty(), "keys the code uses that i18n/en.ftl lacks: {missing_in_en:?}");
    let untranslated: Vec<_> = en_set.difference(&de_set).collect();
    assert!(untranslated.is_empty(), "keys of en.ftl that de.ftl lacks: {untranslated:?}");
    let stray: Vec<_> = de_set.difference(&en_set).collect();
    assert!(stray.is_empty(), "keys of de.ftl that en.ftl does not have: {stray:?}");
    let used_set: BTreeSet<&str> = used.iter().map(|(k, _)| k.as_str()).chain(RESERVED.iter().copied()).collect();
    let unused: Vec<_> = en_set.iter().filter(|k| !used_set.contains(k.as_str())).collect();
    assert!(unused.is_empty(), "keys of en.ftl that no code uses (delete them): {unused:?}");
    let stale: Vec<_> = RESERVED.iter().filter(|k| !en_set.contains(**k)).collect();
    assert!(stale.is_empty(), "reserved keys that en.ftl lacks: {stale:?}");
}

// spec: LANG-003
#[test]
fn lang_003_every_file_of_the_folder_is_embedded() {
    let module = fs::read_to_string(root().join("src/i18n/mod.rs")).unwrap();
    let mut files = 0;
    for entry in fs::read_dir(root().join("i18n")).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".ftl") {
            files += 1;
            assert!(module.contains(&format!("include_str!(\"../../i18n/{name}\")")), "i18n/{name} is not in EMBEDDED of src/i18n/mod.rs");
        }
    }
    assert!(files >= 2, "en.ftl and de.ftl are found");
}

// spec: LANG-013
#[test]
fn lang_013_log_lines_and_ids_are_not_message_keys() {
    let mut checked = 0;
    for source in production_sources(&root(), "src") {
        let raw = fs::read_to_string(root().join(&source.rel)).unwrap();
        for line in code_lines(&raw) {
            let (log, key) = (line.contains("tracing::") || line.contains("eprintln!"), CALLS.iter().any(|c| line.contains(c)));
            checked += usize::from(log);
            assert!(!(log && key), "{}: a log line is not translated: {line}", source.rel);
        }
    }
    assert!(checked > 100, "the log lines are found ({checked})");
    let keys = fs::read_to_string(root().join("src/keys.rs")).unwrap();
    assert!(!keys.contains("i18n::"), "the ids of the keybindings stay as they are");
}

// spec: LANG-016
#[test]
fn lang_016_the_guide_note_and_the_contributing_line_exist() {
    let note = fs::read_to_string(root().join("docs/userguide/Translating Shale.md")).unwrap();
    for needed in ["language-name", "i18n", "Settings", "pull request"] {
        assert!(note.contains(needed), "the note mentions {needed}");
    }
    let contributing = fs::read_to_string(root().join("CONTRIBUTING.md")).unwrap();
    assert!(contributing.contains("Translating Shale"), "CONTRIBUTING.md points to the note");
}

/// How often `call` (a name and its parenthesis, `tr(`) is called in cleaned code, and how often with a string first.
fn calls_of(code: &str, call: &str) -> (usize, usize) {
    let all: Vec<usize> = code.match_indices(call).map(|(at, _)| at).filter(|&at| !code[..at].ends_with("fn ") && !code[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')).collect();
    let literal = all.iter().filter(|&&at| code[at + call.len()..].starts_with('"')).count();
    (all.len(), literal)
}

// spec: LANG-002
#[test]
fn lang_002_every_call_names_its_key_with_a_literal_and_the_calls_are_those_of_the_module() {
    // the key lint reads literals: a key made at run time would be a key it never sees
    let mut computed = vec![];
    // (the language module itself hands a key on as a variable)
    for source in production_sources(&root(), "src").into_iter().filter(|s| !s.rel.starts_with("src/i18n/")) {
        for call in CALLS {
            let name = call.trim_end_matches('"');
            let (all, literal) = calls_of(&source.code, name);
            if all != literal {
                computed.push(format!("{}: {} of {} calls of `{name}` name no literal key", source.rel, all - literal, all));
            }
        }
    }
    assert!(computed.is_empty(), "a key that is not a string literal is not checked by the lint: {computed:?}");
    // the calls the lint knows are the functions the language module has, and the module is where the scan expects it
    assert!(top_level_modules(&root()).iter().any(|m| m == "i18n"), "the module i18n is found");
    let module = production_sources(&root(), "src").into_iter().find(|s| s.rel == "src/i18n/mod.rs").expect("src/i18n/mod.rs");
    let found = functions(&module.code);
    for call in CALLS {
        let name = call.trim_end_matches("(\"");
        // the function of that name (and the method of `I18n`) takes the key first: the argument the lint reads
        let same: Vec<_> = found.iter().filter(|f| f.name == name && f.code_lines > 0).collect();
        assert!(!same.is_empty(), "the lint looks for `{name}`, which src/i18n/mod.rs no longer has");
        for f in same {
            let key_first = f.signature.starts_with("(key:&str") || f.signature.starts_with("(&self,key:&str");
            assert!(key_first, "`{name}` (src/i18n/mod.rs:{}) no longer takes the key first: {}", f.line, f.signature);
        }
    }
}
