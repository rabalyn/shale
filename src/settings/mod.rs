//! The Settings dialog (VAULT-023, CFG-020): a list of tabs on the left, one page per domain on
//! the right, and a header row above the page for buttons that belong to the whole dialog.
//! Every page is a function of `ShaleApp` in its own file; this file holds the frame, the tab
//! list and what a page can ask the dialog to do.

pub(crate) mod addon_accounts;
#[cfg(test)]
mod addon_accounts_ui_tests;
#[cfg(test)]
pub(crate) mod addon_english_search_tests;
mod addon_fields;
#[cfg(test)]
mod addon_fields_ui_tests;
#[cfg(test)]
mod addon_links_ui_tests;
mod addon_page;
#[cfg(test)]
mod addon_pages_ui_tests;
pub(crate) mod addon_tabs;
pub(crate) mod addons;
#[cfg(test)]
mod addons_ui_tests;
pub(crate) mod anchor;
mod appearance;
#[cfg(test)]
mod attendee_words_ui_tests;
mod callouts;
#[cfg(test)]
mod callouts_ui_tests;
#[cfg(test)]
mod clip_browsers_ui_tests;
mod clipper_page;
#[cfg(test)]
mod clipper_page_ui_tests;
mod data;
#[cfg(test)]
mod data_ui_tests;
mod drawing_colours;
mod drawings;
mod editor;
pub(crate) mod find;
mod font_picker;
pub(crate) mod fonts;
pub(crate) mod graph;
#[cfg(test)]
mod graph_ui_tests;
mod help;
pub(crate) mod import;
#[cfg(test)]
mod importer_search_tests;
mod latex;
pub(crate) mod logins;
mod mail_social;
#[cfg(test)]
mod media_folder_ui_tests;
mod notifications;
mod paperless;
mod person_colours;
mod publishing;
pub(crate) mod registry;
pub(crate) mod rows_ui;
mod search;
pub(crate) mod sink_fields;
mod sync_calendar;
mod templates;
mod vault;
#[cfg(test)]
mod vault_ui_tests;
mod vim;

#[cfg(test)]
mod drawing_colours_ui_tests;
#[cfg(test)]
mod drawings_ui_tests;
#[cfg(test)]
mod find_tests;

pub use find::Find;

use crate::app::ShaleApp;
use crate::keys_ui::KeyDialog;
use eframe::egui::{self, Context, Id, Ui};

/// The tabs of the Settings dialog (CFG-020, KEY-006).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SettingsTab {
    /// The vault folder, closing it and the people folder: the short page Settings opens on.
    Vault,
    Editor,
    /// A sub-category of Editor: listed right after it and drawn indented.
    Vim,
    Appearance,
    /// The settings of drawings (CFG-098).
    Drawings,
    Fonts,
    Calendar,
    /// The add-ons that ship with Shale: which are on, their state and what this vault needs (EXT-087).
    Addons,
    /// What tells you something happened: per source on/off and how often (NOTIF-061).
    Notifications,
    Search,
    /// The colours of the note types and the numbers of the graph (LINK-065).
    Graph,
    /// The focus timer: its sound and its presets (FOCUS-012).
    FocusTimer,
    Import,
    /// The folder rules, the template problems and the dismissed hints (TPL-046).
    Templates,
    Data,
    Updates,
    Help,
    Keybindings,
    /// The page of one add-on, listed below Add-ons (EXT-230). It is not in [`SettingsTab::ALL`]: the list of pages is `addon_tabs::list`.
    Addon(addon_tabs::AddonKey),
}

impl SettingsTab {
    /// The page "Sync" below Add-ons, for a feature that may not name the pages of the settings module.
    pub const SYNC: SettingsTab = SettingsTab::Addon(addon_tabs::SYNC);
    /// How far the name of a sub-category is moved to the right in the tab list (points).
    pub const SUB_INDENT: f32 = 14.0;

    /// The tab is a sub-category of the one before it (drawn indented).
    pub fn is_sub(self) -> bool {
        matches!(self, SettingsTab::Vim | SettingsTab::Addon(_))
    }

    /// The page of add-on `id` (a test names a page by the id).
    #[cfg(test)]
    pub fn addon(id: &str) -> SettingsTab {
        SettingsTab::Addon(addon_tabs::AddonKey::of(id))
    }

