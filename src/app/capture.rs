//! Capture in the window (TPL-030 to TPL-037): the one-key menu, the questions (the core's `Flow`, asked as palette steps), the capture window,
//! the writing into the target note through the window's way of writing a note, the way back to where the person was, and the
//! `shale capture` verb that the running window answers. The engine is the feature folder `templates/capture`.

use super::{Modal, ShaleApp, View};
use crate::actions::remote::Call;
use crate::actions::{Failure, Outcome};
use crate::cli::exit::Exit;
use crate::i18n::tr_args;
use crate::link_assist::Setup;
use crate::templates::capture::target::{self, Target as Goal};
use crate::templates::capture::{self, Back, Dest, Keys, Menu, MenuStep, Spot, Window};
use crate::templates::merge::{self, Decision, Plan};
use crate::templates::{self as tpl, Flow, Mode, Target, Template};
use crate::vault::FileKind;
use eframe::egui;
use std::path::{Path, PathBuf};

/// Where the text went in a note that is open: the note, and the char index and the number of chars of what was inserted.
type Moved = Option<(PathBuf, usize, usize)>;

/// `text` with the properties of the merge `props` written into its front matter (none: as it is), and by how many bytes that moved
/// what is below the front matter (TPL-092).
fn with_props(text: String, props: Option<&(Plan, Vec<Decision>)>) -> (String, isize) {
    let Some((plan, decisions)) = props else { return (text, 0) };
    let merged = merge::apply(&text, plan, decisions);
    let shift = merge::front_len(&merged) as isize - merge::front_len(&text) as isize;
    (merged, shift)
}

/// What the window says when the target note was there when it opened and is gone now (TPL-098).
fn note_gone(shown: &str) -> String {
    format!("“{shown}” is no longer there (it was moved or deleted), so nothing was written and no note was made. Your text is still in this window")
}

impl ShaleApp {
    /// The keys of the capture templates of the open vault (TPL-031).
    fn capture_keys(&self) -> Keys {
        match self.vault.as_ref() {
            Some(v) => Keys::build(&capture::templates(&v.root, &tpl::shipped())),
            None => Keys::default(),
        }
    }

    /// The action "Capture" (`capture.open`, TPL-030): the one-key menu.
    pub(crate) fn capture_open(&mut self) {
        if self.vault.is_none() || self.modal.is_some() {
            return;
        }
        let keys = self.capture_keys();
        if keys.is_empty() {
            let problems = !keys.problems.is_empty();
            let told =
                if keys.problems.is_empty() { "No capture templates yet: a template with kind: capture and a key: is one".to_string() } else { format!("{} capture template key(s) clash: see the template problems", keys.problems.len()) };
            match problems {
                true => self.toast_setting(told, "templates.problems"),
                false => self.toast(told),
            }
            return;
        }
        let blocked = self.insert_note().err();
        self.open_modal(Modal::CaptureMenu(Box::new(Menu::new(keys, blocked))));
    }

    /// The menu, one frame; false: close it.
    pub(crate) fn capture_menu_dialog(&mut self, ctx: &egui::Context, m: &mut Menu) -> bool {
        match m.show(ctx) {
            MenuStep::Open => true,
            MenuStep::Close => {
                self.focus_editor_if_note();
                false
            }
            MenuStep::Pick(id) => {
                if let Err(why) = self.capture_start_id(&id, None) {
                    self.toast(why);
                }
                false
            }
        }
    }

    /// The text selected in the open note, for `{{selection}}`.
    fn capture_selection(&self) -> String {
        let Some(tab) = self.tabbar.tabs.get(self.tabbar.active).filter(|t| !t.reading) else { return String::new() };
        let View::Note(rel) = &tab.view else { return String::new() };
        let (Some(doc), Some(ctx)) = (self.notes.get(rel), &self.ctx) else { return String::new() };
        doc.text.get(tab.editor.selection_bytes(ctx, &doc.text)).unwrap_or_default().to_string()
    }

