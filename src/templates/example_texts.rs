//! The texts of the 24 example templates (TPL-072): eight for new notes, twelve drop-ins and four captures, each showing something that
//! templates can do. The paths and file names are English; the headings, prompt labels and choices are i18n messages. The texts of the
//! language tables are not trusted: a word loses the characters that would change a placeholder, a path or a list.

use super::escape::yaml_double;
use super::model::{CAPTURE_DIR, DROP_IN_DIR, NEW_NOTES_DIR};
use crate::i18n::tr;

/// A message of the language tables as one word or phrase for a heading, a prompt or a name: on one line, without the characters of
/// a placeholder, a pipe or a path.
fn plain(text: String) -> String {
    let kept: String = text.chars().filter(|c| !matches!(c, '{' | '}' | '|' | '/' | '\\')).map(|c| if c.is_control() { ' ' } else { c }).collect();
    kept.trim().to_string()
}

/// An example file: the id of the template and its text.
pub struct File {
    pub id: String,
    pub text: String,
}

/// The folders of the vault that the examples use (always English).
pub const BOOK: &str = "Addressbook";
pub const MEETINGS: &str = "Meetings";
pub const DAILY: &str = "Journal/Daily";
pub const WEEKLY: &str = "Journal/Weekly";
pub const INBOX: &str = "Inbox";

/// The name of this week's note as a pattern (TPL-070).
const WEEK_NAME: &str = "{{date:GGGG}}-W{{date:WW}}";

/// A template file: the `template:` block, the rest of the front matter and the body.
fn doc(block: &[String], front: &[String], body: &str) -> String {
    let mut s = String::from("---\ntemplate:\n");
    for l in block {
        s.push_str("  ");
        s.push_str(l);
        s.push('\n');
    }
    for l in front {
        s.push_str(l);
        s.push('\n');
    }
    s.push_str("---\n");
    s.push_str(body);
    s
}

fn lines(l: &[&str]) -> Vec<String> {
    l.iter().map(|s| s.to_string()).collect()
}

/// The block of a template for new notes in `folder` with the file name pattern `filename`.
fn new_note(folder: &str, filename: &str) -> Vec<String> {
    vec![format!("folder: {}", yaml_double(folder)), format!("filename: {}", yaml_double(filename))]
}

/// The lines of the block that make a template a new note and a capture into a new note under `key`.
fn new_and_capture(folder: &str, filename: &str, key: &str) -> Vec<String> {
    let mut block = new_note(folder, filename);
    block.extend(lines(&["kind: [new-note, capture]", &format!("key: {key}"), "capture:", "  target: new-note"]));
    block
}

/// The block of a drop-in, with `key` in the group "Insert" of the capture menu.
fn drop_in(key: Option<&str>) -> Vec<String> {
    let mut block = lines(&["kind: insert"]);
    if let Some(key) = key {
        block.extend([format!("key: {key}"), "capture:".to_string(), format!("  group: {}", yaml_double(&plain(tr("example-label-insert"))))]);
    }
    block
}

fn person() -> String {
    let front = lines(&["type: person", "created: {{date}}", "email:", "phone:", "organization:", "role:"]);
    doc(&new_and_capture(BOOK, "{{title}}", "p"), &front, &format!("# {{{{title}}}}\n\n## {}\n\n{{{{cursor}}}}\n", plain(tr("example-h-notes"))))
}

fn meeting() -> String {
    // the calendar event fills the name, the properties, the callout and the notes (TPL-085); with "No event" the name is the date and "Meeting", and so is the heading
    let body = format!(
        "# {{{{event:title}}}}\n\n> [!info] {{{{event:start:HH:mm}}}} – {{{{event:end:HH:mm}}}}\n> {{{{event:location}}}}\n\n> [!{}]\n> - [ ] {{{{event:attendees}}}}\n\n## {}\n\n## {}\n\n{{{{event:description}}}}\n\n## {}\n\n## {}\n\n- [ ] {{{{cursor}}}}\n",
        crate::callout::attendees::write_word(),
        plain(tr("example-h-agenda")),
        plain(tr("example-h-notes")),
        plain(tr("example-h-decisions")),
        plain(tr("example-h-actions"))
    );
    let front = lines(&["title: {{event:title}}", "location: {{event:location}}", "date: {{event:date}}", "tags: [meeting]"]);
    doc(&new_and_capture(MEETINGS, "{{event:date}} {{event:title}}", "m"), &front, &body)
}

