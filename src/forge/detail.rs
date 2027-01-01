//! The detail pane of a forge tab (FRG-135, FRG-136, FRG-137): the title, the state, the labels, the people, one chip per CI check, the body through Shale's
//! Markdown after it was made inert ([`text`]), the comments in pages and the buttons. Links of a body and of a check open only through `opener::check_url`.
//! What writes to the forge (the comment box, close, reopen, labels, reactions) is the composer's (FRG-180), drawn here for an account that may write only.

use super::ci::{is_live, DetailRow, ShaKey};
use super::list::{ci_chip, label_chips, state_text};
use super::state::{DetailData, ForgeState};
use super::text::{self, ago};
use super::view::Ask;
use super::*;
use crate::theme;
use eframe::egui::{self, RichText, Sense, Ui, Vec2};

/// Opens an address a forge gave: only what `check_url` lets through becomes an ask; why a refused one was refused is said in a toast.
pub fn open_checked(st: &mut ForgeState, asks: &mut Vec<Ask>, url: &str) {
    match crate::opener::check_url(url) {
        Ok(checked) => asks.push(Ask::OpenUrl(checked)),
        Err(why) => st.messages.push(why),
    }
}

/// `[label](address)` for a link of a note: the label's brackets are escaped and the address cannot end the link early.
pub fn markdown_link(label: &str, url: &str) -> String {
    let label = text::line(label).replace('\\', "\\\\").replace('[', "\\[").replace(']', "\\]");
    format!("[{label}]({})", url.replace(')', "%29").replace('(', "%28"))
}

/// What a link to the item is called: `repo#12 Title`, or `repo@abc1234 Title` for a commit.
fn link_label(r: &ForgeRef, d: &Detail) -> String {
    match r.kind {
        ItemKind::Commit => format!("{}@{} {}", r.repo, d.item.id.chars().take(7).collect::<String>(), d.item.title),
        ItemKind::Run => format!("{} {}", r.repo, d.item.title),
        _ => format!("{}#{} {}", r.repo, d.item.id, d.item.title),
    }
}

/// Draws the detail of `key` in the space of `ui`.
pub fn show(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, asks: &mut Vec<Ask>) {
    st.want_detail(key);
    let data = st.details.get(key).cloned();
    let pal = theme::palette();
    egui::ScrollArea::vertical().id_salt(("forge-detail", key.r.account.as_str(), key.r.repo.as_str(), key.r.kind)).auto_shrink([false, false]).show(ui, |ui| {
        let Some(data) = data else {
            let cmd = ForgeCommand::Item(key.clone());
            match st.failure_line(&cmd) {
                // (asking again would get the same answer: the way on is the browser, when a list has said where)
                Some(line) if st.answered_too_big(&cmd) => {
                    ui.label(RichText::new(line).color(pal.link_missing));
                    if let Some(url) = st.listed_url(key).and_then(|url| crate::opener::check_url(&url).ok()) {
                        let open = ui.button(crate::i18n::tr("forge-open-browser"));
                        st.rects.push(("forge:open-browser".into(), open.rect));
                        if open.clicked() {
                            asks.push(Ask::OpenUrl(url));
                        }
                    }
                }
                Some(line) => {
                    ui.label(RichText::new(line).color(pal.link_missing));
                    let retry = ui.button(crate::i18n::tr("forge-retry"));
                    st.rects.push(("forge:retry".into(), retry.rect));
                    if retry.clicked() {
                        st.refresh_item(key);
                    }
                }
                None => {
                    ui.label(RichText::new(crate::i18n::tr("forge-loading")).color(pal.muted));
                }
            }
            return;
        };
        // the open item (title, what it is, body, comments) is one thing that Select all and the menu are about (TXT-003)
        let region = egui::Id::unique(("item-text", st.place.pane, key.r.account.as_str(), key.r.repo.as_str(), key.id.as_str()));
        crate::text_select::region(ui, region, |ui| item(ui, st, key, &data, asks));
        super::composer::comment_box(ui, st, key);
    });
}

