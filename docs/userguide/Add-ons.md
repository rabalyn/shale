---
features:
  - "Add-ons"
created: 2026-12-04T15:53:06+01:00
---
An **add-on** is a separate program that Shale starts to bring something in from outside, such as a helpdesk or a
mail server. It runs next to Shale, shut in a sandbox, and can do only what its entry lists. Settings → **Add-ons**
shows the add-ons that come with this version of Shale, lets you switch each one on or off, and says what is wrong when
one does not run. Back to [[Start here]]; every key is in [[Settings reference]] (`enabled_addons`, `requires`,
`addon_grants`).

This is not the **browser extension** of the [[Web clipper]], which is a part of your browser.

![[settings-addons.webp]]

# The list

Each add-on has one entry:

- **The name and version** (an add-on that comes with Shale has Shale's own version, so everything is up to date together), with a box that switches it on or off. An add-on is **off** until you turn it on, and an add-on
  that is off never starts.
- **Its state**: *off*; *on, starts when something needs it*; *starting*; *running*; *stopped, starting again* (it stopped
  and Shale is starting it again); *switched off after it kept stopping*; or *not started*.
- **From**: *ships with Shale* (it is a file next to the Shale program and is updated with Shale) or *downloaded*.
  Add-ons ship with Shale for now: the page says so, and nothing is installed or downloaded from here yet. On macOS the
  add-ons are part of the app, and in a Flatpak build they come from Flatpak; the page says which.
- **It may**: what the add-on is allowed to do, such as reach the network, sign in through your browser, start programs or
  notify you. An add-on that comes with Shale has a small file beside its program that says so, and the page reads it before the
  add-on runs (Zammad, CalDAV, [[NetBox]] and [[Immich]] need no network of their own: they reach your server only through Shale); an add-on without that file shows "not
  known until it runs" and runs with the narrowest sandbox.
  An add-on cannot keep files of its own unless its permissions say so: then they end with "keeps files of its own on this
  computer", how much and what they are. Today that is only Matrix, for the databases of your chat (up to 1 GB, readable by you only). An
  update that asks for this anew, or for more, asks you first.
  Shale watches that folder. When something there can do harm (a link that leads out, a program, a file that should be a
  database and is none, a nearly full disk), it stops the add-on and names the file. Nothing is deleted or moved: put it
  right, then start the add-on again. A file the add-on did not announce, or more data than it announced, only gives a
  message.
- **In this vault**: whether the add-on may write notes into the open vault, and into which folders. It says "not asked yet" until an add-on
  that writes notes asks you: when it has its first note for the vault, a window names the add-on and **every folder it will write into**
  (the folder of each account and of each kind of note, such as `addons/Zammad-Tickets` and `addons/Zammad-Kontakte`, with your renames),
  with **Allow** and **Not now** (Not now holds the notes back and asks again at the next start). Allow stores exactly those folders, and the
  page lists them. A note for a folder that is not on the list (a kind of note that an update adds, a folder you renamed, an account with a
  folder of its own) is **held** and the window asks again, naming only the new folders; the notes for the folders you allowed are written
  meanwhile. After **Allow**, Shale writes the notes in the background: the window stays usable, and the busy list shows "Writing the notes
  of Zammad: 40 of 134" until they are all written. If you close the vault meanwhile, the writing stops after the note it is on and goes on
  when you open the same vault again. Your answer is kept with the vault, and **Revoke** takes the permission back. A permission with no folder lets it write nothing.
  Shale also refuses a folder of one add-on that lies inside, or holds, a folder that another add-on or a part of Shale writes into.
- **Folders of …**: an add-on that writes more than one kind of note (Zammad: tickets and, with the next version, contacts) may keep a kind in
  a folder of its own below the addons folder. The page shows a name for each such kind that you can change; a name that is not a plain
  folder below the addons folder, or that another kind of the add-on already uses, is refused and the old name stays. A note that points to
  a note of another kind of the same add-on (a ticket to its customer) links to it only when exactly one note matches, and shows the name
  as text otherwise.

The **CalDAV** add-on carries the calendars of your CalDAV servers (Nextcloud, Radicale, ...): it ships with Shale and is **on by default**, unlike the others (its manifest says so). Its accounts are a login (Logins, below) and, only when the server needs it, an address; it has one action, **Check the account**, which asks the server for its calendars and says how many there are, or what is wrong. The calendars of its accounts are added in Settings → Calendar → Calendars… ([[Calendar]]). The events stay in the calendar view and in your CalDAV server: it writes no notes into the vault, so its page has no folders. If you switch it off, its calendars stay in the calendar list, dimmed, with a note and a button that opens this page.

The **Matrix** add-on is the Matrix client of [[Chat]]: it is not installed by default, and Shale does not contain it. Install it and switch it on here like any other add-on, and Settings → Add-ons → Matrix, the Chat view and the `shale matrix-…` commands work. On Linux and macOS it runs as a helper program of its own, in the sandbox, and reaches only the servers of your accounts, through Shale's connection broker; on Windows it runs inside the program for now. Where Matrix would appear and the add-on is missing or switched off, Shale says so (see [[Chat#The Matrix add-on]]). Accounts you had before Matrix became an add-on move over by themselves, see there.

The **LaTeX** add-on makes the PDF of the LaTeX export and builds the LaTeX template sets ([[PDF]], [[Templates]]): it is not installed by default, runs LuaLaTeX and biber in a sandbox with no network and no access to your notes, and the LaTeX places (the export dialog, Settings → Add-ons → LaTeX, the template sets, New document…, the guided setup and `shale export pdf --engine latex`) tell you so and open or name its page when you use them without it. Template sets already in your vault stay as they are.

The **Typst** add-on is the one that makes a PDF with Typst ([[PDF#Typst export: a note or a folder without TeX]]): it is not installed by default, and the export dialog and
`shale export pdf --engine typst` tell you so and open or name its page when you choose Typst without it. An add-on that makes something from files you hand it (Typst is the first) has an
**engine** section on its page: its version and the fonts it brings, or, when it does not fit this Shale, that it is disabled and why; **Check Typst** asks again.

An add-on may also bring **importers**: ways to bring in a folder or an archive from outside the vault once (the DokuWiki add-on brings
the import of a DokuWiki, [[Import]]). An importer is offered only while its add-on is **switched on**. The Import dialog has a row **More ways to import**: an add-on that asks for a link there (the DokuWiki add-on does: **DokuWiki import…**) shows that link, dimmed when the add-on is off, and the link opens the add-on's own page at its import form (Settings → Add-ons → the add-on); an importer whose add-on has no such link keeps a button in the row, dimmed with the reason when the add-on is off, which opens the same page,
and `shale import` says that the add-on is off and runs nothing. The DokuWiki add-on comes switched on (an add-on can ask for that in its
manifest; it is switched on once, and if you switch it off it stays off). An importer runs only when you start it, once, and ends with the import. On the page you choose the folder or file with the file picker (or type its path), name the new folder and press the button of the importer (or name the source on the command line), Shale
checks it and unpacks an archive itself, and the add-on runs in a sandbox that can read only that folder, with no network and no
access to the vault. What it proposes is written into a **new folder** that you name; naming it is your permission for that one import.

An add-on can also declare **note types** (`[[note_types]]` in its manifest): a name, the `type:` value of its notes and a slot of the colour scheme (`blue`, `orange`, `green`, `yellow`, `sky`, `red`, `purple`, `grey`, `brown` or `lilac`, never a fixed colour). They are listed in Settings → Graph, where you can give each its own colour, only while the add-on is switched on. The value must be the add-on's id or start with its id and a dash (`zammad-ticket`), so an add-on cannot take over a type of Shale or of another add-on; an entry that breaks the rules, or the 17th of an add-on, is skipped and named under the colours.

An add-on starts only when something needs it, and stops again by itself when it has been idle for a while. **Start** (shown
for an add-on that is on and not running) starts it now and asks it to answer; the line **Last start** says whether it did.
**Stop** stops it, and it stays stopped (even when an add-on such as Matrix has accounts that would start it) until you press **Start**, switch it off and on again, or restart Shale. Nothing else ever starts an add-on.

# What an add-on that is on shows elsewhere

While an add-on is on, what it brings in shows up in the rest of Shale, whether or not its program is running:

- **Search**: the things the add-on has brought in are found by the search over everything (see [[Search and pickers]]), in a group named like the
  add-on, from the copy Shale keeps on this computer, so they are found offline and while the add-on is stopped. A query that starts with
  the letter the add-on names (if it names one) and a colon looks only there. The button of the group can be switched off like the others.
  An add-on that keeps its things as notes in your vault (Zammad does) is searched in those notes: the group lists the matches in the notes in its
  folders, found the way the normal search finds notes (so `z: printer` finds a ticket note, and a note of the same name outside the add-on's folders is not
  in the group, but in Notes).
- **Notifications**: a notification of an add-on comes from its own source, with its own switch and quiet time (the table
  `[notifications.extensions."<add-on>/<name>"]` of the settings file, see [[Notifications]]); an urgent one is not held for the quiet time.
  Shale makes the text of it from its copy of the item: the add-on sends none.
- **Background work**: a long task of an add-on is in the list of running tasks with **Cancel**, which asks the add-on to stop it (see
  [[Background work]]).
- **Data usage**: the caches an add-on reports are rows of Data usage named after the add-on, with a **Clear** that asks the add-on
  (see [[Data usage and caches]]).

Switching an add-on off takes all of this out of the lists at once; your settings for it, its notifications in the list of recent ones
and the record of its caches are kept and are there again when you switch it back on.

# What Shale draws for an add-on

An add-on never draws anything itself: it describes what it has, and Shale draws that with its own buttons, keys and colours. For an add-on that
is on, its own page below Settings → Add-ons has:

- **Open …** buttons, one for each kind of thing it has (*Open Zammad Tickets*, *Open Zammad Messages*, …): a list of those things next to the
  one you opened. Type in **Filter** to narrow the list. A click on a thing in the list shows it in the same tab (**Back** returns to the list). A
  kind that Shale does not know is shown as a plain list of items; every kind uses the same list and detail for now, with its own title and lines. Clicking a search result or a notification of the add-on opens the thing there. The
  tab is saved with the others; while the add-on is off it says so, and it is there again when you switch the add-on on.
  An add-on that writes its things as notes into your vault (Zammad does) lists those notes instead: the notes of its folders for every
  account, newest first, each with its title and the account and folder below its main folder (for example *Support · 2026/11*). **Filter**
  narrows them by title, and a click opens the note in a tab of its own while the list stays open. The list is right after a sync and after
  you open the vault again, because it is made from the notes Shale already knows.
- **Show panel**, when the add-on has a panel: text, lists, buttons and boxes in the right sidebar, with its own icon. A button sends its action to the
  add-on, together with what you typed into the boxes; a click on a list entry tells the add-on which one you chose. Where you put its icon is kept
  over restarts and while the add-on is off.
- **Actions** on an opened thing: the buttons under its details. An action that asks for something opens a form under the details; it says what is
  missing or wrong and sends nothing until it is right. An action that deletes asks "… 1 item? You can undo this." (or "This cannot be undone.")
  and does nothing before you say **Yes**. After an action that can be undone, **Undo …** appears above the list. An add-on that can write new
  things has a **New** button.
- **Sign in** next to an account, for an add-on that signs in through your browser. A dialog walks through the steps the add-on names: a form (the
  password is hidden, goes into the system keyring and is never shown to the add-on), "Continue in your browser" (Shale opened the page and waits for the
  answer on this computer only), a code to type somewhere else, a QR code (Shale cannot draw it yet and shows what it holds), or emoji to compare with another
  device (**They match** or **They differ**). **Cancel** stops it at any step.

# Links to an add-on's page

An add-on can ask Shale for a **link to its own page** at a few places where that fits: the end of Settings → Import and the Import dialog ("More ways to import"),
the **New note from template** menu of the file list, the chat view when it has nothing to show yet (no account, no room chosen) and the add-on's row on the Add-ons page. The links of all add-ons in a place are in the order of the add-ons' names; a place shows at most eight, and **and N more…** opens Settings → Add-ons. A link of an add-on that is switched off, or that Shale only knows from its list of add-ons and has not installed, is shown dimmed and still opens the add-on's page, which says how to switch it on or install it. A link only opens the add-on's page (or one section of it, for example the form of an
importer); it never runs the add-on or opens anything else. The text of a link is plain text, at most 60 characters, and the add-on may give it in more than one language;
Shale shows the one of the language you chose and falls back to the add-on's own text.

An add-on declares its links in its manifest (`[[links]]`): `place` (one of `settings.import`, `dialog.import`, `dialog.new-note`, `view.chat`, `settings.addons`), `label`,
an optional `labels = { de = "…" }` table with the text per language, an optional `section` (a section of its own page: `status`, `settings`, `accounts`, `importer.<id>`
or `sink.<id>`) and an optional `id`. An add-on may have 16 links, 4 of them in one place. A link that Shale cannot use (a place this version does not know, an empty text,
a section the page does not have) is left out alone: the add-on still works, and its page lists it under **Links not shown** with the reason. Older versions of Shale ignore
`[[links]]` altogether.

# The settings of an add-on

An add-on that has settings of its own shows them below the list, under **Settings of** and its name: a box for a yes or no, a number
in a range, a text or a choice, or a list of rows (each row has the same few fields, **Add a row** adds one and **Remove** takes one away, up to
the number the add-on allows), each with a line that says what it does. A list can refuse rows that clash, for instance two rows with the same value
or two folders of which one is inside the other: the row says so and nothing is saved until it is put right. A field that is a folder of your vault is a text you can type, with a **Choose…** button beside it: it opens a small picker of the folders of this vault (never above the vault's own folder), with the keys ↑ ↓ Home End PageUp PageDown to move, Enter or → to go into a folder, Backspace or ← to go up, typing to narrow the list, Ctrl+Enter or **Choose** to take the selected folder, and the mouse (click, double-click, the path above the list). **Whole vault** takes the whole vault, and **System dialog…** (only while Settings → Vault → "Use the system's file dialog" is on) opens the dialog of your system; a folder outside the vault is refused with the reason. A change is saved at once into the settings file, in the table
`[addons.<id>]` (a list as one `[[addons.<id>.<name>]]` table for each row), and the settings search finds a field by its name or by the line under it, also a field of a row, by its number. If an add-on's list of settings is one Shale
cannot show, the page says why and leaves what is written for it in the file as it is; nothing is lost.

# Accounts and syncing

An add-on that works with a server (a helpdesk, for instance) has **accounts**. On the add-on's own page, below its settings, under **Accounts of** and its name,
Shale lists them, and **Add account** opens the form. A chat add-on such as Matrix has no list or form here: its accounts are the chat's, so the page of the Matrix add-on shows them with the sign-in, the saving of chats and the sending of messages ([[Chat]]). The form is the same for every add-on: **Name**, **Address** of
the server, **Folder** below the vault's addons folder (empty: the add-on's own folder), **Sync when Shale starts** and **Sync every**
a number of hours (0: not regularly), then the fields the add-on asks for. A field may be a text, a number, a box, a **secret**, or a
**list of entries** drawn as a small table with **Add entry** and **Remove entry** (the search queries of a helpdesk, for example).

- **The token or password** is typed into a field that hides it. Shale keeps it in the system keyring (the add-on never sees it: Shale adds it
  to the add-on's requests to your server itself) and never writes it into the settings file. Without a system keyring Shale says so and
  keeps nothing. When you edit an account, leave the field empty to keep the stored one; if you change the address you type it again,
  because a secret belongs to one server.
- **Sync now** on an account runs a sync at once; **Cancel sync** stops it (its progress and Cancel are also in the list of running tasks, see
  [[Background work]]). A result is told on the account ("The last sync finished", or why it failed). A first sync that would fetch a lot
  asks "Go on?" and fetches only after your yes. A sync belongs to the vault it was started in: when you open another vault (or change the
  addons folder) while it runs, it is stopped, writes nothing into the other vault, and runs again in its own vault later.
  An add-on does one sync (or cleanup) at a time: when you press **Sync now** on a second account while another one of the same add-on is syncing, the second row says "Waiting for this add-on to finish something else" (**Cancel sync** takes it out) and it starts when the first has ended; the same row shows when you opened another vault while the add-on was still busy with something you started in the first one (a button of the add-on that has not answered yet), and the sync starts when that has ended or when you stop the add-on in Settings → Add-ons; a sync that waits is dropped when you open another vault.
- **Which computer syncs**: an add-on syncs in a vault only on one computer, so two computers do not write the same notes. The first account
  you add makes this computer the one (the name is kept in `.shale/addon-sync.json` in the vault, which travels with it); on another
  computer the line under the accounts says so and **Sync on this computer** takes over. On that computer an account syncs when Shale
  starts and every so many hours, as you set.
- **Remove** takes the account out, tells the add-on to forget what it kept for it and clears its secrets from the keyring as soon as the settings file is saved without the account (not before: if the
  save fails, or a change of another program brings the account back, its secrets stay). The notes it wrote
  stay in your vault.

The accounts are in the settings file as `[[addons.<id>.accounts]]`, which Shale keeps as it is for an add-on that is not installed.

# When an add-on keeps stopping

Shale starts an add-on again by itself, waiting a little longer each time. When it has stopped too often in a short time, Shale stops
trying, shows a notice once, and the page shows a banner above the add-on: "… keeps stopping and was switched off. Everything
else keeps working; try again, or check for an update." **Retry** starts it again. Your notes and the rest of Shale are never
held up by an add-on.

If your system cannot shut the add-on in a sandbox, Shale **does not start it** and the banner says why. It never runs an add-on
without the sandbox.

# A vault that needs an add-on

A vault remembers which add-ons it uses (`requires` in `.shale/settings.json`, which travels with the vault, see [[Vault settings]]), so
a second computer can offer them. When you open a vault that needs an add-on that is switched off, or that this version of Shale does
not have, Shale says so once, and the section **Needed by this vault** of Settings → Add-ons has the note: **Enable** switches on an add-on
that is there, and for one that is not, the note says why it cannot be installed. Nothing is installed or switched on without your click,
and the notes of the vault stay plain Markdown files whatever happens.

# What an add-on says when it fails

An add-on that runs as a program of its own may print messages about what goes wrong. Shale keeps them in the file `helper.log` in a folder of its own for the add-on (the `shale/addon-logs/<name>` folder of Shale's data folder, apart from the add-on's other files, so that the add-on program cannot change its log), one line to a line, **with access tokens, passwords and the query part of addresses taken out**. The file stays small: at 512 KiB it becomes `helper.log.1` (the one before it is replaced), so the two files together are at most 1 MiB, the newest lines last. Open it in any text editor when an add-on does not work and its page only says that something failed. Shale also writes the reason of a failed chat connection to its own log.

# Logins

Settings → Add-ons ends with the section **Logins**. A login is a name, the address of a server and a user name, with its password in the system keyring. An add-on that connects to a server (CalDAV, later CardDAV) can ask for a login in its account: the account form then shows a **choice of your logins** with **New login** and **Edit**. Two add-ons that use the same login do not learn of each other, and neither is ever told the password: Shale adds it to their requests itself. A login that an account uses cannot be removed; the message names the accounts. A login that is removed loses its password from the keyring when the settings file is saved without it.

## Your own text in a note an add-on keeps up to date

A note that an add-on, an import or the chat archive writes has a hidden last line, `<!-- shale: check … -->`: a short check value for each part Shale wrote. When the source changes a part you edited, the new version is written and yours stays directly below it between `<!-- shale: mine -->` and `<!-- /shale: mine -->` ("Your version"); nothing between these two lines is ever changed by an update. **Never delete or edit the last line** unless you want the next update to treat the note as unknown (it is then copied whole, as `Name (conflict …).md`, before a part is replaced). Exports and publishing leave the line and your versions out and say how many: "3 of your versions were not exported"; to publish a version, take it out of its two marker lines. An older Shale on another device does not know the lines and treats them as text of the note: update all devices.
