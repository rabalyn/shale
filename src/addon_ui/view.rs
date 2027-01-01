//! The main view of an add-on's family (EXT-017, EXT-090): the host draws the items of one family of the add-on's index as a list and
//! the detail of the one that is open, with the actions of the manifest offered on it (EXT-059). Messages, events, contacts,
//! conversations, posts, tickets and documents each have their title and lines (`services::panels`), and a family this version
//! does not know gets the generic list and detail. The add-on runs no drawing code.
//!
//! The view of an add-on whose manifest has a `note_layout` lists the notes of the note family its name stands for instead, from the
//! vault's note index ([`family_notes`], EXT-119); a row opens the note in the editor. A family that declares a `view` shows the tree
//! of those notes instead ([`super::tree`], EXT-122), with the note of the chosen item read-only beside it ([`super::pane`], EXT-123).
//!
//! The state of a tab is a [`ViewRef`]: which item (or, for a family with a tree, which note) is open. Choosing an item shows the same view with another [`ViewRef`] in the
//! tab (so Back returns to the list), and a search hit or a notification of the add-on opens the item the same way ([`open`]).

use super::family_notes::{self, Row as NoteRow};
use super::filters::draw::{self as filters_draw, Header};
use super::filters::model::{Spec, Today};
use super::forms::{self, Outcome};
use super::pane::draw::{pane as pane_draw, PaneAction, PaneEnv};
use super::pane::{self, PaneUi};
use super::register::OPEN;
use super::tree::draw::{self as tree_draw, Choice, Params};
use super::tree::item::Item;
use crate::app::{handle_reader_action, muted, Action as AppAction, ShaleApp, View};
use crate::extension::accounts;
use crate::extension::app::matching;
use crate::extension::app::page::name_of;
use crate::extension::services::actions;
use crate::extension::services::folders::AccountFolders;
use crate::extension::services::index::ItemRef;
use crate::extension::services::panels::{self, Row};
use crate::fonts::BoldText;
use crate::open_sources::OpenOp;
use crate::registry::{Key, Payload};
use crate::theme;
use crate::view_sources::{SourceView, ViewSource};
use eframe::egui::{self, Ui};
use serde_json::Value;
use shale_source_protocol::Action;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The most items a list draws.
pub const LIST_LIMIT: usize = 500;

/// The state of the tab of an add-on's view: the item that is open, if one is.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ViewRef {
    pub open: Option<ItemRef>,
    /// The note that the reading pane of a family with a tree shows (EXT-123), vault-relative.
    pub note: Option<PathBuf>,
}

/// What an open action of an add-on carries: the add-on and the item (a search hit, a notification).
pub struct OpenItem {
    pub addon: String,
    pub item: ItemRef,
}

/// The title of the tab: the add-on's name and what the family is called (`Zammad Tickets`).
pub fn title(app: &ShaleApp, view: &SourceView) -> String {
    let key = view.source.key();
    format!("{} {}", app.addons_app.written_name(key.addon()), panels::kind_named(key.name()).title())
}

/// What the person did in the frame.
enum Act {
    Open(ItemRef),
    /// The action at this place of the offered ones, on this item.
    Do(usize, ItemRef),
    Compose,
    Undo,
    Form(Outcome),
}

fn matches(row: &Row, words: &str) -> bool {
    [&row.title, &row.subtitle, &row.snippet].iter().any(|t| t.to_lowercase().contains(words))
}

fn list_row(ui: &mut Ui, item: &ItemRef, row: &Row, selected: bool, acts: &mut Vec<Act>) {
    let title = if row.title.trim().is_empty() { item.id.as_str() } else { row.title.as_str() };
    let mut text = egui::RichText::new(title);
    if row.flags.iter().any(|f| f == "unread") {
        text = text.bold();
    }
    if crate::clickable::pointer(ui.selectable_label(selected, text)).clicked() {
        acts.push(Act::Open(item.clone()));
    }
    let mut line: Vec<String> = Vec::new();
    line.extend(Some(row.subtitle.clone()).filter(|s| !s.is_empty()));
    line.extend(row.time.map(panels::when));
    if !line.is_empty() {
        theme::hint(ui, line.join(" · "));
    }
    if !row.snippet.trim().is_empty() {
        theme::hint(ui, &row.snippet);
    }
}

