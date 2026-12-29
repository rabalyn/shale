//! The target of a capture template (TPL-032): what its `capture:` block says, and how the patterns of it are made a note's
//! name and a heading's text.

use super::super::escape;
use crate::templates::Template;
use std::path::PathBuf;

/// Where a capture goes, as the template says it (the patterns are not expanded yet).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// a new note, as TPL-008 makes it
    NewNote,
    /// under a heading (a path of headings, `/` between them) of a note
    Heading { file: String, heading: String, prepend: bool },
    /// today's entry of a journal note; `date_heading` is a date format (`YYYY-MM-DD`)
    Journal { file: String, date_heading: String },
}

/// The target of `t`; a capture with no `target:` makes a new note. An error says what is wrong with the template.
pub fn parse(t: &Template) -> Result<Target, String> {
    let get = |k: &str| t.capture.get(k).map(|v| v.trim()).filter(|v| !v.is_empty()).map(str::to_string);
    let need = |k: &str, target: &str| get(k).ok_or_else(|| format!("its capture target “{target}” needs “{k}:”"));
    match get("target").as_deref().unwrap_or("new-note") {
        "new-note" => Ok(Target::NewNote),
        "heading" => {
            let prepend = match get("position").as_deref() {
                None | Some("append") => false,
                Some("prepend") => true,
                Some(other) => return Err(format!("its capture position “{other}” is not known (append or prepend)")),
            };
            Ok(Target::Heading { file: need("file", "heading")?, heading: need("heading", "heading")?, prepend })
        }
        "journal" => Ok(Target::Journal { file: need("file", "journal")?, date_heading: get("date-heading").unwrap_or_else(|| "YYYY-MM-DD".into()) }),
        other => Err(format!("the capture target “{other}” is not known (new-note, heading or journal)")),
    }
}

/// The parts of a heading path pattern (`Projects/Inbox`): split before the placeholders are expanded, so that an answer
/// with a `/` is one heading.
pub fn path_parts(pattern: &str) -> Vec<&str> {
    pattern.split('/').map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// An expanded value as the text of a heading: on one line.
pub fn one_line(v: &str) -> String {
    v.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The name of the target note, from its expanded `file` pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteName {
    /// the folders and the name, each a valid file name, without `.md`
    pub parts: Vec<String>,
}

impl NoteName {
    /// What a link to the note says: for finding a note that is there (LINK-002, LINK-010).
    pub fn link(&self) -> String {
        self.parts.join("/")
    }

    /// The path of the note to make, relative to the vault: a name alone goes into `folder` (the template's `folder`).
    pub fn new_rel(&self, folder: Option<&str>) -> PathBuf {
        let mut rel = PathBuf::new();
        if self.parts.len() == 1 {
            for f in folder.map(path_parts).unwrap_or_default() {
                rel.push(escape::file_name(f));
            }
        }
        for p in &self.parts {
            rel.push(p);
        }
        rel.set_file_name(format!("{}.md", self.parts.last().map(String::as_str).unwrap_or("Capture")));
        rel
    }
}

/// The note name of an expanded `file` pattern: parts between `/`, each made a valid file name (TPL-007), a `.md` at the end
/// left out; `.` and `..` parts are dropped, so a name cannot leave the vault.
pub fn note_name(expanded: &str) -> NoteName {
    let mut parts: Vec<String> = expanded.split('/').map(str::trim).filter(|p| !p.is_empty() && *p != "." && *p != "..").map(escape::file_name).collect();
    if let Some(last) = parts.last_mut() {
        *last = escape::file_name(crate::markdown::strip_md_ext(last));
    }
    if parts.is_empty() {
        parts.push("Capture".into());
    }
    NoteName { parts }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(capture: &str) -> Template {
        let text = format!("---\ntemplate:\n  kind: capture\n  key: x\n  capture: {capture}\n---\nbody\n");
        Template::parse("x", &text).unwrap()
    }

    // spec: TPL-032
    #[test]
    fn tpl_032_the_target_block_is_read_with_its_defaults_and_its_errors() {
        assert_eq!(parse(&template("{target: new-note}")), Ok(Target::NewNote));
        assert_eq!(parse(&Template::parse("y", "---\ntemplate:\n  kind: capture\n---\nbody\n").unwrap()), Ok(Target::NewNote));
        assert_eq!(parse(&template("{target: heading, file: Inbox, heading: \"A/B\"}")), Ok(Target::Heading { file: "Inbox".into(), heading: "A/B".into(), prepend: false }));
        assert_eq!(parse(&template("{target: heading, file: Inbox, heading: A, position: prepend}")), Ok(Target::Heading { file: "Inbox".into(), heading: "A".into(), prepend: true }));
        assert_eq!(parse(&template("{target: journal, file: Journal}")), Ok(Target::Journal { file: "Journal".into(), date_heading: "YYYY-MM-DD".into() }));
        assert_eq!(parse(&template("{target: journal, file: Journal, date-heading: DD.MM.YYYY}")), Ok(Target::Journal { file: "Journal".into(), date_heading: "DD.MM.YYYY".into() }));
        assert!(parse(&template("{target: heading, heading: A}")).unwrap_err().contains("file"));
        assert!(parse(&template("{target: heading, file: A}")).unwrap_err().contains("heading"));
        assert!(parse(&template("{target: journal}")).unwrap_err().contains("file"));
        assert!(parse(&template("{target: heading, file: A, heading: B, position: middle}")).unwrap_err().contains("middle"));
        assert!(parse(&template("{target: nowhere}")).unwrap_err().contains("nowhere"));
    }

    // spec: TPL-032
    #[test]
    fn tpl_032_a_heading_path_is_split_before_the_values_are_put_in_and_a_value_is_one_line() {
        assert_eq!(path_parts(" Projects / Inbox //"), ["Projects", "Inbox"]);
        assert_eq!(path_parts("{{prompt:Project}}/Inbox"), ["{{prompt:Project}}", "Inbox"]);
        assert_eq!(one_line("a\n  b\r\n\nc "), "a b c");
    }

    // spec: TPL-032, TPL-007
    #[test]
    fn tpl_032_a_note_name_is_made_of_valid_parts_and_cannot_leave_the_vault() {
        assert_eq!(note_name("Journal").parts, ["Journal"]);
        assert_eq!(note_name("Journal.md").parts, ["Journal"]);
        assert_eq!(note_name("Work/Meetings/Weekly.MD").parts, ["Work", "Meetings", "Weekly"]);
        assert_eq!(note_name("../../etc/passwd").parts, ["etc", "passwd"]);
        assert_eq!(note_name("a:b?").parts, ["a-b-"]);
        assert_eq!(note_name("  ").parts, ["Capture"]);
        assert_eq!(note_name("Work/Weekly").link(), "Work/Weekly");
    }

    // spec: TPL-032
    #[test]
    fn tpl_032_a_name_alone_goes_into_the_templates_folder_and_a_path_is_taken_as_it_is() {
        let join = |parts: &[&str]| parts.iter().fold(PathBuf::new(), |p, x| p.join(x));
        assert_eq!(note_name("Journal").new_rel(Some("Logs/2026")), join(&["Logs", "2026", "Journal.md"]));
        assert_eq!(note_name("Journal").new_rel(None), join(&["Journal.md"]));
        assert_eq!(note_name("Work/Weekly").new_rel(Some("Logs")), join(&["Work", "Weekly.md"]));
    }
}
