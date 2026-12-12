//! The editor's help in a template note (#1207): the `{{` list of the placeholders and the lists after `{{date:` and `{{prompt:`
//! (EDIT-295, EDIT-296), the keys and values of the `template:` block (EDIT-297) and the mark of a `{{…}}` that is no
//! placeholder (EDIT-298). Only a note below `templates/notes/` has them (TPL-001, [`is_template_note`]): the window gives its
//! editor the [`Aid`] of this file, which the shared lists ([`crate::tag_assist::TemplateLists`]) work with, so the editor names
//! no feature. The lists read the one table of the placeholders (`placeholders`).

use super::assist_front::{self, Spot};
use super::expand::{self, Mode, Stamp};
use super::model::{Kind, Template};
use super::placeholders::{DATE_LETTERS, PLACEHOLDERS};
use crate::markdown;
use crate::tag_assist::{Candidate, Source, TemplateAid};
use crate::theme;
use eframe::egui;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How many entries a list shows at most.
const MAX_ITEMS: usize = 14;

/// Is the note `rel` (vault-relative) a template note: a Markdown file below `templates/notes/` (TPL-001)? The person's copies of
/// an add-on's templates are below it too.
pub fn is_template_note(rel: &Path) -> bool {
    super::source::id_of(rel).is_some()
}

/// The help of a template note of the vault at `root`.
pub(crate) fn aid(root: &Path) -> Arc<dyn TemplateAid> {
    Arc::new(Aid { root: root.to_path_buf(), values: Values { root: root.to_path_buf() } })
}

struct Aid {
    root: PathBuf,
    values: Values,
}

impl TemplateAid for Aid {
    fn root(&self) -> &Path {
        &self.root
    }

    fn sources(&self) -> Vec<&dyn Source> {
        Vec::from([&Names as &dyn Source, &Letters, &Prompts, &Keys, &self.values])
    }

    fn unknown(&self, text: &str, window: Range<usize>) -> Vec<Range<usize>> {
        unknown_in(text, window)
    }

    fn unknown_hint(&self) -> String {
        crate::i18n::tr("tpl-unknown-placeholder")
    }
}

/// The `{{…}}` of the lines that `window` touches that are no placeholder, left out where they are literal text: in a code block
/// and in a code span (EDIT-298).
pub(super) fn unknown_in(text: &str, window: Range<usize>) -> Vec<Range<usize>> {
    let (start, end) = (window.start.min(text.len()), window.end.min(text.len()));
    if !text.is_char_boundary(start) || !text.is_char_boundary(end) {
        return Vec::new();
    }
    let from = text[..start].rfind('\n').map_or(0, |p| p + 1);
    let to = text[end..].find('\n').map_or(text.len(), |p| end + p);
    let found: Vec<Range<usize>> = expand::unknown_ranges(&text[from..to]).into_iter().map(|r| r.start + from..r.end + from).collect();
    if found.is_empty() {
        return found;
    }
    let fenced = markdown::fenced_code_lines(text);
    found
        .into_iter()
        .filter(|r| {
            let line_start = text[..r.start].rfind('\n').map_or(0, |p| p + 1);
            let line = text[..r.start].matches('\n').count();
            !fenced.get(line).copied().unwrap_or(false) && text[line_start..r.start].matches('`').count().is_multiple_of(2)
        })
        .collect()
}

/// The text between the last `{{` of the line before `cursor` and the cursor, and the byte it starts at; none without a `{{` or
/// when the braces are closed.
fn inside_braces(text: &str, cursor: usize) -> Option<(usize, &str)> {
    let before = text.get(..cursor)?;
    let line_start = before.rfind('\n').map_or(0, |p| p + 1);
    let line = &before[line_start..];
    let open = line.rfind("{{")?;
    let inner = &line[open + 2..];
    (!inner.contains(['}', '{'])).then_some((line_start + open + 2, inner))
}

/// The name being typed after `{{`: where it starts, and the letters so far (EDIT-295).
pub(super) fn name_query(text: &str, cursor: usize) -> Option<(usize, String)> {
    let (start, inner) = inside_braces(text, cursor)?;
    (inner.len() <= 20 && inner.chars().all(|c| c.is_ascii_alphanumeric())).then(|| (start, inner.to_string()))
}

