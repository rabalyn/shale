//! What the composer draws (FRG-181, FRG-182, FRG-187): the box of a comment under the timeline, the close, reopen and labels controls, the reactions, the dialog of a new
//! issue or pull request, and in each the preview, the confirm line and the words of a write that is on its way or not known. A click is returned as an [`Intent`] and
//! done by [`Composer::apply`](super::Composer::apply), so the drawing never touches the file or the source. No key sends: the only Send is the button of the preview.

use super::{build, Act, Entry, Env, Form, Intent, LabelEdit, Phase, REACTIONS};
use crate::forge::state::{DetailData, ForgeState};
use crate::forge::text;
use crate::forge::{Done, ForgeRef, ItemKey, ItemKind, ItemState, Lookup, Reaction};
use crate::i18n::{tr, tr_args};
use crate::theme;
use eframe::egui::{self, Rect, RichText, Ui};
use std::collections::BTreeSet;

type Rects = Vec<(String, Rect)>;

/// What the views know of the account and the repository of a box; none when the account may not write (no composer and no write button, FRG-007).
fn env_for(st: &ForgeState, account: &str, repo: &str) -> Option<Env> {
    let a = st.account(account).filter(|a| a.entry.write)?;
    Some(Env { now: st.now, write: true, account_name: a.entry.name.clone(), host: crate::http_curl::host_of(&a.entry.url), labels: known_labels(st, account, repo), item_labels: Vec::new() })
}

/// The labels the items of a repository show (the ones that arrived), to choose from.
fn known_labels(st: &ForgeState, account: &str, repo: &str) -> Vec<String> {
    let mut set = BTreeSet::new();
    let lists = st.lists.iter().filter(|(k, _)| k.r.account == account && k.r.repo == repo).flat_map(|(_, d)| d.items.iter());
    let details = st.details.iter().filter(|(k, _)| k.r.account == account && k.r.repo == repo).map(|(_, d)| &d.detail.item);
    for item in lists.chain(details) {
        set.extend(item.labels.iter().map(|l| l.name.clone()));
    }
    set.into_iter().take(100).collect()
}

/// The emoji of a reaction of the forge feature, or its name.
fn emoji(content: &str) -> String {
    match content {
        "+1" => "👍",
        "-1" => "👎",
        "laugh" => "😄",
        "hooray" => "🎉",
        "confused" => "😕",
        "heart" => "❤",
        "rocket" => "🚀",
        "eyes" => "👀",
        other => other,
    }
    .to_string()
}

/// `repo#12` for an item, the repository for a new one.
fn target(act: &Act) -> String {
    match act.item() {
        Some((_, number)) => format!("{}#{number}", act.repo()),
        None => act.repo().to_string(),
    }
}

/// What the preview says the write does.
fn describe(act: &Act) -> String {
    let t = target(act);
    match act {
        Act::Comment { .. } => tr_args("forge-act-comment", &[("target", t.as_str())]),
        Act::CreateIssue { .. } => tr_args("forge-act-issue", &[("repo", t.as_str())]),
        Act::CreatePull { head, base, .. } => tr_args("forge-act-pull", &[("repo", t.as_str()), ("head", head.as_str()), ("base", base.as_str())]),
        _ => confirm_text(act, None),
    }
}

/// The line of a confirm of a labels change, which names what is added and what is taken away (FRG-182).
fn confirm_words(e: &Entry, act: &Act) -> String {
    confirm_text(act, Some((e.labels.added.as_slice(), e.labels.removed.as_slice())))
}

