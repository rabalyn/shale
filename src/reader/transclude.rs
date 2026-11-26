//! `![[Note]]`, `![[Note#Heading]]` and `![[Note#^id]]` alone on a line in the reading view (LINK-019):
//! the other note, its section or its block is drawn rendered inside a frame with a link to its source.
//! A note that embeds itself (also through others) or goes deeper than [`MAX_DEPTH`] is a quiet
//! placeholder, as is a target that is not there.

use super::*;
use std::cell::RefCell;

/// How many notes may be embedded inside one another.
pub(super) const MAX_DEPTH: usize = 3;

thread_local! {
    /// The notes that are being drawn as embeds, outermost first (the host note is put in front).
    static OPEN: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

/// Whether an embed of `target` is a note and not a file: no extension, or `.md`.
fn names_a_note(target: &str) -> bool {
    let t = target.trim();
    t.is_empty() || t.ends_with(".md") || !Path::new(t).file_name().is_some_and(|n| n.to_string_lossy().contains('.'))
}

/// What may stop an embed: Some(reason) when `note` cannot be drawn inside `host`.
fn blocked(host: &Path, note: &Path) -> Option<&'static str> {
    OPEN.with(|o| {
        let o = o.borrow();
        if note == host || o.iter().any(|p| p == note) {
            Some("embeds itself")
        } else if o.len() > MAX_DEPTH {
            Some("is nested too deep")
        } else {
            None
        }
    })
}

fn placeholder(ui: &mut Ui, text: &str) {
    egui::Frame::new().fill(theme::palette().bg_secondary).stroke(Stroke::new(1.0, theme::palette().border)).corner_radius(CornerRadius::same(8)).inner_margin(8).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(text).color(theme::palette().link_missing));
    });
    ui.add_space(6.0);
}

/// Draw the embed `l` of a note, if it is one. False when it is not (a picture, a sound, a PDF or a
/// drawing): the caller draws it as before.
pub(super) fn show(ui: &mut Ui, vault: &Vault, host: &Path, l: &LinkSpan, caches: &mut Caches, look: (f32, bool), out: &mut Option<ReaderAction>) -> bool {
    let part = l.heading.as_deref();
    let label = format!("{}{}", l.target.trim(), part.map(|p| format!("#{p}")).unwrap_or_default());
    let Some(rel) = vault.resolve(&l.target, Some(host)).filter(|r| vault.file(r).is_some_and(|f| f.kind == FileKind::Note)) else {
        if l.target.trim().is_empty() || !names_a_note(&l.target) || vault.resolve_media(&l.target, Some(host)).file(vault).is_some() {
            return false;
        }
        placeholder(ui, &format!("Note “{}” does not exist", l.target.trim()));
        return true;
    };
    if let Some(why) = blocked(host, &rel) {
        placeholder(ui, &format!("“{label}” {why}"));
        return true;
    }
    let text = vault.notes.get(&rel).map(|n| n.text.as_str()).unwrap_or_default();
    let Some(shown) = markdown::transclusion::excerpt(text, part) else {
        let what = if part.is_some_and(|p| p.trim_start().starts_with('^')) { "block" } else { "heading" };
        placeholder(ui, &format!("No {what} “{}” in “{}”", part.unwrap_or_default().trim(), l.target.trim()));
        return true;
    };
    let frame = egui::Frame::new().stroke(Stroke::new(1.0, theme::palette().border)).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin { left: 10, right: 8, top: 4, bottom: 4 });
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let name = vault.file(&rel).map(|f| f.display_name()).unwrap_or_default();
        let caption = format!("{name}{}", part.map(|p| format!(" › {}", p.trim())).unwrap_or_default());
        let source = crate::clickable::clickable(ui, egui::Label::new(egui::RichText::new(caption).small().color(theme::palette().link)));
        if source.on_hover_text("Open the source note").clicked() {
            *out = Some(ReaderAction::OpenLink { target: l.target.clone(), heading: l.heading.clone(), new_tab: false });
        }
        OPEN.with(|o| {
            let mut o = o.borrow_mut();
            if o.is_empty() {
                o.push(host.to_path_buf());
            }
            o.push(rel.clone());
        });
        let inner = ui.push_id(("transclusion", rel.clone(), part.map(str::to_string)), |ui| show_text(ui, &shown, vault, &rel, caches, look)).inner;
        OPEN.with(|o| {
            let mut o = o.borrow_mut();
            o.pop();
            if o.len() == 1 {
                o.clear();
            }
        });
        // an offset into the shown excerpt is none into the host: a task box is not toggled here
        if let Some(a) = inner.filter(|a| !matches!(a, ReaderAction::ToggleTask(_))) {
            *out = Some(a);
        }
    });
    ui.add_space(6.0);
    true
}

fn show_text(ui: &mut Ui, text: &str, vault: &Vault, rel: &Path, caches: &mut Caches, look: (f32, bool)) -> Option<ReaderAction> {
    super::show(ui, text, vault, rel, caches, look, &Extras::default())
}
