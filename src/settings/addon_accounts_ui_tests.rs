//! The accounts of an add-on on its own page below Settings → Add-ons (EXT-104, EXT-094, EXT-232), driven through the whole window: the form drawn from the
//! manifest's schema with a list of records as a table, a form that is refused with the reason, an account that is saved
//! (its secret in the keyring and not in the settings file), edited and removed. The add-ons are the fixture of
//! `extension::app::testkit`; `paper` has the manifest with a credential and an account schema.

use crate::app::{Options, SettingsTab, ShaleApp};
use crate::config::text::to_toml_with;
use crate::extension::accounts::model;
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
        let mut hl = Headless::new();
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

// spec: ZAM-015, EXT-104
#[test]
fn zam_015_the_preview_button_of_a_query_row_runs_in_the_background_and_shows_the_count_or_the_error() {
    let f = with_settings("acct-preview", PREVIEW_ACCOUNTS);
    let script = f.script.clone();
    script.answer("preview", vec![json!({"total": 3, "titles": ["A", "B", "C"], "summary": "3 tickets match. First: A; B; C."})]);
    let mut w = W::new("preview", f);
    w.app.cfg.enabled_addons = vec!["paper".to_string()];
    // a new account has the button on its row, but the token is kept for a saved account only: nothing is asked
    w.click("Add account");
    w.click("Add entry");
    w.app.addons_app.form_mut().unwrap().account.values.insert("queries".into(), json!([{"name": "VPN", "search": "tags:vpn"}]));
    assert!(w.shows("Preview"), "{:?}", w.hl.text);
    w.click("Preview");
    assert!(script.seen("invoke").is_empty(), "a new account asks nothing");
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

// spec: ZAM-002, ZAM-014, EXT-104, EXT-094
#[test]
fn zam_002_the_account_form_has_the_buttons_check_the_account_and_add_an_example_from_the_manifest() {
    let f = with_settings("acct-buttons", BUTTON_ACCOUNTS);
    let script = f.script.clone();
    let examples = json!([{"name": "By tag", "text": "tags:vpn"}, {"name": "By state", "text": "state.name:closed"}]);
    script.answer("examples", vec![json!({"records": {"list": "queries", "items": examples}}), json!({"records": {"list": "queries", "items": examples}}), json!({"records": {"list": "queries", "items": examples}})]);
    script.answer("check", vec![json!({"lines": ["Signed in as Julia Agent (julia), roles: Agent.", "The token may read tickets (ticket.agent)."]})]);
    let mut w = W::new("buttons", f);
    // a new account has both buttons, but the token is kept for a saved account only: nothing is asked
    w.click("Add account");
    assert!(w.shows("Check the account") && w.shows("Add an example"), "{:?}", w.hl.text);
    w.click("Check the account");
    w.click("Add an example");
    assert!(script.seen("invoke").is_empty() && w.rows_of_queries() == 0, "a new account asks nothing");
    w.click("Cancel");
    // a saved account
    let mut a = crate::extension::accounts::Account::new(&w.app.addons_app.manifest("paper").and_then(|m| m.account_schema).unwrap());
    (a.id, a.name, a.url) = ("acct".into(), "Support".into(), "https://helpdesk.example.com".into());
    model::upsert(&mut w.app.cfg.addons, "paper", a);
    w.click("Edit");
    // the check runs in the background and says what the add-on found
    w.click("Check the account");
    crate::ui_test_support::poll_until("the check", || w.shows("Check the account: Signed in as Julia Agent (julia), roles: Agent."));
    assert!(w.shows("The token may read tickets (ticket.agent)."), "{:?}", w.hl.text);
    let seen = script.seen("invoke");
    assert_eq!((seen.len(), seen[0]["action"].as_str(), seen[0]["account"].as_str()), (1, Some("check"), Some("acct")), "{seen:?}");
    // an example goes into the list, one more each time, and no example twice
    w.click("Add an example");
    crate::ui_test_support::poll_until("the first example", || w.rows_of_queries() == 1);
    assert_eq!(w.app.addons_app.form().unwrap().account.values["queries"][0], json!({"name": "By tag", "text": "tags:vpn"}));
    assert!(w.shows("Add an example: Added the example “By tag” to the list."), "{:?}", w.hl.text);
    w.click("Add an example");
    crate::ui_test_support::poll_until("the second example", || w.rows_of_queries() == 2);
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
    assert!(w.shows("Accounts of Paper") && w.shows("The accounts of Paper are managed in Settings → Paper."), "{:?}", w.hl.text);
    assert!(!w.shows("No Paper account yet.") && !w.shows("Add account"), "the account of the settings file is not offered: {:?}", w.hl.text);
    assert!(model::read(&w.app.cfg.addons, "paper").is_empty());
}
