//! The test of an add-on's texts (EXT-583, feature `testing`): [`check_texts`] reads the two language files, the code and the manifest as text and returns every problem.
//!
//! It reads the simple subset of Fluent the add-ons use: messages (`id = value`, further lines indented), selectors and `$names`. In the code it sees `key("…")` with
//! the values chained right after it, so the values of one text are given in one chain. A message that is the same as a common word is a line that begins with
//! `hint: `; a test may leave those out.

use serde_json::Value;
use shale_source_protocol::{manifest_keys, COMMON_WORDS, MANIFEST_TEXT_MEMBERS};
use std::collections::{BTreeMap, BTreeSet};

/// What [`check_texts`] looks at.
pub struct TextsUnderTest<'a> {
    /// The text of `i18n/en.ftl`.
    pub en: &'a str,
    /// The text of `i18n/de.ftl`.
    pub de: Option<&'a str>,
    /// The sources of the add-on: name and code.
    pub sources: &'a [(&'a str, &'a str)],
    /// The text of `manifest.toml`, or the manifest as JSON.
    pub manifest: &'a str,
}

/// The methods of the builder; each names the sort of its value.
const SORTS: [&str; 10] = ["count", "number", "amount", "money", "day", "time", "minutes", "bytes", "content", "choice"];
/// The fields of a struct that hold a text for the person.
const TEXT_FIELDS: [&str; 4] = ["label", "title", "help", "heading"];

/// A message with the names of its values.
struct Entry {
    text: String,
    names: BTreeSet<String>,
}

