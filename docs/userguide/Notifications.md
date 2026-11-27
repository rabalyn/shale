---
features:
  - "Notifications"
---
![[notifications.png]]

The **bell** at the right of the status bar tells you what happened while you were working, in one
place. Back to [[Start here]]; every key is in [[Settings reference]] (`notifications`).

# What a notification says

A notification says **where** something happened: the source (**Tasks due**, **New mail**), the account, the
note, folder or feed, and a title at most (a task's text, cut to 80 characters). It never says what a
message says, and Shale never writes a message's text, a post's text or decrypted text into the list.

# The banner, the bell and the list

![[notification-banner.png]]

- A new notification shows a **banner** in the bottom right corner for 8 seconds. Click it to open the item
  (it is marked read); the **×** dismisses the banner and leaves the notification in the list.
- The **bell** shows how many notifications are unread. Click it for the list of the recent ones: newest
  first, unread in bold. Click one to open its item. **Mark all read** reads all of them, **Clear** empties
  the list.
- The list belongs to this computer, not to a vault: it holds the last 200 notifications of the last 30
  days, for all vaults. Losing it loses nothing but history.
- An item opens in the open tab of its view when there is one, else in a new tab. A task opens its note at its
  line; several tasks open the task list ([[Tasks]]). A mail opens that message in the [[Mail]] view; several
  mails of one folder open the folder.

# Keys

| Keys | What it does |
|---|---|
| `Ctrl+Shift+N` | open the newest unread notification |
| `Ctrl+Shift+X` | open the next unread one, from the newest to older ones and round again |
| `Ctrl+Shift+R` | dismiss all: the banners go and every notification is read |

They can be changed in Settings → Keybindings ([[Keyboard shortcuts]]).

# Tasks due

When a vault is opened, and when the day changes, every open task whose due date (`📅 2026-12-01` or
`due:2026-12-01`, see [[Tasks]]) is today or earlier makes a notification. One task is notified as itself,
several as one: "3 tasks due today, 1 overdue". A task is notified once a day. The day is your local day.

# New mail

An unread message that arrives while Shale runs makes a notification: "Anna Meier: Lunch?" in **INBOX (Work)**.
It is found by the regular sync ([[Mail]]: every 10 minutes by default) and by the watch of the folders
that are open, so it works **without the Mail tab**. For an encrypted mail the subject is left out; the body
is never shown. Mail that was already there when Shale started, the old mail of a new account and mail you
have read elsewhere are not notified, and a mail is notified once. A mail in the folder you are looking at in
the Mail tab is not notified. By default each account's **Inbox** notifies; to choose other folders list them in
the account's entry of the settings file: `notify_folders = ["INBOX", "Work"]` under `[[mail_accounts]]`
(names as the server spells them, or as they read).

# Settings → Notifications

For each source: a box to switch it off, and **at most every N minutes**. With 0 every item is notified at
once. With a number the first item comes at once; items that arrive in the quiet time are held, and when it is over
the items of one place become one notification ("5 tasks due in Tasks"). An item that was notified before
is not notified again, and nothing is notified for a place that is open in the active tab of the focused window
(the task list is open: no ping about tasks).

Mail waits 15 minutes by default ("5 new mails in INBOX (Work)", which opens the folder). More sources follow: calendar reminders and feeds.
