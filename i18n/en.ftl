# Shale interface texts, English: the source of truth (LANG-001, ADR-0071).
# One message per text. Copy this file to translate (docs/userguide/Translating Shale.md).

language-name = English

# Numbers: the separator between groups of three digits (LANG-011).
number-group = ,
number-decimal = .

# Dates, the month and weekday names and the patterns they are put in (LANG-011).
date-month-1 = January
date-month-2 = February
date-month-3 = March
date-month-4 = April
date-month-5 = May
date-month-6 = June
date-month-7 = July
date-month-8 = August
date-month-9 = September
date-month-10 = October
date-month-11 = November
date-month-12 = December
date-month-short-1 = Jan
date-month-short-2 = Feb
date-month-short-3 = Mar
date-month-short-4 = Apr
date-month-short-5 = May
date-month-short-6 = Jun
date-month-short-7 = Jul
date-month-short-8 = Aug
date-month-short-9 = Sep
date-month-short-10 = Oct
date-month-short-11 = Nov
date-month-short-12 = Dec
date-weekday-1 = Monday
date-weekday-2 = Tuesday
date-weekday-3 = Wednesday
date-weekday-4 = Thursday
date-weekday-5 = Friday
date-weekday-6 = Saturday
date-weekday-7 = Sunday
date-weekday-short-1 = Mon
date-weekday-short-2 = Tue
date-weekday-short-3 = Wed
date-weekday-short-4 = Thu
date-weekday-short-5 = Fri
date-weekday-short-6 = Sat
date-weekday-short-7 = Sun
date-long = { $weekday }, { $day } { $month } { $year }
date-short = { $weekday }, { $day } { $month } { $year }
date-moment = { $date }, { $time }

# Money: where a currency sign ($, €) or its three letters stand (LANG-025).
money-sign = { $minus }{ $sign }{ $number }
money-letters = { $minus }{ $sign } { $number }

# Texts of add-ons (#1230): one that no file has, and a value of a sort Shale does not know.
i18n-text-missing = Text missing

# The common words that add-ons use (ADR-0092, EXT-582).
addon-common-add = Add
addon-common-all = All
addon-common-back = Back
addon-common-cancel = Cancel
addon-common-clear = Clear
addon-common-close = Close
addon-common-copy = Copy
addon-common-delete = Delete
addon-common-details = Details
addon-common-done = Done
addon-common-edit = Edit
addon-common-error = Error
addon-common-loading = Loading
addon-common-more = More
addon-common-name = Name
addon-common-new = New
addon-common-next = Next
addon-common-no = No
addon-common-none = None
addon-common-open = Open
addon-common-open-in-the-browser = Open in the browser
addon-common-refresh = Refresh
addon-common-remove = Remove
addon-common-save = Save
addon-common-search = Search
addon-common-settings = Settings
addon-common-today = Today
addon-common-try-again = Try again
addon-common-undo = Undo
addon-common-unknown = Unknown
addon-common-yes = Yes
# A language file of an add-on that is not used, with the reason (LANG-019).
addon-page-language-file = { $name }: { $reason }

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
tpl-merge-title-capture = Capture "{ $template }"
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
tpl-capture-drop-ins = Into the open note
tpl-capture-captures = Captures
tpl-menu-new-notes = New-note templates
tpl-merge-closed = The note is not open for editing any more, so nothing was inserted
tpl-insert-closed = The note is not open for editing, so nothing was written
property-changed-meanwhile = not saved: the note says “{ $value }” now
insert-changed = The note changed meanwhile, so nothing was inserted
tpl-insert-changed = The note changed while the template was asked, so nothing was inserted
tpl-insert-unreadable = This note could not be read, so nothing is inserted into it
tpl-insert-conflict = This note has a conflict copy: choose one first; nothing was inserted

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
tpl-ph-event-details = one line for each thing the event has
tpl-ph-event-join = the link to join the meeting
tpl-ph-event-categories = the categories of the event
tpl-ph-event-status = tentative, cancelled or confirmed
tpl-ph-event-repeats = how the event repeats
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
calendar-copy-link = Copy link
calendar-copy-link-hover = Copy a link to this event, to paste into a note
calendar-link-hint = Click to show in the calendar
calendar-link-hint-ctrl = Ctrl+click to show in the calendar
calendar-link-missing = The event is not in any calendar that is switched on.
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
example-h-goal = Goal
example-h-team = Team
example-h-status = Status
example-h-date = Date
example-h-decided-by = Decided by
example-h-why = Why
example-h-cost = Cost
example-h-effort = Effort
example-h-when = When
example-h-what = What
example-h-where = Where
example-h-packing = Packing list
example-h-travellers = Travellers
example-h-preparation = Preparation
example-h-questions = Questions
example-h-bring = To bring
example-h-decision = Decision
example-h-source = Source
example-h-summary = Summary
example-h-quotes = Quotes
example-h-agreed = What was agreed
example-h-next = Next steps
example-h-from = From
example-h-reply-by = Reply by
example-h-open-tasks = Open tasks
example-h-clippings = Clippings
example-label-insert = Insert
example-label-status = Status
example-label-team = Team member
example-label-subject = Subject
example-label-kind = Kind
example-label-author = Author
example-label-travellers = Traveller
example-label-goal = Goal
example-label-attendees = Attendee
example-label-what = What is decided
example-label-who = Who
example-label-task = Task
example-label-source = Source
example-label-title = Title
example-label-first = First
example-label-second = Second
example-c-planned = planned
example-c-active = active
example-c-paused = paused
example-c-book = book
example-c-article = article
example-c-to-read = to read
example-c-reading = reading
example-c-read = read
example-c-proposed = proposed
example-c-accepted = accepted
example-c-rejected = rejected
example-c-on-track = on track
example-c-at-risk = at risk
example-c-blocked = blocked
templates-examples-title = Example templates
templates-examples-hint = Adds 24 example templates in the folders New notes, Drop-in and Capture. Files that are there are skipped; nothing is overwritten.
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
tpl-event-reply-failed = The replies were not written into “{ $name }”: { $why }
tpl-event-detail-when = When
tpl-event-detail-join = Join
tpl-event-detail-location = Location
tpl-event-detail-organizer = Organizer
tpl-event-detail-calendar = Calendar
tpl-event-detail-repeats = Repeats
tpl-event-detail-status = Status
tpl-event-detail-categories = Categories
tpl-event-detail-links = Links
tpl-event-detail-attachments = Attachments
tpl-event-status-tentative = tentative
tpl-event-status-cancelled = cancelled
tpl-event-status-confirmed = confirmed
tpl-event-detail-header = { $title }: detail { $i } of { $n }
tpl-event-detail-changed = The event changed: { $old } is now { $new }
tpl-event-detail-added = New in the event: { $new }
tpl-event-detail-removed = No longer in the event: { $old }
tpl-event-detail-add = Add the line
tpl-event-detail-replace = Replace the line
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
# the engine of a PDF export is an add-on (EXT-227, #1026)
engine-missing-note = Typst needs the { $name } add-on, which is not installed.
engine-missing-button = Click here to open the install and setup of { $name }
engine-off-note = Typst needs the { $name } add-on, which is switched off.
engine-off-button = Click here to enable { $name }
# the LaTeX export and the LaTeX templates are an add-on too (EXT-275, #1239)
latex-missing-note = The LaTeX export and the LaTeX templates need the { $name } add-on, which is not installed.
latex-off-note = The LaTeX export and the LaTeX templates need the { $name } add-on, which is switched off.
addon-page-engine-line = { $name }: { $version }, fonts: { $fonts }
addon-page-engine-checking = { $name }: checking...
addon-page-engine-disabled = { $name } is disabled: { $reason }
addon-page-engine-check = Check { $name }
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

# the import looks in the vault for files it may link, before it writes #1531
import-prove-task = Looking for files the vault has already…
import-prove-running = Looking for files the vault has already… Cancel stops it.
import-prove-cancelled = Looking for files the vault has already was cancelled: nothing was imported.

# the page Excalidraw below Add-ons and the way to Settings → Drawings (#1766)
excalidraw-page-built-in = Excalidraw drawings are built into Shale: there is nothing to install or switch on.
excalidraw-page-files = Shale opens and edits .excalidraw and .excalidraw.md files.
drawings-settings-button = Drawing settings
drawings-open-how = How a drawing opens
drawings-open-plain = Without coloured cables
drawings-open-own = Each cable in its own colour
drawings-open-kind = One hue per kind of wiring
cable-hues-title = Colours of the kinds of cable
cable-colour-red = Red
cable-colour-orange = Orange
cable-colour-green = Green
cable-colour-cyan = Cyan
cable-colour-blue = Blue
cable-colour-violet = Violet
cable-colour-yellow = Yellow
cable-colour-brown = Brown
cable-colour-grey = Grey
cable-hues-own = Own colour…
cable-hues-on-light = On the light canvas
cable-hues-on-dark = On the dark canvas
cable-hues-alike = { $first } and { $second } look alike.
cable-hues-reset = Reset colours
cable-hues-reset-none = All colours are the default ones.

# web clipper page #1093 (Settings → Web clipper, below Add-ons)
clipper-page-name = Web clipper
clipper-page-extension-title = Browser extension
clipper-page-extension-get = The extension is installed in the browser: from the store listing of the browser, or from the package of the extension in each Shale release. Then tick the browser below, so that it can hand saved pages to Shale.
clipper-page-extension-options = What a save takes (the article or the whole page) and how pictures are saved are set in the browser, on the settings page of the extension, not here.

# graph: tags (LINK-058 and following, #1135)
graph-keys = Arrows: node · Tab: next · Enter: open · { $menu }: menu · + -: zoom · F, 0: fit · Shift+arrows: move · Esc: leave the node
graph-tag-forces = Tag forces
graph-tag-forces-n = Tag forces ({ $n })
graph-tag-forces-tip = Choose tags whose notes pull together: the notes that carry a chosen tag move towards the middle of that tag's notes
graph-tag-search = Find a tag
graph-tag-clear = Clear
graph-tag-none = No #tags in this vault yet.
graph-tag-strength-tip = How strongly the notes of this tag are pulled together (1 to 10)
graph-tags = Tags
graph-tags-tip = Show a node for each tag, linked to its notes
graph-tag-scope-all = All tags
graph-tag-scope-open = Tags of the open note
graph-tag-scope-open-linked = Tags of the open note and the notes it links to

# graph: dates of the rings (LINK-056) and the follow pin (LINK-040)
graph-date-created = Created
graph-date-modified = Modified
graph-rings-by = Rings by
graph-rings-by-tip = Which date the rings go by: the day a note was created, or the day it was last changed. The years, the months and the month you focus on follow it.
graph-follow = Follow the open note
graph-follow-tip = Follow the open note: the graph moves to the note you open (in any pane) and lights it. Off: the graph stays as it is.

# graph: the menus of the graph views (LINK-070 to LINK-045, #1131)
graph-view-title = View: { $name }
graph-view-name = Name of this graph view
graph-view-new = New graph view
graph-view-save-now = Save now (Ctrl+S)
graph-view-sync = Sync
graph-view-pull = Pull
graph-view-push = Push
graph-view-pull-tip = Take the layout and the filter of this graph view into the one you are in
graph-view-push-tip = Send the layout and the filter of the graph view you are in to this one
graph-view-no-other = No other graph view is open
graph-view-open = Open
graph-view-no-saved = No saved graph view yet
graph-view-forget = Forget
graph-view-forget-tip = Delete the saved file of this graph view
graph-view-history = History
graph-view-no-history = No earlier version yet
graph-view-restore-tip = Take this version into the graph view

# graph: the line above the graph, the count and the small sign (LINK-029, LINK-034, LINK-039, LINK-056, LINK-058)
graph-month-only = Show only { $month } { $year }
graph-month-all = Show all months
graph-show-all = Show all
graph-show-all-tip = Fit everything in the view, and show every month again
graph-rings-by-now = Rings by: { $date }
graph-limit-show-all = Show all { $total }
graph-limit-only-newest = Show only the 500 newest
graph-limit-only-linked = Show only the 500 most linked
graph-limit-why-newest = The graph draws at most 500 notes: the newest ones
graph-limit-why-linked = The graph draws at most 500 notes: the ones with the most links
graph-left-out-n = { $shown } left out
graph-count-notes =
    { $count ->
        [one] { $shown } note
       *[other] { $shown } notes
    }
graph-count-links =
    { $count ->
        [one] { $shown } link
       *[other] { $shown } links
    }
graph-count-links-hidden = { $links } links, { $hidden } hidden
graph-count-tags =
    { $count ->
        [one] { $shown } tag
       *[other] { $shown } tags
    }
graph-count-limited-newest = { $shown } newest of { $total } notes
graph-count-limited-linked = { $shown } most linked of { $total } notes
graph-sign-filter-off = filter: { $off } off
graph-sign-filter-focus = filter: { $focus }
graph-sign-filter-focus-off = filter: { $focus }, { $off } off
graph-sign-older-hidden = +{ $hidden } older hidden
graph-sign-hidden = +{ $hidden } hidden

