//! The dialogs, the task list and the file tree driven with real pointer and key events.
//! Each test opens one of them, changes a value through the keyboard or a click and looks at what
//! the app did: the actions it queued, the files on disk, the settings.
//! (A child module of `canvas_dialog_tests`, which has the frame helpers.)

use super::*;
use crate::app::{Options, SettingsTab};
use eframe::egui::{Event, PointerButton, RawInput};
use egui::accesskit::Role;

pub(crate) struct P {
    ctx: egui::Context,
    t: f64,
    pub(crate) app: ShaleApp,
    pub(crate) dir: test_dir::TestDir,
    /// the text painted in the last frame, and where
    pub(super) painted: Vec<(String, Pos2)>,
    /// the window size (tall, so that a dialog shows whole; a test of a short window sets it)
    pub(super) size: Vec2,
}

fn collect_text(shape: &egui::Shape, out: &mut Vec<(String, Pos2)>) {
    match shape {
        egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.pos)),
        egui::Shape::Vec(v) => v.iter().for_each(|s| collect_text(s, out)),
        _ => {}
    }
}

/// What is on screen: role, label and place of every widget.
pub(crate) type Seen = Vec<(Role, String, Rect)>;

#[derive(Clone, Copy)]
pub(crate) enum Show {
    Modals,
    Tasks,
    Files,
}

impl P {
    /// The user guide plus these files.
    pub(super) fn new(tag: &str, extra: &[(&str, &str)]) -> P {
        Self::build(tag, extra, true)
    }

    /// A vault with only these files.
    pub(crate) fn with_files(tag: &str, files: &[(&str, &str)]) -> P {
        Self::build(tag, files, false)
    }

    pub(super) fn build(tag: &str, extra: &[(&str, &str)], sample: bool) -> P {
        let dir = test_dir::TestDir::new(&format!("panels-{tag}"));
        if sample {
            crate::userguide::write_demo_vault(&dir).unwrap();
        }
        for (p, text) in extra {
            let f = dir.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, text).unwrap();
        }
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        if sample {
            // the window opens the first note of the vault; these tests start on the start note of the guide
            app.open(Path::new("Start here.md"), false);
        }
        app.vault.as_mut().unwrap().rescan();
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::apply(&ctx);
        P { ctx, t: 0.0, app, dir, painted: vec![], size: Vec2::new(900.0, 2600.0) }
    }

    /// The window rect of the dialog that was made with `Dialog::new(id, …)`.
    pub(super) fn dialog_area(&self, id: &str) -> Rect {
        self.ctx.memory(|m| m.area_rect(egui::Id::unique(("dialog", id)))).unwrap_or_else(|| panic!("no dialog {id:?} shown"))
    }

    /// The place of a row of the file tree, found by the name painted on it.
    pub(super) fn row(&mut self, name: &str) -> Rect {
        self.look(Show::Files);
        self.painted_rect(name)
    }

    /// A small place on the text painted as `text` in the last frame.
    pub(crate) fn painted_rect(&self, text: &str) -> Rect {
        let at = self.painted.iter().find(|(t, _)| t.contains(text)).unwrap_or_else(|| panic!("no {text:?} painted: {:?}", self.painted.iter().map(|x| &x.0).collect::<Vec<_>>())).1;
        Rect::from_center_size(at + Vec2::new(10.0, 6.0), Vec2::new(8.0, 4.0))
    }

    /// Whether this text is on screen once the layout is still, painted or as a widget's label.
    pub(super) fn shows(&mut self, show: Show, text: &str) -> bool {
        let seen = self.look(show);
        seen.iter().any(|(_, l, _)| l.contains(text)) || self.painted.iter().any(|(t, _)| t.contains(text))
    }

    pub(crate) fn frame(&mut self, show: Show, events: Vec<Event>) -> Seen {
        self.t += 0.05;
        let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.t), events, ..Default::default() };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(raw, |ui| {
            crate::overlay::begin_frame(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| match show {
                Show::Modals => app.modals(ui),
                Show::Tasks => app.tasks_view(ui),
                Show::Files => app.file_explorer(ui),
            });
        });
        out.textures_delta.clear();
        self.painted.clear();
        out.shapes.iter().for_each(|c| collect_text(&c.shape, &mut self.painted));
        let tree = out.platform_output.accesskit_update.expect("accessibility is on");
        tree.nodes
            .iter()
            .filter_map(|(_, n)| {
                let b = n.bounds()?;
                Some((n.role(), n.label().map(str::to_string).or_else(|| n.value().map(str::to_string)).unwrap_or_default(), Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32))))
            })
            .collect()
    }

    /// Frames until the layout stands still, then what is on screen.
    pub(super) fn look(&mut self, show: Show) -> Seen {
        for _ in 0..5 {
            self.frame(show, vec![]);
        }
        self.frame(show, vec![])
    }

    pub(super) fn find(&mut self, show: Show, role: Option<Role>, label: &str) -> Rect {
        let seen = self.look(show);
        // buttons first (a dialog's title can have the name of its button), text boxes only when asked for
        let boxes = |r: &Role| matches!(r, Role::TextInput | Role::MultilineTextInput);
        let by = |r: &Role| role.map(|x| x == *r).unwrap_or(!boxes(r));
        seen.iter()
            .find(|(r, l, _)| l == label && *r == Role::Button && by(r))
            .or_else(|| seen.iter().find(|(r, l, _)| l == label && by(r)))
            .unwrap_or_else(|| panic!("no {label:?} on screen: {:?}", seen.iter().map(|x| &x.1).collect::<Vec<_>>()))
            .2
    }

    /// The button whose label starts with `label` (a menu button has its arrow in its label).
    pub(super) fn find_starting(&mut self, show: Show, label: &str) -> Rect {
        let seen = self.look(show);
        seen.iter().find(|(r, l, _)| l.starts_with(label) && *r == Role::Button).unwrap_or_else(|| panic!("no button {label:?} on screen: {:?}", seen.iter().map(|x| &x.1).collect::<Vec<_>>())).2
    }

    pub(super) fn click_rect(&mut self, show: Show, r: Rect, b: PointerButton) {
        let p = r.center();
        let ev = |pressed| Event::PointerButton { pos: p, button: b, pressed, modifiers: Modifiers::NONE };
        self.frame(show, vec![Event::PointerMoved(p)]);
        self.frame(show, vec![ev(true)]);
        self.frame(show, vec![ev(false)]);
        self.frame(show, vec![]);
    }

    pub(super) fn click(&mut self, show: Show, label: &str) {
        let r = self.find(show, None, label);
        self.click_rect(show, r, PointerButton::Primary);
    }

    pub(super) fn key(&mut self, show: Show, key: Key) {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.frame(show, vec![ev(true)]);
        self.frame(show, vec![ev(false)]);
        self.frame(show, vec![]);
    }

    pub(super) fn type_text(&mut self, show: Show, text: &str) {
        self.frame(show, vec![Event::Text(text.into())]);
        self.frame(show, vec![]);
    }

    /// Select what the focused text box holds, so the next typing replaces it.
    pub(super) fn select_all(&mut self, show: Show) {
        let ev = |pressed| Event::Key { key: Key::A, physical_key: None, pressed, repeat: false, modifiers: Modifiers::COMMAND };
        self.frame(show, vec![ev(true)]);
        self.frame(show, vec![ev(false)]);
    }

    pub(super) fn actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.app.actions)
    }
}

pub(super) fn opened(a: &[Action]) -> Vec<String> {
    a.iter()
        .filter_map(|a| match a {
            Action::Open { rel, .. } => Some(rel_to_string(rel)),
            _ => None,
        })
        .collect()
}

// spec: NET-014
#[test]
fn net_014_the_quick_switcher_finds_a_note_typed_in_the_other_normal_form_and_offers_no_duplicate() {
    let mut p = P::with_files("quick-nfc", &[("Cafe\u{301}.md", "")]);
    p.app.modal = Some(Modal::QuickSwitch { query: String::new(), sel: 0 });
    p.look(Show::Modals);
    p.type_text(Show::Modals, "Caf\u{e9}");
    let shown = p.look(Show::Modals);
    assert!(shown.iter().any(|(_, l, _)| l.starts_with("Cafe\u{301}")), "the note is listed: {:?}", shown.iter().map(|x| &x.1).collect::<Vec<_>>());
    assert!(!shown.iter().any(|(_, l, _)| l.contains("Create")), "the same name is no new note");
}

// spec: VAULT-023, NAV-005
#[test]
fn panel_quick_switcher_finds_opens_creates_and_closes() {
    let mut p = P::new("quick", &[]);
    p.app.modal = Some(Modal::QuickSwitch { query: String::new(), sel: 0 });
    p.look(Show::Modals);
    p.type_text(Show::Modals, "notes lin");
    let shown = p.look(Show::Modals);
    assert!(shown.iter().any(|(_, l, _)| l.starts_with("Notes and links")), "the note is listed: {:?}", shown.iter().map(|x| &x.1).collect::<Vec<_>>());
    assert!(shown.iter().any(|(_, l, _)| l.contains("Create “notes lin”")), "a name that is no note offers to create it");
    p.key(Show::Modals, Key::Enter);
    assert_eq!(opened(&p.actions()), ["Notes and links.md"], "Enter opens the best match");
    assert!(p.app.modal.is_none());
    // the arrow keys move the choice and a click picks
    p.app.modal = Some(Modal::QuickSwitch { query: String::new(), sel: 0 });
    p.look(Show::Modals);
    p.key(Show::Modals, Key::ArrowDown);
    let Some(Modal::QuickSwitch { sel, .. }) = &p.app.modal else { panic!("still open") };
    assert_eq!(*sel, 1);
    p.type_text(Show::Modals, "Start here");
    p.click(Show::Modals, "Start here");
    assert_eq!(opened(&p.actions()), ["Start here.md"]);
    assert!(p.app.modal.is_none());
    // a new name: Enter on the last entry follows it as a link (which creates the note)
    p.app.modal = Some(Modal::QuickSwitch { query: "Brand new".into(), sel: 0 });
    p.look(Show::Modals);
    p.click(Show::Modals, "＋ Create “Brand new”");
    assert!(matches!(p.actions().as_slice(), [Action::OpenLink { target, .. }] if target == "Brand new"));
    // Esc closes without doing anything
    p.app.modal = Some(Modal::QuickSwitch { query: "x".into(), sel: 0 });
    p.look(Show::Modals);
    p.key(Show::Modals, Key::Escape);
    assert!(p.app.modal.is_none() && p.app.actions.is_empty());
}

// spec: VAULT-052, NAV-005
#[test]
fn vault_052_the_quick_switcher_finds_a_note_by_its_title_line_and_its_title_property() {
    let mut p = P::with_files("quick-titles", &[("261117_Roadmap.md", "x\n"), ("TICKET-4711.md", "---\ntitle: Printer is on fire\n---\nx\n")]);
    p.app.modal = Some(Modal::QuickSwitch { query: String::new(), sel: 0 });
    p.look(Show::Modals);
    p.type_text(Show::Modals, "Printer is");
    let shown = p.look(Show::Modals);
    assert!(shown.iter().any(|(_, l, _)| l.starts_with("Printer is on fire → TICKET-4711")), "found by title:: {:?}", shown.iter().map(|x| &x.1).collect::<Vec<_>>());
    p.key(Show::Modals, Key::Enter);
    assert_eq!(opened(&p.actions()), ["TICKET-4711.md"]);
    p.app.modal = Some(Modal::QuickSwitch { query: "Roadmap".into(), sel: 0 });
    let shown = p.look(Show::Modals);
    assert!(shown.iter().any(|(_, l, _)| l.starts_with("Roadmap → 261117_Roadmap")), "found by the title line: {:?}", shown.iter().map(|x| &x.1).collect::<Vec<_>>());
    assert!(shown.iter().all(|(_, l, _)| !l.contains("Create")), "a title is no new name");
}

// spec: VAULT-023, VAULT-042
#[test]
fn panel_rename_dialog_renames_shows_errors_and_cancels() {
    let mut p = P::new("rename", &[]);
    p.app.modal = Some(Modal::Rename { rel: PathBuf::from("Notes and links.md"), name: "Notes and links".into(), error: None });
    let shown = p.look(Show::Modals);
    assert!(shown.iter().any(|(_, l, _)| l.contains("Links in other notes will be updated")), "the hint shows with the setting on");
    // a name that is taken: the dialog stays and says why
    p.select_all(Show::Modals);
    p.type_text(Show::Modals, "Start here");
    p.click(Show::Modals, "Rename");
    let Some(Modal::Rename { error, .. }) = &p.app.modal else { panic!("the dialog stays open") };
    assert!(error.is_some(), "an error is shown");
    assert!(p.dir.join("Notes and links.md").exists());
    // a free name: Enter renames and closes
    p.select_all(Show::Modals);
    p.type_text(Show::Modals, "Thoughts");
    p.key(Show::Modals, Key::Enter);
    assert!(p.app.modal.is_none());
    p.app.finish_move_job();
    assert!(p.dir.join("Thoughts.md").exists() && !p.dir.join("Notes and links.md").exists());
    // Cancel changes nothing
    p.app.modal = Some(Modal::Rename { rel: PathBuf::from("Thoughts.md"), name: "Other".into(), error: None });
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none() && p.dir.join("Thoughts.md").exists());
    // with the setting off, no hint
    p.app.cfg.update_links_on_rename = false;
    p.app.modal = Some(Modal::Rename { rel: PathBuf::from("Thoughts.md"), name: "Thoughts".into(), error: None });
    let shown = p.look(Show::Modals);
    assert!(!shown.iter().any(|(_, l, _)| l.contains("Links in other notes")));
    p.key(Show::Modals, Key::Escape);
    assert!(p.app.modal.is_none());
}

// spec: VAULT-023
#[test]
fn panel_new_folder_dialog_creates_opens_the_path_and_refuses_nothing_silently() {
    let mut p = P::new("newfolder", &[]);
    p.app.modal = Some(Modal::NewFolder { parent: PathBuf::new(), name: String::new() });
    p.look(Show::Modals);
    // an empty name does nothing
    p.click(Show::Modals, "Create");
    assert!(p.app.modal.is_some());
    p.type_text(Show::Modals, "Archive");
    p.click(Show::Modals, "Create");
    assert!(p.app.modal.is_none());
    assert!(p.dir.join("Archive").is_dir());
    assert!(p.app.tree.expanded.contains(Path::new("Archive")), "the new folder is open in the tree");
    // Enter creates too, inside a folder
    p.app.modal = Some(Modal::NewFolder { parent: PathBuf::from("Archive"), name: String::new() });
    p.look(Show::Modals);
    p.type_text(Show::Modals, "2026");
    p.key(Show::Modals, Key::Enter);
    assert!(p.dir.join("Archive/2026").is_dir());
    // a name that cannot be made: the dialog closes with a message
    p.app.modal = Some(Modal::NewFolder { parent: PathBuf::new(), name: String::new() });
    p.look(Show::Modals);
    p.type_text(Show::Modals, "..");
    p.click(Show::Modals, "Create");
    assert!(p.app.modal.is_none());
    assert!(p.app.toasts.iter().any(|(m, _)| m.starts_with("Could not create folder")), "{:?}", p.app.toasts.iter().map(|t| &t.0).collect::<Vec<_>>());
    // Cancel
    p.app.modal = Some(Modal::NewFolder { parent: PathBuf::new(), name: "Nope".into() });
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none() && !p.dir.join("Nope").exists());
}

// spec: VAULT-023
#[test]
fn panel_trash_dialog_moves_to_trash_or_cancels() {
    let mut p = P::new("trash", &[]);
    p.app.modal = Some(Modal::ConfirmTrash { rel: PathBuf::from("Notes and links.md") });
    let shown = p.look(Show::Modals);
    assert!(shown.iter().any(|(_, l, _)| l.contains("“Notes and links.md” will be moved to the .trash folder")));
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none() && p.dir.join("Notes and links.md").exists());
    p.app.modal = Some(Modal::ConfirmTrash { rel: PathBuf::from("Notes and links.md") });
    p.click(Show::Modals, "Move to trash");
    p.app.finish_move_job();
    assert!(p.app.modal.is_none());
    assert!(!p.dir.join("Notes and links.md").exists() && p.dir.join(".trash").is_dir(), "the note is in the vault's trash folder");
    // Esc closes the question as well
    p.app.modal = Some(Modal::ConfirmTrash { rel: PathBuf::from("Start here.md") });
    p.look(Show::Modals);
    p.key(Show::Modals, Key::Escape);
    assert!(p.app.modal.is_none() && p.dir.join("Start here.md").exists());
}

// spec: EDIT-037, CFG-020
#[test]
fn edit_037_the_size_is_a_setting_in_the_vim_tab_with_reset() {
    let mut p = P::new("preview-size-setting", &[]);
    p.app.open_settings(SettingsTab::Vim);
    assert!(p.shows(Show::Modals, "Link preview size"), "the setting is on the Vim tab");
    assert_eq!((p.app.cfg.link_preview_width, p.app.cfg.link_preview_height), (640, 480));
    (p.app.cfg.link_preview_width, p.app.cfg.link_preview_height) = (300, 200);
    p.click(Show::Modals, "Reset size");
    assert_eq!((p.app.cfg.link_preview_width, p.app.cfg.link_preview_height), (640, 480), "Reset brings back the default");
    p.app.open_settings(SettingsTab::Appearance);
    assert!(!p.shows(Show::Modals, "Link preview size"), "a setting is on one tab only");
}

