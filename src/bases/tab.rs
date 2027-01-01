//! A base in a tab (QUERY-045): the views of the file in a switcher, and the chosen view drawn by the
//! renderer of the query block over the search worker. Read-only: nothing is written to the file.

use super::Base;
use crate::query_block::ui::{self, Look};
use crate::query_block::{target_of, Block, Spec};
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, Ui};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a tab of a base remembers.
#[derive(Default)]
pub struct BaseTab {
    /// the view shown (an index of the file's views)
    pub view: usize,
    /// the file as it was read last: its text and what was made of it
    parsed: Option<(Arc<str>, Result<Base, String>)>,
}

impl BaseTab {
    /// The base of the file `rel`, read again when its text changed.
    fn base(&mut self, vault: &Vault, rel: &Path) -> Result<&Base, String> {
        let index = vault.bases.get(rel).ok_or_else(|| "The file is no longer in the vault".to_string())?;
        if let Some(why) = &index.unreadable {
            return Err(why.clone());
        }
        if self.parsed.as_ref().is_none_or(|(text, _)| **text != *index.text) {
            self.parsed = Some((index.text.clone(), super::read::read(&index.text)));
        }
        match &self.parsed {
            Some((_, Ok(base))) => Ok(base),
            Some((_, Err(why))) => Err(why.clone()),
            None => Err(String::new()),
        }
    }
}

/// What the tabs of bases remember follows a rename or a move (QUERY-055): what moved takes its new
/// path and replaces what was still kept there.
pub fn moved(tabs: &mut HashMap<PathBuf, BaseTab>, remap: impl Fn(&Path) -> Option<PathBuf>) {
    let at: Vec<(PathBuf, PathBuf)> = tabs.keys().filter_map(|rel| Some((rel.clone(), remap(rel)?))).collect();
    let taken: Vec<_> = at.into_iter().filter_map(|(from, to)| Some((to, tabs.remove(&from)?))).collect();
    tabs.extend(taken);
}

/// Draw the base `rel` in the tab; the note a double click opens comes back, and whether in a new tab.
pub fn show(ui: &mut Ui, tab: &mut BaseTab, vault: &Vault, rel: &Path, base_size: f32) -> Option<(PathBuf, bool)> {
    let palette = theme::palette();
    let titles: Result<Vec<String>, String> = tab.base(vault, rel).map(|b| b.views.iter().enumerate().map(|(i, v)| v.title(i)).collect());
    let titles = match titles {
        Ok(t) => t,
        Err(why) => {
            ui.add_space(12.0);
            ui.label(egui::RichText::new(why).color(palette.link_missing));
            return None;
        }
    };
    if titles.is_empty() {
        ui.add_space(12.0);
        ui.label(egui::RichText::new("This base has no view").color(palette.muted));
        return None;
    }
    tab.view = tab.view.min(titles.len() - 1);
    // the switcher of the views
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        for (i, title) in titles.iter().enumerate() {
            if crate::clickable::pointer(ui.selectable_label(tab.view == i, title)).clicked() {
                tab.view = i;
            }
        }
    });
    ui.add_space(6.0);
    let block = Block { lines: 0..1, spec: Ok(Spec::base(&target_of(rel), Some(&titles[tab.view]))) };
    let look = Look::of(ui.ctx(), rel, &block, base_size);
    let mut opened = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let out = ui::draw(ui, rel, &block, &look, None, None);
        opened = out.open;
    });
    opened
}

impl crate::app::ShaleApp {
    /// The tab of the base `rel`: the views of the file, read-only (QUERY-045). A double click on a note opens it.
    pub(crate) fn base_view(&mut self, ui: &mut Ui, rel: PathBuf) {
        let Some(vault) = self.vault.as_ref() else { return };
        let base_size = self.fonts.editor().rendered.size;
        let tab = self.base_tabs.entry(rel.clone()).or_default();
        if let Some((note, new_tab)) = show(ui, tab, vault, &rel, base_size) {
            self.actions.push(crate::app::Action::Open { rel: note, new_tab });
        }
    }
}