fn item(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, data: &DetailData, asks: &mut Vec<Ask>) {
    header(ui, st, key, data);
    checks(ui, st, key, data, asks);
    buttons(ui, st, key, data, asks);
    super::composer::item_actions(ui, st, key, data);
    super::composer::reactions_row(ui, st, key, None, &data.detail.reactions);
    ui.separator();
    if key.r.kind == ItemKind::Commit && !data.detail.message.is_empty() {
        crate::text_select::label(ui, egui::Label::new(RichText::new(text::multiline(&data.detail.message)).monospace()).wrap());
    } else if let Some(url) = text::draw_body(ui, &data.detail.body, data.detail.body_truncated) {
        open_checked(st, asks, &url);
    }
    comments(ui, st, key, data, asks);
    st.rects.push(("forge:detail-content".into(), ui.min_rect()));
}

fn header(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, data: &DetailData) {
    let pal = theme::palette();
    let d = &data.detail;
    crate::text_select::label(ui, egui::Label::new(RichText::new(&d.item.title).strong().heading().color(pal.text_strong)).wrap());
    ui.horizontal_wrapped(|ui| {
        if matches!(key.r.kind, ItemKind::Issue | ItemKind::Pull) {
            crate::text_select::label(ui, egui::Label::new(RichText::new(state_text(d.item.state)).strong()));
        }
        let name = match key.r.kind {
            ItemKind::Commit => format!("{}@{}", key.r.repo, d.item.id.chars().take(7).collect::<String>()),
            ItemKind::Run => format!("{} · {}", key.r.repo, d.item.id),
            _ => format!("{}#{}", key.r.repo, d.item.id),
        };
        crate::text_select::label(ui, egui::Label::new(RichText::new(name).color(pal.muted)));
        if data.fetched > 0 {
            let age = ago(st.now, data.fetched);
            crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr_args("forge-updated", &[("age", age.as_str())])).color(pal.muted)));
        }
        if data.stale {
            crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr("forge-stale")).color(pal.warn)));
        }
    });
    let opened = ago(st.now, d.created);
    if key.r.kind == ItemKind::Run {
        // (a run: what started it, the branch, how long it took, and when it started)
        let duration = d.item.duration_s.map(|secs| format!(" · {}", super::ci::duration_words(secs))).unwrap_or_default();
        let line = crate::i18n::tr_args("forge-run-line", &[("event", d.item.author.as_str()), ("branch", d.item.head.as_str()), ("duration", duration.as_str()), ("age", opened.as_str())]);
        crate::text_select::label(ui, egui::Label::new(RichText::new(line).color(pal.muted)));
    } else {
        crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr_args("forge-opened-by", &[("author", d.item.author.as_str()), ("age", opened.as_str())])).color(pal.muted)));
    }
    if let Some(files) = d.files {
        crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr_count("forge-commit-files", files as usize)).color(pal.muted)));
    }
    if !d.item.labels.is_empty() {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 22.0), Sense::hover());
        label_chips(ui, rect, &d.item.labels);
    }
    if !d.item.assignees.is_empty() {
        crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr_args("forge-assigned", &[("names", d.item.assignees.join(", ").as_str())]))));
    }
    if !d.milestone.is_empty() {
        crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr_args("forge-milestone", &[("name", d.milestone.as_str())]))));
    }
    if !d.item.head.is_empty() && key.r.kind == ItemKind::Pull {
        crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr_args("forge-branch", &[("name", d.item.head.as_str())])).monospace()));
    }
}

/// The commit whose checks the detail of `key` shows: a pull request's head, a commit itself; none for an issue, a run (it has its jobs) and a pull request without a head.
fn detail_sha(key: &ItemKey, d: &Detail) -> Option<ShaKey> {
    let sha = match key.r.kind {
        ItemKind::Pull => d.item.sha.as_str(),
        ItemKind::Commit => key.id.as_str(),
        ItemKind::Issue | ItemKind::Run => "",
    };
    (!sha.is_empty()).then(|| ShaKey::new(&key.r.account, &key.r.repo, sha))
}

