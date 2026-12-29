//! The other record of a contact, under the front matter (ZAM-066, ZAM-064): an own contact says "Also in Zammad: …" with
//! the number of the tickets, a Zammad contact says "Own contact: …" and how it was matched, and a possible match offers
//! Confirm and Reject. The model is `contacts::contact_view` (computed from the index, nothing stored); the reading view, the
//! card of the editor and the peek all draw the front matter through `properties_ui`, so this is the one place. A person's card
//! also lists the groups the person is in (PPL-040).

use crate::contacts::contact_view::{self, OwnOf};
use crate::contacts::matching::Decision;
use crate::reader::ReaderAction;
use crate::theme;
use crate::vault::Vault;
use eframe::egui::{self, RichText, Ui};
use std::path::Path;

/// The rows for the note `text` at `rel`: nothing for a note that is no contact, or one without a link, a possible match or a
/// rejected match.
pub(super) fn row(ui: &mut Ui, text: &str, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    groups_row(ui, vault, rel, out);
    if !contact_view::is_contact(text) {
        return;
    }
    let views = contact_view::of_vault(vault);
    let also = views.also(rel);
    if !also.is_empty() {
        ui.horizontal_wrapped(|ui| {
            muted(ui, "Also in Zammad:");
            for a in also {
                link(ui, &a.label(), &a.path, out);
            }
        });
    }
    let Some(of) = views.of(rel) else { return };
    match of {
        OwnOf { link: Some((path, name)), .. } => {
            ui.horizontal_wrapped(|ui| {
                muted(ui, "Own contact:");
                link(ui, name, path, out);
                muted(ui, &format!("({})", of.how_text()));
            });
        }
        OwnOf { rejected: true, .. } => muted(ui, "Own contact: none (you rejected the match)"),
        OwnOf { possible, .. } if !possible.is_empty() => {
            ui.horizontal_wrapped(|ui| {
                muted(ui, "Possible own contact:");
                for (path, name) in possible {
                    link(ui, name, path, out);
                    if ui.small_button("Confirm").on_hover_text("This is the same person: link the two contacts").clicked() {
                        *out = Some(ReaderAction::MatchContact(Decision::Confirm(path.clone())));
                    }
                }
                if ui.small_button("Reject").on_hover_text("None of these is the same person").clicked() {
                    *out = Some(ReaderAction::MatchContact(Decision::Reject));
                }
            });
        }
        _ => {}
    }
}

/// "Groups:" with a link to each group note whose members are this person, by name; no row for a person who is in none (PPL-040). The groups
/// come from the vault's index of notes, made again only when it changes, not from the disk.
fn groups_row(ui: &mut Ui, vault: &Vault, rel: &Path, out: &mut Option<ReaderAction>) {
    let index = crate::people::groups::model::of_vault(vault);
    let groups = index.groups_of(rel);
    if groups.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        muted(ui, &format!("{}:", crate::i18n::tr("group-card-label")));
        for g in groups {
            let name = g.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let target = crate::vault::rel_to_string(g);
            link(ui, &name, crate::markdown::strip_md_ext(&target), out);
        }
    });
}

fn muted(ui: &mut Ui, text: &str) {
    crate::text_select::label(ui, egui::Label::new(RichText::new(text).color(theme::palette().muted)));
}

/// A note of the vault as a link that opens it (a middle click or Ctrl opens it in a new tab).
fn link(ui: &mut Ui, label: &str, target: &str, out: &mut Option<ReaderAction>) {
    let r = crate::text_select::link(ui, egui::Label::new(RichText::new(label).color(theme::palette().link)));
    if r.clicked() || r.middle_clicked() {
        *out = Some(ReaderAction::OpenLink { target: target.to_string(), heading: None, new_tab: r.middle_clicked() || ui.input(|i| i.modifiers.command), at: None });
    }
}
