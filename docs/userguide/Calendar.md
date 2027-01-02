---
features:
  - "Calendar"
created: 2026-11-16T18:29:35+01:00
---
![[calendar-month.webp]]

A calendar in the right sidebar (a small month) and as a big tab, with Month, Week and Day
views in three sizes. In a narrow sidebar the buttons move to a line below the month name instead of covering it. Back to [[Start here]].

![[calendar-sidebar.webp]]

The **Calendar** icon of the ribbon can also be placed in the right sidebar (drag it there or right-click it, see [[Window layout]]):
there it is a compact companion of this tab, a small month and the agenda of the next 14 days. A click on an event opens it here.

The calendar tab comes back after a restart in the mode (month, week or day) and on the day you left it ([[Tabs]]).

# Calendars

Settings → Calendar → Calendars… adds local calendars (`.ics` files) or the calendars of a CalDAV account (for
example Nextcloud), chooses colours, shows or hides calendars
and sets the sync interval per calendar (15 minutes by default). While a calendar loads, its line shows
"Syncing the calendar …" with **Cancel**; "Find calendars" shows the same (see [[Background work]]).

**CalDAV is an add-on** that ships with Shale and is on by default ([[Add-ons]]). A CalDAV account is an account of that add-on:
a server and login (kept once under Settings → Add-ons → Logins, with the password in the system keyring) and, only when the server
needs it, the address of the calendars. In the Calendars… dialog, **Add a CalDAV account** opens the form of a new account in
Settings → Add-ons (what you changed in the dialog is kept first, as with **Done**); when it is saved, open Calendars… again, choose
the account, press **Find calendars** and tick the calendars to add. A calendar of an account has an **Account** button that opens
the account's page: its address, user name and password are changed there once for all of its calendars, and the calendars are
loaded again. Local calendars have no Account button. The form of the account has a button **Check the account**: it asks the server for its
calendars with the login chosen in the form, also before the account is saved, and says how many it found or what is wrong (it tells you when no login is chosen).

If you used CalDAV calendars before the add-on, they moved by themselves at the first start: each kept its name, colour, place and
sync interval, and its events, reminders and saved views work as before. One that could not move yet (the keyring refused the
password) stays in the list and says that it waits for the add-on; it is tried again at the next start. A calendar whose add-on is switched off or not installed stays in the list, dimmed, with a note and a button
that opens the add-on's page, here and in the Calendar pane of the sidebar; its events come back when the add-on is on again.

The add-on sends your password only to the server of the login. If that server sends you on to another one (a redirect, or a calendar home on another host), Shale stops and says which address to enter instead.

![[calendar-settings.webp]]

# Events

![[calendar-week.webp]]

- Click an event for its details: when, how it repeats, where, organizer, attendees,
  categories, reminders and notes. **Edit** and **Delete** work for local and CalDAV calendars.
  Delete asks first, and a copy is kept in `calendar-trash` in the data folder.
- **Import** (in the details, and in the right-click menu of an event) turns the event into a
  note, the same as dragging it out of the calendar: the Import dialog opens, see [[Import]]. For
  a repeating event it imports the date you clicked.
- **Drag an event to move it.** In the week and day views drag it to another time or day (the time snaps to
  15 minutes and the length stays); in the month views drag it to another day (its time of day stays). Drag the thin strip at
  the **bottom edge** of an event in the week or day view to change its length (never under 15 minutes). A box shows where it
  will go; **Esc** while dragging cancels. For a repeating event Shale asks **Only this date** or **All repeats** (CAL-007).
  The change is saved to the calendar like an edit, also on a CalDAV server; if someone changed the event there
  meanwhile, Shale tells you and changes nothing; the same holds for a calendar file that another program or a sync changed since Shale
  loaded it, for a move into a calendar that already has an event with the same ID and for a file with more events than Shale reads
  (100,000): Shale refuses and the file stays as it is. An event of a read-only calendar does not move, and says why.
  **Ctrl+Z** with the pointer over the calendar, or the **↶** button in the header, undoes the last moves. An undo is refused, and changes nothing, when someone else changed the event after your move.
  An event that lasts several days has an edge at the **top** of its first block too: drag it to change when the event starts,
  and the bottom edge of its last block to a later or earlier day. The Calendar pane of the sidebar moves events the same
  way: drag an event of its agenda onto a day of its small month (Ctrl+Z over the pane undoes it). The calendar has its own
  undo, apart from the editor's.
- **Moving or importing?** Let go of the event in the calendar to move it; drag it out of the calendar
  onto a note, a folder or the editor to import it as a note ([[Import]]). No key is needed for either.
