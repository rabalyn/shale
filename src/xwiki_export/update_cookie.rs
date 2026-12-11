//! "Update cookie" (XWIKI-107 to XWIKI-109, #1175): one paste of what the person copied from the browser, stored in the keyring only, and the
//! check of the connection at once. The bare-value rule is the host's own (the "cookie" kind of credential); [`super::login::cookie_line`]
//! still cleans and checks the line.

use super::job::XWIKI_CHECK;
use super::login::{self, LoginKind};
use crate::app::ShaleApp;
use crate::secret::Secret;
use eframe::egui::{self, Ui};

/// The state of the open dialog.
#[derive(Default)]
pub struct Dialog {
    /// what was pasted; it goes to the keyring and nowhere else (XWIKI-011)
    pasted: Secret,
    /// why the paste was not kept (never repeats it)
    problem: Option<String>,
    /// the paste was stored and the check was started: the dialog shows its result
    checking: bool,
}

/// The cookie line of what was pasted (XWIKI-107): a bare value (no `=` and no `;`) is the value of `JSESSIONID`, anything else is cleaned by
/// [`login::cookie_line`] (`JSESSIONID=…`, or a whole cookie line).
pub fn cookie_from_paste(pasted: &str) -> Result<String, String> {
    let text = pasted.trim();
    if !text.is_empty() && !text.contains(['=', ';']) {
        return login::cookie_line(&format!("JSESSIONID={text}"));
    }
    login::cookie_line(text)
}

/// Whether a message of a check or a push is the words of a session that is over (XWIKI-050).
pub fn is_expired(message: &str) -> bool {
    message.contains(login::EXPIRED)
}

/// What the dialog says of a session that is made of JSESSIONID alone (XWIKI-109).
const HINT: &str = "Sign in to the wiki in your browser, open the developer tools (F12), the tab Storage (Firefox) or Application (Chrome), then Cookies and the address of the wiki, and copy the value of JSESSIONID. A JSESSIONID=… or a whole Cookie: line works too. A session made of JSESSIONID alone ends when the XWiki ends it; then paste the new one here. It goes into the system's keyring only.";

#[cfg(test)]
impl Dialog {
    /// A test pastes into the field.
    pub(crate) fn set_pasted(&mut self, text: &str) {
        self.pasted = Secret::new(text);
    }

    /// The field is empty.
    pub(crate) fn is_empty(&self) -> bool {
        self.pasted.is_empty()
    }
}

impl ShaleApp {
    /// Whether "Update cookie" can be offered: the export is on, the login is the browser session and the address is usable.
    pub(crate) fn xwiki_can_update_cookie(&self) -> bool {
        let xw = &self.vdata.settings.xwiki;
        xw.enabled && xw.login == LoginKind::Cookie && !xw.url.trim().is_empty() && crate::http_curl::check_url(xw.url.trim().trim_end_matches('/')).is_ok()
    }

    /// Open the dialog of "Update cookie" (XWIKI-107).
    pub(crate) fn open_update_cookie(&mut self) {
        if self.xwiki_can_update_cookie() {
            self.xwiki.cookie_dialog = Some(Dialog::default());
        }
    }

    /// The button "Update cookie" (XWIKI-109); `true` when it was clicked.
    pub(crate) fn update_cookie_button(&mut self, ui: &mut Ui) -> bool {
        let can = self.xwiki_can_update_cookie();
        let b = ui.add_enabled(can, egui::Button::new("Update cookie")).on_hover_text("Paste the JSESSIONID from your browser; it goes into the keyring and the connection is checked at once");
        let clicked = b.clicked();
        if clicked {
            self.open_update_cookie();
        }
        clicked
    }

    /// Store `pasted` for the server of the settings and check the connection (XWIKI-107, XWIKI-108).
    fn update_cookie_with(&mut self, pasted: &Secret) -> Result<(), String> {
        let url = self.vdata.settings.xwiki.url.trim().trim_end_matches('/').to_string();
        let line = zeroize::Zeroizing::new(cookie_from_paste(pasted.expose())?);
        if !crate::secrets::xwiki_cookie_store(&url, &line) {
            return Err("the cookie could not be put into the keyring (is one running?)".into());
        }
        self.xwiki.cookie_stored = None;
        self.xwiki.cookie_problem = None;
        self.xwiki.checked = None;
        self.start_xwiki_check();
        Ok(())
    }

    /// Every frame: the dialog of "Update cookie", when it is open.
    pub(crate) fn xwiki_cookie_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.xwiki.cookie_dialog.take() else { return };
        let running = self.busy.is_running(&XWIKI_CHECK);
        let checked = self.xwiki.checked.clone();
        let mut submit = false;
        let mut close = false;
        let r = crate::dialog::Dialog::new("xwiki-update-cookie", "Update cookie").width(460.0).show_with_footer(
            ctx,
            &mut d,
            |ui, d| {
                ui.label("Paste the JSESSIONID from your browser");
                crate::secrets::password_edit(ui, &mut d.pasted, "JSESSIONID value", 420.0);
                crate::theme::hint(ui, HINT);
                if let Some(e) = &d.problem {
                    crate::theme::problem(ui, format!("The cookie was not kept: {e}."));
                }
                if d.checking {
                    match (&checked, running) {
                        (_, true) => crate::theme::hint(ui, "Checking the connection…"),
                        (Some((when, Ok(answer))), false) => crate::theme::hint(ui, format!("Checked at {when}: {answer}.")),
                        (Some((when, Err(e))), false) => crate::theme::problem(ui, format!("Checking at {when} did not work: {e}")),
                        (None, false) => {}
                    }
                }
            },
            |ui, d| {
                ui.horizontal(|ui| {
                    if ui.add_enabled(!d.pasted.is_empty() && !running, egui::Button::new("Save and check")).clicked() {
                        submit = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            },
        );
        if submit {
            let pasted = std::mem::take(&mut d.pasted);
            match self.update_cookie_with(&pasted) {
                Ok(()) => {
                    d.problem = None;
                    d.checking = true;
                }
                Err(e) => d.problem = Some(e),
            }
        }
        if !close && !r.should_close() {
            self.xwiki.cookie_dialog = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: XWIKI-107
    #[test]
    fn xwiki_107_a_bare_value_is_a_jsessionid_and_the_other_forms_are_kept() {
        assert_eq!(cookie_from_paste("ABC123def").unwrap(), "JSESSIONID=ABC123def");
        assert_eq!(cookie_from_paste("  ABC123def \n").unwrap(), "JSESSIONID=ABC123def", "the ends are trimmed");
        assert_eq!(cookie_from_paste("JSESSIONID=ABC").unwrap(), "JSESSIONID=ABC");
        assert_eq!(cookie_from_paste("JSESSIONID=ABC; username=ada").unwrap(), "JSESSIONID=ABC; username=ada");
        assert_eq!(cookie_from_paste("Cookie: JSESSIONID=ABC; rememberme=x").unwrap(), "JSESSIONID=ABC; rememberme=x");
        // a value with a character a cookie cannot hold, an empty paste and a line break are refused, never repeated
        for bad in ["", "   ", "a\"b", "AB\nCD", "a,b"] {
            let e = cookie_from_paste(bad).unwrap_err();
            assert!(!e.contains("a\"b") && !e.contains("a,b"), "{e}");
        }
    }

    // spec: XWIKI-109
    #[test]
    fn xwiki_109_the_words_of_an_expired_session_are_known() {
        assert!(is_expired(login::EXPIRED));
        assert!(is_expired(&format!("the push stopped: {}", login::EXPIRED)));
        assert!(!is_expired("the user name or password is wrong"));
    }
}
