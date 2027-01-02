//! The views built into Shale, registered under the addon id `shale` (EXT-047): `shale/calendar`,
//! `shale/mail`, `shale/social` (the Feeds) and `shale/chat`, and the typed accessors of their
//! state (`View::social`, `View::feed`, `View::chat`, `View::chat_ref`, ...).

use super::{register, SourceView, ViewSource, ViewSourceDesc};
use crate::app::{ShaleApp, View};
use crate::chat::ChatRef;
use crate::forge::ForgeRef;
use crate::registry::{Key, Payload, Registry};
use crate::social::FeedRef;
use crate::vault_state::{SavedCalendar, SavedTab};
use eframe::egui::{self, Rect, Ui};

fn core(name: &str) -> Key {
    Key::core(name).expect("a built-in key is valid")
}

fn no_area(_: &mut ShaleApp, _: Rect) {}

fn source_tab(name: &str) -> SavedTab {
    SavedTab::of_source(&core(name))
}

/// The registry with the views built into Shale (the order is the one of the constants of [`ViewSource`]).
pub fn registry() -> Registry<ViewSourceDesc> {
    let mut reg = Registry::new();
    let all = [
        ViewSourceDesc {
            key: core("calendar"),
            title: |_, _| "Calendar".into(),
            draw: draw_calendar,
            area: |app, area| app.drag.add_calendar_area(area),
            saved: |app, _| {
                let c = &app.cal.main;
                Some(SavedTab { calendar: Some(SavedCalendar { mode: c.mode.name().into(), day: c.anchor, ..Default::default() }), ..source_tab(SavedTab::CALENDAR) })
            },
            vim_normal: true,
            main_keys: None,
            own_pane_keys: false,
        },
        ViewSourceDesc {
            key: core("mail"),
            title: |_, _| "Mail".into(),
            draw: draw_mail,
            area: no_area,
            saved: |app, _| Some(SavedTab { mail: app.mail.saved_place(), ..source_tab(SavedTab::MAIL) }),
            // Space and f are mail keys (MAIL-061, MAIL-110)
            vim_normal: false,
            // while an answer is waited for a space is text for it, no start of a sequence (MAIL-264)
            main_keys: Some(|app, ctx| app.mail.compose.is_none() && app.mail.kbd.answering.is_none() && !app.mail.away && !ctx.text_edit_focused()),
            own_pane_keys: true,
        },
        ViewSourceDesc {
            key: core("social"),
            title: |app, v| app.social_title(v.state.get::<FeedRef>()),
            draw: |app, ui, v| app.social_view(ui, v.state.get::<FeedRef>().cloned()),
            area: no_area,
            saved: |_, v| v.state.get::<FeedRef>().filter(|f| !f.feed.is_empty()).map(|f| SavedTab { feed: Some(f.feed_only()), ..Default::default() }),
            vim_normal: true,
            main_keys: None,
            own_pane_keys: false,
        },
        ViewSourceDesc {
            key: core("chat"),
            title: |app, v| app.chat_title(v.state.get::<ChatRef>()),
            draw: |app, ui, v| app.chat_view(ui, v.state.get::<ChatRef>().cloned()),
            area: no_area,
            saved: |_, v| v.state.get::<ChatRef>().map(|c| SavedTab { chat: Some(c.clone()), ..Default::default() }),
            vim_normal: true,
            main_keys: None,
            own_pane_keys: false,
        },
        // the issues, pull requests, commits and runs of a repository of a forge account (FRG-133); the tab is not saved (the list is asked for again), and `j`
        // and `k` are its keys, not the editor's (FRG-134)
        ViewSourceDesc {
            key: core("forge"),
            title: |_, v| crate::forge::view::title(v.state.get::<ForgeRef>()),
            draw: |app, ui, v| app.forge_view(ui, v.state.get::<ForgeRef>().cloned()),
            area: no_area,
            saved: |_, _| None,
            vim_normal: false,
            main_keys: None,
            own_pane_keys: false,
        },
    ];
    for desc in all {
        register(&mut reg, desc).expect("the built-in views do not clash");
    }
    reg
}

