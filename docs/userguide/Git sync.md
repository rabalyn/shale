---
features:
  - "Git sync"
created: 2026-11-16T18:29:35+01:00
---
Keep a vault on several computers with git. Back to [[Start here]]. The easy way in is [[Turn on sync]]; this note is what runs behind it. A vault in a folder that Dropbox, Nextcloud or OneDrive syncs: [[Vaults in cloud and network folders]].

- Needs `git` (see "Installing git" below if you have none). In Settings → Add-ons → Sync press **Turn on sync…** ([[Turn on sync]]),
  or open **Advanced**, enter the URL of a git repository (`https://…`, `ssh://…`, `git@host:notes.git` or a folder path)
  and press **Connect** (a folder path may have spaces, like `…/Dropbox/My notes.git`; an address may not), or run `git init` in the vault folder yourself. An address with a password in it, and plain `http://`
  or `git://` (except on this computer), are refused: use the wizard's token, a credential helper or an SSH key.
  A token made through the wizard is kept in your system's keyring and given to git by Shale; it is never in a file.
- **A folder that already is a git repository.** When you open or add a folder that has its own `.git`, Shale asks
  whether to use git sync with it. The question says that auto sync will be turned on and that files not committed yet
  are committed automatically (and pushed when there is a remote). The question also shows where the repository
  sends your notes (its `origin`) and lists the settings and hooks in it that start programs or talk to other
  servers: **only use a repository you made yourself or know**, for instance not one that came in a zip file or from
  someone else's shared folder. **Use git sync** trusts it and keeps auto sync on; **Don't sync** turns
  "Sync this vault automatically" off for that vault and runs no git in that repository at all (the versions of your
  notes are then kept outside the vault, as for a vault without `.git`). Settings → Add-ons → Sync has **Review and use it…**
  to decide again. Nothing is synced until you answer; Esc leaves the question for later and Shale asks again the
  next time you open the vault. A `.git` that Shale made itself, and a repository in a parent folder (which Shale
  does not use), are not asked about. Shale remembers the answer on this computer for that very `.git`: a copy of
  the vault, or a `.git` that was replaced, asks again, and so does a vault you accepted with an older version of
  Shale. Whatever you answer, Shale runs none of the repository's hooks and no file system monitor or signing
  program that it names; the repository's own `ssh` command, credential helper and filters still apply once you
  trust it.
- Shale then syncs on its own: when the vault opens, every few minutes (default 5; the setting
  is `sync.interval_minutes`) and on **Sync now**. "Sync this vault automatically" switches it
  off (`sync.enabled`). Those settings are in the vault's `.shale/settings.json`, so they travel
  with it ([[Vault settings]]). While a sync runs, **Sync now** is off, a spinner says "Syncing with git…" and the
  indicator at the top right of the editor lists it ([[Background work]]); a sync has no Cancel, because stopping it half way would
  leave the repository between two states.
