//! The command palette in the window (PAL-001 to PAL-015): the key that opens it, the context it is opened with, the
//! table from the name of a source to its handler, and the box as a modal dialog (`Modal::Palette`, KEY-038). What the
//! palette lists, matches and asks is [`crate::palette`], which imports no feature.

use super::{Modal, ShaleApp};
use crate::keys::Action as KeyAction;
use crate::palette::{Context, Flow};
use eframe::egui::{self, Ui};
use std::path::PathBuf;
use std::sync::Arc;

/// What runs the commands of a source (PAL-006): called with the flow of the command, which has the key of the command
/// and the answers of the steps so far. It asks the next step with `app.palette.ask(..)` or finishes.
pub type PaletteHandler = Arc<dyn Fn(&mut ShaleApp, &Flow) + Send + Sync>;

impl ShaleApp {
    /// Register the handler of the commands of `source` (`Run::Source`, PAL-006); a second call replaces the first.
    pub fn register_palette_handler(&mut self, source: &str, handler: PaletteHandler) {
        self.palette_handlers.insert(source.to_string(), handler);
    }

    /// The Global action the keys pressed this frame made, or else the one chosen in the palette, which runs now that its
    /// box is closed: the same code path as its key (PAL-006).
    pub(crate) fn global_key(&mut self, ui: &Ui) -> Option<KeyAction> {
        // while a sequence of the note view waits for its second chord (Ctrl+K Ctrl+0, KEY-077) that chord is not a Global key
        let waiting = ui.input(|i| self.keymap.is_waiting(crate::keys::Scope::NoteView, i.time));
        let pressed = if waiting { None } else { self.poll_beside_list(ui, crate::keys::Scope::Global, false) };
        pressed.or_else(|| self.palette.take_action())
    }

    /// The keys of the palette and of the notifications, which the shortcut dispatcher reads with the Global action.
    pub(crate) fn palette_keys(&mut self, ctx: &egui::Context, action: Option<KeyAction>) {
        self.notify_keys(action);
        // the command palette's way to the actions whose keys `interface_size_tick` takes (CFG-099)
        if let Some(a) = action {
            self.interface_action(ctx, a);
        }
        if action == Some(KeyAction::CommandPalette) {
            self.open_palette(ctx);
        }
        // the capture menu (TPL-030)
        if action == Some(KeyAction::CaptureOpen) && self.modal.is_none() {
            self.capture_open();
        }
        if action == Some(KeyAction::TickTask) {
            self.tick_task_start(ctx);
        }
    }

    /// What the app knows for the commands to be listed (PAL-005).
    pub fn palette_context(&self, ctx: &egui::Context) -> Context {
        let Some(vault) = self.vault.as_ref() else { return Context::default() };
        let tab = self.tabbar.tabs.get(self.tabbar.active);
        let note_open = tab.is_some_and(|t| matches!(t.view, super::View::Note(_)));
        let editor_focused = self.editor_keys_active(ctx);
        let selection = editor_focused && tab.and_then(|t| t.editor.selection_chars(ctx)).is_some_and(|(a, b)| a != b);
        // the selected row of the file list: a folder, or the folder of a file; else the folder of the open note; else the root
        let selected = self.tree.sel.as_ref().map(|s| if vault.folders.contains(s) { s.clone() } else { s.parent().map(PathBuf::from).unwrap_or_default() });
        let folder = selected.or_else(|| self.current_path().map(|p| p.parent().map(PathBuf::from).unwrap_or_default())).unwrap_or_default();
        let event_note = note_open && self.current_path().is_some_and(|p| self.note_event_key(&p).is_some());
        Context { note_open, editor_focused, selection, event_note, folder: Some(folder), new_diagram: self.side.new_diagram }
    }

    /// The vault the folders of a step come from and the folders it leaves out: the add-ons folder (PAL-013).
    fn palette_vault(&self) -> (Option<PathBuf>, Vec<PathBuf>) {
        let root = self.vault.as_ref().map(|v| v.root.clone());
        let skip = crate::addons::path::check_addons_name(&self.vdata.settings.addons_folder).ok().map(|p| p.as_path().to_path_buf()).into_iter().collect();
        (root, skip)
    }

