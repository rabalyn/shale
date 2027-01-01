//! Text typed in an open dialog (DATA-033, VAULT-036, VAULT-037, #1509): what a dialog holds that the person would lose when the vault is left or Shale ends.
//!
//! The gate (#1519, DATA-036): [`ShaleApp::open_modal`] is the one way to show a dialog, and it refuses while the open one holds something; `put_back_modal` is the end of `modals()`.
//!
//! [`ShaleApp::open_dialog_text`] says, for the dialog that is open, which of three things it holds ([`DialogText`]). Leaving a vault ([`ShaleApp::leave_ready`], the
//! vault that has loaded in `vault_load_tick`) is refused while a dialog holds `Text` or `Unwritten`; the end of the program puts the `Text` into the recovery folder
//! ([`ShaleApp::keep_dialog_text_at_exit`]); the last net of `drop_vault_state` does the same and says so ([`ShaleApp::keep_dialog_text_when_dropped`]).
//! What is typed in a dialog with a password or token field is never written (`Unwritten`).

use super::keep_texts::Unkept;
use super::{Modal, ShaleApp};
use crate::i18n::tr_args;
use std::path::{Path, PathBuf};

/// What an open dialog holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogText {
    /// Nothing typed that could be lost: a question, a search box, a list, the ways to leave a vault.
    Nothing,
    /// Input the person would lose, which is never written to disk: an account dialog or any dialog with a password or token field, and a dialog whose state is choices.
    Unwritten { dialog: String },
    /// Typed text, with the plain text to keep.
    Text { dialog: String, text: String },
}

impl DialogText {
    /// A dialog with input that is not written.
    pub(crate) fn unwritten(dialog: impl Into<String>) -> DialogText {
        DialogText::Unwritten { dialog: dialog.into() }
    }

    /// A dialog with typed text to keep.
    pub(crate) fn text(dialog: impl Into<String>, text: impl Into<String>) -> DialogText {
        DialogText::Text { dialog: dialog.into(), text: text.into() }
    }

    /// The name of the dialog, when it holds something.
    pub(crate) fn dialog(&self) -> Option<&str> {
        match self {
            DialogText::Nothing => None,
            DialogText::Unwritten { dialog } | DialogText::Text { dialog, .. } => Some(dialog),
        }
    }
}

/// What came of putting the text of the open dialog into the recovery folder.
pub(crate) enum Kept {
    /// the dialog holds nothing to write
    Nothing,
    /// the dialog holds input that is never written: only its name is told
    Unwritten(String),
    Written {
        dialog: String,
        path: PathBuf,
    },
    /// the write failed; the text is not part of this
    Failed {
        dialog: String,
        why: String,
    },
}

/// The file of the recovery folder: which dialog, the day, the vault, then the text unchanged.
fn file_text(dialog: &str, vault: Option<&Path>, text: &str) -> String {
    let vault = vault.map_or_else(|| "no vault was open".to_string(), |v| v.display().to_string());
    format!("The text of the dialog “{dialog}”, which was open when Shale closed.\nDay: {}\nVault: {vault}\n\n{text}", crate::today::today_string())
}

