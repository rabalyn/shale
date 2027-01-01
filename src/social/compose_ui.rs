//! The compose box (SOC-051): a window over a Feeds tab to write a post, a reply or a quote. Send
//! (Ctrl+Enter) never sends at once: "Post this?" with the account and who may see it comes
//! first (SOC-055). The state is in `compose.rs`, the job is started by `SocialState::send_compose`.

use super::actions::Visibility;
use super::compose::{Compose, Stage};
use super::compose_extras_ui as extras;
use super::compose_pictures as pictures;
use super::feed_ui::{inset, TabCtx};
use super::state::SocialState;
use super::{Network, SocialAccountEntry};
use crate::clickable::ComboBoxPointer;
use crate::theme;
use crate::ui_text::short;
use eframe::egui::{self, Key, Modifiers, Rect, RichText, Ui, Vec2};

/// The width of the box.
const WIDTH: f32 = 480.0;

/// What the box is told about its surroundings.
#[derive(Clone, Copy)]
struct Env<'a> {
    /// the line "this post is not saved" (#1529), when the post cannot be kept
    unsaved: Option<&'a str>,
    /// the file dialog is open
    picking: bool,
    /// the calendar's week starts on Monday (the date picker)
    monday: bool,
}

/// What the box asked for this frame.
#[derive(Default)]
struct Out {
    /// leave it (Cancel in the first step, Esc)
    close: bool,
    /// Send was pressed: go to the question
    ask: bool,
    /// the question was answered with Post
    post: bool,
    /// the question was answered with Cancel: back to the text
    back: bool,
    add_picture: bool,
    /// "Choose pictures…" was pressed
    pick: bool,
    /// "Scheduled posts…" was pressed
    scheduled_list: bool,
    /// "Try again" of the post that could not be loaded
    answer_retry: bool,
    /// "Make this a new post"
    answer_new: bool,
}

fn muted(t: impl Into<String>) -> RichText {
    RichText::new(t).color(theme::palette().muted)
}

/// Show the box when this tab has one. `vault` is where a relative picture path starts.
pub fn show(ctx: &egui::Context, tab_rect: Rect, st: &mut SocialState, entry: &SocialAccountEntry, tab: &TabCtx) {
    super::schedule::show_list(ctx, tab_rect, st, entry, tab);
    if !st.compose.as_ref().is_some_and(|c| c.tab == tab.id && c.account == entry.account.id) {
        return;
    }
    let info = st.info_for(&entry.account);
    let Some(mut c) = st.compose.take() else { return };
    let network = entry.account.network;
    let mut out = Out::default();
    // (worked out once per frame from what the keeper knows; no disk is read)
    let unsaved = st.keep.unsaved_line(&c);
    // keys first, so the text field does not take Ctrl+Enter as a new line; only with the keys of this tab:
    // Esc elsewhere would throw the post and its kept copy away (SOC-085)
    if tab.keys {
        // (Esc in an open list closes the list only, UX-004)
        let listed = egui::Popup::is_any_open(ctx);
        ctx.input_mut(|i| {
            if c.stage == Stage::Edit && i.consume_key(Modifiers::COMMAND, Key::Enter) {
                out.ask = true;
            }
            if c.stage != Stage::Sending && !listed && i.consume_key(Modifiers::NONE, Key::Escape) {
                if c.stage == Stage::Confirm {
                    out.back = true;
                } else {
                    out.close = true;
                }
            }
        });
    }
    // before the window: a pasted file's name must not go into the text
    if tab.keys {
        paste(ctx, st, &mut c, &info);
    }
    // (a post that is only a reference has no name yet)
    let title = match (&c.reply, &c.quote) {
        (Some(r), _) if !r.author.name().is_empty() => format!("Reply to {}", r.author.name()),
        (Some(_), _) => "Reply".to_string(),
        (_, Some(q)) if !q.author.name().is_empty() => format!("Quote {}", q.author.name()),
        (_, Some(_)) => "Quote".to_string(),
        _ => "New post".to_string(),
    };
    let width = (tab_rect.width() - 40.0).clamp(280.0, WIDTH);
    let mut rects: Vec<(String, Rect)> = vec![];
    let shown =
        egui::Window::new(title).id(egui::Id::unique(("social-compose", tab.id))).collapsible(false).resizable(false).pivot(egui::Align2::CENTER_CENTER).fixed_pos(tab_rect.center()).fixed_size(Vec2::new(width, 0.0)).show(ctx, |ui| {
            ui.set_width(width);
            ui.label(muted(format!("Posting as @{} on {}", entry.account.handle, network.label())));
            ui.add_space(4.0);
            match c.stage {
                Stage::Confirm => confirm(ui, &c, entry, &info, unsaved.as_deref(), &mut rects, &mut out),
                _ => edit(ui, &mut c, entry, &info, Env { picking: st.intake.picking, monday: st.week_monday, unsaved: unsaved.as_deref() }, &mut rects, &mut out),
            }
        });
    st.rects.extend(rects);
    pictures_in(ctx, st, &mut c, &info, shown.map(|r| r.response.rect));
    if out.pick {
        st.pick_pictures(ctx, info.max_pictures.saturating_sub(c.pictures.len()).max(1));
    }
    if out.answer_new {
        c.make_new_post();
    }
    if out.scheduled_list {
        st.open_scheduled(ctx, entry, tab.id);
    }
    if out.add_picture {
        match c.add_picture(tab.vault.as_deref(), &info) {
            Ok(()) => c.error = None,
            Err(e) => c.error = Some(e),
        }
    }
    if out.ask && c.problem(network, &info).is_none() {
        c.stage = Stage::Confirm;
        c.error = None;
    }
    if out.back {
        c.stage = Stage::Edit;
    }
    if out.close {
        st.intake.queued.clear();
        c.forget_pasted();
        // closed on purpose: the kept copy goes too (SOC-085)
        st.keep_forget();
    } else {
        st.compose = Some(c);
    }
    if out.answer_retry {
        st.retry_answer(ctx, entry);
    }
    if out.post {
        st.send_compose(ctx, entry);
    }
}