/// The CI row: one chip per check, with its words, linking to the run (FRG-135). The checks of a pull request or a commit are asked for once when it is shown (FRG-236): while
/// they are on the way the row says so, and when the request failed it says the state is not known, with Try again; it never says passed for what it does not know. A run has its
/// jobs in the detail. A run or a commit that is going on is asked for again every 10 s while it is drawn (FRG-232).
fn checks(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, data: &DetailData, asks: &mut Vec<Ask>) {
    let d = &data.detail;
    if key.r.kind == ItemKind::Run && (is_live(d.item.ci) || d.checks.iter().any(|c| is_live(c.ci))) {
        st.note_poll(ForgeCommand::Item(key.clone()));
    }
    let sha = detail_sha(key, d).filter(|_| d.checks.is_empty());
    let row = sha.as_ref().map(|k| {
        st.want_checks(k);
        st.checks_row(k)
    });
    let shown: Vec<Check> = match &row {
        Some(DetailRow::Checks { state, checks }) if checks.is_empty() && *state != Ci::None => vec![Check { name: crate::i18n::tr("forge-ci-overall"), ci: *state, url: d.item.url.clone(), job: String::new() }],
        Some(DetailRow::Checks { checks, .. }) => checks.clone(),
        Some(DetailRow::Loading | DetailRow::NotKnown) => Vec::new(),
        None if d.checks.is_empty() && d.item.ci != Ci::None => vec![Check { name: crate::i18n::tr("forge-ci-overall"), ci: d.item.ci, url: d.item.url.clone(), job: String::new() }],
        None => d.checks.clone(),
    };
    let pal = theme::palette();
    match (&row, &sha) {
        (Some(DetailRow::Loading), _) => {
            crate::text_select::label(ui, egui::Label::new(RichText::new(format!("{} {}", crate::i18n::tr("forge-ci"), crate::i18n::tr("forge-ci-loading"))).color(pal.muted)));
        }
        (Some(DetailRow::NotKnown), Some(k)) => {
            ui.horizontal(|ui| {
                crate::text_select::label(ui, egui::Label::new(RichText::new(format!("{} {}", crate::i18n::tr("forge-ci"), crate::i18n::tr("forge-ci-not-known"))).color(pal.warn)));
                let retry = ui.small_button(crate::i18n::tr("forge-retry"));
                st.rects.push(("forge:ci-retry".into(), retry.rect));
                if retry.clicked() {
                    st.retry_checks(k);
                }
            });
        }
        (Some(DetailRow::Checks { state: Ci::None, checks }), _) if checks.is_empty() => {
            crate::text_select::label(ui, egui::Label::new(RichText::new(format!("{} {}", crate::i18n::tr("forge-ci"), crate::i18n::tr("forge-ci-hover-none"))).color(pal.muted)));
        }
        _ => {}
    }
    if shown.is_empty() {
        return;
    }
    let count = shown.len();
    ui.horizontal_wrapped(|ui| {
        crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr("forge-ci")).strong()));
        for c in &shown {
            let Some((words, fg, _)) = ci_chip(c.ci) else { continue };
            let text = RichText::new(format!("{} · {words}", c.name)).color(fg);
            if c.url.is_empty() {
                crate::text_select::label(ui, egui::Label::new(text));
            } else if crate::clickable::pointer(ui.add(egui::Button::new(text).small())).on_hover_text(c.url.as_str()).clicked() {
                open_checked(st, asks, &c.url);
            }
            // (a failed job whose id is known: the button that asks for the end of its log, FRG-234; the chip above still opens the job in the browser)
            super::job_log::button(ui, st, key, c);
        }
    });
    super::job_log::show(ui, st, key);
    more_rows(ui, st, key, sha.as_ref(), data, count);
}

/// The line after the jobs of a run or the checks of a commit that have more pages (FRG-237): scrolling to it, or a click, asks for the next one.
fn more_rows(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, sha: Option<&ShaKey>, data: &DetailData, rows: usize) {
    let rest = match sha {
        Some(k) => st.checks_rest(k),
        None => data.jobs.rest(),
    };
    let (rect, ask) = crate::link_pages::rest_line(ui, &mut st.more, rest, rows);
    if let Some(rect) = rect {
        st.rects.push(("forge:more-checks".into(), rect));
    }
    if ask {
        match sha {
            Some(k) => st.more_checks(k),
            None => st.more_jobs(key),
        }
    }
}

fn buttons(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, data: &DetailData, asks: &mut Vec<Ask>) {
    let url = data.detail.item.url.clone();
    let checked = crate::opener::check_url(&url);
    ui.horizontal_wrapped(|ui| {
        let open = ui.add_enabled(checked.is_ok(), egui::Button::new(crate::i18n::tr("forge-open-browser")));
        st.rects.push(("forge:open-browser".into(), open.rect));
        let copy = ui.add_enabled(checked.is_ok(), egui::Button::new(crate::i18n::tr("forge-copy-link")));
        st.rects.push(("forge:copy-link".into(), copy.rect));
        let md = ui.add_enabled(checked.is_ok(), egui::Button::new(crate::i18n::tr("forge-copy-md-link")));
        st.rects.push(("forge:copy-md-link".into(), md.rect));
        follow_button(ui, st, key, asks);
        if let Ok(u) = &checked {
            if open.clicked() {
                asks.push(Ask::OpenUrl(u.clone()));
            }
            if copy.clicked() {
                ui.ctx().copy_text(u.clone());
            }
            if md.clicked() {
                ui.ctx().copy_text(markdown_link(&link_label(&key.r, &data.detail), u));
            }
        }
    });
}