    /// Where the person is now (TPL-035).
    fn capture_here(&self) -> Back {
        let tab = self.tabbar.tabs.get(self.tabbar.active);
        Back { pane: self.panes.focused, tab: self.tabbar.active, note: tab.and_then(|t| t.view.path().map(Path::to_path_buf)), cursor: tab.filter(|t| matches!(t.view, View::Note(_)) && !t.reading).and_then(|t| t.place.cursor) }
    }

    /// Start the capture of the template `id`; `text` is its `{{selection}}` (none: the selection of the open note).
    fn capture_start_id(&mut self, id: &str, text: Option<String>) -> Result<(), String> {
        let root = self.vault.as_ref().ok_or("No vault is open")?.root.clone();
        let template = tpl::resolve(&root, &tpl::shipped(), id)?;
        if !template.is_drop_in() {
            return self.capture_start(template, text);
        }
        // a drop-in goes into the open note, without the capture window (TPL-103)
        if let Some(why) = self.capture_refusal() {
            return Err(why);
        }
        let note = self.insert_note()?;
        self.start_insert(template, &note, text)
    }

    fn capture_start(&mut self, template: Template, text: Option<String>) -> Result<(), String> {
        // a capture handed in from outside (`shale capture`) does not replace a dialog that holds something: it is refused before anything is recorded (#1519)
        if let Some(why) = self.capture_refusal() {
            return Err(why);
        }
        let goal = target::parse(&template).map_err(|why| format!("The capture template “{}” cannot be used: {why}", template.name))?;
        // the capture belongs to this vault: moves are recorded from now on, and the answers never go into another vault (TPL-098)
        let root = self.vault.as_ref().ok_or("No vault is open")?.root.clone();
        self.capture_follow.begin(root);
        let new_note_in = (goal == Goal::NewNote).then(|| template.folder.as_deref().map(PathBuf::from).unwrap_or_default());
        let mode = if new_note_in.is_some() { Mode::NewNote } else { Mode::Capture };
        let handed = text.clone();
        let selection = text.unwrap_or_else(|| self.capture_selection());
        let note = self.current_path();
        let ctx = self.template_context(&template, mode, selection, note.as_deref());
        // the folder rule is not applied: a capture makes its note from its own template (TPL-042)
        self.start_template(Flow::new(template, Target::Capture { new_note_in }, ctx).handed_in(handed.as_deref()));
        Ok(())
    }

    /// The questions are answered: the capture window shows the text (TPL-035).
    pub(super) fn capture_prompted(&mut self, flow: Flow) {
        if !self.vault.as_ref().is_some_and(|v| self.capture_follow.is_for(&v.root)) {
            self.capture_follow.end();
            return self.toast("The vault was changed while the capture was asked, so it was dropped and nothing was written");
        }
        // the target is looked up now: the moves that the window follows are those after this point
        self.capture_follow.restart();
        let back = self.capture_here();
        let made = flow.expand();
        let given = flow.gave_text();
        // a text handed in to a template that asks nothing itself: while the keys below are asked it is only in that box (#1509)
        let handed = (given && self.palette.flow.is_none()).then(|| flow.ctx.selection.clone());
        let goal = match target::parse(&flow.template) {
            Ok(g) => g,
            Err(why) => {
                let text = format!("The capture template “{}” cannot be used: {why}", flow.template.name);
                let mut message = crate::messages::Message::new(text);
                if let Some(rel) = self.vault.as_ref().and_then(|v| crate::templates::own_file(&v.root, &flow.template.id)) {
                    message = message.open(crate::messages::Target::Note(rel));
                }
                return self.say(message);
            }
        };
        let dest = match (goal, &flow.target) {
            (Goal::NewNote, Target::Capture { new_note_in }) => Dest::NewNote { folder: new_note_in.clone().unwrap_or_default(), name: made.file_name.clone(), prefix: !flow.template.own_filename },
            (Goal::Heading { file, heading, prepend }, _) => {
                let path: Vec<String> = target::path_parts(&heading).into_iter().map(|p| target::one_line(&flow.pattern(p))).filter(|p| !p.is_empty()).collect();
                let rel = self.capture_note(&flow.pattern(&file), flow.template.folder.as_deref());
                Dest::Note { existed: self.capture_exists(&rel), rel, spot: Spot::Heading { path, prepend } }
            }
            (Goal::Journal { file, date_heading }, _) => {
                let heading = target::one_line(&flow.pattern(&format!("{{{{date:{date_heading}}}}}")));
                let rel = self.capture_note(&flow.pattern(&file), flow.template.folder.as_deref());
                Dest::Note { existed: self.capture_exists(&rel), rel, spot: Spot::Journal { heading } }
            }
            (Goal::NewNote, _) => return,
        };
        let name = flow.template.name.clone();
        let Dest::Note { rel, .. } = &dest else {
            // a new note: the window shows only the body, the front matter is kept aside and written in front of it unchanged (TPL-093)
            let (front, body) = merge::split(&made.text);
            let (front, body, cursor) = (front.to_string(), body.to_string(), made.cursor.saturating_sub(front.len()));
            return self.capture_window(name, dest, (body, cursor, given), None, front, back);
        };
        // a capture into a note merges the template's properties into the note's; the window shows only the body (TPL-092)
        let (front, body) = merge::split(&made.text);
        if front.is_empty() {
            return self.capture_window(name, dest, (made.text, made.cursor, given), None, String::new(), back);
        }
        let note = self.capture_target_text(rel);
        let plan = merge::plan(&note, front, &self.merge_owned()).held_lists_are_same();
        let (body, cursor) = (body.to_string(), made.cursor.saturating_sub(front.len()));
        let title = tr_args("tpl-merge-title-capture", &[("template", name.as_str())]);
        let (questions, summary) = (plan.questions(), plan.summary());
        self.ask_differing_keys(title, questions, summary, Box::new(move |app, decisions| app.capture_window(name, dest, (body, cursor, given), Some((plan, decisions)), String::new(), back)));
        if let Some(text) = handed.filter(|_| self.palette.is_open()) {
            self.palette.carry(text);
        }
    }

