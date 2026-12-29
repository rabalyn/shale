//! The accounts of an add-on on its own page below Settings → Add-ons (EXT-104, EXT-094, EXT-232), driven through the whole window: the form drawn from the
//! manifest's schema with a list of records as a table, a form that is refused with the reason, an account that is saved
//! (its secret in the keyring and not in the settings file), edited and removed. The add-ons are the fixture of
//! `extension::app::testkit`; `paper` has the manifest with a credential and an account schema.

use crate::app::{Options, SettingsTab, ShaleApp};
use crate::config::text::to_toml_with;
use crate::extension::accounts::{model, Account};
use crate::extension::app::testkit::{with_manifest, with_settings, Fixture, PAPER_ACCOUNTS};
use crate::secret::Secret;
use crate::ui_test_support::Headless;
use eframe::egui::PointerButton;
use serde_json::json;

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
    _fixture_dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str, f: Fixture) -> W {
        let dir = test_dir::TestDir::new(&format!("addon-accounts-{tag}"));
        std::fs::write(dir.join("A.md"), "# A\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        let Fixture { app: addons, dir: fixture_dir, .. } = f;
        app.addons_app = addons;
        // (the page of an add-on that is switched off is read-only, EXT-233: these tests change accounts)
        app.cfg.enabled_addons = vec!["paper".to_string()];
        let mut hl = Headless::new_held();
        hl.set_size(eframe::egui::Vec2::new(1500.0, 2400.0));
        hl.frames(&mut app, 4);
        app.open_settings(SettingsTab::addon("paper"));
        hl.frames(&mut app, 4);
        W { app, hl, dir, _fixture_dir: fixture_dir }
    }

    fn shows(&mut self, text: &str) -> bool {
        self.hl.frames(&mut self.app, 3);
        self.hl.text.iter().any(|(t, _)| t.contains(text))
    }

    fn click(&mut self, label: &str) {
        let r = self.hl.find_label(&mut self.app, label);
        self.hl.click(&mut self.app, r.left_center() + eframe::egui::vec2(8.0, 0.0), PointerButton::Primary);
        self.hl.frames(&mut self.app, 3);
    }

    fn rows_of_queries(&self) -> usize {
        self.app.addons_app.form().and_then(|f| f.account.values.get("queries")).and_then(|q| q.as_array()).map_or(0, Vec::len)
    }
}

