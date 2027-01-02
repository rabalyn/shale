---
features:
  - "Notifications"
created: 2026-11-27T14:22:19+01:00
---
![[notifications.webp]]

The **bell** at the right of the status bar tells you what happened while you were working, in one
place. Back to [[Start here]]; every key is in [[Settings reference]] (`notifications`).

# What a notification says

A notification says **where** something happened: the source (**Tasks due**, **Calendar reminders**, **Feeds**, **New mail**, **Chat messages**, **Focus timer**), the account, the
note, folder or feed, and a title at most (a task's text, cut to 80 characters). It never says what a
message says, and Shale never writes a message's text, a post's text or decrypted text into the list.

# The banner, the bell and the list

![[notification-banner.webp]]

- A new notification shows a **banner** in the bottom right corner for 8 seconds (the time is the setting "How long messages stay",
  and the pointer on it holds it). Click it to open the item
  (it is marked read); the **×** dismisses the banner and leaves the notification in the list.
- The **bell** shows how many notifications are unread. Click it for the list of the recent ones: newest
  first, unread in bold. Click one to open its item. **Mark all read** reads all of them, **Clear** empties
  the list. While the list is open no banner or message covers it; what arrives then is in the list.
- The list opens right above the bell. Drag its top edge, its free side or the corner between them to make it
  larger or smaller; a double click on that corner gives the usual size. The size is kept on this computer
  (also in Settings → Notifications, **Size of the bell's window**).
- By keyboard: `Ctrl+Shift+H` opens the list with the keyboard in it. **Up** and **Down** choose an entry,
  **Enter** opens it, **Shift** with an arrow changes the size, **Shift+Home** gives the usual size, **Esc**
  closes the list.
- The list belongs to this computer, not to a vault: it holds the last 200 notifications of the last 30
  days, for all vaults. Losing it loses nothing but history.
- An item opens in the open tab of its view when there is one, else in a new tab. A task opens its note at its
  line; several tasks open the task list ([[Tasks]]). A calendar reminder opens the Calendar with that occurrence of the event ([[Calendar]]). A feed notification opens that post in a Feeds tab (the feed when the post is gone), several new posts open their feed in the tab that shows it ([[Feeds]]). A mail opens that message in the [[Mail]] view; several mails of one folder open the folder. A chat message opens its room scrolled to the message ([[Chat]]).

# Messages

Shale answers what you do with a short message in the bottom right corner: a note captured, moved or restored, a
file exported, something that did not work. It stays for 8 seconds; "How long messages stay" in Settings →
Notifications sets 2 to 60 seconds or "until I close them". The pointer on a message holds it, **×** closes it.

A message said again while it still shows is shown once, with a count ("×3").

A message that names a note, a file or a setting can be clicked: the whole message, or the underlined names in it
(Ctrl+click opens in a new tab). "Moved to trash" offers **Restore**. A note that was renamed meanwhile still opens;
one that is gone says so, and nothing is made.

The bell's window lists the messages under **Messages**, newest first, with their time; the text can be selected and
copied, and the links work there too. The list holds the last 200 and is gone when Shale closes: it is never written
to disk, and it adds nothing to the unread number.

# Keys

| Keys | What it does |
|---|---|
| (no key, set one in Settings → Keybindings) | open the newest unread notification |
| `Ctrl+Shift+H` | open the list of the bell, or close it |
| `Ctrl+Shift+X` | open the next unread one, from the newest to older ones and round again |
| `Ctrl+Shift+R` | dismiss all: the banners go and every notification is read |
| `Ctrl+Shift+A` | switch do not disturb on or off |

They can be changed in Settings → Keybindings ([[Keyboard shortcuts]]).

# Sounds

A source can play a sound with each notification that is shown: Settings → Notifications → **Sounds** has a row
for tasks, calendar reminders, feeds, mail and chat with **No sound**, **Chime** or **Audio file** (Browse…, the same
formats as the [[Focus timer]]), a volume and **Play** to hear it. Only calendar reminders chime by default. A
bundle ("5 new mails") is one sound, and a notification that is dropped (the source is off, you have seen it
before, you are looking at it) makes none. Never more than one sound plays within 3 seconds. The focus timer has
no sound here: it plays its own, set in its settings.

# System notifications

Besides the banner, a notification can also show in the notification service of your system, so that you see it
while another program is in front. Settings → Notifications → **System notifications** chooses: **Off**, **When
Shale is in the background** (the default: only while Shale's window does not have the focus, so you are not told
twice), or **Always**. It shows the source ("New mail"), the place and, below it, the sender and the title,
never what a message says. It makes no sound of its own (the source's sound, if any, is the one), and **Do not
disturb** holds it too. A click on it brings Shale forward and opens the item, like a click on the banner.

- **Linux**: the freedesktop notification service of your desktop (GNOME, KDE, dunst, mako, ...). A click is
  reported by the service; some of them only show the notification and do not report it. Without a service Shale
  writes one line to its log and keeps showing the banner.
- **Windows**: a toast. For now it carries the identity of Windows PowerShell and not Shale's icon, until Shale's
  installer registers its own. Not yet tried on a real system.
- **macOS**: not yet. Notifications show in Shale (the banner and the bell) only; Shale writes one line to its log.

If a click or a notification does not work on Windows, or you want it on macOS, see #811.

# Do not disturb

Tick **Do not disturb** at the top of the bell's list, press `Ctrl+Shift+A`, or set times in Settings →
Notifications → **Do not disturb** (for example every day from 22:00 to 07:00, local time; a window may cross midnight).
While it is on, new notifications are only **listed** in the bell, unread: no banner and no sound, and the bell shows
a small red mark.

![[notification-dnd.webp]]

Switching it off brings back banners and sounds for what comes next; what was listed stays unread
until you read it. **Calendar reminders break through** lets reminders ring anyway. The sounds of the focus timer
are not touched.

# Tasks due

When a vault is opened, and when the day changes, every open task whose due date (`📅 2026-12-01` or
`due:2026-12-01`, see [[Tasks]]) is today or earlier makes a notification. One task is notified as itself,
several as one: "3 tasks due today, 1 overdue". A task is notified once a day. The day is your local day.

# Calendar reminders

![[notification-calendar.webp]]

Every event with a reminder (set in the event dialog, see [[Calendar]]) notifies at its start minus the reminder:
a reminder of 15 minutes before an event at 10:00 rings at 9:45. The notification names the event's title and the
calendar, never its description or who is invited. It works with the Calendar view closed, for local and CalDAV
calendars. Each reminder rings once. If Shale was closed or busy at that time, a reminder that is less than 10 minutes
late still rings when Shale is back; an older one does not. A reminder of an occurrence that you moved or deleted
does not ring at the old time. While the Calendar is the open tab of the focused window nothing is notified for it,
because you see the event there. Reminders reach from 7 days before an event to 2 days after its start.

# New mail

![[notification-mail.webp]]

An unread message that arrives while Shale runs makes a notification: "Anna Meier: Lunch?" in **INBOX (Work)**.
It is found by the regular sync ([[Mail]]: every 10 minutes by default) and by the watch of the folders
that are open, so it works **without the Mail tab**. For an encrypted mail the subject is left out; the body
is never shown. Mail that was already there when Shale started, the old mail of a new account and mail you
have read elsewhere are not notified, and a mail is notified once. A mail in the folder you are looking at in
the Mail tab is not notified. By default each account's **Inbox** notifies; to choose other folders tick **Notify** next to them in the account's
folder list (Mail → Accounts…, after the first sync or **Test connection**).


# Chat messages

A new message in a room you have open in a [[Chat]] tab makes a notification: the sender's name in **Room (Account)**,
never what the message says. A muted room says nothing (not even for a mention), a room set to *mentions and keywords
only* only for a message that names you, and your own messages never. A message of the room that is showing in the
active chat tab of the focused window is not announced; messages that come in during the quiet time (5 minutes by
default) become one notification ("3 new messages in Dev (Ada)"). A click opens the room scrolled to the message,
in the chat tab that shows the room, else in the active chat tab, else in a new tab. Rooms that nobody has opened
in a tab only show their count in the room list.

# Settings → Notifications

![[settings-notifications.webp]]

For each source: a box to switch it off, and **at most every N minutes**. With 0 every item is notified at
once. With a number the first item comes at once; items that arrive in the quiet time are held, and when it is over
the items of one place become one notification ("5 tasks due in Tasks"). An item that was notified before
is not notified again, and nothing is notified for a place that is open in the active tab of the focused window
(the task list is open: no ping about tasks). **System notifications** (see above) has its own list there.

# Focus timer

When a phase of the [[Focus timer]] ends by itself, one notification says which preset it was and what comes next ("Focus
ended — next: Break", or "Pomodoro 25/5 done" when a preset with a number of rounds is through). A click on it shows the
timer in the right sidebar. It is notified also when the sound is switched off, and nothing is notified for a phase you
skip. Switch it off with the **Focus timer** box in Settings → Notifications.

# Feeds

Each Mastodon or Bluesky account's **Notifications** feed ([[Feeds]]) is checked in the background every "Look for new
posts" minutes (Settings → Add-ons → Feeds, 5 by default), also when no Feeds tab is open, as long as the source is on in Settings →
Notifications. Every new notification makes one item: the place is "Notifications" with the account, the sender is the
person who did it ("Ada and Bo" for several) and the title says what they did: "mentioned you", "replied to you", "boosted
your post", "followed you". It never shows the text of a post. What was in the feed when Shale looked at it first (when it
started, or when you switched the source on) is the backlog and is not announced; only what arrives later is. A
notification the server counts as read already is not announced. Each one is announced once.

A feed that is open in a tab (Home, a list, …) also notifies: new posts that wait behind its **N new posts** button make one
notification, "3 new posts" in that feed. Nothing is announced for a feed that is the open tab of the focused window, because
you see its button there. The Feeds source is limited to once an hour at first ("at most every 60 minutes"): what arrives in
between is held and becomes one notification per feed. Set it to 0 for every item at once, or switch it off to stop the
background checks of the Notifications feeds.

Mail waits 15 minutes by default ("5 new mails in INBOX (Work)", which opens the folder).