/// The letters being typed after `{{date:`: where the run of letters ends at the cursor starts, and the run (EDIT-296).
pub(super) fn letter_query(text: &str, cursor: usize) -> Option<(usize, String)> {
    let (start, inner) = inside_braces(text, cursor)?;
    let arg = inner.strip_prefix("date:")?;
    let run = arg.len() - arg.trim_end_matches(|c: char| c.is_ascii_alphabetic()).len();
    Some((start + "date:".len() + arg.len() - run, arg[arg.len() - run..].to_string()))
}

/// The digits being typed after `{{prompt:` (at least one): where they start, and the digits (EDIT-296).
pub(super) fn number_query(text: &str, cursor: usize) -> Option<(usize, String)> {
    let (start, inner) = inside_braces(text, cursor)?;
    let arg = inner.strip_prefix("prompt:")?;
    (!arg.is_empty() && arg.bytes().all(|b| b.is_ascii_digit())).then(|| (start + "prompt:".len(), arg.to_string()))
}

/// The questions of the template before byte `start` as (number, label): the number `{{prompt:N}}` refers to (TPL-004, the order
/// of the questions in the expander) and the label. None when the text is no template that can be read.
pub(super) fn earlier_prompts(text: &str, start: usize) -> Vec<(usize, String)> {
    let Ok(t) = Template::parse("", text) else { return Vec::new() };
    let mode = if t.kinds == [Kind::Capture] { Mode::Capture } else { Mode::NewNote };
    let before = expand::prompt_labels(text.get(..start).unwrap_or(""));
    expand::prompts(&t, mode).into_iter().enumerate().filter(|(_, p)| before.contains(&p.label)).map(|(i, p)| (i + 1, p.label)).collect()
}

/// `all` ranked for `query`: the entries whose `key` matches, best match first and the table's order among equals, at most
/// [`MAX_ITEMS`], the entry that is exactly the query left out (there is nothing to complete).
fn ranked(query: &str, all: &[Candidate], key: impl Fn(&Candidate) -> &str) -> Vec<Candidate> {
    let mut hits: Vec<(i32, &Candidate)> = all.iter().filter(|c| key(c) != query).filter_map(|c| markdown::fuzzy_score(query, key(c)).map(|s| (s, c))).collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    hits.into_iter().take(MAX_ITEMS).map(|(_, c)| c.clone()).collect()
}

/// The names after `{{` (EDIT-295): every placeholder of the table with its description.
pub(super) struct Names;

impl Source for Names {
    fn area(&self) -> &'static str {
        "tpl-names"
    }

    fn query(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        name_query(text, cursor)
    }

    fn load(&self) -> Vec<Candidate> {
        PLACEHOLDERS.iter().map(|p| Candidate { insert: format!("{}}}}}", p.name), label: format!("{{{{{}}}}}", p.form), detail: (p.describe)(), back: if p.has_argument() { 2 } else { 0 } }).collect()
    }

    fn rank(&self, query: &str, all: &[Candidate]) -> Vec<Candidate> {
        ranked_by_name(query, all).into_iter().take(MAX_ITEMS).collect()
    }

    fn colour(&self) -> egui::Color32 {
        theme::palette().link
    }

    fn tail(&self, text: &str, cursor: usize) -> usize {
        if text.get(cursor..).is_some_and(|t| t.starts_with("}}")) {
            2
        } else {
            0
        }
    }
}

/// The placeholders whose name matches `query` (the typed letters against the name, not against the braces and the argument),
/// best first, equal scores in the order of the table.
fn ranked_by_name(query: &str, all: &[Candidate]) -> Vec<Candidate> {
    let name = |c: &Candidate| c.insert.trim_end_matches('}').trim_end_matches(':').to_string();
    let mut hits: Vec<(i32, &Candidate)> = all.iter().filter_map(|c| markdown::fuzzy_score(query, &name(c)).map(|s| (s, c))).collect();
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    hits.into_iter().map(|(_, c)| c.clone()).collect()
}

/// The letters after `{{date:` (EDIT-296), each with today's date written in it.
pub(super) struct Letters;