- A repeating event asks what you mean: **Edit this date** or **Edit all repeats**, **Delete
  this date** or **Delete all repeats**.
- If a local calendar's `.ics` file was deleted outside Shale, Delete shows an error ("the calendar
  file is gone") and writes nothing; the calendar is reloaded and shown empty. Saving an event
  creates the file again.
- Double-click a day or time to create an event; it starts at the next full or half hour and is
  30 minutes long.

![[event-dialog.webp]]

- The event dialog sets how an event **repeats** (daily, weekly on chosen days, monthly,
  yearly; every N; ending never, on a date or after N times), the dates it **skips**,
  **reminders**, its status, busy or free, categories and the time zone. A reminder rings in Shale as a
  notification at its time, also while the Calendar view is closed ([[Notifications]]).

![[notification-calendar.webp]]

- **Attendees**: the row under "Where" invites people. Type a part of a name or an e-mail address and the list shows the people of
  your address books; **Enter** or **Tab** takes the highlighted one. Each person is a chip, with the address when you rest
  the pointer on it, and a ✕ removes it. A name or address that no address book knows becomes a **new** person: write `Jane Roe <jane@example.org>`,
  a plain address, or only a name. When you save, the event lists every attendee that has an address (they show as "no answer" until they reply),
  in a local calendar and a CalDAV calendar alike, and each new person gets a note in your own address book; a toast says how many.
  A [[Tags and people#Contact groups|contact group]] is in the list too, marked as a group with its number of people: taking it adds
  all of them, each with the address from the properties of their note (or, without one there, the first in its text), and the chip shows it. A person who is on the event already (the same contact, or one of their addresses) is not added again; where that
  address is under another name, the row says who was left out and by which address. People who only share a name are all added,
  and their chips show the address (or the address book) to tell them apart. An address two of them share is written to the event once.
  Without an address book the event is saved and no notes are made. A person with a name and no address gets a note but is not listed
  in the event, because an invitation needs an address; the row names those people under the chips. A meeting note made from the event links all of them with `{{event:attendees}}` ([[Templates]]).

- Moving an event's start moves its end along; changing the end never moves the start.
- "Save to" chooses any calendar. Moving an event writes it to the new calendar first and
  removes it from the old one only after that worked.
- **Nothing is lost when you save.** Shale writes back every line of an event that it read and
  you did not change.
- The first day of the week is Monday or Sunday (Calendars… dialog, `week_starts_monday`).
- **Meeting notes.** A note made from an event with a template that uses `{{event:…}}` (see [[Templates]]) is linked to it:
  the popup of the event shows **Meeting note**, which opens the note. The command **Update from event** brings changes of the
  event into the note, asking for each property.
- **Join** link: when an event has a meeting link that is not its **Link**, the card shows it in a row **Join**.
- **Links to an event.** **Copy link** on the card of an event gives a link like
  `[Standup · Mon, 14 Dec 2026](shale://event/…)` to paste into a note; `{{event:details}}` writes one into the **When**
  line. A click shows the event in the calendar of the right sidebar (without one, in the calendar tab), in the month,
  week or day view that is set, and opens its card. The link works in Shale only: exports, mail and chat get its words
  without the link. If the event is not in any calendar that is switched on, Shale goes to its day and says so.
- **Declined events.** An event you declined is left out of the box that asks for an event in a template and is struck
  through in its planner. It counts as declined only when every address of yours that was invited declined: the user name of
  a CalDAV account, when it is an e-mail address, and the addresses you add under Settings → Add-ons → CalDAV → "Your other
  addresses" (a shared or functional address, for each account). If a shared address declined and your own address did not,
  the event stays, and the box shows each of your addresses with its reply.

Events can also become notes: use **Import**, or drag one onto a folder, see [[Import]].

**CalDAV server on your local network (macOS):** macOS 15 and newer ask once whether Shale may reach devices on your local network. Choose **Allow**. If you chose **Don't Allow**, a connection to a server at home or at work fails, and the error says the server may be off or that macOS has not allowed Shale; turn Shale on in System Settings → Privacy & Security → Local Network. The same applies to ticket and chat servers on your local network.

## CalDAV as an add-on

CalDAV calendars are served by the CalDAV add-on, which ships with Shale and is on by default. The first time the add-on is there, the CalDAV calendars you had move to it by themselves: same names, colours, order and sync intervals, one **login** for each server and user name (Settings → Add-ons → Logins), and your reminders and saved views keep working. Local `.ics` calendars need no add-on. If the add-on is switched off or missing, its calendars stay in the list of Settings → Calendar → Calendars… with a note and a button that opens its setup.

#userguide #calendar