    /// The text of the target note as it is now: the buffer of an open note, else the file; empty for a note that is not there yet.
    fn capture_target_text(&self, rel: &Path) -> String {
        if let Some(doc) = self.notes.get(rel) {
            return doc.text.to_string();
        }
        let abs = self.vault.as_ref().map(|v| v.abs(rel));
        abs.and_then(|a| crate::vault::read_note_file(&a).ok()).map(|(text, _)| text).unwrap_or_default()
    }

    /// Was the note `rel` there: in a buffer, in the index or on disk (TPL-098)?
    fn capture_exists(&self, rel: &Path) -> bool {
        self.notes.contains_key(rel) || self.vault.as_ref().is_some_and(|v| v.file(rel).is_some() || v.abs(rel).exists())
    }

    /// Open the capture window with `text` and its cursor at the byte of the triple `body` (text, cursor, and whether the text was given by the answers or handed in, #1509), the merge of the properties that Done writes with it, the
    /// `front` matter of a new note, which the window does not show and Done writes in front of the text (TPL-093), and the way `back`
    /// (both taken when the questions were answered; the window follows the moves after that, TPL-098).
    fn capture_window(&mut self, name: String, dest: Dest, body: (String, usize, bool), props: Option<(Plan, Vec<Decision>)>, front: String, back: Back) {
        let (text, cursor, given) = body;
        let at = crate::markdown::byte_to_char(&text, cursor);
        let mut window = Window::new(name, dest, text, at, back);
        window.props = props;
        window.front = front;
        window.set_given(given);
        self.open_modal(Modal::Capture(Box::new(window)));
    }

    /// The note an expanded `file` pattern names: the one of the vault when it is there (by name or by path), else where it is made.
    fn capture_note(&self, expanded: &str, folder: Option<&str>) -> PathBuf {
        let name = target::note_name(expanded);
        let found = self.vault.as_ref().and_then(|v| v.resolve(&name.link(), None).filter(|rel| v.file(rel).is_some_and(|f| f.kind == FileKind::Note)));
        found.unwrap_or_else(|| name.new_rel(folder))
    }

