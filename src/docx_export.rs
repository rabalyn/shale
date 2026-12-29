//! A note as a Word file (.docx) through pandoc (DOCX-001 to DOCX-010), the reverse of the Word import
//! (`import::docx`). Shale prepares the text of the note ([`prepare_text`]), pandoc reads it as commonmark and
//! runs Shale's Lua filter (`assets/export/shale-docx-export.lua`) on it, writes the docx with a reference
//! document ([`reference`]: the original Word file of the note, or one made of its `print-*` properties), and
//! Shale finishes what pandoc's docx writer cannot say ([`finish`]). The program is the user's (BUILD-018),
//! run like the import runs it: an argument list, no shell, stdin closed, no console window, a time limit.
//! Nothing is written before the file is finished.

mod clean;
mod diagram;
pub mod dialog;
mod finish;
mod html_warnings;
pub mod look;
mod package;
mod pictures;
mod reference;
mod thesis;
mod webp;
mod xml;

#[cfg(test)]
mod clean_tests;
#[cfg(test)]
mod export_tests;
#[cfg(test)]
mod html_sweep_tests;
#[cfg(test)]
mod html_tests;
#[cfg(test)]
mod person_tests;
#[cfg(test)]
mod schema_check;
#[cfg(test)]
mod thesis_tests;

use crate::proc_run::{self, Ending};
use crate::vault::{rel_to_string, Vault};
use crate::work_dir::WorkDir;
pub use look::PrintLook;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// The filter, built into the program and written to the work folder for each run (DOCX-002).
const FILTER: &str = include_str!("../assets/export/shale-docx-export.lua");

/// What the export says when pandoc is too old for it (DOCX-017): the Word export needs pandoc 3.0 (2023-01-18). The reader of the note has
/// `wikilinks_title_after_pipe`, which came with 3.0, and so has the `Figure` block that the filter builds; an older pandoc refuses the
/// reader before it reads the note, and `--citeproc`, which came with 2.11, is no reason of its own any more.
pub const PANDOC_TOO_OLD: &str = "The Word export needs pandoc 3.0 or newer, and this pandoc is older: install a newer pandoc (Settings → Import)";

/// The extension of [`READER`] that an older pandoc does not know: its name in the message of pandoc says that the pandoc is too old.
const NEWEST_EXTENSION: &str = "wikilinks_title_after_pipe";

/// How long pandoc may run before it is killed (DOCX-002).
pub const TIMEOUT: Duration = Duration::from_secs(120);

/// What pandoc reads a note as: Shale's Markdown, `==mark==` left to the filter (DOCX-002).
const READER: &str = "commonmark+pipe_tables+strikeout+footnotes+tex_math_dollars+fenced_divs+wikilinks_title_after_pipe+autolink_bare_uris+task_lists";

/// Where the code span of `run` backticks that `rest` starts with ends: after the next run of as many.
fn code_span_end(rest: &str, run: usize) -> Option<usize> {
    let mut at = run;
    while let Some(c) = rest[at..].chars().next() {
        if c == '`' {
            let n = rest[at..].chars().take_while(|x| *x == '`').count();
            if n == run {
                return Some(at + n);
            }
            at += n;
        } else {
            at += c.len_utf8();
        }
    }
    None
}

