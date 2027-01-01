//! A ratchet for what may be done by mouse only (UX-002, rabalyn/shale#1787). The scan counts, per production file of `src/`,
//! the patterns that usually make something mouse-only, and `tests/mouse_only.txt` holds what there is today, so that the
//! list only shrinks. It counts, it does not measure time and it does not run the app.
//!
//! What is counted: a context menu opened by the right click alone (`.context_menu(`, instead of
//! `menu_key::context_menu`, UX-003), the pointer's double, right and middle click, the start of a drag, and a click or drag
//! area (`Sense::click`, `Sense::drag`) in a function that shows no keyboard focus and asks no menu key.
//!
//! What it cannot see: whether a keyboard route exists (an entry that got one stays in the list with a note), and code that
//! names a helper without using it rightly.

mod rs_scan;

use rs_scan::{functions, production_sources, top_level_modules};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

const LIST: &str = "tests/mouse_only.txt";

/// The pointer's own gestures, counted wherever they stand.
const GESTURES: [&str; 6] = [".context_menu(", "secondary_clicked(", "double_clicked(", "middle_clicked(", "dnd_drag_source", "drag_started("];
/// The areas made by hand, counted when their function has none of the words of [`REACHED`].
const AREAS: [&str; 2] = ["Sense::click", "Sense::drag"];
const REACHED: [&str; 7] = ["focus_ring", "ringed", "hover_ring", "button_like", "has_focus", "menu_key", "icon_button"];

/// `(file, pattern)`, and how often.
type Counts = BTreeMap<(String, String), usize>;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The lines (from 0) of the functions of `code` that reach the keyboard in one of the ways of [`REACHED`].
fn reached(code: &str) -> Vec<(usize, usize)> {
    let lines: Vec<&str> = code.lines().collect();
    let mut out = Vec::new();
    for f in functions(code) {
        let (start, mut end, mut left) = (f.line - 1, f.line - 1, f.code_lines);
        while left > 0 && end < lines.len() {
            left -= usize::from(!lines[end].trim().is_empty());
            end += 1;
        }
        if lines[start..end].iter().any(|l| REACHED.iter().any(|w| l.contains(w))) {
            out.push((start, end));
        }
    }
    out
}

/// What one file of cleaned code has, by pattern.
fn count(code: &str) -> BTreeMap<&'static str, usize> {
    let fine = reached(code);
    let mut out = BTreeMap::new();
    for (n, line) in code.lines().enumerate() {
        for p in GESTURES {
            *out.entry(p).or_insert(0) += line.matches(p).count();
        }
        if !fine.iter().any(|(a, b)| (*a..*b).contains(&n)) {
            for p in AREAS {
                *out.entry(p).or_insert(0) += line.matches(p).count();
            }
        }
    }
    out.retain(|_, n| *n > 0);
    out
}

/// The functions of `code` that have `pattern`, as they are declared, for the message.
fn places(code: &str, pattern: &str) -> Vec<String> {
    let lines: Vec<&str> = code.lines().collect();
    functions(code).into_iter().filter(|f| lines[f.line - 1..(f.line - 1 + f.code_lines).min(lines.len())].iter().any(|l| l.contains(pattern))).map(|f| format!("line {}: fn {}{}", f.line, f.name, f.signature)).collect()
}

fn found() -> Counts {
    let mut out = Counts::new();
    for s in production_sources(&root(), "src") {
        for (p, n) in count(&s.code) {
            out.insert((s.rel.clone(), p.to_string()), n);
        }
    }
    out
}

/// The list: the head of comments, and each entry with its count and note.
struct List {
    header: String,
    entries: BTreeMap<(String, String), (usize, String)>,
}

fn parse(text: &str) -> List {
    let mut list = List { header: String::new(), entries: BTreeMap::new() };
    for (n, line) in text.lines().enumerate() {
        let t = line.trim();
        if t.starts_with('#') && list.entries.is_empty() {
            list.header.push_str(line);
            list.header.push('\n');
            continue;
        }
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = t.splitn(4, '|').map(str::trim).collect();
        match parts.as_slice() {
            [file, pattern, count, rest @ ..] if count.parse::<usize>().is_ok() => {
                list.entries.insert((file.to_string(), pattern.to_string()), (count.parse().unwrap(), rest.first().unwrap_or(&"").to_string()));
            }
            _ => panic!("{LIST}:{}: a line is `file | pattern | count` or `file | pattern | count | note`: `{t}`", n + 1),
        }
    }
    list
}

