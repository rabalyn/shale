//! The Data usage dialog (USE-001…USE-008) and the retention fields it shares with Settings
//! (USE-020, USE-021).

use super::{human_age, human_bytes, scan, CacheId, DataUsage};
use crate::app::muted;
use crate::clickable::CollapsingPointer;
use crate::config::{CacheRetention, ZammadAction};
use crate::theme;
use eframe::egui::{self, RichText, Ui};
use std::ops::RangeInclusive;
use std::path::PathBuf;

/// What the person asked for in the dialog; the window does it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Refresh,
    /// clear (or rebuild) a cache; asked first where USE-008 says so
    Clear(CacheId),
    /// a retention setting of this cache changed (save the settings, prune later)
    Changed(CacheId),
    /// empty the media cache of a Matrix account (Shale's id of it, CHAT-426)
    #[cfg(feature = "matrix")]
    ClearMatrixMedia(String),
    /// open a vault file (USE-003)
    Open(PathBuf),
    /// show a vault folder in the Files panel
    ShowFolder(PathBuf),
}

/// One retention setting.
pub struct Field {
    pub label: &'static str,
    pub unit: &'static str,
    /// what `None` is called
    pub none: &'static str,
    pub range: RangeInclusive<u32>,
    pub get: fn(&mut CacheRetention) -> &mut Option<u32>,
}

const DAYS: RangeInclusive<u32> = 1..=3650;
const MONTHS: RangeInclusive<u32> = 1..=120;
const MB: RangeInclusive<u32> = 1..=100_000;

/// The retention settings of a cache (none for the caches kept current).
pub fn fields(id: CacheId) -> Vec<Field> {
    match id {
        CacheId::SOCIAL_PICTURES => {
            vec![Field { label: "Keep for", unit: "days", none: "forever", range: DAYS, get: |r| &mut r.picture_days }, Field { label: "At most", unit: "MB", none: "no limit", range: MB, get: |r| &mut r.picture_mb }]
        }
        CacheId::WEB_PICTURES => {
            vec![Field { label: "Keep for", unit: "days", none: "forever", range: DAYS, get: |r| &mut r.web_picture_days }, Field { label: "At most", unit: "MB", none: "no limit", range: MB, get: |r| &mut r.web_picture_mb }]
        }
        CacheId::POST_INDEX => vec![
            Field { label: "Keep for", unit: "days", none: "forever", range: DAYS, get: |r| &mut r.post_days },
            Field { label: "At most", unit: "posts per account", none: "no limit", range: 1..=1_000_000, get: |r| &mut r.posts_per_account },
        ],
        CacheId::MAIL_BACKUPS => vec![Field { label: "Keep the newest", unit: "backups", none: "all", range: 1..=100, get: |r| &mut r.mail_backups }],
        CacheId::MAIL_BROKEN => vec![Field { label: "Keep for", unit: "days", none: "forever", range: DAYS, get: |r| &mut r.broken_days }],
        CacheId::UNDO_HISTORIES => vec![Field { label: "Keep for", unit: "days", none: "forever", range: DAYS, get: |r| &mut r.undo_days }],
        CacheId::DEBUG_LOG => vec![Field { label: "At most", unit: "MB", none: "no limit", range: MB, get: |r| &mut r.debug_log_mb }],
        // the retention and the data-collection window of the tickets (ZAM-046, ZAM-049)
        CacheId::ZAMMAD_TICKETS => vec![
            Field { label: "Keep tickets for", unit: "months since their last update", none: "forever (retention off)", range: MONTHS, get: |r| &mut r.zammad_months },
            Field { label: "Fetch tickets updated within", unit: "months", none: "all tickets", range: MONTHS, get: |r| &mut r.zammad_fetch_months },
        ],
        // (the caches kept current, and a cache of an extension, have no retention fields, EXT-045)
        _ => vec![],
    }
}

/// Bring every setting into its range (a hand-edited file, USE-021).
pub fn sanitize(r: &mut CacheRetention) {
    for id in CacheId::all() {
        for f in fields(id) {
            if let Some(v) = (f.get)(r) {
                *v = (*v).clamp(*f.range.start(), *f.range.end());
            }
        }
    }
}