/// One `key("…")` of the code with the values chained after it: name and sort.
struct Call {
    file: String,
    key: String,
    values: Vec<(String, &'static str)>,
}

/// Every problem of the texts of an add-on, none when they are fine.
pub fn check_texts(under_test: &TextsUnderTest) -> Vec<String> {
    let mut problems = Vec::new();
    let en = messages("en", under_test.en, &mut problems);
    let de = under_test.de.map(|de| messages("de", de, &mut problems));
    let code: Vec<(&str, String)> = under_test.sources.iter().map(|(file, text)| (*file, code_of(text))).collect();
    let calls: Vec<Call> = code.iter().flat_map(|(file, text)| calls(file, text)).collect();
    let in_manifest = keys_of_manifest(under_test.manifest);
    check_calls(&calls, &en, &mut problems);
    for key in in_manifest.iter().filter(|k| !en.contains_key(*k)) {
        problems.push(format!("the manifest names the key {key:?}, which en does not have"));
    }
    for key in en.keys() {
        let quoted = format!("\"{key}\"");
        if !in_manifest.contains(key) && !code.iter().any(|(_, text)| text.contains(&quoted)) {
            problems.push(format!("the key {key:?} is not used"));
        }
    }
    if let Some(de) = &de {
        check_same(&en, de, &mut problems);
    }
    for (file, text) in &code {
        literal_texts(file, text, &mut problems);
    }
    hints("en", &en, &mut problems);
    if let Some(de) = &de {
        hints("de", de, &mut problems);
    }
    problems
}

/// The message a line at the start of a line begins: its id and what follows the `=`.
fn message_start(line: &str) -> Option<(&str, &str)> {
    let (id, rest) = line.split_once('=')?;
    let id = id.trim_end();
    let plain = id.starts_with(|c: char| c.is_ascii_alphabetic()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    plain.then_some((id, rest))
}

fn messages(language: &str, file: &str, problems: &mut Vec<String>) -> BTreeMap<String, Entry> {
    let mut texts: Vec<(&str, String)> = Vec::new();
    let mut open = false;
    for line in file.lines() {
        if line.starts_with('#') {
            continue;
        }
        if let Some((id, rest)) = message_start(line) {
            texts.push((id, rest.trim().to_string()));
            open = true;
        } else if line.starts_with('-') {
            open = false;
        } else if let Some((_, text)) = texts.last_mut().filter(|_| open) {
            text.push('\n');
            text.push_str(line.trim());
        }
    }
    let mut out = BTreeMap::new();
    for (id, text) in texts {
        let text = text.trim().to_string();
        let names = names_of(&text);
        if out.insert(id.to_string(), Entry { text, names }).is_some() {
            problems.push(format!("{language} has the key {id:?} twice"));
        }
    }
    out
}

/// The `$names` inside the braces of a message.
fn names_of(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let (mut depth, mut quoted) = (0usize, false);
    for (at, c) in text.char_indices() {
        match c {
            '"' if depth > 0 => quoted = !quoted,
            _ if quoted => {}
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '$' if depth > 0 => {
                out.insert(text[at + 1..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect());
            }
            _ => {}
        }
    }
    out
}

/// The code of a source file: the lines before the first `#[cfg(test)]`, comment lines left empty.
fn code_of(text: &str) -> String {
    text.lines().take_while(|l| l.trim() != "#[cfg(test)]").map(|l| if l.trim_start().starts_with("//") { "" } else { l }).collect::<Vec<_>>().join("\n")
}

/// The string literal at the start of `s` and what follows it.
fn literal(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start().strip_prefix('"')?;
    s.split_once('"')
}

/// What follows the `)` that closes the parenthesis `s` is inside of.
fn after_call(s: &str) -> Option<&str> {
    let (mut depth, mut quoted, mut escaped) = (1usize, false, false);
    for (at, c) in s.char_indices() {
        if escaped {
            escaped = false;
        } else if quoted {
            escaped = c == '\\';
            quoted = c != '"';
        } else if c == '"' {
            quoted = true;
        } else if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(&s[at + 1..]);
            }
        }
    }
    None
}

/// The next `.sort("name", …)` of a chain.
fn next_value(rest: &str) -> Option<(String, &'static str, &str)> {
    let method = rest.trim_start().strip_prefix('.')?;
    let (sort, args) = SORTS.iter().find_map(|sort| Some((*sort, method.strip_prefix(sort)?.trim_start().strip_prefix('(')?)))?;
    let (name, after) = literal(args)?;
    Some((name.to_string(), sort, after_call(after)?))
}

/// Whether what stands before `at` makes the word there the end of a longer name or a method of something.
fn part_of_a_name(code: &str, at: usize) -> bool {
    code[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '.')
}

fn calls(file: &str, code: &str) -> Vec<Call> {
    let mut out = Vec::new();
    for (at, found) in code.match_indices("key(") {
        if part_of_a_name(code, at) {
            continue;
        }
        let Some((key, after)) = literal(&code[at + found.len()..]) else { continue };
        let mut call = Call { file: file.to_string(), key: key.to_string(), values: Vec::new() };
        let mut rest = after_call(after);
        while let Some((name, sort, after)) = rest.and_then(next_value) {
            call.values.push((name, sort));
            rest = Some(after);
        }
        out.push(call);
    }
    out
}

/// Each key of the code is there, gets the values its message names and no others, and a value has one sort everywhere.
fn check_calls(calls: &[Call], en: &BTreeMap<String, Entry>, problems: &mut Vec<String>) {
    let mut sorts: BTreeMap<(&str, &str), &str> = BTreeMap::new();
    for call in calls {
        let (file, key) = (&call.file, &call.key);
        let Some(entry) = en.get(key) else {
            problems.push(format!("{file}: the key {key:?} is not in en"));
            continue;
        };
        for name in entry.names.iter().filter(|n| !call.values.iter().any(|(v, _)| v == *n)) {
            problems.push(format!("{file}: the key {key:?} is given no value {name:?}"));
        }
        for (name, sort) in &call.values {
            if !entry.names.contains(name) {
                problems.push(format!("{file}: the message {key:?} has no value {name:?}"));
            }
            let first = *sorts.entry((key.as_str(), name.as_str())).or_insert(sort);
            if first != *sort {
                problems.push(format!("{file}: the value {name:?} of {key:?} is {sort} here and {first} elsewhere"));
            }
        }
    }
}

fn check_same(en: &BTreeMap<String, Entry>, de: &BTreeMap<String, Entry>, problems: &mut Vec<String>) {
    for (key, entry) in en {
        match de.get(key) {
            None => problems.push(format!("de lacks the key {key:?}")),
            Some(other) if other.names != entry.names => problems.push(format!("the key {key:?} has the values {:?} in en and {:?} in de", entry.names, other.names)),
            Some(_) => {}
        }
    }
    for key in de.keys().filter(|k| !en.contains_key(*k)) {
        problems.push(format!("de has the key {key:?}, which en does not have"));
    }
}

/// The member a `name =` before an inline table names.
fn member_before(before: &str) -> Option<&str> {
    let name = before.trim_end().strip_suffix('=')?.trim_end();
    name.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next()
}

/// The key of `key = "…"`.
fn key_assignment(text: &str) -> Option<(&str, &str)> {
    literal(text.trim_start().strip_prefix("key")?.trim_start().strip_prefix('=')?)
}

fn keys_of_manifest(manifest: &str) -> BTreeSet<String> {
    if let Ok(json) = serde_json::from_str::<Value>(manifest) {
        return manifest_keys(&json).into_iter().collect();
    }
    let mut out = BTreeSet::new();
    // whether the table the reader is in is that of a text, as `[actions.label]`
    let mut text_table = false;
    for line in manifest.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
        if line.starts_with('[') {
            let last = line.trim_matches(|c| c == '[' || c == ']').rsplit('.').next().unwrap_or_default();
            text_table = MANIFEST_TEXT_MEMBERS.contains(&last);
            continue;
        }
        if let Some((key, _)) = key_assignment(line).filter(|_| text_table) {
            out.insert(key.to_string());
        }
        for (at, _) in line.match_indices('{') {
            let is_text = member_before(&line[..at]).is_some_and(|m| MANIFEST_TEXT_MEMBERS.contains(&m));
            let inner = key_assignment(&line[at + 1..]).filter(|(_, after)| after.trim_start().starts_with('}'));
            if let Some((key, _)) = inner.filter(|_| is_text) {
                out.insert(key.to_string());
            }
        }
    }
    out
}

