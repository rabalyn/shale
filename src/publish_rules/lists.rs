//! The four lists of publishing rules as the text a settings page edits (SITE-053 to SITE-055, XWIKI-001),
//! shared by the Publishing and the XWiki page (EXT-072, #1044).

use crate::vault_state::PublishSettings;

/// The four lists of rules, as the text the page edits: one entry per line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lists {
    /// The vault they were made for (its `uid`).
    pub vault: u64,
    pub include_folders: String,
    pub include_tags: String,
    pub exclude_folders: String,
    pub exclude_tags: String,
}

/// Add `line` (a vault folder the picker chose, PICK-015) as a new last line of the list `text`; false when a line of it is there already.
pub fn add_line(text: &mut String, line: &str) -> bool {
    if text.lines().any(|l| l.trim() == line) {
        return false;
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(line);
    true
}

impl Lists {
    pub fn of(vault: u64, s: &PublishSettings) -> Lists {
        let text = |v: &[String]| v.join("\n");
        Lists { vault, include_folders: text(&s.include_folders), include_tags: text(&s.include_tags), exclude_folders: text(&s.exclude_folders), exclude_tags: text(&s.exclude_tags) }
    }

    /// Write the text back into the settings; true when a list changed.
    pub fn apply(&self, s: &mut PublishSettings) -> bool {
        let lines = |t: &str| -> Vec<String> {
            let mut out: Vec<String> = Vec::new();
            for l in t.lines().map(str::trim).filter(|l| !l.is_empty()) {
                if !out.iter().any(|o| o == l) {
                    out.push(l.to_string());
                }
            }
            out
        };
        let new = (lines(&self.include_folders), lines(&self.include_tags), lines(&self.exclude_folders), lines(&self.exclude_tags));
        let old = (s.include_folders.clone(), s.include_tags.clone(), s.exclude_folders.clone(), s.exclude_tags.clone());
        if new == old {
            return false;
        }
        (s.include_folders, s.include_tags, s.exclude_folders, s.exclude_tags) = new;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::add_line;

    // spec: PICK-015
    #[test]
    fn pick_015_a_chosen_folder_is_a_new_last_line_and_a_line_that_is_there_is_not_added_again() {
        let mut text = String::new();
        assert!(add_line(&mut text, "Garden"));
        assert!(add_line(&mut text, "Blog/Posts"));
        assert_eq!(text, "Garden\nBlog/Posts");
        assert!(!add_line(&mut text, "Garden"));
        let mut ended = "Garden\n".to_string();
        assert!(add_line(&mut ended, "Blog"));
        assert_eq!(ended, "Garden\nBlog");
    }
}