fn daily() -> String {
    let body = format!("# {{{{date}}}}\n\n## {}\n\n{{{{cursor}}}}\n\n## {}\n\n## {}\n", plain(tr("example-h-plan")), plain(tr("example-h-log")), plain(tr("example-h-done")));
    doc(&new_note(DAILY, "{{date}}"), &lines(&["tags: [daily]"]), &body)
}

fn weekly() -> String {
    let body = format!("# {WEEK_NAME}\n\n{{{{week:start}}}} – {{{{week:end}}}}\n\n## {}\n\n## {}\n\n- [ ] {{{{cursor}}}}\n\n## {}\n", plain(tr("example-h-goals")), plain(tr("example-h-todos")), plain(tr("example-h-review")));
    doc(&new_note(WEEKLY, WEEK_NAME), &lines(&["tags: [weekly]"]), &body)
}

fn project() -> String {
    let status = format!("status: \"{{{{prompt:{}|{}|{}|{}}}}}\"", plain(tr("example-label-status")), plain(tr("example-c-planned")), plain(tr("example-c-active")), plain(tr("example-c-paused")));
    let front = vec!["type: project".to_string(), status, "created: {{date}}".to_string(), "tags: [project]".to_string()];
    let body = format!(
        "# {{{{title}}}}\n\n## {}\n\n{{{{cursor}}}}\n\n## {}\n\n- {{{{people:{}}}}}\n\n## {}\n\n- [ ] \n\n## {}\n\n- {{{{date}}}}: \n",
        plain(tr("example-h-goal")),
        plain(tr("example-h-team")),
        plain(tr("example-label-team")),
        plain(tr("example-h-actions")),
        plain(tr("example-h-log"))
    );
    doc(&new_note("Projects", "{{title}}"), &front, &body)
}

fn follow_up() -> String {
    // the file name asks the subject, the heading repeats the first answer
    let filename = format!("{{{{date}}}} {{{{prompt:{}}}}}", plain(tr("example-label-subject")));
    let body = format!(
        "# {{{{prompt:1}}}}\n\n{}: {{{{link}}}}\n{}: {{{{week:end}}}}\n\n## {}\n\n{{{{selection}}}}\n\n## {}\n\n- [ ] {{{{cursor}}}}\n",
        plain(tr("example-h-from")),
        plain(tr("example-h-reply-by")),
        plain(tr("example-h-agreed")),
        plain(tr("example-h-next"))
    );
    doc(&new_note("Follow-ups", &filename), &lines(&["tags: [follow-up]"]), &body)
}

fn book() -> String {
    let front = vec![
        format!("type: \"{{{{prompt:{}|{}|{}}}}}\"", plain(tr("example-label-kind")), plain(tr("example-c-book")), plain(tr("example-c-article"))),
        format!("author: \"{{{{prompt:{}}}}}\"", plain(tr("example-label-author"))),
        format!("status: \"{{{{prompt:{}|{}|{}|{}}}}}\"", plain(tr("example-label-status")), plain(tr("example-c-to-read")), plain(tr("example-c-reading")), plain(tr("example-c-read"))),
    ];
    let body = format!("# {{{{title}}}}\n\n## {}\n\n{{{{clipboard}}}}\n\n## {}\n\n{{{{cursor}}}}\n\n## {}\n\n> \n", plain(tr("example-h-source")), plain(tr("example-h-summary")), plain(tr("example-h-quotes")));
    doc(&new_note("Reading", "{{title}}"), &front, &body)
}

fn trip() -> String {
    let body = format!(
        "# {{{{title}}}}\n\n## {}\n\n| {} | {} | {} |\n|---|---|---|\n| {{{{date:DD.MM.}}}} | {{{{cursor}}}} |  |\n\n## {}\n\n- [ ] \n\n## {}\n\n- {{{{people:{}}}}}\n",
        plain(tr("example-h-plan")),
        plain(tr("example-h-when")),
        plain(tr("example-h-what")),
        plain(tr("example-h-where")),
        plain(tr("example-h-packing")),
        plain(tr("example-h-travellers")),
        plain(tr("example-label-travellers"))
    );
    doc(&new_note("Trips", "{{title}}"), &lines(&["type: trip", "from: {{date}}"]), &body)
}