fn detail_pane(ui: &mut Ui, key: &Key, kind: panels::ViewKind, item: &ItemRef, shown: &shale_source_protocol::Item, offered: &[Action], acts: &mut Vec<Act>) {
    let title = if shown.envelope.title.trim().is_empty() { item.id.as_str() } else { shown.envelope.title.as_str() };
    ui.label(egui::RichText::new(title).size(theme::subheading_size()).strong());
    egui::Grid::new(("addon-detail", key.as_str())).num_columns(2).striped(true).show(ui, |ui| {
        for (k, v) in panels::lines(kind, shown) {
            ui.label(muted(k));
            ui.label(v);
            ui.end_row();
        }
    });
    if !offered.is_empty() {
        theme::section(ui, "Actions");
        ui.horizontal_wrapped(|ui| {
            for (i, a) in offered.iter().enumerate() {
                if crate::clickable::pointer(ui.button(&a.label)).clicked() {
                    acts.push(Act::Do(i, item.clone()));
                }
            }
        });
    }
}

/// The notes of a family: the rows of the list, and for a family with a `view` the items of the tree.
struct Listed {
    rows: Arc<Vec<NoteRow>>,
    tree: Option<TreeData>,
}

/// What the tree of a family is drawn from (EXT-122).
struct TreeData {
    items: Arc<Vec<Item>>,
    revision: u64,
    /// The family declares a state type: its counts are open/total.
    typed: bool,
    vault: u64,
    /// What the filters of the view are made from (EXT-124).
    spec: Arc<Spec>,
}

/// The folders of the accounts of `addon` and its accounts, as the settings name them (EXT-119, EXT-282).
fn folders_of(app: &ShaleApp, addon: &str, families: &crate::addons::layout_note::Families) -> (Arc<AccountFolders>, Vec<accounts::model::Account>) {
    let folders = AccountFolders::new(&name_of(addon));
    let accounts = accounts::model::read(&app.cfg.addons, addon);
    folders.set(accounts.iter().map(|a| (a.id.clone(), a.folder.clone())).collect());
    let books: Vec<_> = families.names().into_iter().filter_map(|n| families.get(Some(n)).ok()).filter(|l| l.address_book.is_some()).cloned().collect();
    folders.set_families(matching::family_folders(&app.cfg.addons, addon, &books, &app.vdata.settings));
    (folders, accounts)
}

/// Every frame: tells the search source of each layout-note add-on which notes it reads (EXT-282), the folders of its families for every
/// account, checked on the resolved path. An add-on without a `note_layout`, and no open vault, have none.
pub fn set_search_scopes(app: &ShaleApp) {
    for id in app.addons_app.wired_ids() {
        let Some(handle) = app.addons_app.index(&id) else { continue };
        match app.addons_app.note_families(&id).zip(app.vault.as_ref()) {
            Some(((families, _), vault)) => {
                let (folders, accounts) = folders_of(app, &id, families);
                let scope = family_notes::Scope { addon: &id, families, folders: &folders, accounts: &accounts, addons_folder: &app.vdata.settings.addons_folder };
                handle.set_scope(family_notes::search_key(&vault.root, &scope), || Some(family_notes::search_scope(&vault.root, &scope)));
            }
            None => handle.set_scope(String::new(), || None),
        }
    }
}

/// The notes of the family that the view `family` of `addon` stands for (EXT-119); none when the add-on has no `note_layout` or the view stands
/// for no note family (it lists the host index).
fn family_rows(app: &mut ShaleApp, addon: &str, family: &str, key: &str) -> Option<Listed> {
    let (families, item_families) = app.addons_app.note_families(addon)?;
    let layout = family_notes::family_of(families, item_families, family)?;
    let Some(vault) = app.vault.as_ref() else { return Some(Listed { rows: Arc::default(), tree: None }) };
    let (folders, accounts) = folders_of(app, addon, families);
    let scope = family_notes::Scope { addon, families, folders: &folders, accounts: &accounts, addons_folder: &app.vdata.settings.addons_folder };
    let cache = app.addon_ui.notes.entry(key.to_string()).or_default();
    let rows = family_notes::list(cache, vault, &scope, layout);
    let tree = layout.view.as_ref().and_then(|view| {
        let (items, revision) = family_notes::items(cache, vault, &scope, layout);
        let spec = cache.spec.clone()?;
        Some(TreeData { items, revision, typed: view.state_type_key.is_some(), vault: vault.tree_state().0, spec })
    });
    Some(Listed { rows, tree })
}

