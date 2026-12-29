//! The entries of the note's right-click menu that the app does itself: **Turn selection into note** (EDIT-450 to EDIT-455) and
//! **Change type to** (EDIT-460 to EDIT-465). Both are also commands of the palette and definable keys.

use super::{ShaleApp, View};
use crate::i18n::{tr, tr_args};
use crate::keys::Action as KeyAction;
use crate::markdown;
use crate::note_types::known::{self, Folder, Refused};
use crate::palette::{Flow, Step};
use crate::templates::Split;
use crate::vault::{rel_to_string, Vault};
use eframe::egui;
use std::ops::Range;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// The palette source of the questions of **Turn selection into note**: its own, so their answers come here (PAL-006).
pub(super) const SPLIT_SOURCE: &str = "note-split";

/// The palette source of the questions of **Change type**.
pub(super) const TYPE_SOURCE: &str = "note-type";

/// The longest name suggested for the new note, in bytes.
const SUGGESTED_MAX: usize = 100;

/// The bytes the closed front matter of `text` takes.
fn head_of(text: &str) -> usize {
    text.split_inclusive('\n').take(markdown::front_matter_lines(text)).map(str::len).sum()
}

/// `sel` without the blank lines in front and the white space behind: they stay where they are. None when nothing is left.
fn core_of(text: &str, sel: Range<usize>) -> Option<Range<usize>> {
    let part = text.get(sel.clone())?;
    let mut start = 0;
    for line in part.split_inclusive('\n') {
        if !line.trim().is_empty() {
            break;
        }
        start += line.len();
    }
    let end = part.trim_end().len();
    (start < end).then(|| sel.start + start..sel.start + end)
}

/// The name asked for: the first heading of the selection, else its first line, without its marks (EDIT-451).
pub(crate) fn suggested_name(part: &str) -> String {
    let heading = part.lines().find_map(|l| {
        let rest = l.trim_start().trim_start_matches('#');
        (l.trim_start().starts_with('#') && rest.starts_with(' ')).then_some(rest)
    });
    let mut line = heading.or_else(|| part.lines().find(|l| !l.trim().is_empty())).unwrap_or_default().trim();
    for mark in ["> ", "- [ ] ", "- [x] ", "- ", "* ", "+ "] {
        line = line.strip_prefix(mark).unwrap_or(line);
    }
    let plain = line.replace("[[", "").replace("]]", "").replace(['*', '`', '[', ']', '#', '^'], "").replace(['|', '/'], "-");
    markdown::sanitize_note_name_max(plain.trim(), SUGGESTED_MAX)
}

/// The path `target`, written relative to the folder `from`, as written relative to the folder `to`.
fn rebase(from: &Path, to: &Path, target: &str) -> String {
    let parts = |p: &Path| p.components().filter_map(|c| if let Component::Normal(n) = c { Some(n.to_string_lossy().into_owned()) } else { None }).collect::<Vec<_>>();
    let mut at = parts(from);
    for part in target.split('/') {
        match part {
            "." | "" => {}
            ".." if at.last().is_some_and(|l| l != "..") => {
                at.pop();
            }
            part => at.push(part.to_string()),
        }
    }
    let to = parts(to);
    let common = at.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out: Vec<String> = to[common..].iter().map(|_| "..".to_string()).collect();
    out.extend(at.drain(common..));
    if out.first().is_none_or(|f| f != "..") {
        out.insert(0, ".".to_string());
    }
    out.join("/")
}

/// The definitions `[label]: address` of the links of a note: the label and the bytes of the line.
fn reference_definitions(text: &str) -> Vec<(String, Range<usize>)> {
    let code = markdown::fenced_code_lines(text);
    let mut at = 0;
    let mut out = Vec::new();
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let trimmed = line.trim_start();
        if line.len() - trimmed.len() < 4 && !code.get(i).copied().unwrap_or(false) {
            if let Some((label, _)) = trimmed.strip_prefix('[').and_then(|r| r.split_once("]:")) {
                if !label.is_empty() && !label.starts_with('^') && !label.contains(['[', ']']) {
                    out.push((label.to_lowercase(), at..at + line.len()));
                }
            }
        }
        at += line.len();
    }
    out
}