fn preparation() -> String {
    let body = format!(
        "## {}\n\n**{}:** {{{{prompt:{}}}}}\n\n### {}\n\n- {{{{cursor}}}}\n\n### {}\n\n- [ ] \n",
        plain(tr("example-h-preparation")),
        plain(tr("example-h-goal")),
        plain(tr("example-label-goal")),
        plain(tr("example-h-questions")),
        plain(tr("example-h-bring"))
    );
    doc(&drop_in(Some("ip")), &[], &body)
}

fn meeting_notes() -> String {
    let body = format!("## {} {{{{date}}}} {{{{time}}}}\n\n{{{{cursor}}}}\n\n### {}\n\n### {}\n\n- [ ] \n", plain(tr("example-h-notes")), plain(tr("example-h-decisions")), plain(tr("example-h-actions")));
    doc(&drop_in(None), &[], &body)
}

fn attendees() -> String {
    let body = format!("> [!{}]\n> - [ ] {{{{people:{}}}}}\n\n{{{{cursor}}}}\n", crate::callout::attendees::write_word(), plain(tr("example-label-attendees")));
    doc(&drop_in(None), &[], &body)
}

fn decision() -> String {
    let body = format!(
        "## {}: {{{{prompt:{}}}}}\n\n- **{}:** {{{{prompt:{}|{}|{}|{}}}}}\n- **{}:** {{{{date}}}}\n- **{}:**\n  - {{{{people:{}}}}}\n- **{}:** {{{{cursor}}}}\n",
        plain(tr("example-h-decision")),
        plain(tr("example-label-what")),
        plain(tr("example-h-status")),
        plain(tr("example-label-status")),
        plain(tr("example-c-proposed")),
        plain(tr("example-c-accepted")),
        plain(tr("example-c-rejected")),
        plain(tr("example-h-date")),
        plain(tr("example-h-decided-by")),
        plain(tr("example-label-who")),
        plain(tr("example-h-why"))
    );
    // the tag goes into the properties of the note (TPL-076)
    doc(&drop_in(Some("id")), &lines(&["tags: [decision]"]), &body)
}

fn action_items() -> String {
    let body = format!("## {}\n\n- [ ] {{{{prompt:{}}}}} ({{{{prompt:{}}}}}, {{{{date}}}})\n- [ ] {{{{cursor}}}}\n", plain(tr("example-h-actions")), plain(tr("example-label-task")), plain(tr("example-label-who")));
    doc(&drop_in(Some("ia")), &[], &body)
}

fn quote() -> String {
    let body = format!("> [!quote] {{{{prompt:{}}}}}\n> {{{{selection}}}}{{{{cursor}}}}\n", plain(tr("example-label-source")));
    doc(&drop_in(None), &[], &body)
}

fn highlight() -> String {
    let body = format!("> [!{{{{prompt:{}|note|tip|important|warning}}}}] {{{{prompt:{}}}}}\n> {{{{selection}}}}{{{{cursor}}}}\n", plain(tr("example-label-kind")), plain(tr("example-label-title")));
    doc(&drop_in(None), &[], &body)
}

fn status() -> String {
    let body = format!(
        "**{} {{{{date:DD.MM.YYYY}}}}:** {{{{prompt:{}|{}|{}|{}}}}}. {{{{cursor}}}}\n",
        plain(tr("example-h-status")),
        plain(tr("example-label-status")),
        plain(tr("example-c-on-track")),
        plain(tr("example-c-at-risk")),
        plain(tr("example-c-blocked"))
    );
    doc(&drop_in(None), &[], &body)
}

fn comparison() -> String {
    let body = format!(
        "|  | {{{{prompt:{}}}}} | {{{{prompt:{}}}}} |\n|---|---|---|\n| {} | {{{{cursor}}}} |  |\n| {} |  |  |\n",
        plain(tr("example-label-first")),
        plain(tr("example-label-second")),
        plain(tr("example-h-cost")),
        plain(tr("example-h-effort"))
    );
    doc(&drop_in(None), &[], &body)
}

