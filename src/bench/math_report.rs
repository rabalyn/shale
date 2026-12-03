//! The math report (#779, DEV-057): which TeX commands and environments the formulas of a vault use
//! that Shale's math does not draw, ranked by how often they occur. A developer tool of the
//! `bench` build, run as `shale --math-report <vault>`; it reads the notes and changes nothing.
//!
//! A formula is what `markdown::find_math` finds (`$…$`, `$$…$$`, a ```` ```math ```` fence). A command is
//! unsupported when `math::parse` answers a formula of that command alone with "is not supported",
//! so the report follows the parser and never has a list of its own.

use crate::markdown;
use crate::math::parse::parse;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The most characters of an example formula in the report.
const EXAMPLE_CHARS: usize = 80;

/// What the formulas of some notes use that is not drawn.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub notes: usize,
    pub formulas: usize,
    /// formulas that do not parse
    pub failed: usize,
    /// `\command` or `\begin{env}` → how it was used
    pub unsupported: BTreeMap<String, Use>,
    /// the other reasons a formula does not parse (an unclosed brace, …) → how many formulas
    pub other: BTreeMap<String, usize>,
}

/// Where an unsupported command is used.
#[derive(Debug, Default, PartialEq)]
pub struct Use {
    /// occurrences
    pub count: usize,
    /// the notes that use it
    pub notes: BTreeSet<PathBuf>,
    /// the first formula that has it, shortened
    pub example: String,
}

/// The TeX of every formula of a note.
fn formulas(text: &str) -> Vec<String> {
    markdown::find_math(text).into_iter().map(|m| text[m.tex].trim().to_string()).collect()
}

/// The commands (`\name`) and environments (`\begin{name}`) a formula names, with how often.
fn names(tex: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = tex;
    while let Some(at) = rest.find('\\') {
        rest = &rest[at + 1..];
        let word: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
        if word.is_empty() {
            // `\\`, `\,`, `\{`: the character after a backslash is no name
            rest = rest.chars().next().map_or("", |c| &rest[c.len_utf8()..]);
            continue;
        }
        rest = &rest[word.len()..];
        match (word.as_str(), rest.strip_prefix('{').and_then(|r| r.split_once('}'))) {
            ("begin", Some((env, tail))) => {
                out.push(format!("\\begin{{{env}}}"));
                rest = tail;
            }
            ("end", Some((_, tail))) => rest = tail,
            _ => out.push(format!("\\{word}")),
        }
    }
    out
}

/// Whether Shale's math does not know `name` (`\command` or `\begin{env}`), by asking the parser.
fn unsupported(name: &str) -> bool {
    let probe = match name.strip_prefix("\\begin{").and_then(|e| e.strip_suffix('}')) {
        Some(env) => format!("\\begin{{{env}}}\\end{{{env}}}"),
        None => name.to_string(),
    };
    parse(&probe).err().is_some_and(|e| e.0.contains("is not supported"))
}

fn shorten(tex: &str) -> String {
    let one = crate::math::one_line(tex);
    if one.chars().count() <= EXAMPLE_CHARS {
        one
    } else {
        format!("{}…", one.chars().take(EXAMPLE_CHARS).collect::<String>())
    }
}

/// Count the formulas of `notes` (path, text).
pub fn report(notes: &[(PathBuf, String)]) -> Report {
    let mut r = Report { notes: notes.len(), ..Default::default() };
    let mut known: BTreeMap<String, bool> = BTreeMap::new();
    for (path, text) in notes {
        for tex in formulas(text) {
            r.formulas += 1;
            if let Err(e) = parse(&tex) {
                r.failed += 1;
                if !e.0.contains("is not supported") {
                    *r.other.entry(e.0).or_default() += 1;
                }
            }
            for name in names(&tex) {
                if *known.entry(name.clone()).or_insert_with(|| unsupported(&name)) {
                    let u = r.unsupported.entry(name).or_default();
                    u.count += 1;
                    u.notes.insert(path.clone());
                    if u.example.is_empty() {
                        u.example = shorten(&tex);
                    }
                }
            }
        }
    }
    r
}

impl Report {
    /// The report as Markdown: a summary and the unsupported names, the most used first.
    pub fn markdown(&self) -> String {
        let mut out = format!("# Math report\n\n{} notes, {} formulas, {} that do not parse.\n\n", self.notes, self.formulas, self.failed);
        if self.unsupported.is_empty() {
            out.push_str("Every command and environment the formulas use is drawn.\n");
        } else {
            out.push_str("## Not drawn\n\n| Command | Uses | Notes | Example |\n|---|---|---|---|\n");
            let mut ranked: Vec<_> = self.unsupported.iter().collect();
            ranked.sort_by(|a, b| b.1.count.cmp(&a.1.count).then(a.0.cmp(b.0)));
            for (name, u) in ranked {
                out.push_str(&format!("| `{name}` | {} | {} | `{}` |\n", u.count, u.notes.len(), u.example.replace('|', "\\|")));
            }
        }
        if !self.other.is_empty() {
            out.push_str("\n## Other reasons a formula does not parse\n\n| Reason | Formulas |\n|---|---|\n");
            let mut ranked: Vec<_> = self.other.iter().collect();
            ranked.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            for (why, n) in ranked {
                out.push_str(&format!("| {} | {n} |\n", why.replace('|', "\\|")));
            }
        }
        out
    }
}

