//! What the log of LuaLaTeX and the output of biber say (EXT-277; moved from the host's `pdf/tex/compile.rs` and `fonts.rs`, #1239): the problems
//! with their file and line, the file TeX could not find, whether another run is asked for, whether the font names database was built, the page
//! count, and the fonts fontspec could not find. Only text goes in and out here.

/// One problem found in a log or in what biber said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub message: String,
    /// The file, from `-file-line-error`.
    pub file: Option<String>,
    pub line: Option<u32>,
    /// The file TeX could not find (`foo.sty`).
    pub missing: Option<String>,
}

impl Problem {
    /// A problem with a message only.
    pub fn plain(message: impl Into<String>) -> Problem {
        Problem { message: message.into(), file: None, line: None, missing: None }
    }

    /// What it says, in words: "Undefined control sequence." or "package foo is missing".
    pub fn what(&self) -> String {
        match &self.missing {
            Some(m) => missing_text(m),
            None => self.message.clone(),
        }
    }
}

/// "package foo is missing" for `foo.sty`.
fn missing_text(file: &str) -> String {
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    match file.rsplit_once('.').map(|(_, e)| e) {
        Some("sty") => format!("package {stem} is missing"),
        Some("cls") => format!("class {stem} is missing"),
        _ => format!("file {file} is missing"),
    }
}

/// The messages `latex` prints after the error that stopped it: not a problem of their own.
fn is_follow_up(message: &str) -> bool {
    message.contains("Emergency stop") || message.contains("Fatal error occurred") || message.contains("no output PDF file produced")
}

/// The file in `File `x.sty' not found` / `File 'x.sty' not found` / `I can't find file `x'`.
fn missing_file(message: &str) -> Option<String> {
    let quoted = |after: &str| -> Option<String> {
        let rest = message.split_once(after)?.1;
        let start = rest.find(['`', '\'', '"'])? + 1;
        let end = rest[start..].find(['\'', '`', '"'])? + start;
        Some(rest[start..end].to_string())
    };
    if message.contains("not found") {
        quoted("File ").filter(|f| !f.is_empty())
    } else {
        quoted("I can't find file ").filter(|f| !f.is_empty())
    }
}

/// `main.tex:12: Message` as (file, line, message); the file must have an extension, so that a line of text that happens to have `: 12: ` in it is
/// not taken.
pub(crate) fn split_file_line(line: &str) -> Option<(&str, u32, &str)> {
    for (i, _) in line.match_indices(':') {
        let (file, rest) = (&line[..i], &line[i + 1..]);
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if digits == 0 || file.is_empty() || !rest[digits..].starts_with(": ") {
            continue;
        }
        let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
        if file.starts_with(char::is_whitespace) || !name.contains('.') || name.ends_with('.') {
            continue;
        }
        return Some((file, rest[..digits].parse().ok()?, rest[digits + 2..].trim()));
    }
    None
}

/// TeX's message, with what it usually means here when TeX itself says nothing useful (TEX-094): "Dimension too large" is what a poster or a leaflet
/// gives when the note is too long for the page.
fn explained(message: &str) -> String {
    if message.starts_with("Dimension too large") {
        format!("{message} The note is probably too long for this kind: a poster, a leaflet or an announcement has one or two pages.")
    } else {
        message.to_string()
    }
}

/// The problems in a TeX log: `! Message` lines, and `file:line: message` lines of `-file-line-error`; the messages that only follow an error are left out.
pub fn problems(log: &str) -> Vec<Problem> {
    let mut found: Vec<Problem> = vec![];
    for line in log.lines() {
        let (file, lineno, message) = if let Some(m) = line.strip_prefix("! ") {
            (None, None, m.trim())
        } else if let Some((f, n, m)) = split_file_line(line) {
            (Some(f.to_string()), Some(n), m)
        } else {
            continue;
        };
        if message.is_empty() {
            continue;
        }
        let p = Problem { message: explained(message), file, line: lineno, missing: missing_file(message) };
        if !found.contains(&p) {
            found.push(p);
        }
    }
    let real: Vec<Problem> = found.iter().filter(|p| !is_follow_up(&p.message)).cloned().collect();
    if real.is_empty() {
        found
    } else {
        real
    }
}

/// The `ERROR` lines of biber's output as problems.
pub fn biber_problems(output: &str) -> Vec<Problem> {
    output.lines().filter_map(|l| l.split_once("ERROR - ").map(|(_, m)| Problem::plain(m.trim()))).collect()
}

/// Whether a `.bcf` (biblatex's control file) has citations: a document with only a `\printbibliography`, or none, gives biber nothing to resolve.
pub fn bcf_has_citations(bcf: &[u8]) -> bool {
    String::from_utf8_lossy(bcf).contains("<bcf:citekey")
}

/// The citation keys biber did not find (`WARN - I didn't find a database entry for 'key' (section 0)`) as warnings.
pub fn biber_warnings(output: &str) -> Vec<String> {
    let mut found: Vec<String> = vec![];
    for line in output.lines() {
        if let Some(rest) = line.split_once("I didn't find a database entry for '").map(|(_, r)| r) {
            if let Some((key, _)) = rest.split_once('\'') {
                let w = format!("citation key '{key}' was not found in the bibliography");
                if !found.contains(&w) {
                    found.push(w);
                }
            }
        }
    }
    found
}