// spec: EXT-104, EXT-094, ZAM-012, ZAM-001, ZAM-014
#[test]
fn ext_104_the_account_form_is_drawn_from_the_schema_and_adds_edits_and_removes_an_account() {
    let mut w = W::new("form", with_settings("acct-form", PAPER_ACCOUNTS));
    assert!(w.shows("Accounts of Paper") && w.shows("No Paper account yet."), "{:?}", w.hl.text);
    assert!(!w.shows("Accounts of Zammad"), "a shipped helper has no manifest, so no account form");
    w.click("Add account");
    for text in ["New account", "Name", "Address", "Folder", "Sync when Shale starts", "Sync every", "Token or password", "Queries", "Add entry", "Note"] {
        assert!(w.shows(text), "{text:?} is on the page: {:?}", w.hl.text);
    }
    // nothing typed: refused in words, nothing saved
    w.click("Save");
    assert!(w.shows("The account needs a name."), "{:?}", w.hl.text);
    assert!(model::read(&w.app.cfg.addons, "paper").is_empty() && w.app.addons_app.form().is_some());
    // a list of records is a table with add and remove
    assert_eq!(w.rows_of_queries(), 0);
    w.click("Add entry");
    assert_eq!(w.rows_of_queries(), 1);
    assert!(w.shows("Query name") && w.shows("Remove entry"), "{:?}", w.hl.text);
    w.click("Remove entry");
    assert_eq!(w.rows_of_queries(), 0);
    for _ in 0..5 {
        w.click("Add entry");
    }
    assert_eq!(w.rows_of_queries(), 5, "five entries is the most this list holds");
    w.click("Add entry");
    assert_eq!(w.rows_of_queries(), 5, "the button is disabled at the limit");
    // what the person typed
    {
        let f = w.app.addons_app.form_mut().unwrap();
        f.account.name = "Support".into();
        f.account.url = "https://helpdesk.example.com".into();
        f.account.values.insert("queries".into(), json!([{"name": "VPN", "paused": false}, {"name": "Open", "paused": true}]));
        f.account.values.insert("note".into(), json!("hello"));
        f.secrets.insert("token".into(), Secret::new("tok-ui-104"));
    }
    assert!(w.shows("Support"));
    w.click("Save");
    w.hl.settle(&mut w.app);
    w.hl.frames(&mut w.app, 3);
    let saved = model::read(&w.app.cfg.addons, "paper");
    assert_eq!(saved.len(), 1, "{:?}", w.hl.text);
    assert!(w.app.addons_app.form().is_none());
    let account = &saved[0];
    assert_eq!((account.name.as_str(), account.url.as_str()), ("Support", "https://helpdesk.example.com"));
    assert_eq!(account.values["queries"], json!([{"name": "VPN", "paused": false}, {"name": "Open", "paused": true}]));
    assert_eq!(account.values["note"], json!("hello"));
    // the secret is in the keyring and never in the settings file
    assert_eq!(crate::secrets::addon_secret("paper", &account.id, "token").unwrap().expose(), "tok-ui-104");
    let text = to_toml_with(&w.app.cfg, &w.app.addons_app.settings.registry());
    assert!(text.contains("[[addons.paper.accounts]]") && text.contains("[[addons.paper.accounts.queries]]") && !text.contains("tok-ui-104"), "{text}");
    // the first account makes this computer the one that syncs the vault
    // (the vault's settings name the computer: `addons.paper.sync-device`, EXT-105)
    let settings = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&w.dir)).unwrap_or_default();
    assert!(settings.contains("sync-device"), "{settings}");
    assert!(w.shows("Support") && w.shows("This computer syncs Paper in this vault."), "{:?}", w.hl.text);
    // edit, then leave the form
    w.click("Edit");
    assert!(w.app.addons_app.form().is_some_and(|f| f.editing) && w.shows("Edit the account") && w.shows("empty: keep the stored one"));
    w.click("Cancel");
    assert!(w.app.addons_app.form().is_none());
    // remove: the account and its secret go, nothing else
    let id = account.id.clone();
    // (the secret goes after a save that holds the accounts without this one in the settings file, CFG-096, #1547: from here on this window keeps a settings file of its own)
    let _settings = crate::config::testing::TestConfig::new("addon-accounts-remove");
    w.app.config_kept = true;
    w.click("Remove");
    assert!(model::read(&w.app.cfg.addons, "paper").is_empty());
    assert!(w.shows("No Paper account yet."));
    crate::extension::app::testkit::wait_for("the keyring entry to go", || crate::secrets::addon_secret("paper", &id, "token").is_none());
}

/// The tail of a manifest like Zammad's: the queries with a button on each row that invokes the action `preview` with the search, and a number.
const PREVIEW_ACCOUNTS: &str = "
[credential]
field = \"token\"
scheme = \"token\"
[[actions]]
id = \"preview\"
label = \"Preview a query\"
[account_schema]
[[account_schema.fields]]
id = \"queries\"
label = \"Queries\"
kind = \"list\"
[account_schema.fields.row_action]
action = \"preview\"
label = \"Preview\"
[account_schema.fields.row_action.params]
text = \"search\"
[[account_schema.fields.fields]]
id = \"name\"
label = \"Name\"
kind = \"text\"
[[account_schema.fields.fields]]
id = \"search\"
label = \"Search\"
kind = \"text\"
[[account_schema.fields]]
id = \"max_age_days\"
label = \"Age limit\"
kind = \"number\"
default = 0
";

