# Shale interface texts, English: the source of truth (I18N-001, ADR-0071).
# One message per text. Copy this file to translate (docs/userguide/Translating Shale.md).

language-name = English

# Numbers: the separator between groups of three digits (I18N-011).
number-group = ,

# The command palette (I18N-014).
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

# Settings → Appearance → Language (I18N-009).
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
tpl-event-refreshing = Loading the calendars again; open the step once more to see the new events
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
