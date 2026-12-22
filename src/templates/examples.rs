//! The example templates (TPL-071 to TPL-074, #1206): what a new vault starts with so that a person sees how templates, capture
//! and folder rules fit together, and what "Add the example templates" adds to a vault that is there already.
//!
//! The files are written once and are the person's own from then on: nothing here writes an existing file, and nothing reads them back
//! except the ordinary template list. The folders, the group and the file names are always English, whatever the language of the window
//! (they are paths); the headings and the prompt labels inside the files are i18n messages, in the language of the window at that
//! moment (English by default). The texts of the language tables are not trusted: a word of a heading or a prompt loses the
//! characters that would change a placeholder, a path or a list.

use super::escape::yaml_double;
use super::model::NOTES_DIR;
use super::rules;
use crate::git::{TreeGuard, TreeLock};
use crate::i18n::tr;
use crate::vault_state::{self, AddressBook, BookKind, FolderRule, VaultData, VaultSettings};
use std::io;
use std::path::{Path, PathBuf};

/// A message of the language tables as one word or phrase for a heading, a prompt or a name: on one line, without the characters of
/// a placeholder, a pipe or a path.
fn plain(text: String) -> String {
    let kept: String = text.chars().filter(|c| !matches!(c, '{' | '}' | '|' | '/' | '\\')).map(|c| if c.is_control() { ' ' } else { c }).collect();
    kept.trim().to_string()
}

/// The paths of the examples (always English) and the texts inside them (in the language of the window).
struct Names {
    group: String,
    person: String,
    meeting: String,
    daily: String,
    weekly: String,
    quick: String,
    entry: String,
    todo_note: String,
    book: String,
    meetings: String,
    journal: String,
    daily_dir: String,
    weekly_dir: String,
    inbox: String,
    notes: String,
    attendees: String,
    agenda: String,
    decisions: String,
    actions: String,
    plan: String,
    log: String,
    done: String,
    goals: String,
    todos: String,
    review: String,
    todo_label: String,
}

impl Names {
    fn current() -> Names {
        Names {
            group: "Examples".to_string(),
            person: "Person".to_string(),
            meeting: "Meeting".to_string(),
            daily: "Daily".to_string(),
            weekly: "Weekly".to_string(),
            quick: "Quick note".to_string(),
            entry: "Journal entry".to_string(),
            todo_note: "Todo this week".to_string(),
            book: "Addressbook".to_string(),
            meetings: "Meetings".to_string(),
            journal: "Journal".to_string(),
            daily_dir: "Daily".to_string(),
            weekly_dir: "Weekly".to_string(),
            inbox: "Inbox".to_string(),
            notes: plain(tr("example-h-notes")),
            attendees: plain(tr("example-h-attendees")),
            agenda: plain(tr("example-h-agenda")),
            decisions: plain(tr("example-h-decisions")),
            actions: plain(tr("example-h-actions")),
            plan: plain(tr("example-h-plan")),
            log: plain(tr("example-h-log")),
            done: plain(tr("example-h-done")),
            goals: plain(tr("example-h-goals")),
            todos: plain(tr("example-h-todos")),
            review: plain(tr("example-h-review")),
            todo_label: plain(tr("example-label-todo")),
        }
    }

    /// The id of the template of the file name `file` (its path below `templates/notes/` without `.md`).
    fn id(&self, file: &str) -> String {
        format!("{}/{file}", self.group)
    }

    fn daily_folder(&self) -> String {
        format!("{}/{}", self.journal, self.daily_dir)
    }

    fn weekly_folder(&self) -> String {
        format!("{}/{}", self.journal, self.weekly_dir)
    }
}

/// An example file: the id of the template and its text.
pub struct File {
    pub id: String,
    pub text: String,
}

