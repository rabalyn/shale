//! A function-length ratchet (DEV-125, ADR-0066, #1106). A production function has at most 100
//! lines, counted as clippy's `too-many-lines-threshold` counts them: the lines from the `fn` line
//! to its closing brace without blank lines and without comments. The longer functions that exist
//! today are in `tests/fn_length.txt` with their length. The test fails for a new long function,
//! for a listed one that grew, for a listed one that shrank (lower its number), and for a listed one
//! that is short enough now (delete it). So the count and the total only fall.
//!
//! What the scan reads: the production code of `src/` and of `crates/*/src` (not test files, not
//! `#[cfg(test)]` items), comments and strings blanked (`tests/rs_scan/mod.rs`). A function is found
//! by its `fn` keyword and its first `{`; a closure is not a function; a nested function counts for
//! itself and inside the lines of the one around it. A function is keyed by file and name: two of
//! the same name in a file (two `new`) are two lines, paired from the longest down. What it cannot
//! see: a function written by a macro, a function in a `#[cfg(test)]`-less test helper file (a file
//! of test code that no `#[cfg(test)] mod` declares, such as a fake host of an add-on crate, counts as
//! production), and the lines of a macro's expansion. Complexity is not measured (ADR-0066).
//!
//! Lizard (the tool the ADR was calibrated with) counts 118 functions over 100 lines of code. This
//! scan agrees on the same files with these differences: lizard's raw-string lexing breaks on
//! `r"\\?\"` (three short functions of `fsutil`, `opener` and `media/outside` come out as 130 to 280
//! lines), it leaves out `src/bench` (one function here), it counts test functions of files that have
//! more than one test module (three), and its start line for `fn show_inner<S>` generics is wrong.

mod rs_scan;

use rs_scan::{functions, production_sources};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

/// A function of more lines than this must be in the list, and the list only shrinks.
const LIMIT: usize = 100;
const LIST: &str = "tests/fn_length.txt";
const REGEN: &str = "`SHALE_REGEN_LISTS=1 cargo test --test layers --test fn_length` lowers the numbers and deletes the lines that no longer hold (it never adds a line or raises a number)";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// `(file, function name)`.
type Key = (String, String);

/// The lengths of the functions of each key, longest first.
type Lengths = BTreeMap<Key, Vec<usize>>;

/// The content of `tests/fn_length.txt`.
#[derive(Clone, Default)]
struct List {
    header: String,
    lengths: Lengths,
}

fn parse(text: &str) -> List {
    let mut list = List::default();
    let mut in_header = true;
    for (n, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.starts_with('#') && in_header {
            list.header.push_str(line);
            list.header.push('\n');
            continue;
        }
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        in_header = false;
        let parts: Vec<&str> = t.split('|').map(str::trim).collect();
        match parts.as_slice() {
            [file, name, lines] if lines.parse::<usize>().is_ok() => list.lengths.entry((file.to_string(), name.to_string())).or_default().push(lines.parse().unwrap()),
            _ => panic!("{LIST}:{}: a line is `file | function | lines`: `{t}`", n + 1),
        }
    }
    for v in list.lengths.values_mut() {
        v.sort_by(|a, b| b.cmp(a));
    }
    list
}

fn render(list: &List) -> String {
    let mut out = list.header.clone();
    out.push('\n');
    for ((file, name), lens) in &list.lengths {
        for l in lens {
            out.push_str(&format!("{file} | {name} | {l}\n"));
        }
    }
    out
}

/// What is wrong with one function of a key.
#[derive(Debug, PartialEq, Eq)]
enum Problem {
    /// Over the limit and not listed.
    New { now: usize },
    /// Listed, and longer now.
    Grew { listed: usize, now: usize },
    /// Listed, shorter now but still over the limit: lower the number.
    Shrank { listed: usize, now: usize },
    /// Listed, and at most the limit now: delete the line.
    Short { listed: usize, now: usize },
    /// Listed, and there is no such function any more.
    Gone { listed: usize },
}

