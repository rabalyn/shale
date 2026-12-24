//! The bar of a note that goes to a sink (XWIKI-103 to XWIKI-109, #1174, #1175): under the toolbars of a note that the sink's rules choose, the push state
//! (N, M, !, D, from the marks of the file list), "Check the connection", "Open page" (the address the add-on put into its status, shown only when it passes
//! [`shown_url`](shale_source_protocol::shown_url)) and, for a sink with the cookie login, "Update cookie". The same actions are in the note's ⋯ menu and are
//! definable keys. **The host knows no add-on**: the name is the manifest's, the cookie's name for a bare paste is the manifest's too (`bare_name` of the
//! `cookie` property of the settings schema, with `paste_help` as the words of the dialog), and the cookie goes where Settings puts it, the keyring entry
//! `shale-addon/<add-on>/<sink>/cookie` (EXT-135). "Publish this note" (XWIKI-104) pushes this note alone: the same job as a full push, with `only` set to the note's key (EXT-151).

use super::sink_marks::Target;
use crate::app::ShaleApp;
use crate::extension::sink::net;
use crate::extension::sink::state::{key_of, Finished};
use crate::push_status::look::look;
use crate::push_status::marks::Note;
use crate::secret::Secret;
use crate::sinks::{homes, new_note};
use crate::theme;
use eframe::egui::{self, RichText, Ui};
use serde_json::Value;
use shale_source_protocol::{shown_url, SinkChecked, SinkDecl, SinkLogin};
use std::path::{Path, PathBuf};

/// What the bar, the ⋯ menu and the keys can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Check,
    Open,
    Cookie,
    /// push this note alone (XWIKI-104)
    Publish,
    /// the page of this note is refused: the window that overwrites it on purpose (XWIKI-129)
    Overwrite,
}

/// What the dialog says when the manifest gives no words of its own.
const PASTE_HELP: &str = "Sign in in your browser, copy the cookie of the session and paste it here. It goes into the system's keyring only.";

/// The state of the dialog of "Update cookie", in `ShaleApp::sink_marks`.
#[derive(Default)]
pub struct CookieDialog {
    open: Option<Open>,
}

struct Open {
    addon: String,
    decl: SinkDecl,
    /// what was pasted; it goes to the keyring and nowhere else
    pasted: Secret,
    /// why the paste was not kept (never repeats it)
    problem: Option<String>,
    /// the paste was stored and the check was started: the dialog shows its result
    checking: bool,
}

/// A text of the `cookie` property of the settings schema that the manifest gives (`bare_name`, `paste_help`).
fn cookie_text<'a>(decl: &'a SinkDecl, key: &str) -> Option<&'a str> {
    decl.settings_schema.as_ref()?.get("properties")?.get("cookie")?.get(key)?.as_str().filter(|t| !t.is_empty())
}

/// The cookie line of what was pasted (XWIKI-107): a bare value (no `=` and no `;`) is the value of the cookie that the manifest names (`bare_name`);
/// anything else is kept as it is, and `net::store_secret` cleans and checks it (`name=value`, a whole `Cookie:` line).
pub fn cookie_from_paste(bare_name: Option<&str>, pasted: &str) -> String {
    let text = pasted.trim();
    match bare_name {
        Some(name) if !text.is_empty() && !text.contains(['=', ';']) => format!("{name}={text}"),
        _ => text.to_string(),
    }
}

/// Whether the sink takes the cookie login in these settings and keeps its secret (the bar offers "Update cookie" then).
fn cookie_offered(t: &Target) -> bool {
    matches!(net::login_of(&t.decl, &t.mine.values), Ok(SinkLogin::Cookie)) && t.decl.secret_fields().iter().any(|f| f == SinkLogin::Cookie.secret_field())
}

/// The origin of the sink's configured server (`https://host[:port]`, or `http://` of this computer): the same typed origin as the cookie jar of the host
/// keeps (EXT-135). `None` when no address is set or it may not be used to talk to the server.
fn server_origin(t: &Target) -> Option<String> {
    let typed = t.decl.net_origin_field().and_then(|f| t.mine.values.get(&f).and_then(Value::as_str).map(str::to_string))?;
    net::origin_of(&typed).ok()
}

/// Whether the address of the sink's settings may be used to talk to it.
fn usable(t: &Target) -> bool {
    server_origin(t).is_some()
}

