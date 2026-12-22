//! A click on a link to a missing note asks where to make it (#1204, LINK-042, LINK-043): a palette flow (PAL-014) with the
//! choices "Use <existing person>", "New person in <address book>", "New note in <usual folder>" and "New note in another
//! folder…". The person made in a book is a plain note named after the person (PPL-023, PPL-026), or made from the template
//! of the book's folder rule (PPL-025); an existing person is matched as the imports match (PPL-022). Esc makes nothing.
//!
//! The question is asked for a link in a note (`from`); a name typed in the quick switcher or clicked in the graph, and a `./`
//! path link (LINK-010), are made as before by [`ShaleApp::open_link`].

use super::ShaleApp;
use crate::i18n::{tr, tr_all, tr_args};
use crate::import::people::{self, Match};
use crate::markdown;
use crate::palette::{Flow, Step};
use crate::vault::{rel_to_string, title_of};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The source of the flow's handler in the palette (PAL-006).
pub(crate) const SOURCE: &str = "shale-link";

/// What a line of the question does.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Entry {
    /// point the link at this person note
    Use(PathBuf),
    /// make a person in this address book folder
    Person(PathBuf),
    /// make a note in this folder
    Note(PathBuf),
    /// ask the folder, then make a note in it
    Another,
}

/// The question about one missing link: what was clicked and the lines of the list, `options[i]` shown for `entries[i]`.
#[derive(Debug)]
pub(super) struct LinkAsk {
    /// the link target as written, trimmed
    pub name: String,
    /// the note the link is in
    pub from: PathBuf,
    pub new_tab: bool,
    /// the place a red link makes its note today (CFG-045: next to the note or the top of the vault)
    pub usual: PathBuf,
    pub entries: Vec<Entry>,
    pub options: Vec<String>,
}

/// The line "Use <person>" with the tag that says why the person matches (PPL-022).
pub(super) fn use_option(who: &str, why: Match) -> String {
    let tag = match why {
        Match::Email => tr("link-make-same-email"),
        Match::Name => tr("link-make-same-name"),
    };
    tr_args("link-make-use", &[("name", who), ("why", tag.as_str())])
}

/// Is the link that holds byte `at` of `text` on an attendee line (LINK-043, LINK-044)? In the body of a callout the same holds
/// inside the callout: a line under such a heading of its body, or a list line of a callout whose own title is such a word
/// (`> [!info] Attendees`); the headings outside it do not count. Otherwise that is a line under a heading whose text is one
/// of `headings` (compared without case and markup; the nearest heading above the line counts, whatever its level), or a list line
/// of the front matter property `attendees`. Nothing else counts. The position is the clicked link's own, so the same name in the
/// list and in the body is answered for each place; no position, or none inside a link, is not an attendee line.
pub(super) fn on_attendee_line(text: &str, at: Option<usize>, headings: &[String]) -> bool {
    let Some(at) = at.filter(|a| text.is_char_boundary(*a) && markdown::find_links(text).iter().any(|l| l.range.contains(a))) else { return false };
    let line = text[..at].matches('\n').count();
    let front = markdown::front_matter_lines(text);
    if line < front {
        return attendee_list_line(text, line);
    }
    let names: Vec<String> = headings.iter().map(|h| h.trim().to_lowercase()).collect();
    callout_attendee_line(text, line, &names).unwrap_or_else(|| under_attendee_heading(text, line, &names))
}

/// Is line `line` of `text` below the nearest heading above it, when that is one of `names` (lower case)?
pub(super) fn under_attendee_heading(text: &str, line: usize, names: &[String]) -> bool {
    let above = markdown::find_headings(text).into_iter().rev().find(|(at, _, _)| *at < line);
    above.is_some_and(|(_, _, title)| names.contains(&markdown::heading_plain(&title).to_lowercase()))
}

/// The answer for line `line` of `text` when it is in the body of a callout (the innermost one): a list line of a callout titled
/// with one of `names`, or a line under such a heading of the body of the callout (LINK-044). None when no callout holds the line.
pub(super) fn callout_attendee_line(text: &str, line: usize, names: &[String]) -> Option<bool> {
    let callout = crate::callout::model::find(text).into_iter().filter(|c| c.body.contains(&line)).max_by_key(|c| c.depth)?;
    let body = crate::callout::model::body(text, &callout);
    let own = line - callout.body.start;
    let titled = callout.title.as_deref().is_some_and(|t| names.contains(&markdown::heading_plain(t).to_lowercase()));
    Some((titled && is_list_line(body.text.lines().nth(own).unwrap_or_default())) || under_attendee_heading(&body.text, own, names))
}

/// Is `line` an item of a list: a bullet or a number, then a blank?
fn is_list_line(line: &str) -> bool {
    let t = line.trim_start();
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    let rest = &t[digits..];
    ["- ", "* ", "+ "].iter().any(|m| t.starts_with(m)) || (digits > 0 && (rest.starts_with(". ") || rest.starts_with(") ")))
}