/// An item of the tree was chosen (a click or Enter): the one place that says what that does (EXT-123). A plain click or Enter shows the
/// note in the reading pane beside the tree, in the same tab (the open note is part of the tab's state, so Back and Forward return to the
/// item that was open before); Ctrl+click and middle click (`choice.new_tab`) open the note in a tab of its own and the view stays. `open` is
/// the note the pane shows now.
fn item_chosen(actions: &mut Vec<AppAction>, state: &mut PaneUi, view: &SourceView, choice: Choice, open: Option<&Path>) {
    let Choice { rel, new_tab } = choice;
    if new_tab {
        actions.push(AppAction::Open { rel, new_tab: true });
        return;
    }
    // in a narrow view the pane takes the place of the tree again
    state.tree_shown = false;
    if open != Some(rel.as_path()) {
        actions.push(AppAction::ShowView(View::source(view.source, Payload::new(ViewRef { open: None, note: Some(rel) }))));
    }
}

/// What the reading pane asked for, carried out: the window's actions (DEV-126: the pane returns actions of its own type).
fn carry_out(actions: &mut Vec<AppAction>, asked: Vec<PaneAction>, from: &Path) {
    for a in asked {
        match a {
            PaneAction::AsNote(rel) => actions.push(AppAction::Open { rel, new_tab: true }),
            PaneAction::OpenUrl(url) => actions.push(AppAction::OpenUrl(url)),
            PaneAction::Reader(a) => handle_reader_action(actions, a, from),
        }
    }
}

/// The view of a layout-note add-on: the notes of its family, newest first, filtered by title (EXT-119), or the tree of them when the family
/// declares a `view` (EXT-122, with the reading pane of EXT-123). A row of the list opens the note.
fn draw_notes(app: &mut ShaleApp, ui: &mut Ui, view: &SourceView, title: &str, listed: &Listed) {
    let key = view.source.key();
    let shown_note = view.state.get::<ViewRef>().and_then(|r| r.note.clone());
    let filter = app.addon_ui.filters.get(key.as_str()).cloned().unwrap_or_default();
    let shown = if listed.tree.is_some() { Vec::new() } else { family_notes::filtered(&listed.rows, &filter.to_lowercase(), LIST_LIMIT) };
    let mut typed = filter.clone();
    let heading = format!("{} {title}", app.addons_app.written_name(key.addon()));
    let mut open: Option<PathBuf> = None;
    let mut chosen: Option<Choice> = None;
    if let Some(data) = &listed.tree {
        let view_key = key.to_string();
        let today = Today::of_days(crate::time::today());
        let fui = app.addon_ui.chips.entry(view_key.clone()).or_default();
        fui.sync(data.vault, &data.spec, app.vdata.state.tree_filters.get(&view_key));
        let head = Header { salt: key.as_str(), title: heading, spec: &data.spec, items: &data.items, revision: data.revision };
        filters_draw::header(ui, fui, &head, &mut typed, &mut app.vdata.state.tree_filters);
        ui.separator();
        let (items, revision) = fui.filtered(&data.items, data.revision, today);
        let chips = !fui.chips.is_empty();
        let empty = if data.items.is_empty() {
            format!("No {} yet.", title.to_lowercase())
        } else if chips {
            format!("No {} match these filters.", title.to_lowercase())
        } else {
            "Nothing matches the filter.".to_string()
        };
        let words = filter.to_lowercase();
        let (family_word, addon_name) = (key.name().to_string(), app.addons_app.written_name(key.addon()));
        let params =
            Params { salt: key.as_str(), items: &items, revision, words: &words, typed: data.typed, vault: data.vault, today: today.ymd, family: &family_word, addon: &addon_name, empty: &empty, can_clear: chips && !data.items.is_empty() };
        let Some(vault) = app.vault.as_ref() else { return };
        let layout = app.addons_app.note_families(key.addon()).and_then(|(families, items)| family_notes::family_of(families, items, key.name()));
        let fonts = app.fonts.editor();
        let mut env = PaneEnv { vault, scenes: &mut app.scenes, media: &app.media, fonts: &fonts, dark: app.cfg.interface.dark_canvas };
        let (source, trees, folds) = (pane::Source { vault, layout }, &mut app.addon_ui.trees, &mut app.vdata.state.tree_folds);
        let mut asked = Vec::new();
        let shown = pane::Shown { source: &source, key, addon: &addon_name, open: shown_note.as_deref() };
        let state = app.addon_ui.panes.entry(view_key.clone()).or_default();
        chosen = pane::show_split(
            ui,
            state,
            &mut app.cfg.widths.addon_tree_width,
            shown,
            |ui| tree_draw::show(ui, trees.entry(view_key.clone()).or_default(), &params, folds),
            |ui, state, place| asked.extend(pane_draw(ui, &mut env, state, place)),
        );
        if let Some(rel) = shown_note.as_deref() {
            carry_out(&mut app.actions, asked, rel);
        }
        match app.addon_ui.trees.get_mut(&view_key).and_then(|t| t.menu.take()) {
            Some(tree_draw::Menu::AsNote(rel)) => app.actions.push(AppAction::Open { rel, new_tab: true }),
            Some(tree_draw::Menu::Source(url)) => app.actions.push(AppAction::OpenUrl(url)),
            None => {}
        }
        if let Some(request) = app.addon_ui.trees.get_mut(&view_key).and_then(|t| t.request.take()) {
            if let Some(fui) = app.addon_ui.chips.get_mut(&view_key) {
                fui.request(request, &view_key, &data.spec, &mut app.vdata.state.tree_filters);
            }
        }
    } else {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(heading).strong());
            ui.add(egui::TextEdit::singleline(&mut typed).hint_text("Filter").desired_width(180.0).id_salt(("addon-filter", key.as_str())));
        });
        ui.separator();
        let empty = if filter.is_empty() { format!("No {} yet.", title.to_lowercase()) } else { "Nothing matches the filter.".to_string() };
        egui::ScrollArea::vertical().id_salt(("addon-list", key.as_str())).auto_shrink([false, false]).show(ui, |ui| {
            if shown.is_empty() {
                theme::hint(ui, &empty);
            }
            for row in &shown {
                if crate::clickable::pointer(ui.selectable_label(false, &row.title)).clicked() {
                    open = Some(row.rel.clone());
                }
                theme::hint(ui, &row.subtitle);
            }
        });
    }
    if typed != filter {
        app.addon_ui.filters.insert(key.to_string(), typed);
    }
    if let Some(rel) = open {
        app.actions.push(AppAction::Open { rel, new_tab: true });
    }
    if let Some(choice) = chosen {
        item_chosen(&mut app.actions, app.addon_ui.panes.entry(key.to_string()).or_default(), view, choice, shown_note.as_deref());
    }
}