/// The Follow button (FRG-203): a click, and only a click, makes the note of the item. It says "Open the note" when the vault holds the note, is off while the request is on its
/// way and when no vault is open (with the reason), and its hover text says when the note will not be kept up to date because the repository is not in the account's list.
fn follow_button(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, asks: &mut Vec<Ask>) {
    use super::follow::Look;
    if !matches!(key.r.kind, ItemKind::Issue | ItemKind::Pull) {
        return;
    }
    let account = st.account(&key.r.account);
    let (bang, listed) = account.map_or((false, false), |a| (a.entry.kind == Kind::Gitlab, a.entry.repos.iter().any(|r| r == &key.r.repo)));
    let look = st.follow.look(key, bang, listed);
    let (label, hover, enabled) = match &look {
        Look::Follow { kept_up_to_date: true } => (crate::i18n::tr("forge-follow"), crate::i18n::tr("forge-follow-hover"), true),
        Look::Follow { kept_up_to_date: false } => (crate::i18n::tr("forge-follow"), crate::i18n::tr("forge-follow-hover-unlisted"), true),
        Look::Busy => (crate::i18n::tr("forge-following"), crate::i18n::tr("forge-following-hover"), false),
        Look::Handed => (crate::i18n::tr("forge-follow-handed"), crate::i18n::tr("forge-follow-handed-hover"), false),
        Look::Open(_) => (crate::i18n::tr("forge-open-note"), crate::i18n::tr("forge-open-note-hover"), true),
        Look::NoVault => (crate::i18n::tr("forge-follow"), crate::i18n::tr("forge-follow-no-vault"), false),
    };
    let button = ui.add_enabled(enabled, egui::Button::new(label)).on_hover_text(hover.as_str()).on_disabled_hover_text(hover.as_str());
    st.rects.push(("forge:follow".into(), button.rect));
    if !button.clicked() {
        return;
    }
    match look {
        Look::Open(path) => asks.push(Ask::OpenNote(path)),
        Look::Follow { .. } => {
            if let Some(cmd) = st.follow.click(key, bang) {
                st.send_cmd(cmd);
            }
        }
        Look::Busy | Look::Handed | Look::NoVault => {}
    }
}

/// The comment timeline: the comments that arrived, then the button for the next page (FRG-136).
fn comments(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, data: &DetailData, asks: &mut Vec<Ask>) {
    // (a run has no comments; its further pages are of its jobs)
    if key.r.kind == ItemKind::Run {
        return;
    }
    // the comments this window posted that no page has brought yet are drawn after the others, once each (FRG-185)
    let posted = st.posted_of(key, &data.comments);
    if data.comments.is_empty() && data.next_page.is_none() && posted.is_empty() {
        return;
    }
    ui.add_space(6.0);
    crate::text_select::label(ui, egui::Label::new(RichText::new(crate::i18n::tr_count("forge-comments-title", data.detail.item.comments as usize)).strong()));
    for c in data.comments.iter().chain(posted.iter()) {
        one_comment(ui, st, key, c, asks);
    }
    if data.next_page.is_some() {
        let label = if data.more_asked { crate::i18n::tr("forge-loading") } else { crate::i18n::tr("forge-more-comments") };
        let more = ui.add_enabled(!data.more_asked, egui::Button::new(label));
        st.rects.push(("forge:more-comments".into(), more.rect));
        if more.clicked() {
            st.more_comments(key);
        }
    }
}

fn one_comment(ui: &mut Ui, st: &mut ForgeState, key: &ItemKey, c: &Comment, asks: &mut Vec<Ask>) {
    let pal = theme::palette();
    ui.separator();
    let when = ago(st.now, c.created);
    crate::text_select::label(ui, egui::Label::new(RichText::new(format!("{} · {when}", c.author)).color(pal.muted)));
    if let Some(url) = text::draw_body(ui, &c.body, c.body_truncated) {
        open_checked(st, asks, &url);
    }
    super::composer::reactions_row(ui, st, key, Some(&c.id), &c.reactions);
}