    /// The capture window, one frame; false: close it. Done writes and goes back; Cancel goes back and writes nothing (TPL-035).
    pub(crate) fn capture_dialog(&mut self, ctx: &egui::Context, w: &mut Window) -> bool {
        // a move since the last frame: the window shows and writes to the new place (TPL-098)
        w.follow(self.capture_follow.moves());
        let keep = match w.show(ctx, Setup::of(self.vault.as_ref(), &self.cfg, &self.vdata.settings)) {
            crate::templates::capture::Outcome::Open => true,
            crate::templates::capture::Outcome::Cancel => {
                self.capture_return(&w.back, None);
                false
            }
            crate::templates::capture::Outcome::Done => match self.capture_write(w) {
                Ok(moved) => {
                    self.capture_return(&w.back, moved);
                    false
                }
                Err(why) => {
                    w.error = Some(why);
                    true
                }
            },
        };
        if !keep {
            self.capture_follow.end();
        }
        keep
    }

    /// Before the write: a move of the source folders that ended and is not followed yet is taken in (it gives the paths its moves recorded), then the
    /// window follows every move it has not seen (TPL-098). The lock is let go again: the writes take it themselves.
    fn capture_settle(&mut self, w: &mut Window) -> Result<(), String> {
        let held = self.hold_sync_tree_following().ok_or("The sync is still changing files in the vault; try again in a moment")?;
        drop(held);
        w.follow(self.capture_follow.moves());
        Ok(())
    }

    /// Write the text of the window to its target (TPL-036). An error is why nothing was written: the window stays and keeps the text.
    fn capture_write(&mut self, w: &mut Window) -> Result<Moved, String> {
        if w.text.trim().is_empty() {
            self.toast("Nothing to capture");
            return Ok(None);
        }
        self.capture_settle(w)?;
        match &w.dest {
            Dest::NewNote { folder, name, prefix } => {
                let rel = self.make_note_as(folder, name, Some(&format!("{}{}", w.front, w.text)), *prefix).ok_or("The note could not be made")?;
                self.say(crate::messages::Message::new(format!("Captured into the new note “{}”", crate::vault::rel_to_string(&rel))).open(crate::messages::Target::Note(rel)));
                Ok(None)
            }
            Dest::Note { rel, spot, existed } => self.capture_into(rel, spot, *existed, &w.text, w.props.as_ref()),
        }
    }

