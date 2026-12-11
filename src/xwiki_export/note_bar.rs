//! The XWiki strip of a note (XWIKI-103 to XWIKI-106, #1174): for a note that goes to the XWiki, its push state and the actions "Publish this
//! note", "Check the connection", "Open in XWiki" and "Update cookie". The same actions are in the note's ⋯ menu and are definable keys. All
//! of it is host code: the push is the job of `job.rs` narrowed to one page, the state is the mark of the file list.

use super::job::{XWIKI_CHECK, XWIKI_DRYRUN, XWIKI_PUSH};
use super::login::LoginKind;
use super::names::{encode, PageRef};
use super::{plan, update_cookie};
use crate::app::ShaleApp;
use crate::push_status::look::look;
use crate::vault_state::XwikiSettings;
use crate::{busy, theme};
use eframe::egui::{self, RichText, Ui};
use std::path::Path;

/// What the strip, the ⋯ menu and the keys can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Publish,
    Check,
    Open,
    Cookie,
}

/// The address of the page in the browser (XWIKI-106): `{server}/bin/view/Space/Folder/Note/`, for another wiki than `xwiki`
/// `{server}/wiki/{wiki}/view/…`, every name percent-encoded.
pub fn view_url(server: &str, wiki: &str, page: &PageRef) -> String {
    let names: Vec<String> = page.0.iter().map(|n| encode(n)).collect();
    let (server, wiki) = (server.trim().trim_end_matches('/'), wiki.trim());
    if wiki.is_empty() || wiki == "xwiki" {
        format!("{server}/bin/view/{}/", names.join("/"))
    } else {
        format!("{server}/wiki/{}/view/{}/", encode(wiki), names.join("/"))
    }
}

/// Whether the settings are enough to talk to the server: an address that may be used and, for the password login, a user name.
fn ready(xw: &XwikiSettings) -> bool {
    !xw.url.trim().is_empty() && (xw.login == LoginKind::Cookie || !xw.user.trim().is_empty()) && crate::http_curl::check_url(xw.url.trim().trim_end_matches('/')).is_ok()
}

impl ShaleApp {
    /// Whether the note `rel` goes to the XWiki (XWIKI-103): the export is on, the rules choose it (the same choice as the push) and it is in the
    /// home folder.
    pub(crate) fn xwiki_goes(&mut self, rel: &Path) -> bool {
        if !self.vdata.settings.xwiki.enabled || self.vault.is_none() {
            return false;
        }
        let Ok(home) = plan::home_of(&self.vdata.settings.xwiki) else { return false };
        rel.starts_with(&home) && self.xwiki_choice().chosen.iter().any(|c| c == rel)
    }

    /// Do `act` for the note `rel` (the strip, the ⋯ menu and the keys all come here).
    pub(crate) fn xwiki_act(&mut self, act: Act, rel: &Path) {
        if !self.xwiki_goes(rel) && act != Act::Cookie {
            return;
        }
        match act {
            Act::Publish if !self.xwiki.running() && ready(&self.vdata.settings.xwiki) => self.start_xwiki_publish_note(rel.to_path_buf()),
            Act::Check if ready(&self.vdata.settings.xwiki) => {
                self.xwiki.checked = None;
                self.start_xwiki_check();
            }
            Act::Open => self.xwiki_open(rel),
            Act::Cookie => self.open_update_cookie(),
            _ => {}
        }
    }

    /// Open the page of `rel` in the browser (XWIKI-106).
    fn xwiki_open(&mut self, rel: &Path) {
        let xw = self.vdata.settings.xwiki.clone();
        let chosen = self.xwiki_choice().chosen.clone();
        let page: Result<PageRef, String> = self.vault.as_ref().ok_or_else(|| "no vault is open".to_string()).and_then(|v| {
            let layout = plan::layout(v, &xw, &chosen)?;
            layout.refs.get(rel).cloned().ok_or_else(|| "this note is outside the XWiki home folder".to_string())
        });
        match page.and_then(|p| crate::opener::open_url(&view_url(&xw.url, &xw.wiki, &p))) {
            Ok(()) => {}
            Err(e) => self.toast(format!("The page could not be opened: {e}")),
        }
    }