    /// All the fixed tabs in the order of the list; the pages of the add-ons follow Add-ons (`addon_tabs::list`).
    pub const ALL: [SettingsTab; 18] = [
        SettingsTab::Vault,
        SettingsTab::Editor,
        SettingsTab::Vim,
        SettingsTab::Appearance,
        SettingsTab::Drawings,
        SettingsTab::Fonts,
        SettingsTab::Calendar,
        SettingsTab::Addons,
        SettingsTab::Notifications,
        SettingsTab::Search,
        SettingsTab::Graph,
        SettingsTab::FocusTimer,
        SettingsTab::Import,
        SettingsTab::Templates,
        SettingsTab::Data,
        SettingsTab::Updates,
        SettingsTab::Help,
        SettingsTab::Keybindings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            SettingsTab::Vault => "Vault",
            SettingsTab::Editor => "Editor",
            SettingsTab::Vim => "Vim",
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Drawings => "Drawings",
            SettingsTab::Fonts => "Fonts",
            SettingsTab::Calendar => "Calendar",
            SettingsTab::Addons => "Add-ons",
            SettingsTab::Notifications => "Notifications",
            SettingsTab::Search => "Search",
            SettingsTab::Graph => "Graph",
            SettingsTab::FocusTimer => "Focus timer",
            SettingsTab::Import => "Import",
            SettingsTab::Templates => "Templates",
            SettingsTab::Data => "Data",
            SettingsTab::Updates => "Updates",
            SettingsTab::Help => "Help",
            SettingsTab::Keybindings => "Keybindings",
            SettingsTab::Addon(key) => key.name(),
        }
    }
}

impl SettingsTab {
    /// One line above the page: what it is for.
    fn about(self) -> &'static str {
        match self {
            SettingsTab::Vault => "The folder this vault lives in, where its contacts are, and its bibliography",
            SettingsTab::Editor => "How notes are edited: the cursor, links, tables and the toolbar",
            SettingsTab::Vim => "Vim-style editing: the switch, the cursor of normal mode and the link preview",
            SettingsTab::Appearance => "How notes and media look",
            SettingsTab::Drawings => "How drawings look and open",
            SettingsTab::Fonts => "The font and text size of the editor, dialogs, mail, calendar and feeds",
            SettingsTab::Calendar => "Calendars and the week",
            SettingsTab::Addons => {
                "The add-ons that come with Shale: switch them on or off, see what they may do, and what this vault needs. Each add-on's settings are on its own page below, and the pages below also hold services built into Shale"
            }
            SettingsTab::Notifications => "Which sources tell you what happened, and how often",
            SettingsTab::Search => "Which sources the search looks in, and the letters that choose one in a query",
            SettingsTab::Graph => "The colour of each note type in the graph, and the numbers of the graph that are settings",
            SettingsTab::FocusTimer => "The timer for work and breaks: its sound, and the presets with their phases, overlay and pictures",
            SettingsTab::Import => "What the Import takes in, and what happens to files from outside the vault",
            SettingsTab::Templates => "Which folder starts its notes from which template, and the templates that cannot be used",
            SettingsTab::Data => "What Shale keeps on disk, and for how long",
            SettingsTab::Updates => "New releases: whether Shale looks for them, downloads them or installs them",
            SettingsTab::Help => "The user guide and tools to find problems",
            SettingsTab::Keybindings => "Which keys do what",
            SettingsTab::Addon(key) => page_about(key),
        }
    }
}

/// The line above a page below Add-ons: a built-in service says what it is for, an add-on's page what it holds.
fn page_about(key: addon_tabs::AddonKey) -> &'static str {
    match () {
        _ if key == addon_tabs::EXCALIDRAW => "Excalidraw drawings",
        _ if key == addon_tabs::SYNC => "Keep this vault in a git repository",
        _ if key == addon_tabs::PUBLISHING => "Publish notes of this vault as a website: which notes, and where",
        _ if key == addon_tabs::MAIL => "Fetching and reading mail",
        _ if key == addon_tabs::FEEDS => "Feeds, new posts and the post search",
        _ if key == addon_tabs::PAPERLESS => "The Paperless-ngx server of this vault: find its documents while you type, link them, download them",
        _ => "What this add-on is doing, and its settings",
    }
}

/// How far one Shift+arrow moves the border of the tab list.
const TAB_STEP: f32 = 20.0;
/// How far to either side of the border between the tab list and the page its handle reaches
/// (points, CFG-041).
const TAB_GRAB: f32 = 4.0;