/// The data-collection windows that are fixed in the program, not `caches` settings: the id used in [`sources::SOURCES`], the source and
/// what it says in Settings -> Data -> "How long caches are kept" and on the row of its index (USE-032).
pub fn fixed_windows() -> Vec<(&'static str, &'static str, String)> {
    let years = crate::mail::imap_sync::SyncOptions::default().window_years;
    let (back, ahead) = (crate::calendar::store::SYNC_DAYS_BACK, crate::calendar::store::SYNC_DAYS_AHEAD);
    vec![
        ("mail_first_sync", "Mail", format!("The first sync of a folder fetches the last {years} years, newest first (fixed); mail that arrives later is always fetched.")),
        (
            "caldav_range",
            "Calendar (CalDAV)",
            format!("Events are fetched from {back} days (4 months) back to {ahead} days (13 months) ahead of today (fixed); the range moves with the days. Shale keeps no copy of them on disk: they are loaded again at every start."),
        ),
    ]
}

/// The fixed data-collection window of the source that this cache belongs to, where it has one that is no setting (USE-032).
pub fn window_text(id: CacheId) -> Option<String> {
    let word = (id == CacheId::MAIL_INDEX).then_some("mail_first_sync")?;
    fixed_windows().into_iter().find(|w| w.0 == word).map(|w| w.2)
}

/// The retention fields of one cache; returns whether one changed.
pub fn retention_ui(ui: &mut Ui, id: CacheId, r: &mut CacheRetention) -> bool {
    if id.kept_current() {
        let text = match id {
            CacheId::TYPST_PACKAGES => "Downloaded on request: kept until you clear it",
            CacheId::MERMAID_FONTS => "Made again from the system fonts when a diagram is drawn: kept until you clear it",
            CacheId::MEDIA_HASHES => "Read again from the vault's media files when an import needs it: kept until you clear it",
            CacheId::ZAMMAD_STATE => "Kept current: no retention setting (it mirrors the sync of this computer)",
            _ => "Kept current: no retention setting",
        };
        crate::theme::prose(ui, muted(text).size(12.0));
        if let Some(w) = window_text(id) {
            crate::theme::prose(ui, muted(w).size(12.0));
        }
        return false;
    }
    let mut changed = false;
    let months_before = r.zammad_months;
    for f in fields(id) {
        let v = (f.get)(r);
        ui.horizontal(|ui| {
            ui.label(f.label);
            if let Some(n) = v.as_mut() {
                changed |= ui.add(egui::DragValue::new(n).range(f.range.clone()).speed(1.0)).changed();
                ui.label(f.unit);
            }
            let mut unlimited = v.is_none();
            if crate::clickable::pointer(ui.checkbox(&mut unlimited, f.none)).changed() {
                *v = (!unlimited).then(|| default_of(f.get).clamp(*f.range.start(), *f.range.end()));
                changed = true;
            }
        });
    }
    if id == CacheId::ZAMMAD_TICKETS {
        changed |= zammad_action_ui(ui, r, months_before);
    }
    changed
}

/// The rest of the Zammad retention (ZAM-046): what it does, and the yes it waits for. Turning it on, a shorter limit and the
/// other action each ask again; the numbers it would touch and the buttons are on the cache's row.
fn zammad_action_ui(ui: &mut Ui, r: &mut CacheRetention, months_before: Option<u32>) -> bool {
    let mut changed = false;
    if let Some(months) = r.zammad_months {
        ui.horizontal(|ui| {
            ui.label("Older tickets are");
            for (action, label) in [(ZammadAction::Delete, "moved to the trash"), (ZammadAction::Anonymize, "anonymized")] {
                if crate::clickable::pointer(ui.radio(r.zammad_action == action, label)).clicked() && r.zammad_action != action {
                    r.zammad_action = action;
                    r.zammad_confirmed = false;
                    changed = true;
                }
            }
        });
        // a retention that was switched on, or got shorter, asks again
        if months_before.is_none_or(|b| months < b) && r.zammad_confirmed {
            r.zammad_confirmed = false;
        }
        if !r.zammad_confirmed {
            crate::theme::prose(ui, muted("Waiting for your yes: it does nothing until you confirmed it in Data usage, which shows how many notes it would touch.").size(12.0));
        }
    } else {
        r.zammad_confirmed = false;
    }
    changed
}