    /// Open the box on the list of commands (Ctrl+Shift+P, PAL-001).
    pub fn open_palette(&mut self, ctx: &egui::Context) {
        // another dialog that holds something stays: the palette is not opened over it (#1519); the box that is open is not opened again
        if !matches!(self.modal, Some(Modal::Palette)) && self.refuse_for_dialog() {
            return;
        }
        // what is typed behind the key waits for the box (KEY-092); an open box has the keyboard already
        if !matches!(self.modal, Some(Modal::Palette)) {
            crate::typed_ahead::opened(ctx);
        }
        self.register_palette_builtins();
        let context = self.palette_context(ctx);
        let (root, skip) = self.palette_vault();
        self.palette.open_box(ctx, context, root.as_deref(), skip);
        self.show_palette_box();
    }

    /// Run the handler of the source of `flow` (PAL-006): a command was chosen (no answers) or a step was answered. A
    /// source without a handler (an add-on that is gone) does nothing and says so. The handler may ask the next step: the
    /// box then shows it; else the box is closed and the flow is over (PAL-014). Called with a new `Flow` while the box is
    /// not open, it starts that flow: a key of the app that is a flow (Ctrl+N, PAL-020) does it with
    /// `Flow::new(source, key, self.palette_context(ctx))`.
    pub(crate) fn run_palette_command(&mut self, ctx: &egui::Context, flow: Flow) {
        // a flow that starts by itself (a capture handed in, a template by a rule, a link question) does not replace a dialog that holds something, nor the question
        // the box asks now (#1519). The answers of the box come by `palette_dialog`, which runs the flow itself.
        if self.refuse_for_dialog() {
            return;
        }
        self.run_palette_flow(ctx, flow);
    }

    /// The handler of `flow` runs: [`Self::run_palette_command`] without the question of a dialog that is open, for the answers of the box itself.
    fn run_palette_flow(&mut self, ctx: &egui::Context, flow: Flow) {
        if self.palette.flow.is_none() {
            let (root, skip) = self.palette_vault();
            self.palette.start(ctx, root.as_deref(), skip);
        }
        let Some(handler) = self.palette_handlers.get(&flow.source).cloned() else {
            self.palette.close(ctx);
            self.toast(format!("Nothing runs the command “{}:{}” (“{}” is not there)", flow.source, flow.key, flow.source));
            return;
        };
        self.palette.begin(flow.clone());
        handler(self, &flow);
        self.palette.finish_call(ctx);
        if self.palette.is_open() {
            if !matches!(self.modal, Some(Modal::Palette)) {
                crate::typed_ahead::opened(ctx);
            }
            self.show_palette_box();
        }
    }

    /// The box as a modal dialog: draws it and runs what was chosen. Called by `modals` while `Modal::Palette` is open.
    pub(crate) fn palette_dialog(&mut self, ui: &Ui) {
        if !matches!(self.modal, Some(Modal::Palette)) {
            return;
        }
        let ctx = ui.ctx().clone();
        self.refresh_event_step();
        if let Some(flow) = crate::palette::ui::show(&ctx, &mut self.palette, &self.keymap, crate::link_assist::Setup::of(self.vault.as_ref(), &self.cfg, &self.vdata.settings)) {
            self.run_palette_flow(&ctx, flow);
        }
        if !self.palette.is_open() {
            // the flow is over, answered or cancelled: the template's questions go with it (TPL-004)
            self.palette_handlers.remove(super::templates::SOURCE);
            self.palette_handlers.remove(super::tick_task::SOURCE);
            self.palette_handlers.remove(super::person_link::SOURCE);
            self.palette_handlers.remove(super::template_merge::SOURCE);
            self.palette_handlers.remove(super::template_event_people::SOURCE);
            self.palette_handlers.remove(super::note_entry_menu::SPLIT_SOURCE);
            self.palette_handlers.remove(super::note_entry_menu::TYPE_SOURCE);
        }
        if !self.palette.is_open() && matches!(self.modal, Some(Modal::Palette)) {
            self.modal = None;
            // a Global action chosen runs in the next frame, with the box gone
            ctx.request_repaint();
        }
    }
}