- A sync commits every change (the `.shale/` files too, so settings and open tabs follow you),
  fetches, merges and pushes. Commit messages read `Sync from <computer>: 3 file(s)`, with an
  optional prefix and suffix, and end with the lines `Shale-Reason:` and `Shale-Device:` (the computer's name).
  Without a remote, Shale only keeps a local history.
- What comes from the server is checked before it gets into your vault: the git that talks to the server works in a
  temporary folder of its own, on Linux, macOS and Windows alike. The first download of a big vault therefore needs its
  size on the disk twice for a while. When two syncs of a vault meet, one says that the branches moved meanwhile: sync again.
- Shale uses your system's proxy for a sync, not the one in git's configuration (`http.proxy`, `core.gitProxy`). The
  other settings that git needs for a server count (`http.*`, `insteadOf`, an `includeIf` for the vault's folder).
- A vault that borrows its git data from another repository (a clone made with `--shared` or `--reference`) is not synced.
  Run `git repack -a -d` in the vault and then delete `.git/objects/info/alternates`; the vault has its own copy after that.
- Besides the sync's commits, Shale makes a small commit of a note when you save it, stop typing or close it,
  so that you can go back to an earlier version ([[File history]]). The sync pushes them as they are, and
  a vault without a git repository gets the same history on this computer, outside the vault. When you
  connect a server to such a vault, that history moves into the vault's `.git` and the first sync sends it to
  the server (a server that has notes already is merged with them).
- Only the files of the vault are synced. A picture, PDF, sound or video that a note links from
  outside the vault ([[Sounds and videos]]) stays where it is: it is not committed or uploaded, and
  another computer shows "Not found" or "Library … is not set up" until it has the file or the library
  folder. Settings → Add-ons → Sync says how many files the vault links from outside.
- Links are not followed. When another computer or a git client puts a symbolic link into the
  repository (a folder `z_media` that points to `/somewhere/else`, say), Shale checks it out as a plain
  file holding the link's target, and Shale never writes a file through a link of the vault: saving a note,
  a conflict copy or a pasted picture there fails with a message instead of changing a file outside the
  vault. Keep real folders, not links, in a synced vault.

# While the files are in use

Only one thing at a time writes the files of a vault: a sync, a save, an import or a command. When you do something that
writes while the files are in use, Shale does not wait with the window standing still and does not write beside the
others. What you typed or chose stays:

- **An open note or drawing** keeps your changes and is saved as soon as the files are free. Closing a card's peek does
  the same. If the sync changed the file meanwhile, your text is kept as a conflict copy.
- **A new note, folder or person, a copy of a shared drawing, "Keep this copy", a canvas conversion, a template, the
  examples, a TeX document, a formula or an export into the vault** is not made, and a message says so. Do it again in a
  moment. Dialogs stay open with what you typed where they can. A new note from the command palette or a template is
  held in the dialog **The note is not made yet**; press **Create** there when the files are free.
- **A paste or a picked file** copies nothing and leaves the note as it was; paste again. Plain text is always pasted.
- **A mail attachment** is not saved and the mail stays open. A **Paperless** document that has arrived is kept and saved
  as soon as the files are free.
- **An import** keeps the dialog open with your choices. **Saved web pages** wait and are imported later.
- **A red link** that Shale would fix when you open a note is left for a later opening.
- **Closing a vault and removing its `.shale/` or `.trash/` folder** removes nothing and keeps the vault in the list; do it
  again in a moment.
- **Setting the remote of the sync** does not connect, and the typed address stays.
- **Publishing** says that the files are busy and starts nothing; publish again in a moment.
- **A push of a sink or `shale export`** says that it waits for the files and goes on when they are free; **Cancel** ends
  the wait. Closing Shale ends a push that is waiting.
- **A damaged settings or state file** stays where it is, and is kept as a `.broken-` copy before anything is written in
  its place.

# Installing git

Settings → Add-ons → Sync starts with what it found: the git and the git-lfs of your computer (through `PATH`),
Shale's own git if you installed one, and which of them is in use.

![[settings-sync.webp]]

- **Windows.** Without git, **Download and install git** downloads MinGit (the official portable
  Git for Windows, about 40 MB) and git-lfs (about 6 MB) from their GitHub releases into
  `shale\git` in your data folder, about 110 MB on disk. No administrator rights are needed and
  nothing else on the computer changes. The page shows the sizes and the folder first; nothing is
  downloaded before you press the button. Shale checks every file against the SHA-256 it has
  pinned, builds the folder aside as `git.partial`, runs `git --version` from it, and only then
  renames it to `git`. **Cancel** or a failure leaves nothing behind.
- **macOS.** Apple ships git only with its command line tools. The button **Install git (Apple's
  command line tools)** opens Apple's installer (a system dialog, 1 to 2 GB); press **Check
  again** when it is done. git-lfs, if missing, is downloaded by Shale (about 6 MB).
- **Linux.** Install git with your package manager; the page shows the command for your
  distribution (for example `sudo apt install git git-lfs`) with a **Copy command** button, and
  Shale never runs `sudo`. When git is there and git-lfs is not, **Download and install git-lfs**
  puts it into `~/.local/share/shale/git` (about 6 MB).
- **Which git runs.** **Automatic** uses the git of your computer when there is one (its
  git-lfs first, Shale's as the fallback) and Shale's own git otherwise. **The git of this
  computer** and **The git that Shale installs** pin the choice (`git.choice` in the settings file,
  [[Settings reference]]).
- **Updates.** Shale never asks the network for a newer git unless you turn it on: **Look for a new
  version and tell me** (or **…and install it**) looks 30 seconds after Shale starts and then
  every week at the releases of git-for-windows and git-lfs, and checks the download against the
  SHA-256 GitHub lists. **Look for a new version** checks once, now. **Update** replaces Shale's git
  only when the new one runs; the old one stays until then. `SHALE_UPDATES=off` switches every
  check off. Shale's own git is not updated by your system's package manager.
- **Remove…** asks first and deletes the folder `shale/git` and nothing else.
- Passwords are git's business unless you used the wizard: then Shale gives git the token from the keyring (see
  [[Turn on sync]]); otherwise a credential helper or an SSH key. Shale's git is run the same way as any other git (no shell, no prompts).
  A key with a passphrase works when your ssh-agent holds it; Shale never asks for or keeps a passphrase, and an agent's own confirmation question stays visible. A new SSH server is asked about first: the wizard shows its fingerprints and connects only after you confirmed them. When the sign-in fails, Shale says why and what to do, with a link into [[Git sync sign-in problems]].

# A server of your own

When the git server is yours alone, turn on **This server is mine: sync private notes too** (Settings → Add-ons → Sync).
Shale asks once: contacts, mails, tickets and chats are then uploaded, stay in the server's history, and everyone with
access to the server can read them. Nothing is checked or held back any more. A tick box also turns off Shale's ignore
rules below; without it those folders stay out. The switch is for this device and for the address the server has now:
another address turns it off again, and Shale says so. Turning it off brings the checks back; what was uploaded stays on
the server. It changes nothing for exports, website publishing or the XWiki.

# What is not synced

Settings → Add-ons → Sync has the part **What is not synced**: an editor of the vault's `.gitignore`, the file in which git
reads which files it leaves alone.

- **Before a push Shale looks through what would go.** Notes, text files (up to 4 MB) and every file name are checked for
  e-mail addresses, phone numbers, IBANs, postal addresses and the full names and addresses of the people in your address
  books; a file with such a finding waits until you choose **exclude** or **push anyway (I checked)** (remembered until the
  file changes). It reads a file the way the vault does (a note or text file in Windows-1252 or another single-byte encoding is read
  with its umlauts too). A file it cannot read as text (for example UTF-16, or a note with damaged text) is not looked into: it
  waits too, and the list says so; **exclude** it, convert it to UTF-8, or push it anyway after you looked at it. It does not look
  into pictures or PDFs and does not find everything. While a note cannot be read, in whatever folder, Shale cannot
  tell which files it links, so it looks for their names in the bytes of the note's file: a picture or other file that the note
  may link waits too, new or changed, also when a readable note shows it, and the list names the unreadable note. If nothing at
  all can be read of the note (it cannot be opened, or it is larger than 4 MB), every picture and other file of the push waits.
  While such a note lies in one of your private folders, a file that is new in this push and that no readable note links waits
  as well, also when its name is not found. Make the note readable (convert it to UTF-8), **exclude** the file, or push it
  anyway after you looked at it.
  The same holds for a note in one of your address books that cannot be read (damaged text, for example): Shale cannot tell
  whether another file holds that person's name or address, so a file that nothing else holds waits too, and the list names the
  note. Convert the contact note to UTF-8 to end it, **exclude** the files, or push them anyway. Shale's own files
  (`.gitignore`, `.gitattributes`, `.shale/…`) are not held for this.
- **Shale's rules for personal data are on from the start.** When you turn sync on, Shale adds a block to the
  `.gitignore` (between `# shale-ignore-begin` and `# shale-ignore-end`) for the folders that hold other people's data:
  your address books (every folder in Settings → Vault → Address books, [[Tags and people]]) and **one rule for the addons folder**
  (`/addons/` by default, Settings → Vault → Addons folder), which holds everything the sources write: Zammad tickets and
  contacts, saved chats ([[Chat]]), mail, posts and clips, with their files. A vault that has not been moved into the addons
  folder yet also gets a rule for each old source folder that still exists. A note you drag out of the addons folder stays
  held back before a push if its type is private (mail, event, post, person, Zammad ticket), and Shale tells you when you do it. Those notes stay on this computer. Untick a rule to
  sync that folder after all; a rule you turned off stays in the block as `# off: …`, so Shale does not turn it on again.
  Shale never changes a line of the file that is not its own, and a vault that syncs already is not changed by itself:
  the settings list the rules that are missing and offer **Add Shale's rules to .gitignore**.
- **Your own rules.** Type a pattern (`*.tmp`, `/Drafts/`) and press **Add**, or choose a folder from the list **Add a folder…**.
  **Remove** takes a rule out again. **Show files** lists the files a rule matches (and how many of them git tracks
  already); it asks git itself, so the list is what git does. **Edit .gitignore as text…** opens the whole file for
  those who know the format. The text is saved only if the file is still as it was when you opened the editor: when another program
  changed the `.gitignore` meanwhile, nothing is saved, your text stays in the editor and the message says so; copy it, close the editor and open it again.
  A `.gitignore` that cannot be read is not opened as an empty file.
- **Some files wait for your check.** Before a sync pushes, Shale looks at the files it would send. A file in one of
  those folders, or a note of the type `email`, `event`, `post` or `person`, that you have not checked is **not committed**
  and stays on this computer; **everything else is sent**. The push only stops when such a file is in a commit already,
  because a push sends every commit. A file that was sent before and holds personal data now keeps its old version on the
  server. When you move or rename a file into a place that waits, the old file is not removed from the server or your
  other devices until the new one may go. When another device changed a file that waits here, the sync stops and changes
  nothing: rename your file (the other version then comes in and yours stays beside it) or let it go. A message and the
  bell tell you what stays (with the notes that link to it: those links do not work on your other devices yet), and an open
  note that stays says **stays on this computer** at the bottom of the window.
  Its earlier versions are kept on this computer only as well ([[File history]]).
  The part **Waiting for your check before the push** lists the files and why.
  **Exclude them** adds an ignore rule for them; **Push anyway (I checked)** lets them go, and Shale remembers that for this
  version of each file (in `.shale/push-checked.json`): when you change the file, it asks again. The same check keeps your open tabs, folds, filters and text encodings that are about such a note or name a contact out of the synced `.shale/state.json`: they stay on this computer (in `.shale/state-private.json`), and your other devices open the rest. A tag or filter that stayed back because it named a contact keeps staying back after you rename or delete the contact, until you remove it. A picture, PDF or other file that a private note links (a ticket's attachment that a note of yours in `z_media/` shares, say) counts as private too, wherever it lies, and waits for the same check. A file that is in a commit
  already is sent with the push whatever the rules say, so for such a file only "Push anyway" lets the push go on.
- **A rule does not undo what was pushed.** An ignore rule does not stop git from tracking a file it tracks already, and it
  does not remove the file from the history. The part lists the files that are **tracked and ignored**; **Stop tracking
  these files…** runs `git rm --cached` for them: they stay in your vault, the next sync removes them from the
  repository's current files, and **what was pushed before stays in the remote's history**. Another computer that
  syncs removes its copy of those files from its vault. Shale then asks git what it tracks: when git still tracks some of the
  files, Shale says how many and the first name, as an error, instead of saying that all of them stopped.
- **A public repository.** Shale cannot tell from an address whether a repository is public. On a service that hosts public
  repositories (GitHub, GitLab, Codeberg, …) it warns more strongly: check the repository's visibility before you sync personal data.

# What git is allowed to do

A repository can carry settings that make git start programs (a filter, an alias, a pager, a diff program), and a vault that came from someone else is a repository you did not write. So where your system can (see Settings reference → Programs run confined), Shale starts git in a sandbox:

- **A local step** (commit, merge, history, restore, purge, the Git LFS filters) can read the system, git's own folders, your git settings (`~/.gitconfig`, `~/.config/git`, `/etc/gitconfig` and the files they include, and the files they name, such as `core.excludesFile` and `core.attributesFile`) and the programs on your `PATH`. It can write only the vault (with its history), a private temporary folder and `/dev/null`. It has no network. A setting of the repository that tries to read another file of yours, such as a note outside the vault or your keys, fails.
- **A step that talks to a remote** (fetch, push, Git LFS download and upload, the publish of a site) can also read the entries of the system's settings listed below for its kind of remote, over ssh `~/.ssh` (config, keys, `known_hosts`, which it may add a host to; a step over https gets nothing of it, unless an `insteadOf` in a git configuration may turn the address into one of ssh), and use the network: to the port of the remote (22 for ssh unless the address names another) and to 443 and 80 for LFS. When you use a proxy, a `ProxyCommand` or `ProxyJump`, a `Port` or `Include` in `~/.ssh/config`, or an `insteadOf` rewrite, Shale cannot tell which port a host uses, so it allows any port; the files stay confined. A remote in a folder of your computer (a path or a `file://` address) needs no network, and only that repository's own folder is added (for a repository with a work tree, only its `.git` folder, not the files of the work tree), and only when it really is a git repository (resolving links) that is not your home, a folder above it, the vault, `~/.ssh`, `~/.gnupg` or Shale's own folders: a repository you were handed cannot name your home as its remote to get write access to it.
- **What git reads of the system's settings.** Git does not get the whole `/etc` folder, which also holds files such as `shadow`, private keys and the host keys of the computer. It gets only the entries it uses: the files of the loader and the time zone (`localtime`, so your commits carry your own time zone), `gitconfig` and `gitattributes`; over https the folders with the system's certificates (`ssl/certs`, `pki/tls/certs`, `pki/ca-trust`, `ca-certificates` and the settings of OpenSSL and the crypto policy); over ssh the system's `ssh_config` (with the files it includes), `ssh_known_hosts`, and `passwd`, `group` and `nsswitch.conf`, so that an account that only the system's directory service knows is found. If your system keeps a certificate file elsewhere, a link inside a certificate folder to such a file works, and so does a file that you name in `SSL_CERT_FILE` or in your **own** git settings (`http.sslCAInfo`, `http.sslCAPath`, `http.sslCert`, `http.sslKey`); these certificate files are read only by the steps that use https, never by a local step. The settings of the repository itself never widen what git may read. Kerberos (`/etc/krb5.conf`) is not read. When a certificate check fails and Shale finds no certificate folder of the system, the message lists the places it looked at and names `SSL_CERT_FILE`.
- Your own setup keeps working: `GIT_SSH_COMMAND`, `SSH_AUTH_SOCK` (an ssh-agent), proxies, the token that Shale hands over, and credential helpers (`store`, the macOS keychain) reach git as before. A step that talks to a remote sees only two sockets of your desktop: Shale's own password channel and your ssh-agent (`SSH_AUTH_SOCK`); the session bus, Docker, X11 and the other sockets are hidden from it, so a helper that needs the desktop's keyring (libsecret) does not work there, and Shale's own token does.
- What does not work: an ssh key or an ssh config outside `~/.ssh`, a `ControlMaster` socket outside `~/.ssh`, a credential helper that keeps its own files in another folder (the Git Credential Manager's store), a hook or filter that needs a file of your home, a file outside the vault that the vault's own `.git/config` includes (put the `include` into your own git configuration instead), and a `post-receive` hook of a remote that is a folder of this computer (it runs inside git's sandbox, so it cannot write outside that folder; a server on another computer runs its hooks itself and is not affected). The step fails with a "permission denied" from git. These are rare; tell us if your setup is one of them.

On Windows git is not confined yet.

# Nothing is ever lost

- A note changed on two computers keeps the remote version, and yours is kept next to it as
  `Note (conflict 2026-11-14 1530).md`. A note deleted on one side and changed on the other is
  kept. A person or group of an address book that you sync is first merged property by property,
  so two computers that edit one person make one note ([[Tags and people]], *One person on two
  computers*).
- A sync never force-pushes, never writes conflict markers into notes, and pauses if git is in
  the middle of something you started (a merge, a rebase). The one force push Shale knows is the
  purge of deleted chat messages from the synced history, which is off until you turn it on and
  asks before every run (see [[Chat]], *Deleted messages*).
- **A folder on a drive or share of its own that is away is not taken for deleted.** When a folder inside the vault is a USB drive or a
  network share and it is not connected, or connected but empty, the sync stops, commits and sends nothing, and names the folder; the file history
  keeps its files, and no site or push is made without them. Connect it and sync again. If the folder is meant to go, or is a plain folder now because
  you copied the files to your disk, press **It is meant to go** in Settings → Add-ons → Sync, or run
  `shale sync drop-folder <folder>`: the next sync then deletes on the remote too the files that are not in the folder (their versions stay in the history). Shale learns
  about such a folder at the first sync that ends well, or the first save that the file history keeps, while it is connected; before that, an empty
  folder in its place is not noticed. It is forgotten when the vault itself is renamed or moved, until the next sync, and on Windows a drive that is
  mounted into a folder (without a drive letter) is not recognised yet. A vault that does not sync has the button in the same place: its site waits for the drive too.
- **Nothing is written below such a folder while its drive is away.** Saving, new notes, attachments, moving and deleting there fail and
  say why; what you typed stays in its tab and is saved when the drive is back (or goes to the recovery folder when you quit before). The
  same limit applies: a drive that no sync and no save kept by the file history has seen yet is not known.
- Edits you type while a sync runs are never overwritten: your text is saved as a conflict copy
  next to the new version. The same holds for a text that another program, or another computer
  on a shared folder, writes into a note while the sync merges it.
- A file of the folders git ignores (an add-on folder, an address book) that a sync would replace
  with the others' file of the same name is kept as a conflict copy next to it first.
- A note that two computers rename differently stays whole under both names. When a merge
  would delete a note that was never on your computer, Shale undoes the merge and pushes nothing.
- If Shale is closed or crashes in the middle of a merge, the next sync undoes it, keeps what you
  wrote since as conflict copies and goes on. Git's own text with markers from that merge is kept
  in the `.git` folder (`shale-recovered`), never among your notes.
- If git cannot write every file of what it takes in (a full disk, a file another program holds, a folder you may not write), Shale
  puts the files back as they were and commits and pushes nothing. When a file cannot be put back either, the sync names it and
  pauses, and nothing is committed until a later sync could put it back. With sync switched off, the file history puts the files back
  itself before it keeps the next version.
- Two notes whose names differ only in upper and lower case (`Note.md` and `note.md`), or in the form of an accent, are two
  notes on Linux but one file on Windows and macOS. A computer that cannot hold both **stops the sync** and says, for example, that
  “this disk takes the names “Note.md” and “note.md” as one name, so only one of the two notes could be kept here”. Nothing on that
  computer was changed, your other changes are in its last commit (an edit of this one file is not committed: it stays only in the file on that computer, as it is), and both notes are safe on the computers that can hold both. Rename
  one of the two there, so that the names differ in more than case or accent form, or, if only one of them is on this computer, rename
  it here; then sync again. If the repository holds such a pair already, Shale never commits the one file under either name, so nothing
  is deleted for the others. Once another computer has renamed one of the two, your next sync takes that in; the text of the one file is
  kept as a conflict copy first when it was not what the repository holds.
- A file name that one computer allows and another does not (`a: b.md` or `Nul.md` on Windows, a very long name, a name that
  ends in a dot) is sent, and the computer that sends it for the first time is told so: rename it there, or the other computer's
  sync stops. The computer that cannot write it names the file and the reason and changes nothing; its sync works again once the
  file was renamed on the computer that has it and both have synced.
- On Linux and macOS, sync and history need a vault with its own `.git` folder. In a linked worktree or a submodule `.git` only
  names a folder somewhere else, which git's sandbox does not reach: Shale says so. Use a clone of the repository as the vault.
- A sync takes a lock in the vault's `.git` folder, so two computers that sync one vault on a
  network folder wait for each other. A folder that cannot hold a lock is said in the sync's line
  in Settings → Add-ons → Sync: then do not sync the vault from two computers at the same time.
- The sync tells you what it did even when it fails after the merge (files that came in, conflict
  copies), and when an undo it tried did not work.

# A version that only git's staging area holds

This concerns you only when you use git yourself in the vault's folder. If you run `git add` on a note and then edit it again, the version you added is in git's staging area and nowhere else: in no commit and no longer in the file. The next sync (or the next automatic save into the [[File history]]) adds the newer text over it.

Before it does, Shale **keeps the staged version** as a commit of its own, `refs/shale/staged/<date>-<time>`, and tells you once. Your staging area and your files are not changed by this, and a part you staged with `git add -p` is kept too. If Shale cannot keep it (for example a full disk), that sync or save into the history stops and says why.

In the vault's folder:

- `git for-each-ref refs/shale/staged` lists what was kept.
- `git show refs/shale/staged/<name>:Folder/Note.md` shows the kept text of a note; add `> Note-kept.md` to write it into a new file.
- `git update-ref -d refs/shale/staged/<name>` deletes one you no longer need. Shale never deletes them by itself, never pushes them and never fetches them. The purge of deleted chat messages ([[Chat]]) removes a purged message from them too.

# Media with Git LFS

Sounds, videos, PDFs and pictures are big and do not merge, so Shale can keep them in Git LFS: the
history holds a small pointer and the file itself lives in the remote's LFS store. See
[[Sounds and videos]].

- **git-lfs on every computer.** It must be installed on each computer that commits media. The
  settings show whether it is. Without it the sync commits nothing, says why and where to get it
  (https://git-lfs.com; the package is called `git-lfs`), so that no media file lands in the
  history as a plain file.
- **Store pictures, PDFs and media with Git LFS.** The button in Settings → Add-ons → Sync switches it on for
  this repository: audio and video files (mp3, ogg, oga, opus, flac, m4a, aac, wav, mp4, m4v, mov,
  webm, mkv, avi, ogv), PDFs (pdf) and pictures (png, jpg, jpeg, webp, gif, bmp) are sent to LFS, any
  case, small screenshots too (a `.gitattributes` rule cannot look at the size). The rule has no folder in it, so the files below `addons/shared/` (or whatever your addons folder is called) go to LFS like all the others. SVG stays plain git: it is
  text, so formula drawings stay readable and mergeable. Sounds and videos already tracked are converted in
  one commit. Repositories
  Shale creates itself are set up this way from the start. Shale only changes this repository,
  never your global git configuration, and keeps your own lines in `.gitattributes`.
- **Vaults set up before pictures and PDFs were included** get the new lines with their next sync
  (only Shale's own block in `.gitattributes` changes, and the sync commits it).
- **Pictures and PDFs that are already in the history stay plain files** until they change; then the
  new version is stored in LFS. When you want the old ones in LFS too, press **Move existing pictures
  and PDFs to Git LFS…** in Settings → Add-ons → Sync (it appears once the vault stores files with LFS). Shale
  counts them first and asks with the number and the size ("Move 124 pictures and PDFs (312 MB) to
  Git LFS?"); on yes one commit stores them in LFS and the next sync uploads them. It runs in the
  background, rewrites no history and does nothing when everything is in LFS already. Every other
  computer then gets pointers and downloads the files when it opens them.
- **Old versions stay.** Files committed before that, also the ones the button moved, stay in the history
  as plain files, so the repository does not get smaller; Shale never rewrites history. To remove them, run `git lfs migrate import --include="*.mp3,*.mp4,*.png,*.jpg,*.pdf"`
  (list all the extensions you use) in the vault, then force-push. Shale never does either.
- **Uploading.** A sync sends the files before it pushes the commits, so the files reach the server.
- **Downloading.** Media, PDFs and pictures from other computers arrive as pointers and are
  downloaded when you play or open them ("Not downloaded (12 MB) — Download" stands in place of a
  picture or PDF until then), or after every sync if you tick "Download Git LFS files after every sync"
  (`sync.lfs_download`, see [[Settings reference]]). A file is either
  downloaded whole or stays "not downloaded": when the disk is full or the download is damaged you
  get the reason, and no part of a file is left behind to be synced.
- **A file that is not downloaded is never used as if it were the picture.** The editor, the reading
  view and the preview say "Not downloaded" with a **Download** link, also for a PDF. The PDF,
  LaTeX, Word and site exports leave such a picture or PDF out and name it in their warnings (the
  Typst export stops and says which file to download first), and attaching it to a mail, sending
  it in a chat or copying it in with Import is refused with the same words. Download it, then do
  it again.
- **Conflicts.** The conflict copy of a file stored in LFS is stored in LFS too.
- **SSH and HTTPS** remotes both work with your normal git credentials. Which key to make and how the connection stands against a future quantum computer: [[Connection security and keys]].

## List of private notes

Notes that git ignores, such as your address books and private notes, do not travel between your computers. The list of
private notes tells you **which computer changed one, and on which day**, so that you can carry the change over yourself.
It holds no text and no names of notes, it is encrypted, and it never changes, copies or moves a note. It is off until you
switch it on, and it needs sync with a server.

- **Switch it on** (Settings → Add-ons → Sync → **List of private notes**): on your first computer, **Make a new key**.
  Shale shows a code of 56 characters. Type or paste it once into each of your other computers (**Use this key**).
  **Show the code** shows it again. The key is kept in the system keyring; without any keyring it is kept in a file that
  only you can read.
  Two copies of one vault on one computer share this key.

  ![[settings-trail.webp]]
  ![[settings-trail-light.webp]]
  ![[trail-key.webp]]
  ![[trail-key-light.webp]]
  ![[trail-code.webp]]
  ![[trail-code-light.webp]]
- **What is listed:** `.md` files that git ignores and that lie in an address book or are of a private type (an e-mail, an
  event, a post, a person, a Zammad ticket). No chats, no attachments, nothing that is synced.
- **Where you see it:** the file history panel of a listed note has a part **On your devices** with each change and whether
  another computer has a newer or a different version. The command **Differing private notes** lists all such notes.
- **What others can see:** anyone who can read the repository sees how many computers take part, when a sync found a
  change, the rough size of each list and a key number. If your key leaks, they can also test guesses of note names and
  texts. **New key** makes the older lists unreadable for a computer until it has the new key.

  ![[trail-new-key.webp]]
- **Stop on this device** forgets the key. You can have this computer's list removed too; its old versions stay in the
  history of the repository.

  ![[trail-stop.webp]]

## Forgejo

Forgejo has LFS switched on by default (`[server] LFS_START_SERVER = true`). To keep the LFS files
on S3 or MinIO instead of the server's disk, put this in `app.ini` (placeholder values):

```ini
[lfs]
STORAGE_TYPE = minio
MINIO_ENDPOINT = minio.example.com:9000
MINIO_BUCKET = forgejo-lfs
MINIO_ACCESS_KEY_ID = your-access-key
MINIO_SECRET_ACCESS_KEY = your-secret-key
MINIO_USE_SSL = true
```

This guide's own `.shale/settings.json` has sync switched off, because it lives inside the
Shale repository.

#userguide #git
