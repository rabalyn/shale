# Shale interface texts, English: the source of truth (LANG-001, ADR-0071).
# One message per text. Copy this file to translate (docs/userguide/Translating Shale.md).

language-name = English

# Numbers: the separator between groups of three digits (LANG-011).
number-group = ,

# The command palette (LANG-014).
palette-title = Command palette
palette-hint = Type a command…
palette-no-match = Nothing matches
palette-group-global = Global
palette-matches =
    { $count ->
        [one] { $shown } match
       *[other] { $shown } matches
    }
palette-hint-item = { $key } { $what }
palette-key-next = next
palette-key-previous = previous
palette-key-next-group = next group
palette-key-previous-group = previous group
palette-key-run = run
palette-key-close = close

# Settings → Appearance → Language (LANG-009).
settings-language = Language
settings-language-system = System
settings-language-not-found = { $tag } (not found)
settings-language-failed = { $file }: { $reason }

# templates #1207
tpl-ph-title = the name of the new note
tpl-ph-date = today's date, as 2026-12-03
tpl-ph-time = the time now, as 09:05
tpl-ph-date-format = today's date in your own format
tpl-ph-cursor = where the cursor goes
tpl-ph-selection = the text selected in the open note
tpl-ph-clipboard = the text on the clipboard
tpl-ph-link = a link to the note that was open
tpl-ph-prompt = a question, your answer goes here
tpl-ph-prompt-choices = a question with choices, the first is the default
tpl-ph-prompt-again = the answer to an earlier question, once more
tpl-ph-people = a question for people, one line per person
tpl-ph-people-again = the people of an earlier question, once more
tpl-letter-year4 = year, four digits
tpl-letter-year2 = year, two digits
tpl-letter-month = month
tpl-letter-day = day
tpl-letter-hour = hour, 00 to 23
tpl-letter-minute = minute
tpl-letter-second = second
tpl-unknown-placeholder = not a placeholder: stays as written

# templates #1203
palette-person-typed = Use “{ $name }” as typed
palette-person-none = Nobody picked yet
palette-person-picked = Picked: { $names }
palette-person-end = Enter on an empty field ends the list

# templates #1211
tpl-merge-title = Insert "{ $template }"
tpl-merge-header = { $title } · key { $i } of { $n } that differ
tpl-merge-field = { $key }: keep { $old } or use { $new }?
tpl-merge-keep = Keep { $old }
tpl-merge-overwrite = Overwrite with { $new }
tpl-merge-add = Add the new entries of { $new }
tpl-merge-keep-rest = Keep all the rest
tpl-merge-overwrite-rest = Overwrite all the rest
tpl-merge-empty = (empty)
tpl-merge-added = Added: { $keys }
tpl-merge-same = Same: { $keys }
tpl-merge-kept = Kept: { $keys }
tpl-merge-kept-created = created ({ $date })
tpl-merge-kept-created-undated = created
tpl-merge-kept-owned = { $key } (owned by { $owner })
tpl-merge-owner-shale = Shale
tpl-merge-closed = The note is not open for editing any more, so nothing was inserted

# templates #1215
palette-event-label = Event
palette-event-field = Event: …
palette-event-today = Today
palette-event-all-day = all day
palette-event-untitled = (no title)
palette-event-planner = Planner…
palette-event-planner-key = Tab
palette-event-none = No event
palette-event-refresh = Refresh the calendars
palette-event-as-of = Calendar data as of { $time }
palette-event-own = Your replies: { $replies }
palette-event-keys = Tab opens the planner, Enter picks, Esc cancels
palette-planner-day = Day
palette-planner-week = Week
palette-planner-month = Month
palette-planner-search = Search events in ±1 year…
palette-planner-no-match = No event matches
palette-planner-more = + { $shown } more
palette-planner-keys = Arrows move, PgUp and PgDn change the range, D W M switch the view, / searches, Enter picks, Esc goes back
palette-weekday-0 = Mon
palette-weekday-1 = Tue
palette-weekday-2 = Wed
palette-weekday-3 = Thu
palette-weekday-4 = Fri
palette-weekday-5 = Sat
palette-weekday-6 = Sun
palette-update-from-event = Update the note from its calendar event
tpl-ph-event-title = the title of the calendar event you pick
tpl-ph-event-start = when the event starts, like the date and the time
tpl-ph-event-start-format = when the event starts, in your own format
tpl-ph-event-end = when the event ends, like the date and the time
tpl-ph-event-end-format = when the event ends, in your own format
tpl-ph-event-date = the day the event starts
tpl-ph-event-time = the time the event starts
tpl-ph-event-location = the place of the event
tpl-ph-event-organizer = who organizes the event, as a link when you know them
tpl-ph-event-attendees = the attendees, one line each, with their reply
tpl-ph-event-description = the description of the event
tpl-ph-event-url = the link of the event
tpl-ph-event-calendar = the name of the calendar
tpl-event-fallback-title = Meeting
tpl-event-reply-accepted = accepted
tpl-event-reply-declined = declined
tpl-event-reply-tentative = tentative
tpl-event-reply-none = no answer
tpl-event-update = Update from event
tpl-event-update-title = Update from "{ $title }"
tpl-event-update-no-key = This note has no calendar event
tpl-event-update-missing = The event of this note was not found in the calendars that are shown
tpl-event-update-same = The event has not changed since this note was made
tpl-event-update-nothing = The event changed, but nothing in the note's properties needs to change
calendar-meeting-note = Meeting note
calendar-meeting-note-hover = Open the note that was made from this event
settings-own-addresses = Your other addresses
settings-own-addresses-hint = Shared or functional addresses that invitations are sent to, for each CalDAV account, separated by commas. An event counts as declined only when every address of yours that is invited declined.
settings-own-addresses-example = shared@example.com, team@example.com