/// The default value of a field (where switching a limit back on starts).
fn default_of(get: fn(&mut CacheRetention) -> &mut Option<u32>) -> u32 {
    let mut d = CacheRetention::default();
    get(&mut d).unwrap_or(1)
}

fn size_row(ui: &mut Ui, l: &scan::Line) -> egui::Response {
    let name = ui.label(&l.label);
    if let Some(p) = &l.path {
        name.clone().on_hover_text(p.display().to_string());
    }
    ui.label(muted(format!("{} file{}", l.files, if l.files == 1 { "" } else { "s" })));
    ui.label(human_bytes(l.bytes));
    ui.end_row();
    if let Some(p) = &l.problem {
        ui.label("");
        ui.label(RichText::new(p).color(theme::palette().link_missing).size(12.0));
        ui.end_row();
    }
    name
}

fn saved_ui(ui: &mut Ui, u: &DataUsage, out: &mut Vec<Ask>) {
    theme::section(ui, "Saved");
    crate::theme::prose(ui, muted("Your notes, files and mail. Nothing here is deleted from this dialog.").size(12.0));
    let saved = match &u.saved {
        None => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(muted("counting…"));
            });
            return;
        }
        Some(Err(e)) => {
            ui.label(RichText::new(format!("Could not count: {e}")).color(theme::palette().link_missing));
            return;
        }
        Some(Ok(s)) => s,
    };
    if u.places.vault.is_some() {
        theme::section(ui, "In the vault");
        egui::Grid::new("usage-vault").num_columns(3).striped(true).show(ui, |ui| {
            for l in &saved.vault {
                size_row(ui, l);
            }
        });
        if let Some(l) = &saved.chat_archive {
            egui::Grid::new("usage-chat-archive").num_columns(3).show(ui, |ui| {
                size_row(ui, l).on_hover_text("The notes that saved Matrix chats wrote and the files in the media folder that they link. These are counted in the lines above too; nothing here is counted twice in the vault.");
            });
        }
        if let Some(l) = &saved.zammad {
            egui::Grid::new("usage-zammad").num_columns(3).show(ui, |ui| {
                size_row(ui, l).on_hover_text("The notes that the Zammad sync made and the files in their attachment folders. These are counted in the lines above too, and there is no button to delete them: they are your notes, and neither the sync nor anything else deletes them unless you switched the retention on (Caches → Zammad tickets).");
            });
        }
        if let Some(l) = &saved.social {
            egui::Grid::new("usage-social").num_columns(3).show(ui, |ui| {
                size_row(ui, l).on_hover_text(
                    "The notes that Save to vault made from social posts and the files in the media folder that they link. These are counted in the lines above too, and there is no button to delete them: they are your notes.",
                );
            });
        }
        if let Some(l) = &saved.clips {
            egui::Grid::new("usage-clips").num_columns(3).show(ui, |ui| {
                size_row(ui, l).on_hover_text(
                    "The notes that the web clipper made and the files in the media folder that they link. These are counted in the lines above too, and there is no button to delete them: they are your notes. The clipper keeps no cache.",
                );
            });
        }
        if !saved.addons.is_empty() {
            egui::Grid::new("usage-addons").num_columns(3).show(ui, |ui| {
                for l in &saved.addons {
                    size_row(ui, l).on_hover_text("One addon's folder below the addons folder: its notes and, in `data/`, their files. These are counted in the lines above too, and nothing here deletes anything.");
                }
            });
        }
        egui::CollapsingHeader::new(format!("Largest {} files", scan::LARGEST)).id_salt("usage-largest-files").show_pointer(ui, |ui| {
            for (rel, n) in &saved.largest_files {
                ui.horizontal(|ui| {
                    if ui.link(rel.to_string_lossy()).on_hover_text("Open").clicked() {
                        out.push(Ask::Open(rel.clone()));
                    }
                    ui.label(muted(human_bytes(*n)));
                });
            }
        });
        egui::CollapsingHeader::new(format!("Largest {} folders", scan::LARGEST)).id_salt("usage-largest-folders").show_pointer(ui, |ui| {
            for (rel, n) in &saved.largest_folders {
                ui.horizontal(|ui| {
                    if ui.link(rel.to_string_lossy()).on_hover_text("Show in the file list").clicked() {
                        out.push(Ask::ShowFolder(rel.clone()));
                    }
                    ui.label(muted(human_bytes(*n)));
                });
            }
        });
    }
    theme::section(ui, "Outside the vault");
    egui::Grid::new("usage-outside").num_columns(3).striped(true).show(ui, |ui| {
        if let Some(l) = &saved.linked {
            size_row(ui, l).on_hover_text("Pictures, PDFs, sounds and videos that notes of this vault link where they are (each file counted once). They are not in the vault, so they are not synced or kept in the file history.");
        }
        for l in &saved.outside {
            size_row(ui, l);
        }
    });
}