// spec: CFG-040, CFG-020
#[test]
fn cfg_042_number_headings_is_a_setting_of_the_editor_tab_and_on_by_default() {
    let mut p = P::new("number-headings-setting", &[]);
    p.app.open_settings(SettingsTab::Editor);
    assert!(p.shows(Show::Modals, "Number headings"), "the setting is on the Editor tab");
    assert!(p.app.cfg.numbered_headings, "on by default");
    p.click(Show::Modals, "Number headings");
    assert!(!p.app.cfg.numbered_headings);
    p.click(Show::Modals, "Number headings");
    assert!(p.app.cfg.numbered_headings);
}

// spec: CFG-051, CFG-088
#[test]
fn cfg_051_the_appearance_tab_chooses_how_properties_show_in_the_editor_and_the_reading_view() {
    use crate::config::PropertiesView;
    let mut p = P::new("properties-setting", &[]);
    p.app.open_settings(SettingsTab::Appearance);
    assert!(p.shows(Show::Modals, "Properties in the editor") && p.shows(Show::Modals, "Properties in the reading view"));
    assert!(p.shows(Show::Modals, "Longest properties card"), "the line limit of the card (CFG-088)");
    assert_eq!(p.app.cfg.properties_card_lines, crate::config::DEFAULT_CARD_LINES);
    assert_eq!((p.app.cfg.properties_in_editor, p.app.cfg.properties_in_reader), (PropertiesView::Folded, PropertiesView::Card), "defaults");
    p.click(Show::Modals, "Card");
    p.click(Show::Modals, "Raw (all lines)");
    assert_eq!(p.app.cfg.properties_in_reader, PropertiesView::Raw);
    assert_eq!(p.app.cfg.properties_in_editor, PropertiesView::Folded, "the other setting is untouched");
}

// spec: CFG-062, CFG-065
#[test]
fn cfg_062_the_appearance_tab_chooses_the_theme_and_with_follow_system_a_light_and_a_dark_one() {
    let mut p = P::new("theme-setting", &[]);
    p.app.open_settings(SettingsTab::Appearance);
    assert!(p.shows(Show::Modals, "Follow the system's light or dark mode"), "the checkbox is there");
    assert!(p.shows(Show::Modals, "Open themes folder") && p.shows(Show::Modals, "Reload themes"));
    assert!(p.shows(Show::Modals, "Theme") && !p.shows(Show::Modals, "Light theme"), "one combo to start with");
    assert_eq!(p.app.cfg.theme.name, "Shale");
    p.click(Show::Modals, "Shale");
    assert!(p.shows(Show::Modals, "Dark") && p.shows(Show::Modals, "Light"), "the themes are grouped");
    for name in ["Dracula", "Nord", "Catppuccin Mocha", "Gruvbox Dark", "Catppuccin Latte", "Solarized Light", "GitHub Light", "Gruvbox Light"] {
        assert!(p.shows(Show::Modals, name), "{name} can be chosen");
    }
    p.click(Show::Modals, "Catppuccin Latte");
    assert_eq!(p.app.cfg.theme.name, "Catppuccin Latte", "a choice is the setting");
    assert!(!p.app.cfg.theme.follow_system);
    // follow the system: two combos instead of the one
    p.click(Show::Modals, "Follow the system's light or dark mode");
    assert!(p.app.cfg.theme.follow_system);
    assert!(p.shows(Show::Modals, "Light theme") && p.shows(Show::Modals, "Dark theme"), "a light and a dark theme");
    assert_eq!((p.app.cfg.theme.light.as_str(), p.app.cfg.theme.dark.as_str()), ("Catppuccin Latte", "Shale"));
    p.click(Show::Modals, "Shale");
    p.click(Show::Modals, "Nord");
    assert_eq!(p.app.cfg.theme.dark, "Nord");
    assert_eq!(p.app.cfg.theme.name, "Catppuccin Latte", "the single choice is kept for later");
    // a name that is no theme: a hint, and Shale's own is used
    p.app.cfg.theme.dark = "Nope".into();
    assert!(p.shows(Show::Modals, "There is no theme called \"Nope\""));
    p.app.cfg.theme.dark = "Nord".into();
    assert!(!p.shows(Show::Modals, "There is no theme called"));
}

// spec: CFG-065
#[test]
fn cfg_065_the_appearance_tab_lists_the_themes_folder_reports_a_broken_file_and_opens_the_folder() {
    let mut p = P::new("theme-folder", &[]);
    let dir = p.dir.join("themes-of-the-user");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Broken.toml"), "[colors.primary]\nbackground = '#000000'\n").unwrap();
    p.app.themes = crate::themes::ThemeState::in_folder(Some(dir.clone()));
    p.app.open_settings(SettingsTab::Appearance);
    assert!(p.shows(Show::Modals, "Theme file skipped: Broken.toml: [colors.primary] is missing `foreground`"), "the error is listed under the picker");
    // a file added later is found by Reload themes, and a mended file stops being reported
    std::fs::write(dir.join("Broken.toml"), "[colors.primary]\nbackground = '#000000'\nforeground = '#ffffff'\n[colors.normal]\nblack = '#000000'\nred = '#ff0000'\ngreen = '#00ff00'\nyellow = '#ffff00'\nblue = '#0000ff'\nmagenta = '#ff00ff'\ncyan = '#00ffff'\nwhite = '#ffffff'\n").unwrap();
    assert!(p.app.themes.themes().get("Broken").is_none(), "not read before it is asked for");
    p.click(Show::Modals, "Reload themes");
    assert!(p.app.themes.themes().get("Broken").is_some_and(|t| t.user));
    assert!(!p.shows(Show::Modals, "Theme file skipped"));
    p.click(Show::Modals, "Shale");
    assert!(p.shows(Show::Modals, "Broken (yours)"), "a theme of the user's says so");
    // the folder is made when it is not there yet
    // the click hands the folder to the system opener: keep it away from a parallel test's pretend player (#838)
    let _no_player = crate::opener::no_test_browser();
    let missing = p.dir.join("not-there-yet");
    p.app.themes = crate::themes::ThemeState::in_folder(Some(missing.clone()));
    p.click(Show::Modals, "Open themes folder");
    if !missing.is_dir() {
        // the first click closed the list of themes that is still open
        p.click(Show::Modals, "Open themes folder");
    }
    assert!(missing.is_dir());
}

// spec: EDIT-038
#[test]
fn edit_038_the_lift_dialog_pastes_lifted_or_as_it_is_and_esc_pastes_as_it_is() {
    let deep = "## A\ntext\n### B\n";
    let pasted = |a: Vec<Action>| match a.as_slice() {
        [Action::PasteText(t)] => t.clone(),
        other => panic!("{} actions", other.len()),
    };
    let mut p = P::new("lift-paste", &[]);
    // the editor's question reaches the app and opens the dialog
    p.app.actions.push(Action::AskLiftHeadings(deep.into()));
    p.app.process_actions();
    assert!(matches!(&p.app.modal, Some(Modal::LiftPaste { text }) if text == deep));
    assert!(p.shows(Show::Modals, "The pasted text has no # heading. Lift its headings?"));
    p.click(Show::Modals, "Lift");
    assert!(p.app.modal.is_none());
    assert_eq!(pasted(p.actions()), "# A\ntext\n## B\n");
    // as it is
    p.app.modal = Some(Modal::LiftPaste { text: deep.into() });
    p.click(Show::Modals, "Paste as it is");
    assert!(p.app.modal.is_none());
    assert_eq!(pasted(p.actions()), deep);
    // Esc: as it is
    p.app.modal = Some(Modal::LiftPaste { text: deep.into() });
    p.look(Show::Modals);
    p.key(Show::Modals, Key::Escape);
    assert!(p.app.modal.is_none());
    assert_eq!(pasted(p.actions()), deep);
    // the answer is handed to the editor of the open note, which pastes it at the cursor
    p.app.open(Path::new("Start here.md"), false);
    p.app.actions.push(Action::PasteText("# A\n".into()));
    p.app.process_actions();
    assert_eq!(p.app.tabbar.tabs[p.app.tabbar.active].editor.pending_paste.as_deref(), Some("# A\n"));
}

// spec: CFG-043, CFG-020
#[test]
fn cfg_043_date_prefix_for_new_notes_is_a_setting_of_the_editor_tab_and_on_by_default() {
    let mut p = P::new("date-prefix-setting", &[]);
    p.app.open_settings(SettingsTab::Editor);
    assert!(p.shows(Show::Modals, "Date prefix for new notes"), "the setting is on the Editor tab");
    assert!(p.app.cfg.date_prefix_new_notes, "on by default");
    p.click(Show::Modals, "Date prefix for new notes");
    assert!(!p.app.cfg.date_prefix_new_notes);
    p.click(Show::Modals, "Date prefix for new notes");
    assert!(p.app.cfg.date_prefix_new_notes);
}

// spec: EDIT-026, EDIT-028
#[test]
fn the_editing_settings_switch_the_toolbar_and_edit_the_colour_presets() {
    let mut p = P::new("editing-settings", &[]);
    p.app.open_settings(SettingsTab::Editor);
    for want in ["Editing", "Toolbar button size", "Font colours", "Highlight colours"] {
        assert!(p.shows(Show::Modals, want), "{want:?} missing");
    }
    assert!(p.app.cfg.format_toolbar, "on by default");
    p.click(Show::Modals, "Show formatting toolbar above the text of a note");
    assert!(!p.app.cfg.format_toolbar);
    p.click(Show::Modals, "Show formatting toolbar above the text of a note");
    assert!(p.app.cfg.format_toolbar);
    // a colour more in the font palette (the first row), a colour less, and back to the defaults
    let defaults = p.app.cfg.font_colours.clone();
    let top = |p: &mut P, label: &str| {
        let seen = p.look(Show::Modals);
        let r = seen.iter().filter(|(_, l, _)| l == label).map(|x| x.2).min_by(|a, b| a.top().total_cmp(&b.top())).unwrap_or_else(|| panic!("no {label:?}"));
        p.click_rect(Show::Modals, r, PointerButton::Primary);
    };
    top(&mut p, "+");
    assert_eq!(p.app.cfg.font_colours.len(), defaults.len() + 1);
    top(&mut p, "−");
    assert_eq!(p.app.cfg.font_colours.len(), defaults.len());
    top(&mut p, "−");
    assert_eq!(p.app.cfg.font_colours.len(), defaults.len() - 1);
    top(&mut p, "Defaults");
    assert_eq!(p.app.cfg.font_colours, defaults);
    assert_eq!(p.app.cfg.highlight_colours.len(), 4, "the other palette is untouched");
}

// spec: VAULT-023, CFG-020, VAULT-006
#[test]
fn panel_settings_dialog_changes_settings_and_closes() {
    let mut p = P::new("settings", &[]);
    p.app.open_settings(SettingsTab::Vault);
    let shown = p.look(Show::Modals);
    for want in ["Vault folder", "Address books", "Done", "Close this vault (back to the start screen)"] {
        assert!(shown.iter().any(|(_, l, _)| l == want), "{want:?} missing");
    }
    // check boxes change the setting
    let (ctrl, dark) = (p.app.cfg.ctrl_to_follow, p.app.cfg.interface.dark_canvas);
    p.click(Show::Modals, "Editor");
    p.click(Show::Modals, "Follow links only with Ctrl+click (plain click places the cursor)");
    assert_eq!(p.app.cfg.ctrl_to_follow, !ctrl);
    p.click(Show::Modals, "Update links in other notes when renaming");
    assert!(!p.app.cfg.update_links_on_rename);
    p.click(Show::Modals, "Drawings");
    p.click(Show::Modals, "Dark drawing canvas");
    assert_eq!(p.app.cfg.interface.dark_canvas, !dark);
    // opening a vault that is not there is refused with a message, the dialog stays
    p.click(Show::Modals, "Vault");
    if let Some(Modal::Settings { vault_path, .. }) = &mut p.app.modal {
        *vault_path = "/this/folder/does/not/exist".into();
    }
    p.click(Show::Modals, "Open");
    assert!(p.app.modal.is_some());
    assert!(p.app.toasts.iter().any(|(m, _)| m.contains("doesn't exist")));
    // a folder that is there is opened
    if let Some(Modal::Settings { vault_path, .. }) = &mut p.app.modal {
        *vault_path = p.dir.to_string_lossy().into_owned();
    }
    p.click(Show::Modals, "Open");
    assert!(p.app.modal.is_none());
    assert!(matches!(p.actions().as_slice(), [Action::OpenVault(d)] if *d == *p.dir));
    // the Keybindings tab, and Esc from it
    p.app.open_settings(SettingsTab::Vault);
    p.click(Show::Modals, "Keybindings");
    assert!(matches!(&p.app.modal, Some(Modal::Settings { tab: SettingsTab::Keybindings, .. })));
    p.key(Show::Modals, Key::Escape);
    assert!(p.app.modal.is_none());
    // Calendars… leaves the settings for the calendar dialog
    p.app.open_settings(SettingsTab::Calendar);
    p.click(Show::Modals, "Calendars…");
    assert!(p.app.modal.as_ref().is_some_and(Modal::is_calendars));
    p.key(Show::Modals, Key::Escape);
    assert!(p.app.modal.is_none());
    // Done and Esc close the settings
    p.app.open_settings(SettingsTab::Vault);
    p.click(Show::Modals, "Done");
    assert!(p.app.modal.is_none());
    p.app.open_settings(SettingsTab::Vault);
    p.look(Show::Modals);
    p.key(Show::Modals, Key::Escape);
    assert!(p.app.modal.is_none());
    // closing the vault goes back to the start screen
    p.app.open_settings(SettingsTab::Vault);
    p.click(Show::Modals, "Close this vault (back to the start screen)");
    assert!(p.app.vault.is_none() && p.app.modal.is_none() && p.app.cfg.vault.is_none());
}

// spec: USE-001
#[test]
fn use_001_the_button_in_settings_opens_the_data_usage_dialog_and_the_total_of_the_caches_is_shown() {
    use crate::data_usage::{CacheId, CacheStats};
    let mut p = P::new("use-001-button", &[]);
    p.app.open_settings(SettingsTab::Data);
    assert!(shown_labels(&mut p).iter().any(|s| s == "caches: not counted yet"), "nothing counted yet");
    // what was counted last: the total of all caches
    for id in CacheId::all() {
        p.app.usage.stats.insert(id, Ok(CacheStats { bytes: 1024, entries: 1, oldest: None, due: 0 }));
    }
    let total = format!("caches: {}", crate::data_usage::human_bytes(1024 * CacheId::all().len() as u64));
    let shown = shown_labels(&mut p);
    assert!(shown.contains(&total), "{total:?} in {shown:?}");
    p.click(Show::Modals, "Data usage…");
    assert!(matches!(p.app.modal, Some(Modal::DataUsage)), "the button opens the dialog");
}

fn shown_labels(p: &mut P) -> Vec<String> {
    p.look(Show::Modals).into_iter().map(|(_, l, _)| l).collect()
}

// spec: CFG-020, TEX-023, EDIT-044, IMP-036
#[test]
fn set_001_every_tab_of_the_settings_shows_the_settings_of_its_domain() {
    let mut p = P::new("settings-tabs", &[]);
    let _addons = crate::extension::app::testkit::install_first_party(&mut p.app, "settings-tabs", &["latex"]);
    let wants: [(SettingsTab, &[&str]); 15] = [
        (SettingsTab::Vault, &["Vault folder", "Address books"]),
        (SettingsTab::Editor, &["Cursor while typing", "Blinking cursor", "Show line numbers in the editor", "Update links in other notes when renaming", "Font colours"]),
        (SettingsTab::Vim, &["Vim-style editing", "Cursor in normal mode", "Esc from insert mode", "Link preview size"]),
        (SettingsTab::Appearance, &["Readable line length"]),
        (SettingsTab::Drawings, &["Dark drawing canvas", "Convert Obsidian canvases to editable drawings when opening them (instead of asking)"]),
        (SettingsTab::Fonts, &["Use the same font and size everywhere", "Font and size"]),
        (SettingsTab::Addon(crate::settings::addon_tabs::SYNC), &["Git sync"]),
        (SettingsTab::Addon(crate::settings::addon_tabs::PUBLISHING), &["Publish this vault as a website"]),
        (SettingsTab::Calendar, &["Calendars…", "Calendar weeks start on Monday (otherwise Sunday)"]),
        (SettingsTab::Addon(crate::settings::addon_tabs::MAIL), &["Mail accounts…", "Fetch new mail every"]),
        (SettingsTab::Addon(crate::settings::addon_tabs::FEEDS), &["Feed accounts…", "Look for new posts every", "Post search index"]),
        (SettingsTab::Import, &["Import Word files as notes (needs pandoc)", "pandoc program", "Check again"]),
        (SettingsTab::Data, &["Data usage…"]),
        (SettingsTab::Addon(crate::settings::addon_tabs::LATEX), &["Which TeX is used", "Check again"]),
        (SettingsTab::Help, &["Open user guide (F1)", "Troubleshooting"]),
    ];
    for (tab, labels) in wants {
        p.app.open_settings(tab);
        let shown = shown_labels(&mut p);
        for l in labels {
            assert!(shown.iter().any(|s| s == l), "{tab:?}: {l:?} missing in {shown:?}");
        }
        for t in SettingsTab::ALL {
            assert!(shown.iter().any(|s| s == t.label()), "{tab:?}: the tab {:?} is not listed", t.label());
        }
    }
    // a setting is on its own tab only
    p.app.open_settings(SettingsTab::Appearance);
    assert!(!shown_labels(&mut p).iter().any(|s| s.starts_with("Show line numbers")));
}