/// The definitions of footnotes and of links that the selection `sel` of `text` needs and does not hold, to be copied into the
/// new note (they stay in the old one too). `Err`: the selection holds a definition that the rest of the note uses (EDIT-454).
pub(crate) fn definitions_for(text: &str, sel: Range<usize>) -> Result<Vec<String>, ()> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let starts: Vec<usize> = lines.iter().scan(0, |at, l| Some(std::mem::replace(at, *at + l.len()))).collect();
    let start_of = |line: usize| starts.get(line).copied().unwrap_or(text.len());
    let inside = |at: usize| sel.contains(&at);
    let mut copies = Vec::new();
    let notes = markdown::find_footnotes(text);
    for def in &notes.defs {
        let range = start_of(def.lines.start)..start_of(def.lines.end);
        let held = range.start < sel.end && sel.start < range.end;
        let whole = sel.start <= range.start && range.start + text[range.clone()].trim_end().len() <= sel.end;
        // a use in the definition itself is no use of it
        let uses = notes.refs.iter().filter(|r| r.label == def.label && !def.lines.contains(&r.line)).map(|r| start_of(r.line) + r.range.start);
        let (used_in, used_out): (Vec<usize>, Vec<usize>) = uses.partition(|at| inside(*at));
        match (held, used_out.is_empty(), used_in.is_empty()) {
            (true, false, _) => return Err(()),
            (true, true, _) if !whole => return Err(()),
            (false, _, false) => copies.push(text[range].trim_end().to_string()),
            _ => {}
        }
    }
    for (label, range) in reference_definitions(text) {
        let mark = format!("[{label}]");
        let lower = |r: Range<usize>| text[r].to_lowercase();
        if inside(range.start) {
            if lower(0..sel.start).contains(&mark) || lower(sel.end..text.len()).replace(&lower(range.clone()), "").contains(&mark) {
                return Err(());
            }
        } else if lower(sel.clone()).contains(&mark) {
            copies.push(text[range].trim_end().to_string());
        }
    }
    Ok(copies)
}

/// `part`, taken out of the note `old`, as it reads in the note `new`: links and pictures lead to the same files (EDIT-453). A
/// link to a heading of the old note that did not come along names the old note.
pub(crate) fn moved_links(v: &Vault, part: &str, old: &Path, new: &Path) -> String {
    let (from, to) = (old.parent().unwrap_or(Path::new("")), new.parent().unwrap_or(Path::new("")));
    let headings: Vec<String> = part.lines().filter(|l| l.starts_with('#')).map(|l| l.trim_start_matches('#').trim().to_lowercase()).collect();
    let mut out = part.to_string();
    for link in markdown::find_links(part).iter().rev() {
        let target = markdown::written_target(part, link);
        if target.is_empty() {
            let elsewhere = link.heading.as_ref().is_some_and(|h| !headings.contains(&h.trim().to_lowercase()));
            if elsewhere && !link.markdown_style {
                let name = v.link_text_for(&crate::vault::title_of_path(old), old, new);
                out.replace_range(link.target_range.clone(), &name);
            }
            continue;
        }
        if target.contains("://") || target.starts_with("mailto:") || from == to {
            continue;
        }
        let written = match v.resolve(&target, Some(old)) {
            Some(want) if v.resolve(&target, Some(new)).as_ref() != Some(&want) => v.link_text_for(&target, &want, new),
            None if target.starts_with("./") || target.starts_with("../") => rebase(from, to, &target),
            _ => continue,
        };
        out.replace_range(link.target_range.clone(), &markdown::replace_target(part, link, &written));
    }
    out
}

impl ShaleApp {
    /// Why the note `rel` cannot be changed from the menu: it is not open for editing, or it can only be read.
    pub(crate) fn note_change_off(&self, rel: &Path) -> Option<String> {
        let tab = self.tabbar.tabs.get(self.tabbar.active);
        let editing = tab.is_some_and(|t| !t.reading && t.view == View::Note(rel.to_path_buf()));
        if !editing || self.notes.get(rel).is_none_or(|d| d.unreadable.is_some()) {
            return Some(tr("change-off-not-editing"));
        }
        let read_only = self.vault.as_ref().is_some_and(|v| std::fs::metadata(v.abs(rel)).is_ok_and(|m| m.permissions().readonly()));
        read_only.then(|| tr("change-off-read-only"))
    }