/// A template file: the `template:` block, the rest of the front matter and the body.
fn doc(block: &[String], front: &[&str], body: &str) -> String {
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

/// The lines of the block that make a template a new note and a capture into a new note under `key`.
fn new_and_capture(folder: &str, filename: &str, key: &str) -> Vec<String> {
    vec![format!("folder: {}", yaml_double(folder)), format!("filename: {}", yaml_double(filename)), "kind: [new-note, capture]".to_string(), format!("key: {key}"), "capture:".to_string(), "  target: new-note".to_string()]
}

fn person(n: &Names) -> String {
    let block = new_and_capture(&n.book, "{{title}}", "p");
    let front = ["type: person", "created: {{date}}", "email:", "phone:", "organization:", "role:"];
    doc(&block, &front, &format!("# {{{{title}}}}\n\n## {}\n\n{{{{cursor}}}}\n", n.notes))
}

fn meeting(n: &Names) -> String {
    // the calendar event fills the name, the properties, the callout and the notes (TPL-085); with "No event" the name is the date and "Meeting", and so is the heading
    let block = new_and_capture(&n.meetings, "{{event:date}} {{event:title}}", "m");
    let body = format!(
        "# {{{{event:title}}}}\n\n> [!info] {{{{event:start:HH:mm}}}} – {{{{event:end:HH:mm}}}}\n> {{{{event:location}}}}\n\n## {attendees}\n\n- {{{{event:attendees}}}}\n\n## {agenda}\n\n## {notes}\n\n{{{{event:description}}}}\n\n## {decisions}\n\n## {actions}\n\n- [ ] {{{{cursor}}}}\n",
        attendees = n.attendees,
        agenda = n.agenda,
        notes = n.notes,
        decisions = n.decisions,
        actions = n.actions
    );
    doc(&block, &["title: {{event:title}}", "location: {{event:location}}", "date: {{event:date}}", "tags: [meeting]"], &body)
}

fn daily(n: &Names) -> String {
    let block = vec![format!("folder: {}", yaml_double(&n.daily_folder())), "filename: \"{{date}}\"".to_string()];
    let body = format!("# {{{{date}}}}\n\n## {}\n\n{{{{cursor}}}}\n\n## {}\n\n## {}\n", n.plan, n.log, n.done);
    doc(&block, &["tags: [daily]"], &body)
}

/// The name of this week's note as a pattern (TPL-070).
const WEEK_NAME: &str = "{{date:GGGG}}-W{{date:WW}}";

fn weekly(n: &Names) -> String {
    let block = vec![format!("folder: {}", yaml_double(&n.weekly_folder())), format!("filename: {}", yaml_double(WEEK_NAME))];
    let body = format!("# {WEEK_NAME}\n\n{{{{week:start}}}} – {{{{week:end}}}}\n\n## {}\n\n## {}\n\n- [ ] {{{{cursor}}}}\n\n## {}\n", n.goals, n.todos, n.review);
    doc(&block, &["tags: [weekly]"], &body)
}

fn quick(n: &Names) -> String {
    doc(&new_and_capture(&n.inbox, "{{date}} {{time}}", "q"), &[], "{{cursor}}\n")
}

/// The capture "Journal entry": a line with the time in today's entry of the daily note (TPL-033).
fn journal_entry(n: &Names) -> String {
    let file = format!("{}/{{{{date}}}}", n.daily_folder());
    let block = vec!["kind: capture".to_string(), "key: j".to_string(), "capture:".to_string(), "  target: journal".to_string(), format!("  file: {}", yaml_double(&file))];
    doc(&block, &[], "- {{time}} {{cursor}}\n")
}

/// The capture "Todo this week": a task under the todos of this week's note (TPL-032).
fn todo_this_week(n: &Names) -> String {
    let file = format!("{}/{WEEK_NAME}", n.weekly_folder());
    let block = vec!["kind: capture".to_string(), "key: t".to_string(), "capture:".to_string(), "  target: heading".to_string(), format!("  file: {}", yaml_double(&file)), format!("  heading: {}", yaml_double(&n.todos))];
    doc(&block, &[], &format!("- [ ] {{{{prompt:{}}}}}\n", n.todo_label))
}

/// The example files in the language of the window: the five examples, and the two captures that go with Daily and Weekly.
pub fn files() -> Vec<File> {
    let n = Names::current();
    let file = |name: &str, text: String| File { id: n.id(name), text };
    vec![file(&n.person, person(&n)), file(&n.meeting, meeting(&n)), file(&n.daily, daily(&n)), file(&n.weekly, weekly(&n)), file(&n.quick, quick(&n)), file(&n.entry, journal_entry(&n)), file(&n.todo_note, todo_this_week(&n))]
}

/// The folders of the examples, vault-relative with `/` (TPL-071), and the folder of the template files last.
pub fn folders() -> Vec<String> {
    let n = Names::current();
    vec![n.book.clone(), n.meetings.clone(), n.daily_folder(), n.weekly_folder(), n.inbox.clone(), format!("{NOTES_DIR}/{}", n.group)]
}

/// The one address book of a new vault, written explicitly (TPL-071, TPL-074).
pub fn address_book() -> AddressBook {
    let n = Names::current();
    AddressBook { name: n.book.clone(), folder: n.book, kind: BookKind::Own, ..Default::default() }
}

/// The folder rules of the examples (TPL-071).
pub fn folder_rules() -> Vec<FolderRule> {
    let n = Names::current();
    let rule = |folder: String, file: &str| FolderRule { folder, template: n.id(file) };
    vec![rule(n.book.clone(), &n.person), rule(n.meetings.clone(), &n.meeting), rule(n.daily_folder(), &n.daily), rule(n.weekly_folder(), &n.weekly)]
}

/// `rel` (with `/`) below `root`, joined part by part.
fn under(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part))
}

