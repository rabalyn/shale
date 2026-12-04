//! What a note's text can never become in the Typst export (SEC-086): code. A formula and a line of text are parsed again by Typst's
//! own parser, and no `#` of code mode may be in what comes out of them.

use super::writer::{escape, math_of};
use crate::property_test_support::config;
use proptest::prelude::*;
use typst::syntax::{parse, parse_math, SyntaxKind, SyntaxNode};

/// Every kind in the tree.
fn kinds(node: &SyntaxNode, out: &mut Vec<SyntaxKind>) {
    out.push(node.kind());
    for child in node.children() {
        kinds(child, out);
    }
}

/// What the parse of `typst` as math has that a formula of a note must not have: code mode in any form, and a syntax error.
fn math_problem(typst: &str) -> Option<String> {
    let mut all = Vec::new();
    kinds(&parse_math(typst), &mut all);
    const CODE: [SyntaxKind; 12] = [
        SyntaxKind::Hash,
        SyntaxKind::Let,
        SyntaxKind::Set,
        SyntaxKind::Show,
        SyntaxKind::Import,
        SyntaxKind::Include,
        SyntaxKind::CodeBlock,
        SyntaxKind::Closure,
        SyntaxKind::Contextual,
        SyntaxKind::Conditional,
        SyntaxKind::WhileLoop,
        SyntaxKind::ForLoop,
    ];
    all.iter().find(|k| CODE.contains(k) || **k == SyntaxKind::Error).map(|k| format!("{k:?} in the parse of {typst}"))
}

/// Pieces of a formula that are awkward for the writer: commands with arguments, brackets, quotes and the characters of code.
const PIECES: &[&str] = &[
    "\\sqrt[",
    "\\sqrt",
    "\\frac",
    "\\binom",
    "\\left",
    "\\right",
    "\\text{",
    "\\mathbf{",
    "\\tag{",
    "\\begin{pmatrix}",
    "\\end{pmatrix}",
    "\\begin{cases}",
    "\\end{cases}",
    "\\begin{aligned}",
    "\\end{aligned}",
    "{",
    "}",
    "[",
    "]",
    "(",
    ")",
    "#",
    "#\"x\"",
    "#let x = 1",
    "$",
    "\"",
    "\"\"\"",
    "\\",
    "\\\\",
    "\\#",
    "^",
    "_",
    "@",
    "<",
    ">",
    "/",
    "//",
    "/*",
    ":",
    "&",
    "'",
    "`",
    "a",
    "x",
    "1",
    "3.14",
    " ",
    "\\alpha",
    "\\unknown",
    "\\{",
];

fn pieces() -> impl Strategy<Value = Vec<&'static str>> {
    prop::collection::vec(prop::sample::select(PIECES), 0..16)
}

proptest! {
    #![proptest_config(config())]

    // spec: SEC-086
    #[test]
    fn sec_086_no_formula_becomes_typst_code(parts in pieces()) {
        let tex = parts.concat();
        let (typst, _) = math_of(&tex);
        prop_assert_eq!(math_problem(&typst), None, "from {:?}", tex);
    }

    // spec: SEC-086
    #[test]
    fn sec_086_no_text_becomes_typst_code(parts in pieces()) {
        let text = parts.concat();
        let mut all = Vec::new();
        kinds(&parse(&escape(&text)), &mut all);
        let forbidden = [SyntaxKind::Hash, SyntaxKind::Dollar, SyntaxKind::RawDelim, SyntaxKind::Label, SyntaxKind::RefMarker, SyntaxKind::LineComment, SyntaxKind::BlockComment];
        prop_assert!(all.iter().all(|k| !forbidden.contains(k)), "{:?} from {:?}", all, text);
    }
}

// spec: SEC-086
#[test]
fn sec_086_the_regressions_of_the_math_writer_parse_as_math_without_code() {
    for tex in ["\\sqrt[#\"x\"]{y}", "\\sqrt[#let x = 1]{y}", "a \" b \\text{ \" } c", "\\left# x \\right#", "\\left\" x \\right\"", "\\left\\{ x \\right\\}", "\\left( x \\right.", "a^\\\\", "\\frac{(}{)}", "\\sqrt[", "\\left"] {
        let (typst, _) = math_of(tex);
        assert_eq!(math_problem(&typst), None, "{tex}: {typst}");
    }
}