    /// Why **Change type** is off for the note `rel` whose text is `text` (EDIT-462).
    pub(crate) fn type_change_off(&self, rel: &Path, text: &str) -> Option<String> {
        if let Some(why) = self.note_change_off(rel) {
            return Some(why);
        }
        if crate::import::people::in_books(rel, &self.vdata.settings.book_folders()) && !self.in_own_book(rel.parent().unwrap_or(Path::new(""))) {
            return Some(tr("change-type-off-synced"));
        }
        known::may_change(text).err().map(refusal)
    }

    /// The open note and its text, for the keys and the palette.
    fn open_text(&self) -> Option<(PathBuf, String)> {
        let rel = self.current_path()?;
        let text = self.notes.get(&rel)?.text.to_string();
        Some((rel, text))
    }

    /// Turn the selection of the open note into a note (the key, the palette).
    pub(crate) fn split_key(&mut self, ctx: &egui::Context) {
        let Some((rel, text)) = self.open_text() else { return };
        let Some(tab) = self.tabbar.tabs.get(self.tabbar.active) else { return };
        let sel = tab.editor.selection_chars(ctx).map(|_| tab.editor.selection_bytes(ctx, &text)).unwrap_or_default();
        self.split_from(ctx, &rel, &text, sel);
    }

    /// Ask the name and the folder of the note that the bytes `sel` of `rel` become (EDIT-450).
    pub(crate) fn split_from(&mut self, ctx: &egui::Context, rel: &Path, text: &str, sel: Range<usize>) {
        let Some(split) = self.split_of(rel, text, sel) else { return };
        self.register_palette_handler(SPLIT_SOURCE, Arc::new(move |app, flow| app.split_step(&split, flow)));
        let flow = Flow::new(SPLIT_SOURCE, "split", self.palette_context(ctx));
        self.run_palette_command(ctx, flow);
    }

    /// The command of the palette was chosen: the box is open already, its questions go on as their own flow.
    pub(super) fn split_chosen(&mut self) {
        let (Some(ctx), Some((rel, text))) = (self.ctx.clone(), self.open_text()) else { return };
        let Some(tab) = self.tabbar.tabs.get(self.tabbar.active) else { return };
        let sel = tab.editor.selection_bytes(&ctx, &text);
        let Some(split) = self.split_of(&rel, &text, sel) else { return };
        let flow = Flow::new(SPLIT_SOURCE, "split", self.palette_context(&ctx));
        self.palette.begin(flow.clone());
        self.split_step(&split, &flow);
        self.register_palette_handler(SPLIT_SOURCE, Arc::new(move |app, flow| app.split_step(&split, flow)));
    }

    /// What would be turned into a note; none, with the reason said, when it cannot be.
    fn split_of(&mut self, rel: &Path, text: &str, sel: Range<usize>) -> Option<Split> {
        let why = match self.note_change_off(rel) {
            Some(why) => why,
            None => match core_of(text, sel) {
                None => tr("menu-off-no-selection"),
                Some(core) if core.start < head_of(text) => tr("menu-off-front-matter"),
                Some(core) if definitions_for(text, core.clone()).is_err() => tr("split-footnote"),
                Some(core) => return Some(Split { rel: rel.to_path_buf(), seen: Arc::new(text.to_string()), sel: core }),
            },
        };
        self.toast(why);
        None
    }

    fn split_step(&mut self, split: &Split, flow: &Flow) {
        let Some(name) = flow.text(0) else {
            let default = suggested_name(&split.seen[split.sel.clone()]);
            self.palette.ask(Step::Text { label: tr("split-name"), default, links: false });
            return;
        };
        let Some(folder) = flow.folder(1) else {
            let start = split.rel.parent().map(Path::to_path_buf).unwrap_or_default();
            self.palette.ask(Step::Folder { label: tr("split-folder"), start });
            return;
        };
        self.split_into(split.clone(), folder, name);
    }

    /// The path the note `name` in `folder` gets when no file has it, and the name with its date prefix.
    fn split_path(&self, folder: &Path, name: &str) -> (PathBuf, String) {
        let named = self.with_date_prefix_in(folder, name);
        (crate::vault::unnumbered_note_path(folder, &named), named)
    }

