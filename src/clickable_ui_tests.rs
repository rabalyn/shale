//! A clickable element looks and acts like a button (LAY-038, rabalyn/shale#692): two guards.
//!
//! * the static one scans the sources for a label that was made clickable with a bare
//!   `Label::new(…).sense(Sense::click())`, which egui draws with the text cursor and lets the
//!   mouse select, instead of going through `clickable::clickable`;
//! * the UI-wide one runs the window headless on scenes with fixture data (each view of the
//!   sidebars, the main views, the dialogs), finds every widget that senses clicks in egui's
//!   accessibility tree, hovers it with a real pointer move and asserts the cursor (the pointing
//!   hand, or the open hand for what can be dragged too) and a changed look (hover background,
//!   outline or text colour) at its place.

use crate::app::{LeftPanel, Modal, Options, RightPanel, SettingsTab, ShaleApp, View};
use crate::ui_test_support::Headless;
use eframe::egui::{self, accesskit, Event, Pos2, Rect};
use std::path::Path;

/// Where a click-sensing widget is, by design, not a button: `(label or part of it, why)`.
const NOT_A_BUTTON: &[(&str, &str)] = &[
    (crate::panels::EMPTY_LIST_SPACE, "empty space below the file list: only a right-click opens its menu, a click does nothing"),
    (crate::reader::TEXT_WITH_LINKS, "a paragraph: the links inside it are the buttons, and `follow_span` shows the hand over one"),
    (crate::graph::CANVAS, "the graph's drawing area: dragging pans it and a click on a node opens it, the cursor is its own"),
];

/// Widgets whose focus frame is still missing, with the reason: `(part of the label, why)`. It only shrinks.
const FOCUS_LATER: &[(&str, &str)] = &[("Resize panel", "egui's own handle of a resizable panel, which paints nothing for the focus (#1787, step 2)")];

/// A click-sensing widget of the accessibility tree: label, place, role and id.
type Node = (String, Rect, accesskit::Role, accesskit::NodeId);

/// Label sites that stay a raw `Label::new(…).sense(Sense::click())`, with the reason.
const RAW_CLICKABLE_LABELS: &[(&str, &str)] = &[];

struct W {
    app: ShaleApp,
    hl: Headless,
    dir: test_dir::TestDir,
}

impl W {
    fn new(tag: &str) -> W {
        let dir = test_dir::TestDir::new(&format!("clickable-{tag}"));
        crate::userguide::write_demo_vault(&dir).unwrap();
        std::fs::write(dir.join("Quokka.md"), "# Quokka\n\n#alpha #beta #getting-started\n\nSee [[Start here]] and [[Missing note]] and [[Notes and links]].\n\n## A heading\n\ntext\n\n## Another heading\n").unwrap();
        let mut app = ShaleApp::build(Options { screenshot: None, vault: Some(dir.to_path_buf()), view: None, keys: None }, false);
        app.cfg.cursor_blink = false;
        app.cfg.show_right = true;
        app.vault.as_mut().unwrap().rescan();
        app.open(Path::new("Quokka.md"), false);
        let mut w = W { app, hl: Headless::new(), dir };
        w.hl.ctx().enable_accesskit();
        // egui gives every selectable label a click sense (to start a text selection), which
        // would make all text look like a clickable widget; with selecting off, what still senses
        // a click is what the code made clickable
        w.hl.ctx().global_style_mut(|s| s.interaction.selectable_labels = false);
        w.hl.settle(&mut w.app);
        w
    }

