//! Four layers, checked by a test (DEV-124, ADR-0066, #1106; TPL-066: `templates` names no add-on). Every top-level module of `src/` is
//! in one layer of `tests/layers.txt`: `base`, `shared` (services and widgets), `feature` or `shell`
//! (the app). A module uses its own layer or a lower one, and a feature does not use another
//! feature. A use that breaks this must be an exception pair of `tests/layers.txt`; the list may
//! only shrink. The same file counts the functions outside `src/app` that take `&mut ShaleApp`
//! (DEV-126), a number that may only fall.
//!
//! What the scan reads: the production code of `src/` (not test files, not `#[cfg(test)]` items),
//! with comments and strings blanked (`tests/rs_scan/mod.rs`). It finds `crate::<module>` in a path
//! or in a `use` (also `use crate::{a, b::c}`) and `super::` paths that leave a top-level module.
//! What it cannot see: a path made by a macro (`concat!`, `paste!`), a module reached through an
//! alias or glob re-export (`use crate::x as y;` is seen as x, a use of an item that another module
//! re-exports is seen as a use of that other module), a call that goes through a trait object or a
//! callback (a coupling by data, not by name), `super::` inside an inline `mod { }` of a file, and
//! the crates below `crates/`. A coupling that is only in a test is not one.

mod rs_scan;

use rs_scan::{functions, production_sources, top_level_modules};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The number of non-test functions outside `src/app` that take `&mut ShaleApp` (DEV-126). It may
/// only fall: lower it by hand when the test says it is lower. A new one is a view that should get
/// data and return actions instead (ADR-0066).
const MUT_SHALE_APP_FNS: usize = 18;

const LIST: &str = "tests/layers.txt";
const INDEX: &str = "docs/shared-modules.md";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Layer {
    Base,
    Shared,
    Feature,
    Shell,
}

impl Layer {
    fn parse(s: &str) -> Option<Layer> {
        Some(match s {
            "base" => Layer::Base,
            "shared" => Layer::Shared,
            "feature" => Layer::Feature,
            "shell" => Layer::Shell,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Layer::Base => "base",
            Layer::Shared => "shared",
            Layer::Feature => "feature",
            Layer::Shell => "shell",
        }
    }
}

/// The content of `tests/layers.txt`.
#[derive(Clone, Default)]
struct Lists {
    /// The comment lines before the first section, kept as they are.
    header: String,
    layers: BTreeMap<String, Layer>,
    /// `(from, to)`: `from` may use `to` although it should not.
    exceptions: BTreeSet<(String, String)>,
}

fn parse(text: &str) -> Lists {
    let mut lists = Lists::default();
    let mut section = "";
    for (n, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if t.starts_with('#') {
            if section.is_empty() {
                lists.header.push_str(line);
                lists.header.push('\n');
            }
            continue;
        }
        if t == "[modules]" || t == "[exceptions]" {
            section = if t == "[modules]" { "modules" } else { "exceptions" };
            continue;
        }
        let bad = |what: &str| panic!("{LIST}:{}: {what}: `{t}`", n + 1);
        let parts: Vec<&str> = t.split_whitespace().collect();
        match (section, parts.as_slice()) {
            ("modules", [module, layer]) => match Layer::parse(layer) {
                Some(l) => {
                    lists.layers.insert(module.to_string(), l);
                }
                None => bad("the layer is base, shared, feature or shell"),
            },
            ("exceptions", [from, "->", to]) => {
                lists.exceptions.insert((from.to_string(), to.to_string()));
            }
            _ => bad("a line is `module layer` in [modules] and `from -> to` in [exceptions]"),
        }
    }
    lists
}

fn render(lists: &Lists) -> String {
    let mut out = lists.header.clone();
    out.push_str("\n[modules]\n");
    for (m, l) in &lists.layers {
        out.push_str(&format!("{m} {}\n", l.name()));
    }
    out.push_str("\n[exceptions]\n");
    for (a, b) in &lists.exceptions {
        out.push_str(&format!("{a} -> {b}\n"));
    }
    out
}

/// One use of a top-level module by another: where it is.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Site {
    file: String,
    line: usize,
}

