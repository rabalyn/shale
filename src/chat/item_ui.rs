//! One timeline item as it is drawn: a day divider, a compact state line, or a message with its
//! sender, quoted reply, text, picture or file, reactions and thread summary (CHAT-106). Nothing
//! here changes the state: what a click asks for is collected in [`Out`] and done after the frame.

use super::media::{MediaCache, MediaState};
use super::*;
use crate::calendar::time as t;
use crate::social::feed_ui::{open_web, rich_text};
use crate::theme;
use eframe::egui::{self, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Ui, Vec2};

/// The widest a picture is drawn, and the highest.
const PIC_W: f32 = 360.0;
const PIC_H: f32 = 260.0;
/// A file this large is called "large": downloading it is the person's decision, with its size said.
pub const LARGE_FILE: u64 = 25_000_000;

/// What the drawing found out that needs the state.
#[derive(Default)]
pub struct Out {
    /// media seen for the first time (thumbnails, avatars): ask the source
    pub fetch: Vec<MediaKey>,
    /// a click on Download or Retry
    pub download: Vec<MediaKey>,
    /// a click on "Save to…": the attachment and its file in the cache
    pub save: Vec<(Attachment, std::sync::Arc<Vec<u8>>)>,
    /// a click on a thread summary: the root's event id
    pub thread: Option<String>,
    /// a click on the button of an undecryptable message (CHAT-311)
    pub help: Option<UtdHelp>,
    /// what the menu of a message or a click with Shift asked for (CHAT-414)
    pub archive: Vec<super::archive::ui::Act>,
    /// controls drawn, by name (for the UI tests)
    pub rects: Vec<(String, Rect)>,
}

pub struct Cx<'a> {
    pub account: &'a str,
    /// what this device lacks, which decides what helps with an undecryptable message
    pub trust: TrustState,
    pub media: &'a MediaCache,
    /// drawn in a thread's panel: no thread summary to open
    pub in_thread: bool,
    /// the events of the selection, which are drawn on a background
    pub selected: &'a std::collections::HashSet<String>,
    /// the message the selection starts at
    pub start: Option<&'a str>,
    /// the links of the messages that are archived, by event id (CHAT-437)
    pub links: &'a std::collections::HashMap<String, String>,
    pub out: &'a mut Out,
}

impl Cx<'_> {
    /// Where a media file is; the first time it is not here, the source is asked (after the frame).
    fn media(&mut self, key: &MediaKey) -> MediaState {
        let (state, ask) = self.media.lookup(self.account, key);
        if ask {
            self.out.fetch.push(key.clone());
        }
        state
    }
}

/// "Today", "Yesterday" or the date of a day (unix seconds of any moment of it).
pub fn day_label(ts: i64) -> String {
    let day = t::utc_to_local(ts).0;
    match t::today() - day {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => t::long_date(day),
    }
}

/// "12 Nov", and "12 Nov 2025" in another year than this one.
fn short_date(day: i64) -> String {
    let (y, m, d) = t::civil_from_days(day);
    let name = &t::MONTHS[m as usize - 1][..3];
    if y == t::civil_from_days(t::today()).0 {
        format!("{d} {name}")
    } else {
        format!("{d} {name} {y}")
    }
}

/// The time at a message (CHAT-163): the clock of today's messages, the day and the clock of the others
/// ("12 Nov, 14:05"), so that a message says its day even when its divider has scrolled away.
pub fn stamp(ts: i64) -> String {
    let (day, secs) = t::utc_to_local(ts);
    if day == t::today() {
        t::hhmm(secs)
    } else {
        format!("{}, {}", short_date(day), t::hhmm(secs))
    }
}

/// "Thu, 12 Nov 2026, 14:05": the full date and time, shown on hover (CHAT-163).
pub fn full_time(ts: i64) -> String {
    let (day, secs) = t::utc_to_local(ts);
    format!("{}, {}", t::long_date(day), t::hhmm(secs))
}

/// The last activity of a room in the list (CHAT-163): the clock today, the weekday within the last six days,
/// else the date; nothing for a room without a message (0).
pub fn activity(ts: i64) -> String {
    if ts <= 0 {
        return String::new();
    }
    let (day, secs) = t::utc_to_local(ts);
    match t::today() - day {
        0 => t::hhmm(secs),
        1..=6 => t::WEEKDAYS[t::weekday(day) as usize].to_string(),
        _ => short_date(day),
    }
}