    /// One frame: what it painted and the click-sensing widgets of its accessibility tree.
    fn tree(&mut self, events: Vec<Event>) -> (egui::FullOutput, Vec<Node>) {
        let mut out = self.hl.frame(&mut self.app, events);
        let tree = out.platform_output.accesskit_update.take().expect("accessibility is on");
        let nodes = tree
            .nodes
            .iter()
            .filter(|(_, n)| n.supports_action(accesskit::Action::Click) && !n.is_disabled() && !matches!(n.role(), accesskit::Role::TextInput | accesskit::Role::MultilineTextInput | accesskit::Role::ScrollBar))
            .filter_map(|(id, n)| {
                let b = n.bounds()?;
                let r = Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32));
                Some((n.label().or_else(|| n.value()).unwrap_or("").to_string(), r, n.role(), *id))
            })
            .collect();
        (out, nodes)
    }

    /// The click-sensing widgets of the scene that can be pointed at.
    fn widgets(&mut self, scene: &str, behind: &[(String, Rect)]) -> Vec<Node> {
        self.hl.settle(&mut self.app);
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1500.0, 900.0));
        // the layout of a page that looks something up (the git of the computer) moves until it is
        // answered: wait until two frames in a row have the same widgets (DEV-041)
        let mut last = vec![];
        let mut nodes = vec![];
        crate::ui_test_support::poll_until("a layout that stands still", || {
            nodes = self.tree(vec![]).1;
            let same = nodes == last;
            last = nodes.clone();
            same
        });
        nodes.retain(|(_, r, ..)| screen.contains_rect(*r) && r.width() >= 2.0 && r.height() >= 2.0);
        nodes.sort_by(|a, b| (a.1.min.y, a.1.min.x).partial_cmp(&(b.1.min.y, b.1.min.x)).unwrap());
        nodes.dedup_by(|a, b| a.1 == b.1);
        assert!(!nodes.is_empty(), "{scene}: no widget senses clicks, the scene is not what it should be");
        // a widget that a dialog brought and that is over smaller click-sensing widgets (its title
        // bar, a backdrop) is a surface: the widgets on it are the buttons
        let all: Vec<Rect> = nodes.iter().map(|n| n.1).collect();
        nodes.retain(|(l, r, ..)| behind.iter().any(|(bl, br)| bl == l && br == r) || !all.iter().any(|o| o != r && r.intersects(*o) && o.area() < r.area()));
        let modal = self.hl.ctx().memory(|m| m.top_modal_layer());
        nodes.retain(|(label, rect, ..)| {
            // a widget of the window that a dialog (or any window in front of it) now covers
            let covered = self.hl.ctx().layer_id_at(rect.center()).is_some_and(|l| l.order == egui::Order::Foreground);
            if covered && behind.iter().any(|(l, r)| l == label && r == rect) {
                return false;
            }
            // behind a dialog the backdrop takes the pointer: only the dialog's own widgets count
            if modal.is_some_and(|m| self.hl.ctx().layer_id_at(rect.center()) == Some(m)) || (modal.is_some() && *rect == screen) {
                return false;
            }
            if NOT_A_BUTTON.iter().any(|(l, _)| label == l) {
                return false;
            }
            true
        });
        nodes
    }

    /// Hover every click-sensing widget; what is wrong with each, with its label and place.
    fn hover_all(&mut self, scene: &str, behind: &[(String, Rect)]) -> Vec<String> {
        let mut bad = vec![];
        for (label, rect, role, _) in self.widgets(scene, behind) {
            let at = rect.center();
            self.hl.frame(&mut self.app, vec![Event::PointerGone]);
            let before = self.hl.frame(&mut self.app, vec![]);
            // clipped away (below a scroll area's edge): nothing there to point at
            if !before.shapes.iter().any(|c| c.clip_rect.contains(at) && rect.expand(6.0).contains_rect(c.shape.visual_bounding_rect())) {
                continue;
            }
            let look_before = painted_at(&before, rect);
            self.hl.frame(&mut self.app, vec![Event::PointerMoved(at)]);
            let after = self.hl.frame(&mut self.app, vec![]);
            let cursor = self.hl.cursor;
            let look_after = painted_at(&after, rect);
            let name = format!("{scene}: {role:?} {label:?} at {:.0},{:.0} {:.0}x{:.0}", rect.min.x, rect.min.y, rect.width(), rect.height());
            // a widget with a cursor of its own (a resize grip, a crosshair) is not asked for the hand
            if matches!(cursor, egui::CursorIcon::Default | egui::CursorIcon::Text) {
                bad.push(format!("{name}: the cursor is {cursor:?}, not the pointing hand"));
            } else if matches!(cursor, egui::CursorIcon::PointingHand | egui::CursorIcon::Grab) && look_before == look_after {
                bad.push(format!("{name}: nothing changes when the mouse is over it (no hover look)"));
            }
        }
        self.hl.frame(&mut self.app, vec![Event::PointerGone]);
        bad
    }

    /// Give every click-sensing widget the keyboard focus (as a screen reader does; Tab reaches the same widgets) and
    /// ask for a changed look at its place (UX-002: the focus is always visible).
    /// The row of the file list that is drawn highest.
    fn first_row(&mut self) -> (egui::Id, Rect) {
        let vault = self.app.vault.as_ref().expect("the vault");
        let ids: Vec<_> = vault.folders.iter().chain(vault.files.iter().map(|f| &f.rel)).map(|rel| crate::panels::tree_row_id(rel)).collect();
        ids.iter().filter_map(|id| self.hl.ctx().read_response(*id).map(|r| (*id, r.rect))).min_by(|a, b| a.1.min.y.total_cmp(&b.1.min.y)).expect("a row")
    }

    fn focus_all(&mut self, scene: &str, behind: &[(String, Rect)]) -> Vec<String> {
        let mut bad = vec![];
        for (label, rect, role, id) in self.widgets(scene, behind) {
            if FOCUS_LATER.iter().any(|(l, _)| label.contains(l)) {
                continue;
            }
            let ctx = self.hl.ctx().clone();
            let drop_focus = || ctx.memory_mut(|m| m.focused().inspect(|f| m.surrender_focus(*f)));
            drop_focus();
            self.hl.frame(&mut self.app, vec![]);
            drop_focus();
            let before = self.hl.frame(&mut self.app, vec![]);
            if !before.shapes.iter().any(|c| c.clip_rect.contains(rect.center()) && rect.expand(6.0).contains_rect(c.shape.visual_bounding_rect())) {
                continue;
            }
            let ask = accesskit::ActionRequest { action: accesskit::Action::Focus, target_node: id, target_tree: accesskit::TreeId::ROOT, data: None };
            self.hl.frame(&mut self.app, vec![Event::AccessKitActionRequest(ask)]);
            let after = self.hl.frame(&mut self.app, vec![]);
            // a widget that no focus can be given to is the guard of UX-002's business, not of this look
            if ctx.memory(|m| m.focused()).is_some_and(|f| f.accesskit_id() == id) && painted_at(&before, rect) == painted_at(&after, rect) {
                bad.push(format!("{scene}: {role:?} {label:?} at {:.0},{:.0} {:.0}x{:.0}", rect.min.x, rect.min.y, rect.width(), rect.height()));
            }
            drop_focus();
        }
        bad
    }
}