/// What stands above the box: that the post may be out, that it cannot be kept, and the post it answers or why that is not loaded.
fn notes_above(ui: &mut Ui, c: &Compose, unsaved: Option<&str>, rects: &mut Vec<(String, Rect)>, out: &mut Out) {
    maybe_out_note(ui, c, rects);
    unsaved_note(ui, unsaved, rects);
    if c.unloaded {
        answer_note(ui, c, rects, out);
    }
    if let Some(r) = c.reply.as_ref().filter(|_| !c.unloaded) {
        ui.add(egui::Label::new(muted(format!("Replying to @{}: {}", r.author.handle, short(&crate::html_markdown::plain_text(&r.text_markdown), 120)))).wrap());
        ui.add_space(4.0);
    }
}

fn edit(ui: &mut Ui, c: &mut Compose, entry: &SocialAccountEntry, info: &super::actions::InstanceInfo, env: Env<'_>, rects: &mut Vec<(String, Rect)>, out: &mut Out) {
    let network = entry.account.network;
    let sending = c.stage == Stage::Sending;
    notes_above(ui, c, env.unsaved, rects, out);
    if let Some(q) = c.quote.as_ref().filter(|_| !c.unloaded) {
        inset(ui, |ui| {
            ui.label(muted(format!("Quoting {} @{}", q.author.name(), q.author.handle)));
            ui.add(egui::Label::new(RichText::new(short(&crate::html_markdown::plain_text(&q.text_markdown), 160)).color(theme::palette().text)).wrap());
        });
        if !c.real_quote(network, info) {
            let r = ui.add(egui::Label::new(muted("This server cannot quote posts yet: the web address of the post is added to your text instead.")).wrap());
            rects.push(("compose:quote-note".into(), r.rect));
        }
        ui.add_space(4.0);
    }
    ui.add_enabled_ui(!sending, |ui| {
        match network {
            Network::Mastodon => {
                ui.horizontal(|ui| {
                    let r = crate::clickable::pointer(ui.checkbox(&mut c.cw_on, "Content warning"));
                    rects.push(("compose:cw-toggle".into(), r.rect));
                    let combo = egui::ComboBox::from_id_salt("compose-visibility").selected_text(c.visibility.label()).show_pointer(ui, |ui| {
                        for v in Visibility::ALL {
                            crate::clickable::pointer(ui.selectable_value(&mut c.visibility, v, v.label()));
                        }
                    });
                    rects.push(("compose:visibility".into(), combo.response.rect));
                });
                if c.cw_on {
                    let r = ui.add(egui::TextEdit::singleline(&mut c.cw).hint_text("What the warning says").desired_width(f32::INFINITY));
                    rects.push(("compose:cw".into(), r.rect));
                }
            }
            Network::Bluesky => {
                // Bluesky has no free-text content warnings (only labels for adult or graphic pictures)
                let r = ui.add(egui::Label::new(muted("Bluesky has no content warning for text.")).wrap());
                rects.push(("compose:no-cw".into(), r.rect));
            }
        }
        let te = ui.add(egui::TextEdit::multiline(&mut c.text).desired_rows(6).desired_width(f32::INFINITY).hint_text("What is on your mind?"));
        rects.push(("compose:text".into(), te.rect));
        if c.focus {
            te.request_focus();
            c.focus = false;
        }
        extras::language_picker(ui, c, rects);
    });
    // the counter: characters of the network's own kind against its limit
    let n = c.length(network, info);
    let over = n > info.max_chars;
    ui.horizontal(|ui| {
        if let Some(why) = c.problem(network, info) {
            ui.label(muted(why));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let color = if over { theme::palette().link_missing } else { theme::palette().muted };
            let r = ui.label(RichText::new(format!("{n} / {}", info.max_chars)).color(color));
            rects.push(("compose:counter".into(), r.rect));
        });
    });
    ui.add_space(4.0);
    if network == Network::Mastodon {
        ui.add_enabled_ui(!sending, |ui| extras::poll_section(ui, c, info, rects));
    }
    // pictures with their descriptions
    let mut remove = None;
    for (i, p) in c.pictures.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let name = p.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            ui.label(muted(short(&name, 24)));
            let r = ui.add_enabled(!sending, egui::TextEdit::singleline(&mut p.alt).char_limit(super::compose::ALT_CHARS).hint_text("Describe the picture (alt text)").desired_width(ui.available_width() - 80.0));
            rects.push((format!("compose:alt:{i}"), r.rect));
            let r = ui.add_enabled(!sending, egui::Button::new("Remove").small());
            rects.push((format!("compose:remove:{i}"), r.rect));
            if r.clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        c.remove_picture(i);
    }
    extras::video_row(ui, c, sending, network, rects);
    if c.pictures.len() < info.max_pictures && c.poll.is_none() && c.video.is_none() {
        ui.horizontal(|ui| {
            let b = ui
                .add_enabled(!sending && !env.picking, egui::Button::new(if env.picking { "Choosing…" } else { "Choose pictures or video…" }))
                .on_hover_text("Pick picture or video files in a dialog. You can also drop files on this box or paste a picture (Ctrl+V). A post has up to four pictures or one video.");
            rects.push(("compose:choose".into(), b.rect));
            out.pick |= b.clicked();
            let r = ui.add_enabled(!sending, egui::TextEdit::singleline(&mut c.path).hint_text("or the path of a picture or video").desired_width(ui.available_width() - 110.0));
            rects.push(("compose:path".into(), r.rect));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let b = ui.add_enabled(!sending && !c.path.trim().is_empty(), egui::Button::new("Add file"));
            rects.push(("compose:add-picture".into(), b.rect));
            out.add_picture |= b.clicked() || (enter && !c.path.trim().is_empty());
        });
    }
    if network == Network::Mastodon {
        ui.add_enabled_ui(!sending, |ui| extras::schedule_section(ui, c, env.monday, &mut out.scheduled_list, rects));
    }
    if let Some(e) = &c.error {
        let r = ui.add(egui::Label::new(RichText::new(e).color(theme::palette().link_missing)).wrap());
        rects.push(("compose:error".into(), r.rect));
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if sending {
            ui.add(crate::spinner::Spinner::new());
            ui.label(muted("Posting…"));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let ok = !sending && c.problem(network, info).is_none();
            let send = ui.add_enabled(ok, egui::Button::new(RichText::new("Send").strong()).fill(theme::palette().accent.gamma_multiply(0.55))).on_hover_text("Ctrl+Enter. You are asked once more before it is posted.");
            rects.push(("compose:send".into(), send.rect));
            out.ask |= send.clicked();
            let cancel = ui.add_enabled(!sending, egui::Button::new("Cancel")).on_hover_text("Close without posting (Esc)");
            rects.push(("compose:cancel".into(), cancel.rect));
            out.close |= cancel.clicked();
        });
    });
}