// spec: EDIT-044
#[test]
fn edit_044_the_vim_tab_follows_editor_indented_and_holds_the_vim_settings() {
    let mut p = P::new("settings-vim-tab", &[]);
    let all = SettingsTab::ALL;
    let at = all.iter().position(|t| *t == SettingsTab::Editor).unwrap();
    assert_eq!(all[at + 1], SettingsTab::Vim, "listed right after Editor");
    p.app.open_settings(SettingsTab::Vim);
    let shown = p.look(Show::Modals);
    let x = |l: &str| shown.iter().find(|(_, t, _)| t == l).map(|x| x.2.min.x).unwrap_or_else(|| panic!("no {l:?}"));
    assert!(x("Vim") > x("Editor") + 8.0, "the Vim tab is indented under Editor");
    assert!((x("Appearance") - x("Editor")).abs() < 1.0, "the other tabs are not");
    // the settings moved: the Editor tab has none of them, the Vim tab has all
    p.app.open_settings(SettingsTab::Editor);
    let shown = shown_labels(&mut p);
    assert!(shown.iter().all(|s| !s.starts_with("Link preview size") && s != "Cursor in normal mode"), "{shown:?}");
    assert!(shown.iter().any(|s| s.starts_with("Vim-style editing: off")), "{shown:?}");
    // the combos are off while vim mode is off
    p.app.cfg.vim_mode = false;
    p.app.open_settings(SettingsTab::Vim);
    let shown = p.look(Show::Modals);
    assert!(shown.iter().any(|(_, t, _)| t == "Esc from insert mode"));
    // a click on the link in the Editor tab goes to the Vim tab
    p.app.open_settings(SettingsTab::Editor);
    p.click(Show::Modals, "Vim tab");
    assert!(matches!(&p.app.modal, Some(Modal::Settings { tab, .. }) if *tab == SettingsTab::Vim));
    p.click(Show::Modals, "Keybindings tab");
    assert!(matches!(&p.app.modal, Some(Modal::Settings { tab, .. }) if *tab == SettingsTab::Keybindings));
}

// spec: EDIT-044
#[test]
fn edit_044_the_vim_cursor_combos_open_only_while_vim_mode_is_on() {
    let mut p = P::new("settings-vim-combos", &[]);
    let (stay, back) = (crate::vim::EscCursor::Stay.label(), crate::vim::EscCursor::StepBack.label());
    p.app.cfg.vim_mode = false;
    p.app.open_settings(SettingsTab::Vim);
    p.click(Show::Modals, stay);
    let off = shown_labels(&mut p);
    assert!(!off.iter().any(|s| s == back), "a disabled combo does not open: {off:?}");
    p.app.cfg.vim_mode = true;
    p.app.open_settings(SettingsTab::Vim);
    p.click(Show::Modals, stay);
    let on = shown_labels(&mut p);
    assert!(on.iter().any(|s| s == back), "the same click opens it while vim mode is on: {on:?}");
}