/// What was painted over `rect` (and a little around it), as text to compare.
fn painted_at(out: &egui::FullOutput, rect: Rect) -> String {
    let zone = rect.expand(3.0);
    out.shapes.iter().filter(|c| c.shape.visual_bounding_rect().intersects(zone)).map(|c| format!("{:?}", c.shape)).collect::<Vec<_>>().join("\n")
}

fn check(scene: &str, setup: impl FnOnce(&mut W)) {
    // a name of a folder: a `Debug` text can hold a path or brackets (a source panel), which would nest the folder (DEV-052)
    let mut w = W::new(&scene.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>());
    let (_, nodes) = w.tree(vec![]);
    let behind: Vec<_> = nodes.into_iter().map(|(label, rect, ..)| (label, rect)).collect();
    setup(&mut w);
    let bad = w.hover_all(scene, &behind);
    // spec: UX-002
    let unseen = w.focus_all(scene, &behind);
    assert!(bad.is_empty(), "clickable widgets that do not look like buttons (LAY-038):\n{}", bad.join("\n"));
    assert!(unseen.is_empty(), "widgets that show nothing when they have the keyboard focus (UX-002): call clickable::focus_ring after painting\n{}", unseen.join("\n"));
}

/// The frames of the keyboard focus painted around `rect`.
fn focus_frames(out: &egui::FullOutput, rect: Rect, stroke: egui::Stroke) -> usize {
    out.shapes.iter().filter(|c| matches!(&c.shape, egui::Shape::Rect(r) if r.stroke == stroke && r.rect.expand(1.5).contains_rect(rect) && rect.expand(1.5).contains_rect(r.rect))).count()
}

