---
features:
  - "Templates"
---
A template is a note that you copy from: a meeting, a journal day, a project page. You start one from a menu, answer
the questions it asks, and get a new note with the date, the name and your answers filled in, or you put its text into
the note you are writing. Back to [[Start here]].

# Where templates live

A template is an ordinary Markdown note in the folder `templates/notes/` of your vault (next to `templates/tex/`, where
the LaTeX templates are). Because it is in the vault, it syncs and travels with your notes, and a folder inside it
(`templates/notes/Work/Weekly.md`) becomes a sub-menu **Work** in the menus. A file that is not Markdown, a file over
256 KB, one that is not valid UTF-8 text, or one whose front matter is never closed is not offered. The menus say how
many templates have such a problem; **Settings → Templates** names each file and the reason.

# Making a note from a template

Right-click the empty space below the file list (the note goes to the top of the vault, or into the template's own
folder) or a folder (the note goes into that folder), and choose **New note from template**. The list has these groups:

- **Vault**: the templates in `templates/notes/`, with their folders as sub-menus.
- **LaTeX**: **New LaTeX document…** opens the dialog of the kinds of your LaTeX template sets, as before (see [[PDF]]).
- One group for each add-on or set that comes with templates. These you cannot change in place: the pencil next
  to a name opens **your own copy**, which Shale makes in `templates/notes/<group>/` the first time. The copy replaces the
  original in the menu under the same name. The arrow (↺) next to a copy, and **Restore original template** in the file
  list's menu of the copy, puts the copy in the trash and offers the original again. When the original has changed since
  you made your copy, the note shows **A newer original of this template exists**: **Show changes** compares the two,
  **Keep my copy** stops the line, and **Take the new original** puts your copy in the trash. Nothing changes until you
  choose. If the add-on is later removed, your copy stays as your own template.
- A group of an add-on whose templates **need a publishing target** (such as the XWiki templates, which need the push to the
  XWiki) is in the list only while that target is switched on for this vault, on the add-on's page below **Settings → Add-ons**. While it is off
  the menu has one line instead, for example **XWiki templates: set up XWiki…**: a click opens the page of the add-on,
  the **×** next to it hides the line on this computer, and **Settings → Templates** (Dismissed hints) shows it again.

Shale asks the questions of the template one after the other (the name of the note first, when the template uses
`{{title}}`), then makes the note, named by the template's file name pattern, and opens it with the cursor where the
template put it. A name that is taken gets a number: a note is never replaced. When the template has a `filename`, that
is the whole name of the note: the date prefix that Shale puts before new notes (`260116_`, **Settings → Editor**) is
not added, so the weekly note is `2026-W47` and the capture "Todo this week" finds it. A template without `filename`
gets the prefix like any new note. Esc makes nothing. In a question that
asks for text, typing `[[` lists the notes of the vault as in a note (also by alias, and after `#` the headings of a
note, and `#` starts the tags); Enter or Tab takes the entry, the first Esc closes only the list, and the answer is put
into the template as you typed it.

# A template for a folder

In **Settings → Templates → Folder rules** you can give a folder a template: **Add rule**, choose the folder (or the
whole vault) and the template from the list. From then on a note you make **in that folder** with **Ctrl+N** (after you have named the note and chosen the folder; the name you typed is the title of the note) or **New
note** starts from the template, after the template's questions; Esc makes no note. A rule also covers the folders inside
it, and the rule of the nearest folder wins: with rules for `Work` and `Work/Projects`, a note in `Work/Projects/2026`
gets the template of `Work/Projects`.

- A note you make from a template you choose in the menu keeps that template, and a note that a capture makes keeps the
  capture's own; the folder's rule is not put on top.
- Imported notes, synced notes, and notes that an add-on or a link makes never get a template.
- A rule whose template is gone (deleted, renamed, or from an add-on that is off) does nothing: the note is made empty
  as before, and Settings → Templates shows the rule with **template not found**.
- The rules are in the vault's settings file, so they travel with the vault.

The same page lists the **template problems** (the files that cannot be used, with the reason) and, once you have
dismissed a hint of the templates for good, the **dismissed hints**, which you can show again.

# Inserting a template

In the note's **⋯** menu, **Insert template** lists the templates for inserting (and the ones for new notes). Its text
goes in at the cursor, in place of the selection, as one undo step (Ctrl+Z takes all of it out again). The menu is off in
the reading view.

