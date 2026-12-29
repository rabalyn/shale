//! What the filter could not keep of the HTML blocks of a note (DOCX-028, #1453). The filter
//! (`assets/export/shale-docx-export.lua`) writes one fixed key for each kind of loss, once, in a file of the work folder (pandoc's
//! working directory, the one folder it may write in, SEC-060); the text of the note is never in it. Shale turns the keys it knows
//! into sentences for the warnings of the export, and anything else in the file is nothing. A missing or unreadable file is no error.

use std::path::Path;
use std::sync::{Arc, Mutex};

/// The file of the work folder that the filter writes the keys in, one on each line.
pub const FILE: &str = "shale-html-warnings.txt";

/// The sentence of a key, or None for a line that is no key of the filter.
fn sentence(key: &str) -> Option<&'static str> {
    Some(match key {
        "layout" => "Some layout of the note (an alignment that is never closed or that a blank line ends, a quote, a list of definitions, a fold) is not in the Word file; its words are",
        "table" => "A table written in HTML is in the Word file as lines of text, its cells set apart by bars",
        "media" => "A frame, video, sound, embedded object or picture tag of the note is not in the Word file; a web address in it is a link, its words stay",
        "unclosed" => "A comment, <script>, <style> or <pre> of the note is never closed: the text after it is in the Word file as far as it can be told, check it",
        "footnote" => "A footnote or a reference in an HTML block has no definition that could be found; it stays as written",
        _ => return None,
    })
}

/// The warnings of the keys in `text` (the file), each sentence once, after the name of the note when there is one.
fn warnings(text: &str, note: &str) -> Vec<String> {
    let at = if note.is_empty() { String::new() } else { format!("{note}: ") };
    let mut out: Vec<String> = Vec::new();
    for line in text.lines().take(32) {
        if let Some(s) = sentence(line.trim()) {
            let w = format!("{at}{s}");
            if !out.contains(&w) {
                out.push(w);
            }
        }
    }
    out
}

/// Add the warnings of the run that wrote into `work` to `told`, those that are not in it yet.
pub fn collect(work: &Path, note: &str, told: &Arc<Mutex<Vec<String>>>) {
    let Ok(text) = crate::fsutil::read_to_string(work.join(FILE)) else { return };
    let mut all = told.lock().unwrap_or_else(|e| e.into_inner());
    for w in warnings(&text, note) {
        if !all.contains(&w) {
            all.push(w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: DOCX-028
    #[test]
    fn docx_028_the_known_keys_are_sentences_once_each_and_any_other_line_is_nothing() {
        let w = warnings("table\nmedia\ntable\nsomething else\n\nlayout \n<script>alert(1)</script>\nfootnote\nunclosed\n", "Notes/A.md");
        assert_eq!(w.len(), 5, "{w:?}");
        assert!(w.iter().all(|s| s.starts_with("Notes/A.md: ")), "{w:?}");
        assert!(!w.iter().any(|s| s.contains("alert")), "the text of the file never goes in");
        assert_eq!(warnings("table", "").len(), 1);
        assert!(warnings("nothing known\n", "x").is_empty());
    }

    // spec: DOCX-028
    #[test]
    fn docx_028_a_missing_file_is_no_error_and_a_known_key_is_added_once() {
        let dir = test_dir::TestDir::new("docx028-keys");
        let told: Arc<Mutex<Vec<String>>> = Default::default();
        collect(&dir, "N.md", &told);
        assert!(told.lock().unwrap().is_empty());
        std::fs::write(dir.join(FILE), "media\n").unwrap();
        collect(&dir, "N.md", &told);
        collect(&dir, "N.md", &told);
        assert_eq!(told.lock().unwrap().len(), 1);
    }
}