# templates #1204
link-make-title = Make “{ $name }”
link-make-use = Use { $name } ({ $why })
link-make-same-email = same e-mail
link-make-same-name = same name
link-make-person = New person in { $book } (no date prefix)
link-make-note = New note in { $folder }
link-make-another = New note in another folder…
link-make-folder = Make “{ $name }” in
link-make-root = the top of the vault
link-attendees-heading = Attendees
person-created-failed = Could not write the date it was made into “{ $name }”: { $why }
person-move-taken = “{ $folder }” already has a “{ $name }”

# templates #1206
example-h-notes = Notes
example-h-attendees = Attendees
example-h-agenda = Agenda
example-h-decisions = Decisions
example-h-actions = Action items
example-h-plan = Plan
example-h-log = Log
example-h-done = Done
example-h-goals = Goals
example-h-todos = Todos
example-h-review = Review
example-label-todo = Todo
templates-examples-title = Example templates
templates-examples-hint = Adds a Person, a Meeting, a Daily, a Weekly and a Quick note template, and the captures for a journal entry and a todo of the week, to the group Examples. Files that are there are skipped; nothing is overwritten.
templates-examples-rules = Also add the folder rules for them (a folder that has a rule keeps it)
templates-examples-book = Also add the address book Addressbook
templates-examples-button = Add the example templates
templates-examples-done = Example templates: { $files } written, { $skipped } skipped (already there), { $rules } folder rules and { $book } address book added
templates-examples-failed = Could not add the example templates: { $reason }
tpl-ph-week-start = the first day of this week, as 2026-12-07
tpl-ph-week-end = the last day of this week, as 2026-12-13
tpl-ph-week-start-format = the first day of this week in your own format
tpl-ph-week-end-format = the last day of this week in your own format
tpl-letter-iso-year = year of the ISO week, four digits
tpl-letter-iso-week = ISO week, two digits
start-create-examples = Create vault with examples
start-create-examples-hover = A new vault with example templates for people, meetings, a daily and a weekly journal and quick notes
start-create-empty = Create empty vault
start-create-empty-hover = A new vault with nothing in it

# templates #1215 (people of Update from event)
tpl-event-removed = removed from the event
tpl-event-person-header = { $title } · person { $i } of { $n }
tpl-event-person-added = { $name } is invited now: add them to the attendees?
tpl-event-person-add = Add them to the attendees
tpl-event-person-skip = Skip
tpl-event-person-removed = { $name } is not invited any more: what about their line?
tpl-event-person-strike = Strike the line through
tpl-event-person-remove = Remove the line
tpl-event-person-keep = Keep the line
tpl-event-person-missing = Not in the note any more: { $names }

# add-on pages #1093 (Settings → Add-ons and the page of each add-on)
addon-page-open-link = Open the page of { $name }
addon-page-add-ons-note = An add-on's settings are on its own page below Add-ons.
addon-page-not-installed-line = { $name } is not installed
addon-page-switch-line = Switch and permissions:
addon-page-switch-link = Settings → Add-ons
addon-page-off-note = { $name } is switched off. Its settings are shown as they are stored and cannot be changed until it is on.
addon-page-off-button = Click here to enable { $name }
addon-page-missing-note = { $name } is not installed.
addon-page-missing-button = Click here to install { $name }
addon-page-no-settings = { $name } has no settings.
addon-page-publishing-line = The settings of { $sink } are on the page of its add-on.
addon-page-links-refused = Links not shown:
addon-page-link-refused = { $name }: { $reason }
addon-page-links-refused-more = and { $count } more
importer-page-read-from = Read from
importer-page-into-folder = Into a new folder
importer-page-cancel = Cancel
importer-page-another = Import another
importer-page-no-vault = Open a vault first: the notes go into a new folder of it.

# links of the add-ons at the places of the host #1240 (the Import dialog and page, the new-note menu, the chat view, the Add-ons page)
import-more-ways = More ways to import
addon-link-tip = { $name } add-on
addon-links-more = and { $count } more…
addon-links-more-tip = There are more links of add-ons than fit here: see Settings → Add-ons

# web clipper page #1093 (Settings → Web clipper, below Add-ons)
clipper-page-name = Web clipper
clipper-page-extension-title = Browser extension
clipper-page-extension-get = The extension is installed in the browser: from the store listing of the browser, or from the package of the extension in each Shale release. Then tick the browser below, so that it can hand saved pages to Shale.
clipper-page-extension-options = What a save takes (the article or the whole page) and how pictures are saved are set in the browser, on the settings page of the extension, not here.