/// A box kept from an earlier run answers a post that is only a reference: it is being loaded, or could not be loaded (Try again), and the person may turn the box into a new post.
fn answer_note(ui: &mut Ui, c: &Compose, rects: &mut Vec<(String, Rect)>, out: &mut Out) {
    let what = if c.quote.is_some() { "quoting" } else { "answering" };
    if c.answer_loading {
        let r = ui.add(egui::Label::new(muted(format!("Loading the post you are {what}…"))).wrap());
        rects.push(("compose:answer-loading".into(), r.rect));
    } else if let Some(e) = &c.answer_error {
        let r = ui.add(egui::Label::new(RichText::new(e).color(theme::palette().link_missing)).wrap());
        rects.push(("compose:answer-error".into(), r.rect));
    }
    ui.horizontal(|ui| {
        let retry = ui.add_enabled(!c.answer_loading, egui::Button::new("Try again").small());
        rects.push(("compose:answer-retry".into(), retry.rect));
        out.answer_retry |= retry.clicked();
        let new = ui.add_enabled(c.stage == Stage::Edit, egui::Button::new("Make this a new post").small()).on_hover_text("Send it without answering a post. Who may see it does not change.");
        rects.push(("compose:answer-new".into(), new.rect));
        out.answer_new |= new.clicked();
    });
    ui.add_space(4.0);
}