/// The top-level module a file belongs to, and the module path of the file itself.
fn module_path(rel: &str) -> Option<Vec<String>> {
    let inner = rel.strip_prefix("src/")?.strip_suffix(".rs")?;
    let mut path: Vec<String> = inner.split('/').map(str::to_string).collect();
    if path.last().is_some_and(|l| l == "mod") {
        path.pop();
    }
    (!(path.len() == 1 && path[0] == "main")).then_some(path)
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The names that start a path tree at `pos` (after `crate::`): `x` for `x::y`, and `a`, `b` for
/// `{a, b::c, self}` (a nested group is read the same way inside its element).
fn tree_roots(c: &[char], pos: usize) -> Vec<String> {
    let mut k = pos;
    while k < c.len() && c[k].is_whitespace() {
        k += 1;
    }
    let ident_at = |from: usize| -> String { c[from..].iter().take_while(|ch| is_ident(**ch)).collect() };
    if c.get(k) != Some(&'{') {
        return vec![ident_at(k)];
    }
    let mut out = Vec::new();
    let mut depth = 0;
    let mut element_start = false;
    while k < c.len() {
        match c[k] {
            '{' => {
                depth += 1;
                element_start = depth == 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            ',' => element_start = depth == 1,
            ch if ch.is_whitespace() => {}
            _ => {
                if element_start {
                    out.push(ident_at(k));
                    element_start = false;
                }
            }
        }
        k += 1;
    }
    out
}

/// The top-level modules a cleaned file uses, with the line of each use.
fn module_uses(rel: &str, code: &str, modules: &BTreeSet<String>) -> Vec<(String, usize)> {
    let Some(path) = module_path(rel) else { return Vec::new() };
    let from = path[0].clone();
    let c: Vec<char> = code.chars().collect();
    let word_at = |i: usize, w: &str| -> bool { c[i..].iter().take(w.len()).collect::<String>() == w && (i == 0 || !is_ident(c[i - 1])) && !c.get(i + w.len()).is_some_and(|ch| is_ident(*ch)) };
    let after_colons = |mut k: usize| -> Option<usize> {
        while k < c.len() && c[k].is_whitespace() {
            k += 1;
        }
        (c.get(k) == Some(&':') && c.get(k + 1) == Some(&':')).then_some(k + 2)
    };
    let mut found = Vec::new();
    let mut line = 1;
    let mut i = 0;
    while i < c.len() {
        if c[i] == '\n' {
            line += 1;
        } else if (c[i] == 'c' && word_at(i, "crate") && (i == 0 || c[i - 1] != '$')) || (c[i] == 's' && word_at(i, "super")) {
            let mut roots = Vec::new();
            if c[i] == 'c' {
                if let Some(p) = after_colons(i + 5) {
                    roots = tree_roots(&c, p);
                }
            } else if !c[..i].iter().rev().find(|ch| !ch.is_whitespace()).is_some_and(|ch| *ch == ':') {
                // the start of a `super::super::..` chain: how many levels does it climb?
                let (mut up, mut k) = (0, i);
                while k < c.len() && word_at(k, "super") {
                    match after_colons(k + 5) {
                        Some(p) => {
                            up += 1;
                            k = p;
                            while k < c.len() && c[k].is_whitespace() {
                                k += 1;
                            }
                        }
                        None => break,
                    }
                }
                if up > 0 && up == path.len() {
                    roots = tree_roots(&c, k);
                }
            }
            for r in roots {
                if modules.contains(&r) && r != from {
                    found.push((r, line));
                }
            }
        }
        i += 1;
    }
    found
}

/// Does a use of `to` by `from` break the rule?
fn breaks_rule(layers: &BTreeMap<String, Layer>, from: &str, to: &str) -> bool {
    match (layers.get(from), layers.get(to)) {
        (Some(a), Some(b)) => b > a || (*a == Layer::Feature && *b == Layer::Feature),
        _ => false,
    }
}

/// Every pair `(from, to)` that breaks the rule, with the places it happens.
fn violations(uses: &BTreeMap<(String, String), Vec<Site>>, layers: &BTreeMap<String, Layer>) -> BTreeMap<(String, String), Vec<Site>> {
    uses.iter().filter(|((a, b), _)| breaks_rule(layers, a, b)).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// What regenerating does to the lists: it removes what no longer holds, and adds nothing.
fn lowered(lists: &Lists, modules: &BTreeSet<String>, broken: &BTreeMap<(String, String), Vec<Site>>) -> Lists {
    let mut out = lists.clone();
    out.layers.retain(|m, _| modules.contains(m));
    out.exceptions.retain(|pair| broken.contains_key(pair));
    out
}

fn all_uses(modules: &BTreeSet<String>) -> BTreeMap<(String, String), Vec<Site>> {
    let mut uses: BTreeMap<(String, String), Vec<Site>> = BTreeMap::new();
    for s in production_sources(&root(), "src") {
        let Some(path) = module_path(&s.rel) else { continue };
        for (to, line) in module_uses(&s.rel, &s.code, modules) {
            uses.entry((path[0].clone(), to)).or_default().push(Site { file: s.rel.clone(), line });
        }
    }
    uses
}

struct Scan {
    modules: BTreeSet<String>,
    lists: Lists,
    broken: BTreeMap<(String, String), Vec<Site>>,
}

/// Reads the tree and the list once; with `SHALE_REGEN_LISTS` set it first rewrites the list
/// (removing what no longer holds, never adding).
fn scan() -> &'static Scan {
    static SCAN: OnceLock<Scan> = OnceLock::new();
    SCAN.get_or_init(|| {
        let modules: BTreeSet<String> = top_level_modules(&root()).into_iter().collect();
        let path = root().join(LIST);
        let mut lists = parse(&fs::read_to_string(&path).unwrap_or_else(|e| panic!("{LIST} cannot be read: {e}")));
        let uses = all_uses(&modules);
        let mut broken = violations(&uses, &lists.layers);
        if std::env::var_os("SHALE_REGEN_LISTS").is_some() {
            lists = lowered(&lists, &modules, &broken);
            fs::write(&path, render(&lists)).unwrap();
            broken = violations(&uses, &lists.layers);
        }
        Scan { modules, lists, broken }
    })
}

const REGEN: &str = "`SHALE_REGEN_LISTS=1 cargo test --test layers --test fn_length` removes the lines that no longer hold (it never adds one)";

// spec: DEV-124
#[test]
fn dev_124_every_top_level_module_is_in_exactly_one_layer() {
    let s = scan();
    let missing: Vec<&String> = s.modules.iter().filter(|m| !s.lists.layers.contains_key(*m)).collect();
    let gone: Vec<&String> = s.lists.layers.keys().filter(|m| !s.modules.contains(*m)).collect();
    assert!(
        missing.is_empty(),
        "{LIST} lists no layer for these modules of src/: {missing:?}. Add one line `<module> <layer>` to [modules] for each, in sorted place: base (no window, no feature), shared (a service or widget that features use), feature (one thing a person uses) or shell (the app itself). See ADR-0066."
    );
    assert!(gone.is_empty(), "{LIST} lists modules that are not in src/ any more: {gone:?}. Delete their lines ({REGEN}).");
    assert!(s.modules.len() > 100, "the modules of src/ are found ({})", s.modules.len());
}

// spec: DEV-124, DEV-241
#[test]
fn dev_124_no_module_uses_a_higher_layer_or_a_sibling_feature_except_the_listed_pairs() {
    let s = scan();
    let new: Vec<String> = s
        .broken
        .iter()
        .filter(|(pair, _)| !s.lists.exceptions.contains(*pair))
        .map(|((a, b), sites)| {
            let kind = if s.lists.layers[b] > s.lists.layers[a] { "a higher layer" } else { "another feature" };
            format!("{a} ({}) uses {b} ({}), {kind}: {} places, first {}:{}", s.lists.layers[a].name(), s.lists.layers[b].name(), sites.len(), sites[0].file, sites[0].line)
        })
        .collect();
    assert!(
        new.is_empty(),
        "a module uses a higher layer or another feature (DEV-124, ADR-0066):\n{}\nMove what both need down to a shared module, or return an action of your own type instead of calling the other. A pair is never added by a script: if it cannot be avoided now, add the line `<from> -> <to>` to [exceptions] of {LIST} by hand and name the issue that removes it in the commit.",
        new.join("\n")
    );
}

// spec: DEV-124
#[test]
fn dev_124_every_exception_pair_still_matches_a_use() {
    let s = scan();
    let stale: Vec<String> = s.lists.exceptions.iter().filter(|p| !s.broken.contains_key(*p)).map(|(a, b)| format!("{a} -> {b}")).collect();
    assert!(stale.is_empty(), "these exception pairs of {LIST} no longer match a use that breaks the rule: delete the lines, the coupling is gone ({REGEN}):\n{}", stale.join("\n"));
}

/// The module names that have a line in the index: the text between the first pair of backticks
/// of a list line (`- `time` ...`).
fn indexed(text: &str) -> Vec<(String, String)> {
    text.lines().filter_map(|l| l.strip_prefix("- `")).filter_map(|r| r.split_once('`')).map(|(name, rest)| (name.to_string(), rest.trim().to_string())).collect()
}

// spec: DEV-124
#[test]
fn dev_124_every_base_and_shared_module_has_a_line_in_the_index_and_no_line_names_a_gone_module() {
    let s = scan();
    let text = fs::read_to_string(root().join(INDEX)).unwrap_or_else(|e| panic!("{INDEX} cannot be read: {e}"));
    let lines = indexed(&text);
    let low: BTreeSet<&String> = s.lists.layers.iter().filter(|(_, l)| **l <= Layer::Shared).map(|(m, _)| m).collect();
    let named: BTreeSet<&String> = lines.iter().map(|(n, _)| n).collect();
    let missing: Vec<&&String> = low.iter().filter(|m| !named.contains(**m)).collect();
    assert!(missing.is_empty(), "{INDEX} has no line for these base or shared modules: {missing:?}. Add `- `<module>` what it does; when to use it` under the heading of its purpose, from the module's own doc comment.");
    let extra: Vec<&&String> = named.iter().filter(|n| !low.contains(**n)).collect();
    assert!(extra.is_empty(), "{INDEX} has a line for modules that are gone or are not base or shared (see {LIST}): {extra:?}. Delete the line, or move the module's layer.");
    for (name, text) in &lines {
        assert!(text.chars().count() >= 25, "the line of `{name}` in {INDEX} says too little: write what it does and when to use it");
    }
    assert_eq!(lines.len(), named.len(), "a module has two lines in {INDEX}");
}

/// Does the parameter list of a function (the text of its signature, without white space) take
/// `&mut ShaleApp`?
fn takes_mut_shale_app(signature: &str) -> bool {
    let Some(open) = signature.find('(') else { return false };
    let mut depth = 0;
    let mut params = "";
    for (k, ch) in signature.char_indices().skip_while(|(k, _)| *k < open) {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    params = &signature[open + 1..k];
                    break;
                }
            }
            _ => {}
        }
    }
    params.match_indices("ShaleApp").any(|(at, _)| {
        let before = &params[..at];
        let before = before.strip_suffix("crate::app::").or_else(|| before.strip_suffix("app::")).unwrap_or(before);
        before.ends_with("&mut") || before.rfind("&'").is_some_and(|p| before[p + 2..].strip_suffix("mut").is_some_and(|l| l.chars().all(is_ident)))
    })
}