fn draw_calendar(app: &mut ShaleApp, ui: &mut Ui, _: &SourceView) {
    let monday = app.cfg.calendar.week_starts_monday;
    app.refresh_meeting_notes();
    let mut act = None;
    app.cal.main.set_keys_elsewhere(!app.pane_has_keys());
    let font = app.fonts.area(crate::fonts::Area::Calendar);
    crate::fonts::with_area(ui, &font, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
            act = app.cal.main.show(ui, &app.calendar, monday, true);
        });
    });
    if let Some(a) = act {
        app.calendar_action(a);
    }
}

fn draw_mail(app: &mut ShaleApp, ui: &mut Ui, _: &SourceView) {
    // the view is shown in a tab, a split pane or a window: what it reads of the vault is there before it is drawn (PERF-050)
    app.ensure_mail_vault();
    let modal_open = app.modal.is_some();
    app.mail.away = app.tree.sel.is_some() || app.search.sel.is_some();
    app.mail.kbd.elsewhere = !app.pane_has_keys();
    app.mail.kbd.badges = app.key_badges(ui);
    let font = app.fonts.area(crate::fonts::Area::Mail);
    let acts = crate::fonts::with_area(ui, &font, |ui| app.mail.show(ui, &app.cfg, &mut app.keymap, modal_open));
    for a in acts {
        app.mail_action(a);
    }
}

impl View {
    pub fn calendar() -> View {
        View::source(ViewSource::CALENDAR, Payload::none())
    }

    pub fn mail() -> View {
        View::source(ViewSource::MAIL, Payload::none())
    }

    /// Mastodon / Bluesky feeds: the feed of this tab (none: not chosen yet, the last one is shown)
    pub fn social(feed: Option<FeedRef>) -> View {
        View::source(ViewSource::SOCIAL, feed.map_or_else(Payload::none, Payload::new))
    }

    /// Matrix chat: the room of this tab (none: not chosen yet, the rooms are listed)
    pub fn chat(room: Option<ChatRef>) -> View {
        View::source(ViewSource::CHAT, room.map_or_else(Payload::none, Payload::new))
    }

    /// Forge accounts: the list of this tab (none: not chosen yet)
    pub fn forge(list: Option<ForgeRef>) -> View {
        View::source(ViewSource::FORGE, list.map_or_else(Payload::none, Payload::new))
    }

    /// A forge view, whether or not it names a list.
    pub fn is_forge(&self) -> bool {
        self.is_source(ViewSource::FORGE)
    }

    pub fn is_calendar(&self) -> bool {
        self.is_source(ViewSource::CALENDAR)
    }

    pub fn is_mail(&self) -> bool {
        self.is_source(ViewSource::MAIL)
    }

    /// A Feeds view, whether or not it names a feed.
    pub fn is_social(&self) -> bool {
        self.is_source(ViewSource::SOCIAL)
    }

    /// A chat view, whether or not it names a room.
    pub fn is_chat(&self) -> bool {
        self.is_source(ViewSource::CHAT)
    }

    /// The feed of a Feeds view that names one.
    pub fn feed(&self) -> Option<&FeedRef> {
        match self {
            View::Source(s) if s.source == ViewSource::SOCIAL => s.state.get::<FeedRef>(),
            _ => None,
        }
    }

    /// The list of a forge view that names one.
    pub fn forge_list(&self) -> Option<&ForgeRef> {
        match self {
            View::Source(s) if s.source == ViewSource::FORGE => s.state.get::<ForgeRef>(),
            _ => None,
        }
    }

    /// The room of a chat view that names one.
    pub fn chat_ref(&self) -> Option<&ChatRef> {
        match self {
            View::Source(s) if s.source == ViewSource::CHAT => s.state.get::<ChatRef>(),
            _ => None,
        }
    }
}