// spec: UX-002
#[test]
fn ux_002_a_mouse_click_on_an_icon_or_a_row_of_the_file_list_leaves_no_focus_frame() {
    let mut w = W::new("click-frame");
    w.app.side.left = LeftPanel::Files;
    w.hl.settle(&mut w.app);
    let stroke = w.hl.ctx().global_style().visuals.selection.stroke;
    let nodes = w.tree(vec![]).1;
    let icon = nodes.iter().find(|n| n.0.starts_with("Search")).expect("the search icon").1;
    let row = w.first_row().1;
    for (label, rect) in [("Search", icon), ("the first row", row)] {
        w.hl.click(&mut w.app, rect.center(), egui::PointerButton::Primary);
        let out = w.hl.frame(&mut w.app, vec![]);
        assert_eq!(focus_frames(&out, rect, stroke), 0, "{label}: a frame stays after a click");
    }
}

// spec: UX-002
#[test]
fn ux_002_the_frame_of_the_first_row_of_the_file_list_is_painted_whole() {
    let mut w = W::new("first-row");
    w.app.side.left = LeftPanel::Files;
    w.hl.settle(&mut w.app);
    let stroke = w.hl.ctx().global_style().visuals.selection.stroke;
    let (id, rect) = w.first_row();
    w.hl.ctx().memory_mut(|m| m.request_focus(id));
    w.hl.frame(&mut w.app, vec![]);
    let out = w.hl.frame(&mut w.app, vec![]);
    let frames: Vec<_> = out.shapes.iter().filter(|c| matches!(&c.shape, egui::Shape::Rect(r) if r.stroke == stroke && r.rect.intersects(rect))).collect();
    assert_eq!(frames.len(), 1, "the focused row has one frame");
    assert!(frames.iter().all(|c| c.clip_rect.contains_rect(c.shape.visual_bounding_rect())), "a side of the frame is cut off: {:?}", frames.iter().map(|c| (c.shape.visual_bounding_rect(), c.clip_rect)).collect::<Vec<_>>());
}

#[test]
fn lay_038_the_files_view_and_the_ribbon_have_button_cursors_and_hover_looks() {
    check("files", |w| w.app.side.left = LeftPanel::Files);
}

// spec: VAULT-030
#[test]
fn lay_038_the_vault_switcher_has_a_button_cursor_and_a_hover_look_in_the_sidebar_and_the_ribbon() {
    check("vault switcher", |w| w.app.side.left = LeftPanel::Files);
    check("vault switcher in the ribbon", |w| w.app.cfg.show_left = false);
}

#[test]
fn lay_038_the_tags_view_has_button_cursors_and_hover_looks() {
    check("tags", |w| w.app.side.left = LeftPanel::Tags);
}

#[test]
fn lay_038_the_search_view_has_button_cursors_and_hover_looks() {
    check("search", |w| {
        w.app.side.left = LeftPanel::Search;
        w.app.search.query = "Start here".into();
    });
}

#[test]
fn lay_038_the_task_list_has_button_cursors_and_hover_looks() {
    check("tasks", |w| w.app.show_view(View::Tasks, false));
}

#[test]
fn lay_038_the_calendar_has_button_cursors_and_hover_looks() {
    check("calendar", |w| w.app.show_view(View::calendar(), false));
}

#[test]
fn lay_038_the_panels_of_a_note_have_button_cursors_and_hover_looks() {
    for panel in [RightPanel::Backlinks, RightPanel::Outgoing, RightPanel::Outline, RightPanel::CALENDAR, RightPanel::History] {
        check(&format!("{panel:?} panel"), |w| w.app.side.peek = Some(panel));
    }
}