# graph: the search field, its kinds, and what the graph says while a term is set (LINK-077 to LINK-084)
graph-search-hint = Search the graph…
graph-search-tip = Show only the notes that match. The query language of the search works here. / or Ctrl+F jumps to this field
graph-search-clear = Clear the search
graph-search-kind-notes = Notes
graph-search-kind-tip = Search only { $kind }{ $letter }
graph-search-kind-prefix-tip = The prefix in the text chooses the kind
graph-search-depth = Depth
graph-search-depth-tip = How many links away from a hit notes are shown. 0 shows only the hits
graph-search-addon-off = add-on off
graph-search-searching = Searching…
graph-search-partial = partial
graph-search-partial-tip = The search stopped early. Narrow the query
graph-search-none = No notes match
graph-search-hidden =
    { $count ->
        [one] { $shown } hit hidden by the filters
       *[other] { $shown } hits hidden by the filters
    }
graph-search-refused = { $source } is not in the graph
graph-search-several = Choose one kind of notes
graph-count-hits =
    { $count ->
        [one] { $shown } hit
       *[other] { $shown } hits
    }
graph-count-hits-limited = showing { $shown } of { $total } hits
graph-count-near = { $shown } nearby

# graph: the filter popup and its submenu (LINK-034 to LINK-036, LINK-048, LINK-049, LINK-053)
graph-filter = Filter
graph-filter-off = Filter ({ $off } off)
graph-filter-focus = Filter: { $focus }
graph-filter-focus-off = Filter: { $focus } ({ $off } off)
graph-filter-more = More filters
graph-filter-more-off = More filters ({ $off } off)
graph-filter-time = Time
graph-filter-years = Years
graph-filter-months = Months
graph-filter-type = Type
graph-filter-types = Types
graph-filter-none-yet = No notes yet
graph-filter-only = Only { $focus }
graph-filter-months-all-tip = Show the notes of every month again (Esc in the graph does the same)
graph-filter-all = All
graph-filter-none = None
graph-filter-show-years = Show every year
graph-filter-hide-years = Hide every year
graph-filter-show-months = Show every month
graph-filter-hide-months = Hide every month
graph-filter-show-types = Show every type
graph-filter-hide-types = Hide every type
graph-numbers-link = Numbers: Settings → Graph
graph-numbers-tip = The number of notes in this list and the limit on the links of a busy note

# graph: colours and their legend (LINK-051, LINK-052, LINK-053), the weeks of the rings (LINK-038)
graph-colours = Colours
graph-colours-now = Colours: { $mode }
graph-colours-off = Off
graph-colours-type = Type
graph-colours-age = Age
graph-settings-item = Graph settings…
graph-more-tip = More graph options
graph-age-no-date = No date
graph-age-title = Age, from
graph-age-today = today
graph-legend-more = +{ $n } more
graph-age-same = Same day
graph-age-week-before = Within a week before
graph-age-week-after = Within a week after
graph-age-month-before = Within a month before
graph-age-month-after = Within a month after
graph-age-quarter-before = Within 3 months before
graph-age-quarter-after = Within 3 months after
graph-age-year-before = Within a year before
graph-age-year-after = Within a year after
graph-age-older-before = More than a year before
graph-age-older-after = More than a year after
graph-age-same-as = the same day as
graph-age-before = { $span } before
graph-age-after = { $span } after
graph-span-days =
    { $count ->
        [one] { $shown } day
       *[other] { $shown } days
    }
graph-span-weeks =
    { $count ->
        [one] { $shown } week
       *[other] { $shown } weeks
    }
graph-span-months =
    { $count ->
        [one] { $shown } month
       *[other] { $shown } months
    }
graph-span-years =
    { $count ->
        [one] { $shown } year
       *[other] { $shown } years
    }
graph-week-short = W{ $number }

# graph: the labels of the year rings (LINK-073 to LINK-076)
graph-week-dated = W{ $number } · { $day } { $month }
graph-sticky = { $year } · { $month }
graph-sticky-week = { $year } · { $month } · { $week }
graph-label-out = − { $label }
graph-label-zoom = Zoom to { $what }
graph-label-zoom-out = Zoom out to { $what }
graph-label-day = { $day } { $month } { $year }
graph-month-short-1 = Jan
graph-month-short-2 = Feb
graph-month-short-3 = Mar
graph-month-short-4 = Apr
graph-month-short-5 = May
graph-month-short-6 = Jun
graph-month-short-7 = Jul
graph-month-short-8 = Aug
graph-month-short-9 = Sep
graph-month-short-10 = Oct
graph-month-short-11 = Nov
graph-month-short-12 = Dec
graph-month-long-1 = January
graph-month-long-2 = February
graph-month-long-3 = March
graph-month-long-4 = April
graph-month-long-5 = May
graph-month-long-6 = June
graph-month-long-7 = July
graph-month-long-8 = August
graph-month-long-9 = September
graph-month-long-10 = October
graph-month-long-11 = November
graph-month-long-12 = December

# graph: the steps of Back and Forward (LINK-054, LINK-055)
graph-back = Back: { $what }
graph-back-none = Back: nothing to undo
graph-forward = Forward: { $what }
graph-forward-none = Forward: nothing to do again
graph-back-leave-out = Leave out “{ $name }”
graph-back-bring-back = Bring back “{ $name }”
graph-back-leave-out-n =
    { $count ->
        [one] Leave out { $shown } note
       *[other] Leave out { $shown } notes
    }
graph-back-bring-back-n =
    { $count ->
        [one] Bring back { $shown } note
       *[other] Bring back { $shown } notes
    }
graph-back-year-off = Year { $year } off
graph-back-year-on = Year { $year } on
graph-back-month-off = { $month } off
graph-back-month-on = { $month } on
graph-back-type-off = Type { $type } off
graph-back-type-on = Type { $type } on
graph-back-undated-off = Undated notes off
graph-back-undated-on = Undated notes on
graph-back-tags-off = Tags off
graph-back-tags-on = Tags on
graph-back-tag-scope = Choice of tags
graph-back-focus = Focus on { $month } { $year }
graph-back-filter-change = Filter change
graph-back-search = Search “{ $term }”
graph-back-search-clear = Clear the search
graph-back-search-change = Search change

# search: the button that shows the search in a graph view (NAV-082)
search-show-in-graph = Graph
search-show-in-graph-tip = Show this search in a graph view
graph-view-save-failed = Could not save the graph view “{ $name }”: { $why }
graph-view-forget-failed = Could not delete the saved graph view: { $why }
graph-leave-waiting = Waiting for the vault's files to be free, to save the graph views…
graph-leave-still-busy = The vault's files are still in use, so the vault is not left and the graph views are not lost. Try again when the sync or the save is done
graph-view-kept-in-recovery = The graph view “{ $name }” could not be saved in the vault, because the vault's files were in use. Its file is kept here instead: { $where }
graph-view-kept-after-failure = The graph view “{ $name }” could not be saved in the vault. Its file is kept here instead: { $where }
graph-view-not-kept = The graph view “{ $name }” could not be written and could not be kept either: { $why }
graph-view-busy = The vault's files are in use by a sync or a save, so the graph view was not written or deleted. Nothing is lost: try again in a moment.
graph-view-kept = The graph view “{ $name }” was changed elsewhere in the meantime. Yours was saved; the other version is kept as { $copies }.

# settings: the Graph tab (LINK-065, LINK-066)
settings-graph-colours = Colours of the note types
settings-graph-colours-hint = The graph colours a note by its type. A colour of the colour scheme is used until you choose one; it is the same in a dark and a light scheme as far as it reads there. Add-ons can add types; every `type:` value your notes have is listed with its own colour (the value of an add-on that is off dimmed), and what you chose for the types of an add-on that is off comes back with the add-on. Stored in the settings file of this computer.
settings-graph-colour-tip = Choose the colour of this type
settings-graph-addon = ({ $addon })
settings-graph-addon-off = ({ $addon }, off)
settings-graph-reset = Reset
settings-graph-reset-tip = Back to the colour of the colour scheme
settings-graph-type-skipped = A note type was skipped: { $problem }
settings-graph-links = Links of a busy note
settings-graph-limit = Limit the links of a busy note
settings-graph-limit-tip = In the year rings: a note with many links draws only its newest ones; point at it to see them all
settings-graph-limit-over = more than
settings-graph-limit-keep = links: only the newest
settings-graph-top = Most linked notes
settings-graph-top-count = Notes in the list of the most linked
settings-graph-numbers-hint = These numbers are kept in this vault. The years, the months and the notes the graph leaves out are set in the graph itself, in its filter.

# note types: the names of the types of Shale (LINK-064, LINK-067)
note-type-notes = Notes
note-type-drawings = Drawings
note-type-boards = Boards
note-type-persons = Persons
note-type-mails = Mails
note-type-events = Events
note-type-clippings = Clippings and posts
note-type-chats = Chat archives
note-type-missing = Missing notes
note-type-other = Other

# the logins registry (EXT-194): Settings → Add-ons → Logins, and the choice of a login in an account
settings-logins-title = Logins
settings-logins-intro = A login is a server and a user name that more than one add-on can use. The password is kept in the system keyring and is never shown to an add-on.
settings-logins-none = No login yet.
settings-logins-new = New login
settings-logins-edit = Edit
settings-logins-remove = Remove
settings-logins-name = Name
settings-logins-address = Address
settings-logins-user = User name
settings-logins-password = Password
settings-logins-password-keep = empty: keep the stored one
settings-logins-save = Save
settings-logins-cancel = Cancel
settings-logins-form-new = New login
settings-logins-form-edit = Edit the login
settings-logins-saved = Saved the login
settings-logins-removed = Removed the login. Its password goes from the keyring when the settings are saved.
settings-account-removed = Removed the account. Its notes stay in the vault; its stored secrets go from the keyring when the settings are saved.
login-field-none = (no login)
login-field-new = New login
login-field-edit = Edit

# calendars of an add-on (EXT-195, EXT-187)
calendar-addon-missing = This calendar needs the add-on { $name }, which is not installed.
calendar-addon-off = This calendar needs the add-on { $name }, which is switched off.

# a keyring that does not answer (CHAT-231)
chat-keyring-silent = The system keyring did not answer. The sign-in is kept; Shale tries again.

# the calendar settings and the calendar pane (EXT-199, EXT-195, EXT-187)
calendar-caldav-not-moved = This calendar is waiting for the CalDAV add-on: it moves there when Shale starts with the add-on installed and switched on.
calendar-pane-unavailable = Calendars that cannot be loaded now
calendar-account-button = Account
calendar-account-hover = The server, user name and password of this calendar are those of its account: change them in Settings → Add-ons
calendar-add-heading = Add CalDAV calendars
calendar-add-no-account = CalDAV is an add-on that ships with Shale. Add an account of it, then come back here to find its calendars.
calendar-add-account = Account
calendar-add-account-button = Add a CalDAV account
calendar-add-account-hover = Opens Settings → Add-ons with the form of a new account. What you changed here is kept.
calendar-find-button = Find calendars
calendar-find-hover = Ask the server which calendars this account has
calendar-find-label = Looking for the calendars of { $name }…
calendar-find-running = The look for calendars is still running.
calendar-find-failed = Could not find calendars: { $why }
calendar-find-lost = the look for calendars stopped unexpectedly
calendar-find-stopped = The look for calendars was stopped.
calendar-find-found =
    { $count ->
        [one] Found { $shown } calendar. Tick the ones to add.
       *[other] Found { $shown } calendars. Tick the ones to add.
    }
calendar-found-added = in the list
calendar-found-add-button = Add selected calendars
calendar-add-added = Added. Press Done to save.
calendar-add-note = New CalDAV calendars sync every { $minutes } minutes; change it per calendar above. Saving an event syncs its calendar right away.

secrets-kept-in = Passwords are kept in { $store }.
secrets-store-macos = the macOS Keychain
secrets-store-windows = the Windows Credential Manager
secrets-store-linux = the system keyring
secrets-no-keyring-linux = No system keyring found (install secret-tool / libsecret to use one): passwords are stored in the settings file, readable only by you.
secrets-no-keyring-macos = The macOS Keychain cannot be reached: passwords are stored in the settings file, readable only by you.
secrets-no-keyring-windows = The Windows Credential Manager cannot be used: passwords are stored in the settings file, readable only by you.
secrets-no-keyring-other = This system has no keyring support in Shale: passwords are stored in the settings file, readable only by you.
secrets-lock-failed = The system would not lock typed passwords into memory ({ $limit }), so they could end up in swap; use encrypted swap.

event-people-added =
    { $count ->
        [one] Added { $shown } new person to the address book.
       *[other] Added { $shown } new people to the address book.
    }
event-people-no-book =
    { $count ->
        [one] There is no address book to add { $shown } new attendee to: no person note was made.
       *[other] There is no address book to add { $shown } new attendees to: no person notes were made.
    }
event-people-failed = Could not make the person note for { $name }: { $why }
event-attendees-no-address = No e-mail address, so not written to the event: { $names }
event-attendees-same-address = On the event already by their e-mail address, not added again: { $names }
event-attendees-more = and { $n } more

# Contact groups (PPL-039 to PPL-046): the words of the markers in a group block, the card, the questions of an insert.
group-marker-removed = removed
group-marker-added = added
group-marker-changed = changed
group-card-label = Groups
group-list-suffix = group
group-label-of = { $name } ({ $of })
group-insert-pick = Group to insert
group-insert-how = Insert the group
group-insert-link = Insert the link to the group
group-insert-people = Insert all its people
group-insert-boxes = Insert all its people with tick boxes
group-insert-none = There is no group in the address books yet. To make one, write a note there with "type: group" and its people in "members".
group-insert-missing = Members without a person note, left out: { $n } ({ $names })
palette-insert-group = Insert group…
tick-task-pick = Tick a to-do
palette-more-rows =
    { $count ->
        [one] { $shown } more: type to narrow the list
       *[other] { $shown } more: type to narrow the list
    }