/// The labels of Settings until one starts with `text` (a background job answers after a moment).
/// The wait ends by the clock, not by a count of frames: on a loaded machine a frame takes long.
fn labels_until(p: &mut P, text: &str) -> Vec<String> {
    let deadline = std::time::Instant::now() + test_dir::HANG_GUARD;
    loop {
        let shown = shown_labels(p);
        if shown.iter().any(|s| s.starts_with(text)) {
            return shown;
        }
        assert!(std::time::Instant::now() < deadline, "no label starting with {text:?} within the hang guard in {shown:?}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// Frames until the job of the vault check is done and its answer is taken in (the page keeps showing the last answer while a new check runs).
fn wait_for_vault_check(p: &mut P) {
    crate::ui_test_support::settle_within(test_dir::HANG_GUARD, || {
        p.frame(Show::Modals, vec![]);
        if p.app.vault_check.running() {
            vec!["the vault check"]
        } else {
            vec![]
        }
    });
}

// spec: IMP-036
#[test]
fn imp_036_the_import_tab_has_the_word_setting_and_says_where_pandoc_is_or_how_to_install_it() {
    let mut p = P::new("settings-import", &[]);
    assert!(!p.app.cfg.docx_import && p.app.cfg.pandoc_path.is_empty(), "off and searching by default");
    // a pandoc that is not there: said in words, with the way to install it on each system
    p.app.cfg.pandoc_path = p.dir.join("no-such-pandoc").to_string_lossy().into_owned();
    p.app.open_settings(SettingsTab::Import);
    let shown = labels_until(&mut p, "pandoc was not found");
    for how in ["Linux: sudo pacman -S pandoc-cli   or   sudo apt install pandoc", "macOS: brew install pandoc", "Windows: winget install JohnMacFarlane.Pandoc", "or see https://pandoc.org/installing.html"] {
        assert!(shown.iter().any(|s| s == how), "{how:?} missing in {shown:?}");
    }
    // the box can be ticked while pandoc is missing
    p.click(Show::Modals, "Import Word files as notes (needs pandoc)");
    assert!(p.app.cfg.docx_import);
    p.click(Show::Modals, "Import Word files as notes (needs pandoc)");
    assert!(!p.app.cfg.docx_import);
    // a pandoc that is there: its version and place, no install help
    #[cfg(unix)]
    {
        let fake = crate::import::docx_tests::fake_pandoc(&p.dir, "pandoc", "echo 'pandoc 9.9.1'");
        p.app.cfg.pandoc_path = fake.to_string_lossy().into_owned();
        p.click(Show::Modals, "Check again");
        let shown = labels_until(&mut p, "pandoc 9.9.1, found at");
        assert!(shown.iter().any(|s| *s == format!("pandoc 9.9.1, found at {}", fake.display())), "{shown:?}");
        assert!(!shown.iter().any(|s| s.starts_with("macOS:")), "no install help when it is found");
        // one that does not run: its words
        let bad = crate::import::docx_tests::fake_pandoc(&p.dir, "pandoc-bad", "echo 'Illegal instruction' >&2; exit 4");
        p.app.cfg.pandoc_path = bad.to_string_lossy().into_owned();
        p.click(Show::Modals, "Check again");
        labels_until(&mut p, &format!("{} does not work: Illegal instruction", bad.display()));
    }
}

// spec: CFG-060
#[test]
fn cfg_060_the_import_tab_has_the_header_list_setting() {
    let mut p = P::new("settings-header-list", &[]);
    assert!(!p.app.cfg.import_header_list, "off by default");
    p.app.open_settings(SettingsTab::Import);
    p.click(Show::Modals, "Header list in the note body");
    assert!(p.app.cfg.import_header_list);
    p.click(Show::Modals, "Header list in the note body");
    assert!(!p.app.cfg.import_header_list);
}

// spec: CFG-074
#[test]
fn cfg_074_the_import_tab_has_the_skip_signatures_setting() {
    let mut p = P::new("settings-skip-signatures", &[]);
    assert!(p.app.cfg.import_skip_signatures, "on by default");
    p.app.open_settings(SettingsTab::Import);
    p.click(Show::Modals, "Skip signatures");
    assert!(!p.app.cfg.import_skip_signatures);
    p.click(Show::Modals, "Skip signatures");
    assert!(p.app.cfg.import_skip_signatures);
}

// spec: CFG-076
#[test]
fn cfg_076_the_import_tab_has_the_leave_out_quoted_setting() {
    let mut p = P::new("settings-leave-out-quoted", &[]);
    assert!(!p.app.cfg.import_leave_out_quoted, "off by default");
    p.app.open_settings(SettingsTab::Import);
    p.click(Show::Modals, "Leave out quoted mails");
    assert!(p.app.cfg.import_leave_out_quoted);
    p.click(Show::Modals, "Leave out quoted mails");
    assert!(!p.app.cfg.import_leave_out_quoted);
}

// spec: CFG-078
#[test]
fn cfg_078_the_editor_tab_has_the_show_thesis_toolbar_box_off_by_default() {
    let mut p = P::new("settings-thesis-toolbar", &[]);
    p.app.open_settings(SettingsTab::Editor);
    assert!(p.shows(Show::Modals, "Show thesis toolbar"), "the Editing section has the box");
    assert!(!p.app.cfg.thesis_toolbar, "off by default");
    p.click(Show::Modals, "Show thesis toolbar");
    assert!(p.app.cfg.thesis_toolbar);
    p.click(Show::Modals, "Show thesis toolbar");
    assert!(!p.app.cfg.thesis_toolbar);
}

// spec: CFG-079
#[test]
fn cfg_079_the_vault_tab_has_the_bibliography_setting_and_says_what_the_file_and_the_open_note_hold() {
    let mut p =
        P::with_files("settings-bibliography", &[("refs.bib", "@misc{smith, title = {S}, year = {2000}}\n@misc{jones, title = {J}, year = {2001}}\n@misc{broken, title = {never closed\n"), ("Thesis.md", "Cites [@smith] and [@nobody].\n")]);
    p.app.open_settings(SettingsTab::Vault);
    assert!(p.shows(Show::Modals, "Bibliography file"), "the vault tab has the setting");
    assert!(!p.shows(Show::Modals, "entries"), "nothing is said while no file is set");
    p.app.vdata.settings.bibliography = "refs.bib".into();
    p.app.open(std::path::Path::new("Thesis.md"), true);
    let ctx = p.ctx.clone();
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        p.app.bib_tick(&ctx);
        if !p.app.bib.running() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(p.shows(Show::Modals, "refs.bib: 2 entries, 1 skipped as bad"), "the file: its entries and the bad one that was skipped");
    assert!(p.shows(Show::Modals, "Thesis.md uses refs.bib and cites 2 keys; not in the bibliography: nobody"), "the open note: its keys and the missing one");
    p.app.vdata.settings.bibliography = "gone.bib".into();
    assert!(p.shows(Show::Modals, "The bibliography “gone.bib” is not a file of the vault."));
}

/// Frames of the Vault tab until the font scan has been taken in.
fn wait_for_font_scan(p: &mut P) {
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while p.app.font_scan.running() || !p.app.font_scan.catalogue().system_ready {
        p.look(Show::Modals);
        assert!(std::time::Instant::now() < end, "the font scan ends");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    p.look(Show::Modals);
}

// spec: CFG-080, CFG-071
#[test]
fn cfg_080_the_vault_tab_has_the_fonts_of_the_exports_and_says_what_each_value_comes_to() {
    let mut p = P::with_files("settings-export-fonts", &[]);
    crate::fonts::test_fonts::Spec::new("Vault Serif", 400, false).write(&p.dir, "fonts/VaultSerif.ttf");
    p.app.vault.as_mut().unwrap().rescan();
    p.app.open_settings(SettingsTab::Vault);
    wait_for_font_scan(&mut p);
    for label in ["Fonts of the exports", "Text", "Headings", "Code", "Look up fonts again"] {
        assert!(p.shows(Show::Modals, label), "{label} is on the Vault tab");
    }
    // nothing is set: no status under the fields; the default is a file of the settings only when it has a value
    assert!(p.app.vdata.settings.print_font.is_empty() && !p.shows(Show::Modals, "Found: Vault Serif (vault, VaultSerif.ttf, bold and italic imitated)"));
    // a family of the vault's fonts/: found, and where from
    p.app.vdata.settings.print_font = "vault serif".into();
    assert!(p.shows(Show::Modals, "Found: Vault Serif (vault, VaultSerif.ttf, bold and italic imitated)"));
    // a font file that is not there, and a name that only TeX Live may know
    p.app.vdata.settings.print_font_mono = "fonts/Nothing.ttf".into();
    p.app.vdata.settings.print_font_sans = "XCharter".into();
    assert!(p.shows(Show::Modals, "the vault's `print_font_mono`: the font file “fonts/Nothing.ttf” was not found; using the template's font."));
    assert!(p.shows(Show::Modals, "“XCharter” is not installed and not in the vault: the built-in PDF will not find it; the LaTeX export asks TeX Live when exporting."));
    // the words of the built-in PDF
    p.app.vdata.settings.print_font = "serif".into();
    assert!(p.shows(Show::Modals, "Liberation Serif (built into the PDF; the LaTeX export keeps the template's font)"));
    // the families the scan found are the list of every field
    assert!(p.app.font_scan.families().names.iter().any(|n| n == "Vault Serif"));
    // the settings search finds it
    let keymap = crate::keys::Keymap::default();
    for query in ["fonts of the exports", "print-font", "typeface"] {
        assert!(crate::settings::registry::search(query, &keymap, &[]).iter().any(|h| h.id == "vault.fonts"), "{query}");
    }
}

// spec: CFG-081, JOB-040
#[test]
fn cfg_081_look_up_fonts_again_reads_the_installed_fonts_anew() {
    let mut p = P::with_files("settings-fonts-again", &[]);
    let sys = crate::fonts::test_fonts::folder("settings-fonts-again-sys");
    crate::fonts::test_fonts::Spec::new("Oldfont", 400, false).write(&sys, "Oldfont.ttf");
    p.app.font_scan = std::mem::take(&mut p.app.font_scan).with_system_dirs(vec![sys.to_path_buf()]);
    p.app.open_settings(SettingsTab::Vault);
    wait_for_font_scan(&mut p);
    assert_eq!(p.app.font_scan.families().names.as_slice(), ["Oldfont"]);
    // a font installed while Shale runs is not there until the person asks
    crate::fonts::test_fonts::Spec::new("Newfont", 400, false).write(&sys, "Newfont.ttf");
    p.look(Show::Modals);
    assert_eq!(p.app.font_scan.families().names.as_slice(), ["Oldfont"]);
    let before = p.app.font_scan.catalogue().generation;
    p.click(Show::Modals, "Look up fonts again");
    wait_for_font_scan(&mut p);
    assert_eq!(p.app.font_scan.families().names.as_slice(), ["Newfont", "Oldfont"]);
    assert_eq!(p.app.font_scan.catalogue().generation, before + 1, "one click, one scan");
}

// spec: CFG-021
#[test]
fn set_002_settings_open_on_a_short_page() {
    let mut p = P::new("settings-short", &[]);
    p.app.open_settings(SettingsTab::Vault);
    let shown = p.look(Show::Modals);
    for hidden in ["Show line numbers in the editor", "Readable line length", "Git sync", "Troubleshooting", "Data usage…"] {
        assert!(!shown.iter().any(|(_, l, _)| l == hidden), "{hidden:?} is not on the first page");
    }
    // a text that wraps is in the list twice, as the whole text and as its first row, in no fixed order: its rect is the union of both,
    // so the height is that of the page and not of whichever came first (#1316: a change of the header changed the order, not the page)
    let rect = |l: &str| shown.iter().filter(|(_, t, _)| t.starts_with(l)).map(|x| x.2).reduce(|a, b| a.union(b)).unwrap_or_else(|| panic!("no {l:?}"));
    let height = rect("Type [[p followed").bottom() - rect("Vault folder").top();
    // 200 points before the raster of NAV-042 (more room between the lines and the items)
    // (plus one line for each of the two boxes of the start screen and the file dialog, #686, #690)
    // (and one for the start-at-login box, #754, and one for the MCP box, #662)
    // (and one for the Add address book button, #834)
    // (and one for the Addons folder field, #890: its example is on the hover and under the field only while it is edited; the Move now row only after a run;
    // the page was 474.4 points with the section's heading, hint and example, about 114 more than before; limit 360 plus one line, measured at the batch run: 390.4)
    // (measured to the bottom of the last text, which wraps into a second line at this width: 408.4, the 390.4 above plus that line)
    assert!(height < 413.0, "the first page is {height} points high");
    p.app.open_settings(SettingsTab::Editor);
    let shown = p.look(Show::Modals);
    let rect = |l: &str| shown.iter().filter(|(_, t, _)| t.starts_with(l)).map(|x| x.2).reduce(|a, b| a.union(b)).unwrap_or_else(|| panic!("no {l:?}"));
    assert!(rect("The colours of the toolbar").bottom() - rect("Cursor while typing").top() > 300.0, "the editor page is the long one");
}

// spec: CFG-022
#[test]
fn set_003_the_tab_list_switches_pages_and_the_last_tab_is_remembered() {
    let mut p = P::new("settings-switch", &[]);
    p.app.open_settings(SettingsTab::Vault);
    for t in [SettingsTab::Addon(crate::settings::addon_tabs::MAIL), SettingsTab::Editor, SettingsTab::Keybindings] {
        p.click(Show::Modals, t.label());
        assert!(matches!(&p.app.modal, Some(Modal::Settings { tab, .. }) if *tab == t), "{t:?}");
    }
    p.key(Show::Modals, Key::Escape);
    assert!(p.app.modal.is_none());
    assert_eq!(crate::settings::last_tab(&p.ctx), SettingsTab::Keybindings, "Settings comes back where it was left");
}

// spec: CFG-023, DATA-036
#[test]
fn set_004_the_simple_mail_calendar_and_feed_settings_are_on_their_tabs() {
    let mut p = P::new("settings-domains", &[]);
    p.app.open_settings(SettingsTab::Addon(crate::settings::addon_tabs::MAIL));
    assert!(p.app.cfg.mail_mark_read);
    p.click(Show::Modals, "Opening a message marks it read on the server");
    assert!(!p.app.cfg.mail_mark_read);
    p.click(Show::Modals, "Mail accounts…");
    assert!(p.app.modal.as_ref().is_some_and(Modal::is_mail_accounts));
    // an account dialog is never replaced by another one (DATA-036): it is closed first
    p.click(Show::Modals, "Done");
    assert!(p.app.modal.is_none());
    p.app.open_settings(SettingsTab::Calendar);
    assert!(p.app.cfg.calendar.week_starts_monday);
    p.click(Show::Modals, "Calendar weeks start on Monday (otherwise Sunday)");
    assert!(!p.app.cfg.calendar.week_starts_monday);
    p.app.open_settings(SettingsTab::Addon(crate::settings::addon_tabs::FEEDS));
    p.click(Show::Modals, "Feed accounts…");
    assert!(p.app.modal.as_ref().is_some_and(Modal::is_social));
}

const TASKS: &str = "# Plan\n\n- [ ] write the report 📅 2026-02-01\n- [x] book the room\n- [ ] call #urgent\n  - [ ] nested step\n";

// spec: TASK-005
#[test]
fn panel_task_list_filters_ticks_and_opens() {
    let mut p = P::with_files("tasks", &[("Plan.md", TASKS)]);
    assert!(p.shows(Show::Tasks, "3 open · 1 done"), "counts");
    assert!(p.shows(Show::Tasks, "write the report") && !p.shows(Show::Tasks, "book the room"), "done tasks are hidden at first");
    // Show done
    p.click(Show::Tasks, "Show done");
    assert!(p.app.tasks.show_done && p.shows(Show::Tasks, "book the room"));
    // the filter box: text or tag
    let r = p.find(Show::Tasks, Some(Role::TextInput), "");
    p.click_rect(Show::Tasks, r, PointerButton::Primary);
    p.type_text(Show::Tasks, "#urgent");
    assert!(p.shows(Show::Tasks, "call") && !p.shows(Show::Tasks, "write the report"));
    p.app.tasks.query = "zzz".into();
    assert!(p.shows(Show::Tasks, "Nothing matches"));
    p.app.tasks.query.clear();
    // only tasks with a due date
    p.click(Show::Tasks, "Only with due date");
    assert!(p.app.tasks.only_due && p.shows(Show::Tasks, "due 2026-02-01") && !p.shows(Show::Tasks, "call"));
    p.click(Show::Tasks, "Only with due date");
    // clicking the note's name opens it
    p.click(Show::Tasks, "Plan");
    assert_eq!(opened(&p.actions()), ["Plan.md"]);
    // the check box queues the tick
    let boxes: Vec<Rect> = p.look(Show::Tasks).iter().filter(|(r, l, _)| *r == Role::CheckBox && l.starts_with("Tick off")).map(|x| x.2).collect();
    assert!(!boxes.is_empty(), "a check box per task");
    p.click_rect(Show::Tasks, *boxes.last().unwrap(), PointerButton::Primary);
    assert!(p.actions().iter().any(|a| matches!(a, Action::ToggleTask { rel, .. } if rel == Path::new("Plan.md"))));
    // a click on the text goes to the line
    let r = p.painted_rect("nested step");
    p.click_rect(Show::Tasks, r, PointerButton::Primary);
    assert!(p.actions().iter().any(|a| matches!(a, Action::GotoLine { rel, line } if rel == Path::new("Plan.md") && *line == 5)));
}

// spec: TASK-007
#[test]
fn task_007_the_panel_lists_a_cancelled_task_with_the_done_ones_and_marks_one_in_progress() {
    let text = "- [-] dropped plan\n- [/] half written\n- [?] ask Ann\n- [x] book the room\n- [!] stamped ✅ 2026-11-26\n";
    let mut p = P::with_files("tasks-states", &[("Plan.md", text)]);
    assert!(p.shows(Show::Tasks, "2 open · 3 done"), "a cancelled task and a stamped one are done, the rest open");
    assert!(p.shows(Show::Tasks, "half written") && p.shows(Show::Tasks, "ask Ann"), "in progress and a custom mark are open");
    assert!(p.shows(Show::Tasks, "◐"), "a task in progress has a marker");
    assert!(!p.shows(Show::Tasks, "dropped plan") && !p.shows(Show::Tasks, "stamped"), "cancelled and stamped tasks are with the done ones");
    p.click(Show::Tasks, "Show done");
    assert!(p.shows(Show::Tasks, "dropped plan") && p.shows(Show::Tasks, "stamped") && p.shows(Show::Tasks, "book the room"));
}

// spec: PERF-001
#[test]
fn perf_001_the_task_view_of_a_big_vault_draws_only_the_rows_in_view() {
    let notes: Vec<(String, String)> = (0..300).map(|n| (format!("Note {n:03}.md"), (0..10).map(|t| format!("- [ ] task {n}-{t}\n")).collect::<String>())).collect();
    let files: Vec<(&str, &str)> = notes.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let mut p = P::with_files("tasksmany", &files);
    assert!(p.shows(Show::Tasks, "3000 open · 0 done"), "the counts are of all the tasks");
    assert!(p.shows(Show::Tasks, "task 0-0") && !p.shows(Show::Tasks, "task 299-9"), "the first rows, not the last");
    let drawn = p.app.tasks.rows.drawn();
    assert!((10..200).contains(&drawn), "{drawn} of 3300 rows drawn");
}

/// 400 notes in a folder of their own and 400 in the vault's top folder, in a short window.
fn big_file_list(tag: &str) -> P {
    let notes: Vec<(String, String)> = (0..400).flat_map(|n| [(format!("Note {n:03}.md"), "x\n".to_string()), (format!("Box/Item {n:03}.md"), "x\n".to_string())]).collect();
    let files: Vec<(&str, &str)> = notes.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    let mut p = P::with_files(tag, &files);
    p.size = Vec2::new(900.0, 600.0);
    p.app.tree.expanded.insert(PathBuf::from("Box"));
    p
}

/// How many rows of the file list were given a place for the pointer to hit in the last frame.
fn tree_rows_with_a_place(p: &mut P) -> usize {
    p.app.drag.tree_targets.clear();
    p.frame(Show::Files, vec![]);
    p.app.drag.tree_targets.iter().filter(|(r, _, _)| r.height() > 0.0).count()
}

// spec: PERF-011
#[test]
fn perf_011_the_file_list_of_a_big_vault_draws_only_the_rows_in_view() {
    let mut p = big_file_list("treemany");
    assert!(p.shows(Show::Files, "Item 000") && p.shows(Show::Files, "Item 005"), "the first rows");
    assert!(!p.shows(Show::Files, "Item 399") && !p.shows(Show::Files, "Note 399"), "not the last rows, 801 rows down");
    let drawn = p.painted.iter().filter(|(t, _)| t.starts_with("Item ") || t.starts_with("Note ")).count();
    assert!((10..80).contains(&drawn), "{drawn} of 800 rows drawn");
    assert!(p.app.tree_rows().len() >= 800, "all rows are there for the keys and the scroll bar");
}

// spec: PERF-011
#[test]
fn perf_011_the_rows_are_made_once_per_state_of_the_list() {
    let mut p = big_file_list("treeonce");
    p.look(Show::Files);
    let made = p.app.tree.rows.builds;
    assert_eq!(made, 1, "once for the first frames");
    p.look(Show::Files);
    assert_eq!(p.app.tree.rows.builds, made, "not again for the next frames");
    // a folder closes
    p.app.tree.expanded.clear();
    p.look(Show::Files);
    assert_eq!(p.app.tree.rows.builds, made + 1, "again when a folder is opened or closed");
    // the sort setting
    p.app.cfg.file_sort = crate::config::FileSort::NameDesc;
    p.look(Show::Files);
    assert_eq!(p.app.tree.rows.builds, made + 2, "again for another sort setting");
    let first = p.app.tree_rows().iter().find(|r| !r.is_folder()).map(|r| r.name.clone());
    assert_eq!(first.as_deref(), Some("Note 399"), "in the new order");
    // a new note on disk
    std::fs::write(p.dir.join("Zeta.md"), "x\n").unwrap();
    p.app.vault.as_mut().unwrap().rescan();
    p.look(Show::Files);
    assert_eq!(p.app.tree.rows.builds, made + 3, "again when the vault changed");
    assert_eq!(p.app.tree_rows().iter().find(|r| !r.is_folder()).map(|r| r.name.as_str()), Some("Zeta"));
}

// spec: PERF-011
#[test]
fn perf_011_the_keys_move_the_selection_and_scroll_to_a_row_that_was_not_drawn() {
    let mut p = big_file_list("treekeys");
    p.look(Show::Files);
    assert!(!p.shows(Show::Files, "Note 399"));
    p.app.tree.sel = Some(PathBuf::from("Box/Item 000.md"));
    p.key(Show::Files, Key::J);
    assert_eq!(p.app.tree.sel.as_deref(), Some(Path::new("Box/Item 001.md")), "j goes to the next file");
    // the selection far below the view (the open note after Ctrl+H): it is scrolled to
    p.app.tree.sel = Some(PathBuf::from("Note 399.md"));
    p.app.tree.scroll = true;
    assert!(p.shows(Show::Files, "Note 399"), "the row far below is drawn after the scroll");
    assert!(!p.app.tree.scroll, "the scroll is done");
    assert!(!p.shows(Show::Files, "Item 000"), "the top rows are out of the drawn rows now");
    p.key(Show::Files, Key::K);
    assert_eq!(p.app.tree.sel.as_deref(), Some(Path::new("Note 398.md")), "k goes to the previous file");
}

// spec: PERF-011
#[test]
fn perf_011_a_row_in_view_still_opens_and_is_a_drop_target_and_the_others_are_not() {
    let mut p = big_file_list("treerows");
    let r = p.row("Item 002");
    p.click_rect(Show::Files, r, PointerButton::Primary);
    assert_eq!(opened(&p.actions()), ["Box/Item 002.md"]);
    let places = tree_rows_with_a_place(&mut p);
    assert!((10..80).contains(&places), "{places} rows with a place of their own");
}

// spec: TASK-005
#[test]
fn panel_task_list_says_so_when_there_are_none() {
    let mut p = P::with_files("notasks", &[("Empty.md", "nothing to do\n")]);
    assert!(p.shows(Show::Tasks, "No tasks yet"));
    assert!(p.shows(Show::Tasks, "0 open · 0 done"));
}

// spec: VAULT-024, BOOK-010, TEX-071, TPL-010
#[test]
fn panel_file_tree_opens_folds_and_offers_menus() {
    let mut p = P::new("tree", &[("Box/Inner.md", "inner\n")]);
    p.app.tree.expanded.clear();
    // a folder opens and closes by a click
    let r = p.row("Box");
    p.click_rect(Show::Files, r, PointerButton::Primary);
    assert!(p.app.tree.expanded.contains(Path::new("Box")));
    p.look(Show::Files);
    assert!(p.painted.iter().any(|(t, _)| t == "Inner"), "its files are listed");
    let r = p.row("Box");
    p.click_rect(Show::Files, r, PointerButton::Primary);
    assert!(!p.app.tree.expanded.contains(Path::new("Box")));
    // a click on a note opens it
    let r = p.row("Notes and links");
    p.click_rect(Show::Files, r, PointerButton::Primary);
    assert_eq!(opened(&p.actions()), ["Notes and links.md"]);
    // the buttons above the tree
    for (tip, what) in [("New note", 0), ("New folder", 1), ("New drawing", 2)] {
        let r = p.find(Show::Files, None, tip);
        p.click_rect(Show::Files, r, PointerButton::Primary);
        let a = p.actions();
        assert!(
            match what {
                0 => matches!(a.as_slice(), [Action::NewNote { .. }]),
                1 => matches!(a.as_slice(), [Action::NewFolder(_)]),
                _ => matches!(a.as_slice(), [Action::NewDrawing { .. }]),
            },
            "{tip}: {} actions",
            a.len()
        );
    }
    p.app.tree.expanded.insert(PathBuf::from("Box"));
    let r = p.find(Show::Files, None, "Collapse all folders");
    p.click_rect(Show::Files, r, PointerButton::Primary);
    assert!(p.app.tree.expanded.is_empty());
    // the menu of a note
    let r = p.row("Notes and links");
    p.click_rect(Show::Files, r, PointerButton::Secondary);
    p.actions();
    p.click(Show::Files, "Open in new tab");
    assert!(matches!(p.actions().as_slice(), [Action::Open { rel, new_tab: true }] if rel == Path::new("Notes and links.md")));
    for (item, want) in [("Export to PDF…", 0), ("Rename…", 1), ("Move to trash", 2)] {
        let r = p.row("Notes and links");
        p.click_rect(Show::Files, r, PointerButton::Secondary);
        p.actions();
        p.click(Show::Files, item);
        let a = p.actions();
        let ok = match want {
            0 => matches!(a.as_slice(), [Action::Export(r)] if r == Path::new("Notes and links.md")),
            1 => matches!(a.as_slice(), [Action::Rename(r)] if r == Path::new("Notes and links.md")),
            _ => matches!(a.as_slice(), [Action::Trash(r)] if r == Path::new("Notes and links.md")),
        };
        assert!(ok, "{item}: {} actions", a.len());
    }
    // the menu of a folder
    for (item, want) in [("New note here", 0), ("New drawing here", 1), ("New folder here", 2), ("Rename…", 3), ("Move to trash", 4), ("Export to PDF…", 5)] {
        let r = p.row("Box");
        p.click_rect(Show::Files, r, PointerButton::Secondary);
        p.actions();
        p.click(Show::Files, item);
        let a = p.actions();
        let ok = match want {
            0 => matches!(a.as_slice(), [Action::NewNote { folder }] if folder == Path::new("Box")),
            1 => matches!(a.as_slice(), [Action::NewDrawing { folder, .. }] if folder == Path::new("Box")),
            2 => matches!(a.as_slice(), [Action::NewFolder(f)] if f == Path::new("Box")),
            3 => matches!(a.as_slice(), [Action::Rename(f)] if f == Path::new("Box")),
            4 => matches!(a.as_slice(), [Action::Trash(f)] if f == Path::new("Box")),
            _ => matches!(a.as_slice(), [Action::ExportFolder(f)] if f == Path::new("Box")),
        };
        assert!(ok, "{item}: {} actions", a.len());
    }
    // the LaTeX starters of TEX-071 are the LaTeX group of "New note from template" (TPL-010): in the folder's menu, for that folder
    let r = p.row("Box");
    p.click_rect(Show::Files, r, PointerButton::Secondary);
    p.actions();
    let r = p.find_starting(Show::Files, "New note from template");
    p.click_rect(Show::Files, r, PointerButton::Primary);
    p.click(Show::Files, "New LaTeX document…");
    assert!(matches!(p.actions().as_slice(), [Action::NewTexDocument { folder }] if folder == Path::new("Box")));
    // the menu of the empty space below the list: the same at the top of the vault
    let r = p.find(Show::Files, None, crate::panels::EMPTY_LIST_SPACE);
    p.click_rect(Show::Files, r, PointerButton::Secondary);
    p.actions();
    let r = p.find_starting(Show::Files, "New note from template");
    p.click_rect(Show::Files, r, PointerButton::Primary);
    p.click(Show::Files, "New LaTeX document…");
    assert!(matches!(p.actions().as_slice(), [Action::NewTexDocument { folder }] if folder.as_os_str().is_empty()));
}

// spec: DEV-020, KEY-013
#[test]
fn dev_020_the_help_button_in_settings_opens_the_user_guide_as_the_vault() {
    let mut p = P::new("userguide-help", &[]);
    let root = crate::known_vaults::canonical(&p.dir).join("guide-data");
    p.app.guide = crate::userguide::Places { files: crate::userguide::tests::SAMPLE, root: Some(root.clone()) };
    p.app.open_settings(SettingsTab::Help);
    let shown = p.look(Show::Modals);
    assert!(shown.iter().any(|(_, l, _)| l == "Help"), "the Help section is shown");
    p.click(Show::Modals, "Open user guide (F1)");
    let copy = root.join(format!("userguide-{}", env!("CARGO_PKG_VERSION")));
    assert!(p.app.modal.is_none(), "Settings closes");
    // the guide is read in the background (NET-019)
    // (this harness draws only the dialogs: it takes in the vault itself)
    crate::ui_test_support::settle_within(test_dir::HANG_GUARD, || {
        p.frame(Show::Modals, vec![]);
        p.app.vault_load_tick(&p.ctx);
        if p.app.vault_load.is_loading() {
            vec!["the loading of a vault"]
        } else {
            vec![]
        }
    });
    assert_eq!(p.app.vault.as_ref().map(|v| v.root.clone()), Some(copy));
}

// spec: DEV-050, DEV-051
#[test]
fn dev_050_the_help_tab_has_restore_and_open_in_buttons() {
    let mut p = P::new("userguide-restore", &[]);
    let root = crate::known_vaults::canonical(&p.dir).join("guide-data");
    p.app.guide = crate::userguide::Places { files: crate::userguide::tests::SAMPLE, root: Some(root.clone()) };
    let copy = crate::userguide::install(crate::userguide::tests::SAMPLE, &root, env!("CARGO_PKG_VERSION")).unwrap();
    std::fs::write(copy.join("Other.md"), "edited\n").unwrap();
    p.app.open_settings(SettingsTab::Help);
    p.look(Show::Modals);
    p.click(Show::Modals, "Restore user guide…");
    assert!(matches!(&p.app.modal, Some(crate::app::Modal::UserGuide(e)) if e.changed == ["Other.md"]), "Settings closes and the question is asked");
    p.app.modal = None;
    p.app.open_settings(SettingsTab::Help);
    p.look(Show::Modals);
    p.click(Show::Modals, "Open user guide in…");
    assert!(p.app.modal.is_none(), "Settings closes");
    assert_eq!(p.app.vault_pick, Some(crate::vault_menu::Purpose::Guide), "the folder is asked for");
}

// spec: VAULT-028
#[test]
fn vault_028_settings_vault_checks_names_in_the_background_and_renames_one_or_all_after_a_question() {
    // names over 200 bytes (two bytes a letter): wrong on every system, and every system holds them
    let (a, c) = ("α".repeat(101), "γ".repeat(101));
    let (a_md, c_md, linker) = (format!("{a}.md"), format!("{c}.md"), format!("[[{a}]] [[{c}]]\n"));
    let trashed = format!(".trash/2026-11-17/{}.md", "ε".repeat(101));
    let mut p = P::with_files("names-check", &[(&a_md, "A\n"), (&c_md, "C\n"), ("Fine.md", "F\n"), ("Linker.md", &linker), (&trashed, "gone\n")]);
    let (a2, c2) = ("α".repeat(98), "γ".repeat(98));
    p.app.open_settings(SettingsTab::Vault);
    let shown = shown_labels(&mut p);
    assert!(shown.iter().any(|l| l == "Check names for Windows and macOS…"));
    assert!(!shown.iter().any(|l| l.contains("would not work")), "nothing is listed before the check");
    p.click(Show::Modals, "Check names for Windows and macOS…");
    let shown = labels_until(&mut p, "2 names would not work on Windows or macOS");
    assert!(shown.iter().any(|l| l.starts_with(&a_md)), "{shown:?}");
    assert!(shown.iter().any(|l| l == "the name is longer than 200 bytes"), "{shown:?}");
    assert!(shown.iter().any(|l| *l == format!("→ {a2}.md")) && shown.iter().any(|l| *l == format!("→ {c2}.md")), "{shown:?}");
    assert!(!shown.iter().any(|l| l.contains('ε') || l.contains("Fine.md")), "the trash and good names are not listed");
    // one at a time
    // the topmost one: the order of the widgets in the accessibility tree follows their ids, not the page
    let seen = p.look(Show::Modals);
    let first = seen.iter().filter(|(r, l, _)| *r == egui::accesskit::Role::Button && l == "Rename").map(|x| x.2).min_by(|a, b| a.top().total_cmp(&b.top())).expect("a Rename button");
    p.click_rect(Show::Modals, first, PointerButton::Primary);
    p.app.finish_move_job();
    let shown = labels_until(&mut p, "1 name would not work on Windows or macOS");
    assert!(p.dir.join(format!("{a2}.md")).exists() && !p.dir.join(&a_md).exists());
    assert_eq!(std::fs::read_to_string(p.dir.join("Linker.md")).unwrap(), format!("[[{a2}]] [[{c}]]\n"), "links are rewritten");
    assert!(shown.iter().any(|l| l.starts_with("Renamed 1 file or folder, updated links in 1 file(s)")), "{shown:?}");
    // all of them: first a question, Cancel changes nothing
    p.click(Show::Modals, "Rename all…");
    let shown = shown_labels(&mut p);
    assert!(shown.iter().any(|l| l == "Rename 1 file or folder? Links to them are updated."), "{shown:?}");
    p.click(Show::Modals, "Cancel");
    assert!(p.dir.join(&c_md).exists());
    p.click(Show::Modals, "Rename all…");
    p.click(Show::Modals, "Rename all");
    p.app.finish_move_job();
    labels_until(&mut p, "All names work on Windows and macOS.");
    assert!(p.dir.join(format!("{c2}.md")).exists() && !p.dir.join(&c_md).exists());
    assert_eq!(std::fs::read_to_string(p.dir.join("Linker.md")).unwrap(), format!("[[{a2}]] [[{c2}]]\n"));
}

// spec: JOB-012
#[test]
fn job_012_the_vault_check_shows_what_it_does_is_off_while_it_runs_and_cancel_stops_it() {
    let mut p = P::with_files("names-cancel", &[("Fine.md", "F\n")]);
    p.app.open_settings(SettingsTab::Vault);
    p.look(Show::Modals);
    // a check that waits until it is cancelled
    p.app.start_vault_check_with(|_, cancel| {
        let end = std::time::Instant::now() + test_dir::HANG_GUARD;
        while !cancel.is_cancelled() {
            assert!(std::time::Instant::now() < end, "Cancel reached the check");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        Err(std::io::ErrorKind::Interrupted.into())
    });
    assert!(p.app.vault_check.running());
    let task = p.app.busy.info(&crate::vault_check::VAULT_CHECK).expect("a task in the registry");
    assert_eq!((task.label.as_str(), task.cancellable), ("Checking file names and links…", true));
    let shown = shown_labels(&mut p);
    assert!(shown.iter().any(|l| l == "Checking file names and links…") && shown.iter().any(|l| l == "Cancel"), "{shown:?}");
    // the button is off, and a second start does nothing
    p.click(Show::Modals, "Check names for Windows and macOS…");
    p.app.start_vault_check();
    assert_eq!(p.app.busy.list().len(), 1);
    p.click(Show::Modals, "Cancel");
    let shown = labels_until(&mut p, "The check was cancelled.");
    assert!(!shown.iter().any(|l| l == "Checking file names and links…") && p.app.busy.list().is_empty() && !p.app.vault_check.running(), "{shown:?}");
    assert!(p.app.vault_check.result.is_none(), "a cancelled check leaves no result");
    // the button is back and the real check runs to the end
    p.click(Show::Modals, "Check names for Windows and macOS…");
    labels_until(&mut p, "All names work on Windows and macOS.");
    assert!(p.app.busy.list().is_empty());
}

// spec: MEDIA-022, VAULT-028
#[test]
fn media_022_the_vault_check_lists_outside_links_by_note_in_the_same_background_job() {
    let outside = test_dir::TestDir::new("panels-outside-check-media");
    std::fs::create_dir_all(outside.join("Media")).unwrap();
    std::fs::write(outside.join("Media/a.png"), b"p").unwrap();
    std::fs::write(outside.join("loose.png"), b"p").unwrap();
    let loose = crate::media::testdata::file_address(&outside.join("loose.png"));
    let note = format!("![[@Media/a.png]] ![[@Media/gone.png]] ![[@Nowhere/x.mp3]] ![](<{}>)\n", loose.replace("%20", " "));
    let mut p = P::with_files("outside-check", &[("Links.md", note.as_str()), ("Plain.md", "no media\n")]);
    p.app.cfg.media_libraries = vec![crate::media::outside::Library { name: "Media".into(), path: outside.join("Media") }];
    p.app.vault.as_mut().unwrap().set_libraries(&p.app.cfg.media_libraries);
    p.app.open_settings(SettingsTab::Vault);
    let shown = shown_labels(&mut p);
    assert!(!shown.iter().any(|l| l.contains("outside the vault")), "nothing is listed before the check: {shown:?}");
    p.app.start_vault_check();
    assert!(p.app.vault_check.running(), "the files are looked up by the job, not by the frame");
    let shown = labels_until(&mut p, "4 links to media outside the vault");
    assert!(shown.iter().any(|l| l.contains("the files are not synced") && l.contains("3 need a look:")), "{shown:?}");
    assert!(shown.iter().any(|l| l == "Links.md"), "by note: {shown:?}");
    assert!(!shown.iter().any(|l| l == "Plain.md"), "a note without outside links is not listed");
    assert!(shown.iter().any(|l| l == "@Media/gone.png") && shown.iter().any(|l| l.starts_with("not found: ") && l.ends_with("gone.png")), "{shown:?}");
    assert!(shown.iter().any(|l| l == "@Nowhere/x.mp3") && shown.iter().any(|l| l == "library “Nowhere” is not set up on this device"), "{shown:?}");
    assert!(shown.iter().any(|l| l.contains("a file link") && l.contains("this computer only")), "{shown:?}");
    assert!(shown.iter().any(|l| l.starts_with("Library “Nowhere” is not set up on this device (Settings → Import): 1 link")), "{shown:?}");
    assert!(!shown.iter().any(|l| l == "@Media/a.png"), "the library link that works is not listed");
    // the names part is there as before
    assert!(shown.iter().any(|l| l == "All names work on Windows and macOS."), "{shown:?}");
    // a vault without outside links says so
    let mut q = P::with_files("outside-check-none", &[("Plain.md", "no media [[Plain]]\n")]);
    q.app.open_settings(SettingsTab::Vault);
    q.click(Show::Modals, "Check names for Windows and macOS…");
    labels_until(&mut q, "No note links a picture, PDF, sound or video from outside the vault.");
    // a library whose folder is set but not there
    p.app.cfg.media_libraries = vec![crate::media::outside::Library { name: "Media".into(), path: outside.join("unplugged") }];
    p.app.vault.as_mut().unwrap().set_libraries(&p.app.cfg.media_libraries);
    p.click(Show::Modals, "Check names for Windows and macOS…");
    // the page still shows the answer of the first check until the new job is done: the label of it is no sign of the new one
    wait_for_vault_check(&mut p);
    let shown = labels_until(&mut p, "4 links to media outside the vault");
    assert!(shown.iter().any(|l| l.starts_with("Library “Media” has its folder ") && l.contains("unplugged") && l.contains("but it is not there: 2 links")), "{shown:?}");
}

// spec: MEDIA-023
#[test]
fn media_023_settings_sync_says_how_many_media_files_are_linked_from_outside_and_not_synced() {
    let mut p = P::with_files("outside-sync-note", &[("Trip.md", "![[@Videos/a.mp4]] ![[@Videos/a.mp4|200]] [[@Videos/b.pdf]]\n"), ("Other.md", "![](<file:///elsewhere/pic.png>) [[Trip]]\n")]);
    p.app.open_settings(SettingsTab::Addon(crate::settings::addon_tabs::SYNC));
    let shown = shown_labels(&mut p);
    let note = shown.iter().find(|l| l.contains("linked from outside the vault")).unwrap_or_else(|| panic!("{shown:?}"));
    assert!(note.starts_with("3 media files are linked from outside the vault and are not synced"), "each file once, however often it is linked: {note}");
    assert!(note.contains("file history"), "{note}");
    assert!(shown.iter().any(|l| l.contains("Settings → Import")), "the way to set the library up: {shown:?}");
    // one file: the singular
    let mut q = P::with_files("outside-sync-note-one", &[("Trip.md", "![[@Videos/a.mp4]]\n")]);
    q.app.open_settings(SettingsTab::Addon(crate::settings::addon_tabs::SYNC));
    assert!(shown_labels(&mut q).iter().any(|l| l.starts_with("1 media file is linked from outside the vault and is not synced")));
    // no links: no note; and the count follows the notes
    let mut r = P::with_files("outside-sync-note-none", &[("Plain.md", "no media\n")]);
    r.app.open_settings(SettingsTab::Addon(crate::settings::addon_tabs::SYNC));
    assert!(!shown_labels(&mut r).iter().any(|l| l.contains("linked from outside the vault")));
    std::fs::write(r.dir.join("Plain.md"), "![[@Videos/c.mp4]]\n").unwrap();
    r.app.vault.as_mut().unwrap().rescan();
    assert!(labels_until(&mut r, "1 media file is linked from outside the vault").len() > 1);
}

/// The text boxes on screen, top to bottom and left to right.
fn text_boxes(p: &mut P) -> Vec<Rect> {
    let mut boxes: Vec<Rect> = p.look(Show::Modals).into_iter().filter(|(r, _, _)| matches!(r, Role::TextInput | Role::MultilineTextInput)).map(|(_, _, rect)| rect).collect();
    boxes.sort_by(|a, b| (a.min.y.round(), a.min.x).partial_cmp(&(b.min.y.round(), b.min.x)).unwrap());
    // the search over all settings is the first box of the Settings window: the numbers are those of the page
    if matches!(p.app.modal, Some(Modal::Settings { .. })) && !boxes.is_empty() {
        boxes.remove(0);
    }
    boxes
}

/// Click into text box number `n` and replace its text.
fn type_into(p: &mut P, n: usize, text: &str) {
    let r = text_boxes(p)[n];
    p.click_rect(Show::Modals, r, PointerButton::Primary);
    p.select_all(Show::Modals);
    if text.is_empty() {
        p.key(Show::Modals, Key::Backspace);
    } else {
        p.type_text(Show::Modals, text);
    }
}

// spec: PPL-001, ZAM-060, CFG-020
#[test]
fn ppl_001_the_vault_tab_adds_renames_and_removes_address_books() {
    use crate::vault_state::{AddressBook, BookKind};
    let mut p = P::new("settings-books", &[]);
    p.app.vdata.settings.people_dir = "Kontakte".into();
    p.app.open_settings(SettingsTab::Vault);
    assert!(p.shows(Show::Modals, "Address books") && p.shows(Show::Modals, "Add address book"));
    // the old setting shows as the one book; the list is not written until something changes
    assert_eq!(p.app.vdata.settings.books().len(), 1);
    assert!(p.app.vdata.settings.address_books.is_empty());
    // add a second
    p.click(Show::Modals, "Add address book");
    assert_eq!(
        p.app.vdata.settings.address_books,
        vec![AddressBook { name: "People".into(), folder: "Kontakte".into(), kind: BookKind::Own, ..Default::default() }, AddressBook { name: "Address book 2".into(), folder: String::new(), kind: BookKind::Own, ..Default::default() }],
        "the old setting became the first entry"
    );
    // rename it and give it a folder (boxes: the vault folder, the addons folder, then name, folder and ID property of each own book, EXT-115)
    type_into(&mut p, 5, "Work");
    type_into(&mut p, 6, "Firma");
    assert_eq!((p.app.vdata.settings.address_books[1].name.as_str(), p.app.vdata.settings.address_books[1].folder.as_str()), ("Work", "Firma"));
    assert_eq!(p.app.vdata.settings.book_folders(), vec!["Kontakte".to_string(), "Firma".to_string()]);
    // change the folder of the first: the old key follows it
    type_into(&mut p, 3, "Nachbarn");
    assert_eq!((p.app.vdata.settings.people_dir.as_str(), p.app.vdata.settings.address_books[0].folder.as_str()), ("Nachbarn", "Nachbarn"));
    // remove the first (the topmost one): the second is the only (and first) one, the old key follows it
    let top_remove = |p: &mut P| {
        let seen = p.look(Show::Modals);
        seen.iter().filter(|(r, l, _)| *r == Role::Button && l == "Remove book").map(|x| x.2).min_by(|a, b| a.min.y.partial_cmp(&b.min.y).unwrap()).expect("a Remove book button")
    };
    let r = top_remove(&mut p);
    p.click_rect(Show::Modals, r, PointerButton::Primary);
    assert_eq!(p.app.vdata.settings.address_books.len(), 1);
    assert_eq!(p.app.vdata.settings.address_books[0].name, "Work");
    assert_eq!(p.app.vdata.settings.people_dir, "Firma");
    // the last one cannot be removed
    let r = top_remove(&mut p);
    p.click_rect(Show::Modals, r, PointerButton::Primary);
    assert_eq!(p.app.vdata.settings.address_books.len(), 1, "the last address book stays");
}

// spec: MEDIA-019, CFG-070
#[test]
fn media_019_the_import_tab_has_the_setting_for_files_from_outside_the_vault_and_it_asks_by_default() {
    use crate::media::intake::OutsideFiles;
    let mut p = P::new("settings-outside", &[]);
    assert_eq!(p.app.cfg.outside_files, OutsideFiles::Ask, "Ask by default");
    p.app.open_settings(SettingsTab::Import);
    for l in ["Files from outside the vault", "Ask", "Copy into the vault", "Link where they are", "Library folders", "Add library"] {
        assert!(p.shows(Show::Modals, l), "{l:?} is on the Import tab");
    }
    p.click(Show::Modals, "Link where they are");
    assert_eq!(p.app.cfg.outside_files, OutsideFiles::Link);
    p.click(Show::Modals, "Copy into the vault");
    assert_eq!(p.app.cfg.outside_files, OutsideFiles::Copy);
    p.click(Show::Modals, "Ask");
    assert_eq!(p.app.cfg.outside_files, OutsideFiles::Ask);
    // another tab does not have it
    p.app.open_settings(SettingsTab::Appearance);
    assert!(!p.shows(Show::Modals, "Link where they are"));
}

// spec: MEDIA-019, CFG-069
#[test]
fn media_019_library_folders_are_added_renamed_and_removed_in_settings_and_a_bad_name_is_said() {
    use crate::media::outside::Library;
    let mut p = P::new("settings-libraries", &[]);
    let folder = test_dir::TestDir::new("libs");
    std::fs::create_dir_all(folder.join("Videos")).unwrap();
    let videos = folder.join("Videos").to_string_lossy().into_owned();
    p.app.open_settings(SettingsTab::Import);
    assert!(p.app.cfg.media_libraries.is_empty());
    // nothing to add yet: the button is off
    let add = |p: &mut P| p.click(Show::Modals, "Add library");
    add(&mut p);
    assert!(p.app.cfg.media_libraries.is_empty(), "no name, no folder");
    // a name that is no name: said, and not added even with a folder
    for (bad, said) in [("a/b", "A name has no / in it"), ("a|b", "A name has none of # | ^ [ ]"), ("CON", "reserved name on Windows")] {
        type_into(&mut p, 0, bad);
        type_into(&mut p, 1, &videos);
        assert!(p.shows(Show::Modals, said), "{bad:?}: {said:?}");
        add(&mut p);
        assert!(p.app.cfg.media_libraries.is_empty(), "{bad:?} is not added");
    }
    // a good name and a folder
    type_into(&mut p, 0, "Videos");
    assert!(!p.shows(Show::Modals, "A name has"), "the message is gone");
    add(&mut p);
    assert_eq!(p.app.cfg.media_libraries, vec![Library { name: "Videos".into(), path: PathBuf::from(&videos) }]);
    assert!(!p.shows(Show::Modals, "This folder is not there") && !p.shows(Show::Modals, "Give the folder"));
    // the same name again, in another case: refused
    type_into(&mut p, 2, "VIDEOS");
    type_into(&mut p, 3, &videos);
    assert!(p.shows(Show::Modals, "Another library has this name"));
    add(&mut p);
    assert_eq!(p.app.cfg.media_libraries.len(), 1);
    // a second library
    type_into(&mut p, 2, "Pics");
    type_into(&mut p, 3, &folder.join("nowhere").to_string_lossy());
    add(&mut p);
    assert_eq!(p.app.cfg.media_libraries.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Videos", "Pics"]);
    assert!(p.shows(Show::Modals, "This folder is not there"), "a folder that is not there is said");
    // rename: in place; a name taken by the other library or an empty one is said, and a path can be changed
    type_into(&mut p, 0, "pics");
    assert!(p.shows(Show::Modals, "Another library has this name"));
    type_into(&mut p, 0, "Films");
    assert_eq!(p.app.cfg.media_libraries[0].name, "Films");
    assert!(!p.shows(Show::Modals, "Another library has this name"));
    type_into(&mut p, 0, "");
    assert!(p.shows(Show::Modals, "Give the library a name"));
    type_into(&mut p, 0, "Films");
    type_into(&mut p, 3, &videos);
    assert_eq!(p.app.cfg.media_libraries[1].path, PathBuf::from(&videos));
    assert!(!p.shows(Show::Modals, "This folder is not there"));
    type_into(&mut p, 3, "");
    assert!(p.shows(Show::Modals, "Give the folder"));
    // remove the first
    let mut removes: Vec<Rect> = p.look(Show::Modals).into_iter().filter(|(r, l, _)| *r == Role::Button && l == "Remove").map(|x| x.2).collect();
    removes.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    assert_eq!(removes.len(), 2);
    p.click_rect(Show::Modals, removes[0], PointerButton::Primary);
    assert_eq!(p.app.cfg.media_libraries.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Pics"]);
}

// spec: VAULT-050
#[test]
fn vault_050_open_in_file_browser_is_in_the_menu_of_a_folder_a_note_another_file_and_the_empty_space_and_shows_the_item() {
    let mut p = P::with_files("reveal", &[("Box/Inner.md", "inner\n"), ("Notes and links.md", "x\n"), ("scan.pdf", "%PDF-1.4\n")]);
    let shown = crate::opener::RevealRecorder::install();
    let root = crate::fsutil::plain_path(std::fs::canonicalize(&p.dir).unwrap());
    for (name, rel) in [("Box", "Box"), ("Notes and links", "Notes and links.md"), ("scan", "scan.pdf")] {
        let r = p.row(name);
        p.click_rect(Show::Files, r, PointerButton::Secondary);
        p.actions();
        p.click(Show::Files, "Open in file browser");
        let a = p.actions();
        assert!(matches!(a.as_slice(), [Action::RevealInFileBrowser(r)] if r == Path::new(rel)), "{rel}: {} actions", a.len());
        p.app.actions = a;
        p.app.process_actions();
    }
    // the empty space below the list is the vault itself
    let r = p.find(Show::Files, None, crate::panels::EMPTY_LIST_SPACE);
    p.click_rect(Show::Files, r, PointerButton::Secondary);
    p.actions();
    p.click(Show::Files, "Open in file browser");
    let a = p.actions();
    assert!(matches!(a.as_slice(), [Action::RevealInFileBrowser(r)] if r.as_os_str().is_empty()));
    p.app.actions = a;
    p.app.process_actions();
    // a folder is opened, a file is shown selected in its folder
    assert_eq!(shown.shown(), [(root.join("Box"), false), (root.join("Notes and links.md"), true), (root.join("scan.pdf"), true), (root, false)]);
    assert!(p.app.toasts.is_empty(), "{:?}", p.app.toasts);
}

// spec: VAULT-050
#[test]
fn vault_050_a_refusal_is_a_toast_and_nothing_is_shown() {
    let mut p = P::with_files("reveal-refused", &[("Notes and links.md", "x\n")]);
    let shown = crate::opener::RevealRecorder::install();
    p.app.actions.push(Action::RevealInFileBrowser(PathBuf::from("Gone.md")));
    p.app.actions.push(Action::RevealInFileBrowser(PathBuf::from("..")));
    p.app.process_actions();
    assert!(shown.shown().is_empty());
    assert_eq!(p.app.toasts.len(), 2, "{:?}", p.app.toasts);
    assert!(p.app.toasts.iter().all(|(m, _)| m.starts_with("Not shown")), "{:?}", p.app.toasts);
}

// spec: VAULT-050
#[test]
fn vault_050_a_file_manager_that_cannot_be_started_ends_in_a_toast_without_blocking() {
    let mut p = P::with_files("reveal-fails", &[("Notes and links.md", "x\n")]);
    let shown = crate::opener::RevealRecorder::failing();
    p.app.actions.push(Action::RevealInFileBrowser(PathBuf::from("Notes and links.md")));
    p.app.process_actions();
    assert_eq!(shown.shown().len(), 1);
    let until = std::time::Instant::now() + test_dir::HANG_GUARD;
    while p.app.toasts.is_empty() && std::time::Instant::now() < until {
        p.app.outside_open_tick();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(p.app.toasts.iter().any(|(m, _)| m.starts_with("Could not show it in the file browser")), "{:?}", p.app.toasts);
}

// spec: DMS-003, DMS-025, DMS-026, DMS-028, DMS-030, DMS-064
#[cfg(unix)]
#[test]
fn dms_025_the_paperless_tab_saves_the_server_in_the_vault_and_the_token_in_the_keyring_tests_the_connection_and_removes_it() {
    use crate::dms::fake_server::{FakePaperless, Response};
    let mut p = P::new("settings-paperless", &[]);
    p.app.open_settings(SettingsTab::Addon(crate::settings::addon_tabs::PAPERLESS));
    for text in ["Paperless-ngx server", "Address", "Token", "Prefix", "A picked document", "Save", "Test connection"] {
        assert!(p.shows(Show::Modals, text), "{text}");
    }
    assert!(!p.shows(Show::Modals, "Remove the server"), "no server yet (DMS-030)");
    // typed values are checked in words and nothing is saved
    p.app.dms.form.as_mut().expect("the form of this vault").url = "https://user:pw@paperless.example".into();
    p.click(Show::Modals, "Save");
    assert!(p.shows(Show::Modals, "must not hold a user name"));
    assert!(p.app.vdata.settings.paperless.is_default());
    // a good server: the settings go to the vault, the token to the keyring and not into any file
    {
        let f = p.app.dms.form.as_mut().unwrap();
        f.url = "https://paperless.example/api/".into();
        f.aliases = "https://paperless.lan\nhttps://paperless.lan/".into();
        f.prefix = "X".into();
        f.pick = crate::dms::settings::Pick::Download;
        f.token = crate::secret::Secret::new("tok-ui-test");
    }
    p.click(Show::Modals, "Save");
    let saved = p.app.vdata.settings.paperless.clone();
    assert_eq!((saved.url.as_str(), saved.aliases.clone(), saved.prefix.as_str(), saved.pick), ("https://paperless.example", vec!["https://paperless.lan".to_string()], "x", crate::dms::settings::Pick::Download));
    assert_eq!(crate::secrets::paperless_secret("https://paperless.example").as_ref().map(|s| s.expose()), Some("tok-ui-test"));
    assert!(p.app.dms.form.as_ref().unwrap().token.is_empty(), "the typed token is gone from the form");
    assert!(!serde_json::to_string(&p.app.vdata.settings).unwrap().contains("tok-ui-test"), "the vault's settings never hold the token");
    assert!(p.shows(Show::Modals, "Remove the server"));
    // the test of the connection, against a pretend server, with the typed token
    let fake = FakePaperless::start(|r| match r.path() {
        "/api/documents/" => Response::json(200, &serde_json::json!({"count": 3, "results": [{"id": 1}]})),
        _ => Response::json(200, &serde_json::json!({"user": {"username": "julia"}})),
    });
    p.app.dms.form.as_mut().unwrap().url = fake.address();
    p.app.dms.form.as_mut().unwrap().token = crate::secret::Secret::new("tok-fake");
    p.click(Show::Modals, "Test connection");
    let mut done = false;
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        if p.shows(Show::Modals, "The token may read documents (3 found).") {
            done = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(done, "the test answered");
    assert!(p.shows(Show::Modals, "Signed in as julia.") && p.shows(Show::Modals, "Paperless-ngx answers API version 10."));
    assert_eq!(fake.requests()[0].header("authorization"), Some("Token tok-fake"), "the typed token was used, not saved");
    // a bad prefix is said in words
    p.app.dms.form.as_mut().unwrap().url = "https://paperless.example".into();
    p.app.dms.form.as_mut().unwrap().prefix = "p".into();
    p.click(Show::Modals, "Save");
    assert!(p.shows(Show::Modals, "is used by another completion"));
    assert_eq!(p.app.vdata.settings.paperless.prefix, "x", "the saved prefix stays");
    // removing the server forgets it at once; its token goes when the vault's settings file holds the settings without it, and no other vault uses it (DMS-030, DMS-011, #1549)
    p.app.cfg.vaults = Default::default();
    let started = crate::settings_file::deletions_started();
    p.click(Show::Modals, "Remove the server");
    assert!(p.app.vdata.settings.paperless.is_default());
    assert!(!p.shows(Show::Modals, "Remove the server"));
    assert!(crate::secrets::paperless_secret("https://paperless.example").is_some(), "the token waits for the file");
    assert!(p.app.leaving.has_vault_notes() && crate::settings_file::deletions_started() == started);
    p.app.vdata.save_settings().unwrap();
    p.app.settle_paperless_tokens();
    assert_eq!(crate::settings_file::deletions_started(), started + 1);
    crate::ui_test_support::poll_until("the token is deleted", || crate::secrets::paperless_secret("https://paperless.example").is_none());
    // the settings are found by the search (CFG-072)
    assert!(crate::settings::registry::ENTRIES.iter().any(|e| e.id == "paperless.server" && e.tab == SettingsTab::Addon(crate::settings::addon_tabs::PAPERLESS)));
}

// spec: DMS-037, DMS-039, DMS-040, DMS-041, DMS-042, DMS-043, DMS-044, DMS-045, DMS-046, DMS-047, DMS-024
#[cfg(unix)]
#[test]
fn dms_040_a_picked_document_is_a_link_that_becomes_the_saved_file_once_the_person_allowed_it() {
    use crate::dms::fake_server::{FakePaperless, Response};
    use crate::dms::settings::{PaperlessVault, Pick};
    let fake = FakePaperless::start(|r| if r.path().ends_with("/download/") { Response::bytes(200, b"%PDF-1.4 a document of the server".to_vec()) } else { Response::json(404, &serde_json::json!({})) });
    let mut p = P::new("dms-download", &[("Inbox.md", "# Inbox\n\nSee here:\n")]);
    let note = std::path::Path::new("Inbox.md");
    p.app.open(note, false);
    let ctx = p.ctx.clone();
    // no server: nothing is done (DMS-030)
    p.app.dms_pick(7, "Rechnung", note, String::new(), true, &ctx);
    assert!(p.app.modal.is_none() && p.app.dms.downloads.is_empty());
    p.app.vdata.settings.paperless = PaperlessVault { url: fake.address(), ..PaperlessVault::default() };
    crate::secrets::paperless_save(&fake.address(), &crate::secret::Secret::new("tok-dl"));
    let link = format!("[Rechnung]({}/documents/7/details)", fake.address());
    // the vault's default is a link: no question, no download
    p.app.dms_pick(7, "Rechnung", note, link.clone(), false, &ctx);
    assert!(p.app.modal.is_none() && p.app.dms.downloads.is_empty());
    // Alt+Shift+L takes the other one: a download, which asks first (DMS-043)
    p.app.dms_pick(7, "Rechnung", note, link.clone(), true, &ctx);
    assert!(matches!(p.app.modal, Some(Modal::PaperlessConsent { id: 7, .. })));
    assert!(p.app.dms.downloads.is_empty(), "nothing is fetched before the yes");
    // the placeholder is in the note
    let seen = p.app.notes.get(note).unwrap().text.clone();
    p.app.edit_note_text(note, &seen, |t| Some(format!("{t}{link}\n")));
    for text in ["Save Paperless documents in this vault?", "Allow", "Not now"] {
        assert!(p.shows(Show::Modals, text), "{text}");
    }
    p.click(Show::Modals, "Allow");
    assert!(p.app.modal.is_none());
    assert_eq!(p.app.dms.downloads.len(), 1, "the download runs");
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while !p.app.dms.downloads.is_empty() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(25));
        p.app.dms_tick(&ctx);
    }
    assert!(p.app.dms.downloads.is_empty(), "the download ended");
    // the link became the file (DMS-040), with the source next to it (DMS-042)
    let text = p.app.notes.get(note).unwrap().text.clone();
    assert!(!text.contains(&format!("{link}\n")), "the placeholder is gone: {text}");
    let at = text.find("[[z_media/").unwrap_or_else(|| panic!("{text}"));
    let tail = &text[at..];
    let file = &tail[2..tail.find("]]").unwrap()];
    assert!(file.ends_with(".pdf") && file.contains("Rechnung"), "{file}");
    assert!(tail.contains(&format!("([Rechnung in Paperless]({}/documents/7/details))", fake.address())), "{tail}");
    // an ordinary PDF of the vault in the media folder (DMS-046, DMS-047), and the record (DMS-042)
    let root = p.app.vault.as_ref().unwrap().root.clone();
    assert_eq!(std::fs::read(root.join(file)).unwrap(), b"%PDF-1.4 a document of the server");
    let record = crate::dms::origin::load(&root);
    assert_eq!((record.len(), record[0].file.as_str(), record[0].id), (1, file, 7));
    assert_eq!(fake.requests()[0].header("authorization"), Some("Token tok-dl"));
    // the answer is kept: the next download of this vault asks no more (DMS-043)
    assert!(crate::dms::consent::given(&root));
    p.app.dms_pick(7, "Rechnung", note, link.clone(), true, &ctx);
    assert!(p.app.modal.is_none());
    assert_eq!(p.app.dms.downloads.len(), 1);
    p.app.vdata.settings.paperless.pick = Pick::Download;
    // a note that says `paperless: link` keeps the link although the vault downloads (DMS-039)
    let seen = p.app.notes.get(note).unwrap().text.clone();
    p.app.edit_note_text(note, &seen, |t| Some(format!("---\npaperless: link\n---\n{t}")));
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        if p.app.dms.downloads.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        p.app.dms_tick(&ctx);
    }
    let before = std::fs::read_dir(root.join("z_media")).map(|d| d.count()).unwrap_or(0);
    p.app.dms_pick(8, "Brief", note, format!("[Brief]({}/documents/8/details)", fake.address()), false, &ctx);
    assert!(p.app.dms.downloads.is_empty(), "the note's key wins over the vault's default");
    assert_eq!(std::fs::read_dir(root.join("z_media")).map(|d| d.count()).unwrap_or(0), before);
}

// spec: SYNC-147, DMS-040
#[cfg(unix)]
#[test]
fn sync_147_a_download_that_arrives_while_the_files_are_busy_is_kept_and_written_in_a_later_frame() {
    use crate::dms::fake_server::{FakePaperless, Response};
    use crate::dms::settings::PaperlessVault;
    let fake = FakePaperless::start(|r| if r.path().ends_with("/download/") { Response::bytes(200, b"%PDF-1.4 a document of the server".to_vec()) } else { Response::json(404, &serde_json::json!({})) });
    let mut p = P::new("dms-download-busy", &[("Inbox.md", "# Inbox\n\nSee here:\n")]);
    let note = std::path::Path::new("Inbox.md");
    p.app.open(note, false);
    let ctx = p.ctx.clone();
    p.app.vdata.settings.paperless = PaperlessVault { url: fake.address(), ..PaperlessVault::default() };
    crate::secrets::paperless_save(&fake.address(), &crate::secret::Secret::new("tok-dl-busy"));
    let link = format!("[Rechnung]({}/documents/7/details)", fake.address());
    p.app.dms_pick(7, "Rechnung", note, link.clone(), true, &ctx);
    let seen = p.app.notes.get(note).unwrap().text.clone();
    p.app.edit_note_text(note, &seen, |t| Some(format!("{t}{link}\n")));
    p.click(Show::Modals, "Allow");
    // another holder has the files from the start of the download to the end of the test
    let media = |root: &std::path::Path| std::fs::read_dir(root.join("z_media")).map(|d| d.flatten().map(|e| e.file_name()).collect::<std::collections::BTreeSet<_>>()).ok();
    let media_before = media(p.app.vault.as_ref().unwrap().root.as_path());
    let held = p.app.sync.tree.try_hold().expect("a new window has the lock free");
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while p.app.dms.arrived.is_empty() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(25));
        p.app.dms_tick(&ctx);
    }
    let root = p.app.vault.as_ref().unwrap().root.clone();
    // the break: take the `try_hold_sync_tree` out of `dms_arrived`, so the file is written at once
    assert_eq!(p.app.dms.arrived.len(), 1, "the file that arrived is kept");
    assert!(p.app.dms.downloads.is_empty());
    assert!(crate::dms::origin::load(&root).is_empty(), "nothing was recorded");
    assert!(p.app.notes.get(note).unwrap().text.contains(&format!("{link}\n")), "the note keeps its link");
    assert_eq!(media(&root), media_before, "nothing was made in the media folder");
    assert_eq!(p.app.sync.tree.waits_here(), 0, "the window did not wait for the lock");
    drop(held);
    p.app.dms_tick(&ctx);
    assert!(p.app.dms.arrived.is_empty(), "written in the next frame");
    assert_eq!(crate::dms::origin::load(&root).len(), 1, "written once");
    assert!(!p.app.notes.get(note).unwrap().text.contains(&format!("{link}\n")), "the placeholder became the file");
}

// spec: DMS-040
#[cfg(unix)]
#[test]
fn dms_040_a_download_that_fails_leaves_the_link_and_says_why() {
    use crate::dms::fake_server::{FakePaperless, Response};
    use crate::dms::settings::{PaperlessVault, Pick};
    let fake = FakePaperless::start(|_| Response::json(404, &serde_json::json!({"detail": "Not found."})));
    let mut p = P::new("dms-download-fail", &[("Inbox.md", "# Inbox\n")]);
    let note = std::path::Path::new("Inbox.md");
    p.app.open(note, false);
    let ctx = p.ctx.clone();
    p.app.vdata.settings.paperless = PaperlessVault { url: fake.address(), pick: Pick::Download, ..PaperlessVault::default() };
    // no token on this computer yet: it is said, and the document stays a link
    assert!(crate::secrets::paperless_secret(&fake.address()).is_none());
    let root = p.app.vault.as_ref().unwrap().root.clone();
    crate::dms::consent::give(&root).unwrap();
    let link = format!("[Brief]({}/documents/3/details)", fake.address());
    p.app.dms_pick(3, "Brief", note, link.clone(), false, &ctx);
    assert!(p.app.dms.downloads.is_empty());
    crate::secrets::paperless_save(&fake.address(), &crate::secret::Secret::new("tok"));
    let before = p.app.notes.get(note).unwrap().text.clone();
    p.app.dms_pick(3, "Brief", note, link, false, &ctx);
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        if p.app.dms.downloads.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        p.app.dms_tick(&ctx);
    }
    assert!(p.app.dms.downloads.is_empty());
    assert_eq!(p.app.notes.get(note).unwrap().text, before, "the note is untouched");
    let (y, m, _) = crate::media::local_date();
    assert!(crate::dms::origin::load(&root).is_empty() && !root.join(format!("z_media/{y}/{m:02}")).exists(), "nothing was saved");
}

/// A window with a Paperless server that answers a download, the vault set to download, and `Inbox.md` holding `text`.
#[cfg(unix)]
fn paperless_download(tag: &str, text: &str) -> (P, crate::dms::fake_server::FakePaperless, String) {
    use crate::dms::fake_server::{FakePaperless, Response};
    use crate::dms::settings::{PaperlessVault, Pick};
    let fake = FakePaperless::start(|r| if r.path().ends_with("/download/") { Response::bytes(200, b"%PDF-1.4 a document of the server".to_vec()) } else { Response::json(404, &serde_json::json!({})) });
    let url = format!("{}/documents/7/details", fake.address());
    let text = text.replace("URL", &url);
    let mut p = P::new(tag, &[("Inbox.md", &text)]);
    p.app.open(std::path::Path::new("Inbox.md"), false);
    p.app.vdata.settings.paperless = PaperlessVault { url: fake.address(), pick: Pick::Download, ..PaperlessVault::default() };
    crate::secrets::paperless_save(&fake.address(), &crate::secret::Secret::new("tok-bar"));
    (p, fake, url)
}

#[cfg(unix)]
fn paperless_done(p: &mut P) {
    let ctx = p.ctx.clone();
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        if p.app.dms.downloads.is_empty() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
        p.app.dms_tick(&ctx);
    }
    assert!(p.app.dms.downloads.is_empty(), "the download ended");
}

/// What the one file saved makes of the placeholder of a document with `title`, as it stands outside a table.
#[cfg(unix)]
fn paperless_arrived(p: &P, title: &str) -> String {
    let record = crate::dms::origin::load(&p.app.vault.as_ref().unwrap().root);
    assert_eq!(record.len(), 1, "the file is saved and recorded");
    let base = p.app.vdata.settings.paperless.url.clone();
    crate::dms::pick::arrived(&crate::media::link_for(std::path::Path::new(&record[0].file)), &base, 7, title)
}

// spec: DMS-069, DMS-043
#[cfg(unix)]
#[test]
fn dms_069_a_link_in_a_table_row_becomes_the_file_in_its_cell_and_consent_is_asked_first() {
    const ROW: &str = "| a | b |\n|---|---|\n| [Plan A1\\|22](URL) | x |\n";
    let (mut p, fake, url) = paperless_download("dms-bar-row", ROW);
    let note = std::path::Path::new("Inbox.md");
    let ctx = p.ctx.clone();
    let link = format!("[Plan A1\\|22]({url})");
    p.app.dms_pick(7, "Plan A1|22", note, link.clone(), false, &ctx);
    assert!(matches!(&p.app.modal, Some(Modal::PaperlessConsent { link: l, .. }) if *l == link), "asked first, with the link as written");
    assert!(fake.requests().is_empty() && p.app.dms.downloads.is_empty());
    p.click(Show::Modals, "Allow");
    paperless_done(&mut p);
    let put = crate::markdown::escape_bars(&paperless_arrived(&p, "Plan A1|22"));
    let text = crate::note_props::unstamped(&p.app.notes[note].text);
    assert_eq!(text, ROW.replace("URL", &url).replace(&link, &put));
    let row = text.lines().nth(2).unwrap();
    assert_eq!(crate::table::split_cells(row).len(), 2, "{row}");
}

// spec: DMS-069
#[cfg(unix)]
#[test]
fn dms_069_a_title_with_a_bar_outside_a_table_gets_no_backslash() {
    let (mut p, _fake, url) = paperless_download("dms-bar-out", "See [Plan A1|22](URL) now.\n");
    let note = std::path::Path::new("Inbox.md");
    let ctx = p.ctx.clone();
    crate::dms::consent::give(&p.app.vault.as_ref().unwrap().root).unwrap();
    p.app.dms_pick(7, "Plan A1|22", note, format!("[Plan A1|22]({url})"), false, &ctx);
    paperless_done(&mut p);
    let put = paperless_arrived(&p, "Plan A1|22");
    assert!(!put.contains('\\'), "{put}");
    assert_eq!(crate::note_props::unstamped(&p.app.notes[note].text), format!("See {put} now.\n"));
}

// spec: DMS-069
#[cfg(unix)]
#[test]
fn dms_069_a_link_that_is_edited_or_there_twice_leaves_the_note_as_it_is_and_the_file_is_saved() {
    let cases = [("dms-bar-edit", "| a |\n|---|\n| [Plan A1\\|23](URL) |\n", "is not in the note any more"), ("dms-bar-twice", "| a |\n|---|\n| [Plan A1\\|22](URL) |\n| [Plan A1\\|22](URL) |\n", "is in the note more than once")];
    for (tag, before, says) in cases {
        let (mut p, _fake, url) = paperless_download(tag, before);
        let note = std::path::Path::new("Inbox.md");
        let ctx = p.ctx.clone();
        let root = p.app.vault.as_ref().unwrap().root.clone();
        crate::dms::consent::give(&root).unwrap();
        let (text, disk) = (p.app.notes[note].text.to_string(), std::fs::read(root.join(note)).unwrap());
        p.app.dms_pick(7, "Plan A1|22", note, format!("[Plan A1\\|22]({url})"), false, &ctx);
        paperless_done(&mut p);
        paperless_arrived(&p, "Plan A1|22");
        assert_eq!(p.app.notes[note].text.to_string(), text, "{tag}");
        assert!(!p.app.notes[note].dirty, "{tag}");
        assert_eq!(std::fs::read(root.join(note)).unwrap(), disk, "{tag}");
        assert!(p.app.toasts.iter().any(|(t, _)| t.contains(says)), "{tag}: {:?}", p.app.toasts);
    }
}

// spec: DMS-069, DMS-058
#[cfg(unix)]
#[test]
fn dms_069_a_link_already_in_a_table_row_is_downloaded_into_its_cell() {
    const ROW: &str = "| a |\n|---|\n| [Plan A1\\|22](URL) |\n";
    let (mut p, _fake, url) = paperless_download("dms-bar-menu", ROW);
    let note = std::path::Path::new("Inbox.md");
    let ctx = p.ctx.clone();
    p.app.dms_download_link(note, &url, &ctx);
    // (the document is named as it is read, not as the row writes it)
    assert!(matches!(&p.app.modal, Some(Modal::PaperlessConsent { title, .. }) if title == "Plan A1|22"));
    p.click(Show::Modals, "Allow");
    paperless_done(&mut p);
    let put = crate::markdown::escape_bars(&paperless_arrived(&p, "Plan A1|22"));
    assert_eq!(crate::note_props::unstamped(&p.app.notes[note].text), format!("| a |\n|---|\n| {put} |\n"));
}

// spec: DMS-058, DMS-040, DMS-043, DMS-061
#[cfg(unix)]
#[test]
fn dms_058_the_menu_items_open_copy_and_download_with_the_link_in_the_note_as_the_placeholder() {
    use crate::dms::fake_server::{FakePaperless, Response};
    use crate::dms::links::{Choice, Pick, Recogniser};
    use crate::dms::settings::PaperlessVault;
    let fake = FakePaperless::start(|r| if r.path().ends_with("/download/") { Response::bytes(200, b"%PDF-1.4 a linked document".to_vec()) } else { Response::json(404, &serde_json::json!({})) });
    let alias = "https://paperless.lan";
    let mut p = P::with_files("dms-link-menu", &[("Inbox.md", "")]);
    let note = std::path::Path::new("Inbox.md");
    p.app.open(note, false);
    let ctx = p.ctx.clone();
    p.app.vdata.settings.paperless = PaperlessVault { url: fake.address(), aliases: vec![alias.to_string()], ..PaperlessVault::default() };
    crate::secrets::paperless_save(&fake.address(), &crate::secret::Secret::new("tok-link"));
    let url = format!("{alias}/documents/7/details");
    let link = format!("[Rechnung]({url})");
    let seen = p.app.notes.get(note).unwrap().text.clone();
    p.app.edit_note_text(note, &seen, |t| Some(format!("{t}Read {link} now.\n")));
    let pick = |app: &ShaleApp, choice: Choice| {
        assert!(Recogniser::of(&app.vdata.settings.paperless).unwrap().recognise(&url).is_some(), "an alias is a Paperless link");
        Pick { choice, rel: note.to_path_buf(), url: url.clone() }
    };
    // Open: the system browser, with the address as it is written, never a request of Shale's own
    let open = pick(&p.app, Choice::Open);
    p.app.dms_link_pick(open, &ctx);
    assert!(p.app.actions.iter().any(|a| matches!(a, Action::OpenUrl(u) if *u == url)));
    p.app.actions.clear();
    // Copy address
    let copy = pick(&p.app, Choice::CopyAddress);
    p.app.dms_link_pick(copy, &ctx);
    assert!(p.app.toasts.iter().any(|(t, _)| t == "Copied the address"));
    assert!(fake.requests().is_empty(), "neither of them asks the server");
    // Download of a link to another address: not ours, nothing happens (DMS-061)
    p.app.dms_download_link(note, "https://example.org/documents/7/details", &ctx);
    assert!(p.app.modal.is_none() && p.app.dms.downloads.is_empty());
    assert!(p.app.toasts.iter().any(|(t, _)| t.contains("not a link to the Paperless server")));
    // Download asks for the consent of the vault first, with the link that stands in the note as the placeholder (DMS-043)
    let download = pick(&p.app, Choice::Download);
    p.app.dms_link_pick(download, &ctx);
    assert!(matches!(&p.app.modal, Some(Modal::PaperlessConsent { id: 7, title, link: l, .. }) if title == "Rechnung" && *l == link), "{:?}", p.app.modal.is_some());
    p.click(Show::Modals, "Allow");
    assert_eq!(p.app.dms.downloads.len(), 1, "the download runs");
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while !p.app.dms.downloads.is_empty() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(25));
        p.app.dms_tick(&ctx);
    }
    assert!(p.app.dms.downloads.is_empty(), "the download ended");
    // the link of the note, whatever address it used, became the file with the source on the server's base address beside it
    let text = p.app.notes.get(note).unwrap().text.clone();
    assert!(!text.contains(&link), "the link is gone: {text}");
    assert!(text.contains("Read [[z_media/") && text.contains(".pdf]] ([Rechnung in Paperless](") && text.contains(&format!("{}/documents/7/details)) now.", fake.address())), "{text}");
    assert_eq!(fake.requests().len(), 1, "one request, to the server of the settings");
    assert_eq!((fake.requests()[0].path(), fake.requests()[0].header("authorization")), ("/api/documents/7/download/", Some("Token tok-link")));
    // the link is not in the note any more: said, nothing started
    let again = pick(&p.app, Choice::Download);
    p.app.dms_link_pick(again, &ctx);
    assert!(p.app.toasts.iter().any(|(t, _)| t == "The link is not in the note any more"));
    assert!(p.app.dms.downloads.is_empty());
}