/// The one line of a confirm: "Close raba/shale#1062?". For labels, `diff` is what is added and what is taken away.
fn confirm_text(act: &Act, diff: Option<(&[String], &[String])>) -> String {
    let t = target(act);
    match act {
        Act::SetState { open: false, .. } => tr_args("forge-confirm-close", &[("target", t.as_str())]),
        Act::SetState { open: true, .. } => tr_args("forge-confirm-reopen", &[("target", t.as_str())]),
        Act::SetLabels { labels, .. } => {
            let names = |l: &[String]| if l.is_empty() { tr("forge-labels-none") } else { l.join(", ") };
            let none: &[String] = &[];
            let (added, removed) = diff.unwrap_or((none, none));
            tr_args("forge-confirm-labels", &[("target", t.as_str()), ("added", names(added).as_str()), ("removed", names(removed).as_str()), ("labels", names(labels).as_str())])
        }
        Act::React { content, remove, comment, .. } => {
            let e = emoji(content);
            let args = [("target", t.as_str()), ("emoji", e.as_str())];
            match (*remove, comment.is_some()) {
                (false, false) => tr_args("forge-confirm-react", &args),
                (true, false) => tr_args("forge-confirm-unreact", &args),
                (false, true) => tr_args("forge-confirm-react-comment", &args),
                (true, true) => tr_args("forge-confirm-unreact-comment", &args),
            }
        }
        other => describe(other),
    }
}

/// The text box of a comment under the timeline of an item (and the writes that wait there). Nothing for an account that may not write.
pub fn comment_box(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey) {
    let Some(env) = env_for(st, &key.r.account, &key.r.repo) else { return };
    let (Ok(number), true) = (key.id.parse::<u64>(), matches!(key.r.kind, ItemKind::Issue | ItemKind::Pull)) else { return };
    let template = Act::Comment { repo: key.r.repo.clone(), kind: key.r.kind, number, body: String::new() };
    let Some(entry) = st.composer.open(&key.r.account, template) else { return };
    ui.add_space(6.0);
    ui.label(RichText::new(tr("forge-compose-comment")).strong());
    show_key(ui, st, &env, &entry);
}

/// Draws the box `key` and does what a click in it asked.
fn show_key(ui: &mut Ui, st: &mut ForgeState, env: &Env, key: &str) {
    let ready = st.composer.store.ready();
    let rects = &mut st.rects;
    let intent = match st.composer.entry_mut(key) {
        Some(e) => show_entry(ui, e, env, &ready, rects),
        None => None,
    };
    if let Some(i) = intent {
        if let Some(cmd) = st.composer.apply(key, i, env) {
            st.send_cmd(cmd);
        }
    }
}

/// Close or reopen, edit the labels, and the reactions of the item, with the confirm lines and the words of what was asked (FRG-182).
pub fn item_actions(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, data: &DetailData) {
    let Some(mut env) = env_for(st, &key.r.account, &key.r.repo) else { return };
    let (Ok(number), true) = (key.id.parse::<u64>(), matches!(key.r.kind, ItemKind::Issue | ItemKind::Pull)) else { return };
    st.composer.resume_item(&key.r.account, &key.r.repo, key.r.kind, number);
    let state = data.detail.item.state;
    let current: Vec<String> = data.detail.item.labels.iter().map(|l| l.name.clone()).collect();
    env.item_labels = current.clone();
    let mut asked = None;
    ui.horizontal_wrapped(|ui| {
        let open = matches!(state, ItemState::Open | ItemState::Draft);
        if open || state == ItemState::Closed {
            let label = if open { tr("forge-close-item") } else { tr("forge-reopen-item") };
            let b = ui.button(label);
            st.rects.push(("forge:state".into(), b.rect));
            if b.clicked() {
                asked = Some(Act::SetState { repo: key.r.repo.clone(), kind: key.r.kind, number, open: !open });
            }
        }
        let b = ui.button(tr("forge-edit-labels"));
        st.rects.push(("forge:labels".into(), b.rect));
        if b.clicked() {
            asked = Some(Act::SetLabels { repo: key.r.repo.clone(), kind: key.r.kind, number, labels: Vec::new() });
        }
    });
    match asked {
        Some(act @ Act::SetLabels { .. }) => {
            // (the editor starts from the newest labels: the item is asked for again, and the list is made again from the newest at the review and at the confirm)
            st.refresh_item(key);
            st.composer.edit_labels(&key.r.account, act, &current);
        }
        Some(act) => {
            st.composer.ask_confirm(&key.r.account, act);
        }
        None => {}
    }
    for k in st.composer.quick_keys(&key.r.account, &key.r.repo, key.r.kind, number) {
        show_key(ui, st, &env, &k);
    }
}

