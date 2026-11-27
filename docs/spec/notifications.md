# Spec: Notification center (NOTIF)

**IS NOW** = true of the code today (⚠ = known defect, described as it behaves) ·
**SHOULD BE** = agreed target. Format: [ADR-0001](../decisions/0001-spec-driven-development.md).
Design: [ADR-0046](../decisions/0046-notification-center.md). Every row is planned work of #798.
Chat (Matrix) and the focus timer are sources too; they are specced with their own work.

## Bus (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-001 | Every notification enters through the single entry point `Notifier::post`; no other code creates one. | SHOULD BE (#798) | — | — |
| NOTIF-002 | An incoming item carries its source, its place (account and folder, feed, calendar, note or room name), an optional sender, an optional title, a target and a dedup key. | SHOULD BE (#798) | — | — |
| NOTIF-003 | An item whose key was seen in the last 30 days is dropped, also after a restart. | SHOULD BE (#798) | — | — |
| NOTIF-004 | An item of a source whose `enabled` is off is dropped. | SHOULD BE (#798) | — | — |
| NOTIF-005 | With `min_minutes` 0 every item is delivered at once; with N more than 0 the first item is delivered at once and later items of that source are held until N minutes have passed since the last delivery. | SHOULD BE (#798) | — | — |
| NOTIF-006 | The items held during a quiet time that belong to one place are delivered as one notification that names the count and the place ("5 new mails in INBOX (Work)"); one held item is delivered as itself. | SHOULD BE (#798) | — | — |
| NOTIF-007 | The quiet time of one source never holds back another source. | SHOULD BE (#798) | — | — |
| NOTIF-008 | An item whose place is showing in the active tab while the window has the system's focus is dropped: it is neither delivered nor listed; with the window unfocused or another tab active it is delivered. | SHOULD BE (#798) | — | — |
| NOTIF-009 | While items are held, the bus requests a repaint at the end of the quiet time, so they are delivered without input. | SHOULD BE (#798) | — | — |

## Privacy (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-011 | A notification and its list entry hold only the source, account, place, sender or author name and a title; never a message body, post text or decrypted text. | SHOULD BE (#798) | — | — |
| NOTIF-012 | A title is cut to 80 characters. | SHOULD BE (#798) | — | — |
| NOTIF-013 | The recent list's file holds only the fields of NOTIF-011 plus the time, the read flag and the dedup key; a key is built from ids, dates and hashes, never from message, post or task text. | SHOULD BE (#798) | — | — |
| NOTIF-014 | Every delivered notification goes through the single `deliver` step, the one place where a backend of the system can be added later under NOTIF-011. | SHOULD BE (#798) | — | — |

## Recent list (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-021 | Delivered notifications are kept in a list in `notifications.json` in the device-local data dir, shared by all vaults and never inside a vault. | SHOULD BE (#798) | — | — |
| NOTIF-022 | The list holds at most 200 entries and drops entries older than 30 days; the oldest go first. | SHOULD BE (#798) | — | — |
| NOTIF-023 | The file is versioned and written atomically; a missing or unreadable file gives an empty list without an error. | SHOULD BE (#798) | — | — |
| NOTIF-024 | A new entry is unread; opening it or "Mark all read" marks it read, and the state survives a restart. | SHOULD BE (#798) | — | — |
| NOTIF-025 | The status bar shows a bell with the number of unread notifications; with none unread it shows no count. | SHOULD BE (#798) | — | — |
| NOTIF-026 | A click on the bell opens a popup listing the entries newest first, unread ones in bold. | SHOULD BE (#798) | — | — |
| NOTIF-027 | A click on an entry in the popup opens its target and marks it read. | SHOULD BE (#798) | — | — |
| NOTIF-028 | "Mark all read" in the popup marks every entry read; "Clear" removes every entry. | SHOULD BE (#798) | — | — |

## Banner (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-031 | A delivered notification shows a card in the bottom right corner above the toasts. | SHOULD BE (#798) | — | — |
| NOTIF-032 | The card disappears by itself after about 8 seconds. | SHOULD BE (#798) | — | — |
| NOTIF-033 | A click on the card opens the target and marks the entry read; the cross dismisses the card and leaves the entry in the list. | SHOULD BE (#798) | — | — |
| NOTIF-034 | Several cards stack and none covers the status bar's bell. | SHOULD BE (#798) | — | — |

## Opening (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-041 | Opening a notification goes through the existing actions of the app, not through code of its own per source. | SHOULD BE (#798) | — | — |
| NOTIF-042 | When a tab of the target's view is open it is reused; otherwise a new tab opens. | SHOULD BE (#798) | — | — |
| NOTIF-043 | A mail notification opens that message in its folder; a bundle of mails opens the folder. | SHOULD BE (#798) | — | — |
| NOTIF-044 | A feed notification opens that post; a bundle opens the feed. | SHOULD BE (#798) | — | — |
| NOTIF-045 | A calendar notification opens that occurrence of the event. | SHOULD BE (#798) | — | — |
| NOTIF-046 | A task notification opens the note at the task's line; a bundle of tasks opens the Tasks view. | SHOULD BE (#798) | — | — |

## Shortcuts (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-051 | A global shortcut opens the newest unread notification and marks it read; with none unread nothing happens. | SHOULD BE (#798) | — | — |
| NOTIF-052 | A global shortcut cycles to the next unread notification, from the newest to older ones, then back to the newest. | SHOULD BE (#798) | — | — |
| NOTIF-053 | A global shortcut dismisses every banner and marks every entry read. | SHOULD BE (#798) | — | — |
| NOTIF-054 | The three shortcuts are rebindable commands, listed in the keymap, and clash with no other binding. | SHOULD BE (#798) | — | — |

## Settings (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-061 | Settings has a tab "Notifications" with, for every source, an on/off box and "at most every N minutes". | SHOULD BE (#798) | — | — |
| NOTIF-062 | The defaults are: calendar 0 minutes, tasks 0, mail 15, feeds 60, timer 0, all on. | SHOULD BE (#798) | — | — |
| NOTIF-063 | The settings are stored in the config as `notifications.<source>` with `enabled` and `min_minutes`; an unknown or missing key falls back to the default. | SHOULD BE (#798) | — | — |
| NOTIF-064 | A change in the tab takes effect at once, without a restart. | SHOULD BE (#798) | — | — |

## Tasks (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-071 | On opening a vault and when the local day changes, every open task with a due date of today or earlier posts one item. | SHOULD BE (#798) | — | — |
| NOTIF-072 | The day is the local day, not UTC. | SHOULD BE (#798) | — | — |
| NOTIF-073 | The key of a task item holds the note path, a hash of the task text, the due date and the day, so a task pings once a day at most. | SHOULD BE (#798) | — | — |
| NOTIF-074 | Tasks that came in together on one day are bundled as "N tasks due today, M overdue" targeting the Tasks view; a single task targets its line. | SHOULD BE (#798) | — | — |
| NOTIF-075 | A done task posts nothing. | SHOULD BE (#798) | — | — |

## Calendar reminders (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-081 | An occurrence with an alarm posts one item at its start minus the alarm's `before`. | SHOULD BE (#798) | — | — |
| NOTIF-082 | A reminder that is due less than 10 minutes ago when Shale checks (also after it was closed) posts; an older one does not. | SHOULD BE (#798) | — | — |
| NOTIF-083 | The key holds the calendar, the event uid, the occurrence start and the alarm, so a reminder rings once. | SHOULD BE (#798) | — | — |
| NOTIF-084 | The title is the event's summary and the place is its calendar; the description and attendees are not shown. | SHOULD BE (#798) | — | — |
| NOTIF-085 | A moved or deleted occurrence posts no reminder for its old time. | SHOULD BE (#798) | — | — |
| NOTIF-086 | Reminders ring while the Calendar view is closed. | SHOULD BE (#798) | — | — |

## Mail (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-091 | New unseen messages found by a sync or IDLE in a chosen folder post one item each; the default chosen folder is each account's INBOX. | SHOULD BE (#798) | — | — |
| NOTIF-092 | The key holds the account and the message id (or the uid), so a message pings once. | SHOULD BE (#798) | — | — |
| NOTIF-093 | The item shows the folder and account as its place, the sender's name and the subject; for an encrypted mail the subject is left out. | SHOULD BE (#798) | — | — |
| NOTIF-094 | Mail that was already seen, or that sits in a folder not chosen, posts nothing. | SHOULD BE (#798) | — | — |
| NOTIF-095 | Mail notifications arrive without the Mail tab being open. | SHOULD BE (#798) | — | — |

## Feeds (NOTIF)

| ID | Rule | Status | Code | Test |
|---|---|---|---|---|
| NOTIF-101 | New entries of each account's notifications feed (mentions, replies, follows) post one item each, showing its kind and author but never the post text. | SHOULD BE (#798) | — | — |
| NOTIF-102 | New posts waiting in a feed that is open in a tab post as a bundle of that feed. | SHOULD BE (#798) | — | — |
| NOTIF-103 | With the source on, each account's notifications feed is checked in the background every `social_check_minutes`, also without a tab; with it off nothing is fetched for notifications. | SHOULD BE (#798) | — | — |
| NOTIF-104 | The key holds the account and the post id, so a post pings once. | SHOULD BE (#798) | — | — |
