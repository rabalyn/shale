---
features:
  - "Settings that travel with the vault"
created: 2026-11-16T18:29:35+01:00
---
Back to [[Start here]]; the complete list is [[Settings reference]].

Shale keeps settings in two places:

| Where | What | Travels with the vault? |
|---|---|---|
| `<vault>/.shale/settings.json` | address books, bibliography file, your own callout types ([[Callouts#Your own types]]), git sync, which computer syncs the Zammad tickets ([[Zammad]]), the Paperless server ([[Paperless]]), what is published as a website and to an XWiki (`xwiki`: address, user, home folder, target and rules, never the password; [[Publishing a vault]]) | yes (git sync commits it, [[Git sync]]) |
| `<vault>/.shale/state.json` | open tabs with their cursor, scroll and view and which are pinned, the folded blocks of your notes, the toolbar's colours, last import folders (mail and events, posts, your own files), recent tags, the last LaTeX export choices | yes, but it is only session state |
| `<vault>/.shale/groups-seen.json` | what this computer last knew of each person and group note, to mark the group lists after a change from elsewhere ([[Tags and people]]) | no, this computer only; git sync leaves it out |
| `~/.config/shale/config.toml` | the program itself: appearance, calendars, mail and Feeds accounts, keybindings, the list of known vaults with their names | no, this computer only |

- The files carry a format version and are upgraded on load. A file that cannot be read is
  kept as `….broken-<date>` and you are told; a file from a newer Shale is used but not
  changed.
- Shale writes `settings.json` only when you changed a setting. When a sync or another program changed the file
  in the meantime, only what you changed is put into it. If both changed the same setting, yours is kept, the other
  version is saved next to the file as `settings.json.conflict-<date>` and you are told. A version of the file is saved once: when saving fails and is tried again, no second copy of it is made.
- On the first start after an upgrade from an old version, the people folder (now the first address book), open notes,
  import folder and recent tags move from the old global settings into the vault you open.
- The vaults Shale knows are listed in `config.toml` with a name each (by default the name of the
  folder) and a path with symbolic links resolved, so a folder is never listed twice. The start
  screen lists them and the window title shows the name of the open vault; when two vaults have
  the same name, the folder they are in follows the name. A vault is added when it has opened
  (also one given with `--vault` or passed on by a second start). The list replaces the old
  "recent" list, which is converted at the first start.
- The start screen lists the known vaults below the box for opening or creating one, the one
  opened last first, each as a link with its name and its folder: one click opens it. A vault whose
  folder is gone is greyed out with "folder not found" and **Forget**, which takes it off the list.
  Whether Shale opens the vault opened last at start or always starts on this screen is the setting
  **Reopen the last vault at start** (Settings → Vault, on by default). The screen also shows when
  the folder of the vault opened last is gone, and says "The vault opened last, ‹path›, was not
  found".

  ![[start-screen.webp]]

- The vault switcher is the button at the bottom of the left sidebar, whichever pane is open (Files, Tags,
  Search): the vault icon, the vault name (shortened with … when it is long; hover it for the full
  name and the folder) and a ▾. Click it, or press Enter or Space when it has the keyboard focus, to open the list of
  known vaults. While the left sidebar is hidden, the switcher is the vault icon at the bottom of the ribbon, above
  Settings. Click
  one (or move with the arrows and press Enter) to open it; **Open…** and **Create…** add a
  folder, and Create only takes an empty folder (hidden files such as `.DS_Store` do not count; a
  folder that does not exist yet is made) and can start with sample notes: the user guide, to try
  Shale on. Right-click a vault and
  choose **Rename** to give it another name: the name stays on this computer, the folder keeps its
  name. If a vault's folder is gone (moved, a drive that is not mounted), its entry is greyed out,
  here and on the start screen: **Locate…** points it at the folder's new place and **Forget**
  removes the entry (the folder is never touched). Shale does not make that folder again by itself.
  A folder inside another known vault, or around one, may be added; Shale warns once, because the
  notes then show up in both vaults.
- **The file picker.** Open…, Create…, Locate…, the library folders, the template sets of the
  LaTeX export, mail attachments, the place of a PDF export and the Import dialog all choose files
  and folders the same way: with the dialog of your system first (on Linux the portal of your
  desktop; it has its own shortcuts, search and New folder button), or with Shale's own picker
  when there is none or when **Use the system's file dialog** is off (Settings → Vault). Shale's
  picker has a path field (`~` is your home folder), shortcuts on the side (Home, Desktop,
  Documents, Downloads, Pictures, Videos, Music, your vaults, your library folders, your drives),
  the folders and files of the shown folder, several files at once and the kinds of file. A
  **New folder** field makes a folder inside the shown one and uses it; a name that Windows would
  not accept (`/`, `\`, `:`, `CON`, a trailing dot, …) is refused with the reason, and a name that
  exists offers **Use that folder**. Create… asks for "Start with sample notes" (the user guide) in the picker, or,
  with the system's dialog, in a small step after it.

  ![[file-picker.webp]]
- **Close** takes a vault off the list; its notes stay where they are. Right-click the vault in the
  list and choose **Close**, or choose **Close current vault** at the end of the list (the quick
  switcher also has a command "Switch vault", which shows the same list). A question follows: you
  can tick **Also remove .shale/** (the vault's settings and state) and **Also remove .trash/**
  (the notes you deleted; they are gone for good; Shale itself empties days older than 30 days, [[Notes and links#The trash]]). Both boxes are off, so by default nothing is
  removed; notes, attachments and a `.git` folder are never touched. Closing the open vault saves
  your edits and, when a sync is running, waits for it (the window stays usable; the indicator shows
  "Waiting for the sync to finish…" with Cancel), then shows the start screen with the list.
  Switching to another vault does the same, and nothing of the first vault (tabs, search,
  history, sync state) is left in the window; mail, the calendar and the global settings stay.
- Learned tag words are in `.shale/tag-words.json` ([[Tags and people]]).

# Names that work on every system

Files and folders that Shale makes get names that also work on Windows and macOS: the characters
Windows forbids (`< > : " / \ | ? *`) and control characters become `-`, a trailing dot is dropped,
a Windows device name such as `CON` or `NUL` gets a `_` (`CON_`), and a name is cut to 200 bytes when
you type it (127 when Shale makes it, as the imports do). If a name you typed had to change, the
message says what and why: "Saved as `a-b.md`: `:` is not allowed on Windows". Links to the file use
the name it got. Files that are in the vault already are never renamed by this.

If the vault is shared with a Windows or macOS computer (for example through [[Git sync]]), find the
names that would break there: **Settings → Vault → Check names for Windows and macOS…**. The check runs
in the background (a spinner says so, **Cancel** stops it, see [[Background work]]) and lists each file or folder with the reason and the name it would get:

- characters Windows forbids, a trailing dot or space, a device name;
- a name longer than 200 bytes, or a path longer than 240 characters (counted from the vault folder);
- names that differ only in letter case in one folder (`Plan.md` and `plan.md`), which Windows and
  macOS see as one, and names that differ only in how an accent is stored (`Café` typed on Linux and
  `Café` copied from a Mac).

**Rename** changes one, **Rename all…** all of them after a question. They are renamed like any rename
([[Notes and links]]): links in other notes are rewritten, and a name that is already taken gets
` 2`, ` 3` and so on (a long name is shortened to make room for the number). `.git`, `.shale` and
the trash are not looked at.

The same check lists the vault's **links to media outside the vault** ([[Sounds and videos]]) in a
second part, "Media outside the vault": how many there are, the libraries that this computer has not
set up (or whose folder is not there), and by note the links that need a look: a file that is not
found, a library that is missing or a path that leaves the library folder, and file links
(`file://…`), which only work on this computer. Library links whose file is there are not listed.
The files are looked up in the background, so a slow or unplugged disk does not stop the window.

# Moving the sources into the addons folder

The notes that Shale makes from outside sources (saved chats, imported mails, events and posts, web clips; Zammad ships in its final layout and is not part of this) live below the **addons folder** (`addons` by default, Settings → Vault) in `<source>/<year>/<month>/`, their files in `<source>/data/<year>/<month>/<note name> files/`. Vaults made before that had them elsewhere: chats in a folder of their own with one folder per month, mails and posts in the folder you chose in the Import dialog, clips flat in the clip folder, and their pictures and attachments in `z_media/`.

When you open such a vault, Shale **asks first**, the first time on this computer: a dialog "Move the source folders into the addons folder?" names the folder with its full path, how many notes and files move from which folder to which, and how many notes get the links in them rewritten. Nothing in the folder has been changed at that point. **Move** is your yes: Shale saves it in its own settings of this computer (`addons_move_yes`, never in the vault), then moves. **Not now** changes nothing and Shale asks again at the next start, not again in this session; **Move now** in Settings → Vault stays there and its click is the yes. Until you answer, and after Not now, the chat archive, the mail and social import, the web clips and the add-ons write nothing into the source folders (they say why, and what they brought in waits), while the sync of a vault runs as usual. A folder that you copied from elsewhere is asked about as well, even if it says that it was moved already; an interrupted move in it is asked about too, and nothing of it is read, repaired or removed before your yes. When there is nothing to move, nothing is asked. After your yes, Shale **moves them once, by itself, in the background**, and at every later start without asking (the corner indicator shows "Moving the source folders into the addons folder…" with Cancel). Each note goes to the folder of its own date, its files go to `data/`, and **every link** to a moved note or file anywhere in the vault is rewritten, as when you rename a note. A picture that another note of yours embeds as well is **copied**, not moved, so that note keeps working. Nothing is overwritten (a taken name gets a number), and a note that is found only by its type (a `chat-…`, `social-post`, or an `email` or `event` with the property `imported`) is moved wherever it lies, except in your own address book and in `z_media/`. A mail note without the property `imported` is yours and stays. The two folders for **saved chats** and **web clips** are settings of Shale itself, not of one vault, and are always **relative to the addons folder**. At the first start of a Shale that has this, an older value outside it (`Archiv/Chat`) is turned **once** into its last name (`Chat`, so `addons/Chat`), whichever vaults you have; after that Shale never reads those settings as a folder of a vault. In a vault that is not moved yet, chats and clips are therefore found **by their type** only: a folder of your own that happens to be named `Chat` is not touched, listed as a source or put into the ignore rules of git sync. The price: files of an old, differently named chat or clip folder that no note links stay where they are, unmoved and unnamed.

While it runs the sync waits, and so does the saving of notes (a note with changes that could not be saved stays where it is for now). The move is one entry of the history (a vault with git: one snapshot "Move source folders into addons/"), made before the next sync. A file that cannot be moved (it is locked, you may not write there, its name does not fit) **stays where it is**, is named in the message at the end, and is tried again at the next start, or at once with **Move now** in Settings → Vault. If Shale stops in the middle, the next start takes the move up again before any sync. Shale writes down what it is about to move before it moves it, so a full disk or a stop at any point never leaves a moved file without its links: the next start finishes them. A note whose links could not be rewritten (it was locked, or you edited it at that moment) is **listed in Settings → Vault by path with the reason**, next to Move now, and tried again at every start and with Move now; it does **not** hold up the sync or the sources. The original of a file that had to be copied across a mount stays until no note points at it any more. If you change the link yourself, or the note is gone, Shale drops the entry.

The vault remembers that the move happened (`addons_moved` in `.shale/settings.json`, which travels with the vault), so a second computer finds the files moved already. An **older Shale** does not know it and may write new items into the old folders; the new Shale moves them at its next start. A Shale that is **older than the vault's layout** says "update Shale" and writes nothing into the sources until it is updated.

# Add-ons a vault uses

`requires` in `.shale/settings.json` lists the add-ons the vault uses, and `addon_grants` what each may write into it. Both travel with
the vault, so a second computer offers the same add-ons and a vault that needs one it does not have says so ([[Add-ons]]).

# Start at login

**Start Shale when I log in** (Settings → Vault, off by default) makes the system start Shale when you log in, so
your notes are open and the command line and the web clipper find a running Shale. It adds an entry your system
reads at login: a file in `~/.config/autostart` on Linux, a LaunchAgent on macOS, the `Run` key of your user on
Windows. The checkbox shows what the system has, so removing the entry by hand or in your desktop's settings turns it
off here too. Shale opens the vault opened last (see **Reopen the last vault at start**). In Flatpak the setting is
not available yet. `shale --instance start …` opens the window when none runs, for a command that wants one
([[Command line]]).

# AI tools

**Let AI tools use Shale (MCP)** (Settings → Vault, off by default) lets an AI tool that runs the command `shale mcp`
use Shale's commands as tools. While it is off, `shale mcp` ends with exit code 7. A tool that only reads runs at once;
one that changes things (an export, publish, import, sync) asks you in the Shale window each time, and is refused when no
window runs. The status bar shows "AI tool connected" while one is. See [[Command line]].

#userguide #settings
