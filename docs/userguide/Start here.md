---
folder-note: true
title: Shale user guide
logo: z_media/shale-logo.webp
subtitle: Notes, links, drawings, mail, calendar and feeds in one native app
created: 2026-11-16T18:29:35+01:00
---
Welcome. You are reading this guide **in Shale**: it is a vault, a plain folder of markdown
notes, and it uses the features it explains. Click a blue link, press Ctrl+E to switch between
editing and reading, open the graph from the ribbon and see how the notes connect.

![[How notes connect.excalidraw]]

*(That is a drawing, embedded with `![[How notes connect.excalidraw]]`. Double-click it in the
file list to edit it.)*

# Where to go

Writing and finding:

- [[Notes and links]]: wiki links, embeds, suggestions, moving and renaming.
- [[Editor]]: line numbers, Markdown preview, vim-style editing, lists.
- [[Find and replace in a note]]: the find bar with its count and options, replace and replace all, regular expressions, in the editor and the reading view.
- [[Formulas and the formula builder]]: write formulas with a preview, symbol palettes and structures, as TeX or as an SVG picture.
- [[Writing a thesis]]: chapters as notes, citations from a `.bib` file, numbered figures and tables, a sample thesis to read and copy, and how to export it.
- [[Reading view]]: the note without the markup.
- [[Callouts]]: highlighted boxes (note, tip, warning, …) that can fold.
- [[Diagrams]]: Mermaid diagrams (flowchart, state, pie, sequence, class, ER) drawn from a fenced block, and what stays code.
- [[Search and pickers]]: find notes, text, mail and posts.
- [[Search syntax]]: what you can type in a search, for notes, mail and posts.
- [[Query blocks]]: a list or table of the notes a query finds, inside a note, that follows the vault.
- [[Bases]]: Obsidian's `.base` files, read-only: a table of notes in a tab and inside a note.
- [[Text and code files]]: plain text and source code, edited in a tab with line numbers and colours, `![[tool.rs#L10-L40]]` in a note.
- [[Tabs]]: reorder, pin, come back later.
- [[Tags and people]]: tags, tag suggestions and contact notes.
- [[Sounds and videos]]: players for audio and video in your notes.

Organising:

- [[Tasks]]: every to-do of the vault in one list.
- [[Focus timer]]: a pomodoro-style timer for work and breaks, with a sound and a break overlay.
- [[Templates]]: new notes and inserted text from templates, with the date, questions and your answers filled in.
- [[Unlinked notes]]: the notes and drawings no link connects.
- [[Boards]]: Kanban boards, lanes made from queries, cards that are notes.
- [[Drawings]]: sketches, Obsidian drawings and canvases.
- [[Graph and backlinks]]: how your notes connect.
- [[Window layout]]: ribbon, sidebars and dialogs.
- [[Background work]]: spinners, Cancel and the indicator at the top right.
- [[Command palette]]: every command and its key in one box, found by typing; questions are asked in the same box.
- [[Keyboard shortcuts]]: all keys, all changeable.
- [[Glossary]]: every feature from A to Z, with its note, its keys and where to change them.

Your other data:

- [[Calendar]]: local and CalDAV calendars.
- [[Mail]]: IMAP, writing, signing and encrypting.
- [[Feeds]]: Mastodon and Bluesky.
- [[Zammad]]: the tickets of your helpdesk as notes: queries, an incremental sync, attachments, tags.
- [[Shared lists]]: the shopping lists of your household and other lists of an add-on: tick off, add, change amounts, by keyboard.
- [[KitchenOwl]]: the token and the account of the KitchenOwl add-on.
- [[Forges]]: the issues, pull requests, commits and CI of your forge accounts, read only: the token, the Forges view with its tree and favourites, the list and the detail.
- [[NetBox]]: search the objects of your network after `[[n `, link to them and see their cards, read only.
- [[Immich]]: search the pictures of your photo library after `[[i `, link to them, download them and see their cards.
- [[Paperless]]: the Paperless-ngx server of a vault: its address and token, the `[[d` prefix, links or downloads.
- [[Chat]]: Matrix rooms, read-only. [[Matrix at Northfield University]]: signing in, verifying the device and archiving a room, step by step.
- [[Import]]: mails, events and files become notes, and notes become Word files.
- [[Web clipper]]: save the web page or the selection you are reading in a browser as a note.
- [[Thread view]]: the mails of one conversation, in date order, and keys to step through them.
- [[PDF]]: export notes, read PDFs.
- [[Publishing a vault]]: your notes as a website, built with Hugo; [[Publishing to a server]]: how a server builds and serves it.

Keeping it safe and tidy:

- [[Turn on sync]]: keep your notes safe with a history on this computer, or sync them with a server.
- [[Git sync]]: the same vault on several computers.
- [[File history]]: earlier versions of a note, and getting a deleted note back.
- [[Vaults in cloud and network folders]]: Nextcloud, Dropbox, OneDrive, network drives: what is safe.
- [[Connection security and keys]]: which keys and connections hold up against a future quantum computer, and what to choose.
- [[Vault settings]]: what travels with a vault.
- [[Data usage and caches]]: what Shale keeps on disk.
- [[Notifications]]: the bell, the banner and the list of what happened, and which sources notify.
- [[Updates]]: new releases: notify, download or install, and what is checked.
- [[Add-ons]]: the separate programs that come with Shale, and what a vault needs.
- [[Command line]]: exports, publishing, checks and sync status without a window, for scripts and cron.
- [[Settings reference]]: every setting, its default, and where it lives.
- [[Fonts]]: the font and text size of the editor, dialogs, mail, calendar and feeds.
- [[Themes]]: light and dark colour themes, your own Alacritty theme files.
- [[Translating Shale]]: the language of the window, and how to add a language as a file.