    /// The text into the note `rel` at `spot`: a note that is open gets it in its buffer as one undo step; one that is not open is
    /// read again, edited and written atomically, and the index is told. A note that was not there when the window opened (`existed` false) is made;
    /// one that was there and is gone now is not made again: it is an error that says so, and the text stays in the window (TPL-098).
    /// The merge `props` of the template's properties is done in the same change as the text (TPL-092).
    fn capture_into(&mut self, rel: &Path, spot: &Spot, existed: bool, text: &str, props: Option<&(Plan, Vec<Decision>)>) -> Result<Moved, String> {
        let shown = crate::vault::rel_to_string(rel);
        let mut moved: Moved = None;
        let mut edit = |t: &str| {
            let p = capture::insert(Some(t), spot, text);
            let (at, added) = (p.at, p.added);
            let (merged, shift) = with_props(p.text, props);
            let at = at.saturating_add_signed(shift);
            moved = Some((rel.to_path_buf(), crate::markdown::byte_to_char(&merged, at), merged[at..at + added].chars().count()));
            Some(merged)
        };
        let open = self.notes.get(rel).map(|d| (d.unreadable.is_some(), d.text.clone()));
        match open {
            Some((true, _)) => return Err(format!("“{shown}” could not be read, so it is not changed")),
            Some((false, current)) => {
                // the buffer is there but the file is gone: saving it would make the note again
                let abs = self.vault.as_ref().ok_or("No vault is open")?.abs(rel);
                if existed && matches!(std::fs::metadata(&abs), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
                    return Err(note_gone(&shown));
                }
                self.try_edit_note_text(rel, &current, &mut edit)?;
                // the edit did not run: the note changed or could not be edited, so nothing was captured
                if moved.is_none() {
                    return Err(format!("“{shown}” changed meanwhile, so nothing was captured; try again"));
                }
            }
            None => {
                let abs = self.vault.as_ref().ok_or("No vault is open")?.abs(rel);
                let tree = self.hold_sync_tree().ok_or("The sync is still changing files in the vault; try again in a moment")?;
                match crate::fsutil::read_to_string(&abs) {
                    Ok(_) => {
                        let v = self.vault.as_mut().ok_or("No vault is open")?;
                        v.edit_note(&tree, rel, edit).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { note_gone(&shown) } else { format!("Could not change “{shown}”: {e}") })?;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound && existed => return Err(note_gone(&shown)),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        let planned = with_props(capture::insert(None, spot, text).text, props).0;
                        let v = self.vault.as_mut().ok_or("No vault is open")?;
                        v.create_file(&tree, rel, &planned).map_err(|e| format!("Could not make “{shown}”: {e}"))?;
                    }
                    Err(e) => return Err(format!("“{shown}” could not be read: {e}")),
                }
            }
        }
        self.say(crate::messages::Message::new(format!("Captured into “{shown}”")).open(crate::messages::Target::Note(rel.to_path_buf())));
        Ok(moved)
    }

    /// Back to where the person was when the capture started (TPL-035): the pane, the tab, and the cursor, which stays at its
    /// place in the text when the capture was added before it.
    pub(crate) fn capture_return(&mut self, back: &Back, moved: Moved) {
        let mut changed_view = false;
        if self.panes.focused != back.pane && back.pane < self.panes.len() {
            self.focus_pane(back.pane);
            changed_view = true;
        }
        if self.tabbar.active != back.tab && self.tabbar.tabs.get(back.tab).is_some_and(|t| t.view.path() == back.note.as_deref()) {
            self.tabbar.active = back.tab;
            changed_view = true;
        }
        if let (Some((cursor, _)), Some(note)) = (back.cursor, &back.note) {
            let shift = moved.filter(|(rel, at, _)| rel == note && *at < cursor).map_or(0, |(_, _, n)| n);
            if shift > 0 || changed_view {
                if let Some(tab) = self.tabbar.tabs.get_mut(self.tabbar.active).filter(|t| t.view.path() == Some(note.as_path())) {
                    tab.editor.pending_cursor = Some(cursor + shift);
                }
            }
        }
        self.focus_editor_if_note();
    }

    /// `shale capture <key> [text]` and `shale capture --list` (TPL-037, TPL-038): the window's answer, at once; the capture itself goes on in
    /// the window, which comes to the front.
    pub(crate) fn remote_capture(&mut self, call: Call) {
        let args = call.request.args.clone();
        let list = call.request.opts.iter().any(|(k, _)| k == "list");
        if self.vault.is_none() {
            return call.done(Err(Failure::failed("no vault is open in Shale, so there is nothing to capture into")));
        }
        let keys = self.capture_keys();
        if list {
            let rows = keys.listing();
            let text = rows.iter().map(|(k, n)| format!("{k}\t{n}")).collect::<Vec<_>>().join("\n");
            let data = serde_json::json!({ "keys": rows.iter().map(|(k, n)| serde_json::json!({ "key": k, "name": n })).collect::<Vec<_>>() });
            return call.done(Ok(Outcome::new(text, data)));
        }
        let Some(key) = args.first() else { return call.done(Err(Failure::usage("capture needs <key> (or --list)"))) };
        let Some(item) = keys.item(key).cloned() else {
            return call.done(Err(Failure::usage(format!("no capture template has the key “{key}”; the keys are {}", keys.listing().into_iter().map(|(k, _)| k).collect::<Vec<_>>().join(", ")))));
        };
        if self.modal.is_some() {
            return call.done(Err(Failure::new(Exit::Busy, "Shale has a dialog open: close it first")));
        }
        let text = (args.len() > 1).then(|| args[1..].join(" "));
        if let Err(why) = self.capture_start_id(&item.id, text) {
            return call.done(Err(Failure::failed(why)));
        }
        if let Some(c) = &self.ctx {
            c.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            c.send_viewport_cmd(egui::ViewportCommand::Focus);
            c.request_repaint();
        }
        let said = if item.drop_in { format!("“{}” goes into the open note", item.name) } else { format!("capture “{}” is open in Shale", item.name) };
        call.done(Ok(Outcome::new(said, serde_json::json!({ "key": item.key, "template": item.id }))));
    }
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
