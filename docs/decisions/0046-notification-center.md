# ADR-0046: The notification center: one bus, per-source rules, a device-local recent list, one delivery step

- **Status**: Accepted (2026-12-01, owner decision on #923; proposed 2026-11-27 at the owner's request on #798)
- **Date**: 2026-11-27
- **Specs**: NOTIF-001 to NOTIF-104 ([`docs/spec/notifications.md`](../spec/notifications.md)); the reminder half of OPEN-010 is decided here
- **Issues**: #798 (the notification center), #797 (Matrix: the per-room "should notify" decision), #799 (the focus timer, a source)
- **Builds on**: [ADR-0001](0001-spec-driven-development.md) (spec-driven), [ADR-0005](0005-where-state-lives.md) (where state lives), [ADR-0038](0038-main-views-as-sidebar-companions.md) (views that open as tabs)

## Context

Things happen while the owner works in a note: mail arrives, a feed has a new mention, a calendar
event is about to start, a task falls due, a timer ends. Each part of the app has its own way to say so
today, or none: a toast that vanishes, a count in a tab, nothing at all (calendar reminders are
stored and edited, CAL-013, but never ring, OPEN-010). The owner wants one place that tells what
happened and where, that does not nag, and that later can reach the operating system's own
notifications without every source learning about them.

## Decision

1. **One bus.** `ShaleApp` has one sub-state `notify: Notifier` (`src/notify/`). Every source
   calls the single entry point `Notifier::post(Incoming)`; nothing else creates a notification.
   An `Incoming` has a `Source` (an enum, one variant per source that is built), a `Place`
   (where it arrived: account, and the folder, feed, calendar, note), the sender or author, an
   optional title, a `Target` (what a click opens) and a dedup `key`. A `Source` variant is added
   in the change that posts it, so there is no variant without a poster.
2. **Dedup.** A `key` the bus has seen in the last 30 days is dropped. A reminder or a due task
   never pings twice, also across a restart (the keys are part of the recent list's file).
3. **A policy per source**, in the config under `notifications.<source>`: `enabled` and
   `min_minutes` (the least time between two pings of that source, 0 = every item). Defaults:
   calendar 0, tasks 0 (a task is posted once a day anyway), mail 15, feeds 60, timer 0.
   While a source is in its quiet time, its items are held; when the time ends, the items of one
   place become **one** notification ("5 new mails in INBOX (Work)"), a single item stays single.
   While items are held the bus asks for a repaint at the end of the quiet time, so it needs no
   polling.
4. **Focus rule.** An item whose place is showing in the active tab while the window has the
   system's focus is dropped: not pinged, not listed. The bus asks the app one question, per source
   (`showing(app, place/target) -> bool`), because only the source knows what "showing" means
   (the open folder, the open feed, the open note).
5. **Privacy.** A notification may show the source, the account, the place, the sender or author
   name, and a title at most: a mail subject (not of an encrypted mail), an event's summary, a task's
   text cut to 80 characters, the kind and author of a feed item, a chat room's name. Never a
   message body, a post's text or decrypted text, in the banner, the list, the file or any later OS
   notification. The recent list stores only these fields.
6. **Where the state lives (ADR-0005).** The settings are config (global, per source). The recent
   list is device-local session-like state, for all vaults, one file `notifications.json` in the data
   dir (versioned, written atomically, at most 200 entries and 30 days, with the read flag and the
   dedup keys). It is not in the vault, so it is never synced or committed, and losing it loses
   nothing but history. Tests use a temporary data dir.
7. **Delivery is one step.** What the bus lets through reaches the single `deliver` step, which
   (a) puts the notification into the recent list and (b) shows the in-app banner (a card in the
   bottom right corner above the toasts, about 8 seconds, a click opens the item, a cross dismisses
   it). The banner is the in-app backend. Backends of the system (freedesktop D-Bus, macOS, Windows)
   plug in later at the same step, get the same `Notification` and obey the same privacy rule (5).
   There is no trait until the second backend exists (DEV rule: no dead abstraction).
8. **The user interface.** A bell in the status bar shows the unread count; a click opens a popup of
   the recent list (newest first, unread in bold, a click opens the item and marks it read,
   "Mark all read", "Clear"). Global shortcuts open the newest unread notification, cycle to the next
   and dismiss all. A click opens through the existing actions (`OpenMail`, `OpenCalendarEvent`,
   `OpenFeedPost`, `GotoLine`, the view actions): the tab of that source when one is open, else a
   new tab. A bundle opens its place (the folder, the feed, the Tasks view, the calendar day).
9. **Settings.** A Settings tab "Notifications" lists each source with an on/off box and "at most
   every N minutes".
10. **Sources of the first step**: tasks (due today or overdue, bundled per day), calendar reminders
    (an occurrence with an alarm posts at its start minus `before`; a reminder missed while Shale was
    closed still rings when it is less than 10 minutes late), mail (new unseen messages in the
    folders the user picks, default each account's INBOX), feeds (new items of each account's
    notifications feed, also in the background every `social_check_minutes` when the source is on, and
    the waiting posts of open feeds), and the focus timer (#799, specced in its own file, `docs/spec/focus-timer.md`).
11. **Calendar reminders ring in the app.** This decides the reminder half of OPEN-010: a stored
    alarm now posts a notification through the bus. The dragging half of OPEN-010 stays open.
12. **The Matrix source comes later.** When `dev/matrix` has landed, chat is one more `Source`
    variant. Its poster first asks the Matrix code's per-room "should notify" decision (#797: room
    muted, mentions only, own message, room open and focused) and only then calls `post`; the bus
    adds its own rules (policy, dedup, focus rule) on top, and never shows message text. Nothing of
    it is specced or built in this change.

## Consequences

- A new source costs a `Source` variant, a poster, a `showing` test and a row in the settings; it
  never touches the banner, the list or a backend.
- Rate limits are per source, not global: a busy mailbox cannot hide a calendar reminder.
- The in-app banner and list work without any system support, so the feature is the same on every
  platform; system notifications are an addition, not a prerequisite.
- Mail needs no extra network use: it reads what the automatic sync (MAIL-058) brings. The feeds
  source checks each account's Notifications feed without a tab every `social_check_minutes`
  while it is on (on by default); switching it off stops that.
- Left open: sounds for notifications, "do not disturb" times (a
  later issue each: #807; system notifications #806; the Matrix source #805).

## Addendum (#807): sounds and do not disturb

Both live at the single `deliver` step, so every source gets them and an OS backend (#806) obeys the
same answers. `deliver` asks `Notifier::hushed(source)` (do not disturb is on: the manual switch, or
the time window that may cross midnight, read from the bus clock in local time, with calendar
reminders optionally breaking through) and, when not hushed, shows the banner and plays the
source's sound (`Notifier::sound_for`, the chime or an audio file through `media::chime`, never more
than one within 3 seconds). A hushed notification is still listed and unread. The focus timer has
no notification sound: it plays its own phase sounds and they are not touched by do not disturb. The
manual switch is a setting (it survives a restart), so a forgotten switch shows as the bell's mark.

## Addendum (#806): system notifications

The OS backends plug in at `deliver`, inside the `!hushed(source)` block next to the banner and the
sound, so do not disturb holds them too (NOTIF-137). A setting `notifications.system` (`off`,
`background` by default, `always`) decides: "background" is the window not having the system's
focus, the same `window_focused` the focus rule uses. The text is the privacy rule again (summary:
the source; body: place, sender, title; NOTIF-152). The system notification is silent, because
Shale's own sound is the one sound. A click brings the window forward and opens the item through
`notify_open`, the path of the banner; the thread of the service sends only the id back over a
channel and wakes the window.

*Why no trait:* the seam is one boxed function `FnMut(SystemNote)` (as the sound's `player` is), so
a test puts a recorder there; the per-system part is one `send` function chosen by `cfg`. A
further backend is a further `send`, not a further abstraction.

*Crates:* Linux talks D-Bus itself through `zbus` 5, which is in the build already through the
window toolkit's accessibility bridge (no new crate): `Notify`, the action `default`, and the
signal `ActionInvoked`. `notify-rust` (MIT or Apache-2.0, maintained, 4.19 of 2026-11) would bring
a second major version of `zbus` to Linux, so it is used only for Windows (`tauri-winrt-notification`,
which reports the click), without its D-Bus code; `scripts/cross-check.sh windows` compiles it. macOS
has no backend yet: `notify-rust`'s macOS part (`mac-notification-sys`) compiles Objective-C against
the Apple SDK, which a Linux machine does not have, so the macOS check of `cross-check.sh` could
not pass, and the real API wants an app bundle. macOS and the first run on a real Windows are #811
(NOTIF-158); until then macOS shows the banner and the list only.

*Sending off the interface thread:* one worker thread takes the notes from a channel, so a slow or
missing service never stalls a frame; a failure is logged once and the next note tries again.