/// Is line `n` of the front matter a list line of the property `attendees`?
pub(super) fn attendee_list_line(text: &str, n: usize) -> bool {
    let mut key = String::new();
    for (i, line) in text.lines().enumerate().take(n + 1) {
        if !line.starts_with(char::is_whitespace) && !line.starts_with('-') {
            if let Some((k, _)) = line.split_once(':') {
                key = k.trim().to_lowercase();
            }
        } else if i == n {
            // a bullet, not the `---` that closes the front matter
            return key == "attendees" && is_list_line(line);
        }
    }
    false
}

/// `text` with every link to `typed` pointed at the person note written `written` (PPL-022): `[[Person]]`, and
/// `[[Person|typed]]` when the typed text differs from the person's name `person`, so the alias keeps what was written. A link
/// that has an alias keeps it; a Markdown link keeps its label and its `.md`. None when no link matches.
pub(super) fn repoint(text: &str, typed: &str, written: &str, person: &str) -> Option<String> {
    let want = markdown::strip_md_ext(typed.trim());
    let mut out = text.to_string();
    let mut changed = false;
    for link in markdown::find_links(text).into_iter().rev().filter(|l| l.target.eq_ignore_ascii_case(want)) {
        if !link.markdown_style && link.alias.is_none() && !link.embed && link.target.trim() != person {
            out.insert_str(link.range.end - 2, &format!("{}{}", markdown::bar_at(text, link.range.start), link.display()));
        }
        let old = markdown::written_target(text, &link);
        let had_md = link.markdown_style && old.len() > 3 && old.is_char_boundary(old.len() - 3) && old[old.len() - 3..].eq_ignore_ascii_case(".md");
        let new_written = if had_md { format!("{written}.md") } else { written.to_string() };
        out.replace_range(link.target_range.clone(), &markdown::replace_target(text, &link, &new_written));
        changed = true;
    }
    changed.then_some(out)
}

impl ShaleApp {
    /// The place a red link makes its note when nothing else is chosen: next to the note it is in, or the top of the vault.
    fn usual_folder(&self, from: Option<&Path>) -> PathBuf {
        if self.cfg.new_notes_next_to_current {
            from.and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default()
        } else {
            PathBuf::new()
        }
    }

    /// A click on a link, or `gt` (LINK-042): a link in a note to a note that is not there asks where to make it; anything else is
    /// [`ShaleApp::open_link`]. Without a window to ask in (no frame has run) the note is made as before.
    pub(crate) fn open_link_asking(&mut self, target: &str, heading: Option<String>, from: Option<PathBuf>, new_tab: bool, at: Option<usize>) {
        if self.ctx.is_some() {
            if let Some(ask) = self.missing_link_ask(target, from.as_deref(), new_tab, at) {
                self.start_link_ask(ask);
                return;
            }
        }
        self.open_link(target, heading, from, new_tab);
    }

    /// The question for the link `target` in the note `from`, or none when the link is not a missing note: it resolves, it is a
    /// media file or a `./` path link, it has no note to be in, or it is empty.
    pub(super) fn missing_link_ask(&self, target: &str, from: Option<&Path>, new_tab: bool, at: Option<usize>) -> Option<LinkAsk> {
        let (v, from) = (self.vault.as_ref()?, from?);
        let name = target.trim();
        if name.is_empty() || name.starts_with("./") || name.starts_with("../") || v.resolve(target, Some(from)).is_some() || crate::media::outside::spot(target).is_some() {
            return None;
        }
        let text = self.notes.get(from).map(|d| d.text.clone()).or_else(|| v.notes.get(from).map(|n| n.text.clone()));
        let attendee = text.as_ref().is_some_and(|t| on_attendee_line(t, at, &tr_all("link-attendees-heading")));
        let usual = self.usual_folder(Some(from));
        let mut entries = vec![];
        let mut options = vec![];
        // PPL-022: a person of any address book first, found as an import finds one; a plain link knows no e-mail address
        let contacts = people::Contacts::index(v, &self.vdata.settings.book_folders());
        if let Some((rel, why)) = contacts.find_with_reason(name.rsplit('/').next().unwrap_or(name), "") {
            let who = title_of(&rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).to_string();
            options.push(use_option(&who, why));
            entries.push(Entry::Use(rel));
        }
        let place = if usual.as_os_str().is_empty() { tr("link-make-root") } else { rel_to_string(&usual) };
        let note = (Entry::Note(usual.clone()), tr_args("link-make-note", &[("folder", place.as_str())]));
        let persons = self.own_books().into_iter().map(|(book, folder)| {
            let shown = if book.trim().is_empty() { &folder } else { &book };
            (Entry::Person(folder.split('/').collect()), tr_args("link-make-person", &[("book", shown.as_str())]))
        });
        // on an attendee line the address books come first (LINK-043), elsewhere the usual place
        let mut lines: Vec<(Entry, String)> = if attendee { persons.chain(std::iter::once(note)).collect() } else { std::iter::once(note).chain(persons).collect() };
        lines.push((Entry::Another, tr("link-make-another")));
        for (entry, option) in lines {
            entries.push(entry);
            options.push(option);
        }
        Some(LinkAsk { name: name.to_string(), from: from.to_path_buf(), new_tab, usual, entries, options })
    }

