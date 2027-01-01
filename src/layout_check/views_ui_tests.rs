//! The table of views the layout check looks at, in the whole window, each under every condition
//! (DEV-240). A group of views is one test, so that nextest runs the groups side by side. The mail and
//! feeds toolbars, the card of a feed post and the card beside a link list are checked in the harnesses
//! of those features.

use super::{Look, CONDITIONS};
use crate::app::{LeftPanel, Modal, Options, RightPanel, SettingsTab, ShaleApp, View};
use crate::calendar::ui::CalAction;
use crate::ui_test_support::Headless;
use std::path::{Path, PathBuf};

const START: &str = "Start here.md";
/// A note without links and without a date, for the hints of the graph panel.
const LONELY: &str = "Lonely.md";

struct Stage {
    app: ShaleApp,
    hl: Headless,
    _dirs: [test_dir::TestDir; 2],
}

type Open = Box<dyn Fn(&mut Stage)>;

fn view(name: impl Into<String>, open: impl Fn(&mut Stage) + 'static) -> (String, Open) {
    (name.into(), Box::new(open))
}

/// The user guide as the vault, a note without links and a local calendar of the test's own.
fn stage(tag: &str) -> Stage {
    let dir = test_dir::TestDir::new(&format!("layout-{tag}"));
    let calendars = test_dir::TestDir::new(&format!("layout-cal-{tag}"));
    crate::userguide::write_demo_vault(&dir).unwrap();
    std::fs::write(dir.join(LONELY), "Nothing points here.\n").unwrap();
    let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
    app.calendar.local_dir = calendars.to_path_buf();
    app.calendar.trash_dir = calendars.join(".trash");
    let source = app.calendar.new_local_source("Calendar", &[]);
    app.cfg.calendars = vec![source.clone()];
    app.calendar.set_sources(vec![source]);
    let mut s = Stage { app, hl: Headless::new_held(), _dirs: [dir, calendars] };
    s.hl.settle(&mut s.app);
    s
}

/// The window as it starts: no dialog or list open, the start note in the tab, both sidebars.
fn reset(app: &mut ShaleApp) {
    app.modal = None;
    app.notify.popup_open = false;
    app.side.left = LeftPanel::Files;
    (app.cfg.show_left, app.cfg.show_right) = (true, true);
    app.search.form_open = false;
    app.search.query.clear();
    let active = app.tabbar.active;
    app.tabbar.tabs[active].reading = false;
    app.open(Path::new(START), false);
}

/// Every view under every condition; all findings of the group at once.
fn check(tag: &str, views: &[(String, Open)]) {
    let (mut look, mut seen) = (Look::default(), 0);
    for condition in &CONDITIONS {
        let mut s = stage(tag);
        condition.apply(&mut s.app, s.hl.ctx());
        s.hl.set_size(condition.size());
        for (name, open) in views {
            reset(&mut s.app);
            open(&mut s);
            s.hl.frames(&mut s.app, 4);
            s.hl.settle(&mut s.app);
            // messages of the steps before are not part of the view
            s.app.toasts.clear();
            s.app.notify.banners.clear();
            s.hl.frames(&mut s.app, 1);
            let out = s.hl.frame(&mut s.app, vec![]);
            let sideways: Vec<_> = s.app.boards.view.board_view.into_iter().filter(|_| name == "boards").collect();
            look.frame(name, condition.name, s.hl.ctx(), &out, condition.screen(), &sideways);
            seen += 1;
        }
    }
    assert_eq!(seen, views.len() * CONDITIONS.len(), "every view under every condition");
    look.finish();
}

fn left(name: &str, panel: LeftPanel, query: &'static str, form: bool) -> (String, Open) {
    view(name, move |s| {
        s.app.side.left = panel;
        s.app.search.query = query.to_string();
        s.app.search.form_open = form;
    })
}

fn right(name: &str, note: &'static str, panel: RightPanel) -> (String, Open) {
    view(name, move |s| {
        s.app.open(Path::new(note), false);
        assert!(s.app.side.layout.show_panel(panel), "a view of the right sidebar has the panel");
    })
}