/// The width of the tab list when no width is set (CFG-041): the widest tab name laid out on one
/// line in the font of the tab buttons (the pages of the add-ons too), plus the padding of a button, rounded up.
pub(crate) fn auto_tab_width(ui: &Ui, pages: &[SettingsTab]) -> f32 {
    let widest = SettingsTab::ALL
        .iter()
        .chain(pages)
        .map(|t| {
            let indent = if t.is_sub() { SettingsTab::SUB_INDENT } else { 0.0 };
            indent + egui::WidgetText::from(t.label()).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Button).size().x
        })
        .fold(0.0, f32::max);
    (widest + 2.0 * ui.spacing().button_padding.x).ceil()
}

/// A tab list width kept between 60 points and half of the dialog (CFG-041); where half of the
/// dialog is less than 60, 60 wins.
pub(crate) fn clamp_tab_width(width: f32, dialog_width: f32) -> f32 {
    width.min(dialog_width / 2.0).max(60.0)
}

/// What a page asked of the dialog: it closes it, usually to open another one.
#[derive(Default)]
pub struct Asks {
    /// Close Settings (a vault was opened or closed).
    pub close: bool,
    /// Leave the open vault for the start screen, the way closing it does (saved, waited for, nothing dropped that could not be saved).
    pub leave: bool,
    pub calendars: bool,
    pub mail: bool,
    pub social: bool,
    pub usage: bool,
    /// Open the list of the deleted notes (SYNC-040).
    pub history_deleted: bool,
    pub guide: bool,
    /// Restore the user guide… (DEV-050)
    pub restore_guide: bool,
    /// Open the user guide in… a folder of the person's choice (DEV-051)
    pub guide_in: bool,
    /// Open the guided setup of the LaTeX export (TEX-017).
    pub tex_setup: bool,
    /// Open the release notes (UPD-038)
    pub release_notes: bool,
}

/// One button of the tab list. A sub-category of the tab before it is moved to the right, with no guide line. `dim`: the page of an add-on that is switched off or not
/// installed, in the weak colour of a disabled item, and still clickable (EXT-233).
fn tab_button(ui: &mut Ui, tab: &mut SettingsTab, t: SettingsTab, dim: bool) {
    let text = if dim { egui::RichText::new(t.label()).color(ui.visuals().weak_text_color()) } else { egui::RichText::new(t.label()) };
    if t.is_sub() {
        let salt = if let SettingsTab::Addon(key) = t { key.id() } else { t.label() };
        ui.scope(|ui| {
            ui.spacing_mut().indent = SettingsTab::SUB_INDENT;
            ui.visuals_mut().indent_has_left_vline = false;
            ui.indent(("settings-sub-tab", salt), |ui| crate::clickable::pointer(ui.selectable_value(tab, t, text)));
        });
    } else {
        crate::clickable::pointer(ui.selectable_value(tab, t, text));
    }
}

fn last_tab_id() -> Id {
    Id::unique("settings-last-tab")
}

/// The tab Settings was last on in this session (the Vault tab at first).
pub fn last_tab(ctx: &Context) -> SettingsTab {
    ctx.data(|d| d.get_temp(last_tab_id())).unwrap_or(SettingsTab::Vault)
}