/// The non-test functions outside `src/app` that take `&mut ShaleApp`, as `file:line name`.
fn mut_shale_app_fns() -> Vec<String> {
    let mut out = Vec::new();
    for s in production_sources(&root(), "src") {
        if s.rel == "src/app.rs" || s.rel.starts_with("src/app/") {
            continue;
        }
        for f in functions(&s.code) {
            if takes_mut_shale_app(&f.signature) {
                out.push(format!("{}:{} {}", s.rel, f.line, f.name));
            }
        }
    }
    out
}

// spec: DEV-126
#[test]
fn dev_126_the_functions_outside_app_that_take_mut_shale_app_only_fall_in_number() {
    let found = mut_shale_app_fns();
    assert!(
        found.len() <= MUT_SHALE_APP_FNS,
        "{} functions outside src/app take `&mut ShaleApp`, the limit is {MUT_SHALE_APP_FNS} (DEV-126): a new view gets a small read-only context and returns actions of its own type. The newest places:\n{}",
        found.len(),
        found.iter().rev().take(10).cloned().collect::<Vec<_>>().join("\n")
    );
    assert!(found.len() == MUT_SHALE_APP_FNS, "only {} functions outside src/app take `&mut ShaleApp`: lower MUT_SHALE_APP_FNS in tests/layers.rs to {} (it may only fall, DEV-126)", found.len(), found.len());
}

