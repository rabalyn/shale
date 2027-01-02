---
created: 2026-11-27T19:15:01+01:00
---
Save the web page you are reading, or just your selection, as a note in your vault, from a browser extension. Back to [[Start here]].

![[clipper-settings.webp]]

# What it does

- You click the toolbar button of the extension (or an entry of the page's context menu) and the page, or the text you selected, arrives in Shale as a Markdown note with its pictures. Shale does not have to be running: the page waits in a folder on this computer and is imported when Shale starts (see [[Background work]] for the "Importing saved web pages…" task).
- Nothing leaves your computer. The extension has no server: it hands the page to the Shale program on this computer through the browser's own way of talking to local programs (native messaging).
- It works in Firefox and in Chromium-based browsers (Chrome, Chromium, Brave, Edge, Vivaldi). It reads a page only after you click, never in the background.

# Installing it

Two parts, both needed:

1. **The extension.** Each release has two packages, `shale-web-clipper-<version>-chromium.zip` (Chrome, Chromium, Brave, Edge, Vivaldi) and `shale-web-clipper-<version>-firefox.zip`; the store listings are the way to install it when they exist. Without a listing: in a Chromium browser unzip the package, open the extensions page, turn on developer mode and choose **Load unpacked**; in Firefox open `about:debugging`, **This Firefox**, **Load Temporary Add-on** (Firefox forgets it when it quits). When it is installed, the extension opens its own settings page.
2. **The integration in Shale.** In **Settings → Web clipper** (a page of its own below **Add-ons**; the Web clipper is part of your browser and Shale, not an add-on), under **Browsers for the web clipper**, tick the browser. Shale writes one small file that lets that browser start Shale for the extension; nothing else changes, and unticking removes it. After moving or updating Shale, press **Update** next to the browser. On Windows Shale also writes a registry entry; Vivaldi reads the one of Chrome, so tick Chrome there.

The page also says how to get the extension. What the extension takes (the article or the whole page) and how it saves pictures are set in the browser, on the extension's own settings page, not in Shale. That page says **Shale connected** when it can reach Shale, and otherwise says what to do (usually: tick the browser in Settings → Web clipper).

# The four entries

The toolbar popup and the context menu have the same four entries:

- **Save page to vault** and **Save selection to vault**: the note is written at once, or shows the Import dialog, as you chose for the vault (see below).
- **Save page to Shale with Import dialog** and **Save selection to Shale with Import dialog**: always opens the Import dialog (see [[Import]]), where you change the folder, the tags and the file name by hand. Cancelling it discards that clip. A page whose note could not be written is kept, and the dialog asks for it again.

The popup shows where a save goes ("Saves to Notes, folder Clips") and what **Save to vault** will do. The first clip that arrives for a vault asks once whether to show the Import dialog for it; each vault keeps its own answer (**Settings → Web clipper → Show the Import dialog**).

**Firefox and Chrome differ in the context menu.** The two selection entries are greyed out in Firefox while nothing is selected, and hidden in Chromium-based browsers, which cannot grey an entry.

# Article or whole page

A page save takes either the **Article** or the **Whole page**; choose in the popup (under "A page is saved as") or on the extension's settings page ("What a page save takes"). The choice stays in the browser and is never sent to Shale.

- **Article** (the start value): the main content of the page, as the reader view of a browser shows it, found by Mozilla's Readability. The header menu, the breadcrumbs, banners, the author box, link cards to other guides, the footer and "Loading…" are not in the note. Notes and warnings, and folded sections, inside the article stay (below). When a page has no article (a page of pictures, say), the whole page is saved and the result says so: "Page saved. No article was found on it, so the whole page was taken."
- **Whole page**: everything the page shows, from its header to its footer.
- A **selection** is always what you selected, whichever you chose.

The result of a save says what it took: "Article saved.", "Page saved." or "Selection saved.". If a note starts with the same heading as the page's title, the title is written once. Readability guesses; when it guessed wrong, save the whole page. It looks at the page without its style sheets, so a menu that only a style sheet hides can be taken for text.

The same page saved in both ways, side by side (left the Article, right the Whole page):

![[web-clip-modes.webp]]

# Folds, notes and small pictures

- A **folded section** (`<details>` and an accordion whose button says it controls a hidden panel, like a FAQ) becomes a collapsible callout with its title, `> [!note]- Weapon DPS Scaling Details`, and its text inside, also when it is closed in the page. Hidden text that is not a fold (a hidden element, a menu, a popup, a navigation) is still left out.
- An **info box** (an `<aside>`, a box marked as a note, or a box that begins with an icon and a bold title and looks like a box) becomes `> [!note] Title`, or `> [!warning] Title` when its class, role or title says warning, caution, danger, alert, disclaimer, important, attention or error. The icon is not written.
- A **small picture** (drawn at most 64 pixels wide and 32 high, like a spell icon beside a link) is written as an embed with the size the page showed it at (the size after the bar, width `x` height, such as `18x18`), so it stays small instead of becoming a full-size picture; its alt text is not kept, because the form that Obsidian and Shale both read has no room for it. The same icon is one file in the media folder. Larger pictures are written as before.
- A **row of short items** that the page draws side by side (a stat priority such as Hit Chance, Expertise, Intellect with arrows between the items, or the breadcrumbs of a page) is one line, `Hit Chance › Expertise › Intellect` or `Home / WoW Forever / Shaman Guide`: the page's own separator when it has a text one (`/`, `›`, `→`), else ` › `. Only items of at most 40 characters (80 in breadcrumbs), 2 to 12 of them, with no paragraph, list or table inside. A list, a table, a column and paragraphs of prose are never joined, even when they are short; when in doubt the clipper does not join.

# Where clips go

**Settings → Web clipper** has the **clip vault** (one of the vaults Shale knows) and the **clip folder** in it. The clip folder is **relative to the vault's addons folder** (**Settings → Vault → Addons folder**, `addons` unless you changed it), so the default `Clips` is the folder `addons/Clips`; it is never the top of the addons folder. A clip's note goes to `<clip folder>/<year>/<month>/` of the day you clipped it (the name stays `YYYY-MM-DD <page title>`), and its pictures to `<clip folder>/data/<year>/<month>/<note name> files/`. It is a setting of this computer and is never written into a vault. The extension only shows what Shale says and can ask for a change on its settings page ("requested, Shale applies it when it runs"). A vault that Shale forgot stays the target and is shown as **missing**; clips wait until you pick another vault or open it again.

# What a clip contains

![[web-clip-note.webp]]

- The note starts with properties: `type: web-clip`, the address of the page (without its fragment and without query parameters that look like a token or a password), its title, the date and time, and `selection: true` for a selection. Then the title as a heading and the text.
- **Kept:** headings, paragraphs, links, lists, tables, code, quotes, bold and italic, line breaks, rules, folded sections and info boxes (as callouts) and pictures with their alt text. A video becomes its title, a link and its poster picture; the video file is never fetched.
- **Left out, always:** scripts, styles, frames, forms, text fields and everything typed into them (a password never leaves the browser), text that the page hides, and everything that is not on the list. A link that is not `http`, `https` or `mailto` becomes plain text, and the text of the page cannot add Markdown or wiki-link syntax of its own: only where it would (a `[[`, a `*`, a `#tag`, a list marker at the start of a line and the like) does the note get a backslash, so `8%`, `NEW!` and `0.017` stay as they are.
- **Pictures** are checked and written again by Shale into the clip folder's `data/` folder, in a folder named after the note, under a name made from the picture's content; SVG is never taken, a picture over 10 MB (or 40 MB for the whole page) stays a link. A picture that fails any check stays a link and the rest of the clip is saved; inside a link (a card with a picture and a title) it is left out and the link keeps its title.
- Shale itself never fetches anything from the page's site when it imports.

# Two image modes

Chosen on the extension's settings page, kept in the browser, never sent to Shale:

- **Readable images only** (the start value): pictures the extension can read without a special permission (the page's own, pictures the other site allows, pictures embedded in the page) are saved into your vault; every other picture stays a link.
- **All images**: the extension also fetches the pictures that the page showed, with your cookies, so pictures behind a login and on other sites are saved as well. The browser asks you for the permission to access all websites when you choose it; if you say no, the mode stays on readable images. You can take the permission back in the browser (Firefox: the add-on manager), and each save checks it again and uses readable images only when it is gone.

# What affects the result

- **Login state.** You save what your browser shows, so a page behind a login is saved as you see it; its pictures need the **All images** mode.
- **Lazy-loaded images.** A picture the page has not loaded yet (it waits until you scroll to it) is not saved: scroll through the page first.
- **Content from other sites.** Without **All images**, a picture from another site that does not allow it stays a link.

# Known limits

- Frames from another site (iframes), `canvas` drawings and closed shadow roots are not saved.
- A part of a page that the browser does not let the extension read is left out like these, and the note says that content was left out. When the whole page cannot be read, the extension says so ("The page could not be read: …") and saves nothing; it no longer says "The page gave nothing to save." for that.
- Browsers installed as **Flatpak** cannot reach Shale (a limit of the browser's sandbox), so the clipper does not work with them; Settings → Web clipper says so next to such a browser. **Firefox as a Snap** works through the desktop portal after you turn on `widget.use-xdg-desktop-portal.native-messaging` in `about:config` and restart Firefox; other Snap browsers are not tested.
- Form fields are never saved, but a keypad that shows its digits as ordinary text in a `<span>` is saved like any other visible text: do not clip a page that shows a code you must keep private.
- A clip that is too large for the browser's way of talking to Shale (64 MB) is sent without its pictures; a page that is larger still is refused.
- The spool folder holds at most 100 waiting clips; a clip over that limit is refused and the extension says so.

# Paste a web page as Markdown

Without the extension: copy a selection in a browser, then use the action **Paste as Markdown** (**Settings → Keybindings**, no key at first) in the editor. It uses the same list of kept elements; nothing is fetched and a picture stays a link (an embedded `data:` picture is saved). See [[Editor]].

# Settings and keys

The keys `clipper.vault`, `clipper.folder`, `clipper.rev` and the vault key `clipper.show_import_dialog` are in the [[Settings reference]]. The tick boxes are in **Settings → Web clipper**.