/// The Clear button of a cache was clicked: clear at once, or ask first (USE-008).
pub fn clear_clicked(u: &mut DataUsage, id: CacheId) -> Option<Ask> {
    if id.confirm_text().is_some() {
        u.confirm = Some(id);
        None
    } else {
        Some(Ask::Clear(id))
    }
}

fn cache_ui(ui: &mut Ui, u: &mut DataUsage, r: &mut CacheRetention, now: i64, out: &mut Vec<Ask>) {
    theme::section(ui, "Caches");
    crate::theme::prose(ui, muted("Shale can build these again or fetch them again.").size(12.0));
    for id in CacheId::all() {
        ui.group(|ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(id.name()).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let running = u.running(id);
                    let b = ui.add_enabled_ui(u.confirm.is_none(), |ui| crate::busy::ui::button(ui, &u.busy, &[&id.key()], egui::Button::new(id.clear_label()))).inner;
                    if b.clicked() {
                        out.extend(clear_clicked(u, id));
                    }
                    // the spinner and what happens (JOB-004)
                    if running {
                        crate::busy::ui::status(ui, &u.busy, &id.key());
                    }
                });
            });
            crate::theme::prose(ui, muted(u.places.location(id)).size(11.0));
            let line = match u.stats.get(&id) {
                None => "counting…".to_string(),
                Some(Err(e)) => format!("could not count: {e}"),
                Some(Ok(s)) => {
                    let mut t = format!("{} · {} entr{}", human_bytes(s.bytes), s.entries, if s.entries == 1 { "y" } else { "ies" });
                    if let Some(o) = s.oldest {
                        t.push_str(&format!(" · oldest {}", human_age(now - o)));
                    }
                    t
                }
            };
            ui.label(line);
            if retention_ui(ui, id, r) {
                out.push(Ask::Changed(id));
            }
            if id == CacheId::ZAMMAD_TICKETS && r.zammad_months.is_some() && !r.zammad_confirmed {
                zammad_confirm_ui(ui, u, r, out);
            }
            crate::theme::prose(ui, muted(u.record.text(id, now)).size(12.0));
        });
    }
}

