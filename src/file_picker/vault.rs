//! The picker for a folder of the vault (PICK-012 to PICK-015, #1199): the folders of the open vault only, with the keyboard and the mouse,
//! never above the vault's root. A part of the window with a text field that holds a vault folder asks with [`choose_button`] (the **Choose…**
//! button of a settings row or of the folder lists of the publishing rules) and takes the answer, a vault path with `/`, on a later frame.
//! The [`VaultHost`] (held by the file picker's [`super::Host`]) shows the dialog (`vault_ui.rs`) for one ask at a time. The system's folder
//! dialog is behind a button of the dialog and goes through the ordinary host of PICK-002; what it answers is only taken when it is inside the vault.

use super::{Hub, Request};
use crate::known_vaults::canonical;
use eframe::egui::{self, Context, Ui};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The key under which the system's dialog is asked of the ordinary host.
const SYSTEM_KEY: &str = "vault-folder-system";

/// How many folders PageUp and PageDown move.
pub(super) const PAGE: isize = 8;

/// The folders of the vault folder `rel` (below `root`): not the hidden ones (so not `.shale` or `.trash`), and no link, which could lead out of the
/// vault; sorted without regard to case.
pub fn subfolders(root: &Path, rel: &Path) -> Vec<String> {
    let mut out: Vec<String> =
        std::fs::read_dir(root.join(rel)).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
    out.sort_by_key(|n| n.to_lowercase());
    out
}

/// The folder a typed vault path names, below the root, as far as it is there (a part that is not there, hidden or `..` ends it).
pub fn start_rel(root: &Path, typed: &str) -> PathBuf {
    let mut rel = PathBuf::new();
    for part in typed.split(['/', '\\']).map(str::trim).filter(|p| !p.is_empty() && *p != ".") {
        if !subfolders(root, &rel).iter().any(|n| n == part) {
            break;
        }
        rel.push(part);
    }
    rel
}

/// The vault path (`/` between the parts, empty for the whole vault) of `picked`, which the system's dialog or the own picker answered: it must be
/// inside the vault (both sides canonical, so links and `\\?\` do not matter) and not hidden. Else why not.
pub fn inside(root: &Path, picked: &Path) -> Result<String, String> {
    let (root, picked) = (canonical(root), canonical(picked));
    let Ok(rel) = picked.strip_prefix(&root) else {
        return Err(format!("{} is outside the vault. Choose a folder of the vault.", picked.display()));
    };
    if rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
        return Err("A hidden folder of the vault cannot be chosen.".into());
    }
    Ok(crate::vault::rel_to_string(rel))
}

/// What the dialog did in a frame.
pub enum Step {
    Keep,
    Cancel,
    /// the vault path that was chosen; empty is the whole vault
    Done(String),
    /// the button for the system's dialog was pressed
    System,
}

/// A move of the selection.
#[derive(Clone, Copy)]
pub(super) enum Move {
    By(isize),
    First,
    Last,
}

/// The dialog's state: where it is, what it lists and what is selected.
pub struct VaultPicker {
    pub(super) root: PathBuf,
    /// the shown folder, below the root
    pub(super) rel: PathBuf,
    /// the folders of the shown folder
    pub(super) folders: Vec<String>,
    /// what is typed to narrow the folders
    pub(super) filter: String,
    pub(crate) selected: Option<String>,
    /// the whole vault can be chosen
    pub(super) whole: bool,
    pub(super) error: Option<String>,
    /// the filter field is to get the keyboard
    pub(super) focus: bool,
    /// the selection is to be scrolled into view
    pub(super) reveal: bool,
}

impl VaultPicker {
    /// Open at the typed vault folder when it is there, else at the root.
    pub fn open(root: PathBuf, typed: &str, whole: bool) -> VaultPicker {
        let rel = start_rel(&root, typed);
        let folders = subfolders(&root, &rel);
        VaultPicker { root, rel, folders, filter: String::new(), selected: None, whole, error: None, focus: true, reveal: false }
    }

    /// Show the folder `rel`: nothing is typed or selected.
    pub(super) fn go(&mut self, rel: PathBuf) {
        self.folders = subfolders(&self.root, &rel);
        self.rel = rel;
        self.filter.clear();
        self.selected = None;
        self.error = None;
        self.focus = true;
    }

    /// Into the folder `name` of the shown ones.
    pub(super) fn enter(&mut self, name: &str) {
        if self.folders.iter().any(|n| n == name) {
            self.go(self.rel.join(name));
        }
    }