/// The reactions of an item or of one of its comments: each as a button with its count (the account's own pressed: a click takes it back), and a menu to add one. The
/// buttons exist only for an account that may write; a reaction is sent by its click, as one press for exactly that reaction (FRG-182).
pub fn reactions_row(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, comment: Option<&str>, reactions: &[Reaction]) {
    let env = env_for(st, &key.r.account, &key.r.repo);
    if reactions.is_empty() && env.is_none() {
        return;
    }
    let mut clicked: Option<(String, bool)> = None;
    let id = comment.unwrap_or("item");
    ui.horizontal_wrapped(|ui| {
        for r in reactions {
            let words = format!("{} {}", emoji(&r.content), r.count);
            if env.is_none() {
                // (an account that may not write sees the counts as words: no button)
                ui.label(RichText::new(words));
                continue;
            }
            let b = ui.selectable_label(r.mine, RichText::new(words));
            st.rects.push((format!("forge:react:{id}:{}", r.content), b.rect));
            if b.clicked() {
                clicked = Some((r.content.clone(), r.mine));
            }
        }
        if env.is_some() {
            let menu = ui.menu_button("＋", |ui| {
                for c in REACTIONS {
                    if ui.button(emoji(c)).clicked() {
                        clicked = Some((c.to_string(), false));
                        ui.close();
                    }
                }
            });
            st.rects.push((format!("forge:react-add:{id}"), menu.response.rect));
        }
    });
    let (Some((content, remove)), Some(env), Ok(number)) = (clicked, env, key.id.parse::<u64>()) else { return };
    let act = Act::React { repo: key.r.repo.clone(), kind: key.r.kind, number, comment: comment.map(str::to_string), content, remove };
    if let Some(cmd) = st.composer.quick_send(&key.r.account, act, &env) {
        st.send_cmd(cmd);
    }
}

/// The button of a new issue or a new pull request in the footer of a list (only for an account that may write).
pub fn new_buttons(ui: &mut Ui, st: &mut ForgeState, r: &ForgeRef) {
    if env_for(st, &r.account, &r.repo).is_none() {
        return;
    }
    let (form, label, name) = match r.kind {
        ItemKind::Issue => (Form::NewIssue, tr("forge-new-issue"), "forge:new-issue"),
        ItemKind::Pull => (Form::NewPull, tr("forge-new-pull"), "forge:new-pull"),
        _ => return,
    };
    let b = ui.button(label);
    st.rects.push((name.into(), b.rect));
    if b.clicked() {
        st.composer.new_open = Some((r.account.clone(), r.repo.clone(), form));
    }
}

/// The dialog of a new issue or pull request, while one is open.
pub fn new_dialog(ui: &mut Ui, st: &mut ForgeState) {
    let Some((account, repo, form)) = st.composer.new_open.clone() else { return };
    // one dialog, although each pane that shows a forge view asks for it (FRG-315)
    let pass = ui.ctx().cumulative_pass_nr();
    if st.composer.new_drawn.replace(pass) == Some(pass) {
        return;
    }
    let Some(env) = env_for(st, &account, &repo) else {
        st.composer.new_open = None;
        return;
    };
    let template = match form {
        Form::NewPull => Act::CreatePull { repo: repo.clone(), head: String::new(), base: String::new(), title: String::new(), body: String::new(), draft: false },
        _ => Act::CreateIssue { repo: repo.clone(), title: String::new(), body: String::new(), labels: Vec::new() },
    };
    let Some(key) = st.composer.open(&account, template) else { return };
    let title = if form == Form::NewPull { tr("forge-new-pull") } else { tr("forge-new-issue") };
    let ready = st.composer.store.ready();
    let mut intent = None;
    let rects = &mut st.rects;
    let entry = st.composer.entry_mut(&key);
    let resp = crate::dialog::Dialog::new(("forge-new", key.clone()), title).width(560.0).show(ui.ctx(), |ui| {
        if let Some(e) = entry {
            intent = show_entry(ui, e, &env, &ready, rects);
        }
    });
    if let Some(i) = intent {
        if let Some(cmd) = st.composer.apply(&key, i, &env) {
            st.send_cmd(cmd);
        }
    }
    if resp.should_close() {
        st.composer.new_open = None;
    }
}