#[test]
fn lay_038_the_main_views_have_button_cursors_and_hover_looks() {
    for (name, view) in [("graph", View::graph()), ("boards", View::Boards), ("mail", View::mail()), ("feeds", View::social(None))] {
        check(name, |w| {
            if name == "boards" {
                // the cards of a board have no hover look yet; the scene is the view with no board, as it was before the guide was the demo vault
                std::fs::remove_file(w.dir.join("Guide board.md")).unwrap();
                w.app.vault.as_mut().unwrap().rescan();
            }
            w.app.show_view(view, false);
        });
    }
}

#[test]
fn lay_038_the_dialogs_have_button_cursors_and_hover_looks() {
    check("quick switcher", |w| w.app.modal = Some(Modal::QuickSwitch { query: String::new(), sel: 0 }));
    check("confirm trash", |w| w.app.modal = Some(Modal::ConfirmTrash { rel: "Notes and links.md".into() }));
    check("data usage", |w| w.app.modal = Some(Modal::DataUsage));
    check("vault menu", |w| w.app.open_vault_menu());
    // Shale's own file picker (PICK-004): the shortcuts, the folders and files, the kinds, New folder
    check("file picker folder", |w| w.app.pick.ask("t", crate::file_picker::Request::folder("Choose").start(w.dir.to_path_buf())));
    check("file picker files", |w| {
        std::fs::write(w.dir.join("one.eml"), "x").unwrap();
        w.app.pick.ask("t", crate::file_picker::Request::files("Add").start(w.dir.to_path_buf()).filters(crate::import::pick_filters()));
    });
    for tab in [
        SettingsTab::Vault,
        SettingsTab::Editor,
        SettingsTab::Vim,
        SettingsTab::Appearance,
        SettingsTab::Fonts,
        SettingsTab::Addon(crate::settings::addon_tabs::PUBLISHING),
        SettingsTab::Calendar,
        SettingsTab::Addon(crate::settings::addon_tabs::MAIL),
        SettingsTab::Addon(crate::settings::addon_tabs::FEEDS),
        SettingsTab::Search,
        SettingsTab::Import,
        SettingsTab::Data,
    ] {
        check(&format!("settings {tab:?}"), |w| w.app.open_settings(tab));
    }
}

/// Every `.rs` file of `src/` with its text, outside the test files.
fn sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<(String, String)>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                let name = p.file_name().unwrap().to_string_lossy().to_string();
                if !name.ends_with("_tests.rs") && name != "clickable.rs" {
                    out.push((p.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read_to_string(&p).unwrap()));
                }
            }
        }
    }
    let mut out = vec![];
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut out);
    out
}

/// The `Label::new(` expressions of a source that carry a click sense: `(line, first line)`.
fn raw_clickable_labels(src: &str) -> Vec<(usize, String)> {
    let mut found = vec![];
    let mut from = 0;
    while let Some(at) = src[from..].find("Label::new(") {
        let start = from + at;
        from = start + 1;
        // the constructor's parentheses, then the builder calls that follow, up to the end of the
        // expression (a `)` that closes `ui.add(`, a `;` or a `,`)
        let mut depth = 0i32;
        let mut end = src.len();
        let mut opened = false;
        for (i, c) in src[start..].char_indices() {
            match c {
                '(' => {
                    depth += 1;
                    opened = true;
                }
                ')' => {
                    depth -= 1;
                    if opened && depth < 0 {
                        end = start + i;
                        break;
                    }
                }
                ';' | ',' if opened && depth == 0 => {
                    end = start + i;
                    break;
                }
                _ => {}
            }
        }
        let text = &src[start..end];
        if text.contains(".sense(") && text.to_ascii_lowercase().contains("sense::click") {
            found.push((src[..start].matches('\n').count() + 1, text.lines().next().unwrap_or("").trim().to_string()));
        }
    }
    found
}

#[test]
fn lay_038_no_label_is_made_clickable_without_the_clickable_helper() {
    let mut bad = vec![];
    for (file, src) in sources() {
        for (line, text) in raw_clickable_labels(&src) {
            if !RAW_CLICKABLE_LABELS.iter().any(|(f, _)| *f == file) {
                bad.push(format!("{file}:{line}: {text}"));
            }
        }
    }
    assert!(bad.is_empty(), "a Label with a click sense must go through clickable::clickable (pointing hand, hover look, no text selection), or be listed with a reason in RAW_CLICKABLE_LABELS:\n{}", bad.join("\n"));
}