    /// The text of the new note: the selection with its links as they read there, and the definitions it needs.
    fn split_text(&self, split: &Split, to: &Path) -> Option<String> {
        let v = self.vault.as_ref()?;
        let copies = definitions_for(&split.seen, split.sel.clone()).ok()?;
        let nl = if split.seen.contains("\r\n") { "\r\n" } else { "\n" };
        let mut text = split.seen[split.sel.clone()].to_string();
        // a note that begins with `---` would read it as the start of its properties
        if text.lines().next().is_some_and(|l| l.trim() == "---") {
            text.insert_str(0, nl);
        }
        for copy in copies {
            text.push_str(nl);
            text.push_str(nl);
            text.push_str(&copy);
        }
        text.push_str(nl);
        Some(moved_links(v, &text, &split.rel, to))
    }

    /// Make the note: a folder with a rule asks its template first (TPL-040).
    pub(crate) fn split_into(&mut self, split: Split, folder: &Path, name: &str) {
        let name = name.trim().replace('/', "-");
        if name.is_empty() {
            self.toast(tr("split-no-name"));
            return;
        }
        let (to, _) = self.split_path(folder, &name);
        let Some(text) = self.split_text(&split, &to) else { return };
        if self.split_by_rule(&split, folder, &name, &text) {
            return;
        }
        self.write_split(&split, folder, &name, text);
    }

    /// Write the new note, and only when it is there put the link where the text was (EDIT-452). Nothing is overwritten.
    pub(crate) fn write_split(&mut self, split: &Split, folder: &Path, name: &str, content: String) {
        let Some(tree) = self.hold_for_new_note() else { return };
        let (to, named) = self.split_path(folder, name);
        let Some(v) = self.vault.as_ref() else { return };
        if std::fs::symlink_metadata(v.abs(&to)).is_ok() {
            let file = rel_to_string(&to);
            self.toast_note(tr_args("split-exists", &[("name", file.as_str())]), to.to_path_buf());
            return;
        }
        let Some(made) = self.make_note_held(&tree, folder, name, &named, Some(&content)) else { return };
        let title = made.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // the text is in the new file before it is taken from the old one
        let Some(v) = self.vault.as_ref() else { return };
        let core = moved_links(v, &split.seen[split.sel.clone()], &split.rel, &made);
        if !crate::vault::read_note_file(&v.abs(&made)).is_ok_and(|(on_disk, _)| on_disk.contains(core.trim_end())) {
            self.toast_note(tr_args("split-kept", &[("name", title.as_str())]), made.to_path_buf());
            return;
        }
        let by_name = v.resolve(&title, Some(&split.rel)).as_ref() == Some(&made);
        let link = crate::board::file::pin_item(&title, &rel_to_string(&made), by_name);
        let now = match self.notes.get(&split.rel) {
            Some(d) => Some(d.text.to_string()),
            None => crate::vault::read_note_file(&v.abs(&split.rel)).ok().map(|(t, _)| t),
        };
        // still there: the note is the same up to the end of the selection, but for its properties
        let replaced = now.and_then(|now| {
            let (was, is) = (head_of(&split.seen), head_of(&now));
            let end = split.sel.end - was + is;
            let there = now.get(is..end) == split.seen.get(was..split.sel.end);
            let new = there.then(|| format!("{}{link}{}", &now[..split.sel.start - was + is], &now[end..]))?;
            let mut written = false;
            self.edit_note_text_held(&tree, &split.rel, &now, |_| {
                written = true;
                Some(new.clone())
            })
            .ok()?;
            written.then_some(())
        });
        if replaced.is_none() {
            self.toast_note(tr_args("split-kept", &[("name", title.as_str())]), made.to_path_buf());
        }
    }

    /// The key and the palette command **Change type** (EDIT-460).
    pub(crate) fn type_key(&mut self, ctx: &egui::Context) {
        let Some((rel, text)) = self.open_text() else { return };
        if let Some(why) = self.type_change_off(&rel, &text) {
            self.toast(why);
            return;
        }
        self.register_palette_handler(TYPE_SOURCE, Arc::new(move |app, flow| app.type_step(&rel, flow)));
        let flow = Flow::new(TYPE_SOURCE, "pick", self.palette_context(ctx));
        self.run_palette_command(ctx, flow);
    }

