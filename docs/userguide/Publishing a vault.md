---
features:
  - "A vault as a website (Hugo)"
created: 2026-11-24T14:10:27+01:00
---
Your notes can be a website: a wiki that you can read in a browser, with links between the pages, backlinks,
tags, math and a search box. Shale writes the pages; [Hugo](https://gohugo.io) builds them. Back to
[[Start here]].

Shale can write the site into a folder (a command), and it can **publish** it: write it and push it to a
repository on your own server, where a small job builds it with Hugo and Pagefind and serves it
([[Publishing to a server]]). The vault itself never goes to the server, only the notes you chose and the pictures
and files they show.

# Nothing is published unless you say so

Publishing is **off** for every vault. A vault that has not turned it on, or that has no chosen note, writes a site with one **hello-world page** (it says it was published with Shale and that no notes are chosen yet, with the time, how to publish notes and a link to this note, and nothing of your vault), so you can see that publishing and your server's build work. You turn it on, choose
the notes and say where to publish in **Settings → Add-ons → Publishing** (below). All of it is the vault's own setting in
`<vault>/.shale/settings.json` (it travels with the vault, [[Vault settings]]), in a `publish` section, which you can
also edit by hand:

```
{
  "version": 1,
  "publish": {
    "enabled": true,
    "include_folders": ["Blog"],
    "include_tags": ["public"],
    "exclude_tags": ["draft"]
  }
}
```

| Key | What it does |
|---|---|
| `enabled` | the switch of this vault; `false` (the default) writes no note |
| `all_notes` | every note, except the private notes below |
| `include_folders` | the notes in these folders and their subfolders |
| `include_tags` | the notes with one of these tags, in the text or in the properties; `a` also takes `a/b` |
| `exclude_folders`, `exclude_tags` | notes that are never published; they win over every include rule |
| `exclude_notes` | single notes (their path in the vault) that are never published, not even with `publish: true`; the check for personal data adds them when you choose **Exclude this note** |
| `private_types` | private kinds the rules may choose; without them mail (`email`), `event`, `post`, chat, `person` and `zammad-ticket` notes, and every note in the people folder and below the addons folder (Settings → Vault → Addons folder; a note you move out of it stays out by its type), stay out, whatever the rules say |
| `url`, `branch` | the repository the site is pushed to and its branch (`main` when empty) |

The rules combine: a note is published when any include rule matches and no exclude rule does. A note can also
decide for itself with a property, which wins over every rule: `publish: true` or `publish: false`.

A private note (mail, event, post, chat, contact, ticket, or a note in the people folder) is published only by its own
`publish: true` or because its kind is ticked in **Also publish**. "All notes", a folder rule and a tag rule never choose
it; the Publishing page counts the private notes the rules would have chosen and says they are held back. A file that a private note that is not published links (a ticket's PDF that a public note shares) counts as private too: it is not copied, wherever it lies, and the public note shows the link as text with a warning. A note that Shale cannot read counts as a private note here, whatever its folder: a file that its text names or links is held back too. If such a note cannot even be opened (no permission, a disk error), nothing is published or sent, and the message names the note, because its files are not known. The push to an XWiki asks the same rule (see below).

A note that Shale cannot read (damaged text) is not published. The result says so in one line, naming the notes that the
rules would have chosen; what such a note says about itself (`publish: false`) cannot be known.

Changing a rule changes no note. Shale reads the rules and your notes and never writes to the vault.

# What is written, and what never is

- Only the chosen notes. A link from a published note to a note that is **not** published is written as its text,
  without the address, and nothing of the other note (its text, name, tags, links, backlinks) is in the site.
- An **embed of a note that is not published** (`![[Plan]]`, one section or one block of it, also through another note) is not
  written out: the page shows only "Embedded note not available", the same words for a note that is held back, excluded,
  not there, unreadable or has a name two notes share, and no name, folder or text of it. The same holds for a **list or
  table of a query block** and a **base**: only published notes are in it, "and 3 more" counts only those, and a link,
  backlink or property in a cell that names a note that is not published is left out, as is a matching line that is part of an
  HTML tag over several lines. The publish summary lists which
  embeds were left out and why; the names are only there, never in the site. To show the text, publish the note.
  Embedding a note does not publish it. A **text file** that you embed as code (`![[tool.rs]]`) is written only when the
  site would also copy it (not a hidden file, not one that a private note links); otherwise "Embedded file not available".
  A **drawing** gets the same test (one that a private note links is "Embedded file not available"), and so does each **picture
  inside a drawing**: one that would not be copied is the dashed box of a missing picture, without its name (a picture saved
  inside the drawing itself stays). The **file cards of a canvas** show the title of a published note; a card of a note that is
  not published, not there or a file shows "Embedded note not available" or "Embedded file not available", never its path.
  A **`.bib` file** that would not be copied is not used: no bibliography is in effect and the citations stay as written.
  The publish summary names the drawing, note and file; the site never does.
- A picture, sound, video, PDF or other file is written only when a published note embeds or links it, also when it lies outside the note's folder (in `z_media/`, `addons/shared/` or another folder).
- Never written: files and folders that start with a dot (`.shale`, `.trash`), conflict copies (`Name (conflict
  2026-11-20 1005).md`), temporary files, and mail originals (`.eml`, `.ics`).
- A media file outside the vault (`![[@Videos/clip.mp4]]` or a `file://` link, [[Sounds and videos]]) is copied only
  when **Settings → Add-ons → Publishing → Include files from outside the vault** is ticked (off by default: copying makes the
  file public) and the file is found on this computer. Otherwise, and when it is not found, the page shows the file's
  name instead and the build has a warning.
- Only pictures (PNG, JPEG, GIF, WebP, AVIF, BMP, icons and SVG), sounds, videos, PDFs and plain documents (text,
  Markdown, CSV, and OpenDocument, Word, Excel and PowerPoint files) are copied to the site. A script (`.js`), a web
  page (`.html`), an XML or XSL file, a WebAssembly module or an applet is not copied, and neither is an SVG picture that
  holds a script, an embedded page or a link to a file or script, or that is not UTF-8 text: the link is its text and
  the build has a warning. This holds for files from outside the vault too. A link whose address is not a web, mail,
  phone or site address (`javascript:` and the like) is its text as well. Raw HTML in a note stays on the page (colours
  and spans); every page tells the browser to run only the scripts of the site itself, to load no plug-in or frame and to
  load nothing from another site but pictures, and the file list above keeps a note from adding a script of its own.

# What a page looks like

- The page title is the note's title line (without a `YYMMDD_` date prefix); a `title:` property wins.
- `[[Note]]`, `[[Note|text]]` and `[[Note#Heading]]` become links to the pages, a heading link scrolls to the heading.
- Tags become Hugo tags with a page each. Properties like `date`, `type` or `slug` are kept for Shale (under `shale`)
  and do not change how Hugo builds the page.
- Highlights, colours, subscript and superscript, tables, footnotes, task lists (shown, not clickable), code with its
  language, and math (`$x^2$`, `$$…$$`, a `math` block) are shown; math is typeset when the site is built, so the
  browser runs no script for it. A formula SVG (see [[Editor#A formula as an SVG file]]) is copied as a picture and set
  on the baseline of its line, or as a centred block when it stands alone on its line. Page-break lines are left out, and a `<div align="center">` block stays aligned.
- **HTML in a note** stays HTML on the page. A browser reads no Markdown inside an HTML block (a line that starts with a tag
  such as `<div>`, `<p align="center">` or `<picture>`), so the export writes links and pictures there as HTML too: `[[Note]]`
  and `[text](Note.md)` become links, `![[sea.png]]` and `<img src="sea.png">` become pictures at the address of the site (also
  when the site lives below a path), and the text of a link is the text as you typed it. An `<img>` keeps its alt text, title,
  width, height, class, alignment and a simple `style`; its other attributes (`onerror` and the like, `srcset`) are left out, as
  they always were. Inside a tag, a `<script>`, `<style>` or `<textarea>` nothing can be a link, so a link there is only its
  text, never the place of the note.
- **Addresses in HTML tags** are looked up in the vault like the links of Markdown. `<a href="Note.md">`, `<source srcset="sea.png 1x,
  Note.md 2x">`, `<video src poster>`, `<object data>`, `<form action>`, `<meta http-equiv=refresh>` and every other attribute that holds
  an address (also with the address written with `%20`, `&#47;`, `\` or capital letters, in a quote, a list or over several lines) become
  the address of the site when the note or file is published (also when the site lives below a path). A web, mail or phone address and
  a place on the same page (`#top`) stay as typed. Anything else (a note or picture that is not published, one that is not there or that
  two notes share, a path of your computer, `file:///home/…`, `javascript:` and every other kind of address) is taken out of the tag: the
  tag and its words stay, and the summary of the export names the note, the tag and the line, never the address. In the same way a
  `style` that loads a file which is not a web address, a `srcdoc` and any other attribute that is only the path of a note or file
  that is not published (`title="Private/Plan.md"`), begins with `file:` or loads a file with `url(…)` are taken out, as are the
  attributes of an end tag (`</a title="x">`), and so are a reference link `[r]: Private/Plan.md` that points
  there and a link in angle brackets such as `<file:///home/…>`. What stays as you typed it: a path in the middle of a sentence
  (`title="see Private/Plan.md"`), the text of a `<script>` or `<style>`, a comment that stays on the page, the title of a Markdown
  link, and a tag that Markdown does not read as a tag (no blank between its attributes, in a paragraph), which shows as characters.
  Keep a path that must not be published out of such text.
- **A tag that is never closed** (`<script>`, `<style>`, `<textarea>`, `<title>`, `<svg>`, `<video>`, `<details>`, `<!--`, a `<div class="…` with no
  `>`, and the like) would take the rest of the page for its content in a browser, so the words below it would be gone. The export
  writes such a tag as text, so you see the characters and the rest of the page is the page, and the summary of the export names the
  note, the tag and the line (the line as it is stored in the note, when the export can tell it). Close the tag, or take it out, to
  have the HTML you meant.
- A picture keeps its width and its alias (`![[sea.png|Sea at dusk|300]]`). An embedded sound, video or PDF
  (`![[song.mp3]]`, `![[clip.mp4|480]]`, `![[paper.pdf]]`) is shown with a player in the page (the PDF as a link that downloads
  it, opening at its page when you name one); the width works for sounds and videos. A picture or a video with a width and a height (`![[sea.png|300x200]]`) is shown exactly that size, and a PDF with `#page=3` opens at that page and with `#height=400` is that high, as in the editor. A plain link
  (`[[song.mp3]]`) stays a link.
- A drawing (`.excalidraw`, `.excalidraw.md` or an Obsidian `.canvas`) that a note **embeds** (`![[Map.excalidraw]]`)
  is drawn to a picture (SVG) in the site, with the width and alias of a picture. The page shows it as an image, so the
  links in the drawing do not work on the page (they are in the picture file); a link to a note that is not published is only its text. A drawing that no published note embeds is not
  written, and a drawing is never a page of its own.
- Notes whose `type` is `email`, `event`, `post` (a saved post) or `person` show a header with their properties (an
  e-mail: from, to, date; an event: when, where, who; a post: author, date, source; a contact: e-mail, phone,
  organization), as they are written in the note and nothing else. Notes of any other type look like every page.
- A **board** (a note with `type: board`) that is chosen for publishing shows its lanes as columns, side by side (they
  scroll sideways), with the cards as they were when you published: the lane names, the cards in the order the board
  shows them, and the chips the board shows (due day, status, priority, tags). It is a fixed picture: nothing can be
  dragged or edited. A card of a published note links to that note's page. **A card of a note that is not published is
  left out altogether**, with no title, no count and no gap, so the page gives no hint that it exists; the lanes'
  queries and pinned links are not written either. The page's own text is what stands above the first lane. A lane that
  cannot be worked out (a query with an error) shows a short note instead of cards, and the publish summary lists it as
  a warning.
- The site has a **Graph** page (`graph.html`, linked in the header of every page) with the published notes as dots and
  the links between them as lines: zoom with the wheel, drag a dot or the background, click a dot to open the note. It
  needs no server and loads nothing from another site.
- The site has a **Site map** page (`sitemap.html`, linked in the header next to the graph): every published note as a
  tree by folder, a folder linking to its folder note. It is plain HTML, works without an address of the site and lists
  only the notes you publish.
- With an **address of the site** the site also has a **`sitemap.xml`** with the full address of the home page, every
  folder page and every note page, and nothing else: no dates, no tag pages and not the graph or the site map page. The
  `robots.txt` next to it allows search engines and names the sitemap. Publishing is no more or less public with
  them: anyone who can reach the site can read it, see [[Publishing to a server]]. When the address has a path
  (`https://host.example/wiki/`) every link of the site goes below it, so serve the folder at that path.
- Every folder with published notes is a page that lists its notes and subfolders; a folder note (`index.md`, `README.md`,
  or a note named like the folder) is the text of that page. The home page lists the folders and the latest notes. A
  page shows the notes that link to it in a panel below the text.

# Publish from Shale

Open **Settings → Add-ons → Publishing**. With the switch off the page shows only the switch. With it on:

![[settings-publishing.webp]]

- **Which notes**: all notes, the notes in folders, the notes with tags, and what is never published (one entry per
  line, and a **Choose…** button under each list of folders adds a folder of the vault as a new line, with the picker of the vault's folders described in [[Add-ons]]); the e-mails, events, posts, saved chats and contacts that no rule chooses can be ticked in. The page says how
  many notes the rules choose now and how many private notes they hold back, and **List the notes** shows them, the same list as `--dry-run` below.
- **Check for personal data**: before a publish pushes anything, Shale looks through the notes it would publish, and
  the files they bring along, for e-mail addresses, phone numbers, IBANs and card numbers, postal addresses, the
  front matter of contact notes, and notes and attachments that come from imported mail, events, posts, chats,
  tickets or the people folder. The scan runs on this computer, offline. When it finds something, a dialog lists the
  findings per note (what, where, a preview) and asks you to check them: **Open the note** to look at it,
  **Exclude this note** or **Exclude the folder** to leave it out of publishing for good, or **Publish anyway (I
  checked)**. Shale remembers that decision for each finding until the note changes, so the next publish does not
  ask again. Notes that no rule chooses are not scanned; the address book and the folders of imported mail, tickets
  and chats are left out of publishing by default (a private note needs `publish: true` or a ticked kind, above).
  The check also looks for the full names and street addresses of the people in your address books (also the Zammad
  contacts) and in notes of the type `person` or `contact`, and for phone numbers and postal addresses in the common
  European formats. When a note in one of your address books cannot be read (its text is damaged, for example), the names and addresses in it cannot be looked for: the check says so in a finding named “(address books)” that lists the note, and asks about it once, again when that note changes. Convert the note to UTF-8 to fix it. A note that cannot be read in another folder is not counted. It would rather find too much than too little. It reads notes and text files (also your
  attachments, up to 4 MB) and looks at every file name; **it does not look into pictures, PDFs or other files**, and it
  does not find everything, so look at what you publish. It reads a file the way the vault does (Windows-1252 and the other single-byte encodings too); a file it cannot read as text (for example UTF-16, or a note with damaged text) is listed as not looked into, so the dialog asks about it, and it is never remembered as clean. It works in the background with a progress and Cancel, and skips
  notes that were clean and have not changed; Shale keeps that list, and what you allowed, on this computer only (in
  `.shale/`, never published and never synced), without any name, address or number in it. The same check runs before a
  push of git sync ([[Git sync]]).

  ![The check before publishing](z_media/screenshots/publish-personal-data.webp)
- **Where to publish**: the address of a repository of its own, and its branch. Use a repository that is only for
  the site, never the one this vault syncs with: Shale refuses that address, because a publish replaces everything on
  the branch. It also refuses an address that your git settings turn into that one, and a repository whose branches or
  tags hold the history of your notes, such as a copy of the one you sync with. A password in the address is refused too; sign in as for git sync ([[Turn on sync]]): a **token** for an
  `https://` address (Shale keeps one token for each server and user name, so two vaults on the same server use the
  same sign-in) or an **SSH key**. When the sign-in does not work, the page says why in the words of
  [[Git sync sign-in problems]] with a link **How to fix this**.
- **Address of the site** (optional): the public address where the built site is served, for example
  `https://wiki.example.org/` or `https://host.example/wiki/`. Only `http://` and `https://` addresses are accepted,
  without a user name or password; the page tells why when one is refused and does not keep it. With an address the
  site gets a `sitemap.xml` and a `robots.txt` for search engines (below); without one it has neither and its links
  are paths, which work wherever you put the folder.
- **Notices of manufacturers**, beside **Publish**, is on. Turned off, this one publish has no line below the
  drawings that names the makers of their shapes ([[Drawings]]), and a line published before goes away. Pressing
  **Publish** turns it on again; on the command line it is `--no-notices`.
- **Publish** writes the site and pushes it, in the background, with the step it is at and **Cancel**. When it is
  done the page says how many notes and media files were published and how many links became plain text, and lists
  every warning, for example each file outside the vault that was not found on this computer. A publish that is
  cancelled or fails leaves the repository as it was. The same is `shale publish site --vault <vault folder>` on
  the command line (it prints the same summary; see below). Only one publish of a vault runs at a time: a second
  one (the button, the command line or another Shale) stops (after at most half a second) with "Another publish of this vault is running"
  and changes nothing. The open notes are saved first: when they cannot be (the files of the vault are busy, or a save
  fails), nothing is published and Shale says so ([[Notes and links#When some text is not saved yet]]). What is published is one state of the
  vault: you can go on writing while it runs, and when a sync, a restore, a move or an import changes the files
  meanwhile they are read again. While the files stay busy nothing is sent and Shale says "Nothing was sent or
  written: the files of the vault are busy". The same holds for pushing to a sink and for the exports (a dialog that
  had already taken the text of a note says so at once: export again). After a pull of the sync that did not finish, nothing
  is sent or written either ("a pull of the sync did not finish"): sync once, then try again.
- **Who published last**: the page reads the branch's last commit and says from which computer and when it was
  published. **Check the target** asks again.

Every publish is **one snapshot**: a single commit with no parent that replaces the branch. A note that you stop
publishing is therefore gone from the branch and from its history at the next publish, and the repository stays small.
Two computers can publish to the same repository without telling each other: the last publish wins. The commit's
message names the computer, the time, the vault and its name.

**Another vault's target.** Before it pushes, Shale reads the branch's last commit. When another vault published
there, or the branch was not made by Shale, a question says so and asks whether this vault takes the target over;
nothing is pushed until you answer. A branch that does not exist yet is taken without asking. On the command line the
answer is `--take-over`.

**A site without notes.** When no note is chosen and a site is published already, a question says so before it is
replaced. This also happens when the notes are not there at the moment, for example because a drive is not
connected. On the command line `shale publish site` stops (exit code 7); the answer is `--without-notes`.

**An address that this computer has not confirmed.** The address and branch are part of the vault's settings, which
travel with the vault, so the first time this computer publishes to an address, Shale asks "Publish to this address?"
and sends nothing until you say so; it does not look at the address by itself before that. Typing the address in
Settings → Add-ons → Publishing counts as your answer. On the command line `shale publish site` stops and says to repeat it with
`--confirm-target`. A vault that you copied or that came from someone else therefore never publishes unseen.

**Pictures, sound and video.** The audio and video files go to the server's **Git LFS** store, the way git sync does it
([[Git sync]]), so Git LFS has to be installed on this computer; a file that is already in the server's store is not
sent again. A file that you stop publishing stays in the store until the server collects what nothing uses any more.
Pictures and PDFs are ordinary files of the snapshot.

Shale keeps the repository it pushes from in its own data folder, one for each vault (`<data folder>/shale/vaults/<vault
id>/publish`), never in the vault; the vault gets one small file, `.shale/history-id`, its ID, if it has none yet.

# Write the site and build it

```
shale export site <output folder> --vault <vault folder>
shale export site --dry-run <output folder> --vault <vault folder>
shale publish site --vault <vault folder> [--take-over] [--without-notes] [--personal-data-checked] [--confirm-target] [--no-notices] [--dry-run]
```

Without `--vault` the vault is the folder you are in ([[Command line]]). The first writes the site; the second only lists every note and media file it would write. The last line says how
many notes, media files and links were written and how many links became plain text; a problem goes to the error
output with a warning or a reason and the exit code 1. The third form publishes the vault, with the settings of
the vault (switch, rules, address and branch) and the sign-in of this computer; it names one vault, never all of them. When the notes hold what looks like personal data and you did not allow it in the window, it stops, prints the findings (note, kind, line, preview) and publishes nothing; it ends with the exit code 7 (refused). Check them, then run it again with `--personal-data-checked`, or exclude the notes. With `--dry-run` it only shows the findings (and which of them you allowed before) and publishes nothing. The folder is written next to the output folder first and
moved into place when it is whole, and later runs replace only the files an earlier run wrote (they are listed in
`.shale-export.json`), so a file of your own in that folder stays.

The folder is a complete Hugo site, with the Shale theme inside; nothing is downloaded when it is built. You need
[Hugo](https://gohugo.io) 0.158 or newer and, for the search, [Pagefind](https://pagefind.app):

```
cd <output folder>
hugo
npx pagefind --site public
```

The result is in `public/`: serve that folder with any web server. The pages have a search box that works once
Pagefind has run, and that finds the words of the published notes and of nothing else. The site has no login: if it must
not be public, put a password in front of it with your web server. How a server builds the site by itself whenever
you publish is in [[Publishing to a server]].

A site that has several versions, like this guide's own website at <https://rabalyn.github.io/shale/guide/>, can have a
version menu in the top bar: build it with the Hugo parameters `versionindex` (the folder that holds a `versions.json`
and one folder per version, e.g. `HUGO_PARAMS_VERSIONINDEX=/guide/`) and `version` (`HUGO_PARAMS_VERSION=1.2.0`). The
menu reads `versions.json` when a page is viewed and leads to the same note in another version, or to its start page;
without a script it is a short list of links. A site built without those parameters has no menu.

# Publishing to an XWiki

The same notes can also be **pushed to an XWiki**, for example the one your office uses: the notes stay in your vault, one
place to write, and a command updates the wiki. It needs nothing installed on the XWiki server: Shale writes **XWiki 2.1
syntax** (a plain XWiki does not read Markdown) and uses the REST API that every XWiki has. There are two ways to sign in:
**user name and password** (HTTP Basic over HTTPS) for a wiki that has XWiki's own login form, and the **browser session
cookie** for a wiki that sends you to a company sign-in page (SSO, an identity provider), where you have no wiki password at all
([[#Signing in with a browser session]]).

The push is done by the **XWiki add-on**, which ships with Shale and is switched on from the start (Settings → Add-ons).
Open **Settings → Add-ons → Publishing**, under the heading **Push to an XWiki**, and tick **Push notes of this vault to an XWiki**.
With the switch off the page shows only the switch. With it on:

![[settings-xwiki.webp]]

- **Address of the XWiki**: `https://…` without `/rest` (`http://` only for a server on this computer). An address with a user
  name or password in it is refused and not kept.
- **Wiki** (empty: the main wiki, `xwiki`). Capitals do not matter: Shale asks the XWiki how it spells the name and uses that, and
  **Check the connection** shows it. A name the XWiki does not have is refused before anything is sent, with the names it has.
- **Home folders and their targets**: a list of rows, each a **Home folder** of the vault and the **Target in the XWiki** it is
  pushed into (described below); **Add a row** makes one, **Remove** takes one away, up to 20. Below the buttons a line such as
  *Example: Main / Departments / Infrastructure / Team X / Infra / My note* shows where the first chosen note of a home
  folder (or a made-up one) would land, one line for each row when there are several; it follows what you type, before
  anything is sent. **Dry run** lists the pages before anything is sent.
- **Login**: **User name and password** or **Browser session cookie**. With the first you give the **User name** and the
  **Password**: type it and choose **Save the password**; it goes into the system's keyring and the field is emptied. The
  page says whether the keyring holds one for this server and user. It is never written to a file of the vault. The second
  is described below.
- **Notes to push**: the rules as for the website (all notes, the private kinds you tick, folders and tags to push and never
  to push, each list of folders with a **Choose…** button), the count of the chosen notes and the notes held back.
- **Check the connection** asks the server for its version with the stored login and says it, and who is signed in. A wrong
  password is found here, before anything is written (a wiki treats a wrong password like a visitor, who may read, so Shale
  asks who is signed in): the page says the user name or password is wrong, or the account may not sign in. With the browser
  session it says who is signed in, or that the session has expired. A push begins with the same check. It also
  says whether the target page exists (a missing one is no error: the pages are made on the way) and, when the server tells,
  whether you may edit it.
- **Dry run** asks the server and lists what a push would create, change, leave alone and refuse, and which chosen notes are
  outside the home folder. It sends nothing and keeps nothing.
- **Push to the XWiki** pushes in the background with **Cancel**; the page then lists what was made, changed and left alone,
  every page that was refused and why, and the pages that stay because their note is gone or moved out of the home folder.
  A long report shows the refused pages and the warnings first, and a last line says how many lines are left out. A push that
  ends without a result from the add-on is not shown as failed when it may have sent pages: the report says "Some notes may have
  been sent", the file list marks what was sent, and the next push leaves those notes alone. When nothing shows that anything was
  sent, the report says it is not known and asks you to do a dry run first.

The same settings can be written in `<vault>/.shale/settings.json`:

```json
{ "sinks": { "xwiki": { "push": { "enabled": true, "url": "https://wiki.example.org/xwiki", "user": "ada",
             "homes": [ { "home": "Infrastructure", "space": "Main / Departments / Infrastructure / Team X" },
                        { "home": "Projects/Alpha", "space": "Main / Projects / Alpha" } ],
             "rules": { "include_folders": ["Infrastructure"], "exclude_tags": ["draft"] } } } } }
```

- **Where the notes land**: a folder of your vault, a **home folder**, is the target in the wiki. A note at
  `<home folder>/Infra/Note.md` becomes the page `<target>/Infra/Note`; its folders become nested pages, a note named like its
  folder (or `index`) is the page of the folder. **Only the notes in a home folder are pushed**; a note outside every one is not,
  and the file list marks it with a **-** when it has the push's property (see below). An empty home folder is the whole vault (then it is the only row). The **target** is a path of names from the top of
  the wiki: the first is a space, every other a page below it. **Shale writes nowhere else**, and never changes a page it did not make.
- **Several home folders**: each row has its own target, so you can take care of different trees of your vault, each in its place in the
  wiki. The address, the wiki and the login are the same for every row. One push, dry run or check goes over all rows, and a link from a
  note of one home to a note of another goes to that note's page. Two home folders may not be the same or lie one inside the other, and two targets
  may not be the same or lie one below the other (so a home never writes into the pages of another); the settings page refuses such a row
  with a message that names both rows, and a push stops before it sends anything. With several rows the dry run and the report list the pages by home.
  A vault that was set up before the rows has its one home and target as plain `home` and `space` in the file: they are read as the one
  row, and the dry run says so ("One home from the old settings"), until you make a row with **Add a row**; then the rows count and the old two are ignored.
- **New notes in the home folder**: with home folders that are not the top of the vault, a note you make in one of them (or in a folder
  below it) gets the property of the push (`xwiki: true` for the XWiki) in its front matter at once, so it is sent with the
  next push; a template's own `xwiki: false` is kept. A note you **move into** the home folder from somewhere else gets
  `xwiki: false`: it is not sent until you tick it, and the property shows that it belongs there. A note that has the property
  already keeps it as it is. A note made by an import, a sync or an add-on gets nothing.
- **The office example**: your team's pages live at `https://wiki.example.org/xwiki/bin/view/Main/Departments/Infrastructure/Team%20X/`.
  Make a folder `Infrastructure` in the vault, choose it as the **Home folder**, then open that wiki page in the browser, copy
  its address and **paste it into Address of the XWiki**. Shale takes the server (`https://wiki.example.org/xwiki`), the
  **Wiki** (`xwiki`) and the target (`Main / Departments / Infrastructure / Team X`) from it while those two fields are empty, so
  `Infrastructure/Infra/My note.md` lands below that target, and **Dry run** lists the pages before **Push to the XWiki** sends them. Names with a dot, colon, slash and the like cannot be
  a page name and are refused by the push and the check, with the number of the part; an address with a user name or password in it, or with `http://`
  for another computer, is refused and not repeated. You can also type the names yourself in **Target**, with `/` between them.
- **Videos and sounds**: a video you **embed** (`![[clip.mp4]]`, an `mp4`, `m4v`, `webm`, `ogv` or `mov` file; a width after the bar,
  `![[clip.mp4|480]]`, is the width of the player) is a **player** on the XWiki page, with its controls, and the file is attached to the page.
  The page names the download address of the file without the wiki's host name, so it works for whoever opens the page. A video that is only
  **linked** (`[[clip.mp4]]`), a file of another kind (`mkv`, `avi`) and every **sound** are **links** to the attachment; sounds have no
  player yet. A page you move or rename in the XWiki keeps the old download address, so its player no longer finds the file: move the note in the
  vault and push instead. In a wiki other than the main one a video is a link. The text after the bar (`![[clip.mp4|A clip]]`) is the
  video's **caption**: a video alone on its line shows it in italics below the player, like the caption of a picture; in a line of text, a list
  item, a table cell or a heading it follows the player in italics. A caption line you write below the video with the same words is shown once;
  another one is shown on a line of its own below it. A text that is only a size (`|300`) or the file name is no caption. A file link that has no text of its own is labelled with the file name (`talk.pdf`), not its folder in the vault.
- **The office's five templates**: while **Push notes of this vault to an XWiki** is ticked, **New note from template** has a
  group **XWiki** with **Enzyklopädie**, **Besprechungsprotokoll**, **Artikel**, **Einfache Seite** and **Technische Dokumentation**:
  the templates of the office's wiki, as Markdown notes that the XWiki add-on brings. Each notes its page layout in the property
  `xwiki-layout`, so the pushed page has the structure of the office's page. Example: choose **Technische Dokumentation**, name
  the note, pick the status (Entwurf, Review, Freigegeben or Archiviert), and fill in the properties Service, Servicekoordinator
  and Team (the table of the page) and the callout **Kurzbeschreibung**; then write the documentation below it, put the note in
  the home folder and **Push to the XWiki**. Edit a template with its pencil (your own copy is made; the circular arrow restores
  the original), or make templates of your own in `templates/notes/` ([[Templates]]). While the push is not ticked the menu has
  the line **XWiki templates: set up XWiki…**, which opens this page; the **×** beside it hides it on this computer.
- **Older settings still work**: a vault whose file has `"space": "Docs"` and no home folder reads as the whole vault and the target
  `Docs`; its pages keep their addresses, and the next push sends nothing again.
- **Which notes go**: the rules are those of the website ([[#Nothing is published unless you say so]]): all notes, folders,
  tags, exclusions that win, the private kinds only when ticked, nothing of a note that is not chosen. A note's own property
  `xwiki: true` or `xwiki: false` wins over the rules (`publish:` is the website's). A link to a note that is not pushed is only its text.
- **The password** is in the keyring, never in a file: the page puts it there, or on the command line
  `echo "the password" | shale publish xwiki --password-stdin`. Without a keyring, `SHALE_XWIKI_PASSWORD` is read for the run. A vault that pushed before the add-on has its password, its settings and its page versions taken over when it is opened.
  The kind of login is the setting `login` (`basic`, or `cookie`); neither the password nor the cookie is ever in the file.
- **Look first**: `shale export xwiki <folder>` writes the pages as files (`--dry-run` only lists them); `shale publish xwiki --dry-run`
  asks the server and says what would be made, changed, left alone and refused, and changes nothing.
- **Only some notes**: `shale publish xwiki --only "Projects/Plan.md"` pushes just that note and the pictures and files it shows (give `--only` once
  for each note, at most 1000, each the note's path in the vault). The other notes are not touched or asked about, and their marks in the file list
  stay as they were; links in the note to your other notes still become links. A path that is not a chosen note stops the command with exit code 1
  before anything is sent. `--dry-run` works with it.
- **A push never overwrites what somebody changed in the XWiki.** For each page Shale keeps the version the server
  gave it (in `.shale/sinks/xwiki/push.json`). A page that has another version now (a colleague edited it), that was deleted there, or
  that exists and was not made by Shale is **refused and listed** with who changed it and when; the other pages go on, and the
  command ends with exit code 3. To take Shale's version, delete that page in the XWiki. Nothing is read back from the XWiki into a note.
  If a sync changes that file while a push runs, Shale keeps the other version beside it (as `… (conflict <date> <time>).json`) before it writes the state of the push, and the result of the push names the copy.
  **One exception, for a page nobody really changed:** when the page has another version, but its title and its text on the server are
  **exactly** what Shale would send now (and its files are the ones Shale sent, each in its version), the version is simply taken over: nothing is
  sent, and the page counts as unchanged. That is what happens after somebody opened the page in XWiki's editor and pressed "Done" with nothing
  typed. A page with any difference at all, in the title, the text (also one space or one line end), the syntax or a file, stays refused.
- **Pages are written the way XWiki's own editor keeps them.** Opening a pushed page in the editor and pressing "Done" without typing makes no new
  version and no change in the text, so the next push does not see a foreign change. (Pages pushed by an older Shale are sent once more after the
  update, one version each.) An **empty callout** (`> [!note]` with no text) shows its type as its title, as Shale shows it, because an empty
  box is an error in the XWiki; an empty `[!gallery]` is left out. A size after the bar of a picture (`|120`, `|120x90`) is its width; of a
  video, sound or PDF it is no link text.
- **A file that is lost in the XWiki is sent again.** If somebody deleted a picture or file that Shale sent, or the XWiki keeps it
  without its content, the next push sends it again, and **Dry run** lists it. After every upload Shale downloads the file once
  and compares it, so a file that did not arrive intact is reported as a failed page and sent again next time. A page that is
  refused because it changed in the XWiki says which of the pictures and files were deleted or changed there.
  **A file counts as lost only when the XWiki answers 404 for the file itself.** A page marked *hidden* in the XWiki lists no file at all
  although they are there, so Shale asks for each file by its name: a hidden page whose files are all there is sent nothing, a file of it
  that the note no longer shows is **never deleted** (it is listed as "not deleted": the XWiki does not list it, so Shale cannot tell
  whether it is still the one it sent) on an older XWiki. A current XWiki gives the page and its files in one answer, also for a hidden
  page, so there a hidden page is handled like any other: its files are not sent again, and a hidden page whose only change is the hiding is taken over.
- **A page with pictures or files is one version in the XWiki.** Shale uploads each file as the XWiki's own editor does (the XWiki keeps it until the
  page is saved) and then saves the text and the files with one form post, so a page with two pictures has **one** new version, not three. After
  every such save Shale reads the page back: the title and text must be what it sent, the new version must be its own and the only one, and each
  file must be there with its content. Only then does it remember the page as pushed. If a colleague changed the page at the same moment, the XWiki
  keeps both changes (nothing is lost) and Shale tells you so, does not call the page its own, and refuses it at the next push until you have
  looked at it; a page that was made in the XWiki while Shale was sending it is reported with the versions where the other text is. A file a
  colleague replaced, or a file of the same name that Shale did not send, makes the page refused before anything is sent, and Shale looks at the files
  once more right before the save. A new page is saved so that the XWiki refuses it if somebody made a page of that name in the meantime (nothing of theirs is overwritten).
  Only the moment of the save itself stays open: if a colleague replaces a file in that very moment, the report names the file and says that his earlier content
  is kept in the history of that file in the XWiki, in the version the report names. When one version is
  not possible (a server that stores an upload at once, a text over the server's form limit, a file near the 50 MB limit, an answer that is not
  clear) nothing is written and the page goes the old way (the text, then one version for each file), with a line in the result. The files a note
  no longer shows are still deleted afterwards, each as a version of its own.
- **Deleted notes** leave their pages where they are; the command lists them ("stays in the XWiki"), it never deletes a page.
- **A picture or file a note no longer shows is deleted from its page**, after the page's new text was saved, and only
  when Shale sent it itself: a file a colleague attached is never touched, nor one that somebody replaced in the XWiki (it is
  listed as "not deleted"), and a page that was changed in the XWiki deletes nothing (it is refused, see above). A mermaid diagram
  that went is deleted like any picture; a changed one keeps its name and is replaced. **Dry run** lists what would be deleted and the
  push lists what was. If the XWiki refuses the delete (you may not delete there) that is one line of the report and the push goes on.
  Only files listed in `.shale/sinks/xwiki/push.json` can be cleaned up, so attachments left by an older Shale stay.
  A file whose name changed only in letter case (`pic.png` to `Pic.PNG`) or in how its characters are written goes up under the
  new name, and the old one stays, listed as "not deleted": some XWiki databases take both names for one file. If the XWiki shows
  both, you can delete the old one there.
- **Nothing is published or pushed while a folder of the vault cannot be read** (the drive fails, the share does not answer): its notes would look
  deleted. The message names the folder; try again when it can be read. A folder you have no right to read is only named in the result.
- **Only what the note no longer shows is deleted**: a file or diagram that the note still shows, or may show, but that a push leaves out stays in the
  XWiki as it was sent before: a file that is too large, hidden, a web page or a program, and a mermaid diagram that cannot be drawn (then no diagram
  picture of that page is deleted until every diagram is drawn again). A note that can only be sent as its plain Markdown deletes nothing. The result says
  why and lists each such attachment as "not deleted".
- **A file that is away is kept in the XWiki**: when a note still shows a picture or file that is not in the vault now (its folder is on a drive that is
  not connected, or the file cannot be read), the page is written without it, but the version sent earlier stays in the XWiki. The result says
  `Note.md: z_media/plan.pdf is not sent: it is not in the vault now`. Connect the drive and push again. To remove the file from the XWiki, take its link out of the note.
- **A file that a private note links is not sent, and one sent earlier is kept** (the same rule as for the website, see above): if a note that goes to the XWiki shows a picture or file that a private note (a mail, a ticket, a
  contact…) that does not go to the XWiki links too, the file is not attached and the page is written without it; the
  result says `Note.md: z_media/plan.pdf is not sent: a private note links it, or a note that cannot be read may link it`, once for each note and file, and never names the
  private note. The private note goes with its files when it goes to the XWiki itself (its kind is ticked and it lies in a home
  folder). A file that was sent earlier **stays in the XWiki** and is not deleted: the result lists it as "not deleted" and says that
  the note still shows it, that the XWiki still has the version sent earlier, and that you can delete
  it there if nobody should see it there, or publish the private note too. Shale does not delete it for you. A sink that is set to send
  the whole vault sends every file as before.
  A note may also **write the name** of such a file itself, where no link is read: in a front-matter property (`cover: z_media/plan.pdf`), in
  HTML (`<a href="z_media/plan.pdf">`), or anywhere in a note that Shale has to send whole because it cannot map it. The note is sent as
  you wrote it, and the result says `A.md: the page still holds the name of plan.pdf, which is not sent, in the property “cover”` (or `in HTML`,
  or `in the text of the note, which is sent as it is written`) once for each note, file and place, so that you can take the name out.
  If the XWiki add-on is older than Shale and cannot keep such a file, nothing is sent and the result says `Nothing was sent: this add-on is too old`: update the add-on, then push again.
  Before a delete Shale asks the XWiki's search which other pages show the file and keeps a file that one of them shows. The search
  index is filled a moment after a page is saved, and it lists only pages you may see, so a link that somebody made seconds ago, or on a page
  you cannot read, is not seen (the recycle bin below is the safety). If the XWiki has no search at all, the
  delete goes on; if the question fails for a passing reason (a server error, a timeout), the file is kept for that push, the report says so,
  and the next push asks again. A person who may see a page but not edit it gets "may not delete it (401)" in that line: the stock
  XWiki answers 401, not 403, for a missing right.
  **To get a deleted file back**, the XWiki has put it in its recycle bin: ask a wiki administrator to restore it there
  (the deleted attachments of the page), or attach the file again from your vault by pushing a note that shows it.
- **The file list shows where each note stands.** The notes of the home folder get a tinted row and a letter, so you do not
  have to read the colour alone:

  | Mark | Colour | Meaning |
  | --- | --- | --- |
  | none | none | sent, and nothing changed since |
  | **N** | green | only here, never sent |
  | **M** | yellow | changed since the last push |
  | **!** | red | changed in the XWiki by somebody else, so Shale did not send it |
  | **D** | red | the note is gone, but its page is still in the XWiki: a ghost row in its folder that you cannot open |
  | (dimmed) | grey | the publishing rules do not choose this note |
  | **-** | grey | the note has the push's property (`xwiki: true` or `false`) but lies outside every home folder, so it is never sent; the strip of the open note offers to move it in |

  A folder shows the strongest mark of the notes in it, in the order **!**, **D**, **M**, **N**, so a closed folder tells you
  to look inside; it is dimmed only when none of its notes is chosen. **N**, **M** and the dimming need no network and change
  when you save a note. **!** and **D** are what the XWiki said at the last **Dry run** or **Push**,
  and the line above the list says when ("Status of the XWiki as of 14:32"). A dry run is a cheap way to refresh them. The
  colours come from your theme, so they follow it in light and dark. A note outside the home folder shows nothing. The marks
  are read from `.shale/sinks/xwiki/push.status.json` in the vault, which every push and dry run writes beside the versions of the pages in `.shale/sinks/xwiki/push.json`.

  **Hover over a marked row** (a note or a folder) for one line that says what its colour and letter mean, for example "Only here,
  never pushed" or "Changed in the XWiki by someone else since your last push, so it is not pushed". For **!** and **D** the line
  ends with the time of the status ("as of 14:32"), because those two come from the last dry run or push. On a folder the line
  starts "The strongest state of its notes". A row with no mark has no such line.

  **The open note shows its state too.** When a note has a state with a colour (**N**, **M**, **!** or **D**), the properties
  at the top of the note (the front matter) are drawn on that colour, in the editor and in the reading view, so you see the state
  while you write. It follows a save at once: a note that was in sync turns yellow when you change it. A note that is in sync,
  not marked or dimmed keeps the ordinary background, and so does a note with no properties.

  ![[xwiki-states.webp]]
  ![[xwiki-states-light.webp]]
- **Unchanged pages are not sent again**, so the history of a page only grows when something changed. Pictures and files that
  the notes show are attached to the page; code, callouts (`info`, `success`, `warning`, `error` boxes), tables, lists,
  footnotes and links become what XWiki 2.1 has. What has none (a formula, a table's alignment) is written as plainly as it goes and
  listed with the command's warnings.
- **Footnotes nobody uses, and footnotes inside footnotes, are told.** A note that goes to the XWiki holds only the footnotes that
  a mark in the text leads to, so a definition no mark uses is not sent, and a footnote mark inside another footnote may not show on
  the page. The result says it with the footnote and its line, for example `footnote “3” (line 14) is not used and is not sent`
  or `footnote “2” is used inside footnote “1” (line 9): the page may not show it there`, and never with the words of the
  footnote. A mark that stands only in a comment, in code or in a formula does not count as a mark. A long list names the first five and counts the rest.
- **Comments are not sent.** What you write between `%%` and `%%` or between `<!--` and `-->` (also over several lines,
  in a list, a table, a heading or a footnote) stays in your vault: it is in no page, title, picture or list of files, and a
  diagram or a link inside a comment is sent as nothing. A comment sign in code stays as it is. A note whose comment is
  **never closed**, or that holds a `<!--` that nothing closes inside it (`<!-- a <!-- b --> c -->`), is not sent: the result says "is not sent" with the line where the comment starts, so you can close it
  or put the sign in code (an HTML comment that begins with `shale` or `dataflow:` counts as a comment here, and so does one in the properties of a note); the same line is the answer when you push only that note. In the properties, text after a space and `#` is a YAML comment and is not sent, so a value with a `#` in it needs quotes (`title: "Ticket #12"`). The page of a note that is not sent stays as it is in the XWiki, so a comment that an earlier push sent stays on it until the note can be pushed. A page that an earlier Shale (0.9.0) pushed with a comment is sent again, even when the note did
  not change, and the result says "a private comment was sent before" for it. **The XWiki keeps every old version of a page in its history**,
  so the comment can still be read there. To remove it, open the page's History in the XWiki, select the old versions that
  hold the comment and delete them. Deleting versions needs a right that an ordinary user may not have (in the XWiki's
  own manual it is an administrator's action): if the History has no delete button for you, ask the wiki's administrator.
- **A mermaid diagram is sent as a picture.** The office XWiki has no mermaid, so Shale draws every diagram it can draw (see
  [[Diagrams]]) while it pushes, in light colours on a white ground, and attaches it to the page as `mermaid-1.png`, `mermaid-2.png`
  and so on (the first, second diagram of the note), shown at its normal size with the diagram's title (or "Diagram 1") as its alt text. Nothing
  is saved in your vault, and the diagram's text does not go along: the note stays the source. The picture is remembered by the diagram's text, so on any computer a diagram
  you did not change is not sent again; one you changed replaces its file. A diagram Shale cannot draw stays a code block, and the
  command's warnings say why. `shale export xwiki <folder>` writes the pictures beside the pages.

## Page layouts and callouts for the XWiki

A note can ask for one of five **page layouts** in its front matter. Shale then writes the page around your text in the shape of
the office's templates; the layouts are fixed in Shale (a note cannot bring its own style or group markup, and a `(%` or `(((` you
type is only text):

| `xwiki-layout:` | Page |
| --- | --- |
| `simple` | The contents box first, then the note |
| `article` | A lead text on top, the note in a wide column, and a side column with the contents, an info box and the pictures that have a caption |
| `encyclopedia` | A side box with the title and the facts, a box with the contents, a lead text and the note |
| `minutes` | A summary box with the contents (from the second level), then the note; the `#` heading stays as the title of the meeting |
| `techdoc` | A table with `dokumenttyp`, `service`, `servicekoordinator`, `team` and `status`, a summary box, then the note |

Some **callouts have a place** in a layout: `[!lead]` is the lead text (article, encyclopedia), `[!infobox]` the side box (article,
encyclopedia) and `[!summary]` the summary box (techdoc). The first of each kind counts; in a note without that layout, or when it is
a second one, it is an ordinary callout. A `[!gallery]` callout that holds only pictures becomes a gallery.

Other front matter keys: `toc: true` puts a table of contents on top of a page with no layout (`toc-start: 2` starts it at the second
level), `xwiki-children: true` lists the child pages at the end, `xwiki-attachments: true` lists the attachments, `xwiki-grid: true`
gives every table of the page the wiki's grid style, and `xwiki-captions: true` makes the title of a picture its caption.
The captioned picture and the attachment list are plain XWiki text that works on every XWiki: a caption is the picture with an italic
line below it, and the list is the files Shale attached to the page as links, under the label "Attachments" (a page with none gets no
list). Only the child list is a macro (`children`); it comes with XWiki's default flavor, which a normal install has. A bare wiki
without the flavor shows "Unknown macro" in its place.

An example, an article with a lead, a side box and a captioned picture:

````markdown
---
xwiki-layout: article
---
# Quetzal

> [!lead]
> The resplendent quetzal lives in the cloud forests of Central America.

## Habitat

Cloud forests between 1,200 and 3,000 m.

![[quetzal.jpg]]
*Figure 1: A male in the canopy*

> [!infobox]
> **Region:** Guatemala, Honduras
````

A few more things the XWiki can show are written too: `<sub>` and `<sup>` for lower and raised text (other HTML stays text), a
term with `: definition` lines as a definition list, two spaces or a backslash at the end of a line as a line break, a picture with
its alt text and title, and `![[note]]` of a note that is pushed as that note's content inside the page. A code block of the language
`xwiki` is shown as code; Shale never writes raw XWiki markup from a note.

## The XWiki strip of a note

A note that goes to the XWiki (the vault's XWiki rules choose it, or it says `xwiki: true`, and it is in the home folder) shows a
small strip under its toolbars, headed by the name of the add-on,; with the export switched off, or for a note that is not chosen, there is none.

- Its **state letter and colour** are the ones of the file list: **N** (green) never sent, **M** (yellow) changed since the last push,
  **!** (red) changed in the wiki by somebody else, **D** (red) the page stays after its note is gone; nothing when it is in sync.
- **Check the connection** is the check of Settings.
- **Publish this note** sends this note alone, with the same checks and refusals as **Push to the XWiki** (a page that was changed in the XWiki since the last push is refused, never overwritten). The other notes are not sent and their marks stay as they are; links from this note to other notes still go to their pages. The result is shown as a message, and the strip's letter changes.
- **Open page** opens the page of the note in your browser; it is there once the note has been pushed, and only for an address on the server you set in Settings: an address on another server is never opened from here.
- **Update cookie** (login by browser session only) is described below.

A note that has the push's property (`xwiki: true` or `xwiki: false`) but lies **outside the home folder** is never sent. Its bar says
**Outside the home folder, not published** and has a button **Move into the home folder**, which moves the note there (with its property
as it is). With several home folders the button first shows a short list of them, each with its target, and moves the note into the one you choose.

The same actions are in the note's **⋯** menu, and each can be given a key in Settings → Keybindings (`note.sink_check`,
`note.sink_open`, `note.sink_cookie`; none has a key by default); **Publish this note** is in the menu too, and has no key yet. On the command line `shale push xwiki/push --only <note path>` does the same.

## The window before publishing

When you press **Publish this note**, or **Push to the XWiki**, Shale looks first at what the push would do, and opens a window **only when
there is something for you to decide**. If there is nothing, the push goes on as before.

- **Linked notes whose page is not up to date.** A note you publish links to published notes whose page is new, or older than the note.
  Each is listed with its state, and can be published along: tick it. Nothing is ticked for you. "Show changes" shows what would change.
- **Linked notes that are not published.** For each you choose: **tick it**, which writes `xwiki: true` into that note (an ordinary edit of
  the note, which you can undo) and publishes it with this one, and the links it has in turn are listed too; or leave it, and **the link is
  published as plain text, without a link**. The window says so in words, and **you confirm it** (the line "Publish 3 links as plain text").
  A link you confirmed once for the same note and target is not asked again; it stays in the list, folded. A note that says `xwiki: false`, is
  excluded by a rule or lies outside every home folder cannot be ticked; the window says why. Private notes (an e-mail, an event, a saved post,
  a ticket) are marked as private. A note you do not tick is not looked at in the XWiki at all.
- **Pages the XWiki refuses.** A page that was changed in the XWiki since Shale's last push, one Shale did not make, or one that was deleted
  there is shown with who changed it and when, and with **the text in the XWiki now on the left and what Shale would write on the right**.
  **Nothing is ticked.** Tick **Overwrite** only for a page you mean to replace: it is written only if it is **exactly as you saw it**; if
  anybody changed it since, nothing is written and the window shows it again. The version you overwrite stays in the page's history in the
  XWiki; the report names it so you can restore it there. A file a colleague replaced on the page is named and replaced with the page; a
  file they added is never deleted. A page with a text too large to show (over 256 KB) cannot be overwritten from the window: it has no tick, and the window says to merge the change in the XWiki by hand or to make the page smaller.
- **Not sent.** A note that Shale does not send now is listed here with the reason: its comment is never closed, a marker of your own
  version has no partner, or it is over the size limit. It cannot be ticked and it does not go. A link to it from a note that goes is
  published as plain text, which you confirm like the other plain-text links. The page it had in the XWiki stays as it was.

The button says what happens: **Publish 3 pages**, **Publish 3 pages, overwrite 1** (or **Overwrite 1 page** in the window the report opens
with **Overwrite in the XWiki…**). **Cancel** (or Escape) writes nothing: no page, no mark, nothing remembered. If a note was edited, or a page changed, while
the window was open, it is shown again instead of sent. A **push of everything** has no review before it (it would read every page twice); the
window then only asks about plain-text links, and **Overwrite in the XWiki…** of the report looks at the refused pages. If the review cannot be
made (no network, a refused login), the window says so: you can still publish, and no page is overwritten. If a note could not be read because of an error in Shale, nothing can be published: the window names the note, says so, and its button is off. There is no option and no setting that
overwrites on the command line; `shale publish xwiki` prints the links that would be plain text as warnings and publishes what the rules choose.

## Signing in with a browser session

If your XWiki sends you to a company sign-in page (single sign-on) you have no XWiki password, and the user name and password
login cannot work. Instead Shale uses the session your browser has after you signed in, as the browser itself does.

1. Sign in to the wiki in your browser as usual.
2. Open the browser's developer tools (F12), the tab **Storage** (Firefox) or **Application** (Chrome), then **Cookies** and
   the address of the wiki.
3. Copy the value of **JSESSIONID**, and of the cookies **username**, **password**, **validation** and **rememberme** if they
   are there.
4. In **Settings → Add-ons → Publishing → Push to an XWiki** choose **Browser session cookie**, paste them as
   `JSESSIONID=…; username=…` (a whole `Cookie:` line copied from the Network tab works too) and choose **Save the cookie**.
   Anything that is not a cookie, and any line break, is refused. On the command line:
   `echo "JSESSIONID=…" | shale publish xwiki --cookie-stdin`; without a keyring `SHALE_XWIKI_COOKIE` is read for the run.

**Update cookie.** When the session is over you do not need to find the settings page: choose **Update cookie** in the XWiki
strip of a note, next to the cookie field in Settings, or next to the "session has expired" message. A small window asks you to
*Paste the JSESSIONID from your browser*. A bare value (just the letters and digits), `JSESSIONID=…`, or a whole `Cookie:` line
all work; a bare value is taken as `JSESSIONID`. Shale puts it into the keyring only, checks the connection at once and says who
is signed in, or what is wrong. A session made of `JSESSIONID` alone ends when the XWiki ends it (usually after some hours of
no use, or when you sign out in the browser), and then you paste the new value the same way.

What to know:

- **The cookie is kept in the system's keyring only**, never in a file of the vault, and it is sent only to your wiki.
- **The session ends**: after a while the wiki signs you out (hours to days, the wiki decides). A check or a push then says
  *"The XWiki session has expired: sign in again in the browser and paste the new cookie"* and writes nothing. Sign in in the
  browser again and paste the new cookie.
- **Remember-me cookies keep you signed in**: when `username`, `password`, `validation` and `rememberme` are pasted too, the wiki signs
  Shale in again even after you sign out in the browser, until those cookies run out (about two weeks on a default XWiki). Paste only
  `JSESSIONID` if you want a session that ends when the wiki or you end it.
- **Treat the cookie like a password for the wiki**: anyone who has it can read and write in the wiki as you until the session
  ends (it is not your company password and opens nothing else). Share it with nobody and do not paste it into chats or tickets.

The site export leaves out the hidden check line of a note and your own versions between `<!-- shale: mine -->` and `<!-- /shale: mine -->`, and the result says how many ("3 of your versions were not exported"). To publish one of them, take it out of its two marker lines.