/// Whether `s` begins with a literal that holds words.
fn words_at(s: &str) -> bool {
    literal(s).is_some_and(|(text, _)| text.chars().any(char::is_alphabetic))
}

fn has_literal_text(line: &str) -> bool {
    let direct = ["Text::Plain(", "Text::from(", "Text::Plain(String::from(", "Text::Plain(format!(", "content("];
    let in_call = direct.iter().any(|start| line.match_indices(start).any(|(at, _)| !part_of_a_name(line, at) && words_at(&line[at + start.len()..])));
    let in_field = TEXT_FIELDS.iter().any(|field| {
        line.match_indices(field).any(|(at, _)| {
            let after = line[at + field.len()..].strip_prefix(':').map(str::trim_start);
            !part_of_a_name(line, at) && after.is_some_and(|a| words_at(a.strip_prefix("Some(").unwrap_or(a)))
        })
    });
    in_call || in_field
}

fn literal_texts(file: &str, code: &str, problems: &mut Vec<String>) {
    for (at, _) in code.lines().enumerate().filter(|(_, line)| has_literal_text(line)) {
        problems.push(format!("{file}:{}: a text for the person stands in the code", at + 1));
    }
}

fn hints(language: &str, messages: &BTreeMap<String, Entry>, problems: &mut Vec<String>) {
    for (key, entry) in messages {
        let same = COMMON_WORDS.iter().find(|w| entry.text == if language == "de" { w.de } else { w.en });
        if let Some(word) = same {
            problems.push(format!("hint: {language} {key:?} is the common word {:?}", word.id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: &str = "# lists\nlist-empty = Nothing on { $list }\nitems = { $n ->\n    [one] One item\n   *[other] { $n } items\n}\ntitle = Lists\n";
    const DE: &str = "list-empty = Nichts auf { $list }\nitems = { $n ->\n    [one] Ein Eintrag\n   *[other] { $n } Einträge\n}\ntitle = Listen\n";
    const CODE: &str = "fn a(n: u64) {\n    key(\"list-empty\").content(\"list\", &name(a, \"(\"));\n    texts::key(\"items\")\n        .count(\"n\", n)\n        .into();\n    map.key(\"other\");\n}\n";
    const MANIFEST: &str = "name = { key = \"title\" }\n";

    fn check(en: &str, de: &str, code: &str, manifest: &str) -> Vec<String> {
        let sources = [("lib.rs", code)];
        check_texts(&TextsUnderTest { en, de: Some(de), sources: &sources, manifest })
    }

    fn one(found: Vec<String>, part: &str) {
        assert!(found.len() == 1 && found[0].contains(part), "{found:?}");
    }

    // spec: EXT-583
    #[test]
    fn ext_583_good_texts_have_no_problem() {
        assert_eq!(check(EN, DE, CODE, MANIFEST), Vec::<String>::new());
        for manifest in ["[[actions]]\nid = \"a\"\n[actions.label]\nkey = \"title\"\n", "{\"name\": {\"key\": \"title\"}}"] {
            assert_eq!(check(EN, DE, CODE, manifest), Vec::<String>::new(), "{manifest}");
        }
    }

    // spec: EXT-583
    #[test]
    fn ext_583_missing_and_unused_keys_and_other_values_are_named() {
        one(check(EN, DE, CODE, "name = { key = \"title\" }\nlabel = { key = \"gone\" }\n"), "\"gone\"");
        one(check(EN, DE, &format!("{CODE}key(\"gone\");\n"), MANIFEST), "\"gone\" is not in en");
        one(check(&format!("{EN}left = Over\n"), &format!("{DE}left = Übrig\n"), CODE, MANIFEST), "\"left\" is not used");
        one(check(EN, &DE.replace("title = Listen\n", ""), CODE, MANIFEST), "de lacks");
        one(check(EN, &DE.replace("{ $list }", "der Liste"), CODE, MANIFEST), "has the values");
        one(check(EN, DE, &CODE.replace(".count(\"n\", n)", ""), MANIFEST), "no value \"n\"");
        one(check(EN, DE, &CODE.replace(".count(\"n\", n)", ".count(\"n\", n).count(\"m\", n)"), MANIFEST), "has no value \"m\"");
        one(check(EN, DE, &format!("{CODE}key(\"items\").number(\"n\", \"1\");\n"), MANIFEST), "is number here and count elsewhere");
    }

    // spec: EXT-583
    #[test]
    fn ext_583_literal_texts_are_found_and_common_words_are_hints() {
        for line in ["let t = Text::Plain(\"Lists\".into());", "let t = Text::from(\"Lists\");", "let t = content(\"Lists\");", "Field { label: \"Lists\".into() }", "Field { help: Some(\"Lists\".into()) }"] {
            one(check(EN, DE, &format!("{CODE}{line}\n"), MANIFEST), "stands in the code");
        }
        let fine = format!("{CODE}let t = content(&name);\nb.content(\"list\", x);\nField {{ label: name, id: \"a\" }}\n// label: \"Lists\"\n#[cfg(test)]\nlet t = content(\"Anna\");\n");
        assert_eq!(check(EN, DE, &fine, MANIFEST), Vec::<String>::new());
        let found = check(&EN.replace("title = Lists", "title = Save"), DE, CODE, MANIFEST);
        one(found, "hint: en \"title\" is the common word \"save\"");
    }
}