A template's front matter (its properties, such as `tags` or `status`) is not pasted as text: it is **merged into the
note's own**. A note with no front matter gets the template's; a property the note lacks is added; a property with the
same value is left alone, and so is a list such as `tags` that already holds every entry of the template's (capitals do not matter). For each property that has a **different value** a question appears in the command palette's box,
under the header "Insert "<template>" · key 2 of 3 that differ":

- **Keep** the note's value (Enter, the first choice),
- **Overwrite with** the template's value,
- **Add** (for a list such as `tags`): the note's entries stay and the template's new ones are added, without duplicates,
- **Keep all the rest** or **Overwrite all the rest**, which decide this property and every one after it (a list is kept
  or overwritten as a whole).

The line under the choices says what was added, what was the same and what was kept without a question. Shale never asks
about, and never changes, the properties an add-on owns (such as the ids and fingerprints of synced notes and the mark that
publishes a note to a wiki), the ids of mail and event notes, or `created`. Esc in any question writes nothing, neither the
properties nor the text. When all questions are answered, the text and the properties change together as one undo step.
The `template:` and `capture:` blocks of the template are never copied.

# The example templates

The start screen has two buttons for a new vault next to each other: **Create vault with examples** and **Create empty vault**.
The first makes the folder (it must be new or empty) with example templates, so you can see how templates, capture and folder
rules fit together; the second makes an empty vault. The folders and the file names are always English (`Addressbook`,
`Meetings`, `Journal/Daily`, `Journal/Weekly`, `Inbox`, and `New notes`, `Drop-in` and `Capture` below `templates/notes/`); the headings and questions inside the
files are written in the language of Shale at that moment. They are your own notes from then on: change, rename or delete
them, Shale never writes them again. A vault that is there is never changed, and neither is the user guide you open with F1.

![[new-note-examples.webp]]