pub fn show(ui: &mut Ui, item: &TimelineItem, cx: &mut Cx) {
    let pal = theme::palette();
    match item {
        TimelineItem::DayDivider(ts) => {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let w = (ui.available_width() - 120.0).max(0.0) / 2.0;
                let line = |ui: &mut Ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 8.0), Sense::hover());
                    ui.painter().line_segment([r.left_center(), r.right_center()], Stroke::new(1.0, pal.border));
                };
                line(ui);
                ui.label(RichText::new(day_label(*ts)).size(12.0).color(pal.muted));
                line(ui);
            });
        }
        TimelineItem::Event(e) => match &e.content {
            Content::State(text) => {
                ui.label(RichText::new(text).size(12.0).color(pal.faint));
            }
            _ => message(ui, e, cx),
        },
    }
}

/// The colour of a sender's name and avatar: the same for the same user.
fn hue(user: &str) -> Color32 {
    let h = crate::social::images::fnv(user) % 360;
    egui::ecolor::Hsva::new(h as f32 / 360.0, 0.45, 0.62, 1.0).into()
}

fn avatar(ui: &mut Ui, cx: &mut Cx, s: &Sender) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
    let tex = s.avatar.as_ref().and_then(|k| match cx.media(k) {
        MediaState::Ready => cx.media.texture(ui.ctx(), cx.account, k),
        _ => None,
    });
    match tex {
        Some(t) => egui::Image::from_texture(egui::load::SizedTexture::from_handle(&t)).fit_to_exact_size(rect.size()).corner_radius(CornerRadius::same(15)).paint_at(ui, rect),
        None => {
            ui.painter().circle_filled(rect.center(), 15.0, hue(&s.user_id));
            let initial = s.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, initial, crate::fonts::font(14.0), Color32::WHITE);
        }
    }
}

fn message(ui: &mut Ui, e: &EventItem, cx: &mut Cx) {
    let pal = theme::palette();
    let top = ui.cursor().min.y;
    let selected = cx.selected.contains(&e.event_id) || cx.start == Some(e.event_id.as_str());
    // anywhere on the message, also on its text and its buttons: a Shift-click selects, a right click opens its menu
    let row = ui.scope(|ui| {
        egui::Frame::new().fill(if selected { pal.highlight_bg } else { Color32::TRANSPARENT }).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::symmetric(2, 1)).show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_top(|ui| {
                avatar(ui, cx, &e.sender);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&e.sender.name).strong().color(if e.own { pal.accent } else { hue(&e.sender.user_id) }));
                        ui.label(RichText::new(stamp(e.ts)).size(11.5).color(pal.faint)).on_hover_text(full_time(e.ts));
                        // a message that cannot be vouched for says so (SEC-052)
                        if let (Some(badge), Some(why)) = (e.shield.badge(), e.shield.words()) {
                            let r =
                                egui::Frame::new().fill(pal.warn_bg).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(5, 0)).show(ui, |ui| ui.label(RichText::new(format!("⚠ {badge}")).size(11.0).color(pal.warn)));
                            cx.out.rects.push((format!("shield:{}", e.event_id), r.response.rect));
                            r.response.on_hover_text(why);
                        }
                    });
                    if let Some(r) = &e.in_reply_to {
                        reply_quote(ui, r);
                    }
                    body(ui, e, cx);
                    if !e.reactions.is_empty() {
                        ui.horizontal_wrapped(|ui| {
                            for r in &e.reactions {
                                let text = RichText::new(format!("{} {}", r.key, r.senders.len())).size(12.5);
                                let chip = egui::Frame::new().fill(if r.own { pal.highlight_bg } else { pal.faint_bg }).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| ui.label(text));
                                let chip = chip.response.on_hover_text(r.senders.join(", "));
                                cx.out.rects.push((format!("reaction:{}:{}", e.event_id, r.key), chip.rect));
                            }
                        });
                    }
                    if let (Some(th), false) = (&e.thread, cx.in_thread) {
                        let n = th.reply_count;
                        let label = format!("{n} {} · {}: {}", if n == 1 { "reply" } else { "replies" }, th.latest_sender, th.latest_preview);
                        let r = ui.add(egui::Button::new(RichText::new(label).size(12.5).color(pal.link)).frame(false));
                        let r = crate::clickable::pointer(r);
                        cx.out.rects.push((format!("thread:{}", e.event_id), r.rect));
                        if r.clicked() {
                            cx.out.thread = Some(e.event_id.clone());
                        }
                    }
                });
            });
        });
    });
    let resp = row.response;
    if resp.container_clicked() && ui.input(|i| i.modifiers.shift) && !cx.in_thread {
        cx.out.archive.push(super::archive::ui::Act::Extend(e.event_id.clone()));
    }
    let (start, in_thread, selected) = (cx.start, cx.in_thread, cx.selected);
    resp.container_context_menu(|ui| super::archive::ui::message_menu(ui, e, in_thread, &super::archive::ui::MenuCx { start, selected, links: cx.links }, &mut cx.out.archive, &mut cx.out.rects));
    cx.out.rects.push((format!("item:{}", e.event_id), Rect::from_min_max(egui::pos2(ui.min_rect().left(), top), egui::pos2(ui.min_rect().right(), ui.cursor().min.y))));
}