fn open_tasks() -> String {
    let body = format!("## {}\n\n```shale-query\nquery: task-todo:/./\nlimit: 20\n```\n{{{{cursor}}}}\n", plain(tr("example-h-open-tasks")));
    doc(&drop_in(None), &[], &body)
}

fn diagram() -> String {
    let body = format!("```mermaid\nflowchart LR\n    A[{{{{prompt:{}}}}}] --> B[{{{{prompt:{}}}}}]\n```\n{{{{cursor}}}}\n", plain(tr("example-label-first")), plain(tr("example-label-second")));
    doc(&drop_in(None), &[], &body)
}

fn formula() -> String {
    doc(&drop_in(None), &[], "$$\n\\sum_{i=1}^{n} x_i {{cursor}}\n$$\n")
}

fn quick() -> String {
    doc(&new_and_capture(INBOX, "{{date}} {{time}}", "q"), &[], "{{cursor}}\n")
}

/// The capture "Journal entry": a line with the time in today's entry of the daily note (TPL-033).
fn journal_entry() -> String {
    let file = format!("{DAILY}/{{{{date}}}}");
    let block = vec!["kind: capture".to_string(), "key: j".to_string(), "capture:".to_string(), "  target: journal".to_string(), format!("  file: {}", yaml_double(&file))];
    doc(&block, &[], "- {{time}} {{cursor}}\n")
}

/// The capture "Todo this week": a task under the todos of this week's note (TPL-032).
fn todo_this_week() -> String {
    let file = format!("{WEEKLY}/{WEEK_NAME}");
    let block =
        vec!["kind: capture".to_string(), "key: t".to_string(), "capture:".to_string(), "  target: heading".to_string(), format!("  file: {}", yaml_double(&file)), format!("  heading: {}", yaml_double(&plain(tr("example-h-todos"))))];
    doc(&block, &[], &format!("- [ ] {{{{prompt:{}}}}}\n", plain(tr("example-label-todo"))))
}

/// The capture "Save from clipboard": the newest first under a heading of one note of the inbox (TPL-032).
fn save_clipboard() -> String {
    let file = format!("{INBOX}/Clippings");
    let block = vec![
        "kind: capture".to_string(),
        "key: c".to_string(),
        "capture:".to_string(),
        "  target: heading".to_string(),
        format!("  file: {}", yaml_double(&file)),
        format!("  heading: {}", yaml_double(&plain(tr("example-h-clippings")))),
        "  position: prepend".to_string(),
    ];
    doc(&block, &[], &format!("## {{{{date}}}} {{{{time}}}} {{{{prompt:{}}}}}\n\n{{{{clipboard}}}}{{{{cursor}}}}\n", plain(tr("example-label-title"))))
}

/// The example files in the language of the window (TPL-072), folder by folder.
pub fn files() -> Vec<File> {
    let group = |dir: &str, list: Vec<(&str, String)>| list.into_iter().map(move |(name, text)| File { id: format!("{dir}/{name}"), text }).collect::<Vec<_>>();
    let new_notes = vec![("Person", person()), ("Meeting", meeting()), ("Daily", daily()), ("Weekly", weekly()), ("Project", project()), ("Follow-up", follow_up()), ("Book or article", book()), ("Trip", trip())];
    let drop_ins = vec![
        ("Meeting preparation", preparation()),
        ("Meeting notes", meeting_notes()),
        ("Attendees", attendees()),
        ("Decision", decision()),
        ("Action items", action_items()),
        ("Quote", quote()),
        ("Highlight box", highlight()),
        ("Status", status()),
        ("Comparison table", comparison()),
        ("Open tasks", open_tasks()),
        ("Diagram", diagram()),
        ("Formula", formula()),
    ];
    let captures = vec![("Quick note", quick()), ("Journal entry", journal_entry()), ("Todo this week", todo_this_week()), ("Save from clipboard", save_clipboard())];
    [group(NEW_NOTES_DIR, new_notes), group(DROP_IN_DIR, drop_ins), group(CAPTURE_DIR, captures)].into_iter().flatten().collect()
}