// spec: ZAM-015, EXT-104, EXT-390
#[test]
fn zam_015_the_preview_button_of_a_query_row_runs_in_the_background_and_shows_the_count_or_the_error() {
    let f = with_settings("acct-preview", PREVIEW_ACCOUNTS);
    let script = f.script.clone();
    script.answer("preview", vec![json!({"total": 3, "titles": ["A", "B", "C"], "summary": "3 tickets match. First: A; B; C."})]);
    let mut w = W::new("preview", f);
    w.app.cfg.enabled_addons = vec!["paper".to_string()];
    // a new account has the button on its row, enabled (#1101 changed this: it was greyed out and said to save first); with no token typed the missing field
    // is named under the row and nothing is asked
    w.click("Add account");
    w.click("Add entry");
    {
        let f = w.app.addons_app.form_mut().unwrap();
        f.account.url = "https://helpdesk.example.com".into();
        f.account.values.insert("queries".into(), json!([{"name": "VPN", "search": "tags:vpn"}]));
    }
    assert!(w.shows("Preview"), "{:?}", w.hl.text);
    w.click("Preview");
    assert!(w.shows("VPN: Token or password is required."), "{:?}", w.hl.text);
    assert!(script.seen("invoke").is_empty(), "nothing is asked without a token");
    w.click("Cancel");
    // a saved account
    let mut a = crate::extension::accounts::Account::new(&w.app.addons_app.manifest("paper").and_then(|m| m.account_schema).unwrap());
    (a.id, a.name, a.url) = ("acct".into(), "Support".into(), "https://helpdesk.example.com".into());
    a.values.insert("queries".into(), json!([{"name": "VPN", "search": "tags:vpn"}]));
    a.values.insert("max_age_days".into(), json!(30));
    model::upsert(&mut w.app.cfg.addons, "paper", a);
    w.click("Edit");
    assert!(w.shows("Preview") && !w.shows("3 tickets match"), "{:?}", w.hl.text);
    w.click("Preview");
    // the answer comes in the background and is written under the row
    crate::ui_test_support::poll_until("the preview of the query", || w.shows("VPN: 3 tickets match. First: A; B; C."));
    let seen = script.seen("invoke");
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!((seen[0]["action"].as_str(), seen[0]["account"].as_str()), (Some("preview"), Some("acct")));
    assert_eq!(seen[0]["params"], json!({"text": "tags:vpn"}), "the parameters are the columns the manifest names");
    assert_eq!(seen[0]["record"]["max_age_days"], json!(30), "the account as the form holds it travels with it");
    // another text: the answer is of the old one and is not shown any more
    w.app.addons_app.form_mut().unwrap().account.values.insert("queries".into(), json!([{"name": "VPN", "search": "tags:vpn AND ("}]));
    assert!(!w.shows("3 tickets match"), "{:?}", w.hl.text);
    // a query that the server refuses: its own words, under the row
    script.refuse("preview", &["Unable to parse the search query"]);
    w.click("Preview");
    crate::ui_test_support::poll_until("the refusal", || w.shows("VPN: Unable to parse the search query"));
    assert_eq!(script.seen("invoke").len(), 2);
}

/// The tail of a manifest like Zammad's: the buttons of the form (`account`: the check and the examples) and the list the examples go into.
const BUTTON_ACCOUNTS: &str = "
[credential]
field = \"token\"
scheme = \"token\"
[[actions]]
id = \"check\"
label = \"Check the account\"
account = true
[[actions]]
id = \"examples\"
label = \"Add an example\"
account = true
[account_schema]
[[account_schema.fields]]
id = \"queries\"
label = \"Queries\"
kind = \"list\"
[[account_schema.fields.fields]]
id = \"name\"
label = \"Name\"
kind = \"text\"
[[account_schema.fields.fields]]
id = \"text\"
label = \"Search\"
kind = \"text\"
";