# Where this guide comes from

Press **F1** in Shale (or Settings → Help → **Open user guide**) to open it. The guide is built
into the program, which unpacks it once per version into its data folder (on Linux
`~/.local/share/shale/userguide-<version>/`; on macOS and Windows the "data" folder of the
system) and opens that copy as a vault. The start screen has the same as a button, **Open user
guide**. Your notes, tabs and edits stay in the copy: the next version of Shale makes a new copy,
and a copy that exists is never overwritten. When you changed, added or deleted a file of it, F1
asks first: **Open my copy** (the default) or **Restore the original**, which keeps your copy,
moved aside as `userguide-<version>.edited-<date>` next to it, and unpacks the original. Settings
→ Help has **Restore user guide…** for the same, and **Open user guide in…**, which unpacks the
guide into an empty folder of your choice and opens it there as one of your vaults. **Create vault
with sample notes** on the start screen (and "Start with sample notes" of Create…) unpacks this
guide too: the sample vault is the guide. The release
also has the guide as `shale-userguide-<version>.zip`, to unpack anywhere and open as a vault,
and as one PDF to print or read anywhere, `shale-userguide-<version>.pdf` (made from this vault
as a book).

# Reading the guide online

The guide of every version is also a website: <https://rabalyn.github.io/shale/guide/> opens the newest
one. Each page has a menu in its top bar, "Version X.Y.Z", that lists every version that is online, so you can
read the guide of the version you run: choose another version and you land on the same note there, or on its
start page when that version has no such note. Without a script in your browser the menu is a short list of
links (the newest version, all versions, the keymap). The search of a version looks in that version only. The
website holds the same notes and pictures as this guide, the videos too. Its older versions can be taken
down by the owner when the site gets too big; their release files (`shale-userguide-site-<version>.tar.gz`, the
same website as one file to unpack on your own server, besides the zip and the PDF) stay on the release page.
The last entry of the menu, "dev (unreleased)", is the guide of the development version: what the notes say
today, which can be ahead of the version you run. Its pages say so and are not offered to search engines. Until
a release has a guide online, <https://rabalyn.github.io/shale/guide/> leads to it.
The keyboard as a page is at <https://rabalyn.github.io/shale/>, and it links back to the guide.

# Installing on macOS

For now new releases have no downloads for macOS and Windows, only for Linux (x86_64). Releases up to 0.8.2 have them; Shale
installed from one announces a newer version and says that it cannot be downloaded from there.

Open `shale-<version>-macos-arm64.dmg` (Apple silicon) and drag **Shale** onto the **Applications** link in the window. The first
start needs one extra step, because the app is not notarised by Apple (it is signed ad hoc): right-click Shale in Applications and
choose **Open**, then **Open** again; or try to open it once and choose **Open Anyway** in System Settings → Privacy & Security; or
run `xattr -dr com.apple.quarantine /Applications/Shale.app` in the Terminal. Because the signature changes with every version, the
Keychain may ask again for access to your saved passwords after an update. Shale finds programs from Homebrew (`git-lfs`, `ffmpeg`,
`gpg`, `pandoc`) even though Finder starts it with a short search path.

# Installing on Linux

The Linux download unpacks to a folder `shale/` with an `install.sh`. Run `./install.sh` in it to
put Shale in `~/.local/bin` with its app menu entry and icons, or `sudo ./install.sh --prefix /usr/local`
for all users; `./install.sh --uninstall` removes what it installed (your vaults and settings stay).
Running it again upgrades. If a library is missing, the script names it.

On Arch Linux, the package `shale-bin` installs the same download system-wide: build it from
`packaging/aur/shale-bin/` in the source with `makepkg -si`, or install it with `yay -S shale-bin` or
`paru -S shale-bin` once it is on the AUR.

# If Shale does not open

When the window cannot open, Shale tells you why and ends with exit code 1. In a terminal the
message is on screen. If you started Shale from the app menu, the desktop shows it as a
notification or a small dialog. It has three parts: what happened, what is missing, and what to
try. In a terminal there is a last line, `Details:`, with the words of the system.

- **There is no screen.** Shale was started without a desktop session, for example over ssh.
  Start it from your desktop. The commands without a window (`shale help` lists them) work anywhere.
- **It cannot connect to the screen.** On Linux the Wayland or X11 libraries are missing, or the
  desktop session does not answer. The message lists the packages for Arch, Debian or Ubuntu and Fedora.
- **A keyboard library is missing.** On Linux, `libxkbcommon`, and in an X11 session `libxkbcommon-x11`.
  The message names the packages.
- **No usable graphics driver.** Shale draws its window with Vulkan or OpenGL (DirectX 12, Vulkan or
  OpenGL on Windows, Metal on macOS). Install or update the graphics driver. If Shale worked before,
  you can try another way to draw: start it as `WGPU_BACKEND=gl shale` or `WGPU_BACKEND=vulkan shale`.
- **Shale had to close its window.** An error ended the window while Shale was running. Start Shale
  again. If it keeps happening, start it from a terminal and tell the Shale project what it prints.

The message never holds a password or the path of a note or vault. Your own folder is shown as `~`.

# How to read this guide

Each note names the setting or key you need, and every picture was made by the app itself
(`docs/screenshots/regen.sh`), so it shows the current look; the short videos were recorded
by it too (`docs/screenshots/regen-clips.sh`). Things that are planned but not
built yet are not described here.

- [ ] Open the graph (ribbon) and find the note with the most links
- [ ] Press Ctrl+P and jump to [[Keyboard shortcuts]] by typing a few letters of its name
- [x] Open this guide as a vault

#userguide #start