impl Source for Letters {
    fn area(&self) -> &'static str {
        "tpl-letters"
    }

    fn query(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        letter_query(text, cursor)
    }

    fn load(&self) -> Vec<Candidate> {
        let now = Stamp::now();
        DATE_LETTERS.iter().map(|l| Candidate { insert: l.letter.to_string(), label: l.letter.to_string(), detail: format!("{}  {}", l.example(&now), (l.describe)()), back: 0 }).collect()
    }

    fn rank(&self, query: &str, all: &[Candidate]) -> Vec<Candidate> {
        // the letters are case sensitive (`MM` is the month, `mm` the minute)
        all.iter().filter(|c| c.insert.starts_with(query) && c.insert != query).cloned().collect()
    }

    fn colour(&self) -> egui::Color32 {
        theme::palette().link
    }
}

/// The earlier questions after `{{prompt:` and a digit (EDIT-296), by number with their labels.
pub(super) struct Prompts;

impl Source for Prompts {
    fn area(&self) -> &'static str {
        "tpl-prompts"
    }

    fn query(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        number_query(text, cursor)
    }

    fn load(&self) -> Vec<Candidate> {
        Vec::new()
    }

    fn load_in(&self, text: &str, start: usize) -> Vec<Candidate> {
        earlier_prompts(text, start).into_iter().map(|(n, label)| Candidate { insert: n.to_string(), label: n.to_string(), detail: label, back: 0 }).collect()
    }

    fn rank(&self, query: &str, all: &[Candidate]) -> Vec<Candidate> {
        all.iter().filter(|c| c.insert.starts_with(query) && c.insert != query).take(MAX_ITEMS).cloned().collect()
    }

    fn colour(&self) -> egui::Color32 {
        theme::palette().link
    }
}

/// The keys of the `template:` block and of its `capture:` block (EDIT-297).
pub(super) struct Keys;

impl Source for Keys {
    fn area(&self) -> &'static str {
        "tpl-keys"
    }

    fn query(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        let t = assist_front::typing_at(text, cursor)?;
        matches!(t.spot, Spot::Key { .. }).then_some((t.start, t.typed))
    }

    fn load(&self) -> Vec<Candidate> {
        Vec::new()
    }

    fn load_in(&self, text: &str, start: usize) -> Vec<Candidate> {
        let keys = match assist_front::typing_at(text, start).map(|t| t.spot) {
            Some(Spot::Key { capture: true }) => assist_front::CAPTURE_KEYS,
            Some(Spot::Key { capture: false }) => assist_front::TEMPLATE_KEYS,
            _ => return Vec::new(),
        };
        keys.iter().map(|k| Candidate { insert: format!("{k}: "), label: k.to_string(), detail: String::new(), back: 0 }).collect()
    }

    fn rank(&self, query: &str, all: &[Candidate]) -> Vec<Candidate> {
        ranked(query, all, |c| c.label.as_str())
    }

    fn colour(&self) -> egui::Color32 {
        theme::palette().tag
    }
}

/// The values of `kind`, `target`, `position` and `folder` (EDIT-297); the folders are those of the vault, read when the list opens.
pub(super) struct Values {
    pub(super) root: PathBuf,
}

impl Source for Values {
    fn area(&self) -> &'static str {
        "tpl-values"
    }

    fn query(&self, text: &str, cursor: usize) -> Option<(usize, String)> {
        let t = assist_front::typing_at(text, cursor)?;
        match &t.spot {
            Spot::Value(key) if key == "folder" || assist_front::values_of(key).is_some() => Some((t.start, t.typed)),
            _ => None,
        }
    }

    fn load(&self) -> Vec<Candidate> {
        Vec::new()
    }

    fn load_in(&self, text: &str, start: usize) -> Vec<Candidate> {
        let Some(Spot::Value(key)) = assist_front::typing_at(text, start).map(|t| t.spot) else { return Vec::new() };
        let words: Vec<String> = match assist_front::values_of(&key) {
            Some(fixed) => fixed.iter().map(|w| w.to_string()).collect(),
            None => crate::palette::steps::list_folders(&self.root, &[]).into_iter().filter(|f| f != "/").collect(),
        };
        words.into_iter().map(|w| Candidate { insert: w.clone(), label: w, detail: String::new(), back: 0 }).collect()
    }

    fn rank(&self, query: &str, all: &[Candidate]) -> Vec<Candidate> {
        ranked(query, all, |c| c.label.as_str())
    }

    fn colour(&self) -> egui::Color32 {
        theme::palette().tag
    }
}