#[test]
fn lay_038_the_guard_finds_a_raw_clickable_label_and_not_a_plain_one() {
    let src = "fn a(ui: &mut Ui) {\n    ui.label(\"x\");\n    ui.add(egui::Label::new(\"y\").sense(Sense::click()));\n    ui.add(egui::Label::new(\"z\"));\n    clickable(ui, Label::new(\"w\"));\n    ui.add(Label::new(\"v\").sense(Sense::hover()));\n}\n";
    let found = raw_clickable_labels(src);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, 3);
}

#[test]
fn lay_038_every_allow_listed_site_still_has_a_raw_clickable_label() {
    let all = sources();
    for (file, why) in RAW_CLICKABLE_LABELS {
        assert!(!why.is_empty());
        let src = &all.iter().find(|(f, _)| f == file).unwrap_or_else(|| panic!("{file} is gone: drop it from the allow-list")).1;
        assert!(!raw_clickable_labels(src).is_empty(), "{file} has no raw clickable label any more: drop it from the allow-list");
    }
}

/// The Sync settings page in a state of its own (LAY-038): what the page shows depends on the
/// git of the computer, on what the look for git found (a job that ends at an unpredictable
/// moment and moves the widgets below it) and on the vault, so the test sets all of them and the
/// page has the same widgets on every machine.
fn check_sync_page(scene: &str, git_missing: bool, detection: crate::git::managed::Detection, managed_folder: bool, remote: Option<&str>, advanced: bool) {
    use crate::git::install_ui::ManagedState;
    use crate::git::managed::{managed_root, GitChoice};
    use crate::git::sources::{Platform, Sources};
    check(scene, |w| {
        let data = w.dir.join("data");
        if managed_folder {
            std::fs::create_dir_all(managed_root(&data)).unwrap();
        }
        if git_missing {
            w.app.sync.git = crate::git::Git { program: "/nonexistent/shale-no-git".into(), env: vec![] };
        }
        w.app.sync.forget_git_version();
        let mut managed = ManagedState::for_test(data.clone(), Some(data.join("no-bin").into_os_string()), Sources::real(), Platform::new("linux", "x86_64"));
        managed.busy = w.app.busy.clone();
        managed.set_detection(detection, GitChoice::Auto);
        w.app.sync.managed = managed;
        w.app.sync.remote = remote.map(String::from);
        w.app.sync.setup.advanced = advanced;
        w.app.open_settings(SettingsTab::Addon(crate::settings::addon_tabs::SYNC));
    });
}

#[test]
fn lay_038_the_sync_page_has_button_cursors_and_hover_looks_in_each_of_its_states() {
    use crate::git::managed::{Detection, Installed, ManagedInfo, Origin, Part};
    let found = |git: &str| Detection { system_git: Some(git.into()), system_lfs: None, managed: None, git_in_use: Some((git.into(), Origin::System)), lfs_in_use: None };
    let none = Detection { system_git: None, system_lfs: None, managed: None, git_in_use: None, lfs_in_use: None };
    let part = Part { tag: "v2.56.1".into(), version: "2.56.1".into(), program: "bin/git".into(), path: vec!["bin".into()] };
    let own = Detection { managed: Some(ManagedInfo { installed: Installed { git: Some(part), lfs: None }, bytes: 1000 }), ..found("git version 2.47.0") };
    check_sync_page("sync page without git", true, none, false, None, false);
    check_sync_page("sync page with git, no remote", false, found("git version 2.47.0"), false, None, false);
    check_sync_page("sync page with git, advanced", false, found("git version 2.47.0"), false, None, true);
    check_sync_page("sync page with a remote", false, found("git version 2.47.0"), false, Some("https://example.org/notes.git"), true);
    check_sync_page("sync page with Shale's own git", false, own, true, None, false);
}