/// The top row of the view of a family, `(key, heading)`: the heading, the filter, "New" where the add-on composes, and Undo with its label.
fn top_row(ui: &mut Ui, (key, heading): (&str, &str), typed: &mut String, (composes, undo): (bool, Option<&str>), acts: &mut Vec<Act>) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(heading).strong());
        ui.add(egui::TextEdit::singleline(typed).hint_text("Filter").desired_width(180.0).id_salt(("addon-filter", key)));
        if composes && crate::clickable::pointer(ui.button("New")).on_hover_text("Write a new item").clicked() {
            acts.push(Act::Compose);
        }
        if let Some(label) = undo {
            if crate::clickable::pointer(ui.button(format!("Undo {label}"))).clicked() {
                acts.push(Act::Undo);
            }
        }
    });
}

/// Draws the view of a family of an add-on (EXT-017).
pub fn draw(app: &mut ShaleApp, ui: &mut Ui, view: &SourceView) {
    let key = view.source.key();
    let (addon, family) = (key.addon().to_string(), key.name().to_string());
    let kind = panels::kind_named(&family);
    let Some(handle) = app.addons_app.index(&addon) else {
        theme::hint(ui, format!("{} is switched off. Turn it on in Settings → Add-ons to see its {}.", app.addons_app.written_name(&addon), kind.title().to_lowercase()));
        return;
    };
    if let Some(listed) = family_rows(app, &addon, &family, key.as_str()) {
        draw_notes(app, ui, view, kind.title(), &listed);
        return;
    }
    let open = view.state.get::<ViewRef>().and_then(|r| r.open.clone());
    let filter = app.addon_ui.filters.get(key.as_str()).cloned().unwrap_or_default();
    let words = filter.to_lowercase();
    let (rows, shown) = handle.with(|index| {
        let rows: Vec<(ItemRef, Row)> = index.of_family(&family, LIST_LIMIT).into_iter().map(|(r, i)| (r, panels::row(i))).filter(|(_, row)| words.is_empty() || matches(row, &words)).collect();
        let shown = open.as_ref().and_then(|r| index.get(&r.account, &r.collection, &r.id)).cloned();
        (rows, shown)
    });
    let offered: Vec<Action> = shown.as_ref().map(|i| actions::offered(app.addons_app.actions_of(&addon), i).into_iter().cloned().collect()).unwrap_or_default();
    let composes = app.addons_app.composes(&addon);
    let undo = app.addon_ui.undo.get(&addon).and_then(|u| u.next_label()).map(str::to_string);
    let mut form = match app.addon_ui.action.take() {
        Some(f) if f.addon == addon => Some(f),
        other => {
            app.addon_ui.action = other;
            None
        }
    };
    let mut acts: Vec<Act> = Vec::new();
    let mut typed = filter.clone();
    let written = app.addons_app.written_name(&addon);
    top_row(ui, (key.as_str(), &format!("{written} {}", kind.title())), &mut typed, (composes, undo.as_deref()), &mut acts);
    ui.separator();
    let height = ui.available_height();
    ui.horizontal_top(|ui| {
        let list_w = (ui.available_width() * 0.4).clamp(220.0, 480.0).min(ui.available_width());
        ui.allocate_ui_with_layout(egui::vec2(list_w, height), egui::Layout::top_down(egui::Align::Min), |ui| {
            egui::ScrollArea::vertical().id_salt(("addon-list", key.as_str())).auto_shrink([false, false]).show(ui, |ui| {
                if rows.is_empty() {
                    theme::hint(ui, if filter.is_empty() { format!("No {} yet.", kind.title().to_lowercase()) } else { "Nothing matches the filter.".to_string() });
                }
                for (item, row) in &rows {
                    list_row(ui, item, row, open.as_ref() == Some(item), &mut acts);
                }
            });
        });
        ui.separator();
        ui.vertical(|ui| {
            egui::ScrollArea::vertical().id_salt(("addon-detail-scroll", key.as_str())).auto_shrink([false, false]).show(ui, |ui| {
                match (&open, &shown) {
                    (Some(item), Some(shown)) => detail_pane(ui, key, kind, item, shown, &offered, &mut acts),
                    (Some(_), None) => {
                        theme::hint(ui, "This item is not in the list any more.");
                    }
                    _ => {
                        theme::hint(ui, "Choose an item to see it.");
                    }
                }
                if let Some(form) = form.as_mut() {
                    ui.add_space(theme::ITEM_GAP);
                    if let Some(outcome) = forms::show(ui, form) {
                        acts.push(Act::Form(outcome));
                    }
                }
            });
        });
    });
    if form.is_some() {
        app.addon_ui.action = form;
    }
    if typed != filter {
        app.addon_ui.filters.insert(key.to_string(), typed);
    }
    let ctx = ui.ctx().clone();
    for act in acts {
        match act {
            Act::Open(item) => app.actions.push(AppAction::ShowView(View::source(view.source, Payload::new(ViewRef { open: Some(item), note: None })))),
            Act::Do(i, item) => {
                if let Some(action) = offered.get(i).cloned() {
                    app.addon_action_begin(&ctx, &addon, action, Some(item));
                }
            }
            Act::Compose => app.addon_compose_begin(&ctx, &addon),
            Act::Undo => app.addon_undo(&ctx, &addon),
            Act::Form(outcome) => app.addon_form_apply(&ctx, outcome),
        }
    }
}