fn reply_quote(ui: &mut Ui, r: &ReplyTo) {
    let pal = theme::palette();
    let text = match &r.preview {
        Some(p) => format!("{}: {}", r.sender, crate::social::feed_ui::short(p, 120)),
        None => format!("{}: (message not available)", r.sender),
    };
    egui::Frame::new().inner_margin(egui::Margin { left: 8, right: 0, top: 0, bottom: 0 }).show(ui, |ui| {
        let bar = ui.cursor().min;
        ui.add(egui::Label::new(RichText::new(format!("↩ {text}")).size(12.5).color(pal.muted)).wrap());
        let h = ui.min_rect().max.y - bar.y;
        ui.painter().line_segment([egui::pos2(bar.x - 4.0, bar.y), egui::pos2(bar.x - 4.0, bar.y + h)], Stroke::new(2.0, pal.border));
    });
}

fn body(ui: &mut Ui, e: &EventItem, cx: &mut Cx) {
    let pal = theme::palette();
    match &e.content {
        Content::Redacted => {
            ui.label(RichText::new("Message deleted").italics().color(pal.faint));
        }
        Content::Undecryptable(reason) => {
            ui.add(egui::Label::new(RichText::new(reason.text()).italics().color(pal.warn)).wrap());
            if let Some(help) = reason.help(cx.trust) {
                let label = match help {
                    UtdHelp::RecoveryKey => "Enter recovery key…",
                    UtdHelp::Verify => "Verify this device…",
                };
                let r = ui.small_button(label);
                cx.out.rects.push((format!("utd-help:{}", e.event_id), r.rect));
                if r.clicked() {
                    cx.out.help = Some(help);
                }
            }
        }
        Content::State(text) => {
            ui.label(RichText::new(text).color(pal.faint));
        }
        Content::Message(m) => {
            match (&m.attachment, m.kind) {
                (Some(a), MsgKind::Image) => {
                    picture(ui, cx, a);
                    if m.body != a.name && !m.body.is_empty() {
                        text(ui, m, pal.text);
                    }
                    file_controls(ui, cx, a, &e.event_id);
                }
                (Some(a), _) => {
                    ui.label(RichText::new(format!("📄 {}", a.name)).color(pal.text_strong));
                    file_controls(ui, cx, a, &e.event_id);
                }
                (None, MsgKind::Emote) => {
                    ui.add(egui::Label::new(RichText::new(format!("* {} {}", e.sender.name, m.body)).italics().color(pal.text)).wrap());
                }
                (None, MsgKind::Notice) => text(ui, m, pal.muted),
                (None, _) => text(ui, m, pal.text),
            }
            if m.edited {
                ui.label(RichText::new("(edited)").size(11.5).color(pal.faint));
            }
        }
    }
}

/// The text of a message: its formatted HTML as Markdown, as in the feeds, else the plain text.
fn text(ui: &mut Ui, m: &Message, color: Color32) {
    let md = match &m.formatted {
        Some(html) => crate::social::markup::html_to_markdown(html),
        None => m.body.clone(),
    };
    if let Some(url) = rich_text(ui, &md, 14.0, color) {
        open_web(&url);
    }
}

/// A picture: the thumbnail (or the picture itself) once it is here; a spinner while it comes; the reason when it did not.
fn picture(ui: &mut Ui, cx: &mut Cx, a: &Attachment) {
    let pal = theme::palette();
    let key = a.thumbnail.clone().unwrap_or_else(|| a.source.clone());
    let (w, h) = if a.width > 0 && a.height > 0 { (a.width as f32, a.height as f32) } else { (PIC_W, PIC_H * 0.6) };
    // (also no wider than the column it is in: a narrow window or a thread beside the room, CHAT-162)
    let scale = (PIC_W / w).min(PIC_H / h).min(ui.available_width().max(40.0) / w).min(1.0);
    let size = Vec2::new(w * scale, h * scale);
    match cx.media(&key) {
        MediaState::Ready => match cx.media.texture(ui.ctx(), cx.account, &key) {
            Some(tex) => {
                let r = ui.add(egui::Image::from_texture(egui::load::SizedTexture::from_handle(&tex)).fit_to_exact_size(size).corner_radius(CornerRadius::same(6)));
                cx.out.rects.push((format!("picture:{}", a.source.0), r.rect));
            }
            None => drop(placeholder(ui, Vec2::new(size.x, size.y.min(60.0)), |ui| drop(ui.label(RichText::new(format!("{} is not a picture", a.name)).color(pal.muted))))),
        },
        MediaState::Loading => {
            let r = placeholder(ui, size, |ui| drop(ui.add(egui::Spinner::new())));
            cx.out.rects.push((format!("picture-loading:{}", a.source.0), r));
        }
        MediaState::Failed(why) => {
            let r = placeholder(ui, Vec2::new(size.x, size.y.min(90.0)), |ui| {
                ui.add(egui::Label::new(RichText::new(format!("Could not load {}: {why}", a.name)).color(pal.link_missing)).wrap());
                if crate::clickable::pointer(ui.button("Retry")).clicked() {
                    cx.out.download.push(key.clone());
                }
            });
            cx.out.rects.push((format!("picture-failed:{}", a.source.0), r));
        }
    }
}