// spec: DMS-059, DMS-061
#[cfg(unix)]
#[test]
fn dms_059_a_hover_reads_the_document_once_on_a_task_with_the_token_and_shows_no_error_banner() {
    use crate::dms::fake_server::{FakePaperless, Response};
    use crate::dms::links::{self, Peek};
    use crate::dms::settings::PaperlessVault;
    let fake = FakePaperless::start(|r| match r.path() {
        "/api/documents/7/" => Response::json(200, &serde_json::json!({"id": 7, "title": "Rechnung Mars", "created": "2026-03-01", "correspondent": 2, "document_type": null, "tags": []})),
        "/api/correspondents/" => Response::json(200, &serde_json::json!({"count": 1, "results": [{"id": 2, "name": "Muller"}]})),
        _ => Response::json(404, &serde_json::json!({})),
    });
    let mut p = P::with_files("dms-preview", &[("Inbox.md", "")]);
    let ctx = p.ctx.clone();
    p.app.vdata.settings.paperless = PaperlessVault { url: fake.address(), ..PaperlessVault::default() };
    crate::secrets::paperless_save(&fake.address(), &crate::secret::Secret::new("tok-peek"));
    p.app.dms_tick(&ctx);
    // what a view does with the link under the pointer
    let url = format!("{}/documents/7/details", fake.address());
    let doc = links::recognise_in(&ctx, &url).expect("the server's own link");
    assert_eq!(links::peek_in(&ctx, &doc), Peek::Loading);
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while !matches!(p.app.dms.previews.shared.peek(7), Some(Peek::Ready(_) | Peek::Failed)) && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(25));
        p.app.dms_tick(&ctx);
    }
    match links::peek_in(&ctx, &doc) {
        Peek::Ready(preview) => assert_eq!((preview.title.as_str(), preview.detail().as_str()), ("Rechnung Mars", "2026-03-01 · Muller")),
        other => panic!("{other:?}"),
    }
    // asked for again by every frame of the hover, read once
    for _ in 0..3 {
        links::peek_in(&ctx, &doc);
        p.app.dms_tick(&ctx);
    }
    let requests = fake.requests();
    assert_eq!(requests.iter().filter(|r| r.path() == "/api/documents/7/").count(), 1, "{requests:?}");
    assert!(requests.iter().all(|r| r.method == "GET" && r.header("authorization") == Some("Token tok-peek")), "{requests:?}");
    assert!(p.app.toasts.is_empty(), "a preview never raises a banner");
    // an address that is not the server's is never asked for
    assert!(links::recognise_in(&ctx, "https://example.org/documents/7/details").is_none());
    assert!(links::recognise_in(&ctx, &format!("{}.evil.test/documents/7/details", fake.address())).is_none());
}