/// The notes (`.md`) of a folder and its folders, not the hidden ones, in the order of their paths.
fn notes_of(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let path = e.path();
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            match e.file_type() {
                Ok(t) if t.is_dir() => todo.push(path),
                Ok(t) if t.is_file() && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("md")) => {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        found.push((path.strip_prefix(dir).unwrap_or(&path).to_path_buf(), text));
                    }
                }
                _ => {}
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// `shale --math-report <vault>`: print the report; the exit code of the process.
pub fn run(vault: &Path) -> i32 {
    if !vault.is_dir() {
        eprintln!("shale: {} is not a folder", vault.display());
        return 1;
    }
    print!("{}", report(&notes_of(vault)).markdown());
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(name: &str, text: &str) -> (PathBuf, String) {
        (PathBuf::from(name), text.to_string())
    }

    // spec: DEV-057
    #[test]
    fn dev_057_the_report_counts_what_the_parser_does_not_draw_most_used_first() {
        let notes = [
            note("a.md", "Inline $\\cancel{x} + \\frac{1}{2}$ and $$\\begin{align} a &= \\cancel y \\\\ b &= \\bcancel{c} \\end{align}$$\n"),
            note("b/c.md", "$\\cancel z \\sideset{}{}{a}$ and `$\\ignored$` and $\\frac{1}{x$\n```math\n\\smash{A} \\bcancel{b}\n```\n"),
        ];
        let r = report(&notes);
        assert_eq!((r.notes, r.formulas), (2, 5), "{r:?}");
        let counts: Vec<(&str, usize, usize)> = r.unsupported.iter().map(|(k, u)| (k.as_str(), u.count, u.notes.len())).collect();
        // the map is by name; the ranking by uses is the table of the Markdown
        assert_eq!(counts, [("\\bcancel", 2, 2), ("\\cancel", 3, 2), ("\\sideset", 1, 1), ("\\smash", 1, 1)], "{r:?}");
        assert!(!r.unsupported.contains_key("\\begin{align}"), "align is drawn (EDIT-177)");
        assert_eq!(r.unsupported["\\cancel"].example, "\\cancel{x} + \\frac{1}{2}");
        assert_eq!(r.failed, 5, "every formula but none: {r:?}");
        assert_eq!(r.other.len(), 1, "one other reason: the brace that is not closed: {:?}", r.other);
        let md = r.markdown();
        assert!(md.contains("2 notes, 5 formulas") && md.find("`\\cancel`").unwrap() < md.find("`\\bcancel`").unwrap(), "{md}");
    }

    // spec: DEV-057
    #[test]
    fn dev_057_an_environment_the_math_does_not_know_is_listed_and_a_clean_vault_says_so() {
        let r = report(&[note("a.md", "$$\\begin{tabular}{c} x \\end{tabular}$$ $\\frac{a}{b}$")]);
        assert!(r.unsupported.contains_key("\\begin{tabular}"), "{r:?}");
        let clean = report(&[note("a.md", "$x^2$ and $\\frac{a}{b}$ and no more"), note("b.md", "no formulas")]);
        assert!(clean.unsupported.is_empty() && clean.failed == 0);
        assert!(clean.markdown().contains("Every command and environment the formulas use is drawn."));
    }

    // spec: DEV-057
    #[test]
    fn dev_057_the_run_reads_the_notes_of_a_folder_and_skips_hidden_ones() {
        let d = test_dir::TestDir::new("math-report");
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::create_dir_all(d.join(".hidden")).unwrap();
        std::fs::write(d.join("a.md"), "$\\cancel{x}$").unwrap();
        std::fs::write(d.join("sub/b.MD"), "$\\cancel{y}$").unwrap();
        std::fs::write(d.join(".hidden/c.md"), "$\\cancel{z}$").unwrap();
        std::fs::write(d.join("d.txt"), "$\\cancel{w}$").unwrap();
        let notes = notes_of(&d);
        assert_eq!(notes.iter().map(|(p, _)| p.clone()).collect::<Vec<_>>(), [PathBuf::from("a.md"), PathBuf::from("sub/b.MD")]);
        assert_eq!(report(&notes).unsupported["\\cancel"].count, 2);
        assert_eq!(run(&d.join("missing")), 1, "a path that is no folder is an error");
    }
}