// spec: ZAM-002, ZAM-014, EXT-104, EXT-094, EXT-390
#[test]
fn zam_002_the_account_form_has_the_buttons_check_the_account_and_add_an_example_from_the_manifest() {
    let f = with_settings("acct-buttons", BUTTON_ACCOUNTS);
    let script = f.script.clone();
    let examples = json!([{"name": "By tag", "text": "tags:vpn"}, {"name": "By state", "text": "state.name:closed"}]);
    script.answer("examples", vec![json!({"records": {"list": "queries", "items": examples}}), json!({"records": {"list": "queries", "items": examples}}), json!({"records": {"list": "queries", "items": examples}})]);
    script.answer("check", vec![json!({"lines": ["Signed in as Julia Agent (julia), roles: Agent.", "The token may read tickets (ticket.agent)."]})]);
    let mut w = W::new("buttons", f);
    // a new account has both buttons, enabled (#1101 changed this: they were greyed out and said to save first); with no token typed the missing field is named
    // under the button and nothing is asked
    w.click("Add account");
    assert!(w.shows("Check the account") && w.shows("Add an example"), "{:?}", w.hl.text);
    w.app.addons_app.form_mut().unwrap().account.url = "https://helpdesk.example.com".into();
    w.click("Check the account");
    assert!(w.shows("Check the account: Token or password is required."), "{:?}", w.hl.text);
    w.click("Add an example");
    assert!(script.seen("invoke").is_empty() && w.rows_of_queries() == 0, "nothing is asked without a token");
    w.click("Cancel");
    // a saved account
    let mut a = crate::extension::accounts::Account::new(&w.app.addons_app.manifest("paper").and_then(|m| m.account_schema).unwrap());
    (a.id, a.name, a.url) = ("acct".into(), "Support".into(), "https://helpdesk.example.com".into());
    model::upsert(&mut w.app.cfg.addons, "paper", a);
    w.click("Edit");
    // the check runs in the background and says what the add-on found
    w.click("Check the account");
    crate::ui_test_support::poll_until("the check", || w.shows("Check the account: Signed in as Julia Agent (julia), roles: Agent."));
    // the next click comes when no job of the form is left: a click on a button of a form that is still working is not taken
    w.hl.settle(&mut w.app);
    assert!(w.shows("The token may read tickets (ticket.agent)."), "{:?}", w.hl.text);
    let seen = script.seen("invoke");
    assert_eq!((seen.len(), seen[0]["action"].as_str(), seen[0]["account"].as_str()), (1, Some("check"), Some("acct")), "{seen:?}");
    // an example goes into the list, one more each time, and no example twice
    w.click("Add an example");
    crate::ui_test_support::poll_until("the first example", || w.shows("Add an example: Added the example “By tag” to the list."));
    assert_eq!(w.rows_of_queries(), 1);
    w.hl.settle(&mut w.app);
    assert_eq!(w.app.addons_app.form().unwrap().account.values["queries"][0], json!({"name": "By tag", "text": "tags:vpn"}));
    assert!(w.shows("Add an example: Added the example “By tag” to the list."), "{:?}", w.hl.text);
    // the second call is held by the add-on: the clicks' frames are over before its answer is there, as on a slow machine. Only a frame takes an answer in, so the
    // wait draws one each time
    let (open, shut) = std::sync::mpsc::channel();
    *script.gate.lock().unwrap() = Some(shut);
    w.click("Add an example");
    assert_eq!(w.rows_of_queries(), 1, "the call is still running");
    open.send(()).unwrap();
    crate::ui_test_support::poll_until("the second example", || w.shows("Add an example: Added the example “By state” to the list."));
    assert_eq!(w.rows_of_queries(), 2);
    w.hl.settle(&mut w.app);
    w.click("Add an example");
    crate::ui_test_support::poll_until("all examples are in", || w.shows("All the examples are in the list already."));
    assert_eq!(w.rows_of_queries(), 2);
    // a refusal is shown in the add-on's own words
    script.refuse("check", &["Zammad refused the token."]);
    w.click("Check the account");
    crate::ui_test_support::poll_until("the refusal", || w.shows("Check the account: Zammad refused the token."));
}