/// One box, in whatever phase it is in. The click it was given, if any.
pub(super) fn show_entry(ui: &mut Ui, e: &mut Entry, env: &Env, ready: &Result<(), String>, rects: &mut Rects) -> Option<Intent> {
    let pal = theme::palette();
    if let Err(why) = ready {
        ui.label(RichText::new(why).color(pal.warn));
    }
    let word = e.form.word();
    if let Some(why) = &e.locked {
        // (the saved draft of this box could not be read: nothing is typed over it until it can)
        ui.label(RichText::new(tr_args("forge-draft-unreadable", &[("why", why.as_str())])).color(pal.warn));
        let retry = ui.button(tr("forge-try-again"));
        rects.push((format!("forge:{word}:retry"), retry.rect));
        return retry.clicked().then_some(Intent::Retry);
    }
    if e.form.has_text() || (e.form == Form::Labels && matches!(e.phase, Phase::Editing)) {
        let locked = matches!(e.phase, Phase::Sending { .. } | Phase::Unsure { .. });
        let changed = ui.add_enabled_ui(!locked, |ui| fields(ui, e, env, rects)).inner;
        if changed {
            e.edited();
        }
    }
    let mut intent = match &e.phase {
        Phase::Editing => editing_buttons(ui, e, rects),
        Phase::Preview { act } => preview_card(ui, act, e.secret_found.as_deref(), env, ready, word, rects),
        Phase::Confirm { act } => confirm_line(ui, confirm_words(e, act), env, ready, word, rects),
        Phase::Sending { .. } => {
            ui.horizontal(|ui| {
                ui.add(crate::spinner::Spinner::new());
                ui.label(tr("forge-sending"));
            });
            None
        }
        Phase::Unsure { why, lookup, found, .. } => unsure_block(ui, why, lookup.is_some(), found.as_deref(), word, rects),
    };
    if let Some(n) = &e.notice {
        ui.label(RichText::new(n).color(pal.warn));
        if e.form.is_quick() && matches!(e.phase, Phase::Editing) && ui.button(tr("forge-dismiss")).clicked() {
            intent = Some(Intent::Dismiss);
        }
    }
    if let Some(p) = &e.save_problem {
        ui.label(RichText::new(p).color(pal.warn));
    }
    if let (Some(done), Phase::Editing) = (&e.created, &e.phase) {
        ui.label(RichText::new(created_words(done)).color(pal.muted));
    }
    intent
}

/// What the forge returned for the last write of a box, in one line.
fn created_words(done: &Done) -> String {
    match done {
        Done::Item(i) => tr_args("forge-created-item", &[("id", i.id.as_str()), ("title", i.title.as_str())]),
        Done::Comment(c) => tr_args("forge-created-comment", &[("author", c.author.as_str())]),
        Done::Reactions(_) => tr("forge-created-reaction"),
    }
}

/// A line of text as wide as `width` (`f32::INFINITY`: the rest of the row; in a row with more in it, what leaves room for the rest, or the box grows past the window).
fn line_edit(ui: &mut Ui, text: &mut String, key: &str, (word, name): (&str, &str), hint: String, width: f32, rects: &mut Rects) -> bool {
    let r = ui.add(egui::TextEdit::singleline(text).id_salt((key, name)).hint_text(hint).desired_width(width));
    rects.push((format!("forge:{word}:{name}"), r.rect));
    r.changed()
}

/// The fields of a box. Whether any changed.
fn fields(ui: &mut Ui, e: &mut Entry, env: &Env, rects: &mut Rects) -> bool {
    let (key, word) = (e.key.clone(), e.form.word());
    let mut changed = false;
    if matches!(e.form, Form::NewIssue | Form::NewPull) {
        changed |= line_edit(ui, &mut e.fields.title, &key, (word, "title"), tr("forge-compose-title"), f32::INFINITY, rects);
    }
    if e.form == Form::NewPull {
        ui.horizontal(|ui| {
            let half = ((ui.available_width() - ui.spacing().item_spacing.x) / 2.0).max(40.0);
            changed |= line_edit(ui, &mut e.fields.head, &key, (word, "head"), tr("forge-compose-head"), half, rects);
            changed |= line_edit(ui, &mut e.fields.base, &key, (word, "base"), tr("forge-compose-base"), half, rects);
        });
        changed |= ui.checkbox(&mut e.fields.draft, tr("forge-compose-draft")).changed();
    }
    if e.form.has_text() {
        // (of this `ui`: two panes may draw the box of one item, FRG-315)
        let id = ui.make_persistent_id((&key, "body"));
        let (resp, edited) = body_edit(ui, &mut e.fields.body, id);
        rects.push((format!("forge:{word}:body"), resp.rect));
        changed |= edited;
    }
    if e.form == Form::NewIssue {
        changed |= line_edit(ui, &mut e.fields.labels, &key, (word, "labels"), tr("forge-compose-labels"), f32::INFINITY, rects);
        changed |= label_chips(ui, &mut e.fields.labels, &env.labels, word, rects);
    }
    if e.form == Form::Labels {
        changed |= labels_editor(ui, e, env, rects);
    }
    changed
}