    /// The command of the palette was chosen: the box is open already, its questions go on as their own flow.
    pub(super) fn type_chosen(&mut self) {
        let (Some(ctx), Some((rel, text))) = (self.ctx.clone(), self.open_text()) else { return };
        if let Some(why) = self.type_change_off(&rel, &text) {
            self.toast(why);
            return;
        }
        let flow = Flow::new(TYPE_SOURCE, "pick", self.palette_context(&ctx));
        self.palette.begin(flow.clone());
        self.type_step(&rel, &flow);
        self.register_palette_handler(TYPE_SOURCE, Arc::new(move |app, flow| app.type_step(&rel, flow)));
    }

    fn type_step(&mut self, rel: &Path, flow: &Flow) {
        let Some(i) = flow.choice(0) else {
            let options = known::offered_types().map(|(_, c)| (c.label)()).collect();
            self.palette.ask(Step::Choice { label: tr("change-type-pick"), options, header: String::new(), footer: String::new() });
            return;
        };
        let Some((value, _)) = known::offered_types().nth(i) else { return };
        match flow.choice(1) {
            None => {
                if self.change_type(rel, value) {
                    self.palette.ask(self.move_question());
                }
            }
            Some(book) => self.move_to_book(rel, book),
        }
    }

    /// The entry of the right-click menu: change the type, then ask where the note goes when its type has a folder.
    pub(crate) fn type_from_menu(&mut self, ctx: &egui::Context, rel: &Path, value: &str) {
        if !self.change_type(rel, value) {
            return;
        }
        let rel = rel.to_path_buf();
        self.register_palette_handler(
            TYPE_SOURCE,
            Arc::new(move |app, flow| match flow.choice(0) {
                None => app.palette.ask(app.move_question()),
                Some(book) => app.move_to_book(&rel, book),
            }),
        );
        let flow = Flow::new(TYPE_SOURCE, "move", self.palette_context(ctx));
        self.run_palette_command(ctx, flow);
    }

    /// Change the type of the open note `rel` to `value`, one undo step (EDIT-461). True when the type has a folder the note is
    /// not in, so the move is to be offered (EDIT-463).
    pub(crate) fn change_type(&mut self, rel: &Path, value: &str) -> bool {
        let Some(text) = self.notes.get(rel).map(|d| d.text.to_string()) else { return false };
        if let Some(why) = self.type_change_off(rel, &text) {
            self.toast(why);
            return false;
        }
        let new = match known::retype(&text, value) {
            Ok(new) => new,
            Err(why) => {
                self.toast(refusal(why));
                return false;
            }
        };
        if new != text && !self.edit_note_text(rel, &text, |_| Some(new.clone())) {
            return false;
        }
        let booked = known::get(value).and_then(|k| k.change.as_ref()).is_some_and(|c| c.folder == Folder::AddressBook);
        booked && !self.in_own_book(rel.parent().unwrap_or(Path::new(""))) && !self.own_books().is_empty()
    }

    fn move_question(&self) -> Step {
        let mut options: Vec<String> = self.own_books().iter().map(|(name, folder)| tr_args("change-type-move-to", &[("name", name.as_str()), ("folder", folder.as_str())])).collect();
        options.push(tr("change-type-stay"));
        Step::Choice { label: tr("change-type-move"), options, header: String::new(), footer: String::new() }
    }

    fn move_to_book(&mut self, rel: &Path, book: usize) {
        let Some((_, folder)) = self.own_books().get(book).cloned() else { return };
        if let Err(why) = self.start_move(rel, Path::new(&folder)) {
            self.toast(why);
        }
    }

    /// The keys of the two entries.
    pub(super) fn note_entry_key(&mut self, ctx: &egui::Context, a: KeyAction) {
        match a {
            KeyAction::NoteTurnIntoNote => self.split_key(ctx),
            KeyAction::NoteGroup => self.start_insert_group(ctx),
            _ => self.type_key(ctx),
        }
    }
}

fn refusal(why: Refused) -> String {
    match why {
        Refused::Damaged => tr("change-type-off-damaged"),
        Refused::Imported => tr("change-type-off-imported"),
    }
}

#[cfg(test)]
mod tests;