/// The tail of a manifest whose list has two text columns, like Zammad's queries (a name and a search).
const TWO_TEXT_COLUMNS: &str = "
[credential]
field = \"token\"
scheme = \"token\"
[account_schema]
[[account_schema.fields]]
id = \"queries\"
label = \"Queries\"
kind = \"list\"
[[account_schema.fields.fields]]
id = \"name\"
label = \"Name\"
kind = \"text\"
[[account_schema.fields.fields]]
id = \"search\"
label = \"Search\"
kind = \"text\"
";

// spec: EXT-104
#[test]
fn ext_104_the_text_boxes_of_a_table_are_wide_enough_to_read_in_a_wide_and_in_a_narrow_window() {
    for (tag, width) in [("wide", 1500.0), ("narrow", 700.0)] {
        let mut w = W::new(&format!("width-{tag}"), with_settings(&format!("acct-width-{tag}"), TWO_TEXT_COLUMNS));
        w.hl.set_size(eframe::egui::Vec2::new(width, 2400.0));
        w.click("Add account");
        w.click("Add entry");
        let boxes = w.hl.text_boxes(&mut w.app);
        // the two boxes of the entry are the last ones (the account's own boxes are above them)
        let row: Vec<_> = boxes.iter().rev().take(2).collect();
        assert_eq!(row.len(), 2, "{boxes:?}");
        for b in &row {
            assert!(b.width() >= super::addon_accounts::MIN_CELL_WIDTH - 1.0, "{tag}: a box of {} points is too narrow to read: {boxes:?}", b.width());
        }
        if tag == "wide" {
            assert!(row.iter().all(|b| b.width() > 200.0), "a wide window gives the boxes the room: {boxes:?}");
        }
    }
}

// spec: EXT-284, EXT-104
#[test]
fn ext_284_a_chat_add_on_shows_where_its_accounts_are_managed_and_no_account_list_or_form() {
    // (a manifest whose families name the chat events is a chat add-on, EXT-162; its accounts are the chat's)
    let mut w = W::new("chat", with_manifest("acct-chat", "paper", "families = [\"chat_event\"]", PAPER_ACCOUNTS));
    assert!(w.shows("Accounts of Paper") && w.shows("The accounts of Paper are managed by the chat, not here."), "{:?}", w.hl.text);
    assert!(!w.shows("No Paper account yet.") && !w.shows("Add account"), "the account of the settings file is not offered: {:?}", w.hl.text);
    assert!(model::read(&w.app.cfg.addons, "paper").is_empty());
}

/// The tail of a manifest like Zammad's with all three buttons: the check and the examples of the form and the preview on each row of the queries.
const ALL_CALLS: &str = "
[credential]
field = \"token\"
scheme = \"token\"
[[actions]]
id = \"check\"
label = \"Check the account\"
account = true
[[actions]]
id = \"examples\"
label = \"Add an example\"
account = true
[[actions]]
id = \"preview\"
label = \"Preview a query\"
[account_schema]
[[account_schema.fields]]
id = \"queries\"
label = \"Queries\"
kind = \"list\"
[account_schema.fields.row_action]
action = \"preview\"
label = \"Preview\"
[account_schema.fields.row_action.params]
text = \"text\"
[[account_schema.fields.fields]]
id = \"name\"
label = \"Name\"
kind = \"text\"
[[account_schema.fields.fields]]
id = \"text\"
label = \"Search\"
kind = \"text\"
";