    /// The strip under the toolbars of the note `rel` (XWIKI-103): nothing for a note that does not go to the XWiki.
    pub(crate) fn xwiki_note_strip(&mut self, ui: &mut Ui, rel: &Path) {
        if !self.xwiki_goes(rel) {
            return;
        }
        let xw = self.vdata.settings.xwiki.clone();
        let usable = ready(&xw);
        let pushing_here = self.xwiki.only.as_deref() == Some(rel);
        let mark = self.tree.marks.notes.get(rel).map(|n| (n.mark, n.text.clone()));
        let mut act = None;
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            let p = theme::palette();
            ui.label(RichText::new("XWiki").small().color(p.muted));
            if let Some((mark, text)) = &mark {
                let l = look(&p, *mark);
                if !l.letter.is_empty() {
                    ui.label(RichText::new(l.letter).strong().color(l.ink)).on_hover_text(if text.is_empty() { mark.words().to_string() } else { format!("{}: {text}", mark.words()) });
                }
            }
            let keys = [&XWIKI_CHECK, &XWIKI_PUSH, &XWIKI_DRYRUN];
            if ui.add_enabled_ui(usable, |ui| busy::ui::button(ui, &self.busy, &keys, egui::Button::new("Publish this note"))).inner.on_hover_text("Push this note alone, with the same checks as a push of the whole vault").clicked() {
                act = Some(Act::Publish);
            }
            if busy::ui::status(ui, &self.busy, &XWIKI_PUSH) && pushing_here {
                let step = self.xwiki.step.lock().map(|s| s.clone()).unwrap_or_default();
                ui.label(RichText::new(step).small().color(p.muted));
            }
            if ui.add_enabled_ui(usable, |ui| busy::ui::button(ui, &self.busy, &keys, egui::Button::new("Check the connection"))).inner.on_hover_text("Ask the server who is signed in").clicked() {
                act = Some(Act::Check);
            }
            busy::ui::status(ui, &self.busy, &XWIKI_CHECK);
            if ui.add_enabled(usable, egui::Button::new("Open in XWiki")).on_hover_text("Open the page of this note in the browser").clicked() {
                act = Some(Act::Open);
            }
            if xw.login == LoginKind::Cookie {
                self.update_cookie_button(ui);
            }
        });
        // what the last check or push found, when it is an error, and the way out of an expired session (XWIKI-109)
        if !self.busy.is_running(&XWIKI_CHECK) && !self.busy.is_running(&XWIKI_PUSH) {
            let problem = match (&self.xwiki.checked, &self.xwiki.last) {
                (Some((when, Err(e))), _) => Some(format!("Checking at {when} did not work: {e}")),
                (_, Some((when, Err(e)))) => Some(format!("Pushing at {when} did not work: {e}")),
                _ => None,
            };
            if let Some(text) = problem {
                theme::problem(ui, text.clone());
                if update_cookie::is_expired(&text) && xw.login == LoginKind::Cookie {
                    self.update_cookie_button(ui);
                }
            }
        }
        if let Some(act) = act {
            self.xwiki_act(act, rel);
        }
    }

    /// The entries of the ⋯ menu of a note (XWIKI-106); nothing for a note that does not go to the XWiki. Returns the action chosen.
    pub(crate) fn xwiki_menu_entries(&mut self, ui: &mut Ui, rel: &Path) -> Option<Act> {
        if !self.xwiki_goes(rel) {
            return None;
        }
        let usable = ready(&self.vdata.settings.xwiki);
        let mut act = None;
        ui.separator();
        if ui.add_enabled(usable && !self.xwiki.running(), egui::Button::new("Publish this note to the XWiki")).clicked() {
            act = Some(Act::Publish);
        }
        if ui.add_enabled(usable, egui::Button::new("Check the XWiki connection")).clicked() {
            act = Some(Act::Check);
        }
        if ui.add_enabled(usable, egui::Button::new("Open in XWiki")).clicked() {
            act = Some(Act::Open);
        }
        if self.vdata.settings.xwiki.login == LoginKind::Cookie && ui.add_enabled(usable, egui::Button::new("Update cookie…")).clicked() {
            act = Some(Act::Cookie);
        }
        if act.is_some() {
            ui.close();
        }
        act
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: XWIKI-106
    #[test]
    fn xwiki_106_the_view_address_of_a_page_is_built_from_the_server_the_wiki_and_the_names() {
        let page = PageRef(vec!["Main".into(), "Team X".into(), "Note".into()]);
        assert_eq!(view_url("https://wiki.example.org/", "xwiki", &page), "https://wiki.example.org/bin/view/Main/Team%20X/Note/");
        assert_eq!(view_url("https://wiki.example.org", "", &page), "https://wiki.example.org/bin/view/Main/Team%20X/Note/");
        assert_eq!(view_url("https://wiki.example.org", "docs", &page), "https://wiki.example.org/wiki/docs/view/Main/Team%20X/Note/");
    }
}