/// Add the rules of the examples for the folders that have no rule yet (TPL-073): a folder with a rule keeps it. How many were added.
pub fn add_rules(settings: &mut VaultSettings) -> usize {
    let mut added = 0;
    for rule in folder_rules() {
        let at = rules::normalize(&rule.folder);
        if settings.templates.folder_rules.iter().all(|r| rules::normalize(&r.folder) != at) {
            settings.templates.folder_rules.push(rule);
            added += 1;
        }
    }
    added
}

/// Add the `Addressbook` book after the books the vault has, unless a book has that folder already (TPL-073). Nothing that is there
/// changes, and the first own book stays the folder where new contacts are made. Whether it was added.
pub fn add_book(settings: &mut VaultSettings) -> bool {
    let book = address_book();
    let same = |f: &str| f.trim().trim_matches('/').eq_ignore_ascii_case(&book.folder);
    let mut list = settings.books();
    if list.iter().any(|b| same(&b.folder)) {
        return false;
    }
    list.push(book);
    settings.address_books = list;
    settings.sync_people_dir();
    true
}

/// What "Add the example templates" did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Added {
    /// the template files written
    pub files: usize,
    /// the template files that were there and were left alone
    pub skipped: usize,
    pub rules: usize,
    pub book: bool,
}

/// Write the example files below `templates/notes/` of the vault at `root`; a file that exists is skipped and never changed (TPL-073).
/// Returns (written, skipped).
pub fn write_files(tree: &TreeGuard, root: &Path) -> io::Result<(usize, usize)> {
    tree.covers(root)?;
    let (mut written, mut skipped) = (0, 0);
    for f in files() {
        let path = under(root, &format!("{NOTES_DIR}/{}.md", f.id));
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        match crate::fsutil::create_new(&path, f.text.as_bytes()) {
            Ok(()) => written += 1,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => skipped += 1,
            Err(e) => return Err(e),
        }
    }
    Ok((written, skipped))
}

/// "Add the example templates" in a vault that is there (TPL-073): the files, and with `with_rules` and `with_book` the rules and the
/// book, in `settings` (the caller saves them). Nothing is overwritten and no existing rule or book is changed.
pub fn add_to_vault(tree: &TreeGuard, root: &Path, settings: &mut VaultSettings, with_rules: bool, with_book: bool) -> io::Result<Added> {
    let (files, skipped) = write_files(tree, root)?;
    let mut added = Added { files, skipped, ..Added::default() };
    if with_rules || with_book {
        for f in folders().iter().filter(|f| !f.starts_with(NOTES_DIR)) {
            std::fs::create_dir_all(under(root, f))?;
        }
    }
    if with_rules {
        added.rules = add_rules(settings);
    }
    if with_book {
        added.book = add_book(settings);
    }
    Ok(added)
}

/// Make the folders, the files and the settings of a vault that Shale has just created at `root` (TPL-071): an empty folder or one
/// that did not exist. The caller never calls this for a vault that is there.
pub fn create(root: &Path) -> io::Result<()> {
    for f in folders() {
        std::fs::create_dir_all(under(root, &f))?;
    }
    // held until the settings are written too
    let lock = TreeLock::for_vault(root);
    let tree = lock.try_hold().ok_or_else(|| io::Error::other(tr("templates-tree-busy")))?;
    write_files(&tree, root)?;
    let path = VaultData::settings_path(root);
    let loaded = vault_state::load_held::<VaultSettings>(&tree, &path);
    let mut settings = loaded.value;
    if settings.address_books.is_empty() {
        settings.address_books.push(address_book());
        settings.sync_people_dir();
    } else {
        add_book(&mut settings);
    }
    add_rules(&mut settings);
    vault_state::save(&path, &settings, loaded.writable).map(|_| ())
}