impl ShaleApp {
    /// The border between the tab list (drawn at `list`, `width` wide) and the page: a handle (CFG-041).
    fn tab_border(&mut self, ui: &mut Ui, drag_id: Id, list: egui::Rect, width: f32, dialog_width: f32) {
        // the border between the list and the page: a handle (CFG-041)
        let (line, _) = ui.allocate_exact_size(egui::vec2(1.0, ui.available_height()), egui::Sense::hover());
        let grip = ui.interact(line.expand2(egui::vec2(TAB_GRAB, 0.0)), drag_id.with("grip"), egui::Sense::click_and_drag());
        // by keyboard: Tab to the border, then Shift+Left and Shift+Right
        crate::clickable::focus_ring(ui, &grip);
        if grip.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(grip.id, egui::EventFilter { horizontal_arrows: true, ..Default::default() }));
            let pressed = |key| ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, key));
            let by = if pressed(egui::Key::ArrowRight) {
                TAB_STEP
            } else if pressed(egui::Key::ArrowLeft) {
                -TAB_STEP
            } else {
                0.0
            };
            if by != 0.0 {
                self.cfg.settings_tab_width = Some(clamp_tab_width(width + by, dialog_width).round() as u32);
                self.save_config();
            }
        }
        let stroke = if grip.hovered() || grip.dragged() { ui.visuals().widgets.hovered.bg_stroke } else { ui.visuals().widgets.noninteractive.bg_stroke };
        ui.painter().vline(line.center().x, line.y_range(), stroke);
        if grip.hovered() || grip.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if grip.dragged() {
            if let Some(p) = grip.interact_pointer_pos() {
                // the border stays under the pointer
                let w = clamp_tab_width(p.x - (line.center().x - list.right()) - list.left(), dialog_width);
                ui.ctx().data_mut(|d| d.insert_temp(drag_id, w));
            }
        }
        if grip.drag_stopped() {
            if let Some(w) = ui.ctx().data_mut(|d| d.remove_temp::<f32>(drag_id)) {
                self.cfg.settings_tab_width = Some(w.round() as u32);
                self.save_config();
            }
        } else if grip.double_clicked() {
            self.cfg.settings_tab_width = None;
            self.save_config();
        }
    }

    /// The content of the dialog: the tab list and the page of the chosen tab. What the page asks
    /// of the dialog is added to `asks`.
    pub fn settings_body(&mut self, ui: &mut Ui, vault_path: &mut String, tab: &mut SettingsTab, keys: &mut KeyDialog, asks: &mut Asks) {
        let pages = addon_tabs::list(&self.addons_app, &self.cfg.enabled_addons);
        // the page of an add-on that is gone falls back to Add-ons (EXT-235)
        if matches!(*tab, SettingsTab::Addon(k) if !pages.iter().any(|p| p.id == k.id())) {
            *tab = SettingsTab::Addons;
        }
        if *tab != SettingsTab::Addons {
            addon_page::forget_note(ui.ctx());
        }
        ui.ctx().data_mut(|d| d.insert_temp(last_tab_id(), *tab));
        anchor::begin(ui.ctx());
        let dialog_width = ui.available_width();
        let page_tabs: Vec<SettingsTab> = pages.iter().map(|p| SettingsTab::Addon(p.key())).collect();
        let auto = auto_tab_width(ui, &page_tabs);
        let drag_id = Id::unique("settings-tab-width-drag");
        let dragged: Option<f32> = ui.ctx().data(|d| d.get_temp(drag_id));
        let width = dragged.unwrap_or_else(|| self.cfg.settings_tab_width.map_or(auto, |w| clamp_tab_width(w as f32, dialog_width)));
        ui.horizontal_top(|ui| {
            let list = ui.vertical(|ui| {
                ui.set_width(width);
                ui.with_layout(egui::Layout::top_down_justified(egui::Align::LEFT), |ui| {
                    for t in SettingsTab::ALL {
                        tab_button(ui, tab, t, false);
                        if t == SettingsTab::Addons {
                            for p in &pages {
                                tab_button(ui, tab, SettingsTab::Addon(p.key()), p.state != addon_tabs::PageState::On);
                            }
                        }
                    }
                });
            });
            self.tab_border(ui, drag_id, list.response.rect, width, dialog_width);
            ui.vertical(|ui| {
                if *tab != SettingsTab::Keybindings {
                    self.keymap.recording = false;
                }
                let changed = match *tab {
                    SettingsTab::Vault => self.vault_tab(ui, vault_path, asks),
                    SettingsTab::Editor => self.editor_tab(ui, tab),
                    SettingsTab::Vim => self.vim_tab(ui, tab),
                    SettingsTab::Appearance => self.appearance_tab(ui),
                    SettingsTab::Drawings => self.drawings_tab(ui),
                    SettingsTab::Fonts => self.fonts_tab(ui),
                    SettingsTab::Calendar => self.calendar_tab(ui, asks),
                    SettingsTab::Addons => self.addons_tab(ui, tab),
                    SettingsTab::Addon(key) => self.addon_page_tab(ui, key, tab, asks),
                    SettingsTab::Notifications => self.notifications_tab(ui),
                    SettingsTab::Search => self.search_tab(ui),
                    SettingsTab::Graph => self.graph_tab(ui),
                    SettingsTab::FocusTimer => self.focus_timer_tab(ui),
                    SettingsTab::Import => self.import_tab(ui),
                    SettingsTab::Templates => self.templates_tab(ui),
                    SettingsTab::Data => self.data_tab(ui, asks),
                    SettingsTab::Updates => self.updates_tab(ui, asks),
                    SettingsTab::Help => self.help_tab(ui, asks),
                    SettingsTab::Keybindings => {
                        keys.board.sync_in(&self.cfg, self.default_layout);
                        let edited = egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| crate::keys_ui::show(ui, keys, &mut self.keymap)).inner;
                        if edited {
                            self.cfg.keybindings = self.keymap.overrides();
                        }
                        // the layout of the keyboard view is a global setting (KEY-066)
                        let layout = keys.board.sync_out(&mut self.cfg, self.default_layout);
                        edited || layout
                    }
                };
                if changed {
                    self.save_config();
                }
            });
        });
        anchor::end(ui);
    }

    /// What stays above the tabs and the page when the page scrolls: the search over all settings
    /// (CFG-072), and a row with what the page is for and room on the right for buttons of the
    /// whole dialog (add them in a `right_to_left` layout here). A search result that is picked
    /// changes `tab`.
    pub fn settings_header(&mut self, ui: &mut Ui, tab: &mut SettingsTab, keys: &mut KeyDialog, find: &mut Find, asks: &mut Asks) {
        // while a key is recorded or asked about, the keys belong to that (KEY-006)
        let locked = keys.capturing() || self.keymap.recording;
        let mut extras = addon_fields::extras(&self.addons_app, &self.cfg.addons);
        extras.extend(sink_fields::extras(&self.addons_app, &self.vdata.settings));
        extras.extend(addon_page::extras(&self.addons_app, &self.cfg.enabled_addons));
        extras.extend(clipper_page::extras());
        let installed = self.addons_app.installed();
        find.absent = [addon_tabs::MATRIX, addon_tabs::LATEX, addon_tabs::CALDAV].into_iter().filter(|k| !installed.iter().any(|s| s.id == k.id())).collect::<Vec<_>>();
        find.show(ui, &self.keymap, tab, keys, locked, &extras);
        find.start_pending(ui.ctx());
        let tab = *tab;
        // the button first, then the line about the tab wraps in what is left, so a long one never makes the dialog wider
        // than a short window (NAV-027)
        egui::Sides::new().shrink_left().wrap().show(
            ui,
            |ui| crate::theme::hint(ui, tab.about()),
            |ui| {
                if ui.button("Open settings file").on_hover_text("Edit all settings as text, with a description of each").clicked() {
                    self.open_settings_file();
                    asks.close = true;
                }
            },
        );
        ui.separator();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use eframe::egui::{RawInput, TextStyle};

    /// The automatic width with the tab buttons' font at this size, and the widest names' width.
    fn widths(size: f32) -> (f32, f32, f32) {
        let ctx = Context::default();
        ctx.global_style_mut(|s| s.text_styles.get_mut(&TextStyle::Button).unwrap().size = size);
        let (mut auto, mut keys, mut appearance) = (0.0, 0.0, 0.0);
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            auto = auto_tab_width(ui, &[]);
            let w = |s: &str| egui::WidgetText::from(s).into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, TextStyle::Button).size().x;
            (keys, appearance) = (w("Keybindings"), w("Appearance"));
        });
        out.textures_delta.clear();
        (auto, keys, appearance)
    }

    // spec: NAV-042
    #[test]
    fn nav_042_a_section_heading_has_the_section_gap_above_it_and_the_item_gap_below_it() {
        let ctx = Context::default();
        let mut gaps = (0.0, 0.0);
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            theme::dialog_spacing(ui);
            let item = ui.label("An item");
            theme::section(ui, "A section");
            let next = ui.label("Its first item");
            let heading_height = ui.label(egui::RichText::new("A section").color(theme::palette().muted)).rect.height();
            // item, SECTION_GAP, heading, ITEM_GAP, next item
            let rest = next.rect.top() - item.rect.bottom() - heading_height;
            gaps = (rest - theme::ITEM_GAP, theme::ITEM_GAP);
        });
        out.textures_delta.clear();
        assert!((gaps.0 - theme::SECTION_GAP).abs() < 0.6, "the gap above the heading: {} of {}", gaps.0, theme::SECTION_GAP);
        assert!(gaps.0 > gaps.1, "the heading is closer to its own items than to the section before it");
    }

    // spec: CFG-041
    #[test]
    fn cfg_041_the_tab_width_stays_between_60_points_and_half_of_the_dialog() {
        assert_eq!(clamp_tab_width(100.0, 740.0), 100.0);
        assert_eq!(clamp_tab_width(10.0, 740.0), 60.0, "not under 60");
        assert_eq!(clamp_tab_width(500.0, 740.0), 370.0, "not over half of the dialog");
        assert_eq!(clamp_tab_width(80.0, 100.0), 60.0, "where half of the dialog is under 60, 60 wins");
    }

    // spec: CFG-041
    #[test]
    fn cfg_041_the_automatic_width_fits_the_widest_name_and_follows_the_font() {
        let (small, keys, appearance) = widths(14.0);
        assert!(small >= keys && small >= appearance, "{small} fits {keys} and {appearance}");
        assert_eq!(small, small.ceil(), "a whole number of points");
        let (big, keys_big, _) = widths(30.0);
        assert!(big >= keys_big && big > small, "a bigger font: {big} > {small}");
    }
}