/// The labels of an item as chips (pressed: it stays), the labels of the repository that it does not have as chips that add one, and a line that adds a name of its own (a name
/// may hold a comma). Nothing here is cut or split: what goes out is made from lists ([`build::merged`]). Whether anything changed.
fn labels_editor(ui: &mut Ui, e: &mut Entry, env: &Env, rects: &mut Rects) -> bool {
    if e.labels.too_many {
        ui.label(RichText::new(tr("forge-labels-too-many")).color(theme::palette().warn));
        return false;
    }
    let key = e.key.clone();
    let mut changed = false;
    let mut shown = env.item_labels.clone();
    shown.extend(e.labels.added.iter().filter(|a| !env.item_labels.contains(a)).cloned());
    ui.horizontal_wrapped(|ui| {
        for name in &shown {
            let r = ui.selectable_label(!e.labels.removed.contains(name), RichText::new(name));
            rects.push((format!("forge:labels:label:{name}"), r.rect));
            if r.clicked() {
                toggle_label(&mut e.labels, name, &env.item_labels);
                changed = true;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        for name in env.labels.iter().filter(|n| !shown.contains(n)) {
            let r = ui.selectable_label(false, RichText::new(format!("＋ {name}")));
            rects.push((format!("forge:labels:add:{name}"), r.rect));
            if r.clicked() {
                e.labels.added.push(name.clone());
                changed = true;
            }
        }
    });
    // (right to left: the button first, the line takes what is left of the row)
    let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let add = ui.button(tr("forge-add-label"));
        line_edit(ui, &mut e.fields.labels, &key, ("labels", "name"), tr("forge-compose-label-name"), f32::INFINITY, rects);
        rects.push(("forge:labels:add".into(), add.rect));
        let name = e.fields.labels.trim().to_string();
        if add.clicked() && !name.is_empty() && name.chars().count() <= build::MAX_LABEL_NAME {
            if shown.contains(&name) {
                e.labels.removed.retain(|r| *r != name);
            } else {
                e.labels.added.push(name);
            }
            e.fields.labels.clear();
            changed = true;
        }
    });
    changed
}

/// A chip of the editor was pressed: a label of the item is taken away or kept again, a label that was added is dropped.
fn toggle_label(edit: &mut LabelEdit, name: &str, item_labels: &[String]) {
    if !item_labels.iter().any(|l| l == name) {
        edit.added.retain(|a| a != name);
    } else if let Some(i) = edit.removed.iter().position(|r| r == name) {
        edit.removed.remove(i);
    } else {
        edit.removed.push(name.to_string());
    }
}

/// The labels the repository's items show, as chips that add or take away the name in the typed list.
fn label_chips(ui: &mut Ui, typed: &mut String, known: &[String], word: &str, rects: &mut Rects) -> bool {
    if known.is_empty() {
        return false;
    }
    let mut chosen = build::parse_labels(typed);
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        for name in known {
            let on = chosen.contains(name);
            let r = ui.selectable_label(on, RichText::new(name));
            rects.push((format!("forge:{word}:label:{name}"), r.rect));
            if r.clicked() {
                if on {
                    chosen.retain(|c| c != name);
                } else {
                    chosen.push(name.clone());
                }
                changed = true;
            }
        }
    });
    if changed {
        *typed = chosen.join(", ");
    }
    changed
}