/// Whether the log asks for another run: references, outlines or labels that changed, or a bibliography that is not made yet.
pub fn asks_rerun(log: &str) -> bool {
    const PHRASES: [&str; 5] = ["rerun to get", "please rerun", "rerun latex", "(re)run biber", "label(s) may have changed"];
    let lower = log.to_lowercase();
    PHRASES.iter().any(|p| lower.contains(p))
}

/// Whether luaotfload built its font names database in this run.
pub fn built_font_cache(log: &str) -> bool {
    log.contains("Font names database not found") || log.contains("Reload initiated")
}

/// The pages of the PDF, from the last line of the log: `Output written on main.pdf (3 pages, 12345 bytes).`
pub fn pages_of(log: &str) -> Option<u32> {
    let rest = log.lines().rev().find_map(|l| l.split_once("Output written on ").map(|(_, r)| r))?;
    let inside = rest.split_once('(')?.1;
    inside.split_whitespace().next()?.parse().ok()
}

/// What is known about a LuaLaTeX that stopped with no error line in its log (#848): the exit code, the class of the likely cause (a guess from the code
/// and the text), and the last lines of the log and of the program's own output.
pub fn unexplained_note(code: Option<i32>, log: &str, output: &str) -> String {
    let cause = match code {
        None => "the program was ended by a signal, such as an out of memory kill",
        Some(125..=127) => "the program or the container could not be started",
        _ if log.trim().is_empty() && output.trim().is_empty() => "no log and no output: the program was cut off before it wrote anything",
        _ if log.trim().is_empty() => "no log: the program stopped before it opened its log",
        _ if log.contains("luaotfload") || output.contains("luaotfload") => "the font loader (luaotfload) was running",
        _ => "an exit with no error line in the log",
    };
    let last = |text: &str| {
        let mut lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).rev().take(4).collect();
        lines.reverse();
        lines.join(" | ")
    };
    let (from_log, from_output) = (last(log), last(output));
    let mut note = format!("exit code {}, {cause}", code.map_or_else(|| "none".to_string(), |c| c.to_string()));
    if !from_log.is_empty() {
        note.push_str(&format!("; the log ends: {from_log}"));
    }
    if !from_output.is_empty() && from_output != from_log {
        note.push_str(&format!("; its output ends: {from_output}"));
    }
    note
}

/// The longest line of a TeX log (`max_print_line`): a longer line is broken there, also inside a font name.
pub const LOG_LINE: usize = 79;

/// The font names of fontspec's "The font "X" cannot be found" in the log of a compile, each once. fontspec says it on the lines after "Package
/// fontspec Error:", and TeX breaks a long line where the log has [`LOG_LINE`] characters, so the log is put together again first.
pub fn missing_fonts(log: &str) -> Vec<String> {
    let mut text = String::new();
    for line in log.lines() {
        text.push_str(line);
        if line.chars().count() != LOG_LINE {
            text.push('\n');
        }
    }
    let mut found: Vec<String> = Vec::new();
    let mut rest = text.as_str();
    while let Some((_, after)) = rest.split_once("The font \"") {
        rest = after;
        let Some((name, tail)) = after.split_once('"') else { break };
        if tail.trim_start().starts_with("cannot be found") && !name.contains('\n') && !found.iter().any(|f| f == name) {
            found.push(name.to_string());
        }
    }
    found
}

/// The font names one `\setmainfont`, `\setsansfont` or `\setmonofont` line gives fontspec: the font in the braces and the files of the faces
/// (`BoldFont=`, `ItalicFont=`, `BoldItalicFont=`). A "cannot be found" for one of them belongs to this line.
pub fn font_line_names(line: &str) -> Vec<String> {
    let mut names = Vec::new();
    let Some((_, rest)) = line.split_once('{') else { return names };
    let Some((font, after)) = rest.split_once('}') else { return names };
    names.push(font.trim().to_string());
    if let Some((options, _)) = after.trim_start().strip_prefix('[').and_then(|o| o.split_once(']')) {
        for part in options.split(',') {
            if let Some((key, value)) = part.split_once('=') {
                if key.trim().ends_with("Font") {
                    names.push(value.trim().to_string());
                }
            }
        }
    }
    names
}

/// Take the lines whose font TeX could not find out of the text of `main.tex` (TEX-057). Returns the new text and the warnings for the fonts taken
/// out; none when the error names none of the lines (the template's own font, say).
pub fn without_missing(source: &str, lines: &[String], missing: &[String]) -> Option<(String, Vec<String>)> {
    let hit = |line: &String| font_line_names(line).iter().any(|n| missing.iter().any(|m| m.eq_ignore_ascii_case(n) || m.trim_start_matches("./").eq_ignore_ascii_case(n)));
    let gone: Vec<&String> = lines.iter().filter(|l| hit(l)).collect();
    if gone.is_empty() {
        return None;
    }
    let mut text = source.to_string();
    for line in &gone {
        text = text.replacen(&format!("{line}\n"), "", 1);
    }
    let warnings = gone.iter().map(|l| format!("the font “{}” was not found by TeX; the template's font is used", font_line_names(l).first().map_or("", String::as_str))).collect();
    Some((text, warnings))
}