// spec: EXT-390, EXT-104, EXT-094, ZAM-002, ZAM-014, ZAM-015
#[test]
fn ext_390_an_unsaved_account_with_a_typed_token_checks_adds_an_example_and_previews_and_nothing_of_it_stays_behind() {
    let f = with_settings("acct-unsaved", ALL_CALLS);
    let (script, made) = (f.script.clone(), f.made.clone());
    let examples = json!([{"name": "By tag", "text": "tags:vpn"}]);
    script.answer("check", vec![json!({"lines": ["Signed in as Julia Agent (julia)."]})]);
    script.answer("examples", vec![json!({"records": {"list": "queries", "items": examples}})]);
    script.answer("preview", vec![json!({"summary": "3 tickets match."})]);
    let mut w = W::new("unsaved", f);
    w.click("Add account");
    let id = {
        let f = w.app.addons_app.form_mut().unwrap();
        (f.account.name, f.account.url) = ("Support".into(), "https://helpdesk.example.com".into());
        f.secrets.insert("token".into(), Secret::new("tok-unsaved-390"));
        f.account.id.clone()
    };
    w.click("Check the account");
    crate::ui_test_support::poll_until("the check", || w.shows("Check the account: Signed in as Julia Agent (julia)."));
    w.click("Add an example");
    crate::ui_test_support::poll_until("the example", || w.shows("Added the example") && w.rows_of_queries() == 1);
    w.click("Preview");
    let form = w.app.addons_app.form().unwrap();
    let (_, _, asked) = w.app.addons_app.row_request("queries", 0).unwrap();
    assert_ne!(form.row_state("queries", 0, Some(&asked)), crate::extension::accounts::form::RowState::Idle, "the preview button received the click: {:?}", w.hl.text);
    crate::ui_test_support::poll_until("the preview", || w.shows("By tag: 3 tickets match."));
    // three calls, each in a helper of its own; the add-on that runs all the time never got one
    let seen = script.seen("invoke");
    assert_eq!(seen.iter().map(|s| s["action"].as_str().unwrap_or_default()).collect::<Vec<_>>(), ["check", "examples", "preview"], "{seen:?}");
    assert_eq!(seen[2]["params"], json!({"text": "tags:vpn"}));
    assert!(seen.iter().all(|s| s["account"].as_str() == Some(id.as_str()) && s["record"]["name"].as_str() == Some("Support")), "the account as the form holds it: {seen:?}");
    assert_eq!(made.lock().unwrap().len(), 3);
    assert!(w.app.addons_app.status("paper").is_none(), "the running add-on was never started for them");
    // nothing stays behind: not in the settings, not in the keyring, and no request the add-on got has the token
    assert!(model::read(&w.app.cfg.addons, "paper").is_empty());
    assert!(crate::secrets::addon_secret("paper", &id, "token").is_none());
    assert!(!format!("{:?}", script.seen.lock().unwrap()).contains("tok-unsaved-390"));
    let text = to_toml_with(&w.app.cfg, &w.app.addons_app.settings.registry());
    assert!(!text.contains("tok-unsaved-390") && !text.contains(&id), "{text}");
}

/// The tail of a manifest like CalDAV's: the credential is the login of the registry, and the check is a button of the form.
const LOGIN_CHECK: &str = "
[credential]
field = \"login\"
scheme = \"basic\"
user_field = \"login\"
[[actions]]
id = \"check\"
label = \"Check the account\"
account = true
[account_schema]
[[account_schema.fields]]
id = \"login\"
label = \"Server and login\"
kind = \"login\"
required = true
";

// spec: EXT-390, EXT-194, CAL-019
#[test]
fn ext_390_the_check_of_an_account_with_a_login_uses_the_login_chosen_in_the_form_and_says_when_none_is() {
    let f = with_manifest("acct-login", "paper", "families = [\"icalendar\"]", LOGIN_CHECK);
    // (a calendar add-on speaks the features that its calls announce)
    f.script.features.lock().unwrap().extend(["item-versions", "item-write", "collection-discovery"].map(String::from));
    let (script, made) = (f.script.clone(), f.made.clone());
    script.answer("check", vec![json!({"summary": "The server has 2 calendars."})]);
    let mut w = W::new("login", f);
    w.app.cfg.logins.push(crate::logins::Login { id: "ui390-work".into(), name: "Work server".into(), url: "https://dav.ui390.example".into(), user: "ada".into() });
    w.click("Add account");
    w.app.addons_app.form_mut().unwrap().account.name = "Calendars".into();
    // no login chosen: said, and nothing starts
    w.click("Check the account");
    assert!(w.shows("Check the account: Server and login is required."), "{:?}", w.hl.text);
    assert!(made.lock().unwrap().is_empty() && script.seen("invoke").is_empty());
    // the login the form has chosen: the add-on is told its address and name, never the password
    w.app.addons_app.form_mut().unwrap().account.values.insert("login".into(), json!("ui390-work"));
    w.click("Check the account");
    crate::ui_test_support::poll_until("the check", || w.shows("Check the account: The server has 2 calendars."));
    let seen = script.seen("invoke");
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!((seen[0]["record"]["login"].as_str(), seen[0]["record"]["login_name"].as_str(), seen[0]["record"]["url"].as_str()), (Some("ui390-work"), Some("Work server"), Some("https://dav.ui390.example")), "{seen:?}");
    assert!(model::read(&w.app.cfg.addons, "paper").is_empty());
}