#[cfg(unix)]
/// A pretend Paperless for the uploads: `duplicate` makes the checksum lookup find a document; every upload becomes document 77.
fn upload_fake(duplicate: std::sync::Arc<std::sync::atomic::AtomicBool>) -> crate::dms::fake_server::FakePaperless {
    use crate::dms::fake_server::{FakePaperless, Request, Response};
    use serde_json::json;
    FakePaperless::start(move |r: &Request| match (r.method.as_str(), r.path()) {
        ("GET", "/api/documents/") if duplicate.load(std::sync::atomic::Ordering::SeqCst) => Response::json(200, &json!({"results": [{"id": 9, "title": "Already there"}]})),
        ("GET", "/api/documents/") => Response::json(200, &json!({"results": []})),
        ("POST", "/api/documents/post_document/") => Response::json(200, &json!("0a1b2c3d-0000-4000-8000-123456789abc")),
        ("GET", "/api/tasks/") => Response::json(200, &json!([{"status": "SUCCESS", "related_document_ids": [77]}])),
        ("GET", "/api/correspondents/") => Response::json(200, &json!({"results": [{"id": 2, "name": "Finanzamt"}]})),
        ("GET", "/api/document_types/") => Response::json(200, &json!({"results": [{"id": 3, "name": "Rechnung"}]})),
        ("GET", "/api/tags/") => Response::json(200, &json!({"results": [{"id": 5, "name": "steuer"}]})),
        ("GET", "/api/users/") => Response::json(200, &json!({"results": [{"id": 1, "username": "admin"}]})),
        _ => Response::json(404, &json!({})),
    })
}

