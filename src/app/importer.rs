//! The importers in the window (EXT-144, EXT-145, EXT-147): the Import dialog lists the importers of the installed add-ons by the text of
//! their manifests, and one of them opens the dialog of the importer (`importers::dialog`), which is registered once as a dialog of a
//! source (`modal_sources`, EXT-047). The source is chosen with the host's file picker; the run goes on in the busy list and the vault is
//! scanned again when it ends. No add-on is named here: the importer is data.

use super::{Action, Modal, ShaleApp};
use crate::file_picker::Request;
use crate::importers::catalog;
use crate::importers::dialog::{Act, ImportDialog};
use crate::modal_sources::{self, ModalDesc, ModalSource};
use crate::registry::Key;
use eframe::egui::Context;
use std::any::Any;

/// The source the person picked with the file picker.
const PICK: &str = "importer-source";

/// The state of the open dialog: the dialog, and the hold on the vault's files while a run writes into them (the sync waits).
struct Open {
    dialog: ImportDialog,
    tree: Option<crate::git::TreeGuard>,
}

/// The dialog of every importer, registered once under the key `importers/import`.
fn source() -> Option<ModalSource> {
    let key = Key::new("importers", "import").ok()?;
    ModalSource::of_key(&key).or_else(|| modal_sources::register_live(ModalDesc { key, draw, secret_input: false }, |a, b| a.key == b.key).ok())
}

/// Draws the dialog and does what it asks for; false closes it.
fn draw(app: &mut ShaleApp, ctx: &Context, state: &mut dyn Any) -> bool {
    let Some(open) = state.downcast_mut::<Open>() else { return true };
    // the file the person picked is the source
    if let Some(picked) = app.pick.take(PICK) {
        if let Some(path) = picked.paths.first() {
            open.dialog.source = path.to_string_lossy().into_owned();
        }
    }
    if open.dialog.poll() {
        open.tree = None;
        // the notes and files the import made are in the vault: look at it again
        app.rescan();
    }
    let mut act = None;
    let title = open.dialog.importer.menu_label().to_string();
    let resp = crate::dialog::Dialog::new("importer", title).width(600.0).show(ctx, |ui| act = crate::importers::dialog::show(ui, &mut open.dialog));
    match act {
        Some(Act::ChooseFolder) => app.pick.ask(PICK, Request::folder("Choose the folder to import").button("Choose")),
        Some(Act::ChooseFile) => app.pick.ask(PICK, Request::file("Choose the archive to import").button("Choose")),
        Some(Act::Start) => start(app, ctx, open),
        Some(Act::Cancel) => open.dialog.cancel(),
        Some(Act::OpenReport(rel)) => app.actions.push(Action::Open { rel, new_tab: true }),
        Some(Act::Close) => return false,
        None => {}
    }
    !resp.should_close()
}

/// Start the run: unsaved edits are saved and the sync is held off while the import writes (as for any import).
fn start(app: &mut ShaleApp, ctx: &Context, open: &mut Open) {
    let Some(root) = app.vault.as_ref().map(|v| v.root.clone()) else {
        open.dialog.error = Some("Open a vault first: the notes go into a new folder of it.".into());
        return;
    };
    let Some(tree) = app.hold_sync_tree() else {
        open.dialog.error = Some("The sync is still changing files in the vault; try again in a moment.".into());
        return;
    };
    app.flush_dirty();
    let ctx = ctx.clone();
    match open.dialog.start(root, &app.busy, crate::importers::start::System::real, move || ctx.request_repaint()) {
        Ok(()) => open.tree = Some(tree),
        Err(e) => open.dialog.error = Some(e),
    }
}

/// The dialog of an importer, when `modal` is one (for the tests of the window).
#[cfg(all(test, target_os = "linux"))]
pub(super) fn open_dialog_of(modal: &Modal) -> Option<&ImportDialog> {
    match modal {
        Modal::Source(m) => m.state.downcast_ref::<Open>().map(|o| &o.dialog),
        _ => None,
    }
}

impl ShaleApp {
    /// The importers of the installed add-ons as (key, the text of the menu entry, why it is off): what the Import dialog lists (EXT-144). An
    /// importer of an add-on that is switched off is listed with the reason and does not open.
    pub(crate) fn importer_entries(&self) -> Vec<(String, String, Option<String>)> {
        catalog::list(self.addons_app.installer(), &self.cfg.enabled_addons).iter().map(|i| (i.key(), i.menu_label().to_string(), i.off_reason())).collect()
    }

    /// Open the dialog of the importer `key`; false when there is none of that name or no vault is open.
    pub(crate) fn open_importer(&mut self, key: &str) -> bool {
        let (Some(root), Some(source)) = (self.vault.as_ref().map(|v| v.root.clone()), source()) else { return false };
        let Ok(importer) = catalog::find(&catalog::list(self.addons_app.installer(), &self.cfg.enabled_addons), key) else { return false };
        if let Some(why) = importer.off_reason() {
            self.toast(why);
            return true;
        }
        let today = crate::time::civil_from_days(crate::time::today());
        let media = crate::vault::rel_to_string(&crate::media::MediaFolder::load(&root).rel_dir(today));
        self.modal = Some(Modal::of_source(source, Open { dialog: ImportDialog::new(importer, format!("“{media}”")), tree: None }));
        true
    }
}