/// Whether `url`, an address that the add-on wrote into its status, may be opened from the bar (XWIKI-106): it passes `shown_url` (https, or `http://` of
/// this computer, no login in it, no space or control character) and is on the origin of the sink's own server (`server`). An address on another host, another
/// port or with another scheme, and any other kind of address (`javascript:`, `file:`, `data:`), is not.
pub(crate) fn on_server(server: Option<&str>, url: &str) -> bool {
    let Some(server) = server else { return false };
    shown_url(url) && net::origin_of(url).is_ok_and(|o| o.eq_ignore_ascii_case(server))
}

/// The address of the page of `note` that the bar may open (XWIKI-106).
fn page_of(t: &Target, note: &Note) -> Option<String> {
    note.url.clone().filter(|u| on_server(server_origin(t).as_deref(), u))
}

/// The words of the dialog as plain text: the manifest's `paste_help` without any control character (the host has checked it at install, EXT-140).
fn plain_help(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

/// One home of the list of XWIKI-162: its folder, and after an arrow what its row says besides (the target).
fn home_label(home: &Path, detail: &str) -> String {
    let folder = crate::vault::rel_to_string(home);
    if detail.is_empty() {
        folder
    } else {
        format!("{folder} → {detail}")
    }
}

impl ShaleApp {
    /// The sink and the mark of the note `rel`, when it goes to the sink (XWIKI-103): the sink is on for this vault and the rules choose the note (the marks say
    /// so: a note they do not choose is grey, a note outside the home folder has no mark).
    fn sink_note_of(&self, rel: &Path) -> Option<(Target, Note)> {
        let note = self.tree.marks.notes.get(rel).filter(|n| !matches!(n.mark, crate::push_status::marks::Mark::Grey | crate::push_status::marks::Mark::Outside))?;
        Some((self.marked_sink()?, note.clone()))
    }

    /// Do `act` for the note `rel` (the bar, the ⋯ menu and the keys all come here).
    pub(crate) fn sink_note_act(&mut self, act: Act, rel: &Path) {
        let Some((t, note)) = self.sink_note_of(rel) else { return };
        match act {
            Act::Check if usable(&t) => self.start_sink_check(&t.addon, &t.decl.id),
            Act::Open => {
                if let Some(url) = page_of(&t, &note) {
                    if let Err(e) = crate::opener::open_url(&url) {
                        self.toast(format!("The page could not be opened: {e}"));
                    }
                }
            }
            Act::Publish if usable(&t) => self.sink_publish(&t.addon, &t.decl.id, Some(vec![crate::vault::rel_to_string(rel)])),
            Act::Overwrite if usable(&t) => self.sink_overwrite_window(&t.addon, &t.decl.id, vec![crate::vault::rel_to_string(rel)]),
            Act::Cookie if cookie_offered(&t) && usable(&t) => self.sink_marks.cookie.open = Some(Open { addon: t.addon, decl: t.decl, pasted: Secret::default(), problem: None, checking: false }),
            _ => {}
        }
    }

    /// The sink and its home folders (each with what its row says besides, the target) when the open note `rel` has the sink's note property (true or
    /// false) and lies outside every home folder, none of which is the top of the vault (XWIKI-157, XWIKI-160): such a note is never published. A note in
    /// any home, or a sink with no home, is not this.
    fn outside_of(&self, rel: &Path) -> Option<(Target, Vec<(PathBuf, String)>)> {
        let t = self.marked_sink()?;
        let property = t.decl.note_property.clone()?;
        let rows = homes::rows_of_decl(&t.decl, &t.mine.values);
        let homes: Vec<PathBuf> = rows.iter().map(|(home, _)| home.clone()).collect();
        if homes.is_empty() || homes::holds(&homes, rel) || crate::vault::kind_of(rel) != crate::vault::FileKind::Note {
            return None;
        }
        let doc = self.notes.get(rel)?;
        new_note::has_key(&doc.text, &property).then_some((t, rows))
    }

    /// The bar of a note that carries the sink's property but lies outside the home folder (XWIKI-157): it says so and moves the note into the home. With one
    /// home the button moves it at once; with several it opens a short list of the homes (the folder and what its row says, the target) and the note goes
    /// into the one chosen (XWIKI-162).
    fn outside_bar(&mut self, ui: &mut Ui, rel: &Path, t: &Target, homes: &[(PathBuf, String)]) {
        let mut chosen: Option<PathBuf> = None;
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(t.source.clone()).small().color(theme::palette().muted));
            ui.label("Outside the home folder, not published");
            if let [(home, _)] = homes {
                if ui.button("Move into the home folder").on_hover_text(format!("Moves the note into “{}”; it is published from there once its property says so", crate::vault::rel_to_string(home))).clicked() {
                    chosen = Some(home.clone());
                }
            } else {
                let menu = ui.menu_button("Move into the home folder", |ui| {
                    for (home, detail) in homes {
                        if ui.button(home_label(home, detail)).clicked() {
                            chosen = Some(home.clone());
                            ui.close();
                        }
                    }
                });
                menu.response.on_hover_text("Choose the home folder to move the note into; it is published from there once its property says so");
            }
        });
        if let Some(home) = chosen {
            if let Err(e) = self.start_move(rel, &home) {
                self.toast(format!("Could not move: {e}"));
            }
        }
    }

    /// The bar under the toolbars of the note `rel` (XWIKI-103): nothing for a note that does not go to a sink.
    pub(crate) fn sink_note_bar(&mut self, ui: &mut Ui, rel: &Path) {
        let Some((t, note)) = self.sink_note_of(rel) else {
            if let Some((t, homes)) = self.outside_of(rel) {
                self.outside_bar(ui, rel, &t, &homes);
            }
            return;
        };
        let key = key_of(&t.addon, &t.decl.id);
        let (usable, checking, cookie) = (usable(&t), self.addons_app.sinks.checking(&key), cookie_offered(&t));
        let pushing = self.addons_app.sinks.pushing(&key).is_some();
        let mut act = None;
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            let p = theme::palette();
            ui.label(RichText::new(t.source.clone()).small().color(p.muted));
            let l = look(&p, note.mark);
            if !l.letter.is_empty() {
                ui.label(RichText::new(l.letter).strong().color(l.ink)).on_hover_text(if note.text.is_empty() { note.mark.words(&t.source) } else { format!("{}: {}", note.mark.words(&t.source), note.text) });
            }
            if ui.add_enabled(usable && !checking, egui::Button::new("Check the connection")).on_hover_text(format!("Ask {} who is signed in", t.source)).clicked() {
                act = Some(Act::Check);
            }
            if ui.add_enabled(usable && !pushing, egui::Button::new("Publish this note")).on_hover_text(format!("Send this note alone to {}, with the same checks as a push of the whole vault", t.source)).clicked() {
                act = Some(Act::Publish);
            }
            if note.mark == crate::push_status::marks::Mark::Refused
                && usable
                && !pushing
                && crate::extension::sink::review::offered(&t.decl)
                && ui.button(format!("Overwrite in {}…", t.source)).on_hover_text("Shows what is in the page now against what Shale would write; nothing is ticked").clicked()
            {
                act = Some(Act::Overwrite);
            }
            if let Some(url) = page_of(&t, &note) {
                if ui.button("Open page").on_hover_text(url).clicked() {
                    act = Some(Act::Open);
                }
            }
            if cookie && ui.add_enabled(usable, egui::Button::new("Update cookie")).on_hover_text("Paste the session cookie from your browser; it goes into the keyring and the connection is checked at once").clicked() {
                act = Some(Act::Cookie);
            }
        });
        // what the last check found (XWIKI-109: the way out of an ended session is next to the words)
        if checking {
            theme::hint(ui, "Checking the connection…");
        } else if let Some(Finished { at, result, .. }) = self.addons_app.sinks.checked.get(&key) {
            let failed = match result {
                Ok(SinkChecked { ok: true, text }) => {
                    theme::hint(ui, format!("{at}: {text}"));
                    false
                }
                Ok(c) => {
                    theme::problem(ui, format!("{at}: {}", c.text));
                    true
                }
                Err(why) => {
                    theme::problem(ui, format!("{at}: {why}"));
                    true
                }
            };
            if failed && cookie && usable && ui.button("Update cookie").clicked() {
                act = Some(Act::Cookie);
            }
        }
        if let Some(act) = act {
            self.sink_note_act(act, rel);
        }
    }

    /// The entries of the ⋯ menu of a note (XWIKI-106); nothing for a note that does not go to a sink. Returns the action chosen.
    pub(crate) fn sink_note_menu_entries(&mut self, ui: &mut Ui, rel: &Path) -> Option<Act> {
        let (t, note) = self.sink_note_of(rel)?;
        let usable = usable(&t);
        let mut act = None;
        ui.separator();
        if ui.add_enabled(usable, egui::Button::new(format!("Check the {} connection", t.source))).clicked() {
            act = Some(Act::Check);
        }
        let idle = self.addons_app.sinks.pushing(&key_of(&t.addon, &t.decl.id)).is_none();
        if ui.add_enabled(usable && idle, egui::Button::new(format!("Publish this note to {}", t.source))).clicked() {
            act = Some(Act::Publish);
        }
        if page_of(&t, &note).is_some() && ui.button(format!("Open in {}", t.source)).clicked() {
            act = Some(Act::Open);
        }
        if cookie_offered(&t) && ui.add_enabled(usable, egui::Button::new("Update cookie…")).clicked() {
            act = Some(Act::Cookie);
        }
        if act.is_some() {
            ui.close();
        }
        act
    }

    /// Store `line` as the cookie of the sink of `d` and check the connection (XWIKI-107, XWIKI-108).
    fn sink_store_cookie(&mut self, d: &Open, line: &str) -> Result<(), String> {
        let field = SinkLogin::Cookie.secret_field();
        net::store_secret(&d.addon, &d.decl, field, line)?;
        let key = key_of(&d.addon, &d.decl.id);
        let slot = format!("{key}/{field}");
        self.addons_app.sinks.stored.insert(slot.clone(), true);
        self.addons_app.sinks.problems.remove(&slot);
        self.addons_app.sinks.checked.remove(&key);
        self.start_sink_check(&d.addon, &d.decl.id);
        Ok(())
    }

    /// Every frame: the dialog of "Update cookie", when it is open.
    pub(crate) fn sink_cookie_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.sink_marks.cookie.open.take() else { return };
        let key = key_of(&d.addon, &d.decl.id);
        let running = self.addons_app.sinks.checking(&key);
        let finished = self.addons_app.sinks.checked.get(&key).map(|f| (f.at.clone(), f.result.clone()));
        let help = plain_help(cookie_text(&d.decl, "paste_help").unwrap_or(PASTE_HELP));
        let (mut submit, mut close) = (false, false);
        let r = crate::dialog::Dialog::new("sink-update-cookie", "Update cookie").width(460.0).show_with_footer(
            ctx,
            &mut d,
            |ui, d| {
                ui.label("Paste the session cookie from your browser");
                crate::secrets::password_edit(ui, &mut d.pasted, "cookie value", 420.0);
                theme::hint(ui, help.clone());
                if let Some(e) = &d.problem {
                    theme::problem(ui, format!("The cookie was not kept: {e}."));
                }
                if d.checking {
                    match (&finished, running) {
                        (_, true) => drop(theme::hint(ui, "Checking the connection…")),
                        (Some((when, Ok(c))), false) if c.ok => drop(theme::hint(ui, format!("Checked at {when}: {}.", c.text))),
                        (Some((when, Ok(c))), false) => drop(theme::problem(ui, format!("Checking at {when} did not work: {}", c.text))),
                        (Some((when, Err(e))), false) => drop(theme::problem(ui, format!("Checking at {when} did not work: {e}"))),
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
            let line = zeroize::Zeroizing::new(cookie_from_paste(cookie_text(&d.decl, "bare_name"), d.pasted.expose()));
            d.pasted = Secret::default();
            match self.sink_store_cookie(&d, &line) {
                Ok(()) => {
                    d.problem = None;
                    d.checking = true;
                }
                Err(e) => d.problem = Some(e),
            }
        }
        if !close && !r.should_close() {
            self.sink_marks.cookie.open = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension::sink::testkit::decl;
    use serde_json::json;

    // spec: XWIKI-107
    #[test]
    fn sink_bar_107_a_bare_value_is_the_cookie_the_manifest_names_and_the_other_forms_are_kept() {
        assert_eq!(cookie_from_paste(Some("SID"), "ABC123def"), "SID=ABC123def");
        assert_eq!(cookie_from_paste(Some("SID"), "  ABC123def \n"), "SID=ABC123def", "the ends are trimmed");
        assert_eq!(cookie_from_paste(Some("SID"), "SID=ABC; user=ada"), "SID=ABC; user=ada");
        assert_eq!(cookie_from_paste(Some("SID"), "Cookie: SID=ABC"), "Cookie: SID=ABC");
        assert_eq!(cookie_from_paste(None, "ABC"), "ABC", "no name in the manifest: nothing is added");
        // what the keyring takes is cleaned by the host's own rule; a bare value with a character a cookie cannot hold is refused
        assert_eq!(net::clean_cookie(&cookie_from_paste(Some("SID"), "ABC")).unwrap(), "SID=ABC");
        assert_eq!(net::clean_cookie(&cookie_from_paste(Some("SID"), "Cookie: SID=ABC; x=y")).unwrap(), "SID=ABC; x=y");
        for bad in ["", "   ", "a\"b", "AB\nCD", "a,b"] {
            assert!(net::clean_cookie(&cookie_from_paste(Some("SID"), bad)).is_err(), "{bad:?}");
        }
    }

    // spec: XWIKI-109
    #[test]
    fn sink_bar_109_the_words_and_the_bare_name_of_the_dialog_are_the_manifests() {
        let mut sink = decl();
        sink.settings_schema = Some(json!({"type": "object", "properties": {"cookie": {"type": "string", "secret": true, "bare_name": "SID", "paste_help": "Copy SID."}}}));
        assert_eq!(cookie_text(&sink, "bare_name"), Some("SID"));
        assert_eq!(cookie_text(&sink, "paste_help"), Some("Copy SID."));
        assert_eq!(cookie_text(&sink, "missing"), None);
        sink.settings_schema = None;
        assert_eq!(cookie_text(&sink, "bare_name"), None);
    }

    // spec: XWIKI-106
    #[test]
    fn sink_bar_106_only_an_address_on_the_servers_own_origin_is_opened() {
        let server = Some("https://wiki.example.org");
        assert!(on_server(server, "https://wiki.example.org/bin/view/Space/Note/"));
        assert!(on_server(server, "https://WIKI.example.org/bin/view/Space/Note/"), "the host is not case sensitive");
        assert!(on_server(Some("http://127.0.0.1:8080"), "http://127.0.0.1:8080/bin/view/A/"), "this computer over plain http");
        for foreign in [
            "https://evil.example.org/bin/view/Space/Note/",
            "https://wiki.example.org.evil.example/x",
            "https://wiki.example.org:8443/x",
            "http://wiki.example.org/x",
            "https://user:pw@wiki.example.org/x",
            "https://wiki.example.org/a b",
            "javascript:alert(1)",
            "javascript://wiki.example.org/%0aalert(1)",
            "file:///etc/passwd",
            "data:text/html,x",
            "ftp://wiki.example.org/x",
            "",
        ] {
            assert!(!on_server(server, foreign), "{foreign:?} is dropped");
        }
        assert!(!on_server(None, "https://wiki.example.org/x"), "no server set: nothing is opened");
    }

    // spec: XWIKI-107
    #[test]
    fn sink_bar_107_a_pasted_set_cookie_line_is_cleaned_before_it_is_stored_and_a_refused_one_is_kept_nowhere() {
        use crate::extension::sink::testkit::ADDON;
        let mut sink = decl();
        sink.id = "bar-store".into();
        let paste = "JSESSIONID=abc123; Path=/wiki; Expires=Wed, 21 Oct 2026 07:28:00 GMT; Secure; HttpOnly; SameSite=Lax";
        net::store_secret(ADDON, &sink, "cookie", &cookie_from_paste(Some("JSESSIONID"), paste)).unwrap();
        assert_eq!(crate::secrets::addon_secret(ADDON, "bar-store", "cookie").unwrap().expose(), "JSESSIONID=abc123", "the attributes are not kept");
        // a bare value gets the manifest's name; a refused paste leaves the stored cookie as it was and never repeats itself
        net::store_secret(ADDON, &sink, "cookie", &cookie_from_paste(Some("JSESSIONID"), "  def456 ")).unwrap();
        assert_eq!(crate::secrets::addon_secret(ADDON, "bar-store", "cookie").unwrap().expose(), "JSESSIONID=def456");
        let why = net::store_secret(ADDON, &sink, "cookie", &cookie_from_paste(Some("JSESSIONID"), "ghi\u{1b}[31m789")).unwrap_err();
        assert!(!why.contains("ghi") && !why.contains("789"), "{why}");
        let long = net::store_secret(ADDON, &sink, "cookie", &cookie_from_paste(Some("JSESSIONID"), &"x".repeat(4000))).unwrap_err();
        assert!(!long.contains("xxxx"), "{long}");
        assert_eq!(crate::secrets::addon_secret(ADDON, "bar-store", "cookie").unwrap().expose(), "JSESSIONID=def456", "a refused paste changes nothing");
    }

    // spec: XWIKI-109
    #[test]
    fn sink_bar_109_the_help_of_the_dialog_is_shown_as_plain_text() {
        assert_eq!(plain_help("Copy the value.\nThen paste.\u{1b}[0m"), "Copy the value.Then paste.[0m");
    }
}