/// The open action of an add-on (EXT-090): shows the item in the view of its family, in this tab.
pub fn open(app: &mut ShaleApp, arg: &Payload) {
    let Some(OpenItem { addon, item }) = arg.get::<OpenItem>() else { return };
    let family = app.addons_app.index(addon).and_then(|h| h.with(|index| index.get(&item.account, &item.collection, &item.id).map(|i| i.family.as_str().to_string())));
    match family.and_then(|f| Key::new(addon, &f).ok()).and_then(|k| ViewSource::of_key(&k)) {
        Some(source) => app.show_view(View::source(source, Payload::new(ViewRef { open: Some(item.clone()), note: None })), false),
        None => app.toast(format!("That item of {} is not there any more.", app.addons_app.written_name(addon))),
    }
}

/// The open action of the item a notification names (`{"account", "collection", "item"}`, EXT-051): none while the add-on has no
/// open action registered, or when the notification does not name an item.
pub fn open_action(addon: &str, data: &Value) -> Option<AppAction> {
    let op = Key::new(addon, OPEN).ok().and_then(|k| OpenOp::of_key(&k))?;
    let text = |name: &str| data.get(name).and_then(Value::as_str).map(str::to_string);
    let item = ItemRef { account: text("account")?, collection: text("collection")?, id: text("item")? };
    Some(AppAction::open_source(op, Payload::opaque(OpenItem { addon: addon.to_string(), item })))
}