/// `line` with the embeds `![[target…]]` whose target `resolve` knows written with the path it gives, and
/// inline code as it is. An embed whose target `formula` gives the TeX of (a formula SVG, DOCX-019) is
/// written as that math: `$…$`, and `$$…$$` when it is all that the line holds.
fn embeds(line: &str, resolve: &dyn Fn(&str) -> Option<String>, formula: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        let rest = &line[i..];
        if rest.starts_with('`') {
            // a code span ends at a run of as many backticks; without one the backticks are text
            let run = rest.chars().take_while(|c| *c == '`').count();
            let end = code_span_end(rest, run);
            let take = end.unwrap_or(run);
            out.push_str(&rest[..take]);
            i += take;
            continue;
        }
        if let Some(inner) = rest.strip_prefix("![[").and_then(|r| r.split_once("]]").map(|(inner, _)| inner)) {
            let head = crate::markdown::wiki_split(inner).0;
            let at = head.find('#').unwrap_or(head.len());
            let end = i + 3 + inner.len() + 2;
            if let Some(tex) = formula(inner[..at].trim()) {
                let tex = crate::math::one_line(&tex);
                if line.trim() == &line[i..end] {
                    out.push_str(&format!("$${tex}$$"));
                } else {
                    out.push_str(&format!("${tex}$"));
                    // a closing `$` that a digit follows is no math to pandoc
                    if line[end..].starts_with(|c: char| c.is_ascii_digit()) {
                        out.push(' ');
                    }
                }
                i = end;
                continue;
            }
            if let Some(path) = resolve(inner[..at].trim()).filter(|p| !p.contains(pictures::UNWRITABLE)) {
                out.push_str(&format!("![[{path}{}]]", &inner[at..]));
                i += 3 + inner.len() + 2;
                continue;
            }
        }
        let c = rest.chars().next().expect("not at the end");
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// `line` with every wiki link `[[target…]]` (no embed, no link in a code span) whose target `colour` gives a colour for written as
/// `<span style="color:#rrggbb">[[target…]]</span>`: the form the filter turns into a `Shale colour RRGGBB` character style (DOCX-004,
/// DOCX-009, PPL-020). `colour` gives the lowercase `#rrggbb` that Shale computed, never a word of the note.
fn people_in(line: &str, colour: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < line.len() {
        let rest = &line[i..];
        if rest.starts_with('`') {
            let run = rest.chars().take_while(|c| *c == '`').count();
            let take = code_span_end(rest, run).unwrap_or(run);
            out.push_str(&rest[..take]);
            i += take;
            continue;
        }
        if rest.starts_with("[[") && !line[..i].ends_with('!') {
            if let Some((inner, _)) = rest[2..].split_once("]]") {
                let head = crate::markdown::wiki_split(inner).0;
                let at = head.find('#').unwrap_or(head.len());
                let end = i + 2 + inner.len() + 2;
                if let Some(hex) = colour(inner[..at].trim()) {
                    out.push_str(&format!("<span style=\"color:{hex}\">{}</span>", &line[i..end]));
                    i = end;
                    continue;
                }
            }
        }
        let c = rest.chars().next().expect("not at the end");
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// The text pandoc reads with the links to people coloured (PPL-019, PPL-020), see [`people_in`]; fenced code stays as it is.
fn people_coloured(text: &str, colour: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut open: Option<crate::markdown::FenceMark> = None;
    for line in text.split_inclusive('\n') {
        match open {
            Some(f) => {
                if f.closes(line) {
                    open = None;
                }
                out.push_str(line);
            }
            None => match crate::markdown::FenceMark::open(line) {
                Some(f) => {
                    open = Some(f);
                    out.push_str(line);
                }
                None => out.push_str(&people_in(line, colour)),
            },
        }
    }
    out
}

/// [`list_markers_kept`] for the text of one note, which an export gives to `expand_with`: before the comments of the note are taken out.
fn list_markers_prep(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains("<!--") {
        std::borrow::Cow::Owned(list_markers_kept(text))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// The comment lines of lists that the exports would strip with all other comments, kept for pandoc (DOCX-024, IMP-077):
/// `<!-- list: lower-alpha -->` (also `upper-alpha`, `lower-roman`, `upper-roman`) becomes `<!-- shale-list lower-alpha -->`
/// and an empty `<!-- -->` line, which keeps two lists apart, `<!-- shale-list -->`; the filter reads the first, and the
/// second stays a raw block between the lists, so that pandoc does not join them. Only a comment alone on its line, and not
/// in a code block or the front matter.
fn list_markers_kept(text: &str) -> String {
    if !text.contains("<!--") {
        return text.to_string();
    }
    let comments = crate::markdown::comments::find(text);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, line) in crate::markdown::lines_with_offsets(text) {
        let trimmed = line.trim();
        let inner = trimmed.strip_prefix("<!--").and_then(|t| t.strip_suffix("-->")).map(str::trim);
        let own = |c: &std::ops::Range<usize>| c.start == start + (line.len() - line.trim_start().len()) && c.end == start + line.trim_end().len();
        let kept = match inner {
            Some("") => Some("<!-- shale-list -->".to_string()),
            Some(i) => i.strip_prefix("list:").map(str::trim).filter(|s| ["lower-alpha", "upper-alpha", "lower-roman", "upper-roman"].contains(s)).map(|s| format!("<!-- shale-list {s} -->")),
            None => None,
        };
        if let Some(kept) = kept.filter(|_| comments.iter().any(own)) {
            let lead = line.len() - line.trim_start().len();
            out.push_str(&text[at..start + lead]);
            out.push_str(&kept);
            at = start + line.trim_end().len();
        }
    }
    out.push_str(&text[at..]);
    out
}

/// [`prepare_text_with`] for a note without formula SVGs.
#[cfg(test)]
pub fn prepare_text(text: &str, resolve: &dyn Fn(&str) -> Option<String>) -> String {
    prepare_text_with(text, resolve, &|_| None)
}

/// The text pandoc reads (DOCX-003): the front matter taken off, and every embed whose target `resolve`
/// knows (the vault path of the file it opens) written with that path, so that pandoc finds it below the
/// vault folder. An embed that does not resolve, and anything in a fenced code block or in inline code, stays.
/// An embed of a formula SVG (`formula` gives the TeX of a target that is one) is written as math, which
/// pandoc makes Word math of (DOCX-019).
pub fn prepare_text_with(text: &str, resolve: &dyn Fn(&str) -> Option<String>, formula: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut open: Option<crate::markdown::FenceMark> = None;
    for line in text.split_inclusive('\n').skip(crate::markdown::front_matter_lines(text)) {
        match open {
            Some(f) => {
                if f.closes(line) {
                    open = None;
                }
                out.push_str(line);
            }
            None => match crate::markdown::FenceMark::open(line) {
                Some(f) => {
                    open = Some(f);
                    out.push_str(line);
                }
                None => out.push_str(&embeds(line, resolve, formula)),
            },
        }
    }
    amsmath_for_pandoc(out)
}

/// What a formula has that the math of Shale draws as `aligned` or leaves out (EDIT-177): an environment, `\tag`,
/// `\nonumber` and `\notag`.
const AMSMATH: [&str; 4] = ["\\begin{", "\\tag", "\\nonumber", "\\notag"];

/// The formulas with `align`, `gather`, `equation`, `\tag`, `\nonumber` or `\notag` written as the LaTeX export writes them,
/// `math::latex_of` (DOCX-022): pandoc reads `aligned` as an equation array and drops a `\tag`.
fn amsmath_for_pandoc(text: String) -> String {
    if !AMSMATH.iter().any(|w| text.contains(w)) {
        return text;
    }
    let mut out = text.clone();
    for m in crate::markdown::find_math(&text).into_iter().rev() {
        let tex = &text[m.tex.clone()];
        if AMSMATH.iter().any(|w| tex.contains(w)) {
            out.replace_range(m.tex, &crate::math::latex_of(tex));
        }
    }
    out
}

/// The words pandoc is started with (DOCX-002); `text_width` is the width of the text of the page in inches, which the
/// filter makes the widths of pictures of (DOCX-005); `toc`: with a table of contents of the headings down to `###`.
pub fn args(note: &Path, filter: &Path, resources: &Path, reference: &Path, text_width: f32, out: &Path, toc: bool) -> Vec<OsString> {
    let mut a: Vec<OsString> = vec![note.into()];
    a.extend(["-f", READER, "-t", "docx"].map(OsString::from));
    for (flag, path) in [("--lua-filter=", filter), ("--resource-path=", resources), ("--reference-doc=", reference)] {
        let mut f = OsString::from(flag);
        f.push(path);
        a.push(f);
    }
    if toc {
        a.extend(["--toc", "--toc-depth=3"].map(OsString::from));
    }
    a.extend(["-M".into(), format!("shale-text-width={text_width:.3}").into()]);
    a.push("-o".into());
    a.push(out.into());
    a
}

/// The pictures from outside the vault that the filter lets through, one `-M shale-media=<address>` each (DOCX-023).
pub fn media_args(outside: &[String]) -> Vec<OsString> {
    outside.iter().flat_map(|a| ["-M".into(), format!("shale-media={a}").into()]).collect()
}

/// The original Word file of a note (DOCX-001, DOCX-007): the file its `source:` property links to, when that is a
/// `.docx` file of the vault that exists. A vault path.
pub fn original_of(vault: &Vault, rel: &Path, text: &str) -> Option<PathBuf> {
    let (_, values) = crate::markdown::front_matter_values(text).into_iter().find(|(k, _)| k == "source")?;
    let link = values.first()?.trim().strip_prefix("[[")?.split_once("]]")?.0;
    let target = crate::markdown::wiki_split(link).0.split('#').next()?;
    let found = vault.resolve(target, Some(rel))?;
    let word = found.extension().is_some_and(|e| e.eq_ignore_ascii_case("docx"));
    (word && vault.abs(&found).is_file()).then_some(found)
}

/// What one export needs. It holds everything, so it can run on a thread of its own.
#[derive(Clone, Debug)]
pub struct Job {
    pub pandoc: PathBuf,
    /// the vault folder
    pub root: PathBuf,
    /// the text pandoc reads ([`prepare_text`])
    pub text: String,
    pub look: PrintLook,
    /// the original Word file as the template (the whole path)
    pub original: Option<PathBuf>,
    pub toc: bool,
    pub timeout: Duration,
    /// what the thesis syntax of the note needs of pandoc (DOCX-014); none for a note without any
    pub thesis: Option<thesis::Setup>,
    /// what the export has to say about the thesis syntax (DOCX-016)
    pub warnings: Vec<String>,
    /// A note of the export has a marker of the person's version without its partner (OWN-020): nothing is exported, and this says which note and line.
    pub refused: Option<String>,
    /// the dialog's box "Include images from the web" (EDIT-186, #793): the export downloads them through the cache; off, they are links
    pub web_images: bool,
    /// the images that could not be had, written by the export when it ran, for the dialog to say
    pub web_warnings: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// the name of the note (its vault path), which a warning about a diagram of it starts with (MERM-013)
    pub note: String,
}

impl Job {
    /// The text pandoc reads, with the images from the web fetched and written as files (the box is ticked) or as plain links (it is not:
    /// pandoc would fetch them itself); the ones that could not be had are in `web_warnings` afterwards (EDIT-186). Blocking: for the export's thread.
    /// The text pandoc reads and the addresses of the pictures it wrote from outside the vault, the only ones the filter lets pandoc read from there (DOCX-023).
    fn note(&self) -> (String, Vec<String>) {
        if !self.web_images {
            return (crate::web_images::as_links(&self.text), vec![]);
        }
        let included = crate::web_images::for_export(&self.text, true, None);
        *self.web_warnings.lock().unwrap_or_else(|e| e.into_inner()) = included.warnings;
        (included.text, included.files)
    }

    /// The export of `text`, the text of the note `rel` as the window has it. `original`: the template, as [`original_of`] gives it; `toc_break`: a page break after the table of contents.
    pub fn new(pandoc: PathBuf, vault: &Vault, rel: &Path, text: &str, original: Option<&Path>, toc: bool, toc_break: bool) -> Job {
        // the comments are gone, a carousel of images shows every image, with its caption (DOCX-020, DOCX-018)
        // the embedded notes are written out first (LINK-019, #766)
        crate::markdown::export_prep::begin();
        // (the list markers are kept in the text of each note before its comments are taken out)
        let embedded = crate::markdown::export_embeds::expand_with(vault, rel, text, &list_markers_prep, crate::markdown::export_scope::Scope::All);
        // a picture or PDF that is still an LFS pointer is left out, with a warning: pandoc would read the pointer's text (SYNC-099)
        let (embedded, pointers) = crate::markdown::export_embeds::leave_out_pointers(vault, rel, &embedded);
        let text = &*crate::markdown::export_prep::prepare_for_export(&embedded);
        let mut thesis = thesis::prepare(vault, rel, text);
        thesis.warnings.extend(pointers);
        thesis.warnings.extend(crate::markdown::export_prep::take_comment_notices());
        thesis.warnings.extend(crate::markdown::export_prep::take_footnote_notices());
        thesis.warnings.extend(crate::markdown::export_prep::left_out_words(crate::markdown::export_prep::take_left_out(), "exported"));
        let refused = crate::markdown::export_prep::refused_as_error().err();
        let svg_tex = |target: &str| {
            let abs = crate::math::svg::is_svg_target(target).then(|| vault.resolve(target, Some(rel)).map(|p| vault.abs(&p))).flatten()?;
            crate::math::svg::cached(&abs).map(|f| f.tex.clone())
        };
        let with_callouts = crate::callout::export::pandoc_divs(&thesis.text, crate::thesis::Lang::property(text).unwrap_or_default());
        // a Markdown picture is written with its vault path too, and a picture that will not be in the file is a warning (DOCX-026)
        let (with_pictures, picture_warnings) = pictures::vault_paths(vault, rel, &with_callouts, &svg_tex);
        let mut warnings = thesis.warnings;
        warnings.extend(picture_warnings);
        let prepared = prepare_text_with(&with_pictures, &|target| vault.resolve(target, Some(rel)).map(|p| rel_to_string(&p)), &svg_tex);
        // pandoc has no footnote in a footnote and makes a mark inside a definition an empty text: the inner text goes into the outer one (EDIT-318)
        let (prepared, nest_warnings) = crate::markdown::footnote_nest::rewrite_for_pandoc(&prepared, &rel_to_string(rel));
        warnings.extend(nest_warnings);
        // a link to a person in the colour of the person on paper (PPL-019, PPL-020)
        let prepared = people_coloured(&prepared, &|target| crate::people::colour::export::resolve_link(vault, target, Some(rel)).paper_hex());
        // the dialog's box says whether the table of contents is followed by a page break (DOCX-013)
        let look = PrintLook { toc_page_break: Some(toc && toc_break), ..PrintLook::of(text) };
        Job {
            pandoc,
            root: vault.root.clone(),
            text: prepared,
            look,
            original: original.map(|o| vault.abs(o)),
            toc,
            timeout: TIMEOUT,
            thesis: thesis.setup,
            warnings,
            refused,
            web_images: false,
            web_warnings: Default::default(),
            note: rel_to_string(rel),
        }
    }
}

/// Whether a line of what pandoc said is about an option or an extension that this pandoc does not know: `--citeproc` ("unrecognized
/// option"), or the extension [`NEWEST_EXTENSION`] of the reader ("The extension … is not supported for commonmark", "Unknown extension: …").
fn names_old_pandoc(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    (line.contains("citeproc") && (line.contains("nrecognized") || line.contains("nknown"))) || (line.contains("extension") && line.contains(NEWEST_EXTENSION))
}

/// What pandoc's ending says about a run that has not succeeded; `Ok` for one that has.
fn ended(run: &proc_run::Run, timeout: Duration) -> Result<(), String> {
    match run.ending {
        Ending::Exited(Some(0)) => Ok(()),
        Ending::TimedOut => Err(format!("pandoc needed more than {} seconds and was stopped", timeout.as_secs_f64())),
        Ending::Cancelled => Err("stopped".into()),
        Ending::Exited(_) if crate::pandoc_limit::overflowed(run) => Err(crate::pandoc_limit::overflow_message(None)),
        Ending::Exited(_) if run.tail.iter().any(|l| names_old_pandoc(l)) => Err(PANDOC_TOO_OLD.into()),
        Ending::Exited(_) => Err(format!("pandoc could not make the Word file: {}", run.tail.iter().find(|l| !l.trim().is_empty()).map_or("it stopped without a message", |l| l.trim()))),
    }
}

/// Make the Word file of the job (DOCX-002): in a private temporary folder, removed afterwards. Returns the
/// finished file; nothing is written outside the folder. `cancel` stops it.
pub fn export(job: &Job, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    if let Some(why) = &job.refused {
        return Err(why.clone());
    }
    let work = WorkDir::new().map_err(|e| format!("could not make a temporary folder: {e}"))?;
    let write = |name: &str, bytes: &[u8]| work.write(name, bytes).map_err(|e| format!("could not write {name} to the temporary folder: {e}"));
    write("filter.lua", FILTER.as_bytes())?;
    // the images from the web: fetched into the cache and written as files, or plain links that pandoc leaves alone (EDIT-186)
    let (note, mut outside) = job.note();
    if let Some(t) = &job.thesis {
        write(thesis::DATA_FILE, t.data.as_bytes())?;
        for (name, bytes) in &t.bibliography {
            write(name, bytes)?;
        }
        if let Some(csl) = &t.csl {
            write(thesis::CSL_FILE, csl)?;
        }
    }
    let default = reference::default_reference(&job.pandoc, work.path(), Some(cancel))?;
    let template = match &job.original {
        Some(original) => reference::from_original(&crate::fsutil::read(original).map_err(|e| format!("the original Word file cannot be read: {e}"))?, &default)?,
        None => reference::from_props(&default, &job.look)?,
    };
    write("reference.docx", &template)?;
    let out = work.path().join("out.docx");
    let width = reference::text_width(&template, &job.look);
    // the diagrams of the note as pictures of the work folder (MERM-013), then the text pandoc reads
    let note = diagram::embed(&note, &job.note, &work, width, &mut outside, &job.web_warnings);
    // the WebP pictures as PNG files of the work folder, which pandoc searches before the vault (DOCX-025)
    let note = webp::as_png(&note, &job.root, &work, &job.note, &job.web_warnings);
    write("note.md", note.as_bytes())?;
    // the vault for its pictures (vetted by the filter, SEC-038), the folder of the web pictures Shale wrote, and the work folder, the only one pandoc writes in (SEC-060)
    let home = work.path().join("home");
    std::fs::create_dir(&home).map_err(|e| format!("could not make a temporary folder: {e}"))?;
    let policy = crate::sandbox::policies::pandoc_export(&job.pandoc, &job.root, &[crate::web_images::job_dir()], work.path(), job.timeout);
    let resources = std::env::join_paths([work.path(), job.root.as_path()]).unwrap_or_else(|_| job.root.clone().into_os_string());
    let setup = |cmd: &mut std::process::Command| {
        crate::sandbox::policies::private_home(cmd, &home);
        cmd.args(args(&work.path().join("note.md"), &work.path().join("filter.lua"), Path::new(&resources), &work.path().join("reference.docx"), width, &out, job.toc)).current_dir(work.path());
        cmd.args(media_args(&outside));
        if let Some(t) = &job.thesis {
            cmd.args(thesis::args(t, work.path()));
        }
    };
    let run = crate::pandoc_limit::run(&job.pandoc, &policy, setup, |cmd| proc_run::run(cmd, job.timeout, Some(cancel), |_| {})).map_err(|e| format!("pandoc could not be started: {e}"))?;
    ended(&run, job.timeout)?;
    // what the filter could not keep of the HTML blocks of the note (DOCX-028)
    html_warnings::collect(work.path(), &job.note, &job.web_warnings);
    let made = crate::fsutil::read(&out).map_err(|e| format!("pandoc made no file: {e}"))?;
    finish::finish(&made, &job.look)
}