/// The text box of a body: Shale's list keys (Enter continues a list, Tab indents) and no key that sends. Whether the text changed.
fn body_edit(ui: &mut Ui, text: &mut String, id: egui::Id) -> (egui::Response, bool) {
    let by_keys = list_keys(ui, text, id);
    let out = egui::TextEdit::multiline(text).id(id).desired_rows(6).desired_width(f32::INFINITY).hint_text(tr("forge-compose-body")).lock_focus(true).show(ui);
    (out.response.response.clone(), by_keys || out.response.response.changed())
}

/// Enter, Tab and Shift+Tab on lists as the note editor does them (`lists::take_key_edit`, the code of the capture window), one undo step each.
fn list_keys(ui: &Ui, text: &mut String, id: egui::Id) -> bool {
    use egui::text::{CCursor, CCursorRange};
    if !ui.memory(|m| m.has_focus(id)) {
        return false;
    }
    let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) else { return false };
    let Some(range) = state.cursor.char_range() else { return false };
    let (a, b) = (crate::markdown::char_to_byte(text, range.primary.index.0), crate::markdown::char_to_byte(text, range.secondary.index.0));
    let Some((new, sel)) = ui.input_mut(|i| crate::lists::take_key_edit(i, text, a.min(b)..a.max(b), |_, _| None)) else { return false };
    let mut undoer = state.undoer();
    undoer.add_undo(&(range, text.clone()));
    *text = new;
    let now = CCursorRange::two(CCursor::new(crate::markdown::byte_to_char(text, sel.start)), CCursor::new(crate::markdown::byte_to_char(text, sel.end)));
    undoer.add_undo(&(now, text.clone()));
    state.set_undoer(undoer);
    state.cursor.set_char_range(Some(now));
    state.store(ui.ctx(), id);
    true
}

/// The buttons under a box that is being written.
fn editing_buttons(ui: &mut Ui, e: &Entry, rects: &mut Rects) -> Option<Intent> {
    let word = e.form.word();
    let mut intent = None;
    ui.horizontal(|ui| match e.form {
        Form::Labels => {
            let b = ui.button(tr("forge-review"));
            rects.push((format!("forge:{word}:review"), b.rect));
            if b.clicked() {
                intent = Some(Intent::Preview);
            }
            let c = ui.button(tr("forge-cancel"));
            rects.push((format!("forge:{word}:dismiss"), c.rect));
            if c.clicked() {
                intent = Some(Intent::Dismiss);
            }
        }
        form if form.has_text() => {
            let b = ui.button(tr("forge-preview"));
            rects.push((format!("forge:{word}:preview"), b.rect));
            if b.clicked() {
                intent = Some(Intent::Preview);
            }
            if !build::blank(form, &e.fields) {
                let d = ui.button(tr("forge-discard"));
                rects.push((format!("forge:{word}:discard"), d.rect));
                if d.clicked() {
                    intent = Some(Intent::Discard);
                }
            }
        }
        _ => {}
    });
    intent
}

/// The preview: the account and the host, the target, and the text exactly as it will be sent, drawn as a forge text is (FRG-013); the one Send button (FRG-181).
fn preview_card(ui: &mut Ui, act: &Act, secret: Option<&str>, env: &Env, ready: &Result<(), String>, word: &str, rects: &mut Rects) -> Option<Intent> {
    let pal = theme::palette();
    let mut intent = None;
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.label(RichText::new(tr("forge-preview-title")).strong());
        ui.label(RichText::new(tr_args("forge-preview-as", &[("account", env.account_name.as_str()), ("host", env.host.as_str())])).color(pal.muted));
        ui.label(RichText::new(describe(act)).strong());
        match act {
            Act::CreateIssue { title, labels, .. } => {
                ui.label(RichText::new(title).strong());
                if !labels.is_empty() {
                    ui.label(tr_args("forge-preview-labels", &[("labels", labels.join(", ").as_str())]));
                }
            }
            Act::CreatePull { title, draft, .. } => {
                ui.label(RichText::new(title).strong());
                if *draft {
                    ui.label(tr("forge-preview-draft"));
                }
            }
            _ => {}
        }
        let body = build::body_of(act);
        let _ = text::draw_body(ui, body, false);
        ui.collapsing(tr("forge-preview-exact"), |ui| {
            ui.add(egui::Label::new(RichText::new(body).monospace()).wrap());
        });
        if let Some(found) = secret {
            ui.label(RichText::new(tr_args("forge-secret-warning", &[("start", found)])).color(pal.warn));
        }
        ui.horizontal(|ui| {
            let label = if secret.is_some() { tr("forge-send-anyway") } else { tr("forge-send") };
            let send = ui.add_enabled(ready.is_ok() && env.write, egui::Button::new(label));
            rects.push((format!("forge:{word}:send"), send.rect));
            if send.clicked() {
                intent = Some(Intent::Send);
            }
            let close = ui.button(tr("forge-close-preview"));
            rects.push((format!("forge:{word}:close-preview"), close.rect));
            if close.clicked() {
                intent = Some(Intent::ClosePreview);
            }
        });
    });
    intent
}