/// The line of a post that was kept from a send that had begun (SOC-085): it may be out already.
fn maybe_out_note(ui: &mut Ui, c: &Compose, rects: &mut Vec<(String, Rect)>) {
    if c.maybe_out {
        let r = ui.add(egui::Label::new(RichText::new("This post may be out already. Look at your feed before you send it again.").color(theme::palette().link_missing)).wrap());
        rects.push(("compose:maybe-out".into(), r.rect));
        ui.add_space(4.0);
    }
}

/// The line of a post that cannot be kept in its file (SOC-085, #1529): drawn in both steps, wrapped and selectable so the path can be copied.
fn unsaved_note(ui: &mut Ui, line: Option<&str>, rects: &mut Vec<(String, Rect)>) {
    if let Some(line) = line {
        let r = ui.add(egui::Label::new(RichText::new(line).color(theme::palette().link_missing)).wrap().selectable(true));
        rects.push(("compose:not-saved".into(), r.rect));
        ui.add_space(4.0);
    }
}

/// "Post this?": the account and who may see it, the text, Post and Cancel (SOC-055).
fn confirm(ui: &mut Ui, c: &Compose, entry: &SocialAccountEntry, info: &super::actions::InstanceInfo, unsaved: Option<&str>, rects: &mut Vec<(String, Rect)>, out: &mut Out) {
    let network = entry.account.network;
    ui.label(RichText::new("Post this?").strong().size(theme::subheading_size()).color(theme::palette().text_strong));
    let who = match network {
        Network::Mastodon => format!("@{} · {}", entry.account.handle, c.visibility.label()),
        Network::Bluesky => format!("@{} · public", entry.account.handle),
    };
    let r = ui.label(muted(who));
    rects.push(("compose:confirm-who".into(), r.rect));
    maybe_out_note(ui, c, rects);
    unsaved_note(ui, unsaved, rects);
    inset(ui, |ui| {
        if c.cw_on && network == Network::Mastodon && !c.cw.trim().is_empty() {
            ui.label(muted(format!("Content warning: {}", c.cw.trim())));
        }
        ui.add(egui::Label::new(RichText::new(short(&c.final_text(network, info), 400)).color(theme::palette().text)).wrap());
        if !c.pictures.is_empty() {
            ui.label(muted(format!("{} picture{}", c.pictures.len(), if c.pictures.len() == 1 { "" } else { "s" })));
        }
        if c.video.is_some() {
            ui.label(muted("1 video"));
        }
        if let Some(p) = c.poll.as_ref().filter(|_| network == Network::Mastodon) {
            ui.label(muted(format!("Poll: {}", p.draft().options.join(" · "))));
        }
        if !c.language.is_empty() {
            ui.label(muted(format!("Language: {}", super::language::name(&c.language))));
        }
    });
    if let Some(at) = c.scheduled_at(network) {
        let r = ui.label(RichText::new(format!("Will be sent {} (your local time), not now", super::schedule::when_text(at))).strong().color(theme::palette().text_strong));
        rects.push(("compose:confirm-schedule".into(), r.rect));
    }
    ui.add_space(6.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let post = ui.add(egui::Button::new(RichText::new("Post").strong()).fill(theme::palette().accent.gamma_multiply(0.55)));
        rects.push(("compose:confirm-post".into(), post.rect));
        out.post |= post.clicked();
        let cancel = ui.button("Cancel");
        // Enter or Space on the question presses Post, unless the person moved to Cancel
        if !cancel.has_focus() && !post.has_focus() {
            post.request_focus();
        }
        rects.push(("compose:confirm-cancel".into(), cancel.rect));
        out.back |= cancel.clicked();
    });
}