// spec: FRG-302, FRG-290, FRG-139
#[test]
fn frg_302_a_value_the_form_has_no_field_for_survives_an_edit_so_the_favourites_are_not_lost() {
    let mut w = W::new("kept", with_settings("acct-kept", PAPER_ACCOUNTS));
    let mut account = Account { id: "a1".into(), name: "Home".into(), url: "https://h.example".into(), folder: String::new(), sync_on_start: false, sync_hours: 0, values: Default::default() };
    account.values.insert("repos".into(), json!([{"name": "o/a"}]));
    model::upsert(&mut w.app.cfg.addons, "paper", account);
    w.click("Edit");
    w.app.addons_app.form_mut().expect("the form is open").account.name = "Renamed".into();
    w.click("Save");
    w.hl.settle(&mut w.app);
    w.hl.frames(&mut w.app, 3);
    let saved = model::read(&w.app.cfg.addons, "paper");
    assert_eq!(saved.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Renamed"], "{:?}", w.hl.text);
    assert_eq!(saved[0].values.get("repos"), Some(&json!([{"name": "o/a"}])));
}

/// The tail of the manifest of an add-on that only answers, with a help under its secret.
const LINK_ONLY_ACCOUNTS: &str = "
[credential]
field = \"token\"
scheme = \"token\"
[account_schema]
sync = false
[[account_schema.fields]]
id = \"token\"
label = \"API token\"
kind = \"secret\"
help = \"A token that may only read.\"
";

// spec: EXT-456, EXT-104, EXT-232
#[test]
fn ext_456_the_form_of_an_add_on_that_never_syncs_has_no_sync_and_no_folder() {
    let mut w = W::new("never-syncs", with_manifest("acct-never-syncs", "paper", "name = \"PaperBox\"", LINK_ONLY_ACCOUNTS));
    assert!(w.shows("Accounts of PaperBox") && w.shows("No PaperBox account yet."), "{:?}", w.hl.text);
    w.click("Add account");
    for text in ["New account", "Address", "API token", "A token that may only read.", "It is kept in the system keyring"] {
        assert!(w.shows(text), "{text:?} is on the page: {:?}", w.hl.text);
    }
    for text in ["The folder is below the addons folder", "Sync when Shale starts", "Sync every", "Sync now", "Sync on this computer", "computer syncs"] {
        assert!(!w.shows(text), "{text:?} is not on the page: {:?}", w.hl.text);
    }
    {
        let f = w.app.addons_app.form_mut().unwrap();
        f.account.name = "Box".into();
        f.account.url = "https://box.example.com".into();
        f.secrets.insert("token".into(), Secret::new("tok-ui-453"));
    }
    w.click("Save");
    w.hl.settle(&mut w.app);
    w.hl.frames(&mut w.app, 3);
    assert_eq!(model::read(&w.app.cfg.addons, "paper").len(), 1, "{:?}", w.hl.text);
    assert!(w.shows("Box") && w.shows("Remove"));
    for text in ["Sync now", "Cancel sync", "Sync on this computer", "computer syncs"] {
        assert!(!w.shows(text), "{text:?} is not on the page: {:?}", w.hl.text);
    }
    let settings = std::fs::read_to_string(crate::vault_state::VaultData::settings_path(&w.dir)).unwrap_or_default();
    assert!(!settings.contains("sync-device"), "nothing is synced, so no computer is the one that syncs: {settings}");
}
