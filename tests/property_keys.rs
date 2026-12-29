//! Every property of the front matter that Shale reads is declared (EDIT-485): the lists of completions offer what the
//! `PROPERTIES` lists of the features say, and this test fails when a reader has a key that none of them names, or when a list
//! is not joined by `app::property_table`. It reads the sources. It sees a key that is written as a text beside the read; a key
//! that comes from a variable or a `match` arm it cannot see.

use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Words the patterns find that are no property of a note.
const NOT_PROPERTIES: &[(&str, &str)] = &[
    ("date-heading", "a key of the `template:` block"),
    ("details", "a key of the `template:` block"),
    ("file", "a key of the `template:` block"),
    ("heading", "a key of the `template:` block"),
    ("keys", "a key of the `template:` block"),
    ("in", "a word of the search language"),
    ("number", "a field of the data usage figures"),
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let path = e.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|x| x == "rs") {
            out.push(path);
        }
    }
}

/// The sources below `src/` as (path with `/`, code): tests and comment lines left out.
fn code() -> Vec<(String, String)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    files
        .iter()
        .map(|p| (p.strip_prefix(&src).unwrap().components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"), std::fs::read_to_string(p).unwrap()))
        .filter(|(name, _)| !["_tests", "tests.rs", "/tests/", "fake", "demo", "/bench/", "front_assist"].iter().any(|skip| name.contains(skip)))
        .map(|(name, text)| {
            let code = text.replace("\r\n", "\n");
            let code = code.split("\n#[cfg(test)]\nmod ").next().unwrap_or_default().lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
            (name, code)
        })
        .collect()
}

/// The keys each file reads, when it reads the front matter at all.
fn read_keys(files: &[(String, String)]) -> BTreeMap<String, BTreeSet<String>> {
    let front = Regex::new(r"front_matter_values|front_matter_entries|Card::parse|front_value\(|print_properties|bool_property").unwrap();
    let key = r#""([a-z][a-z0-9_-]*)""#;
    let name = r"(?:k|key|k\.trim\(\)|key\.trim\(\))";
    let patterns: Vec<Regex> = [
        format!(r"\b{name}\s*(?:==|!=)\s*{key}"),
        format!(r"\*k\s*==\s*{key}"),
        format!(r"\b{name}\.eq_ignore_ascii_case\({key}"),
        format!(r"\b(?:front_value|property|bool_property|first_value|text_prop|value|values|all|first|one|list|get|fm|card_value)\(\s*(?:&?[A-Za-z_][A-Za-z_.]*(?:\(\))?\s*,\s*)?{key}"),
    ]
    .iter()
    .map(|p| Regex::new(p).unwrap())
    .collect();
    let mut found: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (file, code) in files.iter().filter(|(_, code)| front.is_match(code)) {
        for pattern in &patterns {
            for m in pattern.captures_iter(code) {
                found.entry(m[1].to_string()).or_default().insert(file.clone());
            }
        }
    }
    found
}

// spec: EDIT-485
#[test]
fn edit_485_every_property_that_is_read_is_declared() {
    let files = code();
    let declaration = Regex::new(r#"Property::new\("([^"]+)""#).unwrap();
    let declared: BTreeSet<String> = files.iter().flat_map(|(_, code)| declaration.captures_iter(code).map(|m| m[1].to_string()).collect::<Vec<_>>()).collect();
    let found = read_keys(&files);
    assert!(found.len() > 60, "the patterns find the readers: {}", found.len());
    let missing: Vec<_> = found.iter().filter(|(k, _)| !declared.contains(*k) && !NOT_PROPERTIES.iter().any(|(n, _)| n == k)).collect();
    assert!(missing.is_empty(), "declare these in the PROPERTIES list of the feature that reads them: {missing:?}");
}

// spec: EDIT-485
#[test]
fn edit_485_every_list_of_properties_is_joined_in_the_table() {
    let files = code();
    let table = &files.iter().find(|(name, _)| name == "app/property_table.rs").expect("the table").1;
    let lists: Vec<String> =
        files.iter().filter(|(_, code)| code.contains("const PROPERTIES: &[Property]")).map(|(name, _)| format!("crate::{}::PROPERTIES", name.trim_end_matches(".rs").trim_end_matches("/mod").replace('/', "::"))).collect();
    assert!(lists.len() >= 14, "{lists:?}");
    for list in lists {
        assert!(table.contains(&list), "{list} is not in app::property_table");
    }
}
