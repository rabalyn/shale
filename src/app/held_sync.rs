//! What the person is told about files that the git sync keeps on this computer (NOTIF-184, NOTIF-185, #1681): a message once per file and
//! reason, a part of the bell's window while something is held, a sign for the open note, and the switch "this server is mine"
//! (SYNC-240). All of it is read from the report of the last sync; no file is read and no git runs while it is drawn.

use super::say::Followed;
use super::ShaleApp;
use crate::git::{guard, ignore, own_server};
use crate::gitsync::Report;
use crate::i18n::{tr, tr_args};
use crate::messages::{Link, Message, Target};
use crate::theme;
use eframe::egui::{self, Ui};
use std::path::{Path, PathBuf};

/// How many names one list shows; the rest is a number.
const NAMES: usize = 8;
/// For how many held files the notes that link to them are looked up.
const LINKED: usize = 20;

/// A file of the last report that stays here, with why in words.
struct Held<'a> {
    at: &'a Path,
    path: &'a str,
    why: String,
}

/// The files the report keeps here: the held ones and the new places of the held moves.
fn held_files(report: &Report) -> Vec<Held<'_>> {
    let mut out: Vec<Held> = report.blocked.iter().map(|f| Held { at: &f.at, path: &f.path, why: f.why.words() }).collect();
    for m in &report.held_moves {
        if !out.iter().any(|h| h.at == m.to) {
            out.push(Held { at: &m.to, path: m.to.to_str().unwrap_or_default(), why: tr("held-why-moved") });
        }
    }
    out
}

/// The id a told finding is remembered by (NOTIF-184): a digest, never a name or text.
fn told_key(root: &Path, at: &Path, reason: &str) -> String {
    let text = format!("{}\0{}\0{reason}", root.display(), at.display());
    format!("git-held/{}", crate::digest::sha256_hex(text.as_bytes()))
}

/// Why, without the line number that moves with every edit.
fn reason_of(f: &guard::Finding) -> String {
    let why = match &f.why {
        guard::Why::Found(kind, _) => format!("found {kind:?}"),
        other => format!("{other:?}"),
    };
    format!("{why} {}", f.committed)
}

fn setting_link(label: String, id: &'static str) -> Link {
    Link { label: Some(label), target: Target::Setting(id) }
}

impl ShaleApp {
    /// The last report of a sync of the vault that is open.
    fn held_report(&self) -> Option<&Report> {
        let root = self.vault.as_ref().map(|v| v.root.as_path());
        self.sync.last_report.as_ref().filter(|_| self.sync.report_root.as_deref() == root)
    }

    /// How many files stay on this computer by the last sync.
    pub(crate) fn held_count(&self) -> usize {
        // (asked at every frame: no word is made for it)
        self.held_report().map_or(0, |r| r.blocked.len() + r.held_moves.iter().filter(|m| r.blocked.iter().all(|f| f.at != m.to)).count())
    }

    /// After a sync of `root`: the links to held files are looked up, and the person is told what is new (NOTIF-184).
    pub(crate) fn tell_held(&mut self, root: &Path, report: &Report) {
        if self.vault.as_ref().map(|v| v.root.as_path()) != Some(root) {
            return;
        }
        if report.own_server == own_server::Standing::Changed {
            self.sync.ignore.forget();
            // SYNC-243: `state.json` is written again with the check on
            if let Err(e) = self.save_vault_state() {
                self.toast(e);
            }
            self.say(Message::new(tr("held-address-changed")).open(Target::Setting("sync.own_server")));
        }
        let held: Vec<PathBuf> = report.blocked.iter().filter(|f| !f.committed).map(|f| f.at.clone()).chain(report.held_moves.iter().map(|m| m.to.clone())).collect();
        self.sync.held_links = self.links_to(&held);
        let mut keys: Vec<String> = report.blocked.iter().map(|f| told_key(root, &f.at, &reason_of(f))).collect();
        keys.extend(report.held_moves.iter().map(|m| told_key(root, &m.from, "moved")));
        // every key is remembered, also when one new one is enough to speak
        let mut new = false;
        for k in keys {
            new |= self.notify.remember(k);
        }
        if !new {
            return;
        }
        let files = held_files(report);
        let names = files.iter().filter(|h| !h.path.is_empty()).take(3).map(|h| h.path).collect::<Vec<_>>().join(", ");
        let count = files.len().to_string();
        let args = [("count", count.as_str()), ("names", names.as_str())];
        let mut message = Message::new(if report.blocked.iter().any(|f| f.committed) { tr_args("held-message-stopped", &args) } else { tr_args("held-message-kept", &args) });
        for link in [setting_link(tr("held-link-list"), "sync.ignore"), setting_link(tr("held-link-own-server"), "sync.own_server")] {
            message.links.push(link);
        }
        self.say(message);
    }

    /// (held file, note that links to it), for the notes that are sent; from the link index.
    fn links_to(&self, held: &[PathBuf]) -> Vec<(PathBuf, PathBuf)> {
        let Some(vault) = self.vault.as_ref() else { return vec![] };
        held.iter().take(LINKED).flat_map(|at| vault.backlinks(at).into_iter().filter(|(note, _)| !held.contains(note)).map(|(note, _)| (at.clone(), note)).collect::<Vec<_>>()).collect()
    }

