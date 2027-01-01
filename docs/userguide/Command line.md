---
features:
  - "Command line"
created: 2026-11-27T14:56:53+01:00
---
Shale can do some of its work without a window, from a terminal, a script or a cron job: write a PDF, write or
publish the site, check the names of a vault, ask for updates, look at the state of git sync. Back to [[Start here]].

`shale help` lists the commands and `shale help export site` explains one. Everything is read from one table, so
the help, the usage lines and the error messages always match.

# The commands

| Command | What it does |
|---|---|
| `shale export pdf <note or folder> -o <file.pdf>` | a note as a PDF, or a folder as a book, with what the export dialog starts with ([[PDF]]) |
| `shale export docx <note> -o <file.docx>` | a note as a Word file; needs pandoc |
| `shale export site <output folder> [--dry-run] [--no-notices]` | the vault as a Hugo site, without pushing it ([[Publishing a vault]]) |
| `shale export xwiki <output folder> [--dry-run]` | the pages of the notes your XWiki rules choose, as XWiki 2.1 files, without pushing them and without any network; `xwiki` is the word of the XWiki add-on, and any add-on that pushes names its own word the same way ([[Publishing a vault#Publishing to an XWiki]]) |
| `shale export addon <word> <output folder> [--dry-run]` | the same for any add-on that pushes, named by its word (`shale export xwiki …` is short for it); a word no add-on has is exit code 2 |
| `shale import files <files…> --folder <folder> [--tag <tag>]` | imports mails, events, notes, pictures, PDFs and other files into the vault as the Import dialog does; what was imported before is skipped; for mails, events and posts `--folder` is a subfolder of their source folder (`addons/Mail`, `addons/Social`), as in the dialog |
| `shale import addon <importer> <source> --folder <new folder> [--dry-run]` | imports a folder or an archive with the importer of an add-on, once, as a new folder of notes with its media in the media folder; the importer is named by its key (`dokuwiki/import`) or by its own word, which can stand in place of `addon <importer>` (`shale import dokuwiki wiki.tar.gz --folder Wiki`: the data of a DokuWiki, with a note that reports what could not be converted, [[Import]]) |
| `shale mail fetch [<account>]` | fetches new mail into the local mail store; never signs in (exit code 4 without a stored sign-in) |
| `shale update install` | downloads, verifies and installs the newest Shale |
| `shale typst-template install <entry> [--dry-run]` | installs a template of the Typst Universe list (for example `modern-hsh-thesis`) as the **Install** button of the PDF dialog does: pinned versions, checked checksums, no plugins; exit code 2 lists the entries there are ([[PDF]]) |
| `shale completions <bash\|zsh\|fish\|powershell>` | prints the completion script of a shell, made from the same table as the help |
| `shale publish site [--take-over] [--without-notes] [--personal-data-checked] [--confirm-target] [--no-notices] [--dry-run]` | the site, pushed to the publish remote of the vault; it stops with exit code 7 and lists what looks like personal data unless `--personal-data-checked` says you checked it (`--dry-run` only lists the findings and publishes nothing), when the site has no note and an earlier one is published unless `--without-notes` says so, and when this computer has not confirmed the publish address unless `--confirm-target` says it is right ([[Publishing a vault]]) |
| `shale push <add-on>/<sink> [--dry-run] [--only <note>]… [--password-stdin] [--cookie-stdin]` | pushes the notes the sink's rules choose to where an add-on sends them, as the button on Settings → Add-ons → Publishing does (`--only` pushes just the notes you name, by their path in the vault, one `--only` for each); exit code 0 done, 3 partly done, 1 failed, 4 no login stored or a login that was refused |
| `shale publish xwiki [--dry-run] [--only <note>]… [--password-stdin] [--cookie-stdin]` | pushes the chosen notes to your XWiki, the same run as `shale push xwiki/push` (with `--cookie-stdin` you hand over the cookies of your browser session when the wiki signs in by SSO); a page somebody changed there is refused and listed, never overwritten; exit code 3 when a page was refused or failed ([[Publishing a vault#Publishing to an XWiki]]) |
| `shale publish addon <word> [--dry-run] [--only <note>]…` | the same for any add-on that pushes, named by its word (`shale publish xwiki …` is short for it); a word no add-on has is exit code 2 |
| `shale vault check [--fix]` | the files and folders whose names break on another system; `--fix` renames them and updates the links (needs the vault alone) |
| `shale update check` | whether a newer Shale was released ([[Updates]]) |
| `shale sync now` | syncs the vault with git: commit, fetch, merge and push, like **Sync now** in the window ([[Git sync]]) |
| `shale sync drop-folder <folder>` | says that a drive or share inside the vault that is away or empty is meant to go, so the next sync takes the files that are not in it for deleted and Shale writes there again ([[Git sync]]) |
| `shale sync status` | whether the vault is a git repository, and what a sync would do ([[Git sync]]) |
| `shale capture <key> [text]` | opens the capture of the template with that key in the running Shale and brings the window to the front (a drop-in goes into the open note instead; with none open it fails and writes nothing); the text is the `{{selection}}` of the template; `--list` prints the keys and names; without a running Shale, exit code 5 ([[Templates#Capture]]) |
| `shale status` | what the running Shale says of itself: its version, the vault it has open and what it is busy with; or that none runs |
| `shale mcp` | serves the commands as tools to an AI tool over standard input and output; off until **Let AI tools use Shale (MCP)** is on in Settings → Vault (see below) |

An export by an add-on (`shale export addon`, `shale export xwiki`) is refused as a whole, and writes nothing, when what the add-on made has more than 100,000 files and folders, more than 20 GB, folders more than 32 deep, or anything that is not a plain file or folder.

`shale <folder>` and the window's own options (`--screenshot`, `--size`) work as before. A folder that is named
like a command is opened as `shale ./export`.

`shale --dev` starts the normal window and also writes a log of the run for developers: which keys and mouse buttons were
pressed, which views, tabs and dialogs opened, which background tasks ran and which steps of a flow (mail sync, import) began
and ended. A bar at the top of the window says "Dev logging on" for as long as it runs. The log is a file in the `dev-logs`
folder of Shale's cache folder (`20261213-101500.jsonl`: the date and time the run started), readable by you alone. It holds no note
text, no typed text, no note names and nothing from password fields. `shale --dev=content` also writes typed text and note
paths, for that run only; the bar then says "with content". A log stops growing at 50 MB, and Shale keeps the ten newest.
When you close the window, Shale prints what the log could not see (kinds of action it never logged, and how often a key press
or a click had no visible result) as a short text in the terminal. Nothing is ever sent anywhere. `--dev` does not go with
`--screenshot` or `--record`.

`export pdf`, `export site` and `publish site` take `--no-notices`: it leaves out the line below a drawing that names
the makers of its shapes ([[Drawings]]). Without it the line is there.

`export pdf`, `export docx` and `export site` take `--web-images`: the images that a note links from the web are then
downloaded and included (the box "Include images from the web" of the export dialogs). Without it they stay links. An
image that cannot be downloaded stays a link with its alt text and is one warning; the export still finishes. For
`export pdf` of a folder (a book) the flag includes the images of all its notes.

`export pdf` and `export docx` do not replace a file that is there: they end with exit 1 and write nothing, so one note's export never overwrites another's. `--replace` says the file may be replaced. In the export dialogs the first press of **Export** on a file that is there says so, and the second replaces it.

`export pdf` takes `--engine builtin|latex|typst`, the engine choice of the export dialog ([[PDF]]); without it the
built-in engine makes the PDF. `--template` names the template: for `latex` a set and kind of the vault's template sets
(`set/kind`, or a set or a kind alone; without it the note's `latex-template:` property, else the set's own kind), for `typst`
`thesis`, `pub` or `beamer` (Thesis, Article, Slides; Thesis without it). `latex` needs a TeX (the settings of Settings →
LaTeX decide which) and takes a folder as a book too; `typst` takes a folder as a book as well, with `thesis` or `pub`
(slides take a single note, so `--template beamer` with a folder is a usage error, exit 2). `typst` needs the **Typst** add-on
([[Add-ons]]): without it installed and switched on, `--engine typst` ends with exit 1, says what is missing and where to get it (Settings → Add-ons → Typst), and writes no file.

While a Shale window runs, these commands are done **by the window** (see below): `shale sync now` and `shale import files`
when the window has that vault open, and `shale publish site`, `shale update install`, `shale mail fetch` and `shale typst-template install` always. Without
a window they run in the command's own process: the first two under the lock of the vault, the other four under the lock
of Shale itself, so a second command (or a window that starts meanwhile) ends with exit code 6 (`--wait` waits).
The window does them with its own flows: `shale update install` is the window's update (it shows the new version and
**Restart now**), `shale publish site` and the **Publish** button of the settings never run together, and the window's own
sync waits while `shale import files` or `shale vault check` changes the vault.
`shale vault check --fix` renames files of the vault: it needs the vault alone, and a window that has the vault open
refuses it with exit code 7 (**Settings → Vault → Rename all** does the same inside the window).

# Which vault

A command that acts on a vault takes, in this order:

1. `--vault <folder>`;
2. the vault that holds the path you gave (`export pdf Notes/Plan.md`): the nearest folder above it with a
   `.shale` or `.obsidian` folder; a folder with none above it is a vault itself;
3. the vault that holds the folder you are in;
4. the vault that a running Shale window has open (not with `--instance never`).

Shale never falls back to the vault it opened last, so a job that runs from cron cannot touch the wrong one. When
none applies, the command ends with exit code 2 and says so.

# A running Shale, and the vault lock

Only one Shale window runs for you. A command finds it over a socket that only you can use (a Unix socket in your
runtime folder, a named pipe on Windows; no network port is opened). `--instance` says what to do with it:

| `--instance` | What it does |
|---|---|
| `auto` (the default) | uses the window where it helps (the vault it has open, rule 4 above, and the commands listed above) and works without one. It never starts a window, so cron and ssh never open a GUI. |
| `require` | needs a running Shale and sends every command to it (only `status` and `completions` answer by themselves): exit code 5 when none runs, or when it is another version of the protocol ("restart Shale") |
| `start` | opens the window when none runs (the way a double click does, with the `--vault` folder if you gave one), waits for it and goes on as `require`. Needs a desktop session; exit code 5 when it cannot be started. See also **Start Shale when I log in** in [[Vault settings]]. |
| `never` | ignores a running Shale |

A vault has a lock that lives in your data folder, never in the vault. The window holds it while the vault is open,
and a command that changes the vault (`sync now`, `import files`, `vault check --fix`) needs it alone. Run from another
terminal while the window has the vault open, `shale vault check --fix` ends with exit code 6 (busy); with `--wait` it
waits until the window lets go. In the other direction a window that opens a vault while a sync from
the command line runs waits for it ("Opening … (waiting for a sync from the command line)"), and Cancel stops the wait.

# Commands that the window does

A command that is sent to the window runs there, in the window's world: **unsaved typing is saved first**, then it runs as a
task of the window ("Running “shale import files” from the command line…" in the list of background work, with **Cancel** where
the command can be stopped), with the settings, git and mail store of the window. `shale sync now` is the window's own sync:
the same task as **Sync now**, with its progress in the window, and the command prints what it did. A command that is sent
to the window gives exactly what it would give without one: the same text on standard output, the same progress on
standard error and the same exit code. Ctrl-C in the terminal stops the command in the window, too.

`shale status` shows the other side: the version of the running Shale, its vault and its tasks, or "No Shale is running."
(exit code 5 with `--instance require`).

# AI tools (MCP)

`shale mcp` lets an AI tool (an assistant or an agent that speaks the Model Context Protocol) use Shale's commands as
tools: point the tool at the command `shale mcp` (a local server over standard input and output; Shale opens no network
port and has no MCP over HTTP). It is **off by default**: turn on **Let AI tools use Shale (MCP)** in
[[Vault settings]], or `shale mcp` ends with exit code 7 and says so.

- Every command of the table is a tool, with the arguments and options as its schema (`tools/list`), except
  `completions` and `mcp` itself. `vault check --fix` is not offered: renaming is done in the app only.
- A tool that only reads (`vault check`, `sync status`, `update check`, `status`, `mail fetch`) runs at once.
- A tool that changes things (the exports, `publish site`, `publish xwiki`, `import files`, `import <importer>`, `sync now`, `sync drop-folder`, `update install`, `typst-template install`) is marked
  destructive, and **Shale asks you in its window each time** ("Let an AI tool run this?", showing the command, with Allow and
  Deny). The question is in the window, never in the chat: an AI tool can pretend you said yes, and text in a note can steer it.
- **Without a Shale window** such a tool is refused; only the tools that read run.
- While an AI tool is connected the status bar says "AI tool connected" and Settings → Vault says so too.

# Output, `--json` and exit codes

The result is on standard output. Progress and warnings are on standard error, and `-q` silences them (errors stay).
`--json` prints one JSON document instead of text: `{"result": {"action", "dryRun", "outcome", "warnings", "failed"}}`,
or `{"error": {"code", "message", "data": {"kind", "exit"}}}` when the command did not work.

| Exit code | Meaning |
|---|---|
| 0 | done |
| 1 | failed, with the reason on standard error |
| 2 | the command line does not fit (an unknown command or option, a missing value or argument) |
| 3 | partly done: `vault check` found names to fix |
| 4 | needs a sign-in, or the keyring cannot be reached |
| 5 | no running Shale, with `--instance require`, or a window of another version |
| 6 | busy: a task or a lock is held |
| 7 | refused: only the app can do it, updates are off (`SHALE_UPDATES=off` or the setting), or the notes hold personal data nobody checked (`shale publish site`) |
| 130 | interrupted with Ctrl-C |

`--dry-run` is accepted by the commands that can do one (`export site`) and is an error for the others.

# The old forms

`shale --export-pdf <folder> <file.pdf>` and `shale export-site <vault> <output folder>` (with `--dry-run` or
`--publish`) still work for two more releases: they are rewritten to the new commands and say so on standard error.
After that they end with exit code 2 and name the new command.

# On Windows

`shale.exe` has no console of its own, so `cmd.exe` would not wait for it and `%ERRORLEVEL%` would be wrong. The
download has a small console program, `shale.com`, next to it: it starts `shale.exe`, waits for it and passes its exit
code on. Typing `shale` in a console starts it (`.com` comes before `.exe`).

#userguide