/// Take what a paste offers (MEDIA-033): pictures and videos are copied into the vault and then join the post; without a vault a file is added
/// from where it is and a picture becomes a temporary file (SOC-058).
fn paste(ctx: &egui::Context, st: &mut SocialState, c: &mut Compose, info: &super::actions::InstanceInfo) {
    use crate::media::clipboard::{claim, focus_in, submit, Claim};
    use crate::media::paste_in::{Item, Request, To};
    if c.stage != Stage::Edit || !st.intake.box_rect.is_none_or(|r| focus_in(ctx, r)) {
        return;
    }
    let to = To::Social { tab: c.tab, account: c.account.clone() };
    match claim(ctx, crate::media::clipboard_image) {
        Some(Claim::Files(files)) => {
            let is_medium = |f: &std::path::PathBuf| f.extension().and_then(|e| e.to_str()).is_some_and(|e| ["png", "jpg", "jpeg", "gif", "webp", "mp4", "mov", "webm", "mpg", "mpeg"].iter().any(|m| e.eq_ignore_ascii_case(m)));
            if c.poll.is_some() {
                c.error = Some("A poll and pictures or a video cannot be in one post. Remove the poll first.".into());
            } else if !files.iter().all(is_medium) {
                c.error = Some("A post takes JPEG, PNG, GIF or WebP pictures and MP4, QuickTime, WebM or MPEG videos: nothing was added.".into());
            } else if st.vault.is_some() {
                submit(ctx, Request { item: Item::Files(files), to });
            } else {
                c.error = c.attach_files(&files, info).err();
            }
        }
        Some(Claim::Pictures(pictures)) => {
            for picture in pictures {
                match picture {
                    Ok(img) if st.vault.is_some() => submit(ctx, Request { item: Item::Picture(img), to: to.clone() }),
                    Ok(img) => c.error = c.attach_pasted(&img, info).err(),
                    Err(e) => c.error = Some(format!("Could not paste the picture: {e}")),
                }
            }
        }
        None => {}
    }
}

/// What reaches the box besides typing (SOC-058): the dialog's answer, pictures pasted from the
/// clipboard, files dropped on the box (with a highlight while they hover over it). `rect` is where
/// the box is; the app does not import a drop the box took.
fn pictures_in(ctx: &egui::Context, st: &mut SocialState, c: &mut Compose, info: &super::actions::InstanceInfo, rect: Option<Rect>) {
    st.intake.box_rect = rect;
    if let Some(answer) = st.intake.arrived.take() {
        c.error = match answer {
            Ok(files) => c.attach_files(&files, info).err(),
            Err(e) => Some(e),
        };
    }
    let pointer = ctx.input(|i| i.pointer.latest_pos());
    let over = rect.zip(pointer).is_some_and(|(r, p)| r.contains(p));
    if c.stage != Stage::Edit {
        // while the question or the job is open nothing can be added; a drop on the box is not an import either
        if over && !pictures::dropped_now(ctx).is_empty() {
            st.intake.took_drop = true;
        }
        return;
    }
    let Some(r) = rect else { return };
    let mut dropped = std::mem::take(&mut st.intake.queued);
    if over {
        let now = pictures::dropped_now(ctx);
        if !now.is_empty() {
            st.intake.took_drop = true;
            dropped.extend(now);
        }
    }
    if !dropped.is_empty() {
        c.error = c.attach_files(&dropped, info).err();
    }
    let hovering = (over && ctx.input(|i| !i.raw.hovered_files.is_empty())) || st.intake.ext_hover.is_some_and(|p| r.contains(p));
    if hovering {
        let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("compose-drop")));
        painter.rect_filled(r, 6.0, theme::palette().accent.gamma_multiply(0.14));
        painter.rect_stroke(r, 6.0, egui::Stroke::new(2.0, theme::palette().accent), egui::StrokeKind::Inside);
        painter.text(r.center_top() + Vec2::new(0.0, 28.0), egui::Align2::CENTER_CENTER, "Drop pictures to add them", theme::body_font(), theme::palette().text_strong);
        st.rects.push(("compose:drop-highlight".into(), r));
        ctx.request_repaint();
    }
}