fn placeholder(ui: &mut Ui, size: Vec2, inner: impl FnOnce(&mut Ui)) -> Rect {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(6), theme::palette().faint_bg);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(8.0)), |ui| ui.centered_and_justified(inner));
    rect
}

/// Size and the way to get the file: Download (the file is asked for only now), then "Save to…".
fn file_controls(ui: &mut Ui, cx: &mut Cx, a: &Attachment, event_id: &str) {
    let pal = theme::palette();
    let large = a.size >= LARGE_FILE;
    let size = crate::media::download::size_text(a.size);
    ui.horizontal(|ui| {
        ui.label(RichText::new(if large { format!("Large file, {size}") } else { size }).size(12.0).color(if large { pal.warn } else { pal.muted }));
        match cx.media.peek(cx.account, &a.source) {
            Some(MediaState::Ready) => {
                let r = crate::clickable::pointer(ui.small_button("Save to…"));
                cx.out.rects.push((format!("save:{event_id}"), r.rect));
                if let (true, Some(bytes)) = (r.clicked(), cx.media.bytes(cx.account, &a.source)) {
                    cx.out.save.push((a.clone(), bytes));
                }
            }
            Some(MediaState::Loading) => {
                ui.add(egui::Spinner::new().size(12.0));
                ui.label(RichText::new("Downloading…").size(12.0).color(pal.muted));
            }
            Some(MediaState::Failed(why)) => {
                ui.label(RichText::new(format!("Download failed: {why}")).size(12.0).color(pal.link_missing));
                let r = crate::clickable::pointer(ui.small_button("Retry"));
                cx.out.rects.push((format!("download:{event_id}"), r.rect));
                if r.clicked() {
                    cx.out.download.push(a.source.clone());
                }
            }
            None => {
                let r = crate::clickable::pointer(ui.small_button("Download"));
                cx.out.rects.push((format!("download:{event_id}"), r.rect));
                if r.clicked() {
                    cx.out.download.push(a.source.clone());
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-106
    #[test]
    fn a_day_is_today_yesterday_or_a_date_and_the_time_is_the_local_clock() {
        let now = t::now();
        assert_eq!(day_label(now), "Today");
        assert_eq!(day_label(now - 86_400), "Yesterday");
        let old = day_label(now - 10 * 86_400);
        assert!(!old.is_empty() && old != "Today" && old != "Yesterday", "{old}");
        let c = stamp(now);
        assert_eq!((c.len(), c.as_bytes()[2]), (5, b':'), "{c}");
        assert_eq!(hue("@a:x"), hue("@a:x"));
        assert_ne!(hue("@a:x"), hue("@b:x"));
    }

    // spec: CHAT-163
    #[test]
    fn chat_163_a_message_says_its_day_and_the_hover_and_the_room_list_say_the_date() {
        // a fixed moment: Thursday 12 Nov 2026, 14:05 local time
        let at = |days_ago: i64| t::local_to_utc(t::days_from_civil(2026, 11, 12) - days_ago, 14 * 3600 + 5 * 60);
        let _clock = t::pin_now(at(0) + 3600);
        assert_eq!(stamp(at(0)), "14:05", "today: the clock only");
        assert_eq!(stamp(at(1)), "11 Nov, 14:05");
        assert_eq!(stamp(at(400)), "8 Oct 2025, 14:05", "another year: with the year");
        assert_eq!(full_time(at(0)), "Thu, 12 Nov 2026, 14:05");
        assert_eq!(full_time(at(3)), "Mon, 9 Nov 2026, 14:05");
        assert_eq!((activity(at(0)), activity(at(1)), activity(at(6))), ("14:05".to_string(), "Wed".to_string(), "Fri".to_string()));
        assert_eq!((activity(at(7)), activity(at(20)), activity(at(400))), ("5 Nov".to_string(), "23 Oct".to_string(), "8 Oct 2025".to_string()));
        assert_eq!((activity(0), activity(at(-2))), (String::new(), "14 Nov".to_string()), "no message: nothing; a time ahead: the date");
    }
}