    /// The part of the bell's window that stays while something is held (NOTIF-184). Answers a link that was clicked.
    pub(crate) fn held_section(&self, ui: &mut Ui) -> Option<Followed> {
        let report = self.held_report()?;
        let files = held_files(report);
        if files.is_empty() {
            return None;
        }
        let root = self.vault.as_ref().map(|v| v.root.clone());
        let mut followed = None;
        let mut follow = |link: Link| followed = Some((link, root.clone()));
        ui.label(egui::RichText::new(tr("held-heading")).strong());
        if report.blocked.iter().any(|f| f.committed) {
            theme::hint(ui, tr("held-stopped"));
        }
        for h in files.iter().take(NAMES) {
            if h.path.is_empty() {
                theme::hint(ui, h.why.clone());
            } else if ui.link(h.path).on_hover_text(h.why.as_str()).clicked() {
                follow(Link { label: None, target: Target::Note(h.at.to_path_buf()) });
            }
        }
        if files.len() > NAMES {
            theme::hint(ui, tr_args("held-more", &[("count", &(files.len() - NAMES).to_string())]));
        }
        for m in report.held_moves.iter().take(NAMES) {
            theme::hint(ui, tr_args("held-move", &[("from", &m.from.display().to_string()), ("to", &m.to.display().to_string())]));
        }
        for (held, note) in self.sync.held_links.iter().take(NAMES) {
            if ui.link(tr_args("held-linked", &[("note", &note.display().to_string()), ("file", &held.display().to_string())])).clicked() {
                follow(Link { label: None, target: Target::Note(note.clone()) });
            }
        }
        for link in [setting_link(tr("held-link-list"), "sync.ignore"), setting_link(tr("held-link-own-server"), "sync.own_server")] {
            if ui.link(link.label.clone().unwrap_or_default()).clicked() {
                follow(link);
            }
        }
        ui.separator();
        followed
    }

    /// The sign of the open note that stays on this computer, in the status bar (NOTIF-185).
    pub(crate) fn held_sign(&mut self, ui: &mut Ui) {
        let Some(current) = self.current_path() else { return };
        let Some(report) = self.held_report() else { return };
        let why = report
            .blocked
            .iter()
            .find(|f| f.at == current)
            .map(|f| if f.committed { format!("{} ({})", f.why.words(), tr("held-stopped")) } else { f.why.words() })
            .or_else(|| report.held_moves.iter().any(|m| m.to == current).then(|| tr("held-why-moved")));
        let Some(why) = why else { return };
        if ui.link(egui::RichText::new(tr("held-sign")).size(11.5)).on_hover_text(why).clicked() {
            self.follow_message((Link { label: None, target: Target::Setting("sync.own_server") }, None), false);
        }
    }

    /// The switch "This server is mine: sync private notes too", with its one question (SYNC-240).
    pub(crate) fn own_server_ui(&mut self, ui: &mut Ui) {
        let Some(root) = self.vault.as_ref().map(|v| v.root.clone()) else { return };
        let remote = self.sync.remote.is_some();
        let was = *self.sync.ignore.own_server.get_or_insert_with(|| own_server::is_on(&root));
        let mut on = was || self.sync.ignore.confirm_own.is_some();
        let box_ = ui.add_enabled(remote, egui::Checkbox::new(&mut on, tr("own-server-switch")));
        theme::hint(ui, tr("own-server-hint"));
        if box_.changed() {
            if on {
                self.sync.ignore.confirm_own = Some(false);
            } else if was {
                self.own_server_off(&root);
            } else {
                self.sync.ignore.confirm_own = None;
            }
        }
        let Some(mut rules_off) = self.sync.ignore.confirm_own else { return };
        theme::problem(ui, tr("own-server-confirm"));
        ui.checkbox(&mut rules_off, tr("own-server-remove-rules"));
        self.sync.ignore.confirm_own = Some(rules_off);
        ui.horizontal(|ui| {
            if ui.button(tr("own-server-yes")).clicked() {
                self.own_server_on(&root, rules_off);
            }
            if ui.button(tr("own-server-cancel")).clicked() {
                self.sync.ignore.confirm_own = None;
            }
        });
    }

    /// The person said yes: kept for the addresses git uses now, Shale's rules turned off when ticked, the whole state written, a sync.
    pub(crate) fn own_server_on(&mut self, root: &Path, rules_off: bool) {
        self.sync.ignore.confirm_own = None;
        self.sync.ignore.own_server = None;
        if let Err(e) = own_server::turn_on(&self.sync.git, root) {
            self.toast(e);
            return;
        }
        if rules_off {
            let rules: Vec<ignore::DefaultRule> = self.ignore_sources().rules();
            let done = self.try_ignore_edit(|d| {
                let mut changed = false;
                for r in &rules {
                    changed |= d.set_on(&r.pattern, false);
                }
                Ok(changed.then(|| tr("own-server-rules-off")))
            });
            if !done {
                self.toast(tr("own-server-rules-busy"));
            }
        }
        if let Err(e) = self.save_vault_state() {
            self.toast(e);
        }
        if let Some(r) = self.sync.last_report.as_mut() {
            r.blocked.clear();
            r.held_moves.clear();
        }
        self.sync.last_start = None;
        self.start_sync();
    }

    pub(crate) fn own_server_off(&mut self, root: &Path) {
        self.sync.ignore.own_server = None;
        if let Err(e) = own_server::turn_off(root).and_then(|()| self.save_vault_state()) {
            self.toast(e);
            return;
        }
        self.toast(tr("own-server-off"));
    }
}