    /// Out to the folder around, which is then the selected one; the root has none.
    pub(super) fn up(&mut self) {
        let Some(name) = self.rel.file_name().map(|n| n.to_string_lossy().into_owned()) else { return };
        let parent = self.rel.parent().map(Path::to_path_buf).unwrap_or_default();
        self.go(parent);
        self.selected = Some(name);
        self.reveal = true;
    }

    /// To the folder of the first `depth` parts of the shown one (0 is the root).
    pub(super) fn crumb(&mut self, depth: usize) {
        let rel: PathBuf = self.rel.components().take(depth).collect();
        self.go(rel);
    }

    /// The folders that the filter leaves.
    pub(super) fn shown(&self) -> Vec<String> {
        let f = self.filter.trim().to_lowercase();
        self.folders.iter().filter(|n| f.is_empty() || n.to_lowercase().contains(&f)).cloned().collect()
    }

    /// Move the selection among the shown folders; with none selected a step down takes the first and a step up the last.
    pub(super) fn step(&mut self, by: Move) {
        let shown = self.shown();
        let Some(last) = shown.len().checked_sub(1) else { return };
        let at = self.selected.as_ref().and_then(|s| shown.iter().position(|n| n == s));
        let to = match (by, at) {
            (Move::First, _) => 0,
            (Move::Last, _) => last,
            (Move::By(d), None) => {
                if d > 0 {
                    0
                } else {
                    last
                }
            }
            (Move::By(d), Some(i)) => (i as isize + d).clamp(0, last as isize) as usize,
        };
        self.selected = Some(shown[to].clone());
        self.reveal = true;
        self.error = None;
    }

    /// The filter changed: a selection that is hidden now gives way to the first folder that is shown.
    pub(super) fn filter_changed(&mut self) {
        let shown = self.shown();
        if !self.selected.as_ref().is_some_and(|s| shown.contains(s)) {
            self.selected = shown.first().cloned();
        }
        self.reveal = true;
        self.error = None;
    }

    /// What the button chooses: the selected folder, or the shown one when none is selected.
    pub(super) fn target(&self) -> PathBuf {
        match &self.selected {
            Some(name) => self.rel.join(name),
            None => self.rel.clone(),
        }
    }

    /// The vault path of [`Self::target`]; the root only when the whole vault may be chosen, else the reason it was refused.
    pub(super) fn choose(&mut self) -> Option<String> {
        let target = self.target();
        if target.as_os_str().is_empty() && !self.whole {
            self.error = Some("Choose a folder of the vault.".into());
            return None;
        }
        Some(crate::vault::rel_to_string(&target))
    }

    /// Where the system's dialog starts: the shown folder.
    pub(super) fn shown_path(&self) -> PathBuf {
        self.root.join(&self.rel)
    }

    /// What the system's dialog answered: the vault path when it is inside the vault, else the reason is shown in the dialog.
    pub fn system_answer(&mut self, paths: &[PathBuf]) -> Option<String> {
        let path = paths.first()?;
        match inside(&self.root, path) {
            Ok(rel) if rel.is_empty() && !self.whole => {
                self.error = Some("Choose a folder of the vault, not the vault itself.".into());
                None
            }
            Ok(rel) => Some(rel),
            Err(why) => {
                self.error = Some(why);
                None
            }
        }
    }
}

/// What a part of the window asks for: the vault folder it starts at (as typed) and whether the whole vault may be chosen.
#[derive(Clone, Debug)]
pub struct VaultAsk {
    pub start: String,
    pub whole: bool,
}

/// The mailbox between the **Choose…** buttons and the [`VaultHost`], like the [`Hub`] of the ordinary picker.
#[derive(Clone, Default)]
pub struct VaultHub(Arc<Mutex<VaultHubState>>);

#[derive(Default)]
struct VaultHubState {
    asked: Vec<(String, VaultAsk)>,
    answered: HashMap<String, String>,
}

impl VaultHub {
    fn state(&self) -> std::sync::MutexGuard<'_, VaultHubState> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn ask(&self, key: &str, ask: VaultAsk) {
        let mut s = self.state();
        s.asked.retain(|(k, _)| k != key);
        s.asked.push((key.to_string(), ask));
    }

    fn take(&self, key: &str) -> Option<String> {
        self.state().answered.remove(key)
    }

    fn drain(&self) -> Vec<(String, VaultAsk)> {
        std::mem::take(&mut self.state().asked)
    }

    fn answer(&self, key: &str, rel: String) {
        self.state().answered.insert(key.to_string(), rel);
    }
}