tick-task-done-title = Done
tick-task-none = There is no to-do in the notes.
tick-task-ticked = Ticked “{ $task }” in { $name }
tick-task-unticked = Unticked “{ $task }” in { $name }
tick-task-undo = Undo
tick-task-not = The to-do in “{ $name }” was not changed: the note is different now or could not be written.
palette-insert-menu = Open the Insert menu
palette-link-menu = Open the Link menu
palette-thesis-insert = Open the thesis Insert menu
palette-thesis-part = Open the thesis Part menu
palette-thesis-captions = Open the thesis Captions menu
palette-cite = Insert citation…
palette-reference = Insert reference…
palette-label = Label this element…
palette-formula = Formula builder…
group-update-failed = The group lists in the notes were not updated ({ $why }). Notes: { $notes }. Change the group or the person again, or add the markers by hand.
group-update-more = and { $n } more
group-update-left = The group lists in these notes of “{ $vault }” were not updated: { $notes }. Change the group or the person again, or add the markers by hand.
group-seen-not-saved = The record of the contact groups could not be saved, so the group lists in the notes were not updated: { $why }
group-leave-still-updating = The group lists in the notes are still being updated, so the vault is not left. Try again when that is done
vault-leave-moving = Waiting for the files to be moved…
dialog-text-leave = The dialog “{ $dialog }” is open with text in it, so the vault is not left. Finish or cancel the dialog first
dialog-text-load = The vault has been read, but the dialog “{ $dialog }” is open with text in it. The vault is opened when you have finished or cancelled the dialog
dialog-text-kept = The text of the dialog “{ $dialog }” was put aside in the recovery folder: { $path }
dialog-text-lost = The text of the dialog “{ $dialog }” could not be put aside: { $why }
dialog-text-unwritten = The dialog “{ $dialog }” was closed with what was typed in it. That is not kept
dialog-text-busy = The dialog “{ $dialog }” is open with text in it, so another dialog was not opened. Close or finish it first
dialog-text-import = The dialog “{ $dialog }” is open with text in it, so nothing was imported. Close or finish it first, then drop the files again
dialog-text-paste = The dialog “{ $dialog }” is open with text in it, so nothing was pasted. Close or finish it first, then paste again
dialog-text-capture = The dialog “{ $dialog }” is open with text in it, so the capture was not started. Close or finish it first
group-update-note-failed = Could not update the group list in “{ $name }”: { $why }

# A PDF shown in a note: pages left out by the limits of one document (PDF-048, #1277).
pdf-rest-not-shown-memory =
    { $count ->
        [one] { $shown } more page is not shown: this PDF has reached its memory limit. Open the PDF to see it.
       *[other] { $shown } more pages are not shown: this PDF has reached its memory limit. Open the PDF to see them.
    }
pdf-rest-not-shown-time =
    { $count ->
        [one] { $shown } more page is not shown: drawing this PDF took too long. Open the PDF to see it.
       *[other] { $shown } more pages are not shown: drawing this PDF took too long. Open the PDF to see them.
    }

# The question before the first move of the source folders into the addons folder (ADDON-041, #1389).
addons-move-title = Move the source folders into the addons folder?
addons-move-folder = The folder: { $path }
addons-move-interrupted = A move of the source folders in this folder was interrupted: a journal of it is here. Shale has read, repaired and removed nothing of it so far. Moving takes it up again and finishes it.
addons-move-top-folder = the top folder of the vault
addons-move-group = { $notes } and { $files } move from { $from } to { $to }
addons-move-notes =
    { $count ->
        [one] { $shown } note
       *[other] { $shown } notes
    }
addons-move-files =
    { $count ->
        [one] { $shown } file
       *[other] { $shown } files
    }
addons-move-left-files =
    { $count ->
        [one] { $shown } file that an earlier move could not move is tried again first.
       *[other] { $shown } files that an earlier move could not move are tried again first.
    }
addons-move-rewrite =
    { $count ->
        [one] The links in { $shown } note are rewritten to follow what moves.
       *[other] The links in { $shown } notes are rewritten to follow what moves.
    }
addons-move-open-links =
    { $count ->
        [one] { $shown } note has links that an earlier move could not rewrite; they are tried again.
       *[other] { $shown } notes have links that an earlier move could not rewrite; they are tried again.
    }
addons-move-open-title =
    { $count ->
        [one] The links in { $shown } note could not be rewritten after the move. They are tried again at every start and with Move now; nothing else waits for them:
       *[other] The links in { $shown } notes could not be rewritten after the move. They are tried again at every start and with Move now; nothing else waits for them:
    }
addons-move-open-item = { $note }: { $why }
addons-move-open-more =
    { $count ->
        [one] and { $shown } more note
       *[other] and { $shown } more notes
    }
addons-move-count-failed = What would move could not be counted: { $why }
addons-move-hint = Nothing in this folder has been changed. The move is one entry of the history and can be stopped; what is left is moved the next time. Until you answer, nothing is written into the source folders and the add-ons wait. Not now asks again the next time Shale starts.
addons-move-yes = Move
addons-move-yes-hover = Shale remembers your answer for this folder on this computer, then moves the notes and their files.
addons-move-not-now = Not now
addons-move-not-now-hover = Nothing changes. You can still use Move now in Settings → Vault.

# the forge views: issues, pull requests, commits and CI runs of GitHub, Gitea, Forgejo and GitLab accounts (FRG-130 to FRG-139)
forge-title = Forges
forge-kind-issues = Issues
forge-kind-pulls = Pull requests
forge-kind-commits = Commits
forge-branch-label = Branch
forge-branch-default = Default branch
forge-branch-more = Load more branches
forge-kind-runs = Actions
forge-state-open = open
forge-state-closed = closed
forge-state-merged = merged
forge-state-draft = draft
forge-state-unknown = unknown
forge-ci-passed = passed
forge-ci-failed = failed
forge-ci-pending = pending
forge-ci-running = running
forge-ci-cancelled = cancelled
forge-ci-skipped = skipped
forge-ci-unknown = unknown
forge-ci-overall = CI
forge-ci = CI
forge-ci-failed-marker = CI failed on a favourite repository
forge-ci-loading = loading…
forge-ci-not-known = the state is not known
forge-ci-hover-unknown = The CI state is not loaded yet
forge-ci-hover-none = no checks
forge-ago-now = just now
forge-ago-seconds =
    { $count ->
        [one] { $shown } second ago
       *[other] { $shown } seconds ago
    }
forge-ago-minutes =
    { $count ->
        [one] { $shown } minute ago
       *[other] { $shown } minutes ago
    }
forge-ago-hours =
    { $count ->
        [one] { $shown } hour ago
       *[other] { $shown } hours ago
    }
forge-ago-days =
    { $count ->
        [one] { $shown } day ago
       *[other] { $shown } days ago
    }
forge-comments =
    { $count ->
        [one] { $shown } comment
       *[other] { $shown } comments
    }
forge-comments-title =
    { $count ->
        [one] { $shown } comment
       *[other] { $shown } comments
    }
forge-chip-open = Open
forge-chip-closed = Closed
forge-chip-all = All
forge-chip-mine = Mine
forge-chip-assigned = Assigned
forge-chip-review = Review requested
forge-chip-label = Label
forge-label-join-or = Any of these
forge-label-join-and = All of these
forge-label-word-or = or
forge-label-word-and = and
forge-no-labels = No labels on the pages that are loaded
forge-filter-hint = Filter, Enter asks the server
forge-filter-hint-branch = Filter, Enter asks for a branch
forge-run-line = { $event } on { $branch }{ $duration } · { $age }
forge-nothing-here = Nothing here.
forge-page-empty = Nothing on this page. The next page may have more.
forge-no-match = Nothing matches.
forge-loading = Loading…
forge-retry = Try again
forge-failed = The forge did not answer: { $why }
forge-too-big = The forge's answer is too big for Shale to show.
forge-not-running = The forge add-on is not running. What was loaded is shown.
forge-footer-approx = { $shown } shown. The count is not exact because Shale combines or filters the results
forge-footer-count = { $shown } of { $total }
forge-footer-shown = { $shown } shown
forge-updated = updated { $age }
forge-stale = stale, refreshing
forge-refresh = Refresh
forge-shortened = The text is longer than this and was shortened. Open it in the browser to read the rest.
forge-no-account = No forge account yet. Add one in Settings → Add-ons → Forges.
forge-add-account = Open the add-on's page
forge-choose = Choose a list in the tree.
forge-tree-favourites = Favourites
forge-tree-more = More repositories…
forge-tree-failed = Not read: { $why }
forge-favourite-gone = { $repo } (not found)
forge-favourite-add = Add { $repo } to the favourites
forge-favourite-remove = Take { $repo } off the favourites
forge-favourite-not-changed = The favourite { $repo } was not changed: { $why }
forge-favourite-read-only = the settings file of this computer cannot be written
forge-search-hint = Find a repository by name
forge-search-all = Search issues…
forge-search-all-hover = Search the issues and pull requests of the forges with these words
forge-search-partial = Only the repositories read so far are searched. Open an account, or choose "More repositories", to read more.
forge-back-tree = Back to the tree
forge-back = Back to the list
forge-close = Close the detail
forge-opened-by = opened by { $author } { $age }
forge-assigned = Assigned to { $names }
forge-milestone = Milestone { $name }
forge-branch = Branch { $name }
forge-commit-files =
    { $count ->
        [one] { $shown } file
       *[other] { $shown } files
    }