/// The one line that asks before a close, a reopen, a labels change or a reaction (FRG-182).
fn confirm_line(ui: &mut Ui, words: String, env: &Env, ready: &Result<(), String>, word: &str, rects: &mut Rects) -> Option<Intent> {
    let mut intent = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(words).strong());
        let yes = ui.add_enabled(ready.is_ok() && env.write, egui::Button::new(tr("forge-confirm-do")));
        rects.push((format!("forge:{word}:confirm"), yes.rect));
        if yes.clicked() {
            intent = Some(Intent::Confirm);
        }
        let no = ui.button(tr("forge-cancel"));
        rects.push((format!("forge:{word}:cancel"), no.rect));
        if no.clicked() {
            intent = Some(Intent::Cancel);
        }
    });
    theme::hint(ui, tr_args("forge-preview-as", &[("account", env.account_name.as_str()), ("host", env.host.as_str())]));
    intent
}

/// A write whose answer is not known: what is not known, the look on the forge, and what the person may do after it.
fn unsure_block(ui: &mut Ui, why: &str, looking: bool, found: Option<&Lookup>, word: &str, rects: &mut Rects) -> Option<Intent> {
    let pal = theme::palette();
    let mut intent = None;
    ui.label(RichText::new(tr_args("forge-unsure", &[("why", why)])).color(pal.warn));
    ui.label(RichText::new(tr("forge-unsure-explain")).color(pal.muted));
    ui.horizontal_wrapped(|ui| {
        if looking {
            ui.add(crate::spinner::Spinner::new());
            ui.label(tr("forge-checking"));
        } else {
            let b = ui.button(tr("forge-check"));
            rects.push((format!("forge:{word}:check"), b.rect));
            if b.clicked() {
                intent = Some(Intent::Check);
            }
        }
        if !looking {
            let d = ui.button(tr("forge-discard"));
            rects.push((format!("forge:{word}:discard"), d.rect));
            if d.clicked() {
                intent = Some(Intent::Discard);
            }
        }
    });
    match found {
        Some(Lookup::Found(done)) => {
            ui.label(RichText::new(tr("forge-found")).strong());
            match done {
                Done::Comment(c) => {
                    let _ = text::draw_body(ui, &c.body, c.body_truncated);
                }
                Done::Item(i) => {
                    ui.label(&i.title);
                }
                Done::Reactions(_) => {}
            }
            ui.horizontal(|ui| {
                let clear = ui.button(tr("forge-clear-found"));
                rects.push((format!("forge:{word}:clear-found"), clear.rect));
                if clear.clicked() {
                    intent = Some(Intent::ClearFound);
                }
                let again = ui.button(tr("forge-send-again"));
                rects.push((format!("forge:{word}:send-again"), again.rect));
                if again.clicked() {
                    intent = Some(Intent::SendAgain);
                }
            });
        }
        Some(Lookup::NotFound) => {
            ui.label(tr("forge-not-found"));
            let again = ui.button(tr("forge-send-again"));
            rects.push((format!("forge:{word}:send-again"), again.rect));
            if again.clicked() {
                intent = Some(Intent::SendAgain);
            }
        }
        Some(Lookup::Failed(why)) => {
            ui.label(RichText::new(tr_args("forge-check-failed", &[("why", why.as_str())])).color(pal.warn));
        }
        None => {}
    }
    intent
}