#[cfg(unix)]
/// Frames of the app until the uploads that run have ended or a question has come up, bounded.
fn finish_uploads(p: &mut P) {
    let ctx = p.ctx.clone();
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        if p.app.dms.uploads.is_empty() && p.app.dms.asks.is_empty() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        p.app.dms_tick(&ctx);
        if p.app.modal.is_some() {
            return;
        }
    }
    panic!("the upload did not end");
}

#[cfg(unix)]
fn said(p: &P, what: &str) -> bool {
    p.app.toasts.iter().any(|(m, _)| m.contains(what))
}

#[cfg(unix)]
fn posts(fake: &crate::dms::fake_server::FakePaperless) -> Vec<String> {
    fake.requests().into_iter().filter(|r| r.method == "POST").map(|r| String::from_utf8_lossy(&r.body).into_owned()).collect()
}

#[cfg(unix)]
fn details_form(p: &mut P) -> &mut crate::dms::upload_ui::Form {
    let Some(Modal::PaperlessUpload(d)) = &mut p.app.modal else { panic!("the upload dialog is open") };
    let crate::dms::upload_ui::Stage::Details(f) = &mut d.stage else { panic!("the details stage") };
    f
}

// spec: DMS-030, DMS-048, DMS-052, DMS-053, DMS-054, DMS-055, DMS-056, DMS-005, DMS-024
#[cfg(unix)]
#[test]
fn dms_048_the_link_under_the_cursor_is_uploaded_after_the_consent_and_the_paperless_link_comes_next_to_it() {
    use crate::dms::settings::PaperlessVault;
    let fake = upload_fake(Default::default());
    let mut p = P::with_files("dms-upload", &[("Inbox.md", "# Inbox\n\nThe scan: [Scan](Scan.pdf) and more\n"), ("Scan.pdf", "%PDF-1.4 a scan")]);
    let (note, ctx) = (std::path::Path::new("Inbox.md"), p.ctx.clone());
    p.app.open(note, false);
    let root = p.app.vault.as_ref().unwrap().root.clone();
    // no server, a note that is no type Paperless takes, no token: a word each, nothing sent (DMS-030, DMS-048)
    p.app.dms_upload(std::path::Path::new("Scan.pdf"), false, None, &ctx);
    assert!(said(&p, "no server for this vault") && p.app.modal.is_none());
    p.app.vdata.settings.paperless = PaperlessVault { url: fake.address(), ..PaperlessVault::default() };
    p.app.dms_upload(note, false, None, &ctx);
    assert!(said(&p, "takes no “.md” file") && p.app.modal.is_none());
    p.app.dms_upload(std::path::Path::new("Scan.pdf"), false, None, &ctx);
    assert!(said(&p, "no token on this computer") && p.app.modal.is_none());
    crate::secrets::paperless_save(&fake.address(), &crate::secret::Secret::new("tok-up"));
    // the cursor is off every link
    p.app.dms_upload_at_cursor(note, false, &ctx);
    assert!(said(&p, "Put the cursor on a link") && p.app.modal.is_none());
    // the cursor on the link: the first upload asks for the consent (DMS-054); "Not now" sends nothing
    let text = p.app.notes.get(note).unwrap().text.clone();
    let at = text.find("Scan]").unwrap();
    let active = p.app.tabbar.active;
    p.app.tabbar.tabs[active].editor.restore_selection_chars(&ctx, &text, (at, at));
    p.app.dms_upload_at_cursor(note, false, &ctx);
    assert!(matches!(&p.app.modal, Some(Modal::PaperlessUpload(d)) if matches!(d.stage, crate::dms::upload_ui::Stage::Consent { details: false })));
    for t in ["Send files to Paperless?", "Allow", "Not now"] {
        assert!(p.shows(Show::Modals, t), "{t}");
    }
    p.click(Show::Modals, "Not now");
    assert!(p.app.modal.is_none() && p.app.dms.uploads.is_empty() && fake.requests().is_empty(), "no yes, no request");
    assert!(!crate::dms::consent::given(&root));
    // Allow: the quick upload runs as a job with the file's name as the title (DMS-049, DMS-055)
    p.app.dms_upload_at_cursor(note, false, &ctx);
    p.click(Show::Modals, "Allow");
    assert!(p.app.modal.is_none() && crate::dms::consent::given(&root));
    assert_eq!(p.app.dms.uploads.len(), 1, "the upload runs");
    assert!(p.app.busy_jobs().contains(&"the Paperless transfers"));
    finish_uploads(&mut p);
    assert!(p.app.dms.uploads.is_empty() && p.app.modal.is_none());
    // the Paperless link is next to the local one, and the local file is kept (DMS-052)
    let after = p.app.notes.get(note).unwrap().text.clone();
    assert!(after.contains(&format!("[Scan](Scan.pdf) ([Scan in Paperless]({}/documents/77/details))", fake.address())), "{after}");
    assert_eq!(std::fs::read(root.join("Scan.pdf")).unwrap(), b"%PDF-1.4 a scan");
    let record = crate::dms::origin::load(&root);
    assert_eq!((record.len(), record[0].file.as_str(), record[0].id, record[0].sha256.clone()), (1, "Scan.pdf", 77, crate::digest::sha256_hex(b"%PDF-1.4 a scan")));
    // how it ended is told with the address of the document (DMS-053)
    assert!(said(&p, &format!("“Scan” is uploaded as document 77: {}/documents/77/details", fake.address())));
    let sent = posts(&fake);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("name=\"title\"\r\n\r\nScan") && sent[0].contains("%PDF-1.4 a scan"), "{}", sent[0]);
    assert_eq!(fake.requests().iter().find(|r| r.method == "POST").unwrap().header("authorization"), Some("Token tok-up"));
}