// ---- the scanner itself, on small samples ----

fn mods(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|s| s.to_string()).collect()
}

fn found(rel: &str, src: &str, names: &[&str]) -> Vec<(String, usize)> {
    module_uses(rel, &rs_scan::clean(src), &mods(names))
}

// spec: DEV-124
#[test]
fn dev_124_the_scan_reads_use_groups_paths_in_code_and_super_paths_that_leave_a_module() {
    let m = ["a", "b", "c", "d", "e", "f", "g", "h", "mail"];
    // a group, a nested group and a plain path
    let src = "use crate::{a, b::c, d::{x, y}};\nuse crate::e;\nfn f() { crate::f::run(); }\n";
    assert_eq!(found("src/mail/x.rs", src, &m), [("a".into(), 1), ("b".into(), 1), ("d".into(), 1), ("e".into(), 2), ("f".into(), 3)]);
    // a group over several lines, with `self`, a glob and an alias
    let src = "use crate::{\n    a::{self, A},\n    b as bb,\n    c::*,\n};\n";
    assert_eq!(found("src/mail/x.rs", src, &m), [("a".into(), 1), ("b".into(), 1), ("c".into(), 1)], "the line of `crate`");
    // super: from src/mail/ui/x.rs one `super` stays inside mail, three leave to the crate root
    assert!(found("src/mail/ui/x.rs", "use super::a::x;\nuse super::super::a;\n", &m).is_empty());
    assert_eq!(found("src/mail/ui/x.rs", "use super::super::super::g::x;\nfn f() { super::super::super::{h, mail}; }\n", &m), [("g".into(), 1), ("h".into(), 2)]);
    assert_eq!(found("src/mail.rs", "use super::g;\n", &m), [("g".into(), 1)]);
    assert!(found("src/mail/mod.rs", "use super::g;\n", &m).len() == 1, "mail/mod.rs is the module `mail`, one super leaves it");
    // its own module, `pub(crate)`, `$crate`, a name that is no module, and `main.rs` are not uses
    assert!(found("src/mail/x.rs", "use crate::mail::y;\npub(crate) fn f() {}\nmacro_rules! m { () => { $crate::a::b() } }\nuse crate::zzz;\n", &m).is_empty());
    assert!(found("src/main.rs", "use crate::a;\n", &m).is_empty());
}