There are 24 example templates in three folders below `templates/notes/`. The folder says what kind a template is, unless the
template says otherwise (see [Drop-ins](#drop-ins)).

**New notes** (`templates/notes/New notes/`, the group **New notes** of **New note from template**):

| Template | What it shows |
|---|---|
| **Person** (key `p`) | the properties of a contact, the file named by the title; the folder rule of the address book `Addressbook` makes Ctrl+N there make a person |
| **Meeting** (key `m`) | a calendar event fills the title, place, date, attendees and description (`{{event:…}}`); made in `Meetings`, with "No event" the name is the date and "Meeting" |
| **Daily** | the file named by the date, in `Journal/Daily` |
| **Weekly** | named like `2026-W53` (`{{date:GGGG}}-W{{date:WW}}`), with the range of the week (`{{week:start}} – {{week:end}}`, after the setting "Calendar weeks start on Monday"); in `Journal/Weekly` |
| **Project** | a choice for the status property, one team member per line (`{{people:…}}`); in `Projects` |
| **Follow-up** | the file name asks the subject and the heading repeats it (`{{prompt:1}}`), a link to the note you came from (`{{link}}`), the selected text (`{{selection}}`), the end of the week; in `Follow-ups` |
| **Book or article** | choices and an author in the properties, the clipboard as the source; in `Reading` |
| **Trip** | a table of the plan, a packing list and the travellers; in `Trips` |

**Drop-in** (`templates/notes/Drop-in/`): they go into the note you are writing.

| Template | What it shows |
|---|---|
| **Meeting preparation** (keys `i p`) | a question and headings that follow the level of the place |
| **Meeting notes** | the date and the time in a heading |
| **Attendees** | one line per person |
| **Decision** (keys `i d`) | a choice, people in a list, and a tag that goes into the properties of the note |
| **Action items** (keys `i a`) | two questions and the date in a task |
| **Quote** | a `[!quote]` callout of the selected text |
| **Highlight box** | the kind of the callout is a choice |
| **Status** | a date format and a choice |
| **Comparison table** | answers in the cells of a table |
| **Open tasks** | a query block with the open tasks of the vault ([[Query blocks]]) |
| **Diagram** | a Mermaid diagram |
| **Formula** | a formula with the cursor in it |

**Capture** (`templates/notes/Capture/`): you write them without leaving your note.

| Template | What it shows |
|---|---|
| **Quick note** (key `q`) | a new note in `Inbox`, named by the date and the time |
| **Journal entry** (key `j`) | a line with the time in today's entry of the daily note |
| **Todo this week** (key `t`) | a task under Todos of this week's note |
| **Save from clipboard** (key `c`) | the clipboard at the top of the heading "Clippings" of `Inbox/Clippings`, made when it is not there |

The vault's settings have the four folder rules (`Addressbook`, `Meetings`, `Journal/Daily`, `Journal/Weekly`) and the address
book `Addressbook`. To change an example, open its note below `templates/notes/` as any other note; to turn a rule off, remove it
in **Settings → Templates → Folder rules**.

A vault you made earlier can have them too: **Settings → Templates → Add the example templates** writes what is missing and
skips every file that is there, so nothing is overwritten. A vault made before the three folders keeps its templates in
`templates/notes/Examples/`: an example that is there is not written a second time. Two ticks next to the button add the folder
rules (a folder that already has a rule keeps it) and the address book `Addressbook` (after the books you have). A vault with no
address book setting keeps reading its people from `Adressbuch`; only a new vault names `Addressbook` itself.

# Drop-ins

A **drop-in** is a template that goes into the note you are writing: its text is put at the cursor, or in place of the text you
selected, and one Ctrl+Z takes it back. It is a template of `kind: insert`; a template in a folder `Drop-in` is one without saying
so (and one in a folder `Capture` is a capture). Its questions come first and Esc changes nothing. Headings in it move to the
level of the place where it goes (below a `##` heading they become `###`). If the note is closed, changed or in conflict when the
answers are done, nothing is written and Shale says so.

Insert one with **Insert template** (the ⋯ menu of the note, the palette), where the drop-ins come first and the templates for new
notes are in a sub-menu, or give it a `key` and use the capture menu (**Ctrl+Shift+N**): the drop-ins with a key are in the group
"Into the open note" there. With no note open for editing they are greyed. `shale capture ip` does the same from your desktop.

# Writing a template

```
---
template:
  name: Meeting minutes
  folder: Meetings
  filename: "{{date}} {{title}}"
tags: [meeting]
---
# {{title}}

Date: {{date:DD.MM.YYYY}} {{time}}
Kind: {{prompt:Kind|Standup|Review|Planning}}

## Attendees

- {{people:Attendees}}

## Notes

{{cursor}}
```

The block `template:` at the top is for Shale and is not copied into the note. Its keys are `name` (the menu text, the
file name by default), `kind` (`new-note`, `insert` or `capture`, or a list of them; a new note by default), `folder`
(where a new note goes when you start from the top of the vault), `filename` (the pattern of the file name, `{{title}}`
by default), and, for a capture (see below), `key` and `capture`. A key Shale does not know is
ignored and named in the list of problems. The other properties and the text are what the new note gets.

These placeholders are replaced:

| Placeholder | What it becomes |
|---|---|
| `{{title}}` | the name you give the new note (the title of the note, when you insert) |
| `{{date}}`, `{{time}}` | today as `2026-12-03` and now as `09:05`, in your time zone |
| `{{date:FORMAT}}` | the date in your own format: `YYYY` `YY` `MM` `DD` `HH` `mm` `ss`, and `GGGG` and `WW` for the ISO week-year and the two-digit ISO week (2026-12-31 is `2026-W53`; the ISO week starts on Monday whatever your setting says); any other character stays as it is |
| `{{cursor}}` | where the cursor goes (the first one counts; without one it is at the end) |
| `{{selection}}` | the text selected in the open note when you inserted the template |
| `{{clipboard}}` | the text on the clipboard; it is read only when the template names it, and goes nowhere else |
| `{{link}}` | a link to the note that was open when you started |
| `{{prompt:Label}}` | a question; your answer goes here |
| `{{prompt:Label\|a\|b\|c}}` | a question with choices; the first is the default |
| `{{prompt:N}}` | the answer to the Nth question again (`{{prompt:2}}` is the second); the same label twice also asks once |
| `{{people:Label}}` | a question for people: pick them from your address books or type a name; one line per person (see below) |
| `{{people:N}}` | the people of the Nth question again |
| `{{event:title}}` | the title of the calendar event you pick (a question, asked once for all `{{event:…}}`; see below) |
| `{{event:start}}`, `{{event:end}}` | when the event starts and ends, written like `{{date}} {{time}}`: `2026-12-14 09:30` (an all-day event has the date only) |
| `{{event:start:FORMAT}}`, `{{event:end:FORMAT}}` | the start or the end in your own format, with the letters of `{{date:FORMAT}}` |
| `{{event:date}}`, `{{event:time}}` | the day and the time the event starts |
| `{{event:location}}` | the place of the event |
| `{{event:organizer}}` | who organizes the event, as a link when an address book has them |
| `{{event:attendees}}` | the attendees, one line each, with their reply in parentheses (see below) |
| `{{event:description}}` | the description of the event; in a callout every line gets the `> ` |
| `{{event:url}}`, `{{event:calendar}}` | the link of the event and the name of its calendar |
| `{{week:start}}`, `{{week:end}}` | the first and the last day of this week, as `2026-12-07` and `2026-12-13`; the week starts on the day of the setting "Calendar weeks start on Monday" |
| `{{week:start:FORMAT}}`, `{{week:end:FORMAT}}` | the same in your own format, with the letters of `{{date:FORMAT}}` |
| `{{event:details}}` | everything the event has, one line each: when, join link, place, organizer, calendar, repeats, status, categories, links, attachments (see below) |
| `{{event:join}}` | the link to join the meeting |
| `{{event:categories}}` | the categories of the event |
| `{{event:status}}` | tentative, cancelled or confirmed |
| `{{event:repeats}}` | how the event repeats, in words |

**People.** `{{people:Label}}` asks "Who?" in the box with a list of the person notes of all your address books. Pick a
person (or type a name that is in no address book) and it asks again; Enter on an empty field ends the list, Esc cancels
the whole template and makes nothing. A person who is already picked is not offered again. Each person is written on a line
of their own, and what stands before the placeholder on its line is repeated: `- {{people:Attendees}}` gives one list item
per person. A person with a note becomes a link (`[[Anna Schmidt]]`), so the made note shows up in that person's backlinks;
a name with no person note stays plain text. With nobody picked the whole line is left out. `{{people:2}}` writes the
second question's people again. Only in the text of the note: in the properties at the top `{{people:…}}` stays as written.

**Calendar events.** A template with `{{event:…}}` asks once, in the box, which event the note is about. The box lists
today's events (what is on now or next first, then what is over) with the calendar at the right; a repeating event is one
line for its date, with a repeat sign. Type to filter over the events of a year before and after today. **Planner…**
(Tab) opens a planner: Day, Week or Month, with the arrows moving between days and events, PgUp and PgDn changing the
range, D, W and M switching the view, `/` searching titles, places and people, Enter picking and Esc going back (the week
starts as the Calendar setting says). **No event** fills everything with nothing; in the file name of a new note the day
is then today's date and the title the word "Meeting". Events you declined (with every address of yours that was invited,
see Settings → Add-ons → CalDAV → "Your other addresses") are left out of the box and shown struck through in the planner. The box
reads only what Shale already has of your calendars and says "as of" with a time when that is old; **Refresh the calendars**
loads them again, and the list in the box changes by itself when that is done. `{{event:attendees}}` writes a link for everyone whose e-mail address (or name) is in an address book and
the plain name for the others, each with the reply: `[[Anna Schmidt]] (accepted)`, `(declined)`, `(tentative)` or `(no answer)`.

**All details at once.** `{{event:details}}` writes a line for each thing the event has and none for what it does not
have: **When** (a link to the event in the calendar), **Join**, **Location**, **Organizer**, **Calendar**, **Repeats**,
**Status** (only tentative or cancelled), **Categories**, **Links** and **Attachments** (their address, or for a file
inside the event only its name). What stands before the placeholder on its line is repeated, so in a callout write
`> {{event:details}}`. The example **Meeting** does so; a template of your own gets these lines when you put that line
into it. The join link is the one the calendar program gave the event, else the first address of a known meeting service
(Zoom, Teams, Google Meet, Webex, Jitsi, GoTo, BigBlueButton, Nextcloud Talk) in its link, place or description.
**Update from event** also asks about these lines: a changed one is replaced only while it still reads as Shale wrote it,
a new one goes below the last of them. Notes made before have no such lines and are not asked about them.

The note keeps the event in its properties: `event` (the id of the event, and for a repeating event the date),
`event-stamp` and `event-data` (what the event said when the note was made). The calendar then shows **Meeting note** in
the popup of that event. **Update from event** (the note's ⋯ menu, or the command palette) asks what the event changed since
then: for each property that the template filled from the event and the event now says differently, you choose to keep
yours or take the new value, as when a template is inserted into a note with properties. It then asks about the people, one
by one: a person who is invited now can be **added** to the attendees (one line like the template wrote them, a link when
an address book has them, with their reply) or skipped; a person who is not invited any more can have their line **struck
through** (with "removed from the event"), **removed** or **kept**. This compares the event with what it said when the note
was made, never with your text, so what you wrote or deleted in the attendee list is not a change; a line you wrote
yourself is never touched (a person whose line cannot be found any more is not asked about; the line under the
questions names them), and your own addresses count as one person. The list may also be tick boxes
(`- [ ] {{event:attendees}}`): your ticks stay, replies reach ticked and open lines, and a person who is added gets an
open box. When someone who is still invited changes their
reply, their line says so without a question. Apart from replies (below), nothing changes by itself, Esc writes nothing,
and one undo takes it all back. The description in the text of the note is not changed.

**Replies follow the calendar.** When your calendars are loaded and the event has a later "last modified" time than the
note knows, Shale writes the new replies into the note by itself: into the attendee lines and into the lines of the same
people in the group blocks of the note ([[Tags and people#Contact groups]]; a block line without a reply gets one). Only
a line that still reads as Shale wrote it is changed; a line you edited stays, and newly invited or dropped people are
not touched (that is **Update from event**). The note keeps the time in `event-reply-stamp`. This depends on the server
or program that records the reply: a server that does not set a new "last modified" time when only a reply changes, as
Radicale does not by itself, gives no new replies here; **Update from event** stays the way then.

Something in `{{…}}` that is not on this list stays as you wrote it. **There are no scripts**: a template cannot run
anything, include a file or read your files, so a template from someone else is safe to try. Each value is also written
for the place where it lands: in the properties it is one safe value on one line (an answer cannot add a property), in
a heading it is one line, in a link it cannot end the link, in the file name it loses the characters that Windows does
not allow and `/`, `\` and `..`. What an answer says is never read for placeholders again.

## Help while you write a template

In a template (a note below `templates/notes/`; also your copy of an add-on's template) the editor helps with the
placeholders and the block at the top. In any other note none of this appears.

- Typing `{{` lists the placeholders with a short description of each. Typing filters (`{{da` finds `date` and
  `date:FORMAT`); Enter or Tab writes the placeholder with its closing braces, and when it has an argument the cursor
  lands in it (`{{prompt:` with the cursor before `}}`). The keys are those of the other lists: Up and Down (or
  Ctrl+J and Ctrl+K), Enter or Tab, and Esc closes only the list.
- After `{{date:` the list shows the letters of a date format with today's date written in each. After `{{prompt:`
  and a digit it lists the earlier questions of the template by number and label, so you pick the one `{{prompt:N}}`
  should repeat.
- In the `template:` block the keys complete, and so do the values of `kind`, `target`, `position` and `folder` (the
  folders of your vault); in a `capture:` block the keys of a capture (`target`, `file`, `heading`, `position`,
  `date-heading`, `group`).
- A `{{word}}` that is not a placeholder, such as `{{titel}}`, is underlined. It would stay as written; hover the
  underline to see that. A placeholder in a code block or a code span is left alone.

# Capture

The capture menu (**Ctrl+Shift+N**) has two groups: the drop-ins above, and the captures.

A capture is a note that you write in one go and that lands where it belongs, as in org-mode: you press a key, type
the new text, and are back where you were. Make a template of `kind: capture` with a `key` and say where the text goes in
its `capture:` block. **Ctrl+Shift+N** (Settings → Keybindings,
the action **Capture**) opens the capture menu. A small menu lists the capture templates as "key  name": press the
key, answer the questions the template asks, and a small window shows **only the new text**. **Done** (or Ctrl+Enter)
writes it and takes you back to the note and the cursor you were in (for a new note the window does not show its
front matter, the properties; they are written with the text as the template has them); **Cancel** or Esc writes nothing and changes
nothing, not even the note it was meant for. The text box completes as a note does: `[[` and `![[` list the notes and
files of the vault (also by alias), `[[Note#` its headings and `#` the tags, with the same keys. With a list open the
first Esc closes only the list; the next Esc cancels the capture. Lists are edited as in a note: Enter on a to-do, a
bullet or a numbered item starts the next one (with its indent, a new to-do open), Enter on an empty item ends the list or
outdents it, a quote goes on with its `>` marks as in a note ([[Callouts]]), Shift+Enter is a plain new line, and Tab and Shift+Tab indent or outdent the line, or every line of the
selection. With a list of links open, Enter and Tab pick from it. Ctrl+Z takes back one such step.

There are three places a capture can go. In the first the text is a new note, as **New note from template** makes it
(the `folder` and `filename` of the template). In the second it goes under a heading of a note. In the third it goes
into today's entry of a journal note. A note or a heading that is not there is made. If the window is open while you rename
or move the note (or its folder) in Shale, the text goes into the note at its new place. If the note was there when the window
opened and is gone when you press Done (moved by another program, or deleted), Shale says so and keeps the text in the
window; it does not make a second note.

**Meeting minutes** into a new note of the folder Meetings, with the topic in its name:

```
---
template:
  name: Meeting minutes
  kind: capture
  key: m
  folder: Meetings
  filename: "{{date}} {{prompt:Topic}}"
  capture: {target: new-note}
---
# {{prompt:Topic}}

## Attendees

- {{people:Attendees}}

## Notes

{{cursor}}
```

**Journal**: a line in the entry of today of the note `Journal`. The heading of the entry (`## 2026-12-10`) is added at
the end of the note when today has none, and the line goes under it; a second capture the same day goes below the first.
`date-heading` is a date format, `YYYY-MM-DD` by default.

```
---
template:
  name: Journal
  kind: capture
  key: j
  capture: {target: journal, file: Journal, date-heading: YYYY-MM-DD}
---
{{time}} {{prompt:What happened}}
```

**Todo** under the heading `Today` of the heading `Inbox` of the note `Tasks`. `heading` is a path of headings: each
part is looked for below the one before it, whatever its case. The text goes at the end of that heading's part (with
`position: prepend` right after the heading line). A list item that follows a list continues the list; other text gets a
blank line before it. A heading that is not there is added below the last one that is, and a note that is not there is
made.

```
---
template:
  name: Todo
  kind: capture
  key: t
  capture: {target: heading, file: Tasks, heading: "Inbox/Today", position: append}
---
- [ ] {{prompt:What}}
```

`file` and `heading` take the same placeholders as the text. `file` is a note name, found anywhere in the vault, or a
path; a name that no note has makes the note in the `folder` of the template. **Keys**: a key is one or more letters
or digits. One key picks the template at once. A key of several characters (`wm`) sits under its first character: press
`w` and the menu shows the keys below it, named by the `group:` of the first template that uses it (add `group: Work`
to its `capture:` block; without one the menu says the letter). Esc goes up one level and then closes. A template whose
key is the same as an earlier one, or is a prefix of one, or has one as its prefix, is not in the menu; the menu says
how many keys clash, and the list of template problems names them. `{{selection}}` is the text selected in the open note.

The properties of a capture template (`tags: [decision]`) go into the properties of the note that gets the text, and not
into the text: the capture window shows only the new text. It is the same merge as **Insert template** makes: a property
the note lacks is added, a list such as `tags` gets the new entries, and a property with another value asks you, after the
template's questions and before the window opens, to **Keep** it, **Overwrite** it, **Add** to a list, or keep or overwrite
all the rest. Esc in a question writes nothing and opens no window. The `created` and `modified` that Shale stamps on the
template are never copied, nor are the properties that an add-on owns. A note that does not exist yet is made with them. A
capture into a new note gets the properties of its template, as always.

An open note takes the text and the properties in its buffer as one undo step (Ctrl+Z takes it out again). A note that is not open is read
again just before it is written, so a change that another program made meanwhile is kept, and it is written in one piece.

From a shortcut of your desktop, `shale capture m` opens the capture of the key `m` in the running Shale and brings its
window to the front; `shale capture m "some text"` makes the text `{{selection}}`. Without a running Shale it says so
(exit code 5), an unknown key exits with 2 and names the key. `shale capture --list` prints the keys and names, one per
line; the shell completions use it for the key. See [[Command line]].

# Notes made from a template of an add-on

Such a note is an ordinary note. It does not remember where it came from, no add-on can change it later, and the
properties `publish` and the property of every publishing target of an add-on (for the XWiki, `xwiki`) are not copied from the
template, so a template cannot publish or send a note by itself. A template of an add-on may also have page options for its
target (for the XWiki, the page layout); a note made from it while that target is switched off does not get them either.