/// Compares the listed lengths with all the lengths found (every function, long or not), pairing
/// the longest with the longest of each key.
fn compare(listed: &Lengths, all: &Lengths) -> Vec<(Key, usize, Problem)> {
    let mut out = Vec::new();
    let mut keys: Vec<&Key> = listed.keys().chain(all.iter().filter(|(_, v)| v.iter().any(|l| *l > LIMIT)).map(|(k, _)| k)).collect();
    keys.sort();
    keys.dedup();
    let none = Vec::new();
    for key in keys {
        let (lst, cur) = (listed.get(key).unwrap_or(&none), all.get(key).unwrap_or(&none));
        for i in 0..lst.len().max(cur.len()) {
            let problem = match (lst.get(i), cur.get(i)) {
                (Some(&l), Some(&c)) if c > LIMIT && c > l => Some(Problem::Grew { listed: l, now: c }),
                (Some(&l), Some(&c)) if c > LIMIT && c < l => Some(Problem::Shrank { listed: l, now: c }),
                (Some(&l), Some(&c)) if c <= LIMIT => Some(Problem::Short { listed: l, now: c }),
                (Some(_), Some(_)) => None,
                (Some(&l), None) => Some(Problem::Gone { listed: l }),
                (None, Some(&c)) if c > LIMIT => Some(Problem::New { now: c }),
                _ => None,
            };
            out.extend(problem.map(|p| (key.clone(), i, p)));
        }
    }
    out
}

/// What regenerating does: lowers a number, deletes a line that no longer holds, and never adds a
/// function or raises a number.
fn lowered(listed: &Lengths, all: &Lengths) -> Lengths {
    let mut out = Lengths::new();
    for (key, lst) in listed {
        let cur = all.get(key);
        for (i, &l) in lst.iter().enumerate() {
            match cur.and_then(|c| c.get(i)) {
                Some(&c) if c > LIMIT => out.entry(key.clone()).or_default().push(c.min(l)),
                _ => {}
            }
        }
    }
    out
}

/// The lengths of every function of the production code, `src/` and `crates/*/src`.
fn all_lengths() -> (Lengths, Lengths) {
    let mut dirs = vec!["src".to_string()];
    let mut crates: Vec<String> = fs::read_dir(root().join("crates")).unwrap().flatten().map(|e| format!("crates/{}/src", e.file_name().to_string_lossy())).filter(|d| root().join(d).is_dir()).collect();
    crates.sort();
    dirs.extend(crates);
    let mut found: BTreeMap<Key, Vec<(usize, usize)>> = BTreeMap::new();
    for dir in dirs {
        for s in production_sources(&root(), &dir) {
            for f in functions(&s.code) {
                found.entry((s.rel.clone(), f.name)).or_default().push((f.code_lines, f.line));
            }
        }
    }
    let mut all = Lengths::new();
    let mut places = Lengths::new();
    for (key, mut v) in found {
        v.sort_by(|a, b| b.cmp(a));
        all.insert(key.clone(), v.iter().map(|x| x.0).collect());
        places.insert(key, v.iter().map(|x| x.1).collect());
    }
    (all, places)
}

struct Scan {
    list: List,
    all: Lengths,
    /// The line of each function of `all`, in the same order.
    places: Lengths,
}

/// Reads the tree and the list once; with `SHALE_REGEN_LISTS` set it first rewrites the list.
fn scan() -> &'static Scan {
    static SCAN: OnceLock<Scan> = OnceLock::new();
    SCAN.get_or_init(|| {
        let path = root().join(LIST);
        let mut list = parse(&fs::read_to_string(&path).unwrap_or_else(|e| panic!("{LIST} cannot be read: {e}")));
        let (all, places) = all_lengths();
        if std::env::var_os("SHALE_REGEN_LISTS").is_some() {
            list.lengths = lowered(&list.lengths, &all);
            fs::write(&path, render(&list)).unwrap();
        }
        Scan { list, all, places }
    })
}