// spec: DEV-240
#[test]
fn dev_240_no_layout_faults_in_the_sidebars() {
    check(
        "sidebars",
        &[
            left("files", LeftPanel::Files, "", false),
            left("search", LeftPanel::Search, "shale", false),
            left("search filter form", LeftPanel::Search, "status:done tag:todo", true),
            left("search filter form, many rows", LeftPanel::Search, "tag:a OR tag:b OR tag:c OR tag:d OR tag:e OR tag:f OR tag:g OR tag:h OR tag:i OR tag:j OR tag:k OR tag:l", true),
            left("tags", LeftPanel::Tags, "", false),
            right("backlinks", START, RightPanel::Backlinks),
            right("outgoing links", START, RightPanel::Outgoing),
            right("outline", START, RightPanel::Outline),
            right("local graph", START, RightPanel::LocalGraph),
            right("local graph of a note without links", LONELY, RightPanel::LocalGraph),
            right("history", START, RightPanel::History),
            right("thread", START, RightPanel::Thread),
            right("focus timer", START, RightPanel::FocusTimer),
            right("calendar panel", START, RightPanel::CALENDAR),
        ],
    );
}

fn settings(tabs: &[SettingsTab]) -> Vec<(String, Open)> {
    tabs.iter().map(|&tab| view(format!("settings {}", tab.label()), move |s| s.app.open_settings(tab))).collect()
}

// spec: DEV-240
#[test]
fn dev_240_no_layout_faults_in_the_first_settings_pages() {
    check("settings-a", &settings(&SettingsTab::ALL[..9]));
}

// spec: DEV-240
#[test]
fn dev_240_no_layout_faults_in_the_other_settings_pages() {
    check("settings-b", &settings(&SettingsTab::ALL[9..]));
}

fn modal(name: &str, make: impl Fn() -> Modal + 'static) -> (String, Open) {
    view(name, move |s| s.app.modal = Some(make()))
}

fn account_dialogs() -> [(String, Open); 3] {
    [
        view("calendar accounts", |s| s.app.open_calendar_settings()),
        modal("mail accounts", || {
            let account = crate::config::MailAccount { name: "Work".into(), host: "mail.example.com".into(), user: "ada".into(), ..Default::default() };
            Modal::mail_accounts(crate::mail::dialog::MailDialog::new(vec![account], 0, false))
        }),
        modal("feed accounts", || Modal::social(Default::default())),
    ]
}

// spec: DEV-240, CFG-098
#[test]
fn dev_240_no_layout_faults_in_the_pages_of_drawings() {
    check("settings-drawings", &settings(&[SettingsTab::Drawings, SettingsTab::Addon(crate::settings::addon_tabs::EXCALIDRAW)]));
}

// spec: DEV-240
#[test]
fn dev_240_no_layout_faults_in_the_dialogs() {
    let start = || PathBuf::from(START);
    let mut views = vec![
        view("new event", |s| s.app.calendar_action(CalAction::NewEventAt(1_800_000_000))),
        modal("quick switcher", || Modal::QuickSwitch { query: String::new(), sel: 0 }),
        modal("go to heading", move || Modal::Headings { rel: start(), query: String::new(), sel: 0 }),
        modal("picker", || Modal::Picker(crate::picker::Picker::new(crate::picker::Source::Everything))),
        modal("rename", move || Modal::Rename { rel: start(), name: "Start here".into(), error: None }),
        modal("new folder", || Modal::NewFolder { parent: PathBuf::new(), name: String::new() }),
        modal("move to trash", move || Modal::ConfirmTrash { rel: start() }),
        modal("data usage", || Modal::DataUsage),
        modal("import", || Modal::Import(Box::new(crate::import::dialog::ImportDialog::new(vec![], vec![], String::new(), String::new(), None, false)))),
        view("export", |s| s.app.open_export_dialog(Path::new(START))),
        view("bell list", |s| s.app.notify.popup_open = true),
    ];
    views.extend(account_dialogs());
    // last: the box of the commands keeps its own state
    views.push(view("command palette", |s| {
        let ctx = s.hl.ctx().clone();
        s.app.open_palette(&ctx);
    }));
    check("dialogs", &views);
}

fn main_view(name: &str, shown: fn() -> View) -> (String, Open) {
    view(name, move |s| s.app.show_view(shown(), false))
}

// spec: DEV-240
#[test]
fn dev_240_no_layout_faults_in_the_main_views() {
    check(
        "main",
        &[
            view("editor", |_| {}),
            view("reading view", |s| {
                let active = s.app.tabbar.active;
                s.app.tabbar.tabs[active].reading = true;
            }),
            view("drawing", |s| s.app.new_drawing(Path::new(""), None)),
            main_view("graph", View::graph),
            main_view("tasks", || View::Tasks),
            main_view("boards", || View::Boards),
            main_view("calendar", View::calendar),
            main_view("keymap", || View::Keymap),
            main_view("unlinked", || View::Unlinked),
            main_view("trash", || View::Trash),
            main_view("mail without an account", View::mail),
            main_view("feeds without an account", || View::social(None)),
            main_view("chat without an account", || View::chat(None)),
            main_view("forge without an account", || View::forge(None)),
        ],
    );
}