/// The question before the retention of the tickets runs for the first time (ZAM-046): how many notes it would touch, what
/// it does, and that git history and backups keep older copies.
fn zammad_confirm_ui(ui: &mut Ui, u: &DataUsage, r: &mut CacheRetention, out: &mut Vec<Ask>) {
    let due = u.stats.get(&CacheId::ZAMMAD_TICKETS).and_then(|s| s.as_ref().ok()).map(|s| s.due);
    let months = r.zammad_months.unwrap_or_default();
    let what = match r.zammad_action {
        ZammadAction::Delete => "moved to the vault's trash, with their files",
        ZammadAction::Anonymize => "kept without the people (names, addresses and phone numbers become pseudonyms), their files moved to the trash",
    };
    let count = due.map_or_else(|| "counting how many notes".to_string(), |n| format!("{n} ticket note{}", if n == 1 { "" } else { "s" }));
    ui.group(|ui| {
        ui.label(RichText::new(format!("Yes to the retention? {count} not updated for {months} months would be {what}. Git history and backups keep the older copies.")).color(theme::palette().link_missing));
        ui.horizontal(|ui| {
            if ui.add_enabled(due.is_some(), egui::Button::new("Yes, turn it on")).clicked() {
                r.zammad_confirmed = true;
                out.push(Ask::Changed(CacheId::ZAMMAD_TICKETS));
            }
            if ui.button("No, switch it off").clicked() {
                r.zammad_months = None;
                out.push(Ask::Changed(CacheId::ZAMMAD_TICKETS));
            }
        });
    });
}

/// The media cache of each Matrix account (CHAT-426, CHAT-427): its size and Clear. Clear empties that cache only,
/// never the keys or the sign-in; the store's other parts (room state, the cache of events, the keys) are in the
/// size of the account's store under Saved.
#[cfg(feature = "matrix")]
fn matrix_ui(ui: &mut Ui, u: &DataUsage, out: &mut Vec<Ask>) {
    let Some(Ok(saved)) = &u.saved else { return };
    for m in &saved.matrix {
        let key = DataUsage::matrix_key(&m.account);
        ui.group(|ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Matrix media cache of {}", m.user_id)).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let b = ui.add_enabled_ui(u.confirm.is_none(), |ui| crate::busy::ui::button(ui, &u.busy, &[&key], egui::Button::new("Clear"))).inner;
                    if b.clicked() {
                        out.push(Ask::ClearMatrixMedia(m.account.clone()));
                    }
                    crate::busy::ui::status(ui, &u.busy, &key);
                });
            });
            crate::theme::prose(ui, muted(m.dir.join(crate::matrix::usage::MEDIA_FILE).display().to_string()).size(11.0));
            ui.label(human_bytes(m.media_bytes));
            crate::theme::prose(ui, muted("Pictures and files that were looked at, kept by the Matrix client within 1 GB and 30 days (CHAT-423). Clearing keeps the account signed in with its keys, rooms and messages; a file is fetched again when it is looked at.").size(12.0));
        });
    }
}

/// The dialog's content; returns what was asked for.
pub fn show(ui: &mut Ui, u: &mut DataUsage, r: &mut CacheRetention) -> Vec<Ask> {
    let mut out = vec![];
    let now = crate::time::now();
    saved_ui(ui, u, &mut out);
    cache_ui(ui, u, r, now, &mut out);
    #[cfg(feature = "matrix")]
    matrix_ui(ui, u, &mut out);
    out
}

/// The footer (NAV-028), below the scrolling content: the question of a Clear that asks first
/// (USE-008), so its answer is in reach wherever the content is scrolled to, and Refresh with
/// the total. Returns what was asked for.
pub fn footer(ui: &mut Ui, u: &mut DataUsage) -> Vec<Ask> {
    let mut out = vec![];
    if let Some(id) = u.confirm {
        if let Some(t) = id.confirm_text() {
            ui.label(RichText::new(format!("{}: {t}", id.name())).color(theme::palette().link_missing));
        }
        ui.horizontal(|ui| {
            if ui.button(format!("Yes, {}", id.clear_label().to_lowercase())).clicked() {
                u.confirm = None;
                out.push(Ask::Clear(id));
            }
            if ui.button("Cancel").clicked() {
                u.confirm = None;
            }
        });
    }
    ui.horizontal(|ui| {
        if ui.add_enabled(u.saved.is_some(), egui::Button::new("Refresh")).on_hover_text("Count again").clicked() {
            out.push(Ask::Refresh);
        }
        if let Some(t) = u.total() {
            ui.label(muted(format!("Caches: {}", human_bytes(t))));
        }
    });
    out
}