fn describe(s: &Scan, problems: &[(Key, usize, Problem)], pick: impl Fn(&Problem) -> Option<String>) -> Vec<String> {
    let place = |key: &Key, i: usize| s.places.get(key).and_then(|v| v.get(i)).map_or(String::new(), |l| format!(":{l}"));
    problems.iter().filter_map(|(key, i, p)| pick(p).map(|what| format!("{}{}: fn {}: {what}", key.0, place(key, *i), key.1))).collect()
}

// spec: DEV-125
#[test]
fn dev_125_no_production_function_is_new_or_longer_than_its_listed_length_over_100_lines() {
    let s = scan();
    assert!(s.all.len() > 5000, "the functions of the tree are found ({})", s.all.len());
    assert!(rs_scan::top_level_modules(&root()).len() > 100, "the modules of the tree are found");
    let problems = compare(&s.list.lengths, &s.all);
    let bad = describe(s, &problems, |p| match p {
        Problem::New { now } => Some(format!("{now} lines, the limit is {LIMIT}")),
        Problem::Grew { listed, now } => Some(format!("{now} lines, it was {listed}")),
        _ => None,
    });
    assert!(
        bad.is_empty(),
        "a production function is over {LIMIT} lines (code lines, without blank lines and comments, as clippy counts), or longer than {LIST} says (DEV-125, ADR-0066):\n{}\nSplit it into functions that each do one thing, or move a part to a function of its own; a function of the list may only get shorter. No line is added to {LIST} by a script: if a long function cannot be avoided, add its line by hand and say why in the commit.",
        bad.join("\n")
    );
}

// spec: DEV-125
#[test]
fn dev_125_every_listed_function_is_still_over_100_lines_at_its_listed_length() {
    let s = scan();
    let problems = compare(&s.list.lengths, &s.all);
    let stale = describe(s, &problems, |p| match p {
        Problem::Shrank { listed, now } => Some(format!("it is {now} lines now, the list says {listed}: write {now}")),
        Problem::Short { listed, now } => Some(format!("it is {now} lines now (at most {LIMIT}), the list says {listed}: delete the line")),
        Problem::Gone { listed } => Some(format!("there is no such function any more (the list says {listed}): delete the line")),
        _ => None,
    });
    assert!(stale.is_empty(), "{LIST} is out of date, a function got shorter or went (good!): edit the lines, or {REGEN}:\n{}", stale.join("\n"));
}

// ---- the scanner itself, on small samples ----

fn lengths_of(src: &str) -> Vec<(String, usize)> {
    functions(&rs_scan::clean(src)).into_iter().map(|f| (f.name, f.code_lines)).collect()
}

fn body(n: usize) -> String {
    "    x();\n".repeat(n)
}

// spec: DEV-125
#[test]
fn dev_125_the_scan_measures_a_101_line_function_and_a_100_line_one_from_the_fn_line_to_the_closing_brace() {
    let long = format!("fn long() {{\n{}}}\n", body(99));
    assert_eq!(lengths_of(&long), [("long".to_string(), 101)]);
    let ok = format!("fn ok() {{\n{}}}\n", body(98));
    assert_eq!(lengths_of(&ok), [("ok".to_string(), 100)]);
    let mut all = Lengths::new();
    all.insert(("a.rs".into(), "long".into()), vec![101]);
    all.insert(("a.rs".into(), "ok".into()), vec![100]);
    assert_eq!(compare(&Lengths::new(), &all), [(("a.rs".to_string(), "long".to_string()), 0, Problem::New { now: 101 })]);
}

// spec: DEV-125
#[test]
fn dev_125_the_scan_leaves_out_blank_lines_comments_attributes_and_the_text_of_strings() {
    // six lines count (a signature over four lines, one of the body, the brace); comments and blank lines between do not
    let src = "/// doc\n#[inline]\nfn f(\n    a: u8, // note\n    b: u8,\n) -> u8 {\n\n    // a comment\n    /* a block\n       comment */\n    a + b\n}\n";
    assert_eq!(lengths_of(src), [("f".to_string(), 6)]);
    // a brace and a fn keyword in a string, a char and a raw string do not end or start a function
    let src = "fn f() {\n    let a = \"}\";\n    let b = '}';\n    let c = r#\"} fn g() {\"#;\n    let d = '\\'';\n}\nfn after() {}\n";
    assert_eq!(lengths_of(src), [("f".to_string(), 6), ("after".to_string(), 1)]);
}