fn render(list: &List) -> String {
    let mut out = list.header.clone();
    for ((file, pattern), (n, note)) in &list.entries {
        let note = if note.is_empty() { String::new() } else { format!(" | {note}") };
        out.push_str(&format!("{file} | {pattern} | {n}{note}\n"));
    }
    out
}

/// The entries that are new or higher than the list, and those that are lower or gone.
fn compare(list: &List, found: &Counts) -> (Vec<String>, Vec<String>) {
    let (mut more, mut less) = (Vec::new(), Vec::new());
    for ((file, pattern), &now) in found {
        let listed = list.entries.get(&(file.clone(), pattern.clone())).map_or(0, |e| e.0);
        if now > listed {
            more.push(format!("{file}: `{pattern}` {now} times, the list says {listed}"));
        }
    }
    for ((file, pattern), (listed, _)) in &list.entries {
        let now = found.get(&(file.clone(), pattern.clone())).copied().unwrap_or(0);
        if now < *listed {
            less.push(format!("{file}: `{pattern}` {now} times now, the list says {listed}"));
        }
    }
    (more, less)
}

// spec: UX-002
#[test]
fn ux_002_nothing_new_is_done_by_mouse_only() {
    let path = root().join(LIST);
    let mut list = parse(&fs::read_to_string(&path).unwrap_or_else(|e| panic!("{LIST} cannot be read: {e}")));
    let found = found();
    assert!(top_level_modules(&root()).len() > 100, "the modules of the tree are found");
    assert!(found.len() > 20, "the patterns of the tree are found ({})", found.len());
    if std::env::var_os("SHALE_REGEN_LISTS").is_some() {
        // only downwards: a number is lowered or a line deleted, never added or raised
        list.entries.retain(|k, e| {
            e.0 = e.0.min(found.get(k).copied().unwrap_or(0));
            e.0 > 0
        });
        fs::write(&path, render(&list)).unwrap();
    }
    let (mut more, less) = compare(&list, &found);
    for s in production_sources(&root(), "src") {
        for line in &mut more {
            if let Some(p) = GESTURES.iter().chain(&AREAS).find(|p| line.starts_with(&format!("{}: `{p}`", s.rel))) {
                line.push_str(&format!("\n    {}", places(&s.code, p).join("\n    ")));
            }
        }
    }
    assert!(
        more.is_empty(),
        "something new can be done by mouse only (UX-002):\n{}\nGive it a way by keyboard and a visible focus: a context menu with `menu_key::context_menu`, an area made by hand with `clickable::focus_ring` or a helper of `clickable`, a gesture with a key action or a menu entry. If it has its way already, raise the line in {LIST} by hand and note the way behind it.",
        more.join("\n")
    );
    assert!(less.is_empty(), "{LIST} is out of date, something got a way by keyboard (good!): lower the lines, or run with SHALE_REGEN_LISTS=1:\n{}", less.join("\n"));
}

// spec: UX-002
#[test]
fn ux_002_the_guard_counts_gestures_and_bare_areas_and_names_what_grew() {
    let code = rs_scan::clean("fn a(ui: &Ui) {\n    let r = ui.interact(x, id, Sense::click());\n    r.context_menu(|_| {});\n}\nfn b(ui: &Ui) {\n    let r = ui.interact(x, id, Sense::drag());\n    focus_ring(ui, &r);\n    menu_key::context_menu(&r, false, |_| {});\n}\n");
    assert_eq!(count(&code), BTreeMap::from([(".context_menu(", 1), ("Sense::click", 1)]));
    let list = parse("# head\nf.rs | Sense::click | 1 | a note\n");
    let found = Counts::from([(("f.rs".into(), "Sense::click".into()), 2)]);
    let (more, less) = compare(&list, &found);
    assert_eq!((more.len(), less.len()), (1, 0));
    assert_eq!(compare(&list, &Counts::new()).1.len(), 1);
    assert_eq!(render(&list), "# head\nf.rs | Sense::click | 1 | a note\n");
}