    /// Open the palette box on the question `ask`; its handler goes when the box closes (`palette_dialog`).
    fn start_link_ask(&mut self, ask: LinkAsk) {
        let Some(ctx) = self.ctx.clone() else { return };
        let held = Arc::new(ask);
        self.register_palette_handler(SOURCE, Arc::new(move |app, flow| app.link_make_step(&held, flow)));
        let flow = Flow::new(SOURCE, "make", self.palette_context(&ctx));
        self.run_palette_command(&ctx, flow);
    }

    /// The handler of the flow (PAL-014): the first call asks the question, the answer does what the line says; "another
    /// folder" asks the folder step and makes the note with its answer. Nothing is written before the last answer (PAL-015).
    pub(super) fn link_make_step(&mut self, ask: &LinkAsk, flow: &Flow) {
        let Some(i) = flow.choice(0) else {
            let label = tr_args("link-make-title", &[("name", ask.name.as_str())]);
            self.palette.ask(Step::Choice { label, options: ask.options.clone(), header: String::new(), footer: String::new() });
            return;
        };
        match ask.entries.get(i).cloned() {
            Some(Entry::Use(person)) => self.link_use_person(ask, &person),
            Some(Entry::Person(book)) => self.link_new_person(ask, &book),
            Some(Entry::Note(folder)) => self.link_new_note(ask, &folder),
            Some(Entry::Another) => match flow.folder(1) {
                Some(folder) => self.link_new_note(ask, folder),
                None => {
                    let label = tr_args("link-make-folder", &[("name", ask.name.as_str())]);
                    self.palette.ask(Step::Folder { label, start: ask.usual.clone() });
                }
            },
            None => {}
        }
    }

    /// "Use <person>" (PPL-022): no note is made; the links of the note point at the person (written as the vault writes a link,
    /// `[[Person|typed]]` when the typed text is not the person's name), and the person's note opens as a click on a link opens it.
    fn link_use_person(&mut self, ask: &LinkAsk, person: &Path) {
        let Some(written) = self.vault.as_ref().map(|v| v.link_text_for(&ask.name, person, &ask.from)) else { return };
        let who = title_of(&person.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()).to_string();
        if let Some(d) = self.drawings.get_mut(&ask.from).filter(|d| d.read_only.is_none() && d.error.is_none()) {
            let stem = markdown::strip_md_ext(written.rsplit('/').next().unwrap_or(&written)).to_string();
            d.relink_text(&ask.name, &stem);
        } else {
            let shown = self.notes.get(&ask.from).map(|d| d.text.clone()).or_else(|| self.vault.as_ref().and_then(|v| v.notes.get(&ask.from).map(|n| n.text.clone())));
            if let Some(shown) = shown {
                self.edit_note_text(&ask.from, &shown, |text| repoint(text, &ask.name, &written, &who));
            }
        }
        self.open(person, ask.new_tab);
    }

    /// "New person in <book>" (PPL-025, PPL-026): from the template of the book's folder rule when it has one, else the plain
    /// note named after the person (PPL-023) with the empty keys of a person (PPL-024); the link then resolves and the note opens.
    fn link_new_person(&mut self, ask: &LinkAsk, book: &Path) {
        let name = ask.name.rsplit('/').next().unwrap_or(&ask.name).trim().to_string();
        if self.new_note_by_rule(book, &name) {
            return;
        }
        // one hold for the note and its keys (SYNC-160): busy, nothing is made and the link stays as it is
        let Some(tree) = self.hold_for_new_note() else { return };
        let named = self.with_date_prefix_in(book, &name);
        let Some(rel) = self.make_note_held(&tree, book, &name, &named, None) else { return };
        let done = self.vault.as_mut().map(|v| v.edit_note(&tree, &rel, |text| Some(people::as_person(text, None))));
        drop(tree);
        if let Some(Err(e)) = done {
            let (shown, why) = (rel_to_string(&rel), e.to_string());
            self.toast(tr_args("person-created-failed", &[("name", shown.as_str()), ("why", why.as_str())]));
        }
        self.relink_red_link(Some(ask.from.as_path()), &ask.name, Some(rel.as_path()));
        self.open_new_note(&rel, ask.new_tab);
    }

    /// "New note in <folder>": the note a click on a red link made before, named as then (CFG-043, VAULT-027), the link pointed at it.
    fn link_new_note(&mut self, ask: &LinkAsk, folder: &Path) {
        let made = self.create_note(folder, &ask.name, ask.new_tab);
        self.relink_red_link(Some(ask.from.as_path()), &ask.name, made.as_deref());
    }
}