fn hub_id() -> egui::Id {
    egui::Id::unique("shale-vault-folder-hub")
}

fn open_id() -> egui::Id {
    egui::Id::unique("shale-vault-folder-open")
}

/// A **Choose…** button for a text field that holds a vault folder (PICK-015): a click asks for the folder starting at `start`, and the answer, on a
/// later frame, is returned once. It is off while no vault is open. `key` names the field (and the row of it): a row that was removed while its
/// dialog was open has another key, so it gets no answer. `whole`: the whole vault (an empty path) can be chosen.
pub fn choose_button(ui: &mut Ui, key: &str, start: &str, whole: bool) -> Option<String> {
    let open = ui.ctx().data(|d| d.get_temp::<bool>(open_id())).unwrap_or(false);
    let button = crate::clickable::pointer(ui.add_enabled(open, egui::Button::new("Choose…"))).on_hover_text("Pick a folder of the vault");
    if button.clicked() {
        if let Some(hub) = ui.ctx().data(|d| d.get_temp::<VaultHub>(hub_id())) {
            hub.ask(key, VaultAsk { start: start.to_string(), whole });
            ui.ctx().request_repaint();
        }
    }
    ui.ctx().data(|d| d.get_temp::<VaultHub>(hub_id())).and_then(|h| h.take(key))
}

/// Ask as a **Choose…** button does, for a test that has no window around the button.
#[cfg(test)]
pub(crate) fn ask(ctx: &Context, key: &str, start: &str, whole: bool) {
    if let Some(hub) = ctx.data(|d| d.get_temp::<VaultHub>(hub_id())) {
        hub.ask(key, VaultAsk { start: start.to_string(), whole });
    }
    ctx.request_repaint();
}

/// The answer to [`ask`], once.
#[cfg(test)]
pub(crate) fn take(ctx: &Context, key: &str) -> Option<String> {
    ctx.data(|d| d.get_temp::<VaultHub>(hub_id())).and_then(|h| h.take(key))
}

/// Shows the dialog for the asks of the **Choose…** buttons, one at a time.
#[derive(Default)]
pub struct VaultHost {
    hub: VaultHub,
    queue: VecDeque<(String, VaultAsk)>,
    active: Option<(String, VaultPicker)>,
}

impl VaultHost {
    /// One frame: take in the asks, open the next, and carry the open dialog on. `root` is the open vault (no vault: the asks are dropped), `system`
    /// the setting "Use the system's file dialog" (PICK-002); `native` is the ordinary host's mailbox, where the system's dialog is asked.
    pub fn frame(&mut self, ctx: &Context, root: Option<&Path>, system: bool, native: &Hub) {
        ctx.data_mut(|d| {
            d.insert_temp(hub_id(), self.hub.clone());
            d.insert_temp(open_id(), root.is_some());
        });
        for (key, ask) in self.hub.drain() {
            self.queue.retain(|(k, _)| *k != key);
            self.queue.push_back((key, ask));
        }
        let Some(root) = root else {
            self.queue.clear();
            self.active = None;
            return;
        };
        if self.active.as_ref().is_some_and(|(_, p)| p.root != root) {
            self.active = None;
        }
        if self.active.is_none() {
            self.active = self.queue.pop_front().map(|(key, ask)| {
                native.take(SYSTEM_KEY);
                (key, VaultPicker::open(root.to_path_buf(), &ask.start, ask.whole))
            });
        }
        if let Some((key, picker)) = self.active.take() {
            self.carry_on(ctx, key, picker, system, native);
        }
    }

    fn carry_on(&mut self, ctx: &Context, key: String, mut picker: VaultPicker, system: bool, native: &Hub) {
        if let Some(picked) = native.take(SYSTEM_KEY) {
            if let Some(rel) = picker.system_answer(&picked.paths) {
                self.hub.answer(&key, rel);
                return;
            }
        }
        match picker.show(ctx, system) {
            Step::Keep => self.active = Some((key, picker)),
            Step::Cancel => {}
            Step::Done(rel) => self.hub.answer(&key, rel),
            Step::System => {
                native.ask(SYSTEM_KEY, Request::folder("Choose a folder of the vault").start(picker.shown_path()));
                self.active = Some((key, picker));
            }
        }
    }

    /// Whether the dialog is open (the tests look).
    #[cfg(test)]
    pub(crate) fn picker(&mut self) -> Option<&mut VaultPicker> {
        self.active.as_mut().map(|(_, p)| p)
    }
}