forge-open-browser = Open in browser
forge-copy-link = Copy link
forge-copy-md-link = Copy as Markdown link
forge-follow = Follow
forge-follow-hover = Makes a note of this item in your vault, after you click. The note is brought up to date while its repository is one of the account's favourites; the part below "My notes" is yours.
forge-follow-hover-unlisted = Makes a note of this item in your vault, after you click. Its repository is not one of the account's favourites, so the note will not be kept up to date.
forge-follow-no-vault = Open a vault to make a note of this item.
forge-following = Making the note…
forge-following-hover = The note is being made.
forge-follow-handed = Note on its way
forge-follow-handed-hover = Shale has taken the note and writes it as soon as the folder is allowed. This button opens it then.
forge-open-note = Open the note
forge-open-note-hover = Opens the note of this item in your vault.
forge-follow-done = The note of { $name } is on its way into your vault.
forge-follow-failed = The note was not made: { $why } Nothing was written to the forge.
forge-follow-other-vault = another vault was opened before the forge answered. Press Follow again in the vault that should hold the note.
forge-more-comments = More comments
forge-log-show = Show the log
forge-log-show-hover = Asks the forge for the last lines of this job's log. Nothing is asked before you click.
forge-log-hide = Hide the log
forge-log-loading = Loading the log…
forge-log-title = Log of { $name }
forge-log-failed = The log could not be shown: { $why }
forge-log-empty = The log is empty.
forge-log-cut = Only the end of the log is shown.
forge-log-memory = A log can hold a secret that the job printed. Shale keeps it in memory only and forgets it when you hide it or look at something else.
forge-addon-missing = The forge views need the add-on { $name }, which is not installed.
forge-addon-off = The forge views need the add-on { $name }, which is switched off.
forge-cmd-open-issue = Forge: open issue…
forge-cmd-open-repo = Forge: open repo…
forge-cmd-refresh = Forge: refresh
forge-cmd-pick-repo = Choose a repository
forge-cmd-issue-number = Number of the issue
forge-cmd-bad-number = The number of an issue is digits, such as 12 or #12.
forge-cmd-no-repos = No repository is a favourite yet. Open the Forges view and click the star of a repository.
forge-cmd-no-list = Open a list of a forge in this tab first.
forge-link-host = Opens { $host }
forge-link-clash = The prefix “{ $prefix }” for [[ is used by another add-on. Choose another one in the settings of the Forges add-on, under “Prefix after [[”.
forge-link-invalid = “{ $prefix }” cannot be a prefix for [[: use one to eight letters or digits. Change it in the settings of the Forges add-on, under “Prefix after [[”.
forge-link-header = Forges
forge-link-empty = Nothing from the forges is indexed yet. Name your favourite repositories in the account's settings and let the add-on sync once.
forge-link-nomatch = No issue, pull request, commit or repository found for this text.
forge-card-labels = Labels: { $labels }
forge-card-updated = Updated { $ago }
forge-card-author = by { $author }
forge-card-ci = CI: { $state }
link-chip-hint = Click to open it in Shale · Ctrl+click (Cmd on a Mac) to open it in your browser
link-chip-hint-editor = Click to open it in Shale · Shift+click to open it in your browser · Ctrl+click to edit
link-chip-hint-editor-ctrl = Ctrl+click to open it in Shale · Ctrl+Shift+click to open it in your browser
link-at-changed = The text at this place changed. No link was written.
link-cmd-insert = Insert a link from { $name }
link-prefix-keys = ↑↓ or Ctrl+J/K to move · Enter or click to pick · Esc to close
link-download-button = Download
link-download-button-for = Download { $name }
link-download-switch = Link or download
link-download-size = Size: { $size }
link-download-location = Location: { $location }
link-download-next-size = Next size
link-download-toggle-location = Keep or remove the location
link-download-original = original size
link-download-pixels = { $side } px
link-download-up-to = up to { $side } px
link-download-with-location = with location
link-download-without-location = without location
link-download-kept = location kept
link-download-removed = location removed
link-download-none = no location found
link-download-unknown = location unknown
link-refusal-unknown = Shale does not know this kind of picture: choose the original with the location kept, or a smaller size with the location removed.
link-refusal-cannot-open = Shale can't remake a { $format } picture like this: choose the original with the location kept, or a smaller size with the location removed.
link-refusal-animated = Shale can't remake an animated picture: choose the original with the location kept, or a smaller size with the location removed.
link-refusal-too-large = The picture is too large for Shale to remake: choose the original with the location kept, or a smaller size with the location removed.
link-refusal-broken = Shale can't read this picture safely: choose the original with the location kept, or a smaller size with the location removed.
link-refusal-cannot-keep = Shale can't read the location of this picture: choose the original with the location kept, or remove the location.
link-refusal-server-picture = Only a smaller size with the location removed can be saved from the picture that the server made.
link-refusal-not-certain = Shale could not make sure that the new picture is right, so nothing was saved.
link-cmd-download = Insert { $label } (download into the vault)
link-download-cancelled = the download was cancelled.
link-download-timeout = the add-on did not answer in time.
link-download-not-fetched = the add-on could not fetch the file.
link-download-forbidden = the key may not read the original. Choose a smaller size with the location removed.
link-download-bad-answer = the answer of the add-on could not be read.
link-download-arrived-incomplete = the download arrived incomplete, try it again.
link-download-size-unknown = size unknown
link-download-saved = Saved { $file }: { $pixels }, { $location }.
link-download-reused = { $file } is in the vault already: { $pixels }, { $location }.
link-download-server-cannot-open = This is the server's own picture, because Shale can't remake the original.
link-download-server-forbidden = This is the server's own picture, because the key may not read the original.
link-download-failed = Not downloaded, the note keeps the web link: { $why }
link-download-not-linked = The note keeps its text: the web link that was written is not there exactly once any more.
link-download-in-copy = The note was changed by another program: the embed is in its copy, not in the note.
link-download-incomplete = The picture may be incomplete.
link-download-running = Downloading a picture…
link-download-already = This file is being downloaded already.
link-download-no-account = Not downloaded: the account of the add-on is not there any more.
link-download-demo = This is a made-up account: nothing can be downloaded.
link-consent-title = Save files from { $name } in this vault?
link-consent-text = A file you pick for download from { $name } ({ $host }) is saved in the media folder of this vault ({ $folder }), and its web link in the note becomes the file.
link-consent-hint = You are asked once for this vault on this computer. A link without a download needs no permission.
link-consent-allow = Allow
link-consent-no = No
link-consent-not-kept = The answer could not be kept: { $why }
link-search-searching = Searching …
link-search-none = Nothing found
link-search-failed = The search failed
link-search-short = Type at least { $count } characters to search
link-search-clash = The prefix “{ $prefix }” for [[ is already in use. Choose another one in the settings of the add-on “{ $name }”.
link-pages-more = More results
link-pages-loading = Loading more
link-pages-all = These are all results.
link-pages-capped = The server gives no more results.
link-pages-full = There are more, but this list holds no more rows.
link-pages-failed = Loading more failed. Scroll to try again.
link-card-asking = Asking { $name } …
link-card-gone = This was deleted, or this key may not see it.
link-card-forbidden = This key is not allowed to read this.
link-card-refused-key = { $name } refused the key. Check it in Settings → Add-ons → { $name }.
link-card-offline = The server cannot be reached.
link-card-unknown = { $name } has no card for this address.
link-card-failed = { $name } did not answer. Look at it in Settings → Add-ons.
link-card-refused = The answer of { $name } is not one that Shale accepts.
link-card-off = { $name } is switched off. Switch it on in Settings → Add-ons.
link-card-as-of = As of { $time }
link-card-tags = Tags: { $tags }
link-card-changed = Changed { $date }
forge-link-refused = Shale does not open this address: { $address }
forge-picture-click = Click to load the image from { $host }
forge-picture-click-alt = Click to load the image “{ $alt }” from { $host }
forge-picture-loading = Loading the image from { $host }…
forge-picture-broken = This picture can’t be shown (unsupported or damaged file).
forge-drafts-in-vault = The folder for unsent texts would lie inside the open vault, so nothing is kept there and sending is off. Open another vault, or move Shale’s data folder.
forge-drafts-nopath = This computer has no folder for Shale’s own data, so unsent texts cannot be kept and sending is off.
forge-drafts-readonly = The file of unsent texts was written by a newer Shale or cannot be read. It is left as it is, so this text cannot be saved and sending is off.
forge-drafts-write = The unsent text could not be saved: { $why }
forge-drafts-full = The file of unsent texts is full ({ $count } of at most { $limit }, or too big). Send or discard a draft first. This text is not saved.
forge-no-write = This account may not write. Turn on “May write” in its settings first.
forge-not-sent = Not sent: { $why }
forge-sent = Sent.
forge-sent-draft-left = Sent. The saved copy of the text could not be removed: { $why }
forge-refused = The forge did not take it, and nothing was changed: { $why }
forge-draft-not-saved = This text is not saved yet: { $why }
forge-unsure-restart = Shale ended while this was being sent.
forge-compose-empty = Write something first.
forge-compose-too-long = This is longer than the forge takes.
forge-compose-need-title = An issue needs a title.
forge-compose-need-pull = A pull request needs a title, a head branch and a base branch.
forge-remove-drafts =
    { $count ->
        [one] This account has { $shown } unsent text, which is removed with it. Press Remove again to remove the account.
       *[other] This account has { $shown } unsent texts, which are removed with it. Press Remove again to remove the account.
    }
forge-gate-unknown = Shale does not know this account.
forge-gate-off = This account may not write.
forge-gate-invalid = This cannot be sent: { $why }
forge-compose-comment = Write a comment
forge-act-comment = Comment on { $target }
forge-act-issue = New issue in { $repo }
forge-act-pull = New pull request in { $repo }: { $head } into { $base }
forge-confirm-close = Close { $target }?
forge-confirm-reopen = Reopen { $target }?
forge-confirm-labels = Change the labels of { $target }? Add: { $added }. Take away: { $removed }. Result: { $labels }.
forge-labels-none = no labels
forge-confirm-react = React with { $emoji } on { $target }?
forge-confirm-unreact = Take back { $emoji } from { $target }?
forge-confirm-react-comment = React with { $emoji } on a comment of { $target }?
forge-confirm-unreact-comment = Take back { $emoji } from a comment of { $target }?
forge-close-item = Close
forge-reopen-item = Reopen
forge-edit-labels = Labels…
forge-new-issue = New issue
forge-new-pull = New pull request
forge-dismiss = OK
forge-sending = Sending…
forge-created-item = Created #{ $id } { $title }
forge-created-comment = Comment of { $author } posted.
forge-created-reaction = Reaction sent.
forge-compose-title = Title
forge-compose-head = Head branch
forge-compose-base = Base branch
forge-compose-draft = Draft pull request
forge-compose-body = Write in Markdown
forge-compose-labels = Labels, separated by commas
forge-review = Review
forge-cancel = Cancel
forge-preview = Preview
forge-discard = Discard the text
forge-preview-title = This is what will be sent
forge-preview-as = As { $account } on { $host }
forge-preview-labels = Labels: { $labels }
forge-preview-draft = As a draft
forge-preview-exact = The exact text
forge-secret-warning = This looks like a password or a token ({ $start }). Send it only if you mean to.
forge-send = Send
forge-send-anyway = Send anyway
forge-close-preview = Close the preview
forge-confirm-do = Confirm
forge-unsure = It is not known whether this arrived on the forge: { $why }
forge-unsure-explain = Nothing is sent again by itself, and the text stays here. You can look on the forge.
forge-checking = Looking on the forge…
forge-check = Check on the forge
forge-found = It is there:
forge-clear-found = It is there, clear the draft
forge-send-again = Send again
forge-not-found = It was not found on the forge. You can send it again through the preview.
forge-check-failed = The check did not work, so it is still not known: { $why }
forge-labels-too-many = This item has more labels than one change can carry, so its labels cannot be edited here. Use the forge itself.
forge-labels-nothing = Nothing is added and nothing is taken away.
forge-labels-changed = The labels of this item changed meanwhile. Check the new line and confirm again; nothing was sent.
forge-draft-unreadable = The saved text of this box cannot be read, so nothing is typed over it and nothing is sent: { $why }
forge-try-again = Try again
forge-compose-label-name = A label to add
forge-add-label = Add
forge-compose-too-many-labels = An issue can carry fewer labels than that, and some names are too long. Nothing is cut: take some away.
forge-source-replaced = The connection to the forge add-on was replaced while this was on its way.
forge-no-source = The forge add-on is not connected, so nothing was sent.
forge-favourite-not-listed = This forge add-on can only show the repository on the first page of the list. Update the add-on.
forge-drafts-not-counted = The unsent texts of this account could not be counted ({ $file }: { $why }). If you remove the account anyway, they may stay in that file. Press Remove again to remove it.
forge-drafts-not-removed = The unsent texts of the removed account could not be removed from { $file }: { $why } They stay there, and Shale tries again.
forge-drafts-unreadable = The file of unsent texts cannot be read. It is left as it is.

# The settings file (config.toml) changed by another program (CFG-095, #1534).
settings-file-won = The settings file was changed by another program at the same time as these settings were changed here: { $names }. The value in the file is used.
settings-file-kept = Another version of the settings file is kept as { $path }.
settings-file-tab-changed = The file was changed by another program. Saving here replaces its text; that version is kept first as a copy beside the file.

# The window after a crash and what the next start says (#1451).
crash-title = Shale crashed
crash-intro = Shale had to stop because of an error in the program.
crash-when = When: { $time }
crash-open-view = What was open: { $view }
crash-place = Where in the program: { $place }
crash-version = Shale { $version } (build { $build })
crash-report-at = The report is saved here: { $path }
crash-missing = Text you typed in the last few seconds may be missing. Shale saves a note a few seconds after you stop typing, and at the latest 5 seconds after the first change that is not saved yet.
crash-message-title = The message of the program (it can hold text of your notes)
crash-message-cut = The message was cut after 2,000 characters.
crash-unreadable = The report could not be read: { $why }
crash-repeat = Shale crashed again soon after it started. The note or tab that opens by itself may be the cause.
crash-copy-message = Also copy the program's message, it can contain text of your notes
crash-start-again = Start again
crash-start-without-tabs = Start without the open tabs
crash-copy = Copy report
crash-open-folder = Open folder
crash-close = Close
crash-copied = The report is copied.
crash-restart-failed = Shale could not be started again: { $why }
crash-folder-failed = The folder could not be opened: { $why }
crash-desk-title = Shale crashed
crash-desk-body = Shale had to stop because of an error in the program, and the window that shows the reason could not open. The report is saved here: { $path }
crash-notice = Shale crashed last time, and the window that shows the reason could not open. The report is saved.
crash-notice-open = Open the folder
crash-notice-dismiss = Dismiss
crash-tabs-skipped = Shale started without the open tabs. The old list of tabs is saved here: { $path }
crash-tabs-kept = The old list of tabs could not be saved, so the tabs were opened as before: { $why }
crash-waiting-for-old = Waiting for the old Shale to end…
crash-old-running = The old Shale has not ended. It crashed but still holds your notes, so a second Shale does not start: two of them on one vault could damage it. End the old one in the task manager or the system monitor, or restart the computer, then try again.
crash-old-running-pid = The old Shale is the process { $pid }.
crash-try-again = Try again
crash-quit = Quit
crash-unclean = Shale did not end properly last time. No reason is known: the system may have ended it, for example because memory ran out.
crash-old-running-maybe = A Shale still holds your notes, perhaps the one that crashed, which has not ended. A second Shale does not start: two of them on one vault could damage it. End the old one in the task manager or the system monitor, or restart the computer, then try again.
update-old-running = The old Shale has not ended after the update. It still holds your notes, so a second Shale does not start: two of them on one vault could damage it. End the old one in the task manager or the system monitor, or restart the computer, then try again.
update-old-running-maybe = A Shale still holds your notes, perhaps the old one, which has not ended after the update. A second Shale does not start: two of them on one vault could damage it. End the old one in the task manager or the system monitor, or restart the computer, then try again.
crash-exec-failed = The old Shale has ended, but Shale could not start itself again: { $why }. Please start Shale by hand.

# A close that would lose text is held and asked about (DATA-037)
vault-gone = The vault folder “{ $folder }” is gone
vault-gone-notice = The vault folder “{ $folder }” is gone. Shale writes nothing there. Unsaved texts stay open and are saved when the folder is back.
vault-gone-dismiss = Dismiss
vault-replaced = The folder “{ $folder }” was replaced or connected again, and Shale cannot tell whether it is the vault you opened
vault-replaced-notice = The folder “{ $folder }” was replaced or connected again, and Shale cannot tell whether it is the vault you opened. Shale writes nothing there. Unsaved texts stay open.
vault-empty-notice = The vault folder “{ $folder }” is empty now: it is not the folder you opened. Shale writes nothing there. Unsaved texts stay open.
vault-reopen = Open this folder again
vault-reopen-ask = Shale cannot tell whether this is the vault you opened. Unsaved notes would be written into it. Use it as the vault?
vault-reopen-ask-empty = This folder is empty. Unsaved notes would be written into it. Use it as the vault?
vault-reopen-yes = Use this folder
vault-reopen-cancel = Cancel
vault-missing = The folder “{ $folder }” is not there. To make a new vault, use “Create empty vault” on the start screen.
vault-load-unsaved = The vault has been read, but “{ $file }” has changes that could not be saved yet. The vault is opened when they are saved
close-hold-title = Some text could not be saved
close-hold-body = Shale could not save these texts, and could not put them in the recovery folder either. If it closes now, they are lost.
close-hold-try = Try again
close-hold-copy = Save a copy elsewhere…
close-hold-without = Close without them
close-hold-cancel = Cancel
close-hold-confirm-title = Close and lose this text?
close-hold-lost = These texts will be lost:
close-hold-back = Back
close-hold-pick-title = Choose a folder for the copy
close-hold-pick-button = Save here
close-hold-folder-taken = no free name for the folder of the copy
move-job-title = Files are being moved
move-job-body = Moving “{$from}” to “{$to}”.
move-job-waiting = Waiting for the sync to finish with the files. Nothing is changed yet.
move-job-working = Moving the files and updating links…
move-job-meanwhile = You can go on writing in the open notes and text files. Everything else waits until this is done.
move-job-view-waits = This view is back when the move is done.
move-job-refused = Not while files are being moved. Try again when that is done
move-job-copy-failed = The safety copy of “{$name}” could not be written: {$why}
move-job-copying = Nothing was moved: files are still being copied into the vault. Try again when that is done
move-job-busy = “{$name}” is being moved. Try again when that is done
move-job-gone = “{$name}” is not there any more, so nothing was moved
move-job-unsaved = “{$name}” has changes that could not be saved, so nothing was moved
move-job-cancelled = The move was cancelled. Nothing was changed
move-job-failed = Moving “{$name}” failed: {$why}
move-job-held = another program has {$files} open. Close it there and move again.
move-job-maybe-held = another program probably has it, or a file in it, open. Close it there and move again. ({$why})
move-job-note-unsaved = its new links are in the open note but not saved yet
move-job-note-unread = it could not be read, so its links are not changed yet
move-job-unplaced = the move ended without telling where “{ $name }” is now, so no file is made for it; your text stays open
unplaced-save-as-button = Save as…
unplaced-save-as-title = Save the open file as a new file
unplaced-save-as-done = Saved as “{ $name }”
unplaced-save-as-failed = “{ $name }” was not saved as a new file: { $why }
unplaced-save-as-taken = a file or an open note has that name already; choose another one
unplaced-save-as-outside = that place is outside the vault
unplaced-save-as-hidden = no file is made in a hidden folder or with a hidden name
unplaced-save-as-kind = the new name is of another kind of file; keep the ending of the old name
text-save-utf8-button = Save as UTF-8
unplaced-save-as-charset = “{ $char }” on line { $line } is not in { $set }; choose “{ $button }” first
unplaced-canvas-gone = the file of “{ $name }” is gone
unplaced-unsaved = “{ $name }” has no file: open it and use “Save as…”, then try again
move-job-panicked = an internal error stopped it; what is left is finished at the next start
close-hold-moving-title = Files are being moved
close-hold-moving-body = Moving “{$from}” to “{$to}”. Shale closes by itself when that is done. If you close it now, the move stops where it is and goes on at the next start.
close-hold-moving-now = Close now
keep-why-full = the disk is full
keep-why-failed = something went wrong while it was being saved
keep-why-no-bytes = it cannot be turned into a file, so it cannot be copied
keep-name-files = Open files
keep-name-settings = Settings file
keep-name-rescue = Unsaved texts
keep-name-dialog-step = Open dialog
keep-name-dialog = Dialog “{ $dialog }”
keep-name-mail = Mail draft “{ $subject }”
keep-name-mail-plain = Mail draft
keep-name-post = Unsent post
keep-name-forge = Unsent forge texts
keep-name-forge-text = Unsent text for { $target }
keep-name-check = Open texts
close-hold-wait-title = A chat save is not finished
close-hold-wait-body = Shale closes by itself when it is saved. If you close without it now, it is not saved.
close-hold-wait-hint = What still waits is saved as soon as it can be.
keep-name-chat = Chat messages of “{ $room }”
keep-name-chat-step = Chat saves
keep-why-chat-sync = waits for the sync to finish
keep-why-chat-files = waits for its files
keep-why-chat-thread = waits for the messages of the thread

job-failed-search = The search failed because of an error in Shale.
job-failed-chat-accounts = A command for a chat account failed because of an error in Shale.
job-failed-chat-files = Loading or sending a chat file failed because of an error in Shale.
job-failed-mail-index = Saving to the mail index failed because of an error in Shale.
job-failed-mail-sync = Fetching mail failed because of an error in Shale.
job-failed-fonts = Reading a font for the list failed because of an error in Shale.
job-failed-keyboard-layout = Following the keyboard layout failed because of an error in Shale.
job-failed-addon-network = A network request of an add-on failed because of an error in Shale.
job-failed-read-note = A note could not be read because of an error in Shale.
job-failed-times = It happened { $count } times.
note-read-failed-one = “{ $name }” could not be read because of an error in Shale. Its file is unchanged.
note-read-failed-many = { $count } notes could not be read because of an error in Shale, among them { $names }. Their files are unchanged.
search-failed-list = The search failed, so this is not a result: notes that match may exist.
settings-file-broken = The settings file { $path } has an error and is not used until it is fixed. Changes made in the settings window are not saved until the file is fixed. The error: { $why }
settings-file-start-left-alone = Changes made in the settings window are not saved while the file is left alone.
paste-tree-busy = Nothing was pasted: the vault's files are in use by a sync or a save, so no file was copied and the note is unchanged. Paste again in a moment

# A pasted text that names files (EDIT-019).
paste-path-title = Paste a path
paste-path-question = { $count ->
    [one] The pasted text names a file:
   *[other] The pasted text names { $count } files:
  }
paste-path-more = … and { $count } more
paste-path-copy = Copy into the vault (C)
paste-path-link = Link where it is (L)
paste-path-text = Paste as text (T)
paste-path-hint = C copy · L link · T text · Esc: nothing is pasted
paste-path-moved = The note changed where you pasted, so the text was put at the cursor
paste-path-gone = { $why }, so nothing was pasted
paste-path-other-vault = Another vault is open now, so nothing was pasted
mail-tree-busy = The attachment was not saved: the vault's files are in use by a sync or a save. The mail is still open; try again in a moment
paperless-tree-busy = Paperless: the file has arrived, but the vault's files are in use by a sync or a save. It is kept and saved into the vault as soon as they are free
clip-tree-busy = the vault's files are in use by a sync or a save, so the saved web pages wait and are imported when they are free
import-tree-busy = Nothing was imported: the vault's files are in use by a sync or a save. Your choices are kept; press Import again in a moment
new-note-kept-title = The note is not made yet
new-note-kept-text = The vault's files are in use by a sync or a save, so “{ $name }” was not made. What you entered is kept: press Create again in a moment.
new-note-kept-create = Create
templates-tree-busy = Nothing was changed: the vault's files are in use by a sync or a save. Try again in a moment
files-being-moved = Nothing was changed: the source folders are being moved into the addons folder. Try again when that is done
move-journal-unwritable = Nothing was moved: the note of what is about to move could not be written ({ $why })
move-journal-finished = A move had been interrupted. The links in these notes are now finished: { $notes }
move-journal-two = A move had been interrupted and left two files: “{ $old }” and “{ $new }”. Both are kept; please compare them and remove one
move-journal-split = A move had been interrupted: the files are partly in “{ $old }” and partly in “{ $new }”. Nothing was removed
move-journal-failed = A move had been interrupted, and the links of “{ $note }” could not be finished: { $why }
move-journal-waiting = A move had been interrupted, and a value that waits for “{ $note }” could not follow it: { $why }
move-journal-unreadable = The record of an interrupted move could not be read and is left as it is: { $file } ({ $why })
move-journal-damaged = The record of an interrupted move is damaged and is left as it is: { $file }
move-journal-formula = The formula picture { $file } could not be finished after the move: { $why }. The record is kept: { $journal }
move-journal-formula-two = both the old name and { $new } are there
move-journal-formula-gone = the file is not there
move-journal-formula-changed = it was changed meanwhile and is left as it is
move-journal-formula-links = a link to it could not be written
move-journal-formula-no-note = its note is not there
move-journal-newer = A newer Shale wrote the record of an interrupted move; it is left as it is: { $file }
move-journal-other-vault = The record of an interrupted move belongs to another vault and is left as it is: { $file }
pull-pending = Nothing was sent or written: a pull of the sync did not finish, so some files of the vault may be missing. Sync once, then try again
read-busy = Nothing was sent or written: the files of the vault are busy (a sync, a restore, a move or an import is changing them). Try again in a moment
flush-busy = The open notes could not be saved, so nothing was done: the files of the vault are busy, try again in a moment
flush-failed = “{ $name }” has changes that could not be saved, so nothing was done
tex-tree-busy = The document was not made: the vault's files are in use by a sync or a save. Your choices are kept; press Create again in a moment
tex-folder-gone = The document was not made: its folder was moved or renamed meanwhile. Close this window and start again in the folder
formula-tree-busy = Nothing was written: the vault's files are in use by a sync or a save. Your formula is kept; press Insert again in a moment
formula-place-gone = The note changed at this place, so the formula was not inserted. Copy it, close this window and insert it again.
thesis-place-gone = The note changed at this place, so nothing was inserted. Close this window and insert it again.
place-in-properties = Nothing was inserted: the place is in the properties at the top of the note.
table-changed-ended = The table was changed elsewhere, so editing the cell ended.
table-changed-typed = The table was changed elsewhere, so editing the cell ended. This text was not written: { $text }
table-changed-nothing = The table was changed elsewhere, so nothing was done.
table-left-typed = Another note was opened, so this text was not written into the table: { $text }
export-tree-busy = Nothing was written: the file is in the vault, whose files are in use by a sync or a save. Export or save again in a moment
paperless-remove-hover = Forgets the address, and the token once the settings are saved (it stays in the keyring while another vault uses the same server). Links and downloaded files in notes stay.
paperless-token-kept-uses = The Paperless token stays in the system keyring: the vault { $vault } uses the same server.
paperless-token-kept-missing = The Paperless token stays in the system keyring: the vault { $vault } could not be looked at (its folder is not there), so it may use the same server.
paperless-token-kept-unreadable = The Paperless token stays in the system keyring: the vault { $vault } could not be looked at (its settings cannot be read), so it may use the same server.
paperless-token-kept-pending = The Paperless token stays in the system keyring: settings of the vault { $vault } are waiting to be saved, so it may use the same server.
paperless-token-not-removed = The Paperless token of { $server } is still in the system keyring: it could not be removed. Delete the entry there by hand if you want it gone.

# A version that only git's staging area held was kept (SYNC-153). "git add" and the rest of the command stay as they are.
staged-kept = Git's staging area held a version of { $files } file(s) that was in no commit and not in the file. Shale kept it as { $ref } before it went on. To get a file back: git show { $ref }:FILE
staged-kept-moved = Git's staging area held a version of { $files } file(s) that was in no commit and not in the file. Shale kept it as { $ref } before it moved the history. To get a file back: git --git-dir="{ $dir }" show { $ref }:FILE
staged-kept-vault = In the vault { $vault }: { $message }

# The right-click menu of the note editor (EDIT-321).
menu-cut = Cut
menu-copy = Copy
menu-paste = Paste
menu-select-all = Select all
menu-insert = Insert
menu-format = Format
menu-copy-code = Copy code
menu-table-wider = Column wider
menu-table-narrower = Column narrower
menu-table-taller = Row taller
menu-table-lower = Row lower
menu-table-equal = Equal sizes
menu-peek-wider = Peek wider
menu-peek-narrower = Peek narrower
menu-peek-taller = Peek taller
menu-peek-lower = Peek lower
menu-peek-close = Close the peek
menu-view-taller = Taller
menu-view-lower = Lower
menu-view-equal = Equal heights
menu-row-above = Row above
menu-row-below = Row below
menu-column-left = Column to the left
menu-column-right = Column to the right
menu-another-item = Another item
menu-sub-item = A sub-item
menu-quote-line = Another line
menu-nested-callout = A callout inside it
menu-heading-same = A heading of the same level
menu-heading-deeper = A heading one level deeper
menu-caption = Add a caption
menu-make-carousel = Make a carousel of it
menu-another-slide = Another picture
menu-note-link = Link to a note
menu-link-note = Note
menu-link-person = Person
menu-link-to = Link to
menu-web-link = Web link
menu-file = File or picture
menu-carousel = Image carousel
menu-heading = Heading
menu-list = List
menu-bullet-list = Bullet list
menu-numbered-list = Numbered list
menu-task-list = Task list
menu-quote = Quote
menu-callout = Callout
menu-table = Table
menu-code-block = Code block
menu-formula = Formula…
menu-rule = Horizontal rule
menu-page-break = Page break
menu-template = Template
menu-thesis = Thesis
menu-citation = Citation…
menu-reference = Reference…
menu-label = Label…
menu-heading-normal = Normal text
menu-heading-level = Heading { $level }
menu-heading-section = this section
menu-preview = Preview
menu-heading-one-deeper = one deeper
menu-heading-one-higher = one higher
menu-bold = Bold
menu-italic = Italic
menu-strike = Strikethrough
menu-highlight = Plain highlight
menu-inline-code = Inline code
menu-highlight-colour = Highlight colour
menu-no-highlight = No highlight
menu-font-colour = Font colour
menu-default-colour = Default colour
menu-align-left = Align left
menu-align-center = Centre
menu-align-right = Align right
menu-clear = Clear formatting
menu-off-front-matter = Not in the properties of the note
menu-off-code-block = Not inside a code block
menu-off-formula = Not inside a formula
menu-off-table-cell = Not inside a table cell
menu-keys-type = Type to search
menu-off-marker = The note already has this marker.
menu-keys-hint = ↑↓ to move · Enter to insert · → opens, ← goes back · Esc to close
menu-keys-none = Nothing matches
menu-off-exists = The note has this already
menu-off-nothing = Nothing to do here
menu-off-no-selection = Nothing is selected
menu-off-grid = Click into the cell to paste there

# The right-click menu of a drawing (DRAW-040).
draw-menu-duplicate = Duplicate
draw-menu-delete = Delete
draw-menu-group = Group
draw-menu-ungroup = Ungroup
draw-menu-select-only = Select only this one
draw-menu-to-front = To front
draw-menu-to-back = To back
draw-menu-style = Style…
draw-menu-edit-text = Edit text
draw-menu-open-link = Open link
draw-menu-fit = Fit to view
draw-menu-update-shapes = Update shapes…
draw-menu-undo = Undo
draw-menu-redo = Redo
draw-menu-line-start = Line start
draw-menu-line-end = Line end
draw-ring-rectangle = Rectangle
draw-ring-ellipse = Ellipse
draw-ring-diamond = Diamond
draw-ring-line = Line
draw-ring-arrow = Arrow
draw-ring-freedraw = Freehand drawing
draw-ring-image = Picture
draw-ring-frame = Frame
draw-ring-text = Text
draw-ring-other = Shape
draw-ring-group = Group
draw-ring-keys-none = Arrows: choose an item · Shift+arrows: move the view
draw-ring-keys-ring = Arrows, Tab: next item · Enter: select · Space: add or remove · { $menu }: menu · Esc: end
draw-ring-keys-selected = Arrows: move · { $command }+arrows: size (Shift: 10) · Tab: next · Enter: open or edit text · { $menu }: menu · Esc: back
draw-ring-keys-point = Arrows: move the point (Shift: further) · Delete: remove it · Esc: let it go
draw-ring-keys-shown = Arrows, Tab: next item · { $menu }: menu · Esc: end
draw-ring-keys-connect = { $key }: connect
draw-ring-keys-tool = Enter: put it on the drawing · Arrows: move or choose · Esc: back
draw-ring-keys-pointer = This tool needs the pointer · Esc: back
draw-ring-keys-style = Tab: next · Enter or Space: choose · arrows: slider · Esc: back to the drawing
draw-ring-keys-view = +, -: zoom · { $fit }: fit to view
draw-copy-nothing = There is nothing to copy.
draw-copy-failed = The clipboard did not take the copy.
draw-cut-failed = Not cut: the clipboard did not take the copy. Nothing was deleted.
draw-cut-not = Not cut, nothing was deleted.
draw-clip-too-large = This is too much for one copy or paste.
draw-too-large-to-add = Not added: the drawing would be too large to open again.
draw-paste-nothing = The clipboard holds no copied drawing parts.
draw-paste-unreadable = This Excalidraw text cannot be read, so nothing was pasted.
draw-paste-shorthand = This short form of Excalidraw text cannot be pasted.
draw-paste-no-pictures-here = Pictures cannot be pasted into this kind of drawing yet. Nothing was pasted.
draw-paste-shown-only = This drawing is only shown, so nothing can be pasted into it.
draw-menu-straighten = Straighten connection
draw-menu-connect = Connect…
draw-connect-none = Select one device, shape or cable to connect.
draw-connect-one = Only one thing can be connected at a time.
draw-connect-locked = This is locked.
draw-connect-freehand = A freehand stroke takes no connection.
draw-connect-which = Which end?
draw-connect-from = From which port?
draw-connect-to = Connect to
draw-connect-hint = Device, port or kind
draw-connect-nothing = Nothing matches.
draw-connect-end-start = Start: { $name }
draw-connect-end-end = End: { $name }
draw-connect-free = not connected
draw-connect-in = in
draw-connect-out = out
draw-connect-both = in and out
draw-connect-used = used
draw-connect-not-known = not known whether it fits
draw-connect-adapter = with an adapter
draw-connect-direction = both send or both receive
draw-connect-kind = another kind of port
draw-connect-protocol = another protocol
draw-connect-of = { $n } of { $total }
draw-menu-previous-point = Previous point
draw-menu-next-point = Next point
draw-menu-add-point = Add point
draw-menu-remove-point = Remove point
draw-menu-remove-bends = Remove bends
draw-bends-none = No selected cable with bends is attached to a shape.
draw-bends-canvas = This file cannot store the points of a line, so there are no bends to remove.
draw-straight-none = No connection leaves the selection.
draw-straight-loose = Neither end of this connection is on a shape.
draw-straight-elbow = An elbow arrow has right angles already.
draw-part-fixed = A device cannot be taken apart. Select the whole device to move, resize or delete it.
draw-group-device = A device holds together already. Select something else with it to group them.
draw-left-out = Left out: { $list }.
draw-copy-pictures-missing =
    { $count ->
        [one] { $shown } picture could not be read and was not copied.
       *[other] { $shown } pictures could not be read and were not copied.
    }
draw-copy-kept-here =
    { $count ->
        [one] { $shown } SVG picture comes along only when pasted in this running Shale.
       *[other] { $shown } SVG pictures come along only when pasted in this running Shale.
    }
draw-left-unknown =
    { $count ->
        [one] { $shown } unknown element
       *[other] { $shown } unknown elements
    }
draw-left-iframes =
    { $count ->
        [one] { $shown } web frame
       *[other] { $shown } web frames
    }
draw-left-unusable =
    { $count ->
        [one] { $shown } element without a usable place or size
       *[other] { $shown } elements without a usable place or size
    }
draw-left-svg =
    { $count ->
        [one] { $shown } SVG picture
       *[other] { $shown } SVG pictures
    }
draw-left-pictures =
    { $count ->
        [one] { $shown } picture that cannot be read
       *[other] { $shown } pictures that cannot be read
    }
draw-left-links =
    { $count ->
        [one] { $shown } link
       *[other] { $shown } links
    }
draw-left-bindings =
    { $count ->
        [one] { $shown } connection of a line that cannot be read
       *[other] { $shown } connections of lines that cannot be read
    }
draw-head-none = None
draw-head-arrow = Arrow (open)
draw-head-triangle = Triangle (filled)
draw-head-triangle-outline = Triangle (outline)
draw-head-bar = Bar
draw-head-circle = Dot (filled)
draw-head-circle-outline = Circle (outline)
draw-head-diamond = Diamond (filled)
draw-head-diamond-outline = Diamond (outline)

# The formatting toolbar (EDIT-026).
toolbar-link = Link
toolbar-more = More buttons
toolbar-choose = Choose buttons
toolbar-highlight-colours = Highlight colours…
toolbar-font-colours = Font colours…
toolbar-custom-colour = Custom colour…
toolbar-custom-colour-open = Custom colour ▴
toolbar-apply = Apply
toolbar-preset-remove = Take this colour out
toolbar-preset-add = Add a colour
toolbar-preset-defaults = Defaults
toolbar-preset-defaults-tip = Back to the standard colours

# SYNC-202: names that not every computer takes
name-problem-chars = { $chars } is not allowed on Windows
name-problem-control = control characters are not allowed on Windows
name-problem-dot-space = a name can't end in a dot or a space on Windows
name-problem-reserved = { $name } is a reserved name on Windows
name-problem-long = the name is too long
name-problem-git = git does not allow it, because a disk can take it for the folder .git
name-problem-other = the disk of this computer does not take this name
sync-name-refused = This computer cannot write the file "{ $path }": { $reason }. Rename it on the computer that has it, then sync there and here.
sync-name-unportable = Not every computer can take the file "{ $path }": { $reason }. Rename it, or their sync stops.
sync-name-more =
    { $count ->
        [one] (and { $shown } more file)
       *[other] (and { $shown } more files)
    }

# Turn selection into note (EDIT-450), Change type to (EDIT-460)
menu-turn-into-note = Turn selection into note
menu-change-type = Change type to
menu-group = Contact group…
menu-group-people = Put in its people
menu-attendees = Attendee list
menu-make-attendees = Turn into attendee list
palette-turn-into-note = Turn the selection into a note
palette-change-type = Change the type of the note
split-name = Name of the new note
split-folder = Make it in
split-no-name = The new note needs a name; nothing was changed
split-exists = “{ $name }” is there already; nothing was changed
split-footnote = The selection holds a definition of a footnote or link that the rest of the note uses; nothing was changed
split-kept = The note “{ $name }” was made; the text stays here as well, because this note changed meanwhile or could not be written
change-off-not-editing = The note is not open for editing
change-off-read-only = The note is read-only
change-type-pick = Change the type to
change-type-note = Note
change-type-person = Person
change-type-meeting = Meeting
change-type-journal = Journal
change-type-board = Task list / board
change-type-off-damaged = The properties of this note cannot be read safely, so they are left as they are
change-type-off-imported = This note was imported; its type stays
change-type-off-synced = This note belongs to a synced address book
change-type-move = Move the note to an address book?
change-type-move-to = Move to { $name } ({ $folder })
change-type-stay = Leave it here

# the tab of a diagram of an add-on's file format #1438
diagram-opening = Opening { $name }…
diagram-cancel = Cancel
diagram-cancel-tip = Stop opening this diagram
diagram-cancelled = Cancelled.
diagram-retry = Try again
diagram-no-pages = The diagram has no pages.
diagram-no-addon = No installed add-on opens this kind of file.
diagram-note-off = The add-on { $name } opens this kind of file and is switched off.
diagram-enable = Enable { $name }
diagram-enable-tip = Switch the add-on on; it starts when this diagram opens
diagram-note-disabled = The add-on { $name } cannot open this file: { $why }
diagram-addon-settings = Add-on settings
diagram-addon-settings-tip = Open the page of the add-on in Settings
diagram-open-program = Open with the system's program
diagram-open-program-tip = Open the file with the program of this computer for its type
diagram-view-only = View only
diagram-read-only-why = { $why }
diagram-open-external = Open in { $name }
diagram-open-external-tip = Open the file with the program on this computer; this window shows it again when it changes
diagram-undo = Undo
diagram-undo-tip = Take back the last change (Ctrl+Z)
diagram-redo = Redo
diagram-redo-tip = Make the change again (Ctrl+Y)
diagram-style = Style
diagram-style-fill = Fill
diagram-style-stroke = Line
diagram-style-font-colour = Text colour
diagram-style-width = Line width
diagram-style-font-size = Text size
diagram-style-dashed = Dashed line
diagram-style-solid = Solid line
diagram-style-value = { $name }: { $value }
diagram-insert = Insert shape
diagram-shape-rectangle = Rectangle
diagram-shape-rounded = Rounded rectangle
diagram-shape-ellipse = Ellipse
diagram-shape-rhombus = Rhombus
diagram-shape-text = Text
diagram-text = Edit text
diagram-text-tip = Change the text of the selected item (double click)
diagram-text-field = Text of the item
diagram-text-apply = Apply text
diagram-edits-kept = Unsaved changes of this diagram are too large to be applied here. They are kept in { $path }.
diagram-text-fixed = The text of this item cannot be changed here: the file locks it, or it has more than plain text.
diagram-item-locked = This item is locked in the file.
diagram-no-layer = Every layer of this page is hidden or locked, so nothing can be added to it.
diagram-texts-not-drawn = Some texts are not shown: the page has too much text to draw at once.
diagram-drop-text = Discard text
diagram-connect = Connect
diagram-connect-tip = Draw a connector from the selected item to another one
diagram-connect-pick = Click the other item
diagram-delete = Delete
diagram-delete-tip = Remove the selected item (Delete)
diagram-save = Save
diagram-save-tip = Write the changes to the file now
diagram-unsaved = Not saved yet
diagram-save-failed = “{ $name }” was not saved: { $why } The file stays as it was and your changes stay in the tab.
diagram-save-gone = The file was deleted or renamed.
diagram-out-of-step = The add-on and Shale do not agree about the changes.
diagram-dropped = { $name }: { $count ->
    [one] 1 change was
   *[other] { $count } changes were
} not made: { $why }
diagram-not-checked = { $name }: the changes are not finished or could not be checked, so there is no file to save.
diagram-checking = { $name }: the changes are still being checked; choose “{ $button }” again in a moment.
diagram-leave-saving = Saving the diagrams…
diagram-leave-still-saving = A diagram is still being saved, so the vault is not left.
diagram-save-separate = Save my version as a separate file
diagram-save-separate-tip = Write your version to a new file next to this one
diagram-saved-separately = Your version is saved as “{ $copy }”.
diagram-original-kept = The original of “{ $name }” is kept as “{ $copy }” in the trash.
diagram-ask-title = Changes are not saved
diagram-ask-body = Close and keep them: they go into the recovery folder, and opening the diagram offers to apply them again.
diagram-ask-line = “{ $name }” has { $count } changes that could not be saved.
diagram-ask-stay = Stay
diagram-ask-close = Close and keep
diagram-closed-kept = “{ $name }”: the changes are in the recovery folder.
diagram-recovered = Changes that could not be saved were kept.
diagram-recovered-renamed = Changes of { $file }, which is not there any more, were kept.
diagram-recovered-away = Changes of { $file } were kept. Its folder is not there now.
diagram-recovered-apply = Apply them
diagram-recovered-apply-tip = Apply the kept changes to this diagram and save it
diagram-recovered-later = Not now
diagram-recovered-later-tip = Leave the kept changes in the recovery folder
diagram-text-not-sent = The change could not be applied.
diagram-text-refused = Not applied: { $why }
diagram-text-kept = The text of “{ $name }” that was not applied is kept in { $where }
diagram-recovered-part = { $count } of the kept changes could not be applied ({ $why }). All of them stay in { $file }
diagram-recovered-long = A kept text is too long to be shown. It is in the folder of { $file }, in the file ending “.unsaved-text.txt”.
diagram-reload = Reload
diagram-reload-tip = Read the file again
diagram-reload-failed = The file could not be read again, the old one is shown: { $why }
diagram-page-failed = The page could not be read: { $why }
diagram-file-gone = The file is gone from the disk; this is what was read before.
diagram-picture-gone = A picture is gone; reload the file to see it again.
diagram-page = Page
diagram-zoom-out = Zoom out
diagram-zoom-in = Zoom in
diagram-zoom-reset = Reset zoom to 100%
diagram-fit = Fit
diagram-fit-tip = Show the whole page
diagram-layers = Layers
diagram-layers-tip = Show or hide layers in this tab; the file does not change
diagram-notes = Notes ({ $count })
diagram-notes-file = About the file
diagram-notes-page = About this page
diagram-canvas-name = Diagram { $name }
diagram-page-missing = This link goes to a page that is not in the diagram.
diagram-link-refused = This link is not opened: { $why }
diagram-file-size = The file is { $bytes } bytes.
diagram-link-bad = The link is empty, too long or has control characters.
diagram-link-page-id = The link to a page has no usable page id.
diagram-link-address = Only plain web and mail addresses are opened, and this one is none.
diagram-link-scope = Only a note or file inside the vault, a web or mail address, or a page of this diagram is opened.
diagram-links-not-updated = Links inside diagrams are never rewritten, so these diagrams still point to the old name: { $names }.
diagram-links-not-updated-more = Links inside diagrams are never rewritten, so these diagrams still point to the old name: { $names } and { $count } more.
diagram-embed-open = Open the diagram at this page
diagram-embed-no-page = There is no page named { $name }.
diagram-embed-read = The file could not be read: { $why }
diagram-embed-cancelled = Cancelled.
diagram-embed-open-button = Open
diagram-export-failed = The diagram { $name } is not in the export: { $why }
diagram-export-too-big = its picture would be too large.
diagram-export-too-much = the diagrams of this document are too large together.
diagram-export-changing = { $name } keeps changing while the export reads it. Nothing was written; export again when it is no longer being changed.
diagram-embed-too-many = Too many large diagrams are shown at once, so this one is not shown.

## Waiting changes (PPL-060, NAV-083)
waiting-problem-link = The waiting file is a link and is not read.
waiting-problem-content = The waiting file cannot be read.
waiting-take = Take new value
waiting-keep = Keep mine
waiting-leave-empty = Leave empty
waiting-add-number = Add as second number
waiting-add-address = Add as second address
waiting-update-list = Update the list
waiting-keep-list = Keep as it is
waiting-marks-ok = OK, remove the marks
group-added-tip = Added to the group { $group } on { $date }, after it was put in here.
waiting-remove-here = Remove here too
waiting-keep-person = Keep this person
waiting-discard = Discard

## Messages (NOTIF-173 to NOTIF-180)
messages-heading = Messages
messages-none = Nothing was said yet.
message-close = Close message
message-gone = “{ $name }” is not there any more
message-other-vault = This message belongs to the vault “{ $vault }”: open it to follow the link
message-restore = Restore
message-open-paperless = Open in Paperless
settings-message-stay = How long messages stay
settings-message-until-closed = until I close them
message-open-site = Open the website

## Files the git sync keeps on this computer (NOTIF-184, NOTIF-185, SYNC-240)
held-heading = Stays on this computer
held-stopped = The push is held back: one of these files is in a commit already, and a push sends every commit.
held-why-moved = moved or renamed; its old place stays on the server until this file may go
held-message-kept = { $count } file(s) may hold personal data and were not sent; everything else was. They stay on this computer: { $names }. What was sent before stays on the server as it was.
held-message-stopped = The push is held back: { $count } file(s) may hold personal data: { $names }.
held-more = and { $count } more
held-move = “{ $from }” was moved to “{ $to }”, which stays here: its removal was not sent.
held-linked = “{ $note }” links to “{ $file }”: the link is broken on your other devices until that file is sent.
held-link-list = Show the waiting files
held-link-own-server = This server is mine…
held-sign = stays on this computer
held-tip = { $count } file(s) stay on this computer
held-address-changed = The address of the server changed: the check for personal data is on again.
own-server-switch = This server is mine: sync private notes too
own-server-hint = Only for the git sync of this vault, on this device, for the address the server has now.
own-server-confirm = Contacts, mails, tickets and chats will be uploaded to this server and stay in its history. Everyone with access to the server can read them.
own-server-remove-rules = Also turn off Shale's default ignore rules (your own rules stay)
own-server-yes = Sync private notes to this server
own-server-cancel = Cancel
own-server-rules-off = Shale's rules in .gitignore are off.
own-server-rules-busy = The files are busy: Shale's ignore rules were not changed. Turn them off below.
own-server-off = The check is on again. What was uploaded stays on the server and in its history. Ignore rules that are off stay off.

# The label over Shale's check line in the editor (EDIT-466).
editor-check-line = Shale's check line
text-charset-unused = This file was read as { $remembered } before, but its bytes do not fit it. It is shown as { $found }, and nothing is written until you choose.
text-charset-unused-keep = Read as { $found }
text-charset-unused-again = Read as { $remembered } again
text-charset-unused-why = not read as { $remembered }, which was chosen before: { $why }

# The right sidebar while no note is open (#1708).
panel-no-note-links = Open a note to see its links.
links-external = External links
panel-no-note-backlinks = Open a note to see what links to it.
panel-no-note-sections = Open a note to see its sections.
panel-no-note-graph = Open a note to see its graph.
attendees-add-person = Add person
attendees-box-gone = The attendee list is not there any more; nothing was changed.
attendees-group-row = { $name } (group, { $people })
attendees-group-people = { $count ->
    [one] { $shown } person
   *[other] { $shown } people
}
attendees-group-empty = The group { $name } has no members.
attendees-group-already = In the list already, not added again: { $names }.
attendees-already = Already in the list
attendee-words-empty = An empty word cannot be used.
attendee-words-characters = "{ $word }": only letters, digits, - and _, at most 32.
attendee-words-twice = "{ $word }" is already a word for attendee lists.
attendee-words-taken = "{ $word }" is already a kind of callout.
# a link to a page of a file, as the Links panel and a caption name it (LINK-088)
link-file-page = { $name }, page { $page }

# The shape panel and picker of a drawing (SHAPE-018 to SHAPE-020).
shapes-button = Shapes panel
shapes-title = Shapes
shapes-search-hint = Search shapes…
shapes-all-libraries = All libraries
shapes-all-roles = All roles
shapes-all-ports = All ports
shapes-on-board = On this board
shapes-recent = Recent
shapes-favourites = Favourites
shapes-problems =
    { $count ->
        [one] { $shown } file could not be read
       *[other] { $shown } files could not be read
    }
shapes-nothing-found = No shape matches. Try fewer words or other filters.
shapes-loading = The shape libraries are still being read. Wait a moment.
shapes-none = There is no shape library. Turn on the draw.io add-on, or put shapes into .shale/shapes in the vault.
shapes-all-off = Every library is switched off. Switch one on with its box in the shapes panel.
shapes-refused-canvas = An Obsidian canvas cannot keep a device. Convert it to a drawing first.
shapes-refused-unreadable = This drawing could not be read, so nothing is put into it. Repair the file first.
shapes-refused-full = This drawing is full. Delete something or start another drawing.
shapes-refused-gone = The place for this shape is no longer there. Try again.
shapes-refused-changed = The drawing has changed in the meantime, so nothing was put in. Try again.
shapes-not-saved = The state of the panel was not kept: { $why }
shapes-update-title = Update shapes
shapes-update-keys = Up/Down: device · Space: tick · P: picture · N: new ports · A: all · Enter: update · Esc: close
shapes-update-apply = Update ticked devices ({ $count })
shapes-update-cancel = Cancel
shapes-update-same = Every device already matches its shape.
shapes-update-no-device = There is no device in this drawing.
shapes-update-none-selected = None of the selected items is a device.
shapes-update-changed = The drawing or the libraries changed, so the list was made again. Look at it once more.
shapes-update-without-picture = Without the picture
shapes-update-without-ports = Without new ports
shapes-update-gone = Port { $port } is no longer in the shape. Its dot, text and cable stay.
shapes-update-locked = Locked, so it is not ticked at first.
shapes-update-port-added = Port { $port } is added: it is new, or you deleted it.
shapes-update-picture-added = The picture is added: it is new, or you deleted it.
shapes-update-mark-added = The mark is added: it is new, or you deleted it.
shapes-update-port-renamed = Port { $from } is now called { $to }.
shapes-update-ports-moved = Ports that move: { $moved }, with a cable: { $cabled }. A cable follows and may be slanted after.
shapes-update-port-data = The data of port { $port } is updated.
shapes-update-text-kept = Your text stays: { $text }
shapes-update-headings = The headings of the ports change.
shapes-update-tint = The fill colour changes.
shapes-update-mark = The mark changes.
shapes-update-maker = The manufacturer is taken from the library: { $maker }.
shapes-update-maker-none = The library names no manufacturer. The drawing notes that now.
shapes-update-only-maker-added-address = Only the manufacturer's name and web address are added to its data: { $maker }. Nothing you see on the device changes.
shapes-update-only-maker-added = Only the manufacturer's name is added to its data: { $maker }. Nothing you see on the device changes.
shapes-update-only-maker-note = Only a note is added to its data that the library names no manufacturer. Nothing you see on the device changes.
shapes-update-only-maker-changed = Only the manufacturer in its data changes from { $from } to { $maker }. Nothing you see on the device changes.
shapes-update-only-maker-address = Only the manufacturer's web address in its data changes. Nothing you see on the device changes.
shapes-update-only-maker-removed = Only the manufacturer { $from } is removed from its data, because the library names no manufacturer. Nothing you see on the device changes.
shapes-update-picture-changed = The picture changes.
shapes-update-picture-kept = Your picture stays.
shapes-update-picture-no-room = There is no room for the new picture, so the old one stays.
shapes-update-picture-covered = Ports or texts lie over the picture that stays.
shapes-update-crowded = The text of port { $port } could not be kept clear of the others.
shapes-update-larger = The box grows: left { $left }, top { $top }, right { $right }, bottom { $bottom }.
shapes-update-touches = It then touches: { $names }
shapes-update-leaves-frame = It then crosses the edge of its frame.
shapes-update-nothing-left = With this choice nothing changes.
shapes-update-data = Its data is taken from the shape.
shapes-update-why-missing = No library has its shape.
shapes-update-why-off = Its library is switched off.
shapes-update-why-ambiguous = More than one library has a shape of this name. Switch off all but one of them with their boxes in the shapes panel.
shapes-update-why-damaged = Its parts cannot be read.
shapes-update-why-turned = It is turned.
shapes-update-why-scale = Its size cannot be told.
shapes-update-why-many = It has more parts than a device of a shape.
shapes-update-why-reach = It lies too far out.
shapes-library-on = Show this library
shapes-favourite-add = Add to the favourites
shapes-favourite-remove = Take off the favourites
shapes-device-page = Open the device page
credits-shapes = This drawing contains shapes of products by:
credits-library = library ‘{ $name }’
credits-quoted = ‘{ $name }’
credits-unknown = Shapes from libraries whose maker is not known: { $names }.
credits-marks = Product names are trademarks of their owners; this drawing is not connected with or approved by them.
export-notices = Notices of manufacturers
export-pages-at-scale = Pages at a scale
export-pages-needs-din = Needs a paper of A0 to A5
export-scale = Scale
export-overlap = Overlap 10 mm to glue the pages
export-pages-count =
    { $count ->
        [one] { $shown } page
       *[other] { $shown } pages
    }
export-pages-notices = { $pages }, { $notices } of them for the notices of manufacturers
export-pages-too-many = At this scale these would be { $count } pages, more than { $most }. Choose a smaller scale or a larger paper.
export-pages-range = The drawing is too large to be split into pages.
export-page-name = Page { $page } of A1–{ $last }
credits-none = No drawing with shapes of a manufacturer is shown here.
credits-more = and { $count } more
credits-not-installed = This library is not installed here.
shapes-about = About these shapes
shapes-source = Source: { $source }
shapes-dir-in = in
shapes-dir-out = out
shapes-kind-other = Other
shapes-role-encoder = Encoder
shapes-role-decoder = Decoder
shapes-role-transmitter = Transmitter
shapes-role-receiver = Receiver
shapes-role-matrix = Matrix
shapes-role-switcher = Switcher
shapes-role-scaler = Scaler
shapes-role-player = Player
shapes-role-recorder = Recorder
shapes-role-amplifier = Amplifier
shapes-role-audio-processor = Audio processor
shapes-role-control-processor = Control processor
shapes-role-control-panel = Control panel
shapes-role-display = Display
shapes-role-projector = Projector
shapes-role-camera = Camera
shapes-role-microphone = Microphone
shapes-role-loudspeaker = Loudspeaker
shapes-role-plate = Connection plate
shapes-role-board = Board
shapes-role-manager = Manager
shapes-role-switch = Network switch
shapes-role-router = Router
shapes-role-firewall = Firewall
shapes-role-access-point = Access point
shapes-role-server = Server
shapes-role-storage = Storage
shapes-role-rack = Rack
shapes-role-patch-panel = Patch panel
shapes-role-virtual-machine = Virtual machine
shapes-role-cloud = Cloud
shapes-role-symbol = Symbol
shapes-role-other = Other

# The coloured cables of a drawing (DRAW-051).
drawing-cable-colours = Coloured cables
drawing-cable-colours-hint = Show the cables in colours; the file is not changed
drawing-cable-colours-ways = Which colours the cables get
drawing-cables-off = Cables: no extra colours
drawing-cables-own = Cables: each its own colour
drawing-cables-kind = Cables: one hue per kind
drawing-cables-picture = Picture
drawing-cables-extension = Picture over twisted pair
drawing-cables-network = Network
drawing-cables-fibre = Fibre
drawing-cables-audio = Audio
drawing-cables-control = Control
drawing-cables-usb = USB
drawing-cables-power = Power
drawing-cables-other = Other
drawing-signal-tints = Signal way tints

# The properties of a note, as the lists of completions describe them (EDIT-485).
property-title = the title shown instead of the file name
property-aliases = other names the note is found by
property-tags = the tags of the note
property-tag = a tag of the note
property-alias = another name of the note
property-cssclasses = style classes (read by Obsidian)
property-float-numbering = how figures and tables are numbered
property-thesis-part = which part of a thesis this note is
property-language = the language of the labels
property-citation-style = how citations are written
property-bibliography = the .bib file of the citations
property-numbered-headings = number the headings of this note
property-created = when the note was made
property-modified = when the text last changed
property-priority = how urgent this is
property-type = what kind of note this is
property-email = the e-mail address of the contact
property-phone = the phone number of the contact
property-organization = where the contact works
property-role = what the contact does there
property-birthday = the birthday of the contact
property-members = the people of this group
property-colour = the colour of this person or group
property-color = the colour of this person or group
property-print-paper = the paper size of the PDF
property-print-margins = the margins of the PDF
property-print-font = the font of the PDF text
property-print-font-sans = the font of headings in the PDF
property-print-font-mono = the font of code in the PDF
property-print-font-size = the font size of the PDF
property-print-line-spacing = the line spacing of the PDF
property-print-paragraph-spacing = the space between paragraphs
property-print-align = how the text is aligned
property-print-heading-color = the colour of headings
property-print-heading-weight = bold or plain headings
property-print-heading-sizes = the sizes of the headings
property-print-title = print the title
property-print-toc = print a table of contents
property-print-toc-page-break = a new page after the contents
property-print-break-before = headings that start a new page
property-print-include-books = include the books inside this book
property-order = the order of the notes of this folder
property-folder-note = this note stands for its folder
property-export = whether this is part of an export
property-exports = where the exports go
property-latex-template = the LaTeX template of the export
property-subtitle = the subtitle of the export
property-author = who wrote it
property-date = the date of the note or event
property-logo = the picture on the title page
property-table-caption = where table captions stand
property-figure-caption = where figure captions stand
property-templates = the folder of the templates
property-recipient = who the letter goes to
property-opening = the greeting of the letter
property-closing = the closing of the letter
property-department = the department of the sender
property-status = where this stands on a board
property-due = when this is due
property-cards = which notes the lanes of this board show
property-card-shows = what a card of this board shows
property-start = when the event starts
property-end = when the event ends
property-all-day = the event takes the whole day
property-location = where it takes place
property-repeats = how often the event repeats
property-calendar = the calendar of the event
property-event = the event of a meeting note
property-attendees = who takes part
property-organizer = who invited
property-from = who sent it
property-to = who it went to
property-cc = who got a copy
property-subject = the subject of the mail or letter
property-customer = whose ticket this is
property-owner = who is in charge
property-people = the people this is about
property-source = where the note came from
property-publish = whether the note is published
property-sink = whether the note is published there
property-graph = whether the note is in the graph of the site
property-message-id = the id of the message (written by Shale)
property-in-reply-to = the message this answers
property-references = the messages before this one
property-thread-id = the thread of the message
property-thread-ids = the threads of the note
property-network = the network of a post
property-previous = the note before this one
property-next = the note after this one
property-post-id = the id of a post (written by Shale)
property-account = the account of the chat archive
property-room = the room of the chat archive
property-room-id = the id of the room (written by Shale)
property-month = the month of the chat archive
property-date-end = the last day of the messages
property-senders = who wrote the messages
property-undecrypted = messages that could not be decrypted
property-forge-account = the forge account of the item
property-forge-id = the id of the item at the forge
property-forge-updated = when the item changed at the forge
property-name = the name of the contact
property-id = the id of the contact in its source
property-org-user-id = the user id of the organisation
property-own-contact = your own contact note of this person
property-identities = the ids a person has on other devices
property-emails = the e-mail addresses of the contact
property-links = web addresses of the contact
property-synced = when the contact was synced
property-type-group = a group of people
property-type-event = an event
property-today = today
property-tomorrow = tomorrow
interface-size = Interface size
interface-size-percent = { $percent } %
interface-size-now = Interface size { $percent } %
interface-size-smaller = Make the whole window smaller
interface-size-larger = Make the whole window larger
interface-size-reset = Reset
interface-size-reset-hint = Back to 100 %
interface-size-about = Text, icons and spacing of the whole window, on this computer. Also: Ctrl and + or −, or Ctrl and the mouse wheel.

shared-lists-title = Shared lists
shared-lists-cmd-tab = Shared lists: open { $name }
shared-lists-cmd-side = Shared lists: { $name } in the sidebar
shared-lists-lists = Lists
shared-lists-refresh = Refresh
shared-lists-open-page = Open web page
shared-lists-open-account = Open the account
shared-lists-filter = Filter by name
shared-lists-clear-filter = Clear the filter
shared-lists-reading = Reading…
shared-lists-read-at = Last read: { $time }
shared-lists-could-not-read = Could not read.
shared-lists-new-data = There is something new. It is shown when you move on.
shared-lists-show-new = Show it now
shared-lists-loading = Loading…
shared-lists-never-read = Never read yet.
shared-lists-empty = This list is empty.
shared-lists-nothing-matches = Nothing matches the filter.
shared-lists-no-account = No account is set up.
shared-lists-no-lists = There are no lists.
shared-lists-no-section = No section
shared-lists-done-section = Done
shared-lists-folded = folded
shared-lists-unfolded = unfolded
shared-lists-without-name = without a name
shared-lists-added-by = Added by { $who }
shared-lists-added-at = Added: { $time }
shared-lists-done-at = Finished: { $time }
shared-lists-amount = Amount: { $amount }
shared-lists-amount-raw = As written: { $amount }
shared-lists-section = Section: { $section }
shared-lists-picture = Picture: { $picture }
shared-lists-no-entry = No entry is chosen.
shared-lists-state = State: { $state }
shared-lists-state-open = open
shared-lists-state-done = done
shared-lists-state-unknown = unknown state
shared-lists-why-offline = The server cannot be reached.
shared-lists-why-refused-key = The server refused the key of the account.
shared-lists-why-forbidden = The account is not allowed to see this.
shared-lists-why-gone = It is no longer on the server.
shared-lists-why-too-old = The server is too old for this add-on.
shared-lists-why-too-new = The server is newer than this add-on understands.
shared-lists-why-other = The answer of the server could not be used.
shared-lists-act-up = up
shared-lists-act-down = down
shared-lists-act-first = to the first
shared-lists-act-last = to the last
shared-lists-act-page-up = page up
shared-lists-act-page-down = page down
shared-lists-act-fold = fold
shared-lists-act-unfold = unfold
shared-lists-act-previous-section = previous section
shared-lists-act-next-section = next section
shared-lists-act-open = open
shared-lists-act-filter = filter
shared-lists-act-next-pane = next pane
shared-lists-act-previous-pane = previous pane
shared-lists-act-back = back
shared-lists-act-refresh = refresh
shared-lists-act-open-page = web page
shared-lists-act-account = account
shared-lists-remove-waiting =
    { $count ->
        [one] This account has { $shown } waiting change of its shared lists, which is not sent once the account is gone. Press Remove again to remove the account.
       *[other] This account has { $shown } waiting changes of its shared lists, which are not sent once the account is gone. Press Remove again to remove the account.
    }
shared-lists-waiting-not-counted = The waiting changes of this account cannot be counted: { $why } Press Remove again to remove the account.
shared-lists-act-lists = lists
shared-lists-act-tick = tick off
shared-lists-act-amount = amount
shared-lists-act-add = add
shared-lists-act-undo = undo
shared-lists-act-waiting = waiting
shared-lists-why-name-too-long = The name is too long.
shared-lists-why-amount-too-long = The amount there is too long to compare, so it is not overwritten.
shared-lists-why-name-not-clear = The server cannot tell this entry from another by its name. Change it there.
shared-lists-why-too-many = There are too many entries on the server to compare, so nothing was written.
shared-lists-status-waiting = waiting
shared-lists-status-sending = sending
shared-lists-status-not-known = not known
shared-lists-status-changed = changed by someone else
shared-lists-status-refused = refused
shared-lists-status-other-address = for another server address
shared-lists-fail-not-writable = This list cannot be changed.
shared-lists-fail-not-saved = The change could not be saved.
shared-lists-fail-busy = Another change of this entry is being sent. Try again soon.
shared-lists-fail-not-yet = The list was not read yet. Try again soon.
shared-lists-fail-gone = It is no longer there.
shared-lists-fail-unreadable = The waiting changes cannot be read.
shared-lists-fail-invalid = That cannot be taken. A name may not be empty or too long.
shared-lists-fail-not-possible = That is not possible here.
shared-lists-fail-full = Too many changes are waiting.
shared-lists-fail-nothing-to-undo = There is nothing to undo.
shared-lists-fail-cannot-find = The entry cannot be found by its name.
shared-lists-not-in-list = not in the list
shared-lists-no-amount = no amount
shared-lists-still-needed = Still needed?
shared-lists-still-needed-keep = Yes, keep it on the list
shared-lists-still-needed-take = No, tick it off
shared-lists-added-again = Added again since you saw it.
shared-lists-put-back-question = Put it back with your amount?
shared-lists-put-back-keep = Leave it ticked off
shared-lists-put-back-take = Put it back
shared-lists-changed-there = Somebody else changed this.
shared-lists-keep-theirs = Keep theirs
shared-lists-take-mine = Take mine
shared-lists-add-up = Add up: { $amount }
shared-lists-theirs = Theirs: { $value }
shared-lists-yours = Yours: { $value }
shared-lists-which-one = Which one do you mean?
shared-lists-discard = Discard
shared-lists-send-again = Send again
shared-lists-add-hint = Add: 2 l milk
shared-lists-add-understood = Understood as: { $entry }
shared-lists-amount-hint = Amount
shared-lists-put-back = Put back
shared-lists-tick = Tick off
shared-lists-change-amount = Change amount
shared-lists-add = Add
shared-lists-undo = Undo
shared-lists-waiting-title = Waiting changes
shared-lists-something-to-read = There is something to read under “Waiting changes”.
shared-lists-read-only-not-offered = Read only: this add-on cannot change lists.
shared-lists-read-only-too-old = Read only: the server is too old for changes.
shared-lists-other-sends = Another Shale window sends the changes.
shared-lists-wants-add = Add: { $value }
shared-lists-wants-tick = Tick off
shared-lists-wants-put-back = Put back
shared-lists-wants-amount = Amount: { $value }
shared-lists-file-link = The file is a link.
shared-lists-file-not-a-file = This is not a file.
shared-lists-file-too-big = The file is too big.
shared-lists-file-io = The file cannot be read.
shared-lists-file-damaged = The file is damaged.
shared-lists-file-newer = A newer Shale wrote the file.
shared-lists-file-wrong-place = The file is in the wrong place.
shared-lists-file-bad-name = The name of the file does not fit.
shared-lists-put-aside = Put aside
shared-lists-list-gone = a list that is gone
shared-lists-notice-not-as-wanted = { $name } in { $list } is not as you wanted it.
shared-lists-notice-stopped = Sending stopped. { $why }
shared-lists-dismiss = Dismiss
shared-lists-nothing-waits = Nothing waits.
shared-lists-waiting-of = Waiting changes of { $account }
shared-lists-back = Back
shared-lists-waiting-count =
    { $count ->
        [one] { $shown } change waits
       *[other] { $shown } changes wait
    }
shared-lists-open-count =
    { $count ->
        [one] { $shown } open
       *[other] { $shown } open
    }
shared-lists-more =
    { $count ->
        [one] { $shown } more on the server
       *[other] { $shown } more on the server
    }