impl ShaleApp {
    /// What the name of a note or folder in the Rename dialog starts as: its name in the vault, else the last part of its path.
    pub(crate) fn rename_start_name(&self, rel: &Path) -> String {
        self.vault.as_ref().and_then(|v| v.file(rel).map(|f| f.display_name())).unwrap_or_else(|| rel.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
    }

    /// What the open dialog holds (#1509). None open, or the dialog is taken out for its frame: nothing.
    pub(crate) fn open_dialog_text(&self) -> DialogText {
        self.modal.as_ref().map_or(DialogText::Nothing, |m| self.dialog_text_of(m))
    }

    /// Which kind each dialog is. A new `Modal` does not compile until it is named here, with its reason.
    fn dialog_text_of(&self, modal: &Modal) -> DialogText {
        match modal {
            // typed text that is nowhere else
            Modal::Capture(w) if w.changed() => DialogText::text(format!("Capture “{}”", w.title), format!("{}\n\n{}{}", w.dest.describe(), w.front, w.text)),
            Modal::Rename { rel, name, .. } if !name.trim().is_empty() && *name != self.rename_start_name(rel) => DialogText::text(format!("Rename {}", crate::vault::rel_to_string(rel)), name.clone()),
            Modal::NewFolder { parent, name } if !name.trim().is_empty() => DialogText::text(format!("New folder in {}", crate::vault::rel_to_string(parent)), name.clone()),
            Modal::NewNoteKept(note) if note.texts() != ("", "") => DialogText::text(crate::i18n::tr("new-note-kept-title"), format!("{}\n\n{}", note.texts().0, note.texts().1)),
            // the pasted text is only in the dialog until it is answered
            Modal::PathPaste(ask) => DialogText::text(crate::i18n::tr("paste-path-title"), ask.pasted()),
            Modal::LiftPaste { text } => DialogText::text("Lift headings?", text.clone()),
            Modal::PaperlessUpload(ask) => ask.typed_details().map_or(DialogText::Nothing, |text| DialogText::text("Paperless upload", text)),
            Modal::Formula(f) if f.tex.trim() != f.place.tex() => DialogText::text("Formula builder", f.tex.clone()),
            Modal::Source(m) => m.source.descriptor().held_in(&*m.state),
            // a question of a command is asked in the palette, and what was answered is only there; the list of commands with its search text, a choice and a folder hold nothing,
            // and while a handler runs the box is shut, so a command that leaves a vault is never blocked by its own answers
            Modal::Palette => self.palette.typed_text().map_or(DialogText::Nothing, |text| DialogText::text("Command palette", text)),
            // input that is never written: the sign-in of a server, and a dialog whose state is choices
            Modal::SyncWizard => DialogText::unwritten("Turn on sync"),
            Modal::Import(_) => DialogText::unwritten("Import"),
            // a window of Shale that is as it opened (its text is what the template made, nothing given or typed): nothing to lose
            Modal::Capture(_) | Modal::Rename { .. } | Modal::NewFolder { .. } | Modal::NewNoteKept(_) | Modal::Formula(_) => DialogText::Nothing,
            // the ways to leave a vault: they must never block it
            Modal::Settings { .. } | Modal::Vaults(_) | Modal::UserGuide(_) | Modal::Picker(_) | Modal::QuickSwitch { .. } => DialogText::Nothing,
            // a search box or a list: what is typed is a query, made again in a second
            Modal::Headings { .. } => DialogText::Nothing,
            // the id of a new label is a suggestion that Shale made; no other free text (the key or label pickers hold a query)
            Modal::Thesis(_) => DialogText::Nothing,
            // choices only, no free text: the kind of document, its fields are picks
            Modal::NewTexDocument(_) | Modal::TexSetup => DialogText::Nothing,
            // the options of an export, with a file name that is chosen again in a moment
            Modal::Export(_) | Modal::ExportDocx(_) => DialogText::Nothing,
            // the pasted files are on the disk, and the question can be asked again by pasting them again
            // questions and reports: a yes or a no, nothing typed
            Modal::ConfirmTrash { .. }
            | Modal::OpenUnlisted { .. }
            | Modal::DataUsage
            | Modal::History
            | Modal::Changes
            | Modal::Conflict(_)
            | Modal::TemplateChanges(_)
            | Modal::CaptureMenu(_)
            | Modal::ImportSummary(_)
            | Modal::PaperlessConsent { .. }
            | Modal::LinkConsent { .. }
            | Modal::AddonConsent(_)
            | Modal::AddonsMove
            | Modal::ConvertCanvas { .. } => DialogText::Nothing,
        }
    }

    /// Put the text of the open dialog into the recovery folder as `open-dialog.txt` (numbered when the name is taken, as every rescue is). It takes no lock, runs no git and asks nothing. An
    /// `Unwritten` dialog is never written.
    pub(super) fn rescue_open_dialog(&self) -> Kept {
        match self.open_dialog_text() {
            DialogText::Nothing => Kept::Nothing,
            DialogText::Unwritten { dialog } => Kept::Unwritten(dialog),
            DialogText::Text { dialog, text } => {
                let body = file_text(&dialog, self.vault.as_ref().map(|v| v.root.as_path()), &text);
                match crate::recovery::rescue(&self.recovery.root, &crate::today::today_string(), Path::new("open-dialog.txt"), body.as_bytes()) {
                    Ok(path) => Kept::Written { dialog, path },
                    Err(e) => Kept::Failed { dialog, why: e.to_string() },
                }
            }
        }
    }

    /// A step of the end of the program (DATA-033): the text of the open dialog goes to the recovery folder (not a second time when the file of an earlier call still holds
    /// exactly these bytes, DATA-037). Stderr names the dialog and where the text went, never the text. What could not be put there is returned.
    pub(crate) fn keep_dialog_text_at_exit(&mut self) -> Vec<Unkept> {
        match self.open_dialog_text() {
            DialogText::Nothing => Vec::new(),
            DialogText::Unwritten { dialog } => {
                eprintln!("shale: the dialog “{dialog}” was open when the program ended; what was typed in it is not kept");
                Vec::new()
            }
            DialogText::Text { dialog, text } => {
                let body = file_text(&dialog, self.vault.as_ref().map(|v| v.root.as_path()), &text);
                let rel = PathBuf::from("open-dialog.txt");
                match self.place_text("dialog", &rel, body.as_bytes()) {
                    Ok(path) => {
                        eprintln!("shale: the text of the dialog “{dialog}” is in the recovery folder: {}", path.display());
                        Vec::new()
                    }
                    Err(why) => {
                        eprintln!("shale: the text of the dialog “{dialog}” could not be put into the recovery folder: {why}");
                        let name = tr_args("keep-name-dialog", &[("dialog", dialog.as_str())]);
                        vec![Unkept::new("dialog", name, why, rel, Some(body.into_bytes()))]
                    }
                }
            }
        }
    }

    /// The last net of `drop_vault_state`: the dialog goes with the vault, so its text is put aside and a message says where (or that it is not kept).
    pub(crate) fn keep_dialog_text_when_dropped(&mut self) {
        let told = match self.rescue_open_dialog() {
            Kept::Nothing => return,
            Kept::Unwritten(dialog) => tr_args("dialog-text-unwritten", &[("dialog", dialog.as_str())]),
            Kept::Written { dialog, path } => {
                let path = path.display().to_string();
                tr_args("dialog-text-kept", &[("dialog", dialog.as_str()), ("path", path.as_str())])
            }
            Kept::Failed { dialog, why } => tr_args("dialog-text-lost", &[("dialog", dialog.as_str()), ("why", why.as_str())]),
        };
        self.toast(told);
    }

    /// Does an open dialog hold something that the vault being left would take with it? Then the message that the vault is not left is told, and this is true.
    pub(crate) fn dialog_holds_leave(&mut self) -> bool {
        self.tell_open_dialog(|dialog| tr_args("dialog-text-leave", &[("dialog", dialog)]))
    }

    /// A vault that has been read waits for the dialog that is open: the message says so (the caller asks for it once per load).
    pub(crate) fn dialog_holds_load(&mut self) -> bool {
        self.tell_open_dialog(|dialog| tr_args("dialog-text-load", &[("dialog", dialog)]))
    }

    /// A request of the person (a click, a command, a file opened) for another dialog: refused with a message that names the open dialog when it holds something (#1519).
    /// True: refused, nothing was changed by the caller yet; a caller that changes state before it opens its dialog asks this first.
    pub(crate) fn refuse_for_dialog(&mut self) -> bool {
        self.tell_open_dialog(|dialog| tr_args("dialog-text-busy", &[("dialog", dialog)]))
    }

    /// Dropped files or a finished read for the Import dialog: refused when another dialog holds something; the message says that nothing was imported and that the files can
    /// be dropped again. An Import dialog that is open takes more items, so it is never in the way of itself.
    pub(crate) fn refuse_import_for_dialog(&mut self) -> bool {
        !matches!(self.modal, Some(Modal::Import(_))) && self.tell_open_dialog(|dialog| tr_args("dialog-text-import", &[("dialog", dialog)]))
    }

    /// A paste that asks a question (headings to lift, files outside the vault): refused when a dialog holds something; the paste is not done, and the message says so.
    pub(crate) fn refuse_paste_for_dialog(&mut self) -> bool {
        self.tell_open_dialog(|dialog| tr_args("dialog-text-paste", &[("dialog", dialog)]))
    }

    /// The reason a capture cannot start now, when a dialog holds something (it is the error of `shale capture` and a toast).
    pub(crate) fn capture_refusal(&self) -> Option<String> {
        let held = self.open_dialog_text();
        held.dialog().map(|dialog| tr_args("dialog-text-capture", &[("dialog", dialog)]))
    }

    /// The one way to show a dialog (#1519): refused, with a message that names the open dialog, when that holds text or input that is not written (see `dialog_text_of`);
    /// else it is shown in place of the open one. No other code writes `ShaleApp::modal` with a dialog (`tests/modal_gate.rs`).
    pub(crate) fn open_modal(&mut self, next: Modal) {
        if !self.refuse_for_dialog() {
            // what is typed behind the key that opens a field waits for the field (KEY-092)
            let field = matches!(next, Modal::Picker(_) | Modal::QuickSwitch { .. } | Modal::Headings { .. } | Modal::Rename { .. } | Modal::NewFolder { .. } | Modal::Capture(_));
            if let Some(ctx) = self.ctx.as_ref().filter(|_| field) {
                crate::typed_ahead::opened(ctx);
            }
            self.modal = Some(next);
        }
    }

    /// A dialog that a paste asks for (headings to lift, files outside the vault): refused with the message that nothing was pasted when a dialog holds something.
    pub(crate) fn open_paste_modal(&mut self, next: Modal) {
        if !self.refuse_paste_for_dialog() {
            self.modal = Some(next);
        }
    }

    /// The box of the palette is shown (again): it is its own dialog, whose handler runs while the box is shut, so this replaces no dialog that holds something: the
    /// callers asked [`ShaleApp::refuse_for_dialog`] before they started a flow of their own.
    pub(crate) fn show_palette_box(&mut self) {
        self.modal = Some(Modal::Palette);
    }

    /// The Import dialog that is open, taken out to add items to it ([`ShaleApp::put_import_dialog`] puts it back).
    pub(crate) fn take_import_dialog(&mut self) -> Option<Box<crate::import::dialog::ImportDialog>> {
        match self.modal.take() {
            Some(Modal::Import(d)) => Some(d),
            other => {
                self.modal = other;
                None
            }
        }
    }

    /// The Import dialog that was taken out, or a new one: it takes the place of a dialog that holds nothing (the caller asked [`ShaleApp::refuse_import_for_dialog`] first).
    pub(crate) fn put_import_dialog(&mut self, d: Box<crate::import::dialog::ImportDialog>) {
        self.modal = Some(Modal::Import(d));
    }

    /// The end of `modals()`, which takes the dialog out for its frame: `modal` stays open when `keep`. When another dialog was shown meanwhile (something asked by itself in
    /// that frame) and the one that was taken out holds something, the one taken out stays and the new one is dropped with the message (#1519). A dialog that closes
    /// itself (`keep` false) and shows its successor, as the Import dialog does for the page of an importer, is no case of this.
    pub(crate) fn put_back_modal(&mut self, modal: Modal, keep: bool) {
        if !keep {
            return;
        }
        if self.modal.is_none() {
            self.modal = Some(modal);
            return;
        }
        let held = self.dialog_text_of(&modal);
        if let Some(dialog) = held.dialog() {
            let told = tr_args("dialog-text-busy", &[("dialog", dialog)]);
            // the box of the palette lives outside `modal`: dropped here, it must not stay open unseen (the next one would show its old question)
            if matches!(self.modal, Some(Modal::Palette)) {
                let ctx = self.ctx.clone().unwrap_or_default();
                self.palette.close(&ctx);
            }
            self.modal = Some(modal);
            self.toast(told);
        }
    }

    /// Tell `say` of the name of the open dialog when it holds something; true when it does.
    fn tell_open_dialog(&mut self, say: impl FnOnce(&str) -> String) -> bool {
        let held = self.open_dialog_text();
        let Some(dialog) = held.dialog() else { return false };
        let told = say(dialog);
        self.toast(told);
        true
    }
}
