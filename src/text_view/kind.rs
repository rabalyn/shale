//! Which files are text (VAULT-061): the scan marks a file as [`crate::vault::FileKind::Text`] by its name,
//! from a list of text and code extensions; the content check of [`super::file`] confirms it when the file
//! is opened or embedded. The language word for the highlighting is the extension, which the one syntax set of
//! `syntax.rs` (EDIT-032) knows by its token.

/// The extensions (lower case, without the dot) of the files that are text or code. A file with one of these is a
/// text file as far as the scan goes. Not in it: `md` (a note), `svg` (a picture, the formulas), `ics` (the
/// calendar), the Excalidraw and canvas files (drawings) and `base` (a base), which have their own kind.
const EXTENSIONS: &[&str] = &[
    "txt",
    "text",
    "log",
    "csv",
    "tsv",
    "ini",
    "cfg",
    "conf",
    "toml",
    "yaml",
    "yml",
    "json",
    "jsonc",
    "json5",
    "jsonl",
    "ndjson",
    "xml",
    "html",
    "htm",
    "xhtml",
    "css",
    "scss",
    "sass",
    "less",
    "js",
    "mjs",
    "cjs",
    "jsx",
    "ts",
    "tsx",
    "mts",
    "cts",
    "vue",
    "svelte",
    "rs",
    "py",
    "pyw",
    "rb",
    "go",
    "java",
    "kt",
    "kts",
    "scala",
    "groovy",
    "gradle",
    "c",
    "h",
    "cc",
    "cpp",
    "cxx",
    "hpp",
    "hh",
    "hxx",
    "cs",
    "fs",
    "vb",
    "swift",
    "m",
    "mm",
    "php",
    "pl",
    "pm",
    "lua",
    "r",
    "jl",
    "dart",
    "ex",
    "exs",
    "erl",
    "hrl",
    "hs",
    "elm",
    "clj",
    "cljs",
    "lisp",
    "el",
    "scm",
    "rkt",
    "ml",
    "mli",
    "nim",
    "zig",
    "v",
    "sv",
    "vhd",
    "vhdl",
    "sh",
    "bash",
    "zsh",
    "fish",
    "ps1",
    "bat",
    "cmd",
    "awk",
    "sql",
    "graphql",
    "gql",
    "proto",
    "tex",
    "bib",
    "sty",
    "cls",
    "rst",
    "adoc",
    "org",
    "diff",
    "patch",
    "properties",
    "env",
    "gitignore",
    "editorconfig",
    "mk",
    "cmake",
    "tf",
    "hcl",
    "nix",
    "lock",
    "srt",
    "vtt",
];

/// Names without an extension that are text (a build file): the whole name, lower case.
const NAMES: &[&str] = &["makefile", "dockerfile", "gemfile", "rakefile", "justfile", "procfile"];

/// The extensions whose files are shown plain: text with no language, or a data file a grammar would only slow down.
const PLAIN: &[&str] = &["txt", "text", "log", "csv", "tsv", "lock", "srt", "vtt", "env", "properties"];

/// The last part of a path (either kind of slash).
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The extension of a file name, lower case: `.gitignore` has `gitignore`, `a.tar.gz` has `gz`, `Makefile` none.
fn extension(name: &str) -> Option<String> {
    let (_, ext) = file_name(name).rsplit_once('.')?;
    (!ext.is_empty()).then(|| ext.to_lowercase())
}

/// Is the file called `name` (a path is fine) a text file by its name (VAULT-061)?
pub fn is_text_name(name: &str) -> bool {
    match extension(name) {
        Some(ext) => EXTENSIONS.contains(&ext.as_str()),
        None => NAMES.contains(&file_name(name).to_lowercase().as_str()),
    }
}

/// The language word of the file called `name` for [`crate::syntax`]: its extension, or its name for a build file;
/// empty (plain text) for `.txt`, a log, a table of values and the like (EDIT-203).
pub fn language_of(name: &str) -> String {
    let word = extension(name).unwrap_or_else(|| file_name(name).to_lowercase());
    if PLAIN.contains(&word.as_str()) {
        String::new()
    } else {
        word
    }
}