// spec: DEV-124
#[test]
fn dev_124_the_scan_ignores_comments_strings_and_test_code() {
    let m = ["a", "b", "c"];
    let src = "// use crate::a;\n/* crate::b::x() */\nfn f() { let s = \"crate::c::y\"; let r = r#\"crate::a\"#; let ch = '{'; crate::b::z(); }\n#[cfg(test)]\nmod tests {\n    use crate::c;\n    fn t() { crate::a::q(); }\n}\n#[cfg(all(test, unix))]\nuse crate::a;\n";
    assert_eq!(found("src/mail/x.rs", src, &m), [("b".into(), 3)]);
    // a test attribute on a field and on an argument cuts that and nothing after it
    let src = "struct S { x: u8, #[cfg(test)] y: crate::a::T, z: crate::b::T }\n";
    assert_eq!(found("src/mail/x.rs", src, &m), [("b".into(), 1)]);
}

fn layers_of(list: &[(&str, Layer)]) -> BTreeMap<String, Layer> {
    list.iter().map(|(m, l)| (m.to_string(), *l)).collect()
}

// spec: DEV-124
#[test]
fn dev_124_a_sideways_or_upward_use_breaks_the_rule_and_a_downward_use_or_the_same_layer_does_not() {
    let l = layers_of(&[("t", Layer::Base), ("w", Layer::Shared), ("w2", Layer::Shared), ("chat", Layer::Feature), ("mail", Layer::Feature), ("app", Layer::Shell)]);
    assert!(breaks_rule(&l, "chat", "mail"), "a feature does not use another feature");
    assert!(breaks_rule(&l, "t", "w"), "base uses shared: upward");
    assert!(breaks_rule(&l, "w", "chat"), "shared uses a feature: upward");
    assert!(breaks_rule(&l, "mail", "app"), "a feature uses the shell: upward");
    assert!(!breaks_rule(&l, "chat", "w") && !breaks_rule(&l, "chat", "t") && !breaks_rule(&l, "app", "chat"), "downward is fine");
    assert!(!breaks_rule(&l, "w", "w2"), "the same layer is fine for base, shared and shell");
    assert!(!breaks_rule(&l, "x", "chat"), "a module with no layer is another test's failure");
    // the sites of the broken pairs only
    let mut uses = BTreeMap::new();
    uses.insert(("chat".to_string(), "mail".to_string()), vec![Site { file: "src/chat/a.rs".into(), line: 3 }]);
    uses.insert(("chat".to_string(), "w".to_string()), vec![Site { file: "src/chat/a.rs".into(), line: 4 }]);
    let v = violations(&uses, &l);
    assert_eq!(v.keys().collect::<Vec<_>>(), [&("chat".to_string(), "mail".to_string())]);
}

