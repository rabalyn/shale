# Shale

[![build](https://github.com/rabalyn/shale/actions/workflows/build.yml/badge.svg)](https://github.com/rabalyn/shale/actions/workflows/build.yml)

> [!WARNING]
> **Shale is built entirely by AI coding agents.**
>
> All of Shale (its code, tests and documentation) is written by AI agents through agentic
> coding, not by hand. The owner decides what Shale should do, sets and approves the specs and
> design decisions in `docs/`, reviews the changes and tests the app, but does not write the code.
>
> Some people do not want to use, support or contribute to software made this way. If that is
> you, Shale is not for you, and that is a fair choice. Every release page carries the same notice.

A native Rust notes app for the desktop: Linux, macOS and Windows (licensed under the GPL-3.0-or-later). Your vault is a plain folder of
markdown files. Notes link to each other with `[[wiki links]]`.

**User guide**: every feature, setting and shortcut, online for every version: <https://rabalyn.github.io/shale/guide/> (also built into the program under Help, and a zip, a PDF and a website with every release).

- **Links you can see**: `[[Note]]` is **blue** when the note exists and **red** when it doesn't.
  Click a blue link to open the note. Click a red link to choose where to make the note (or to use a person of your address book), and open it.
- **A formatting toolbar and colours**: a row of buttons above the text for bold, headings, lists, links,
  tables and more, and coloured highlights and font colours stored as plain `<mark>` / `<span>` HTML.
- **A thesis bar**: a second row under it, off by default, with Insert citation, Insert reference, Label, the Insert,
  Part and Captions menus and Formula… (the formula builder); it shows with a setting, for a note with thesis
  properties, or per tab. Every button is a definable action. The user guide has a complete **sample thesis** (chapters,
  citations, numbered figures, tables and equations, an appendix, abbreviations) and a note on writing a thesis.
- **Math**: `$E = mc^2$` and `$$…$$` are typeset in the text, the reading view, tables and the PDF export,
  by Shale itself with the bundled font STIX Two Math (no TeX needed). A formula can also be a **formula SVG**:
  a vector picture of the formula that holds its TeX, which any program shows; in Shale and in the exports it is the
  math of that TeX again, not the picture. The **formula builder** (the Formula… button of the thesis bar) writes
  either: a TeX field with a live preview, symbol palettes and structure buttons with placeholders, then Insert as
  LaTeX (`$…$`) or Insert as SVG; opened on a formula SVG it rewrites that file in place and says where that file is used ("3 uses in 2 notes"), with
  Previous and Next through the uses in the peek. A right click on a
  formula copies it as text or as an image (PNG), or opens it in the builder.
- **Diagrams**: a fenced `mermaid` block is drawn as a flowchart, state, pie, sequence, class or ER diagram in the reading view, by
  Shale itself (a Rust crate, always built in; no Node.js, no browser) in the theme's colours; what it cannot draw stays code, with a line that says why.
- **Comments**: `%%a remark%%` and `%%` blocks are hidden in the reading view, dimmed in the editor and left out of every export
  (PDF, LaTeX, Word, the Hugo site, a book), as in Obsidian.
- **Callouts**: `> [!note] Title` and the other types are drawn as boxes in the reading view, with an icon, a colour per type and
  folding (`-`, `+`) that is saved in the note; the editor draws them too, with the same folding.
- **Carousel**: a quote `> [!carousel] Title` with one embed per line (picture, PDF page, video, note, ...; Enter adds the next slide) is a carousel in the reading view (one
  picture at a time in the reading view and the editor, buttons, dots, caption, ← and → under the pointer); in other editors it is a quote with all the
  pictures, and the exports show every picture in order.
- **Query blocks**: a fenced block `shale-query` shows the notes a query finds as a list or a table (with `sort:`, `columns:`,
  `limit:`, or the lane of a board) and follows the vault; a hover or a click peeks a note, and the exports write the list out.
  A fenced block `query` (Obsidian's search embed) is translated and drawn the same way.
- **Bases**: Obsidian's `.base` files open read-only in a tab as a table or as cards (with cover images) of each view, with formulas, groups and summaries, and `![[x.base]]` or a `base` block draws one in a note.
- **Themes**: nine built-in light and dark colour themes (Shale, Dracula, Nord, Catppuccin, Gruvbox, Solarized,
  GitHub), one that follows the system's light or dark mode, and any Alacritty terminal theme file you put into
  the themes folder.
- **Suggestions while you type**: type `[[` to get matching note names. Enter or a click picks one, and the
  last entry creates a new note.
- **Drawings**: hand-drawn style sketches stored as standard `.excalidraw` JSON files.
  Put `![[Sketch.excalidraw]]` in a note to show the drawing there. With the draw.io add-on, a panel offers
  AV and IT devices with their ports, and cables attach to the ports.
- **Created, modified and priority**: a note Shale saves gets `created:` and `modified:` (full ISO 8601 times) in its
  front matter, `modified:` moving only when the text changes; `priority:` takes `highest` to `lowest`.
- **To-do list for the whole vault**: every `- [ ] task` from every note in one list.
  Tick tasks off there (the change is saved to the note), filter them, and sort by due date
  (`📅 2026-12-01` or `due:2026-12-01`).
- **Unlinked notes**: a view of the notes and drawings no link connects (orphans, or without backlinks), sorted by date changed or name; and **To approve**, the values that wait for your answer after a sync or from a source.
- **Kanban boards**: a note with `type: board` is a board; its lanes are `##` headings that fill themselves from a query (`status:doing`, `#todo`), with `sort:`, pinned `[[links]]` and a settings form per lane. Cards are notes (or drawings) with due, status, priority and tag chips; a click opens a small editor of the note next to the card, Ctrl+Click or Enter a tab; drag a card to another lane to set the lane's property (`status: doing`) in its note, or to pin and order it by hand; drag a note, a drawing or a folder from the file list onto a lane to pin it (a folder: all its notes) or onto the empty board for a lane that follows the folder. `blocked-by: [[A]]` makes a card blocked until A is done (`status: done` or a done lane); a selected card shows arrows to its blockers and dependants (set them in the peek, by dragging the card's link handle onto another card, or from its right-click menu), and `sort: dependencies` puts a lane in order with step numbers. **Space b** opens the boards. **Export PDF…** writes the board on landscape pages and then the notes of its cards as one PDF (BOARD-030).
- **Updates**: Shale can look for a new release on GitHub, check its download against the release's SHA-256 file and the owner's signature (a key built into Shale) and notify, download or install it, as you choose (Settings → Updates; off by `SHALE_UPDATES=off`). A package-managed install (AUR `shale-bin`) is never touched. See `docs/userguide/Updates.md`.
- **Turn on sync**: a short wizard in Settings → Add-ons → Sync asks how you want to keep your notes safe (history on this device, a folder another app already syncs, or a git server), signs you in with a token kept in the system keyring or an SSH key, creates or picks the repository (Forgejo, Gitea, GitHub), says what the first sync will do and tests it in plain words. Shale warns when a vault is in a network folder or a cloud-synced folder, and can move a `.git` folder out of one.
- **File history**: Shale keeps earlier versions of your notes and drawings, with or without a git server (on save, when you stop typing and when you close a note), and a history column beside the note (or a panel of the right sidebar) lists them by day in plain words with the size of each change; a click shows the note with its changes marked (inserted and deleted words, folded unchanged parts, a source view side by side for experts) and restores a version as a new change you can undo; Settings → Add-ons → Sync restores a deleted note. A vault without `.git` keeps its history in your data folder, never inside the vault.
- **Feeds**: read your Mastodon and Bluesky timelines in Shale and save a post (or a whole
  thread by one author) as a note, with its pictures and a link back to the post; like, boost, reply,
  quote and write posts with pictures and alt text (a question comes before anything is posted).
- **Zammad tickets as notes** (the Zammad add-on): add a Zammad account on the Zammad page below Settings → Add-ons (a token with `ticket.agent`, kept in the system keyring) and queries in the syntax of Zammad's search box; the tickets they find become notes with one section per article, their attachments and tags, synced in the background on the one computer the vault names (at start and every hour, resumable, asking before more than 2000 tickets). Shale only reads from Zammad and never deletes a note; your own text in them is kept. The folder is on the git sync's ignore list by default.
- **Paperless-ngx** (first step): the vault's Paperless server in Settings: address, aliases, token in the system keyring, the `[[d` prefix and what a pick does, with a connection test; `[[d ` and a few letters of a title find a document and link it (a debounced search in the background, a short cache, errors as one muted line); links to Paperless documents in notes open in the browser, show a preview on hover, offer Download and Copy address in a right-click menu and can be rewritten after a server move; downloading and uploading documents follow.
- **NetBox and Immich** (two read-only add-ons): `[[n ` finds the devices, addresses, networks and rooms of your NetBox and `[[i ` the pictures of your Immich library; a pick writes an ordinary web link, a picture can also be saved into the vault in a chosen size and with or without its location, and resting on a link shows a card of it (see the guide, [NetBox](docs/userguide/NetBox.md) and [Immich](docs/userguide/Immich.md)).
- **Chat**: a Matrix client with end-to-end encryption: a Chat view with a room list of Unread and Favourites, spaces and direct messages, threads, replies, edits, reactions, pictures and files. Sign in to your Matrix account in Settings (OAuth 2.0 or single sign-on in the browser, several accounts), verify the device with another device or the recovery key to read the old encrypted history, and save messages, threads and files into the vault or archive a room month by month (after a typed consent, searchable). You can write too: messages, replies, thread replies, reactions, and edits and deletions of your own messages. It is the Matrix add-on (a helper program that Shale starts and talks to; on Linux it runs in the sandbox and reaches only your servers through Shale's connection broker, on Windows and macOS inside the program for now); install and switch it on in Settings → Add-ons. Without it Settings → Add-ons → Matrix says so, with a button to the add-on's page, and accounts from earlier versions move over by themselves. A message that could not be sent when Shale closed waits in a plain file on this computer, readable by whoever can read your files, until it is delivered or you delete it (see the guide, Chat). The guide walks through [Matrix at Northfield University](docs/userguide/Matrix%20at%20Northfield%20University.md).
- **Forges**: read the issues, pull requests, commits and CI runs of your GitHub, Gitea, Forgejo and GitLab accounts in one view, with a tree of your favourite repositories and of every account, a list with filter chips, a fuzzy filter box and vim-style keys, with the detail and its comments beside it (the forge add-on; text from a forge is made safe before it is drawn). Writing (a comment, a new issue or pull request, close, reopen, labels, reactions) is off until you switch on "May write" for an account; every write is previewed first and unsent texts are kept on this computer; see [Features](docs/FEATURES.md).
- **Linked notes**: backlinks, unlinked mentions, outgoing links, outline, a local graph per note
  and a graph of the whole vault. Headings can be numbered (1, 1.1, 1.2), a note's title line hides a `YYMMDD_` date prefix, links to a heading
  scroll to it, and the PDF export has a table of contents and bookmarks, and a note's `print-*` properties set its paper, margins, font, spacing and more; a folder, or the whole vault, exports as one PDF, a book, with a title page, contents, running headers and links between the chapters (`shale export pdf <folder> -o <file.pdf>` does it without a window). A note, or a folder as a thesis or report, can also be
  exported through LaTeX templates (made by the LaTeX add-on, which you install in Settings → Add-ons) (a catalogue of one-click sets: TU Darmstadt, Hochschule Hannover, TU Dresden, TU Dortmund, DHBW Mannheim, Universität Stuttgart, MIT and more, or Shale's own KOMA-Script set for a thesis anywhere): a guided setup finds or
  installs the TeX, imports the templates and asks for your logo and details. The built-in export needs
  nothing; the LaTeX export needs a TeX, which Shale installs for you only when you agree (about 100 MB to
  download, 330 MB on disk) unless your computer has one, and the university's logo is not part of the templates
  and must be supplied by you. The export dialog marks which kinds fit the note, and the LaTeX group of "New note from template" in the file list makes a note with the fields and headings of a kind.
- **A vault as a website**: `shale export site <out>` (run in the vault, or with `--vault <folder>`) writes the notes your publishing rules choose (off until you turn
  them on in `.shale/settings.json`) as a Hugo site with the Shale theme, links, backlinks, tags, typeset math and a Pagefind
  search box, and `--dry-run` lists what it would write. Nothing of a note you did not choose, and no hidden file, is written; the
  vault is never changed. `hugo` builds the tree (0.158 or newer, see the user guide). Settings → Add-ons → Publishing (or `shale publish site`)
  pushes the site to a repository of your own as one snapshot, with a recipe for building and serving it on a server.
- **A command line**: `shale help` lists the commands that run without a window (`export pdf`, `export site`, `publish site`,
  `vault check`, `update check`, `sync status`). The result is on stdout, progress and errors on stderr, `--json` prints one
  document, and the exit code says how it went (0 done, 1 failed, 2 usage, 3 partly done, 6 busy, 7 refused). The vault is
  `--vault <folder>`, the one that holds the path you name, or the one you are in. `shale <folder>` still opens a vault.
  A running window can do the commands for you (`--instance require`, `shale status`), and `shale mcp` offers them to an AI
  tool (off until you turn it on in Settings, and every change is confirmed in the window).
- **Mail**: read your IMAP mail next to your notes, search it, mark it read, flag, move or delete
  it, write, reply, forward and send mail (plain text, attachments, drafts, an outbox with "undo
  send"), and turn a mail into a note with one key. Shale keeps a local copy of the mail; syncing never
  changes anything on the server, only your own actions do (delete always means the Trash folder;
  a sent mail is never sent twice, and a mail that may or may not have gone out is shown to you
  instead of being guessed). **The local mail copy is unencrypted (like Thunderbird's): use full-disk encryption, and encrypted swap too: Shale locks typed passwords and tokens into memory and wipes them when done, but where the system refuses the lock they could reach a swap file.**
  **Signed and encrypted mail** (OpenPGP and S/MIME) works through the GnuPG on your computer
  (`gpg`, `gpgsm`, your keys, your passphrase dialog): signatures are checked and shown in a strip above
  the mail, you can sign and encrypt what you send, and nothing is fetched from key servers by itself.
  **Read this first: with encryption switched on (Accounts…, Encryption; you must type a sentence to
  confirm), encrypted mails WILL ALWAYS BE STORED DECRYPTED LOCALLY** (the decrypted copy and its search
  text lie unencrypted in the mail folder, next to the encrypted original). Without that switch nothing
  is decrypted. To use your Thunderbird keys, export them there and import them into GnuPG
  (`gpg --import backup.asc`; S/MIME: `gpgsm --import backup.p12`), see below.
  To stay unlocked longer, Accounts…, Encryption can lengthen GnuPG's passphrase cache with `gpgconf`
  (shown first, written only on a second click) or shows the lines to put in `gpg-agent.conf` yourself.
  Sign in with a password or with OAuth2 (Google, Microsoft). Shale has no OAuth2 client IDs of
  its own yet, so you register one (about five minutes, free):
  - *Google:* Cloud console, new project, OAuth consent screen (External, Testing, add yourself as
    a test user), then Credentials, OAuth client ID, type **Desktop app**.
  - Enter the client ID and the client secret in Shale (Accounts…, OAuth2, Google), then
    "Sign in in the browser".
  - Google's scope `https://mail.google.com/` is restricted: an unverified app works for up to 100
    test users, and while it is in Testing, Google ends the sign-in after 7 days.
  - *Microsoft:* Entra admin center, App registrations, new registration, platform "Mobile and
    desktop applications" with redirect address `http://localhost`, allow public client flows,
    permissions `IMAP.AccessAsUser.All` and `SMTP.Send` (for sending).
  - Enter the Application (client) ID in Shale (Accounts…, OAuth2, Microsoft); no secret needed.
  Details in [docs/FEATURES.md](docs/FEATURES.md). A local test mail server with an OAuth2
  provider (podman) is in [tests/mail-env](tests/mail-env/README.md).
  A local CalDAV server (Radicale, podman) with seeded calendars is in [tests/caldav-env](tests/caldav-env/README.md); CalDAV itself is an add-on (`crates/shale-addon-caldav`, the program `shale-source-caldav` next to `shale`), on by default.
  - *Your keys from Thunderbird:* Thunderbird keeps OpenPGP keys in its own store, not in GnuPG's. In
    Thunderbird: Account settings, End-to-End Encryption, your key, "Backup secret key to file" (the
    public keys of others: the key manager, Export). Then `gpg --import file.asc`. S/MIME certificates:
    Settings, Privacy & Security, Manage S/MIME Certificates, Backup; then `gpgsm --import file.p12`
    and put the fingerprint of the issuer (for a self-signed one: of the certificate) into
    `~/.gnupg/trustlist.txt`. In Shale: Accounts…, the account, "Signing and encrypting": pick the key.
    Keys of your correspondents: `gpg --locate-keys name@example.org` (Shale never looks them up itself).

See **[docs/FEATURES.md](docs/FEATURES.md)** for all features with screenshots.

**Keymap**: every shortcut on a drawn keyboard, by system and layer: <https://rabalyn.github.io/shale/> (interactive), [docs/KEYMAP.md](docs/KEYMAP.md) (pictures), and `shale-keymap-<version>.html` with every release.

**User guide**: `docs/userguide` is a Shale vault: it shows the features it explains. In Shale press **F1**
(or Settings → Help → **Open user guide**): the guide is built into the program, which unpacks it once per
version into its data folder (`~/.local/share/shale/userguide-<version>/` on Linux; a copy you edited is never
overwritten) and opens it as a vault, at "Start here". The start screen has a button **Open user guide** too,
and the sample vault ("Create vault with sample notes") is the guide. If you edited your copy, F1 asks whether to open it or
restore the original (your copy is kept, moved aside); Settings → Help has **Restore user guide…** and **Open user guide in…**. Its glossary (`Glossary.md`) lists every feature with its keys. This works in every build, on every system. Each release also has `shale-userguide-<version>.zip` (with
its `.sha256` file) to unpack anywhere and open as a vault (`shale --vault <folder>`, or Settings → Vault folder),
and `shale-userguide-<version>.pdf`, the same guide as one book to print or read anywhere (made by
`scripts/userguide-pdf.sh`).

## Supported systems

| System | Tested | Notes |
|---|---|---|
| Linux (Wayland and X11), x86_64 | before every change lands, for every check tag (Forgejo) and for every release | release download: `shale-<version>-linux-x86_64.tar.gz` |
| macOS (Apple silicon, arm64) | built and tested on GitHub (`macos-latest`); for now a failure blocks no release | no download for now (see Download); build it from source |
| Windows 10 and 11 (x86_64) | built and tested on GitHub (`windows-latest`); for now a failure blocks no release | no download for now (see Download); build it from source |

What differs from Linux:

- **No console window**: `shale.exe` opens only its window. Started from a terminal it still prints there (`-h`, errors), and the console launcher `shale.com` next to it makes `cmd.exe` wait for it and pass its exit code on, so `shale export pdf …` in a console has the right `%ERRORLEVEL%`.
- **A window that cannot open** is not silent: Shale says why (no display, a missing Wayland, X11 or keyboard library, no usable graphics driver, any other error), what is missing and what to try, on the terminal and on the desktop (a notification, a dialog or a message box), and ends with exit code 1 (BUILD-079, BUILD-080).
- **Passwords** and tokens go to the macOS Keychain and the Windows Credential Manager (on Linux to
  the Secret Service through `secret-tool`). If the store cannot be used, or you cancel its unlock
  prompt, Shale says so: they are then kept in the settings file, which only you can read, or for this run only.
- **Signed and encrypted mail** needs GnuPG on your computer (`brew install gnupg` on macOS,
  [Gpg4win](https://www.gpg4win.org) on Windows); without it Shale says so and everything else works.
- **Programs from Homebrew** (macOS): an app started from Finder or the Dock gets only the system's folders on its `PATH`, so Shale adds `/opt/homebrew/bin`, `/opt/homebrew/sbin` and `/usr/local/bin` after them at start; `git-lfs`, `ffmpeg`, `gpg` and `pandoc` from Homebrew are found without starting Shale from a terminal.
- **Videos** in notes are played with `ffmpeg` and `ffprobe` on your computer (`brew install ffmpeg` on macOS,
  `winget install ffmpeg` on Windows, your package manager on Linux). Without them a video opens in your
  system's video player and Settings says so; everything else works.
- **Word files** (`.docx`) are imported as notes by `pandoc` on your computer, once you turn it on in Settings →
  Import (`brew install pandoc` on macOS, `winget install JohnMacFarlane.Pandoc` on Windows, your package
  manager on Linux). Without it a `.docx` is saved as an attachment and the Import dialog says so. The same pandoc exports a note as a Word file again (⋯ → Export to Word…), with the original as the template when the note came from Word.
- **CalDAV** and **git sync** need `curl` and `git` on the path (`curl` comes with macOS and Windows 10 and later).
  For git, Settings → Add-ons → Sync can install one with a button (Windows: MinGit and git-lfs from the official releases into
  Shale's data folder; macOS: Apple's command line tools; Linux: it shows your distribution's install command), after
  you agree and with the SHA-256 checked; the system's git is used when there is one.
- **Media files in git sync** (audio, video, PDFs and pictures, stored with Git LFS) need `git-lfs` as well
  (<https://git-lfs.com>; `apt install git-lfs`, `brew install git-lfs`; Git for Windows brings it; Settings → Add-ons → Sync can
  also download it into Shale's data folder). Without it Shale
  says so in the settings and everything else works; a vault that already stores media with LFS is not synced on a
  computer without git-lfs, so no media file lands in the history as a plain file. On another computer a media
  file arrives as a small pointer and is downloaded when you play or open it (or after every sync, if you switch
  that on in the git sync settings).
- **Drag and drop**: files dropped on the window are imported everywhere (pictures, PDFs, audio and
  video as files in the media folder, pasting a picture into the editor does the same); mail messages, links and
  text dragged out of Thunderbird need Wayland.
- **Time zones**: calendar events in a named zone (`Europe/Berlin`) use the system's zoneinfo
  files; Windows has none, so Shale brings its own time zone database there.

## Download

Released versions are on the [Releases page](https://github.com/rabalyn/shale/releases), each
with its notes from [CHANGELOG.md](CHANGELOG.md).

**For now only Linux x86_64 is released** ([ADR-0095](docs/decisions/0095-release-linux-x86-64-only.md)): new releases
have no downloads for macOS and Windows. Releases up to 0.8.2 have them. Shale installed on macOS or Windows says that a
new version is available and that the release has no file for it.

Download `shale-<version>-linux-x86_64.tar.gz`,
unpack it and run `./shale/shale`. (The user guide is built into the program, is in the archive as `shale/docs/userguide/`, and
alone as `shale-userguide-<version>.zip` and as a PDF, `shale-userguide-<version>.pdf`.) On Linux, `shale/install.sh` installs the program, the app menu entry and the icons (on Wayland the
taskbar needs the entry to show the icon), on any distribution:

```sh
cd shale
./install.sh                     # for you: ~/.local/bin and ~/.local/share
sudo ./install.sh --prefix /usr/local   # for all users: /usr/local/bin and /usr/local/share
./install.sh --uninstall         # removes what it installed (add the same --prefix); your vaults stay
```

On Arch Linux the same download is packaged as `shale-bin` (`packaging/aur/shale-bin/` has the PKGBUILD, BUILD-026): build it from that folder with `makepkg -si`, or once the owner has published it on the AUR, `yay -S shale-bin` or `paru -S shale-bin`.

It works from any folder, runs again to upgrade, warns when the program's folder is not on your `PATH`
and names libraries your system lacks (with the package names for Arch, Debian and Fedora). There is
no AppImage and no Flatpak: an AppImage needs FUSE 2 and brings no menu entry, and a Flatpak sandbox
would block your vault folders and the programs Shale starts (git, gpg, ffmpeg, curl, pandoc).

The macOS and Windows downloads of releases up to 0.8.2 are not notarised or signed with a developer certificate, so the system warns before the first start:

- **macOS** (Gatekeeper): `Shale.app` is signed ad hoc only, so macOS says it is from an unidentified developer. Right-click
  `Shale` in Applications and choose Open (once), or choose Open Anyway in System Settings, Privacy & Security after the first
  try, or run `xattr -dr com.apple.quarantine /Applications/Shale.app`. The ad-hoc signature changes with every build, so the
  Keychain may ask again for access to your saved passwords after each update (choose Always Allow).
- **Windows** (SmartScreen) shows "Windows protected your PC": choose More info, then Run anyway.

Releases are built by GitHub Actions
(`.github/workflows/build.yml`); between releases GitHub only tests Linux, macOS and Windows for each
check tag (`.github/workflows/main-check.yml`). To try an unreleased
version, build it from source (below).

Each download has a `.sha256` file next to it; to check the download, put both files in one folder and run
`sha256sum -c shale-<version>-linux-x86_64.tar.gz.sha256` (the same for `shale-userguide-<version>.zip`, `shale-userguide-<version>.pdf` and the two `shale-web-clipper-<version>-*.zip` packages of the browser extension).
For the macOS and Windows downloads of releases up to 0.8.2: on macOS use
`shasum -a 256 -c shale-<version>-macos-arm64.dmg.sha256`; on Windows run
`certutil -hashfile shale-<version>-windows-x86_64.zip SHA256` (or PowerShell `Get-FileHash`) and compare the hash with the
one in the `.sha256` file.
This catches a damaged download, not a compromised release page.

To check that a download was built by Shale's release workflow from its version tag, use the
[GitHub CLI](https://cli.github.com/) (each release is attested through Sigstore, without a key):

```sh
gh attestation verify shale-<version>-linux-x86_64.tar.gz --repo rabalyn/shale \
  --signer-workflow rabalyn/shale/.github/workflows/build.yml --source-ref refs/tags/v<version>
```

Add `--bundle shale-<version>-linux-x86_64.tar.gz.sigstore.json` to use the attestation file from
the release page instead of asking GitHub for it (one file attests every download of a release; use the same
command with another file name). This shows where and from what the file was
built; it does not show that a person checked the build.

### Making a release

Tags are made by two scripts ([ADR-0018](docs/decisions/0018-tag-only-ci.md)); both bump the
version in `Cargo.toml` and `Cargo.lock` ([semver](https://semver.org/): before 1.0, new features
raise the middle number, fixes the last one), land the bump with `scripts/land.sh`, tag the landed
commit and push the tag to the development server (remote `origin`), whose CI runs only for tags.
`--dry-run` shows the tag without changing anything. Without a changelog update (for a check tag:
nothing new in `CHANGELOG.md` or `docs/changelog-pending/` since the previous tag; for a release:
no entries at all) both stop with "the changelog needs an update first".

1. **Check tag**, when the work is done for now: `scripts/make-tag.sh minor` (or `patch`,
   `major`) makes `v0.4.0-rc.1`, and `scripts/make-tag.sh` the next `rc`. It merges the files in
   `docs/changelog-pending/` into `## [Unreleased]`. When the development server's CI passes,
   `main` is pushed to GitHub, which then tests Linux, macOS and Windows on it (`main-check.yml`, BUILD-039); the tag stays there.
2. **Release**: `scripts/make-release.sh` releases the version the check tags led to (`0.4.0`).
   It also turns `## [Unreleased]` in `CHANGELOG.md` and the files in `docs/changelog-pending/`
   into the section `## [0.4.0] - date`. When the development server's CI passes, `main` and the
   tag go to GitHub, which builds it and creates the release page with the AI notice
   (`.github/ai-notice.md`) and that section as its notes and the `.sha256` file.
   Before tagging, and again in both CI systems, `.github/check-release.sh` checks that the
   version is valid semver and greater than every other `v*` tag, that `Cargo.toml` and
   `Cargo.lock` agree, and, for a release, that the changelog section is not empty and mentions
   every issue closed (`Closes #N`) since the previous release; otherwise nothing is tagged or
   built.

Day-to-day development is on a self-hosted Forgejo, whose CI (`.forgejo/workflows/ci.yml`)
formats, lints, builds, tests and packages every tag and audits the dependencies daily
(`security.yml`); GitHub gets `main` with each green tag and tests Linux, macOS and Windows on it (`.github/workflows/main-check.yml`, which also keeps the Rust cache warm) and scans it with CodeQL (`.github/workflows/codeql.yml`, without tests and vendored code), and builds only the releases: it builds
and tests Linux, macOS and Windows again, and for now releases Linux x86_64 alone, without waiting for the others (`.github/workflows/build.yml` runs for release tags and by hand, never for a
push or a check tag).

## Development and issues

**Issues are here on GitHub** (<https://github.com/rabalyn/shale/issues>), and they are the one
list of open work: report a problem or ask for a feature there. Report a vulnerability privately
instead ([SECURITY.md](SECURITY.md)). Every advisory on a dependency that `cargo audit` finds becomes
an issue labelled `security` by itself (BUILD-021). Development and day-to-day CI happen on the
owner's self-hosted Forgejo, which is not public; `main` is pushed here after its checks passed
([ADR-0017](docs/decisions/0017-github-issues-forgejo-ci.md), FORGE rules in
[engineering.md](docs/spec/engineering.md)). The issue numbers before 2026-11-17 come from Forgejo
and were imported with their numbers, so `#N` in the history is the issue `#N` here. Changes land locally: `scripts/land.sh <branch>`
merges a branch into `main`, runs fmt, clippy and the tests, and pushes only when they pass
([ADR-0016](docs/decisions/0016-local-landing.md)). The Forgejo runner checks again for every tag
(`.forgejo/workflows/ci.yml`, [ADR-0018](docs/decisions/0018-tag-only-ci.md)); GitHub builds
release tags (BUILD-012), also on macOS and Windows (BUILD-017). How landings, builds, agents,
issues and releases are doing is exported for Prometheus and Grafana ([docs/dev-metrics.md](docs/dev-metrics.md)).
The lines of code per feature and featureset, with the share of tests and a chart per tag, are in [docs/loc-report.md](docs/loc-report.md), refreshed by every landing (DEV-045).
What occupies the Linux release binary, by crate group with a pie chart and a history per tag, is in [docs/size-report.md](docs/size-report.md), made by every tag (BUILD-045).

## Build and run

```sh
cargo build --release
./target/release/shale                    # opens the last vault, or the start screen
./target/release/shale --vault ~/Notes    # opens a folder as vault
```

The Matrix chat is the add-on `crates/shale-addon-matrix` (the helper `shale-source-matrix`, built with the rest of the workspace, which needs a C compiler); it is not installed by default, and there is no cargo feature for it. The Typst compiler is not part of Shale on Linux: the PDF export with Typst is made by the **Typst** add-on (`crates/shale-addon-typst`, the helper `shale-source-typst`, built with the rest of the workspace), which is not installed by default; Windows and macOS run it inside the program for now. The draw.io add-on (`crates/shale-addon-drawio`, the helper `shale-source-drawio`) reads `.drawio`, `.dio`, `.drawio.xml`, `.drawio.svg` and `.drawio.png` files (`.drawio`, `.dio` and `.drawio.xml` can be changed: move, resize, text, style, insert, connect, delete; the other two are view only); it is built with the rest of the workspace and is not installed by default, and Windows runs it inside the program for now.

You need a Rust toolchain (1.89 or newer; CI uses the version in `rust-toolchain.toml`). On Linux also
the usual desktop libraries (Wayland or X11, plus OpenGL/Vulkan drivers, and a C compiler for the
bundled SQLite) and the ALSA headers for sound (`libasound2-dev` on Debian and Ubuntu, `alsa-lib` on
Arch, `alsa-lib-devel` on Fedora). On macOS the Xcode command line tools (`xcode-select --install`) are enough. On Windows
install Rust with the MSVC toolchain (the Visual Studio Build Tools with "Desktop development with C++");
the same three commands work in PowerShell, with `.\target\release\shale.exe` as the program.

Other options:

- `--screenshot out.png` starts with a temporary copy of the user guide as demo vault, draws about 120 frames, saves a
  picture of the window and exits. Automated checks use it.
- `--view tasks|graph|unlinked|drawing|reading|calendar|mail|social|social-import|search|keybindings|keymap|keymap:<system>:<layer>|data-usage` (with `--screenshot`) chooses which
  view to capture; `mail` uses a made-up mail store (no server, no real mail), `social` and
  `social-import` made-up posts; `search` the vault with the made-up mail and posts indexed, for the search windows; `open:<file>` opens a file of the vault, `read-only:<file>.canvas`
  shows a canvas without the question, and `convert:<file>.canvas` converts it first.
- `--size 1360x840` (with `--screenshot`) sets the window size, and `--keys 'step|step|…'` scripts typing,
  keys and the mouse (`click:@Sync`, `rclick:347,21`, `drag:@Ideas>@Projects`, `waitfor:@Reply`; the
  steps are listed at the top of `src/script.rs`).
- Performance: a build with `--features bench` has `--bench`, which runs headless benchmarks of the
  real code paths (and a worst case with everything loaded at once) and writes JSON; see
  `docs/perf/README.md` for `scripts/bench.sh` (with flamegraphs), `scripts/bench-compare.sh` and the
  report `docs/perf/index.html`. Releases store their results in `docs/perf/results/`.
- An option Shale does not know, or one without its value, stops the start with an error and the
  usage line (exit code 2) instead of being skipped.
- The pictures of the user guide (`docs/userguide/z_media/screenshots/`) are made by
  `docs/screenshots/regen.sh` (all, or the names given) from `docs/screenshots/recipes.conf`; it runs each picture in a private X display
  (`xvfb-run`) and needs a built `shale` that is not older than the sources (`SHALE=…` to choose it).
- `shale --record clip.webm` runs a `--keys` script like `--screenshot` does, but records every frame
  as a short VP9 video (30 frames per second of app time, so the clip does not depend on the speed of the
  machine); it needs `ffmpeg` and says so when it is missing. The clips of the user guide
  (`docs/userguide/z_media/clips/`) are made by `docs/screenshots/regen-clips.sh` (all, or the names given)
  from `docs/screenshots/clips.conf`. For a recording a viewer can follow, the script also has `type:` (a
  character at a time), `pace:step=N`, `pace:type=N` and `pace:glide=N` (frames between steps, characters and
  the glide of a pointer), `say:` (a caption) and `pointer:on` (a drawn pointer that glides to its targets);
  `--record-limit <seconds>` (up to 1800) lifts the one-minute limit. `scripts/guide-video.sh` records the
  recipes of `docs/screenshots/videos.conf` as review takes outside the repository (`~/Videos/shale-review/`,
  with the event log and a manifest), and `scripts/promote-video.sh` takes a good one into the guide's clips. A recipe may
  also ask for the fence of the UI tests (`fence`, `stacks`, `config`, `secrets`, `addons`: a container that reaches only
  the test stacks, seeded settings and test credentials, and the add-ons it names), described in the header of `videos.conf`.

## Keyboard

Ctrl is Cmd on macOS. No default key is one that the system reserves (the app menu's Cmd+H, Cmd+Tab, AltGr on Windows, the workspace keys of the Linux desktops), so macOS has other keys for some actions, named in the rows below; a key you set yourself is never refused for that reason. The keys below are the defaults of the shortcuts that can be changed in **Settings → Keybindings** (Change replaces the keys of an action, Add gives it one more, Clear leaves it without a key)
(everywhere, file list, search results, mail view, note view, the editor (text box has the keyboard), vim normal mode, the chat's input box (text box has the keyboard); a key that another action uses asks whether to overwrite it: Yes takes it from that action, No changes nothing; the exceptions are Ctrl+6, which is the alternate view in vim normal mode and the sixth pane everywhere else, Ctrl+B and Ctrl+F, which are the page keys in vim normal mode and the sidebar and the find bar everywhere else, and Ctrl+H if you give it to "keyboard one place to the left" (it stays Find and replace in the editor); the Keybindings tab says so under both rows).
Text editing keys and vim keys are fixed.
The user guide's [glossary](docs/userguide/Glossary.md) lists every feature from A to Z with its keys and the Keybindings section they are in.

| Keys | Action |
|---|---|
| Ctrl+N | New note |
| Ctrl+P / Ctrl+O | Quick switcher (find or create a note) |
| Ctrl+Shift+O | Go to a heading of the open note: a list window of its headings, found by typing a few letters; Enter jumps to the heading and closes the window, Esc closes it (nothing happens with no note open) |
| Ctrl+Shift+T | Reopen the last closed tab of the focused pane, at its place and with its view (up to 20 closed tabs are kept in memory, none after a restart; nothing to reopen: nothing happens) |
| Ctrl+E | Switch between editing and reading view |
| Ctrl+Shift+N | The capture menu: one key inserts a drop-in template or captures |
| Ctrl+Shift+H | Notifications: open the list of the bell with the keyboard in it, or close it |
| Ctrl+Shift+X / Ctrl+Shift+R / Ctrl+Shift+A | Notifications: the next unread one (cycles) / dismiss all / do not disturb on or off |
| Ctrl+Shift+F | Search notes, mail and posts |
| Ctrl+0, Ctrl+1, Ctrl+2, Ctrl+3, Ctrl+4, Ctrl+5, Ctrl+6, Ctrl+7, Ctrl+8, Ctrl+9 | The keyboard into the left sidebar (Ctrl+0, the file list) or into the Nth pane in screen order (a number without a pane does nothing); F6 / Shift+F6 cycle through the panes. In vim normal mode (and in every main view) Space w h / Space w l move it one place left / right through the panes and the sidebar, Space w j / Space w k focus the next / previous pane. The two actions "Keyboard one place to the left / right" are still definable and have no default key (Ctrl+H is Find and replace in the editor, Ctrl+L is free) |
| Ctrl+PageUp / Ctrl+PageDown | Previous / next tab of the focused pane in the order of the tab bar (from the last tab on to the first), wherever the keyboard is (macOS: Cmd+Opt+← / Cmd+Opt+→; Ctrl+Tab is the alternate view, below) |
| Ctrl+\ | Split right: open this tab in a new pane to the right (panes sit side by side, each with its own tabs) |
| F6 / Shift+F6 | Focus the next / previous pane |
| Ctrl+Shift+W | Close the pane with all its tabs (macOS: Cmd+Shift+W) |
| Ctrl+Shift+M | Mail view (its keys are listed below) |
| Ctrl+Shift+E | File list with the keyboard in it: j / k (or ↓ / ↑) next / previous file, Shift+J / Shift+K next / previous folder, l (or →) into the folder (opens it, or steps into it when it is open) and h (or ←) out of it (closes it, or goes to its parent), Space opens or closes a folder, Enter opens, Shift+I inserts a link to the file into the open note, Esc back |
| ↓ or Enter in the search box | Browse the results (notes, mail and posts): j / k (or ↓ / ↑) next / previous hit, Shift+J / Shift+K first hit of the next / previous file or group, Enter opens the hit, Esc back to the box |
| Ctrl+J / Ctrl+K in the search box | Choose the next / previous hit one by one, as in the pickers, while the box keeps the keyboard (typing goes on); Enter opens the chosen hit. Inside the list Shift+J / Shift+K go from file to file (Ctrl+J / Ctrl+K do it too) |
| Tab / Shift+Tab | In the search over everything (the sidebar search, in its box and while you browse the results, and the picker of Space f g): list only the next / previous source (Notes, Mail, Posts), then the default sources again. Not while the query starts with a prefix (`f:`, `m:`, `s:`). Both can be changed in Settings → Keybindings ("Search results", "List windows") |
| Ctrl+Shift+G | In the search over everything (the sidebar search box and the picker of Space f g): show or hide the filter form (the ⚙ button) and put the keyboard in it. Can be changed in Settings → Keybindings ("Search results", "List windows") |
| Ctrl+S | Save now (notes also save automatically) |
| Ctrl+W | Close tab |
| Drag a tab | Reorder tabs; a marker shows where it lands |
| Right-click a tab | Pin tab / Unpin tab (pinned tabs sit at the left with a pin and keep their place between starts); Open in split right (by keyboard: the menu key, or the actions Pin or unpin tab and Move tab left / right) |
| Alt+← / Alt+→ | Back / forward (macOS: Cmd+[ / Cmd+], because Option+← / → move by word in text) |
| Alt+B, Alt+I, Alt+S, Alt+H, Alt+C, Alt+Y, Alt+F, Alt+Shift+Y, Alt+Shift+F, Alt+E, Alt+U, Alt+O, Alt+T, Alt+Q, Alt+K, Alt+R, Alt+J, Alt+A, Alt+L, Alt+W, Alt+M, Alt+Shift+M, Alt+X | The buttons of the formatting toolbar of a note, each doing what a click on it does (the keyboard stays in the text and nothing is typed): Bold, Italic, Strikethrough, Highlight, Inline code, Highlight colour and Font colour (apply the current colour: the main part of the split button; Alt+Shift+Y and Alt+Shift+F open the palette, the ▾ part, where the digits 1 to 8 pick a swatch and 0 picks none, shown as ⇧Y and ⇧F while Alt is held), Heading level (opens its menu), Bullet list, Numbered list, Task, Quote, Code block, Horizontal rule, Table, Link to a note, Web link, Embed, Image carousel, Clear formatting. A key whose button is not there (reading view) or is greyed out (in a table cell) does nothing |
| Alt+Shift+I | Insert menu (note view): the list of the toolbar's **Insert** button with the keyboard in it, also while the toolbar is hidden. Arrows or Ctrl+J / Ctrl+K move, Enter inserts, → opens the callouts and templates, ← goes back, typing narrows, Esc closes and leaves the note as it was |
| Alt+Shift+K (no default key on macOS) | Link menu (note view, `note.link_menu`): the list of the toolbar's **Link** button with the keyboard in it, used like the Insert list |
| Alt+Shift+T, Alt+Shift+P, Alt+Shift+C (no default keys on macOS) | The **Insert**, **Part** and **Captions** menus of the thesis bar (`note.thesis_insert`, `note.thesis_part`, `note.thesis_captions`) as a list with the keyboard in it, used like the Insert list; while the bar is not shown the list opens at the cursor. Part opens only where a part can be set, none of them in a table cell |
| Alt+Shift+B, Alt+Shift+R, Alt+Shift+N, Alt+Shift+E (no default keys on macOS) | The other buttons of the thesis bar while it is shown: Insert citation (`note.cite`), Insert reference (`note.reference`), Label (`note.label`) and Formula… (`note.formula`, opens the formula builder) |
| (no key) | Show or hide the thesis bar for this tab: `note.thesis_bar`, a definable action of the scope Note view with no default key |
| Alt+Shift+L | Switch link and download for this pick (`note.link_download`, definable in Settings → Keybindings): in the list of Paperless documents and in the `[!` file picker of a note, a pick does the other one of the two |
| Alt+Shift+S | Next size of the picture that is downloaded (`note.link_size`, definable in Settings → Keybindings): for this pick in the list of a link source |
| Alt+Shift+G | Keep or remove the location of the picture that is downloaded (`note.link_location`, definable in Settings → Keybindings): for this pick in the list of a link source |
| Ctrl+Shift+[ / Ctrl+Shift+] | Fold / unfold the block at the cursor (a heading section, quote, list item or list; again on a folded line folds the block around it); the cursor then goes to the block's first line. A keyboard sends the curly brackets for them, so Ctrl+Shift+{ and Ctrl+Shift+} are the same keys; where the brackets need AltGr (German, French, Spanish, Italian, Nordic layouts) the defaults are Ctrl+F8 and Ctrl+F11. In vim normal mode: `z c` folds, `z o` unfolds |
| Ctrl+K Ctrl+0 / Ctrl+K Ctrl+J | Fold all / unfold all blocks of the note (also in the reading view); a sequence of two chords, as in VS Code. In vim normal mode: `z Shift+M` folds all, `z Shift+R` unfolds all |
| Ctrl+Shift+C | Copy the code of the code block at the cursor (no fences, no newline at the end) |
| Ctrl+Alt+V (macOS: Cmd+Opt+V; Windows: no key, bind one in Settings → Keybindings) | Paste as Markdown: the web page on the clipboard goes in at the cursor as Markdown (Ctrl+Shift+V stays a plain paste) |
| Ctrl+F, F3 / Shift+F3 | Find in the open note: opens the find bar between the toolbar and the text (macOS: Cmd+F, and Cmd+G / Cmd+Shift+G because F3 is Mission Control); Enter or F3 goes to the next match, Shift+Enter or Shift+F3 to the previous one, Esc closes the bar and leaves the cursor on the match |
| Ctrl+H (macOS: Cmd+Opt+F) | Find and replace in the open note, only while the text box has the keyboard (the scope Editor): opens the find bar with a second row, the field Replace and the buttons Replace and Replace all. **Replace** (or Enter in the field) replaces the current match and goes to the next one; **Replace all** (Ctrl+Enter) replaces every match in one undo step, inside the selected lines when In selection (the `[ ]` button) is on. With Regular expression on, `$1`, `${name}`, `$&`, `$$`, `\n` and `\t` work in the replacement. Elsewhere (file list, reading view, a note that cannot be changed) Ctrl+H keeps putting the keyboard one place to the left |
| Ctrl+B, Ctrl+I, Ctrl+E, Ctrl+K | The formatting bar of the chat's input box, only while that box has the keyboard (the scope Chat input box): Bold `**x**`, Italic `*x*`, Code `` `x` `` and Link `[text](https://)`; they write Markdown only, and Ctrl+E is the code button there and not the reading view |
| Alt+V, Alt+P, Alt+D, Alt+N | The buttons of the view header and tab bar of a note: edit / reading view, Markdown preview, the ⋯ menu (opens it), New tab |
| Alt+1, Alt+2, Alt+3, Alt+4, Alt+5, Alt+6, Alt+7, Alt+8, Alt+9, Alt+0 | The ribbon items by position: the first ten icons of the ribbon, as shown (also after you reordered or removed some) |
| Page Down / Page Up | The editor: the cursor goes one page (the visible height less a line) down / up in the same column and the view scrolls with it; Shift extends the selection. A folded section is passed over and stays folded. In vim normal mode also Ctrl+F / Ctrl+B (whole page) and Ctrl+D / Ctrl+U (half a page), definable keymap actions that on Ctrl+B and Ctrl+F take the place of the sidebar and find keys there |
| Ctrl+B or Alt+, / Alt+. | Show or hide the left sidebar (macOS: Cmd+B only) / the right sidebar |
| Hold Alt | A small badge with its key appears at the corner of each button that has an Alt key, in every view: these, the buttons of the open mail, and Back and Forward above a note (`←`, `→`). It follows a key you changed. On macOS, where Option+letter types characters, these actions, and the Alt keys of the open mail, have no key until you give them one in Settings → Keybindings (scope Note view, Mail view and Everywhere) |
| Ctrl+Tab (macOS: Cmd+Opt+6) | Alternate view, in every view (also mail and drawings, where Space is taken): swap with the view this tab showed just before; again: back. In vim normal mode Ctrl+6 does the same (vim's Ctrl+^); it is the key of pane 6 everywhere else |
| Space Tab | Vim-style editing, normal mode (not in the mail view, where Ctrl+Tab does it): back to the view this tab showed just before (note, calendar, Feeds, …); again: forward to this one |
| Space … | A started key sequence (e.g. `Space f`) shows in the status bar and is dropped after 1.5 s without a key |
| Space f f | In every main view (editor in normal mode, reading view, mail, calendar, Feeds, tasks, graph; not while a text field has the keyboard or a dialog is open; scope "Main views" in Settings → Keybindings): find a file by name (↓ / ↑ or Ctrl+J / Ctrl+K select, Enter opens it in this tab, Esc closes) |
| Space f g | In every main view (as Space f f): search the text of notes, mail and posts (`*` and `?` are wildcards; `AND` `OR` `NOT`, parentheses, `#tag`, `status:doing`, `path:`, `due:`, `links:[[X]]`, `blocked` select notes; `f:` `m:` `s:` at the start look in notes, mail or posts only; results grouped with counts; ↓ / ↑ or Ctrl+J / Ctrl+K select, Enter opens the hit where it belongs, Esc closes) |
| Space Space | Check or uncheck the task: in the editor (vim normal mode) the task on the cursor's line; in the reading view and the task list the task row under the pointer; a line without a task changes nothing and says so. Not in insert mode or a text field. Definable (Settings → Keybindings, Main views) |
| Space b | In every main view (as Space f f): show the boards, the Kanban view of Boards (a main-area tab with a strip of every note that has `type: board`). Definable (Settings → Keybindings, Main views) |
| Shift+L / Shift+H (also Alt+Shift+→ / Alt+Shift+←) | In the board view, with a card selected: move the card to the next / previous lane, like a drop below the pinned cards of that lane; the card stays selected. Definable (Settings → Keybindings, Boards: `board.card_next_lane`, `board.card_prev_lane`) |
| ↑ / ↓, Home / End, PageUp / PageDown | In the shared lists (the tab or the panel of an add-on such as KitchenOwl has the keyboard): move (`j` / `k` too with Vim-style editing), first / last, a page. ← / → fold and unfold, Ctrl+↑ / Ctrl+↓ previous / next section, Enter open, / filter, Tab / Shift+Tab next / previous pane, Esc back, F5 refresh, o the web page, Shift+A the account, l choose a list, Space tick off or put back, E the amount, A add, Ctrl+Z take back, W waiting changes. Definable (Settings → Keybindings, Shared lists: `shared_lists.*`). *Show the shared lists* (`global.shared_lists`) has no default key |
| ↓ or Ctrl+J, ↑ or Ctrl+K, Enter, Esc | In a picker window (Space f f, Space f g), the quick switcher (Ctrl+P) and the font list: next line, previous line, open, close. The hint between the search field and the list shows the keys as they are bound now; all four can be changed in Settings → Keybindings ("List windows") |
| Alt+Enter | Follow the link under the cursor, as a click on it does, while the text of an editable note has the keyboard (the scope Editor). Definable (**Follow the link under the cursor**) |
| Shift+K | Vim-style editing, normal mode: preview the link under the cursor (a note as in the reading view, a web page's title and text; press it again to move the keyboard into the preview: j / k or ↓ / ↑ scroll, Enter opens the link like `gt`, Ctrl+Enter opens it in a new pane on the right, Shift+arrows resize the preview, Alt+arrows move it, Esc closes). Definable, e.g. as Space P |
| Ctrl++ / Ctrl+= / Ctrl+Shift++, Ctrl+− | Interface size: the whole window larger or smaller (also Ctrl and the mouse wheel; kept after a restart). Definable (Everywhere) |
| Ctrl+, | Settings |
| Ctrl+Shift+D | Data usage: what Shale keeps on disk, and its caches |
| Ctrl+Shift+Y | Keymap: the keyboard drawn with every shortcut, by system and layer of modifiers (a main-area tab, also the keyboard icon of the ribbon; the same keyboard is in Settings → Keybindings → Keyboard). Change on a key goes to its row. Definable (macOS: Cmd+Shift+Y) |
| Ctrl+Shift+PageUp / Ctrl+Shift+PageDown | Previous / next message of the thread of the note (the mails with the same thread-id, by date; nothing happens at the ends, without a thread or in a dialog) |
| (no key) | Thread overview (`global.thread_overview`, definable in Settings → Keybindings; the command palette lists it): opens the Thread view in the right sidebar and gives it the keyboard (↑ ↓ move, Enter jumps, Esc returns to the note) |
| (no key) | Preview the link at the cursor (`global.preview_link`, definable in Settings → Keybindings; the command palette lists it): the preview of Shift+K, with or without the vim-style keys, for a note, a web page or the card of an add-on |
| Ctrl+Shift+P | Command palette: a box with a list of commands, found by typing a few letters of the name or of its group (every Global action with its key, and the commands features add); ↓ ↑ or Ctrl+J / Ctrl+K a line, Ctrl+Shift+J / Ctrl+Shift+K a group, Enter runs, Esc closes; the ones you used last come first. A command that needs an answer asks it in the same box (Esc cancels it). Definable (Everywhere) |
| Ctrl+Alt+P / Ctrl+Shift+S | Focus timer: start the chosen preset, pause or go on / skip the phase that is on (Esc skips a break while the overlay is up) Ctrl+Alt+P has no default key on Windows (Ctrl+Alt plus a character is AltGr there): start the timer from the command palette or give it a key in Settings → Keybindings. |
| F1 | Open the user guide (built into Shale, unpacked into its data folder and opened as a vault) |
| Click on a link | Open it (or create it if it's red) |
| Ctrl+click on a link | Put the cursor in it so you can edit it (you can swap this in Settings) |
| Middle-click on a link | Open it in a new tab |

### Mail view keys

In the mail view (Ctrl+Shift+M) one of the three panes (folders, message list, message) has the
keyboard; it has an accent-coloured frame. **h / l** move it out of / into the pane, one pane left / right (the folders, the list, the open message; the keys
"keyboard one place to the left / right", which have no default key now, go on from the folder pane into the left sidebar, and Ctrl+0 puts it there). In a window
too narrow for the three panes they scroll sideways, and the pane with the keyboard is brought into
view. Letters work only while no text field has the keyboard. Every key can be changed in Settings → Keybindings
(scope Mail view); Enter and Esc are fixed.

| Keys | Action |
|---|---|
| j / ↓, k / ↑ | Next / previous: folder in the folder pane, message in the list, scroll in the message pane |
| Enter | Folder pane: go to the list; list: open the message (Drafts: open the draft; Outbox: show the mail) |
| Shift+J / Shift+K (also Ctrl+J / Ctrl+K) | Next / previous folder, from any pane |
| h / l | Out of / into the pane: the keyboard one pane to the left / right (folders, list, open message) |
| x | Mark the message for a selection (list); Space is the leader of Space f f / Space f g in the mail view too |
| / | Search mail (Esc leaves the field, ↓ or Enter go into the results) |
| t | Search all folders or only this one |
| i | Import to vault |
| u | Mark read or unread |
| s or f | Set or clear the flag |
| d or Delete | Delete (Trash: asks first); in Drafts and Outbox discard the draft or the record |
| Shift+D | Delete the local copy of a mail that was deleted on the server (the dimmed ones; asks first; the server and imported notes are not touched) |
| m | Move to a folder |
| c | Write a new mail |
| r, Shift+R, Shift+F | Reply, reply all, forward |
| Alt+I, Alt+C, Alt+R, Alt+A, Alt+F, Alt+U, Alt+G, Alt+M, Alt+D | The buttons of the open mail: Import to vault, Close, Reply, Reply all, Forward, Mark read / unread, Flag, Move…, Delete (each button shows its key on a small badge while Alt is held; not on macOS, where Option+letter types characters: bind them in Settings → Keybindings) |
| Ctrl+R | Sync, or cancel the sync |
| a | Account settings |
| Shift+L | Load the open message (or the list of a folder that is not synced) from the server |
| ] | Select the next attachment (marked with ▸) |
| o, Shift+O | Open the selected attachment, save it to the vault |
| z | Take back a mail waiting in the outbox |
| e | Edit: open the draft, or take a mail of the outbox that was not sent back into the editor |
| Shift+S | Retry a mail of the outbox that was not sent (or send it again when it may have been sent) |
| Menu, Shift+F10 | Open the menu of the focused or selected row (↓ / ↑, in mail also j / k; Enter, Esc) |
| Shift+U | Show or hide the sent mails that are only on this computer (j / k, Enter = Upload again, d = Dismiss, Esc) |
| Esc | Step back: close the message, clear the search, clear the marks, dismiss a message |

With **Vim-style editing** turned on in Settings, a note you go to is in normal mode:
h j k l, w b, W B, 0 $, gg G move; `:12` goes to line 12 (counted after the properties); `/text` searches, n / N go to the next /
previous hit; i a I A o O start typing and Esc stops; x deletes a character; `dd` deletes the line;
v / V select (the motions extend the selection), then d cuts and y copies to the clipboard; p pastes it;
`u` undoes and Ctrl+R redoes (an insert session is one step, per note; the history is kept in the vault for 30 days); `gt` follows the link under the cursor like a click; **Shift+K** shows a preview of it (the note, or the title and text of a web page loaded in the background; Shift+K again moves the keyboard into it, Enter opens the link, Ctrl+Enter opens it in a new pane on the right, Esc closes it). The
status bar shows the mode. **Space Tab** goes back to the view this tab showed just before
(a note, the calendar, Feeds, …) and again to come back; **Space f f** finds a file by name and **Space f g** searches notes, mail and posts (these two work in every view, also without vim-style editing).

In a drawing: V/1 select, H hand, R/2 rectangle, D/3 diamond, O/4 ellipse, A/5 arrow, L/6 line,
P/7 pen, T/8 text, E/0 eraser. Ctrl+Z/Ctrl+Shift+Z undo/redo, Ctrl+D duplicate, Delete removes.
The mouse wheel pans and Ctrl+wheel zooms. Hold Space and drag to pan.

## Tests

```sh
cargo test
```

`scripts/land.sh` runs the tests with [cargo-nextest](https://nexte.st) (faster than `cargo test`),
which it needs: `cargo install cargo-nextest --locked`. Without it a landing stops at the start and says so.
Its checks all run even after one failed, so a failed run reports every failed step, test and podman suite
at once (FORGE-024). `scripts/land.sh --check-only <branch>` is that check without landing (it merges
like a landing but never pushes), it writes the failed tests to `<git dir>/land/failed-tests.txt`, and
`scripts/land.sh --rerun-failed <branch>` runs only those tests and the podman suites that failed.
Only the main orchestrator session runs `scripts/land.sh`; other sessions check their own work with fmt, clippy and targeted tests
and report `ready: <branch> at <sha>` to it (FORGE-033).

The tests also run against a real vault if there is one: put notes, drawings and files into
`notes/` next to `Cargo.toml` (it is not committed), or point `SHALE_TEST_VAULT` at a folder.
Each test works on a copy, so the vault itself is never changed. Without such a folder those
tests pass with a note. On macOS and Linux the test of `scripts/report-advisories.sh` (BUILD-021) needs
`sh`, `curl` and `jq` on the path and fails with a message that says so when one is missing.

Debug setting of the TeX tests: `SHALE_TEX_FAILED_LOGS=<folder>` makes a failed LaTeX compile (Shale's own, and the
demos of `tex_env`) copy its full `.log` into that folder before its work folder is removed. `scripts/land.sh` sets it
(`target/tex-failed-logs`) and lists the kept logs (see `tests/tex-env/README.md`).

CI also measures line coverage (`cargo llvm-cov`; gaps and the ratchet in
[docs/coverage.md](docs/coverage.md)) and runs the real-server CalDAV and mail suites in podman
(`cargo test -- --ignored addon_caldav::env_tests` / `mail_env` / `zammad::env_tests` / `xwiki_env` / `dms::env_tests` / `forge_env` / `forge_gitlab_env`, see [tests/caldav-env](tests/caldav-env/README.md), [tests/forge-env](tests/forge-env/README.md), [tests/zammad-env](tests/zammad-env/README.md), [tests/xwiki-env](tests/xwiki-env/README.md) and [tests/paperless-env](tests/paperless-env/README.md)).

The macOS and Windows code can be checked on Linux before pushing (DEV-015):

```sh
sh scripts/cross-check.sh          # clippy for Windows and macOS
sh scripts/cross-check.sh --wine   # also the Windows tests under Wine (about 5 minutes)
```

It needs the Rust targets `x86_64-pc-windows-gnu` and `aarch64-apple-darwin`, `mingw-w64-gcc`
for Windows, `zig` for macOS and `wine` for `--wine`, and it says which one is missing. Tests
that fail only under Wine are listed with their reason in `scripts/wine-known-failures.txt`
and skipped. GitHub's macOS and Windows jobs stay the real check: they build with the
platform's own toolchain, run real Windows and run the macOS tests.

See [docs/IMPLEMENTATION.md](docs/IMPLEMENTATION.md) for what is done, what is tested and what is
still missing. What Shale guarantees is in the specs ([docs/spec/](docs/spec/README.md)), and
why it is built that way is in the decision records ([docs/decisions/](docs/decisions/README.md)).

## Contributing

Reports, ideas and changes are welcome. How to report a bug, how changes are made and how a pull
request reaches `main` is in [CONTRIBUTING.md](CONTRIBUTING.md); the rules for how we treat each
other are in [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## Licence

Shale is free software under the GNU General Public License, version 3 or (at your option) any later
version (see `LICENSE`). Copyright (C) 2026 The Shale contributors. Releases up to
v0.6.7 were published under the MIT licence.

The device shapes for Extron products are an independent work, not made or endorsed by Extron; product names are trademarks of their
owners ([NOTICE](crates/shale-addon-drawio/shapes/extron/NOTICE)).