// spec: DMS-050, DMS-053
#[cfg(unix)]
#[test]
fn dms_050_a_file_the_server_has_already_is_shown_with_its_document_and_goes_up_only_when_the_person_says_so() {
    use crate::dms::settings::PaperlessVault;
    let duplicate = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let fake = upload_fake(duplicate);
    let mut p = P::with_files("dms-upload-dup", &[("Scan.pdf", "%PDF-1.4 a scan")]);
    let ctx = p.ctx.clone();
    let root = p.app.vault.as_ref().unwrap().root.clone();
    p.app.vdata.settings.paperless = PaperlessVault { url: fake.address(), ..PaperlessVault::default() };
    crate::secrets::paperless_save(&fake.address(), &crate::secret::Secret::new("tok-dup"));
    crate::dms::consent::give(&root).unwrap();
    p.app.dms_upload(std::path::Path::new("Scan.pdf"), false, None, &ctx);
    finish_uploads(&mut p);
    assert!(matches!(&p.app.modal, Some(Modal::PaperlessUpload(d)) if matches!(&d.stage, crate::dms::upload_ui::Stage::Duplicate { id: 9, .. })));
    for t in ["Paperless has this file already", "Already there", "Upload anyway", "Cancel"] {
        assert!(p.shows(Show::Modals, t), "{t}");
    }
    assert!(posts(&fake).is_empty(), "nothing was sent");
    // Cancel: nothing is sent
    p.click(Show::Modals, "Cancel");
    assert!(p.app.modal.is_none() && posts(&fake).is_empty());
    // again, and now the person says so
    p.app.dms_upload(std::path::Path::new("Scan.pdf"), false, None, &ctx);
    finish_uploads(&mut p);
    p.click(Show::Modals, "Upload anyway");
    assert!(p.app.modal.is_none());
    finish_uploads(&mut p);
    assert_eq!(posts(&fake).len(), 1, "the file went up once");
    assert!(said(&p, "uploaded as document 77"));
    assert_eq!(crate::dms::origin::load(&root).len(), 1);
}

// spec: DMS-049, DMS-053
#[cfg(unix)]
#[test]
fn dms_049_the_details_dialog_fills_its_lists_from_the_server_and_sends_what_was_chosen() {
    use crate::dms::settings::PaperlessVault;
    let fake = upload_fake(Default::default());
    let mut p = P::with_files("dms-upload-details", &[("Scan.pdf", "%PDF-1.4 a scan")]);
    let ctx = p.ctx.clone();
    let root = p.app.vault.as_ref().unwrap().root.clone();
    p.app.vdata.settings.paperless = PaperlessVault { url: fake.address(), ..PaperlessVault::default() };
    crate::secrets::paperless_save(&fake.address(), &crate::secret::Secret::new("tok-details"));
    crate::dms::consent::give(&root).unwrap();
    p.app.dms_upload(std::path::Path::new("Scan.pdf"), true, None, &ctx);
    assert!(p.shows(Show::Modals, "Upload “Scan.pdf” to Paperless") && p.shows(Show::Modals, "Title") && p.shows(Show::Modals, "Date"));
    let end = std::time::Instant::now() + test_dir::HANG_GUARD;
    while std::time::Instant::now() < end {
        if details_form(&mut p).lists.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        p.frame(Show::Modals, vec![]);
    }
    let lists = details_form(&mut p).lists.clone().expect("the lists of the server");
    assert_eq!((lists.correspondents.len(), lists.document_types.len(), lists.tags.len(), lists.users.len()), (1, 1, 1, 1));
    assert!(p.shows(Show::Modals, "Correspondent") && p.shows(Show::Modals, "Document type") && p.shows(Show::Modals, "Owner") && p.shows(Show::Modals, "steuer"));
    assert_eq!(details_form(&mut p).title, "Scan", "the file's name is the title to start with");
    // a date that is none is said, and nothing is sent
    details_form(&mut p).created = "soon".into();
    p.click(Show::Modals, "Upload");
    assert!(matches!(&p.app.modal, Some(Modal::PaperlessUpload(_))) && p.shows(Show::Modals, "YYYY-MM-DD"));
    assert!(p.app.dms.uploads.is_empty() && fake.requests().iter().all(|r| r.path() != "/api/documents/post_document/"));
    // chosen values go as they are
    {
        let f = details_form(&mut p);
        f.title = "Steuer 2025".into();
        f.created = "2026-12-03".into();
        f.correspondent = Some(2);
        f.document_type = Some(3);
        f.tags.insert(5);
        f.owner = Some(1);
    }
    p.click(Show::Modals, "Upload");
    assert!(p.app.modal.is_none());
    finish_uploads(&mut p);
    let sent = posts(&fake);
    assert_eq!(sent.len(), 1);
    for want in ["name=\"title\"\r\n\r\nSteuer 2025", "name=\"created\"\r\n\r\n2026-12-03", "name=\"correspondent\"\r\n\r\n2", "name=\"document_type\"\r\n\r\n3", "name=\"tags\"\r\n\r\n5", "name=\"owner\"\r\n\r\n1"] {
        assert!(sent[0].contains(want), "{want} in {}", sent[0]);
    }
    assert!(said(&p, "“Steuer 2025” is uploaded as document 77"));
}

// spec: DMS-030, DMS-048
#[test]
fn dms_030_the_menu_of_a_file_offers_the_upload_only_with_a_server_and_for_a_type_paperless_takes() {
    use crate::dms::settings::PaperlessVault;
    let files = [("Scan.pdf", "%PDF-1.4 a scan"), ("Plan.md", "# Plan\n")];
    // without a server the menu is the usual one
    let mut p = P::with_files("dms-menu-none", &files);
    let r = p.row("Scan.pdf");
    p.click_rect(Show::Files, r, PointerButton::Secondary);
    p.actions();
    assert!(p.shows(Show::Files, "Open in file browser") && !p.shows(Show::Files, "Upload to Paperless"));
    // a server set up while the menu is open adds the entry, and removing it takes the entry away again, without a restart
    p.app.vdata.settings.paperless = PaperlessVault { url: "https://paperless.example".into(), ..PaperlessVault::default() };
    assert!(p.shows(Show::Files, "Upload to Paperless"));
    p.app.vdata.settings.paperless = PaperlessVault::default();
    assert!(!p.shows(Show::Files, "Upload to Paperless"));
    // with one: none for a note ...
    let mut p = P::with_files("dms-menu-server", &files);
    p.app.vdata.settings.paperless = PaperlessVault { url: "https://paperless.example".into(), ..PaperlessVault::default() };
    let r = p.row("Plan");
    p.click_rect(Show::Files, r, PointerButton::Secondary);
    p.actions();
    assert!(p.shows(Show::Files, "Open in file browser") && !p.shows(Show::Files, "Upload to Paperless"));
    // ... and both for a PDF
    let mut p = P::with_files("dms-menu-pdf", &files);
    p.app.vdata.settings.paperless = PaperlessVault { url: "https://paperless.example".into(), ..PaperlessVault::default() };
    let r = p.row("Scan.pdf");
    p.click_rect(Show::Files, r, PointerButton::Secondary);
    p.actions();
    assert!(p.shows(Show::Files, "Upload to Paperless with details…"));
    p.click(Show::Files, "Upload to Paperless with details…");
    let a = p.actions();
    assert!(matches!(a.as_slice(), [Action::PaperlessUpload { rel, details: true, local: None }] if rel == std::path::Path::new("Scan.pdf")), "{} actions", a.len());
}

/// Puts this thread's language back to English when a test ends, also when an assertion fails.
struct EnglishAgain;
impl Drop for EnglishAgain {
    fn drop(&mut self) {
        crate::i18n::select("en");
    }
}

// spec: LANG-009, LANG-010
#[test]
fn lang_009_the_language_combo_lists_system_en_de_and_a_drop_in_and_picking_applies_at_once() {
    let _back = EnglishAgain;
    let mut p = P::new("i18n-combo", &[]);
    let dir = p.dir.join("i18n-of-the-user");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fr.ftl"), "language-name = Fran\u{e7}ais\npalette-hint = Saisir\n").unwrap();
    crate::i18n::load_drop_ins(&dir);
    p.app.open_settings(SettingsTab::Appearance);
    assert_eq!(p.app.cfg.interface.language, "system", "the default");
    assert!(p.shows(Show::Modals, "Language"));
    p.click(Show::Modals, "System");
    for name in ["English", "Deutsch", "Fran\u{e7}ais"] {
        assert!(p.shows(Show::Modals, name), "{name} can be chosen");
    }
    p.click(Show::Modals, "Deutsch");
    assert_eq!(p.app.cfg.interface.language, "de", "a choice is the setting");
    assert!(p.shows(Show::Modals, "Sprache"), "the label of the setting is German in the next frame, with no restart");
    assert_eq!(crate::i18n::tr("palette-hint"), "Befehl eingeben\u{2026}");
    p.click(Show::Modals, "Deutsch");
    p.click(Show::Modals, "Fran\u{e7}ais");
    assert_eq!(p.app.cfg.interface.language, "fr");
    assert_eq!(crate::i18n::tr("palette-hint"), "Saisir");
    assert!(p.shows(Show::Modals, "Language"), "a text the file lacks shows in English");
}

// spec: LANG-007
#[test]
fn lang_007_a_broken_drop_in_is_listed_with_its_reason_and_not_offered_in_the_combo() {
    let _back = EnglishAgain;
    let mut p = P::new("i18n-broken", &[]);
    let dir = p.dir.join("i18n-broken-files");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("aa.ftl"), "palette-hint = no name\n").unwrap();
    std::fs::write(dir.join("bb.ftl"), "language-name = Gut\n").unwrap();
    crate::i18n::load_drop_ins(&dir);
    p.app.open_settings(SettingsTab::Appearance);
    assert!(p.shows(Show::Modals, "aa.ftl: it has no language-name message"), "the file and the reason");
    p.click(Show::Modals, "System");
    assert!(p.shows(Show::Modals, "Gut"), "the good file is offered");
    assert!(!p.shows(Show::Modals, "no name") && crate::i18n::languages().iter().all(|(tag, _)| tag != "aa"), "the broken one is not");
}

// spec: SYNC-164
#[test]
fn sync_164_the_new_folder_dialog_keeps_the_typed_name_while_the_files_are_busy() {
    let mut p = P::new("newfolder-busy", &[]);
    p.app.sync.tree_wait = Some(std::time::Duration::from_millis(50));
    p.app.modal = Some(Modal::NewFolder { parent: PathBuf::new(), name: String::new() });
    p.look(Show::Modals);
    p.type_text(Show::Modals, "Plans");
    let lock = p.app.sync.tree.try_hold().expect("the files are free");
    p.click(Show::Modals, "Create");
    assert!(matches!(&p.app.modal, Some(Modal::NewFolder { name, .. }) if name == "Plans"), "the dialog stays with the name");
    assert!(!p.dir.join("Plans").exists());
    assert!(p.app.toasts.iter().any(|(m, _)| m.contains(&crate::i18n::tr("templates-tree-busy"))));
    drop(lock);
    p.click(Show::Modals, "Create");
    assert!(p.app.modal.is_none() && p.dir.join("Plans").is_dir());
}

// spec: SYNC-164
#[test]
fn sync_164_a_note_of_a_template_is_kept_while_the_files_are_busy_and_made_once_they_are_free() {
    const MADE: &str = "Answered text\n";
    let mut p = P::new("template-busy", &[]);
    p.app.cfg.date_prefix_new_notes = false;
    let t = crate::templates::Template::parse("mine/hello", "---\ntemplate:\n  name: Hello\n  kind: [new-note]\n---\nHello\n").unwrap();
    let lock = p.app.sync.tree.try_hold().expect("the files are free");
    p.app.make_template_note(&t, Path::new(""), crate::templates::Expanded { text: MADE.into(), cursor: 0, file_name: "Typed title".into() });
    p.look(Show::Modals);
    assert!(!p.dir.join("Typed title.md").exists());
    p.click(Show::Modals, "Create");
    assert!(matches!(p.app.modal, Some(Modal::NewNoteKept(_))), "still busy: the dialog stays");
    drop(lock);
    p.click(Show::Modals, "Create");
    assert!(p.app.modal.is_none());
    assert!(std::fs::read_to_string(p.dir.join("Typed title.md")).unwrap().contains(MADE));
}