// spec: DEV-125
#[test]
fn dev_125_the_scan_leaves_out_test_modules_and_finds_nested_functions_and_two_of_the_same_name() {
    let src = format!("fn a() {{\n    fn inner() {{\n{}    }}\n}}\n#[cfg(test)]\nmod tests {{\n    fn t() {{\n{}    }}\n}}\n#[cfg(all(test, unix))]\nfn helper() {{}}\nstruct A;\nimpl A {{ fn new() -> A {{ A }} }}\nstruct B;\nimpl B {{ fn new() -> B {{ B }} }}\n", body(3), body(200));
    let l = lengths_of(&src);
    assert_eq!(l, [("a".to_string(), 7), ("inner".to_string(), 5), ("new".to_string(), 1), ("new".to_string(), 1)]);
    let sigs: Vec<(usize, String)> = functions(&rs_scan::clean(&src)).into_iter().filter(|f| f.name == "new").map(|f| (f.line, f.signature)).collect();
    assert_eq!(sigs, [(216, "()->A".to_string()), (218, "()->B".to_string())], "the line of the `fn` keyword and the signature without white space");
    // a trait method without a body and a function type are no functions
    assert!(lengths_of("trait T { fn m(&self); }\ntype F = fn(u8) -> u8;\n").is_empty());
}

fn lens(items: &[(&str, &str, &[usize])]) -> Lengths {
    items.iter().map(|(f, n, l)| ((f.to_string(), n.to_string()), l.to_vec())).collect()
}

// spec: DEV-125
#[test]
fn dev_125_a_new_a_grown_a_shrunk_a_short_and_a_gone_function_are_told_apart() {
    let listed = lens(&[("a.rs", "grew", &[150]), ("a.rs", "shrank", &[150]), ("a.rs", "short", &[150]), ("a.rs", "gone", &[150]), ("a.rs", "same", &[150]), ("a.rs", "new", &[130, 120])]);
    let all = lens(&[("a.rs", "grew", &[151]), ("a.rs", "shrank", &[120]), ("a.rs", "short", &[100]), ("a.rs", "same", &[150]), ("a.rs", "new", &[140, 120, 101]), ("a.rs", "fine", &[100, 3])]);
    let key = |n: &str| ("a.rs".to_string(), n.to_string());
    let got = compare(&listed, &all);
    assert_eq!(
        got,
        [
            (key("gone"), 0, Problem::Gone { listed: 150 }),
            (key("grew"), 0, Problem::Grew { listed: 150, now: 151 }),
            (key("new"), 0, Problem::Grew { listed: 130, now: 140 }),
            (key("new"), 2, Problem::New { now: 101 }),
            (key("short"), 0, Problem::Short { listed: 150, now: 100 }),
            (key("shrank"), 0, Problem::Shrank { listed: 150, now: 120 }),
        ]
    );
    // regenerating lowers `shrank`, deletes `short` and `gone`, keeps `grew` as it is, adds no `new`
    let out = lowered(&listed, &all);
    assert_eq!(out, lens(&[("a.rs", "grew", &[150]), ("a.rs", "shrank", &[120]), ("a.rs", "same", &[150]), ("a.rs", "new", &[130, 120])]));
}

// spec: DEV-125
#[test]
fn dev_125_the_list_is_read_and_written_back_with_two_functions_of_one_name() {
    let text = "# header\n\na.rs | new | 120\na.rs | new | 150\nb.rs | show | 300\n";
    let list = parse(text);
    assert_eq!(list.lengths[&("a.rs".to_string(), "new".to_string())], [150, 120]);
    assert_eq!(render(&list), "# header\n\na.rs | new | 150\na.rs | new | 120\nb.rs | show | 300\n");
}