// spec: DEV-124
#[test]
fn dev_124_the_list_is_read_and_written_back_and_regenerating_only_removes() {
    let text = "# header line\n# second\n\n[modules]\nchat feature\nmail feature\nold shared\nt base\n\n[exceptions]\nchat -> mail\nmail -> chat\n";
    let lists = parse(text);
    assert_eq!(lists.layers.len(), 4);
    assert_eq!(render(&lists), "# header line\n# second\n\n[modules]\nchat feature\nmail feature\nold shared\nt base\n\n[exceptions]\nchat -> mail\nmail -> chat\n");
    // `old` is gone from src/, `mail -> chat` no longer happens, `chat -> t` happens but is not listed, `new` has no line
    let mut broken = BTreeMap::new();
    broken.insert(("chat".to_string(), "mail".to_string()), vec![]);
    broken.insert(("chat".to_string(), "t".to_string()), vec![]);
    let out = lowered(&lists, &mods(&["chat", "mail", "t", "new"]), &broken);
    assert_eq!(out.layers.keys().collect::<Vec<_>>(), ["chat", "mail", "t"]);
    assert_eq!(out.exceptions.iter().collect::<Vec<_>>(), [&("chat".to_string(), "mail".to_string())], "nothing is added: a new pair and a new module need a hand edit");
}

// spec: DEV-124
#[test]
fn dev_124_the_index_is_read_by_the_first_name_in_backticks_of_each_list_line() {
    let text = "# Shared modules\n\n## Time\n\n- `time` what it does; when to use it\n- `a_b` second line, see `time`\nprose with `code` is no line\n";
    let lines = indexed(text);
    assert_eq!(lines.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["time", "a_b"]);
}

// spec: DEV-126
#[test]
fn dev_126_the_count_sees_a_mut_shale_app_parameter_and_not_a_return_type_or_a_shared_borrow() {
    assert!(takes_mut_shale_app("(app:&mutShaleApp,ui:&mutUi)->bool"));
    assert!(takes_mut_shale_app("<'a>(ui:&mutUi,app:&'amutShaleApp)"));
    assert!(takes_mut_shale_app("(app:&mutcrate::app::ShaleApp)"));
    assert!(takes_mut_shale_app("(f:impl Fn(&mutShaleApp))".replace(' ', "").as_str()), "a callback type in the parameters counts too");
    assert!(!takes_mut_shale_app("(app:&ShaleApp)"));
    assert!(!takes_mut_shale_app("(&mutself)->&mutShaleApp"));
}

// spec: DEV-126
#[test]
fn dev_126_the_count_reads_the_signature_of_every_function_of_a_file_and_leaves_test_functions_out() {
    let src = "fn a(app: &mut ShaleApp) {\n    x();\n}\nimpl V {\n    fn b(&mut self, a: &ShaleApp) {}\n}\n#[cfg(test)]\nmod tests {\n    fn t(app: &mut ShaleApp) {}\n}\nfn c<'a>(\n    app: &'a mut crate::app::ShaleApp,\n) -> bool {\n    true\n}\n";
    let fns = functions(&rs_scan::clean(src));
    let hits: Vec<(&str, usize, usize)> = fns.iter().filter(|f| takes_mut_shale_app(&f.signature)).map(|f| (f.name.as_str(), f.line, f.code_lines)).collect();
    assert_eq!(hits, [("a", 1, 3), ("c", 11, 5)]);
}
