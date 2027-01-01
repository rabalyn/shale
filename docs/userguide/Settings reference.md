---
features:
  - "Programs run confined"
created: 2026-11-16T18:29:35+01:00
---
Every setting you can change, its default, and where it lives. Back to [[Start here]]; how the
files work is in [[Vault settings]]. Open the Settings window with **Ctrl+,** or the settings
button of the ribbon; it has a tab per domain (Vault, Editor, Appearance, Drawings, Fonts, Calendar, Notifications, Search, Graph, Focus timer, Add-ons with a page below it for each add-on, the web clipper and the built-in Excalidraw, Feeds, Mail, Paperless, Publishing and Sync, then Import, Templates, Data, Updates, Help) and **Keybindings**, and the button
**Open settings file** at the top right (see below). The tab list is as wide as its longest name at any font size; drag its border to change the width, double-click the border to make it automatic again. Without the mouse: **Tab** to
the border, then **Shift+Left** and **Shift+Right**; **Tab** to the window's bottom right corner and **Shift+arrows**
resize the window.

Two files hold settings:

- **Global**: `~/.config/shale/config.toml` (this computer, all vaults). On Windows and macOS
  the program's config folder; the settings file tab shows the path.
- **Vault**: `<vault>/.shale/settings.json` (travels with the vault) and
  `<vault>/.shale/state.json` (session state; in a vault found in a cloud-synced or network folder it is
  kept in Shale's data folder instead, see [[Vaults in cloud and network folders]]).
- **This device only**: what you fold, star and switch off in the shape panel of a drawing, and its width, is
  `shape-panel.json` in Shale's data folder (see [[Drawings]]).

A value of the wrong shape in the file loads as its default; fields Shale does not know are kept.
The "Where" column says which window changes a value. The global file is meant to be edited
too: it is plain text with a description above every setting.

# The Vault and Editor tabs

![[settings-vault.webp]]

The **Vault** tab is the short page Settings opens on: the vault folder, whether the last vault is reopened at start, the button that closes the vault, the **addons folder**, the address books, the bibliography file (the `.bib` file that notes use for citations, see [[Editor#The bibliography of a thesis]]), the **media folder** (where Shale saves the files it makes for a note, [[Notes and links#The media folder]]), the **callout types** of the vault ([[Callouts#Your own types]]) and the **words for attendee lists** ([[Callouts#Attendee lists]]), the **fonts of the exports** and the check of file names for Windows and macOS.

The section **Addons folder** has one field: the folder of the vault below which every source keeps what it brings in, `addons` unless you choose another. It is a name below the vault, such as `addons` or `Sources/auto`, never the vault folder itself, `.shale` or `.git`, a full path, a drive (`C:`), a network path or a name with `..` in it, and not a folder whose name Windows or macOS cannot hold. A link (a symbolic link, on Windows a junction) in the way that leads out of the folder is refused too, each time the folder is used and not only when you type it. The name `shared` is reserved below the addons folder: no source folder may be called so (the field of a source refuses it), because `<addons folder>/shared/` is Shale's own place for a file that a cleanup kept for the notes that still link to it. The value is saved when you press Enter or leave the field; a value that is not allowed leaves the old one in place and the line under the field says why. How a source's folder is laid out, `<source>/<year>/<month>/` for the notes and `<source>/data/<year>/<month>/` for their files by the date of the item itself, is shown as the field's tooltip and under the field while you edit it. While a source already has a folder in the addons folder, a new name asks "Move the addons folder “addons” to “…”?": **Move** renames the folder with everything in it and updates every link to it, **Cancel** leaves the setting as it was; a folder of the new name that exists already is never merged, so the change is refused. The value is `addons_folder` in `.shale/settings.json`.

Under it the button **Move now** runs the one-time move of the source folders again, at once (the first time on this computer, Shale asks before it moves the folder of a vault: while that question is open, or was answered with Not now, the button is there and its click is the yes, see `addons_move_yes` below): the notes and files that a source (the chat archive, the mail and social import, the web clipper) left **outside** the addons folder go into it, each note to `<source>/<year>/<month>/` with its files in `<source>/data/<year>/<month>/<note name> files/`, and every link to them in the vault is updated. The move also runs by itself at every start (for a vault you said yes to), so what an older Shale wrote into an old folder is picked up, and what the last run could not move (a locked file, a name the target cannot hold) is tried again. The line beside the button says what the last run did. Notes whose links could not be rewritten are listed under it by path with the reason; they are tried again at every start and with the button, and block nothing. See [[Vault settings#Moving the sources into the addons folder]].

The section **Changes made outside Shale** is not a setting but a status line: whether the open vault is watched by the system (changes show up at once, with a check behind it at least once a minute) or checked every 3 seconds, and why (a network share, a watcher that could not start, a watcher that failed). When Linux has run out of inotify watches it names `fs.inotify.max_user_watches` and the command to raise it ([[Vaults in cloud and network folders]]).

The section **Trash** has the check box **Empty the trash after** and the number of days (`trash_empty_days`, 30 by default): the days of the vault's trash that are older are emptied for good. Turn the box off and Shale never removes anything from the trash. The trash itself is the **Trash** tab (the Trash icon of the sidebar, [[Notes and links#The trash]]), where **Empty trash now…** empties it at once after a question.

The section **Fonts of the exports** has three fields, **Text**, **Headings** and **Code**: the font of a PDF or LaTeX export for a note that names none (the properties `print-font`, `print-font-sans` and `print-font-mono`, see [[PDF#Fonts of an export]]). A value is a family name, a path to a font file of the vault (`fonts/Garamond.otf`) or, for the text, `sans`, `serif` or `mono`; the button beside a field lists the families Shale found. Under a field Settings says whether the font is found and where (the vault, an installed font, or "TeX Live, checked when exporting"), or why it cannot be used. **Look up fonts again** reads the installed fonts anew, for a font you installed while Shale runs; the vault's `fonts/` folder is read again by itself when its files change. The three values are `print_font`, `print_font_sans` and `print_font_mono` in `.shale/settings.json`.

![[settings-editor.webp]]

The **Editor** tab holds the settings of the editor (cursor, links, drawings, the formatting toolbar and its colours); the tables below say which key each one is.

# Finding a setting

![[settings-find.webp]]

**Where a service's settings are.** An add-on has one page, its own below **Add-ons** in the list on the left, and no second one at the top. The services still built into Shale have their pages there too: **Feeds**, **Mail**, **Paperless**, **Publishing** (the vault as a website) and **Sync** (git sync, the file history and the note about media outside the vault), together with the add-ons and the web clipper in alphabetical order. **Matrix** and **LaTeX** are the pages of those add-ons; **CalDAV** holds "Your other addresses", while **Calendar** (the calendars and the week start) stays at the top.

The field at the top of the Settings window (**Ctrl+F**, or **/** while no text field has the keyboard)
searches every setting of every tab and the actions of the Keybindings tab. Type a few words: a
setting is found by its name, by its description (the text above it in the settings file) or by the
name of its tab, a key action by its name or by its keys (`ctrl+h`, `F6`). Each result shows its
tab at the right. **↓** and **↑** (also Ctrl+J and Ctrl+K) choose, **Enter** or a click goes there:
the tab is shown, the page scrolls to the setting and a box pulses around it for two seconds. Where
animations are off, the box stands still for the same time. **Esc** closes the list, a second Esc
closes the window. A setting that is not shown at the moment (the font of one area while one font is
used for all) pulses the control that makes it appear instead.

On the Keybindings tab the field of the tab filters the list, and the switch **List** / **Keyboard** at its top shows the keys on a drawn keyboard instead (the same view as the Keymap tab), see [[Keyboard shortcuts]].

# The settings file

![[settings-file.webp]]

**Settings → Open settings file** opens `config.toml` in a tab of its own. It is not a note: it
is not in the file tree, not in any vault and not in the lists of recent files. Change a value,
and the file is saved a moment after you stop typing (or press **Ctrl+S** or **Save**) and the
setting is used at once. You can edit the file with any other program as well; Shale notices the
change within a second.

- Shale writes the whole file again when a setting changes, with the descriptions, so
  comments you add yourself do not stay. It never writes over a change that another program made
  to the file: it takes that change in first. A setting you changed in the window and another
  program changed in the file at the same time takes the file's value, and Shale tells you which
  one. A file that nothing was changed for stays as it is, comments included. Lists of entries, such as the calendars, accounts and known vaults, are merged entry by entry: a calendar you added in the window stays when another program changed another calendar. An entry changed in both places takes the file's version, and Shale tells you which one. While the file has an error, changes made in the settings window are not saved until the file is fixed; Shale says so. Settings Shale does not know are kept as they are.
- A line you delete takes its default. The cache settings take `"none"` for "forever" or "no
  limit".
- Text that is not valid settings is not saved: the file stays as it was, the settings in use stay,
  the tab keeps your text and says what is wrong. If you quit Shale while such text is still in
  the tab, it goes to the recovery folder as `settings/config.toml` and the next start tells you
  (as for notes that could not be saved). If another program leaves an error in the
  file, Shale keeps using the settings it has, tells you, and does not write over the file until
  it is valid again; a change you make meanwhile is written with the next save after it is valid.
  Changes that still cannot be saved when you quit go to the recovery folder as
  `settings/unsaved-settings.toml`, without passwords, and the next start tells you.
  If the file changed since you opened the tab, saving the tab does not write: it tells you, and
  **Save** then replaces that version, which Shale first keeps next to the file as
  `config.toml.conflict-<date>`.
- Passwords and tokens are not in the file: they are in the system keyring.
- An old `config.json` is turned into `config.toml` the first time this version starts; the old
  file is renamed `config.json.migrated`.

# Global settings (`config.toml`)

## Links and notes

| Key | Default | Where |
|---|---|---|
| `ctrl_to_follow` | off (a plain click follows a link) | Settings → Editor → Links |
| `new_notes_next_to_current` | off (new notes go to the vault root) | Settings → Editor → Links |
| `update_links_on_rename` | on (links, embeds and property links in other notes follow a rename or move) | Settings → Editor → Links |
| `auto_convert_canvas` | off (asks) | Settings → Drawings; or the tick in the canvas question |
| `cable_colours` | off | Settings → Drawings; or the button, menu or command in a drawing |
| `cable_colours_by_kind` | off (each cable its own colour) | the same |
| `cable_hues` | none (picture red, picture over twisted pair orange, network green, fibre cyan, audio blue, control violet, USB yellow, power brown, other grey) | Settings → Drawings: the colours of the kinds of cable |
| `file_sort` | `NameAsc` (file name A to Z); also `NameDesc`, `ModifiedDesc`, `ModifiedAsc`, `CreatedDesc`, `CreatedAsc` | the sort icon above the file list |

## Appearance and editor

| Key | Default | Where |
|---|---|---|
| `theme` | the table of the four keys below | The colours of the window: Appearance, "Theme" (see [[Themes]]) |
| `theme.name` | `"Shale"` | Appearance, "Theme": the theme by name, one of the built-in themes or a file of the themes folder (see [[Themes]]); an unknown name gives Shale |
| `theme.follow_system` | off | Appearance, "Follow the system's light or dark mode": with it on, `theme.light` or `theme.dark` is used instead of `theme.name`, by the mode of the system |
| `theme.light` | `"Catppuccin Latte"` | Appearance, "Light theme" (with follow system on) |
| `theme.dark` | `"Shale"` | Appearance, "Dark theme" (with follow system on) |
| `readable_width` | on | Appearance, "Readable line length" |
| `language` | `"system"` | Appearance, "Language": `"system"` (the language of the computer, English when Shale has none for it), `"en"`, `"de"`, or the tag of a file in the `i18n` folder next to the settings file (see [[Translating Shale]]); a change applies at once |
| `interface_size` | 100 (80 to 200) | Fonts, "Interface size": the size of the whole window in percent, on this computer; also Ctrl and + or −, or Ctrl and the mouse wheel (see [[Fonts]]) |
| `dark_canvas` | on | Drawings, "Dark drawing canvas" |
| `signal_tints` | on | Drawings, "Signal way tints in drawings" |
| `inline_images` | on | Appearance, "Show embedded images and players inside the editor" |
| `media_play_button_opacity` | 0.6 (range 0 to 1) | Settings → Appearance, "Play button over the artwork of a sound or video"; global config; the 100% and fullscreen buttons over pictures and videos use it too |
| `media_volume` | 0.8 (range 0 to 1) | the volume slider of any sound player; one volume for all players; global config |
| `media_libraries` | none (a list of `[[media_libraries]]` tables with `name` and `path`) | the library folders of this computer, for links like `![[@Videos/a.mp4]]` to media outside the vault; global config, not in the vault because the folder differs from computer to computer; Settings → Import, "Library folders" (a name and a folder per line, Add library, Remove); see [[Sounds and videos]] |
| `settings_tab_width` | left out (as wide as the longest tab name; 60 points at least, half of the window at most) | the border between the tab list and the page of the Settings window: drag it to set the width, double-click it to go back to automatic |
| `left_sidebar_width` | left out (260 points; 170 at least, 520 at most) | the border between the left sidebar and the notes: drag it to set the width; it is kept after a restart; "Reset layout" in the ribbon's menu goes back to the default |
| `right_sidebar_width` | left out (290 points; 200 at least, 560 at most) | the border between the notes and the right sidebar: drag it to set the width; it is kept after a restart; "Reset layout" goes back to the default |
| `addon_tree_width` | left out (about a third of the view; 240 points at least, and the reading pane keeps 320) | the border between the tree and the reading pane in the view of an add-on such as Zammad Tickets: drag it to set the width; it is kept after a restart |

## Fonts

One table, `fonts` (`[fonts]` in the file), in the settings file. Each area has a `family` (an installed font family such as
"DejaVu Sans"; left out: Shale's own font) and a `size` in points (8 to 48). Settings → Fonts shows them
(see [[Fonts]]). There is no setting for the list of fonts: it draws each entry in its own font,
loading the entries on screen once you stop scrolling.

| Key | Default | Where |
|---|---|---|
| `fonts.same_everywhere` | on | Settings → Fonts, "Use the same font and size everywhere"; on: `fonts.all` is used for every area and the tables of the single areas rest |
| `fonts.all` | Shale's font, 14 | Fonts, "Font and size" while the checkbox is on; the size is the one of dialogs and menus, the text of the editor is drawn 11 % larger (15.5 against 14), as it always was |
| `fonts.ui` | Shale's font, 14 | Fonts, "Dialogs and menus", with the checkbox off: dialogs, menus, sidebars and everything not listed below |
| `fonts.editor_raw` | Shale's font, 15.5 | Fonts, "Editor: raw markdown": the markdown text in the editor, and the raw lines around the cursor in the preview |
| `fonts.editor_rendered` | Shale's font, 15.5 | Fonts, "Editor: rendered text and reading view": the rendered lines of the preview and the reading view |
| `fonts.mail` | Shale's font, 14 | Fonts, "Mail" |
| `fonts.calendar` | Shale's font, 14 | Fonts, "Calendar" (the calendar view, the calendar of the right sidebar and the Calendar pane) |
| `fonts.social` | Shale's font, 14 | Fonts, "Feeds" (the Feeds tab and the Feeds pane of the right sidebar) |

Inside each of these tables: `family` and `size`. The old `font_size` of earlier versions became the
size of the two editor areas when you updated.
| `web_images` | off | Editor, "Load images from the web": on, an image written `![](https://…)` alone on a line loads when the editor preview or the reading view shows it; off, a box says where it comes from and a click loads that one image (EDIT-176) |
| `line_numbers` | on | Editor, "Show line numbers in the editor" |
| `date_prefix_new_notes` | on | Editor, "Date prefix for new notes": a note Shale makes (new note, red link, quick switcher, new drawing) is named `YYMMDD_name.md` with today's date; the title line shows the name without the prefix (see [[Editor]]); a note made in an address book never gets the prefix ([[Tags and people#People]]) |
| `properties_in_editor` | Folded | Appearance, "Properties in the editor": how the properties (the lines between the two `---` at the top of a note) show: `Folded` (one line), `Card` or `Raw` (all lines). In the editor `Folded` and `Card` start a note with its properties folded, `Folded` to a summary line and `Card` to the card of the reading view, `Raw` opens it unfolded (see [[Editor]]) |
| `properties_in_reader` | Card | Appearance, "Properties in the reading view": the same choice for the reading view; a card is made for the type of the note (see [[Reading view]]) |
| `properties_card_lines` | 8 | Appearance, "Longest properties card (lines)": the most lines of text the card of the properties is high, 3 to 40; a taller card is cut off in the editor (the ▸ / ▾ marker left of it shows all of it) and scrolls in the reading view |
| `numbered_headings` | on | Editor, "Number headings": `#` and deeper show 1, 1.1, 1.2 before their text; a note's front matter `numbered-headings: true` or `false` overrides it for that note (see [[Notes and links]]) |
| `format_toolbar` | on | Settings → Editor → Editing, "Show formatting toolbar above the text of a note" |
| `thesis_toolbar` | off | Editing, "Show thesis toolbar": the thesis bar (citations, references, labels, markers, parts, captions, the formula builder) under the formatting toolbar for every note; off, it still shows for a note with `bibliography:`, `thesis-part:`, `float-numbering:` or `latex-template:` in its properties, or on a tab switched on with the ⋯ menu ([[Editor#The thesis bar]]) |
| `toolbar_buttons` | unset (the standard row) | The "Choose buttons" list in the toolbar's ⋯: the names of the buttons kept in the row ([[Editor#Formatting toolbar]]) |
| `toolbar_size` | 110 | Editing, "Toolbar button size": the size of the toolbar's buttons in percent, 80 to 200 in steps of 10 |
| `link_preview_width` | 640 (at least 240, at most the window) | Vim, "Link preview size", the first number; also set by dragging the preview's edges |
| `link_preview_height` | 480 (at least 160, at most the window) | Editor, "Link preview size (Shift+K)", the second number; "Reset size" brings back 640 x 480 |
| `peek_hover_delay_ms` | 1000 (0 = off) | Editor, "Preview a link on hover": how long the pointer rests on a link to a note, or on an entry of a query block ([[Query blocks]]), until its preview opens, in milliseconds |
| `font_colours` | red, orange, blue, green, purple (`[[229,62,62], …]`, RGB, up to 8) | Editing, "Font colours": the swatches of the toolbar's font colour palette |
| `highlight_colours` | neon yellow, green, cyan, magenta (RGB, up to 8) | Editing, "Highlight colours": the swatches of the toolbar's highlight palette |
| `live_preview` | off | Editor, "Markdown preview in the editor"; the eye icon of the editor |
| `preview_raw_lines` | 0 (range 0 to 20) | Editor, "Raw lines around the cursor" |
| `table_cell_edit` | on | Editor, "Edit table cells in the grid"; a single table is switched by the button above the top right corner of its grid |
| `vim_mode` | off | Vim, "Vim-style editing" |
| `cursor_shape` | `bar` (`bar`, `bar_after`, `block` or `underline`; another word is `bar`) | Editor, "Cursor while typing": also vim's insert and visual mode |
| `normal_cursor_shape` | `block` (the same four words) | Vim, "Cursor in normal mode"; used only with Vim-style editing |
| `cursor_blink` | on | Editor, "Blinking cursor"; off keeps the cursor steady; on, it stands still after 10 s without input |
| `esc_cursor` | `stay` (`stay` or `step_back`; another word is `stay`) | Vim, "Esc from insert mode": where the cursor lands when Esc leaves insert mode, on the character after the typing or one back like Vim; used only with Vim-style editing |
| `keyboard_layout` | left out: the layout of your system, followed while you switch it on Windows, macOS and GNOME (Windows: the first keyboard layout of the user; macOS: the current input source; Linux: the KDE or GNOME setting, the X11 or console setting), else of your language, else `us` | Settings → Keybindings → Keyboard, the row Layout (and the Keymap tab): `us`, `uk`, `de` (German and Swiss German), `fr`, `es`, `it`, `nordic` or `us-intl`; written only when your choice differs from the default; it sets the labels of the keyboard drawing, see [[Keyboard shortcuts]] |
| `keybindings` | empty (the defaults of [[Keyboard shortcuts]]; macOS has other defaults for some actions) | Settings → Keybindings (the list, or the Keyboard view whose Change goes to a row of the list); only the actions you changed are stored; `global.keymap` opens the Keymap tab (Ctrl+Shift+Y) |

## Window and vault

| Key | Default | Where |
|---|---|---|
| `version` | the format version of the file (3) | written by Shale |
| `vault` | none | the vault opened last; Settings → Vault → Vault folder |
| `reopen_last_vault` | on (Shale opens the vault opened last at start, when its folder is there; off: it always starts on the start screen) | Settings → Vault → "Reopen the last vault at start" |
| `mcp_enabled` | off | Settings → Vault, "Let AI tools use Shale (MCP)": on, an AI tool that runs `shale mcp` can use Shale's commands as tools; the ones that change things ask you in the window each time ([[Command line]]) |
| `system_file_dialog` | on | Settings → Vault, "Use the system's file dialog": on, choosing a file or folder opens the dialog of the system first (the portal on Linux, the native dialog of Windows and macOS) and Shale's own picker only where there is none; off, Shale's own picker always (see [[Vault settings]]) |
| `vaults` | empty | the known vaults, the one opened last first: a `[[vaults]]` table each, with `name` and `path`; the start screen lists them. Shale adds a vault when it has opened it. An empty `name` becomes the folder's name. Replaces the old `recent` list, which is turned into `vaults` at the first start |
| `vaults.name` | the folder's name | what the vault is called in the list and in the window title; only on this computer, never in the vault |
| `vaults.path` | none | the folder of the vault, with symbolic links resolved |
| `show_left` | on | the left sidebar toggle of the ribbon |
| `show_right` | on | the right sidebar toggle of the ribbon |
| `forge_icon_placed` | off | set by Shale: the Forges icon was brought to the ribbon once, the first time the forge add-on was in use; it is not brought back after you take it off (the icon menu's **Restore Forges** does that) |
| `sidebars` | empty (default icons and layout) | dragging icons, see [[Window layout]] |
| `sidebars.ribbon` | empty: default order; `keymap` is the keyboard icon after Feeds, `unlinked` the Unlinked notes icon after it | drag the icons of the ribbon; `files`, `search`, `tags`, `mail`, `calendar` and `social` in this list and in `sidebars.right` at once are a copy (see [[Window layout]]) |
| `sidebars.right` | empty: one view with all panels | drag panel icons, and Files, Search, Tags, Mail, Calendar and Feeds (`files`, `search`, `tags`, `mail`, `calendar`, `social`), into views |
| `sidebars.hidden` | empty | right-click an icon: Remove / Restore |
| `right[].icons`, `right[].active`, `right[].weight` | per view: its icons, the shown icon, its share of the height (0 = equal) | the right sidebar's views |

(`right[].…` are the fields of each entry of `sidebars.right`.)

## Calendar

| Key | Default | Where |
|---|---|---|
| `calendars` | empty; each entry has `id`, `name`, `color`, `enabled`, `sync_minutes` (15 for a new CalDAV calendar) and its source (a local `.ics` file, or a calendar of an add-on, see the next row; a CalDAV entry with a URL, user name and password is what earlier versions wrote: it moves to the add-on at the start) | Settings → Calendar → Calendars… |
| `week_starts_monday` | on | Settings → Calendar, and the Calendars… dialog; the weeks of the graph's year rings start on this day too, and with Sunday week 1 is the week that holds 1 January |
| `calendar_own_addresses` | empty; for each CalDAV account, written `"user@host" = ["shared@example.com"]`, the other addresses of yours that invitations go to | Settings → Add-ons → CalDAV, "Your other addresses" (an event counts as declined only when every invited address of yours declined) |

## Mail ([[Mail]])

| Key | Default | Where |
|---|---|---|
| `mail_accounts` | empty; one entry per account, fields below | Mail view → Accounts… |
| `mail_sync_minutes` | 10 (0 = only with Sync) | Settings → Add-ons → Mail, and Accounts… |
| `mail_mark_read` | on | Settings → Add-ons → Mail, and Accounts…, "Mark as read when opened" |
| `mail_mark_read_secs` | 2 (0 = at once) | Settings → Add-ons → Mail, and Accounts… |
| `mail_undo_secs` | 10 (0 = send at once) | Accounts…, Sending, "Undo send" |
| `mail_encryption_consent` | none (nothing is decrypted); the date you typed the consent sentence | Accounts…, Encryption |

How long GnuPG keeps a passphrase is not a Shale setting: it is `default-cache-ttl` (default 600 seconds) and `max-cache-ttl` (default 7200) in GnuPG's `gpg-agent.conf`. Accounts…, Encryption, "Keeping the key unlocked" shows them and can change them with `gpgconf` (see Mail, "Keep the key unlocked").

Fields of each entry of `mail_accounts`, all in Accounts… (passwords and secrets are in the
system keyring, never in this file):

| Key | Default |
|---|---|
| `mail_accounts[].id` | made by Shale (letters, digits, `-`, `_`) |
| `mail_accounts[].name` | empty; what the account is called |
| `mail_accounts[].host` | empty (the IMAP server) |
| `mail_accounts[].port` | 993 (143 for STARTTLS) |
| `mail_accounts[].user` | empty |
| `mail_accounts[].auth` | `Password`; or `OAuth2` |
| `mail_accounts[].security` | `ImplicitTls`; or `StartTls` (there is no plain-text choice) |
| `mail_accounts[].oauth_provider` | `Google`; or `Microsoft`, `Custom` |
| `mail_accounts[].oauth_client_id` | empty (Shale ships none, you register your own) |
| `mail_accounts[].oauth_auth_url`, `mail_accounts[].oauth_token_url`, `mail_accounts[].oauth_scope` | empty; only for the Custom provider |
| `mail_accounts[].smtp_host` | empty (sending server) |
| `mail_accounts[].smtp_port` | 465 (587 for STARTTLS) |
| `mail_accounts[].smtp_security` | `ImplicitTls`; or `StartTls` |
| `mail_accounts[].from_name`, `mail_accounts[].from_address` | empty (the address defaults to the user name if it is one) |
| `mail_accounts[].signature` | empty |
| `mail_accounts[].server_stores_sent` | off (on for Gmail-like servers that keep sent mail themselves) |
| `mail_accounts[].user_agent_header` | off (privacy) |
| `mail_accounts[].pgp_key`, `mail_accounts[].smime_key` | empty (fingerprints of your GnuPG keys) |
| `mail_accounts[].sign_by_default` | off |
| `mail_accounts[].preferred_standard` | `OpenPgp`; or `Smime` |
| `mail_accounts[].notify_folders` | empty (the Inbox); a list such as `["INBOX", "Work"]` of the folders whose new mail the bell announces ([[Notifications]]); one empty name: none (the **Notify** box of each folder in Mail → Accounts… writes it) |

## Feeds ([[Feeds]])

| Key | Default | Where |
|---|---|---|
| `social_accounts` | empty | Feeds → Accounts… (secrets in the keyring; a Mastodon account also keeps `scopes`, the permissions its token was given: "read write" lets Shale like, boost and post) |
| `social_last` | none; the account and feed shown last | set by Shale |
| `social_replies` | off | the tick "Include replies from others" in the Import dialog |
| `social_check_minutes` | 5 (0 = never) | Settings → Add-ons → Feeds, and Feeds → Accounts… |
| `social_accounts[].post_language` | the language of the account's last post | kept by Shale: the next post of the account starts with it |
| `social_post_language` | the language of the system's locale ("en" without one); "" = none | Settings → Add-ons → Feeds → Post language: the language a new post in the feed view starts with (two-letter code) |

## Matrix ([[Chat]])

Matrix is an add-on: install it and switch it on in Settings → Add-ons ([[Add-ons]]). The settings below are on its own page there. While it is off, the page says so with a button that switches it on, the fields cannot be changed, and the accounts stay listed as not connected. Accounts, their stores and their sessions from before Matrix became an add-on are moved over by themselves at the first start of the chat ([[Chat#The Matrix add-on]]); the setting `chat_accounts` is read as before.

| Key | Default | Where |
|---|---|---|
| `chat_accounts` | empty | Settings → Add-ons → Matrix: the accounts that are signed in (Sign in, Sign out, Forget locally, Sign in again; Add demo account and Remove for the made-up one). Under each account: whether the device is verified, the key backup, **Verify this device…**, **Enter recovery key…** and **Your devices** (nothing of it is saved in the settings file: the recovery key is never stored, the SDK keeps what it needs in the account's encrypted store). The list holds the account's id, user ID and server only: the session (tokens, the passphrase of the encrypted local store) is in the system keyring, the store in Shale's data folder |
| `chat_accounts[].demo` | off | set by Add demo account: a made-up account that talks to no server |
| `chat_accounts[].archive_consent` | none | Settings → Add-ons → Matrix → Saving chats into the vault: when you typed the consent to store that account's decrypted chats as plain notes; without it nothing is saved or archived. Withdraw consent removes it (and stops the automatic archive) |
| `chat_accounts[].auto_archive` | empty | the rooms archived automatically (`room`, `since`, the time the archive starts from, and `attachments`, the room's own say on saving attachments: `true`, `false`, or absent for as the account); set from a room's ⋯ menu or its right-click menu in the room list, Stop in Settings → Add-ons → Matrix |
| `chat_archive_folder` | `Chat` | Settings → Add-ons → Matrix → Folder for saved chats: a folder **below the addons folder** (Settings → Vault, `addons` by default), so `Chat` is `addons/Chat` (an older value such as `Archive/Chat` was turned once into its last name, `Chat`, when this Shale first started); each account and room gets a folder in it, and a room's folder has the year and the month (`<YYYY>/<MM>/`) with one note per day (`<room> YYYY-MM-DD.md`); the files of a day go to `data/<YYYY>/<MM>/<note name> files/` of the same folder. A name that leaves the addons folder (`..`, a full path, a link that leads out) is refused, with the setting named, and nothing is saved |
| `chat_archive_attachments` | on | Settings → Add-ons → Matrix → Also save attachments of automatically archived rooms: the pictures and files of those rooms go into `z_media/` in the background (needs the consent of the account); a room's right-click menu → Save attachments can overrule it for that room |
| *(a line, no key)* | | Settings → Add-ons → Matrix → Deleted messages: "N deleted messages still have text of yours below them" with **Show**: the question of OWN-016 is read from your notes, so it also covers deletions that came from another device; what you answered Keep is remembered on this computer only (`questions.json` next to the queue of the purge, no text in it). |
| *(a line and a button, no key)* | | Settings → Add-ons → Matrix → Deleted messages: where the one-time search of the history for chat messages that were deleted earlier stands (found nothing, waits for your answer, "Not now", the synced history is left alone because rewriting it is off, done), with the numbers (messages, notes, commits, versions looked through); **Search again and ask** runs it again and asks. The state is kept on this computer only (`earlier.json` next to the queue of the purge, a word and numbers, never an id or a text), see [[Chat]] |
| `chat_hold_hours` | `24` | Settings → Add-ons → Matrix → Deleted messages → Keep chat notes out of the history for … hours: a note of a chat, and the files it links in `z_media/`, are not committed by the file history or by a git sync until they were unchanged for this long, so a message that is deleted meanwhile never reaches a history (0: off) |
| `chat_purge_synced` | off | Settings → Add-ons → Matrix → Deleted messages → Also purge deleted chat messages from the synced history (rewrites history and force-pushes): turned on by typing `I agree to rewrite the synced history`; each run is asked first and pushed with a lease; other devices follow when they sync; what a purge cannot reach is listed there and in [[Chat]] |
| `chat_archive_max_file_mb` | `250` | Settings → Add-ons → Matrix → Largest file saved by itself (megabytes): a larger file, or one of unknown size, is not saved by the automatic archive; save it by hand from its message |
| `chat_send_key` | `ctrl_enter` | Settings → Add-ons → Matrix → Sending → Send a message with: `ctrl_enter` (Ctrl+Enter, Cmd+Enter on macOS, sends; Enter adds a line) or `enter` (Enter sends; Shift+Enter adds a line); Enter never sends while an input method is composing. |
| `chat_send_undo_seconds` | `5` | Settings → Add-ons → Matrix → Sending → Undo window (seconds): how long a sent message waits on this computer so that Undo takes it back, 0 to 30, 0 = no wait. A message waits this long on this computer; Undo takes it back; Send now ends the wait |
| `chat_read_receipts` | `off` | Settings → Add-ons → Matrix → Sending → Read receipts: `off`, `private` or `public`; whether others see that you read a room. Off by default: nothing is sent, and the other clients' counts stay as they were. Applies to every account, for rooms opened afterwards |
| `chat_typing_notices` | off | Settings → Add-ons → Matrix → Sending → Tell the room while I type: off by default, nothing is sent while you type, not even the end of a notice. Applies to every account |
| `chat_exclude_insecure_devices` | off | Settings → Add-ons → Matrix → Sending → Exclude insecure devices when sending: encrypted messages go only to devices their owner has signed; off by default, as in Element X; also messages from devices that are not cross-signed are shown as unreadable; changing it ends the connection of the accounts and builds it again |
| `chat_preview` | on | Settings → Add-ons → Matrix → Sending → Show a preview below the box: the input box shows the message as other clients will show it; it can be switched off in the box too |

## Paperless ([[Paperless]])

These are the settings of the vault, kept in `.shale/settings.json` under `paperless`; the token is not among them (it is in the system keyring of this computer).

| Key | Default | Where |
|---|---|---|
| `paperless.url` | none (no server) | Settings → Add-ons → Paperless → Address: the address of the server, `https` (or `http` for a server on this computer); no user name, password, query or fragment, a trailing slash and a `/api` suffix are removed. Empty: no server |
| `paperless.aliases` | empty | Settings → Add-ons → Paperless → Other addresses: more addresses of the same server, up to 8, one per line; links to them are Paperless links too (preview, menu); **Rewrite Paperless links…** (shown when there are aliases) turns the links of an alias into links on the address, in this note or the whole vault |
| `paperless.prefix` | `d` | Settings → Add-ons → Paperless → Prefix: one to three letters or digits that follow `[[` (`[[d `) to ask the server (the search starts 250 ms after the last key, from two characters; see [[Paperless]]); not `p` (the people) |
| `paperless.pick` | `link` | Settings → Add-ons → Paperless → A picked document: `link` puts a link into the note, `download` saves the PDF in the vault; a note's front matter `paperless:` decides for that note |

## Zammad ([[Zammad]])

| Key | Default | Where |
|---|---|---|
| `addons.zammad.accounts` | empty | Settings → Add-ons → Zammad (its own page): the accounts, one table `[[addons.zammad.accounts]]` each (drawn from the add-on's manifest): `id` (the old account name for an account moved from an earlier version; the `zammad-account` of its notes), `name`, `url` (`https`, or `http` for a server on this computer), `folder` (the folder of the ticket notes below the addons folder, `Zammad-Tickets` for a moved account), `sync_on_start`, `sync_hours` (0: no regular sync), and the add-on's own fields: `queries` (a list of `name`, `text` and `paused`: without a query nothing is synced), `max_age_days` (0: no limit; only tickets last updated within this many days are synced, counted back from each sync; the shorter of it and the fetch window of Settings → Data counts; a `margin_days` of an older file is ignored and kept as it is), `ask_above` (2000, 0: never asks: a first sync of more tickets asks first), `max_file_mb` (25: a larger attachment is linked back to Zammad) and `extra_fields` (custom ticket attributes written as `zammad-<name>`). The token is **never** in the file: it is in the system keyring as `shale-addon/zammad/<account>/token`. |
| `addons.zammad.migrated` | set by Shale | `1` once Shale moved an install of the built-in Zammad to the add-on; leave it alone (a start without it moves what is left) |
| `addons.zammad.accounts[].user_id_field` | empty (the step is skipped) | the account's User ID attribute (Zammad): the attribute of a Zammad user that holds your organisation's user ID (a custom attribute of the user record, such as `employee_id`); the contact note gets it as `org-user-id`, and the matching tries it first; the property of your own contact notes that holds the same ID is not set here but on the own address book (`address_books[].id_property`, Settings → Vault → Address books) |
| `addons.zammad.sync-device` | not in the file until a Zammad account exists | in the vault's settings (`.shale/settings.json`, travels with the vault; an older version kept it as `zammad.sync-device` and Shale moves it when the vault is opened): the name of the one computer that syncs the add-on's accounts in this vault (Settings → Add-ons → Zammad, "Sync on this computer"); with `addons.zammad.last-sync` (the time of its last good sync) and `addons.zammad.salt` (the vault's salt of the pseudonyms of an anonymized ticket); the other computers show the name and never contact Zammad. |

The state of a sync (which query is seeded, the cursor of a seed that stopped, the start time of the last good run) is not a setting: it is kept per vault and account in Shale's data folder, `zammad/`, and removed with the account.

## NetBox ([[NetBox]])

| Key | Default | Where |
|---|---|---|
| `addons.netbox.accounts` | empty | Settings → Add-ons → NetBox (its own page): the accounts, one table `[[addons.netbox.accounts]]` each: `id`, `name`, `url` (`https`, or `http` for a server on this computer; a path below the host is kept) and the types to search, `search_devices`, `search_virtual_machines`, `search_ip_addresses`, `search_prefixes`, `search_vlans`, `search_sites`, `search_locations` (on) and `search_racks`, `search_circuits`, `search_clusters`, `search_tenants` (off), and `custom_fields`, up to five tables `[[addons.netbox.accounts.custom_fields]]` with the `name` of a custom field to search (none). The token is **never** in the file: it is in the system keyring |
| `addons.netbox.link_prefix` | empty (`n`) | Settings → Add-ons → NetBox → Prefix after [[: one to eight letters or digits; a prefix that Shale or another add-on has is not used |

## Immich ([[Immich]])

| Key | Default | Where |
|---|---|---|
| `addons.immich.accounts` | empty | Settings → Add-ons → Immich (its own page): the accounts, one table `[[addons.immich.accounts]]` each: `id`, `name`, `url` (`https`, or `http` for a server on this computer; a path below the host is kept) and `search_content` (on: also search by what is in the picture). The API key is **never** in the file: it is in the system keyring |
| `addons.immich.link_prefix` | empty (`i`) | Settings → Add-ons → Immich → Prefix after [[: one to eight letters or digits; a prefix that Shale or another add-on has is not used |
| `addons.immich.picture_size` | `2048` (`original`, `1024`, `2048`, `4096`) | Settings → Add-ons → Immich → Size of a downloaded picture: the longest side of the saved picture, or the original; can be changed for one pick |
| `addons.immich.picture_location` | `remove` (`keep`, `remove`) | Settings → Add-ons → Immich → Location of a downloaded picture: whether the saved picture keeps the place where it was taken; can be changed for one pick |

A link source whose finds can be downloaded ([[Notes and links#Suggestions while you type]]) may also have the settings
`addons.<name>.picture_size` (`original`, `1024`, `2048` or `4096`; `2048` when unset) and `addons.<name>.picture_location` (`keep` or
`remove`; `remove` when unset), on its page in Settings → Add-ons: what a download starts with.

## Search ([[Search and pickers]])

![[settings-search.webp]]

| Key | Default | Where |
|---|---|---|
| `search` | the group of the six keys below | Settings → Search |
| `search.prefix_notes` | `f` (one letter: `f:banana` looks in notes only) | Settings → Search, "Prefixes", Notes |
| `search.prefix_mail` | `m` (one letter: `m:banana` looks in mail only) | Settings → Search, "Prefixes", Mail |
| `search.prefix_posts` | `s` (one letter: `s:banana` looks in posts only) | Settings → Search, "Prefixes", Posts |
| `search.prefix_chat` | `c` (one letter: `c:banana` looks in the loaded chat messages only) | Settings → Search, "Prefixes", Chat |
| `search.hit_display` | `follow` (`follow`, `raw` or `rendered`: how the lines of notes that a search found are drawn; `follow` is rendered while the Markdown preview is on or the open note is in the reading view, raw otherwise; any other word reads as `follow`) | Settings → Search, "Hits of notes" |
| `search.advanced` | `false` (`true` shows the query as text instead of rows in the gear filter form of the search; set by the **Advanced** switch of the form, the same in the sidebar, the picker and the boards; a query that does not fit the rows is shown as text whatever this says) | the **Advanced** switch of the filter form (gear next to the search box) |
| `search.sources` | `["notes", "mail", "posts", "chat"]` (the sources a query without a prefix looks in and lists; an empty or unknown list means all four) | Settings → Search, "Sources", and Shift+click on a source button above the results |

The three letters must differ, and no combination of them may spell a field of the mail or post search (`to`, `in`, …); letters Shale
cannot use are shown with the reason in Settings → Search, and read as `f`, `m`, `s` when they are in the file.

## Graph ([[Graph and backlinks]])

The tab **Graph** (Settings → Graph; the three dots of a graph and the line **Numbers: Settings → Graph** in its filter open it) holds the colour of each note type (a row for every `type:` value of your notes too, an add-on's that is off dimmed) and the numbers of the graph that are settings, not a filter. The years, the months and the notes the graph leaves out stay in the filter of the graph itself. The search of the dialog finds every row.

| Key | Default | Where |
|---|---|---|
| `note_type_colours` | empty (not in the file while empty; one `[[note_type_colours]]` table per type you gave a colour: `id` is the type, `person`, `note`, `drawing`, `board`, `mail`, `event`, `clipping`, `chat`, `missing`, `other`, or `<add-on id>/<type id>` for the type of an add-on, and `colour` is `[red, green, blue]`; kept on this computer, with the theme, not in the vault) | Settings → Graph, "Colours of the note types": a colour picker and **Reset** for every type |
| `graph_filter` (vault) | `limit_links` on, `limit_over` 20, `limit_keep` 10, `top` 10 (see Vault settings below) | Settings → Graph, "Links of a busy note" and "Most linked notes" |

**Colours of the note types.** A `type:` value of your notes that no type of Shale or an add-on knows is a type of its own, listed under its own name (at most 200 values of at most 64 characters); its colour is one of the ten slots chosen by a fixed hash of the value, so it does not change when other types come and go. The colour mode of a graph view (Off, Type, Age) is not a setting: it is part of the view and saved in its file under `.shale/graphs/`. Until you choose one, a type has the colour of the colour scheme: ten colours, worked out for every scheme, light or dark, so that each reads against the background (contrast of at least 3) and the first eight can be told apart with the usual kinds of colour blindness. A colour you choose wins in every scheme; **Reset** brings the colour of the scheme back. Add-ons can add types (see [[Add-ons]]); a type of an add-on that is off is not listed, its notes count as **Other**, and the colour you chose for it comes back with the add-on.

## Templates ([[Templates]])

| Key | Default | Where |
|---|---|---|
| `templates.folder_rules` | none (the `templates` object in `.shale/settings.json`, so the rules travel with the vault: a list of `{"folder": "Work/Projects", "template": "Project"}`; `folder` is written with `/` and empty means the whole vault, `template` is the template's path below `templates/notes/` without `.md`, or `<add-on id>/<id>`) | Settings → Templates, "Folder rules": a note you make in a folder with Ctrl+N or New note starts from the template of the nearest rule, and a rule covers the folders inside it; a rule whose template is gone does nothing and says "template not found". An older Shale keeps the key and ignores it |
| `templates.examples` | none (a button, not a setting of its own: **Add the example templates** writes the example files missing below `templates/notes/New notes/`, `Drop-in/` and `Capture/`, and the two ticks next to it add entries to `templates.folder_rules` and to `address_books` of `.shale/settings.json`; a new vault is made with the same files and entries, and `address_books` as `[{"name": "Addressbook", "folder": "Addressbook"}]`) | Settings → Templates, "Add the example templates": files that are there are skipped, nothing is overwritten, a folder that has a rule keeps it, and an existing book is not changed. A vault with no `address_books` and no `people_dir` still reads its people from `Adressbuch` |
| `dismissed_hints` | none (the ids of the hints you dismissed for good on this computer) | Settings → Templates, "Dismissed hints" (the section is there only when a hint was dismissed; "Show again" takes one out); global config |
| `addons_move_yes` | none (not in the file while empty: Shale asks before it moves the source folders of a vault for the first time); the full paths of the vaults you said yes to on this computer | the question "Move the source folders into the addons folder?" (Move), or Settings → Vault, Move now; global config, never in the vault. Remove a path and Shale asks again at the next start. Without a yes, the chat archive, the mail and social import, the web clips and the add-ons write nothing into the source folders of that vault (ADDON-041) |

The same page lists the **template problems**: the template files that cannot be used, and the rules that name a missing template.

## Import ([[Import]])

| Key | Default | Where |
|---|---|---|
| `outside_files` | `"Ask"` (`"Copy"`, `"Link"`) | Settings → Import, "Files from outside the vault": what a `[!` pick or an import does with a picture, PDF, sound or video that is not in the vault: ask, copy it into `z_media/` or link it where it is; pasted files are copied without a question, except with `"Link"` (a pasted path always asks); the start value of the Copy / Link choice in the Import dialog (Ask starts at Copy); other files are always copied; global config; see [[Sounds and videos]] |
| `docx_import` | off | Settings → Import, "Import Word files as notes (needs pandoc)"; global config |
| `import_header_list` | off | Settings → Import, "Header list in the note body" (e-mails, events and saved posts); the start value of the box of the same name in the Import dialog |
| `import_skip_signatures` | on | Settings → Import, "Skip signatures": the start value of the box of the same name in the Import dialog; the signature files of signed mail and the pictures of signature blocks start unticked, and the signature text of the mail and of the mails it quotes is cut |
| `import_leave_out_quoted` | off | Settings → Import, "Leave out quoted mails": the start value of the box of the same name in the Import dialog; an imported e-mail keeps only the text its sender wrote, not the earlier mails it quotes |
| `pandoc_path` | empty (search `PATH`, then `/opt/homebrew/bin`, `/usr/local/bin`, `/usr/bin`, and on Windows `%LOCALAPPDATA%\Pandoc` and `%ProgramFiles%\Pandoc`) | Settings → Import, "pandoc program" (the Word export looks for pandoc the same way) |

To set it up: install pandoc (Linux `sudo pacman -S pandoc-cli` or `sudo apt install pandoc`, macOS `brew install pandoc`,
Windows `winget install JohnMacFarlane.Pandoc`), tick the box and press Check again. The export of a note to Word (the note's ⋯ menu) needs pandoc too, but not the box.

## Web clipper ([[Web clipper]])

Settings → Web clipper → "Browsers for the web clipper" is not a setting of the file: it writes (or removes) one small manifest per browser, `app.shale.clipper.json`, in the folder
that browser reads native-messaging hosts from, and on Windows a registry value that names it. See the limits for Flatpak and Snap browsers in the settings window.

The clip target: where web pages saved with the browser extension become notes. One table, `clipper` (`[clipper]` in the settings file); global,
never written into a vault. Settings → Web clipper (its own page below Add-ons; it was in Settings → Import) changes it, and so does the browser extension (it only asks, and Shale applies the request). The settings that exist only in the browser, the image mode and its permission for all websites, stay in the extension and are never sent to Shale (see [[Web clipper]]).

| Setting | Default | What it does |
| --- | --- | --- |
| `clipper.vault` | left out (the vault opened last) | the folder of the clip vault, one of the known vaults, picked in the Settings window by the vault's name; a vault that Shale forgot (Close) stays set and is shown as "missing", and clips wait until another is picked or the vault is known again |
| `clipper.folder` | `Clips` | the folder in the clip vault, **relative to its addons folder** (so `addons/Clips`; an older nested value was turned once into its last name when this Shale first started); no `..`, no drive; an empty field (or `/`) is the default folder, never the top of the addons folder; changed when the field is left |
| `clipper.rev` | 0 | counts every change of the clip target; the browser extension asks for a change with the number it last saw, and a request on an old number is dropped |
| `clipper.show_import_dialog` | on (until the first clip of the vault asks) | in the clip vault's own settings file, not in `config.toml`; Settings → Web clipper, "Show the Import dialog" (changeable while the clip vault is the open vault): on, a page saved with Save to vault opens the Import dialog, where the folder, the tags and the file name can be changed; off, it is written at once. Save to Shale with Import dialog always opens it. The first clip for a vault that has no answer yet asks the question once |

## LaTeX ([[PDF]])

Settings → Add-ons → LaTeX is the table `[tex]` in the settings file. The page needs the LaTeX add-on (Settings → Add-ons) for its test and for the template sets; without it the page says so and has a button to the add-on's page.

| Key | Default | Where |
|---|---|---|
| `tex` | the group of the two keys below | Settings → Add-ons → LaTeX |
| `tex.engine` | `Auto` (the TeX Live that Shale installs when it is there, else the `lualatex` of your computer when it is new enough and has all the packages); `System` (the `lualatex` of your computer); `Managed` (the TeX Live that Shale installs) | Settings → Add-ons → LaTeX, "TeX to use" |
| `tex.repository` | `https://mirror.ctan.org/systems/texlive/tlnet` (the TeX Live repository the install and the update download from) | Settings → Add-ons → LaTeX, "Download address" |

The template sets of the vault ([[PDF]], "LaTeX export: template sets") have a settings file of their own each, `templates/tex/<set>/settings.toml`, which lives in the vault and not in the settings file of Shale:

| Key | Default | Where |
|---|---|---|
| `accent` | `9c` for the TU Darmstadt set, `4` for the Hochschule Hannover sets (the faculty: 0 grey, 1 to 5 the faculties I to V, 6 central units), empty for sets that have no accent, such as the KOMA-Script thesis set (the accent colour of the templates, or what the set calls it) | `settings.toml` of the set, the guided setup (a list of the set's own choices, such as the faculties, when it has one) |
| `language` | `en` (or `de`) | `settings.toml` of the set, the guided setup |
| `department` | empty (used when a note gives no department) | `settings.toml` of the set, the guided setup (Settings → Add-ons → LaTeX → Set up LaTeX export…) |
| `author` | empty (used for the author field when a note gives none) | `settings.toml` of the set, the guided setup |
| `logo` | none, set by Settings → Add-ons → LaTeX → Template sets → Choose logo… | `settings.toml` of the set |
| `department_logo` | none, set by Settings → Add-ons → LaTeX → Template sets → Choose department logo… (cleared by Remove department logo); the logo of your department, shown under the TU logo | `settings.toml` of the set, the guided setup (logo step) |
| `citation_style` | empty (`authoryear`); `authoryear` in the KOMA-Script thesis set | `settings.toml` of the set |
| `table_caption`, `figure_caption` | empty (tables above, figures below); `above` and `below` in the KOMA-Script thesis set | `settings.toml` of the set |
| `font`, `font_sans`, `font_mono` | empty (the template's fonts); `XCharter` and `Roboto` in the KOMA-Script thesis set | `settings.toml` of the set |

## Notifications ([[Notifications]])

Settings → Notifications is the table `[notifications]` in the settings file: one table per source that notifies (Tasks, Calendar, Feeds, Mail and the Focus timer).

| Key | Default | Where |
|---|---|---|
| `notifications` | the group of the keys below | Settings → Notifications |
| `notifications.tasks` | the group of the two keys below | Settings → Notifications, "Tasks due" |
| `notifications.tasks.enabled` | `true` | Settings → Notifications, the box of "Tasks due" |
| `notifications.tasks.min_minutes` | `0` (every item at once; 0 to 1440) | Settings → Notifications, "at most every N minutes" |
| `notifications.calendar` | the group of the two keys below | Settings → Notifications, "Calendar reminders" |
| `notifications.calendar.enabled` | `true` | Settings → Notifications, the box of "Calendar reminders" |
| `notifications.calendar.min_minutes` | `0` (every reminder at once; 0 to 1440) | Settings → Notifications, "at most every N minutes" |
| `notifications.feeds` | the group of the two keys below | Settings → Notifications, "Feeds" |
| `notifications.feeds.enabled` | `true` | Settings → Notifications, the box of "Feeds" |
| `notifications.feeds.min_minutes` | `60` (0 to 1440) | Settings → Notifications, "at most every N minutes" |
| `notifications.timer` | the group of the two keys below | Settings → Notifications, "Focus timer" |
| `notifications.timer.enabled` | `true` (the end of a phase of the focus timer is notified; a skip is not) | Settings → Notifications, the box of "Focus timer" |
| `notifications.timer.min_minutes` | `0` (every phase end; 0 to 1440) | Settings → Notifications, "at most every N minutes" |
| `notifications.mail` | the group of the two keys below | Settings → Notifications, "New mail" |
| `notifications.mail.enabled` | `true` | Settings → Notifications, the box of "New mail" |
| `notifications.mail.min_minutes` | `15` (0 to 1440) | Settings → Notifications, "at most every N minutes" |
| `notifications.chat` | the group of the two keys below | Settings → Notifications, "Chat messages" |
| `notifications.chat.enabled` | `true` | Settings → Notifications, the box of "Chat messages" |
| `notifications.chat.min_minutes` | `5` (0 to 1440) | Settings → Notifications, "at most every N minutes" |
| `notifications.system` | `background` (`off`; `background` = only while Shale's window does not have the focus; `always`) | Settings → Notifications → System notifications |
| `notifications.popup_width` | `360` (at least 260, at most the window) | Settings → Notifications → Size of the bell's window, the first number; also set by dragging the window's edges |
| `notifications.popup_height` | `460` (at least 240, at most the room above the bell) | the second number |
| `notifications.message_seconds` | `8` (2 to 60; `0` = until I close them) | Settings → Notifications → How long messages stay |
| `notifications.sounds.tasks` | the group of the three keys below | Settings → Notifications → Sounds, "Tasks due" |
| `notifications.sounds.tasks.sound` | `none` (`none`, `chime` or `file`) | the list of "Tasks due" |
| `notifications.sounds.tasks.sound_file` | none (the audio file of `file`; without it the chime plays) | Browse… of "Tasks due" |
| `notifications.sounds.tasks.volume` | `0.6` (0.0 to 1.0) | the slider of "Tasks due" |
| `notifications.sounds.calendar` | the group of the three keys below | Settings → Notifications → Sounds, "Calendar reminders" |
| `notifications.sounds.calendar.sound` | `chime` (`none`, `chime` or `file`) | the list of "Calendar reminders" |
| `notifications.sounds.calendar.sound_file` | none (the audio file of `file`; without it the chime plays) | Browse… of "Calendar reminders" |
| `notifications.sounds.calendar.volume` | `0.6` (0.0 to 1.0) | the slider of "Calendar reminders" |
| `notifications.sounds.feeds` | the group of the three keys below | Settings → Notifications → Sounds, "Feeds" |
| `notifications.sounds.feeds.sound` | `none` (`none`, `chime` or `file`) | the list of "Feeds" |
| `notifications.sounds.feeds.sound_file` | none (the audio file of `file`; without it the chime plays) | Browse… of "Feeds" |
| `notifications.sounds.feeds.volume` | `0.6` (0.0 to 1.0) | the slider of "Feeds" |
| `notifications.sounds.mail` | the group of the three keys below | Settings → Notifications → Sounds, "New mail" |
| `notifications.sounds.mail.sound` | `none` (`none`, `chime` or `file`) | the list of "New mail" |
| `notifications.sounds.mail.sound_file` | none (the audio file of `file`; without it the chime plays) | Browse… of "New mail" |
| `notifications.sounds.mail.volume` | `0.6` (0.0 to 1.0) | the slider of "New mail" |
| `notifications.sounds.chat` | the group of the three keys below | Settings → Notifications → Sounds, "Chat messages" |
| `notifications.sounds.chat.sound` | `none` (`none`, `chime` or `file`) | the list of "Chat messages" |
| `notifications.sounds.chat.sound_file` | none (the audio file of `file`; without it the chime plays) | Browse… of "Chat messages" |
| `notifications.sounds.chat.volume` | `0.6` (0.0 to 1.0) | the slider of "Chat messages" |
| `notifications.dnd` | the group of the five keys below | Settings → Notifications → Do not disturb |
| `notifications.dnd.manual` | `false` | the box "Do not disturb now", the box in the bell's list, Ctrl+Shift+A |
| `notifications.dnd.schedule` | `false` | the box "Do not disturb every day from" |
| `notifications.dnd.from` | `"22:00"` (local time; later than `to`: it crosses midnight) | the first time field |
| `notifications.dnd.to` | `"07:00"` | the second time field |
| `notifications.dnd.calendar_breaks_through` | `false` | the box "Calendar reminders break through" |

A chat room's notification mode (all messages, mentions and keywords only, mute) is not a setting of Shale: it is part of your Matrix account (its push rules), changed in the **⋯** menu of a room or in the room list's context menu (see [[Chat]]).

Which folders notify is set per mail account: `mail_accounts[].notify_folders` (see [[Mail]]).

The list of recent notifications is not a setting: it is `notifications.json` in Shale's data folder (this computer, all vaults).

## Add-ons ([[Add-ons]])

Settings → Add-ons lists the add-ons that come with Shale and switches them on and off; the list of the ones that are on is a global setting, and what a
vault uses and has allowed is kept in the vault's own file. **Each add-on has its own page** below Add-ons in the tab list, in the order of the names (the page of
an add-on that is off or not installed is dimmed, and says how to turn it on): its settings, its accounts and the pushes of its sinks are on that page, and the
Add-ons page has a link **Open the page of …** for each add-on. The search finds a setting on its page. An add-on that brings an importer (the DokuWiki add-on) has its import form on its page too: **Read from**, **Into a new folder**, the import button and **Cancel**, as the Import dialog's button opens them (nothing of it is stored: naming the new folder is the permission for that one import). Moving a setting to a page changed no key of the settings file.

| Key | Default | Where |
|---|---|---|
| `enabled_addons` | empty (not in the file while empty: every add-on is off); the ids of the add-ons that are on, such as `["zammad"]`; the id of an add-on that is not installed stays | Settings → Add-ons, the box of each add-on |
| `requires` | empty (not in `.shale/settings.json` while empty); the ids of the add-ons this vault uses, sorted, written when an add-on is first started for the vault and read when it opens | written by Shale; shown as "Needed by this vault" in Settings → Add-ons when one is missing or off |
| `addons.<id>.<name>` | the settings of an add-on, one table `[addons.<id>]` for each add-on that declares settings, each with the default and the description its manifest gives (a list of rows is written as `[[addons.<id>.<name>]]` tables, up to the number the manifest allows); the table of an add-on that is not installed, or whose settings Shale cannot show, is kept as it is | Settings → Add-ons → the add-on, "Settings" |
| `addons.<id>.accounts` | the accounts of an add-on, one `[[addons.<id>.accounts]]` table each: `id` (made by Shale), `name`, `url`, `folder`, `sync_on_start` (default true), `sync_hours` (default 1; 0: not regularly) and the fields the add-on's manifest asks for (a list of entries is `[[addons.<id>.accounts.<name>]]`); a secret is never in the file, it is in the system keyring; an add-on that only answers and never syncs (NetBox, Immich) does not use `folder`, `sync_on_start` and `sync_hours`, and its form does not show them; the table of an add-on that is not installed is kept as it is | Settings → Add-ons → the add-on, "Accounts of …" |
| `addons.<id>.folders` | empty (not in the file while empty); a table of the folder below the addons folder for each kind of note of an add-on that has a folder of its own, by the name of the kind (`addons.zammad.folders.contact`); a kind that is not in it uses the folder the add-on gives it | Settings → Add-ons, "Folders of …" (a name that is not a plain folder below the addons folder, or that another kind of the add-on uses, is refused and the old one stays) |
| `addon_grants` | empty (not in the file while empty); for each add-on id what it may write into this vault: its `folders`, the vault-relative folders the question named (an entry with none lets the add-on write nothing) | Settings → Add-ons, "In this vault" and Revoke |
| `shared_lists_side` | empty (not in the file while empty); for each add-on the account and list that its panel of the right sidebar shows (`addon`, `account`, `list`); of this computer, never in the vault | written by Shale when you choose a list in the panel (see [[Shared lists]]) |

## Updates ([[Updates]])

Settings → Updates is the table `[updates]` in the settings file. `SHALE_UPDATES=off` in the environment switches updates off whatever is set here (no request, no notice).

| Key | Default | Where |
|---|---|---|
| `updates` | the group of the five keys below | Settings → Updates |
| `updates.mode` | `Ask` (not chosen yet: the first update found asks); `Off` (no request, no notice), `Notify`, `Download` or `Install` | Settings → Updates, "When an update is found"; or the question when the first update is found |
| `updates.skipped_version` | empty | the notice's "Skip this version" |
| `updates.last_check` | `0` (never; seconds since 1970 of the last successful check) | written by Shale after a check; shown in Settings → Updates |
| `updates.install_on_start` | empty (a downloaded version to install at the next start) | the notice's "At next start" |
| `updates.release_notes` | `true` (the first start of a new version opens its release notes, and those of the versions skipped on the way, in a tab; never on a fresh install or a downgrade) | Settings → Updates, "Open the release notes after an update"; the button **Open release notes** next to it opens the overview at any time |

## Focus timer ([[Focus timer]])

Settings → Focus timer is the table `[focus_timer]` of the settings file. A new file lists the three built-in presets as `[[focus_timer.presets]]`, each with its `[[focus_timer.presets.phases]]`; lines you leave out take their defaults, and an empty list means the built-in presets. The timer that runs is not a setting: it is kept on this computer in `focus-timer.json` in Shale's data folder.

| Key | Default | Where |
|---|---|---|
| `focus_timer` | the group of the keys below | Settings → Focus timer |
| `focus_timer.sound` | on (a sound plays when a phase ends; each phase says which) | Settings → Focus timer, "Play a sound when a phase ends"; the switch in the widget |
| `focus_timer.volume` | `0.6` (0.0 to 1.0) | Settings → Focus timer, "Volume" |
| `focus_timer.presets` | three presets: *Pomodoro 25/5*, *Long focus 50/10*, *Micro-breaks 10 min / 30 s* | Settings → Focus timer, Presets |
| `focus_timer.presets.name` | `New preset` | the name field of a preset |
| `focus_timer.presets.loops` | left out: endless (round after round until Reset) | "Repeat until stopped" or the number of rounds |
| `focus_timer.presets.phases` | one phase | Add phase, Remove phase |
| `focus_timer.presets.phases.name` | `Focus` | the name field of a phase |
| `focus_timer.presets.phases.seconds` | `1500` (25 min); 30 is a phase of 30 seconds | the minutes and seconds of a phase |
| `focus_timer.presets.phases.kind` | `work` (or `break`) | the kind of a phase |
| `focus_timer.presets.phases.sound` | `chime` (or `file`, `none`): what plays when the phase ends | "At the end" of a phase |
| `focus_timer.presets.phases.sound_file` | none: the audio file of `sound = "file"` | Browse… beside "At the end" |
| `focus_timer.presets.phases.overlay` | off (on for the breaks of the built-in presets): the window is dimmed while the phase runs | "Dim the window while this phase runs" |
| `focus_timer.presets.phases.image` | none: a picture the overlay shows | Browse… beside "Picture" |

## Data and troubleshooting ([[Data usage and caches]])

![[settings-data.webp]]

Settings → Help also has three buttons that keep nothing in the settings: **Open user guide** (F1), **Restore user guide…** (asks to put the original back and keeps your edited copy, moved aside as `userguide-<version>.edited-<date>`) and **Open user guide in…** (unpacks the guide into an empty folder you choose and opens it there as a vault); see [[Start here]].

The last lines of Settings → Help say how Shale was built and **whether the external programs it starts on outside data are confined** ("External programs: confined (Landlock ABI 7, network namespace)", "partly confined (…)" or "not confined (the reason)"). A program that may talk to a daemon of yours (gpg to its agent, git to ssh-agent, anything that uses the network to look up names) is also kept from the other sockets of your desktop (the session bus, the system bus, Docker, X11, tmux): it sees only the sockets its job needs. Where your system does not allow user namespaces (some Ubuntu setups switch them off), the line says "partly confined (…; unix sockets of the desktop are reachable: user namespaces are off)" and the first such start shows a notice naming the program. Confined means the kernel keeps a program to the files and the network its job needs. Git LFS transfers go through Shale's connection helper like sync itself (see [[Connection security and keys]]). The Word import and export (pandoc), the video and sound player (ffmpeg, ffprobe), the screen recorder, the LaTeX compile and git (sync, history, Git LFS, publishing; see [[Git sync]], *What git is allowed to do*) are confined. It is a report, not a setting. It also covers the downloads and requests Shale makes with `curl` (they read none of your files and write only the file they download) and the install of the managed TeX Live (see [[PDF]]), which writes only its own folder and talks only to its mirror. The first time in a session that a program that should have been confined starts without, Shale shows a notice naming it. On Windows the report says "partly confined", and only some programs are covered: a program whose writes all go to temporary folders runs in an AppContainer of Shale's own, which lets it read only the files it is given (its own install folder, the file it works on, its work folder) and gives it no network unless its job needs one (the Word import, the video and sound player); `curl` (downloads, the update check, calendars, feeds) and git over https (sync with a remote) get no network of their own there either and reach a server only through Shale's connection helper, as on Linux and macOS. Shale gives the container access to those paths for the time of the run only and takes it off again afterwards (also after a crash, at the next start). A program that cannot run in a container (the screen recorder, the LaTeX compile and the Word export, which read a whole folder of yours, gpg, which talks to its agent) runs at a low integrity level instead, which keeps it from writing anywhere else but not from reading the files you can read or using the network; the same holds for every program where Windows refuses to make the container (the line then says "AppContainer is not available" and why). Every other program, such as git on your vault without a remote (and git over ssh, which has no network on Windows, #1257), gpg with your own keys and the managed TeX tree, runs unconfined, and the first such start of a session shows the notice. Programs that need your own home, keys or system (the file opener, the updater, `ssh-keygen`, `ssh-add`, `secret-tool`, and the agent of your GnuPG home) run as you on every system, by design. On Windows the line also says that the tools of the TeX installer connect by themselves; on Linux and macOS they go through Shale's connection broker.

On macOS a program is not started when the sandbox cannot take the name of a folder it would work in, for example a folder whose name has a line break or another control character. Shale shows a notice that names the program and the folder. Rename the folder, then try again.

| Key | Default | Where |
|---|---|---|
| `recent_actions` | off | Settings → Help → Troubleshooting, "Keep recent actions for bug reports". Shale then keeps the last 300 actions of the last two minutes (keys pressed, clicks, which windows opened) in memory only: never in a file, never sent, and without note text, typed text or note names. They are forgotten when you close the vault, open another one or switch the setting off. **Copy recent actions** shows them in a window to copy into a bug report. |
| `input_log` | off | Settings → Help → Troubleshooting, "Record key presses and mouse moves to a file". It writes the keys you press, the mouse and what the window shows (views, tabs, dialogs, background tasks) to `input-events.jsonl` in Shale's cache folder, one JSON line each. Typed text, the names of your notes and everything in password fields are left out. |
| `caches` | the values below; each can be "forever" or "no limit" | Settings → Data → How long caches are kept; Data usage… rows |
| `caches.picture_days` | 30 (social pictures and videos, days) | same |
| `caches.picture_mb` | 500 (social pictures and videos, MB) | same |
| `caches.web_picture_days` | 30 (pictures from the web, days) | same |
| `caches.web_picture_mb` | 200 (pictures from the web, MB) | same |
| `caches.post_days` | 365 (social post index, days) | same |
| `caches.posts_per_account` | 10 000 | same |
| `caches.mail_backups` | 3 (newest mail index backups kept) | same |
| `caches.broken_days` | forever (damaged mail index copies) | same |
| `caches.debug_log_mb` | 10 | same |
| `caches.undo_days` | 30 (undo steps of notes, days) | same |
| `caches.addons."zammad/tickets"` | no table (the retention is off) | the retention and the fetch window of the Zammad tickets (Settings → Data → How long caches are kept, and the row in Data usage): `months` (keep for N months since the last update, 1 to 120; left out: forever), `action` (`delete`: moved to the vault's trash; `anonymize`: kept without the people), `confirmed` (true once you said yes in Data usage: without it `months` does nothing) and `fetch_months` (a ticket not updated within N months is not fetched; left out: every ticket). The same table, under its own key `<add-on id>/<cache id>`, is what any other add-on's cache with a retention gets. |

**Servers a connection may be sent on to** (Settings → Data): the servers you allowed when Shale asked about a redirect, for each connector (a calendar, feed account, Paperless or git server, an add-on's account), with **Remove** for each entry. It is not a key of the settings file: it is kept in `connector-hosts.json` next to it. See [[Connection security and keys]].

**Connections** (Settings → Data, below it): the log of the connections Shale made or refused, newest first, with **Clear**. It is not a key of the settings file: it is the file `connections.log` in Shale's data folder. See [[Connection security and keys]].

The Matrix media cache of each account (Data usage…, with the Matrix add-on) has no setting in the file: the Matrix client keeps at most 1 GB, no file above 64 MB and nothing not looked at for 30 days (CHAT-423); **Clear** on its row empties it.

# Properties of a note

Some behaviour is decided by a note's own properties (front matter) instead of a setting; they are not stored in any settings file.
`numbered-headings` (`true` or `false`) overrides the setting `numbered_headings` for the note ([[Notes and links]]). The PDF export reads
`print-paper`, `print-margins`, `print-font`, `print-font-size`, `print-line-spacing`, `print-paragraph-spacing`, `print-align`,
`print-heading-color`, `print-heading-weight`, `print-heading-sizes`, `print-break-before`, `print-title`, `print-toc` and `print-toc-page-break` (any of them also switches on the plain paper look of the PDF); each has its values, default and effect in the table of
[[PDF#Print properties of a note]]. Every one is optional, and a value that cannot be read is ignored.
`aliases` (or `alias`) lists other names of the note that `[[links]]` find it by ([[Editor#Aliases]]).
`title` is the title the note shows in its title line and its tab, and what the `[[` suggestions and the quick switcher find it by; editing the title line changes it, not the file name ([[Editor#The title line and pasting]]).
`bibliography` names the `.bib` file of the note's citations, or several as a list; it wins over the vault's bibliography file ([[Editor#The bibliography of a thesis]]).
Shale itself writes `created` and `modified` (full ISO 8601 times) into every Markdown note it saves, and reads an optional `priority` (`highest`, `high`, `medium`, `low`, `lowest`); there is no setting for them (see [[Editor#Created, modified and priority]]).

# Vault settings (`<vault>/.shale/settings.json`)

| Key | Default | Where |
|---|---|---|
| `version` | 1 | written by Shale |
| `people_dir` | `Adressbuch` | the folder of the first own address book, kept equal to it by Shale so that an older version reads the same folder ([[Tags and people]]) |
| `addons_folder` | `addons` (not in the file while it is the default; a folder name below the vault, not the vault itself, `.shale` or `.git`) | Settings → Vault → Addons folder |
| `addons_moved` | 0 (not in the file while it is 0) | the version of the one-time move of the source folders that ran in this vault, written by Shale when the move is complete; a Shale that finds a higher number than it knows asks you to update and writes nothing into the sources |
| `address_books` | empty (not in the file while empty: the vault has the one book of `people_dir`; else a list of `{ "name", "folder", "kind", "id_property" }`, kind `own` or `zammad`, the first `own` one is where new contact notes are made; `id_property` is left out while empty and only for a book of kind `own`: the property of its notes that holds your organisation's user ID, which the matching compares with the Zammad contact's, [[Zammad]]) | Settings → Vault → Address books: add, rename, remove ([[Tags and people]]) |
| `bibliography` | empty (not in the file while empty; the `.bib` file, as a path in the vault, a file name or `[[refs.bib]]`, that a note without its own `bibliography:` property uses) | Settings → Vault → Bibliography, "Bibliography file" ([[Editor#The bibliography of a thesis]]) |
| `print_font`, `print_font_sans`, `print_font_mono` | empty (not in the file while empty; a font family name or a vault path such as `fonts/Garamond.otf`: the font of the text, of headings and of code for a note without its own `print-font`, `print-font-sans`, `print-font-mono`) | the settings file only for now; the built-in PDF export uses them (the LaTeX export follows); the note's export dialog shows, in its Fonts row, which font such a value gives and why one is not used |
| `media` | `{ "folder": "z_media", "dated": true }` (not in the file while it is the default): the folder of the vault where pasted, dropped and imported files, mail attachments, formula pictures, the files of saved chats and the pictures of clips are saved, and whether it has year and month folders (`folder/2026/11/`; off: the files go into `folder/` itself). A folder that is not a path inside the vault (no `..`, nothing hidden such as `.shale`, no name that Windows forbids) is read as `z_media`. A change moves no existing file and breaks no link | Settings → Vault → Media folder, "Folder" and "Year and month folders"; for an Obsidian vault, the button "Use this folder" takes its attachment folder ([[Notes and links#The media folder]]) |
| `callout_types` | empty (not in the file while empty; a list of entries, each `{ "name": "idea", "colour": "#e0a030", "icon": "tip", "aliases": ["lightbulb"] }`: your own callout types, a built-in word is never taken) | Settings → Vault → Callout types ([[Callouts#Your own types]]) |
| `attendee_words` | not in the file while unset (a list of words beside `attendees` that make an attendee list, such as `["presence"]`: letters, digits, `-` and `_`; a word that is already a callout type is not used) | Settings → Vault → Words for attendee lists ([[Callouts#Attendee lists]]) |
| `attendee_word` | not in the file while unset (`attendees`): the word Shale writes for a new attendee list, one of `attendee_words` | Settings → Vault → Words for attendee lists, "Word for new lists" |
| `person_colours` | `auto` (not in the file while it is the default; `set` uses own and group colours only, `off` gives no person a colour; a word this version does not know is `auto`) | Settings → Vault → Person colours ([[Tags and people#Colours of people]]) |
| `property_types` | empty (not in the file while empty; a table from a property name in lower case to a type word of Obsidian's `types.json`: `text`, `multitext`, `number`, `checkbox`, `date` or `datetime`, for example `{ "due": "date" }`: the types you chose for property names; a name that `.obsidian/types.json` types is never changed here) | The type button of a row in the edited properties card, and Add property ([[Editor#Editing properties in the card]]) |
| `graph_left_out` | empty (not in the file while empty; a list of the notes, drawings and missing notes that the graphs leave out, as the graph names them: the path in the vault such as `People/Pat.md`, or `missing:` and the lower-cased name; kept sorted) | right-click a dot in the graph, **Leave out of the graph**; the button **N left out** above the graph brings them back ([[Graph and backlinks]]); renaming or moving the note or its folder in Shale changes the entry |
| `graph_layout` | old key, only read: a vault from before graph views had the layout here (empty, or `rings`); on the first start it moves into the first graph view and is not written again | now a view's own: **Layout** above the graph, saved in `.shale/graphs/<id>.json` ([[Graph and backlinks]]) |
| `rings_by` | in a graph view's file `.shale/graphs/<id>.json`, under `look` (not in the file for the default, created; `modified` for the year rings by the day a note was last changed) | the view's own: **Rings by** above the graph (in the side panel's graph: its right-click menu), copied by Pull and Push ([[Graph and backlinks]]) |
| `graph_filter` | everything on (not in the file while it is the default; `years_off` a list of years, `months_off` a list of month numbers 1 to 12, `undated_off` true to hide the notes without a date, `types_off` a list of the ids of the note types that are off (`person`, `mail`, `zammad/ticket`…; every type of the vault is on while the list is empty), `top` how many of the most linked notes the filter lists (10, 1 to 50), `limit_links` whether a busy note draws only its newest links in the year rings (true), `limit_over` from how many links on (20, 1 to 1000) and `limit_keep` how many it keeps (10, 1 to 100), `focus` `[2025, 3]` to show only that month of that year (a click on a month of a ring; not in the file while there is none); numbers outside their range are brought into it) | **Filter** above the graph, or in the right-click menu of the graph in the side panel ([[Graph and backlinks]]); the vault's choice for both graphs | **Since graph views (#1140) the years, months, undated switch and focused month are a view's own (`.shale/graphs/<id>.json`); on the first start the old values move into the first view. Only `top`, `limit_links`, `limit_over` and `limit_keep` stay here and are the same for every view.**
| `graph_follow` | old key, only read: moves into the first graph view on the first start and is not written again | now a view's own: the pin button above the graph, saved in `.shale/graphs/<id>.json` ([[Graph and backlinks]]) |
| `trash_empty_days` | 30 (not in the file while it is 30; a whole number of days, 0 = never) | Settings → Vault → Trash, "Empty the trash after": a day of the vault's `.trash/<date>/` folders that is this many days old or older is removed for good, once a day and when the vault opens; 0 turns it off ([[Notes and links#The trash]]) |
| `sync` | the group of the four keys below | Settings → Add-ons → Sync |
| `sync.enabled` | on (only matters when the vault is a git repository; a folder with its own `.git` asks first when it is opened, "Don't sync" sets it off) | Settings → Add-ons → Sync, "Sync this vault automatically" ([[Git sync]]) |
| `sync.interval_minutes` | 5 (1 to 1440) | Git sync, "Every … minutes" |
| `sync.commit_prefix` | empty | Git sync, "Commit message prefix" |
| `sync.commit_suffix` | empty | Git sync, "suffix" |
| `sync.lfs_download` | `on_demand` (a file stored with Git LFS (sounds, videos, PDFs, pictures) is downloaded when you play or open it; `always`: after every sync) | Git sync, "Download Git LFS files after every sync" (shown only when `git-lfs` is installed) |
| `publish` | the group of the keys below; it is not in the file while all of them are default | Settings → Add-ons → Publishing ([[Publishing a vault]]) |
| `publish.enabled` | off (nothing is published; `shale export site` writes only the hello-world page) | Settings → Add-ons → Publishing, "Publish this vault as a website" |
| `publish.all_notes` | off (on: every note but the private notes) | Settings → Add-ons → Publishing, "All notes" |
| `publish.include_folders`, `publish.include_tags` | empty lists (the notes in these folders, the notes with these tags) | Settings → Add-ons → Publishing, "Publish the notes in these folders" (**Choose…** adds a folder of the vault as a line) and "… with these tags" |
| `publish.exclude_folders`, `publish.exclude_tags` | empty lists (never published, they win over the include rules) | Settings → Add-ons → Publishing, "Never publish the notes in these folders" (**Choose…** adds a folder of the vault as a line) and "… with these tags" |
| `publish.exclude_notes` | empty list (single notes, by their path in the vault, that are never published, not even with `publish: true`; added by "Exclude this note" in the personal-data check) | Settings → Add-ons → Publishing, the dialog "Check for personal data before publishing" |
| (not a setting) `.shale/personal-data.json`, `.shale/personal-scan.json` | what you allowed in the personal-data check (hashes, no values) and the notes found clean (paths and hashes); local to this computer, never published or synced; delete them to be asked again | Settings → Add-ons → Publishing, the dialog "Check for personal data before publishing" |
| (not a setting) `.shale/state-private.json` | the session of this computer, with what the sync's privacy check would hold back (an open note of a contact, its folds and encoding, filters with a name); never synced or published ([[Git sync]]) | no window |
| (not a setting) `.shale/groups-seen.json` | what this computer last knew of each person and group note, for the markers in the group lists ([[Tags and people]]); local to this computer, never synced or published | no window |
| `publish.private_types` | empty (private notes (`email`, `event`, `post`, chats, `person`, `zammad-ticket`, and the people folder) are chosen by no rule unless their kind is named here; a note's own `publish: true` still publishes it) | Settings → Add-ons → Publishing, "Also publish" |
| `publish.site_address` | empty (the public address of the built site, for the `sitemap.xml`, the `robots.txt` and links below a path; only `http://` or `https://`, no password) | Settings → Add-ons → Publishing, "Address of the site" |
| `publish.web_images` | off (on: the images from the web, `![alt](https://…)`, that published notes show are downloaded and published with the site; one that cannot be had stays a link and is a warning of the build) | Settings → Add-ons → Publishing, "Include images from the web" |
| `publish.outside_media` | off (on: the pictures, sounds and videos from outside the vault, a library link `@Name/…` or a `file://` address, that published notes show are copied into the site and so made public; off: the page shows the file's name and the build has a warning) | Settings → Add-ons → Publishing, "Include files from outside the vault" |
| `publish.url`, `publish.branch` | empty (the repository the site is pushed to, and its branch, `main` when empty; an address with a password is not kept) | Settings → Add-ons → Publishing, "Address of the publish repository" and "Branch" |
| `sinks.xwiki.push` | the group of the keys below (it was `xwiki` before the XWiki export became an add-on; a vault that has the old group is moved when it is opened); it is not in the file while all of them are default; no password and no cookie is ever in it (they are in the keyring) | Settings → Add-ons → XWiki, "Push to an XWiki" ([[Publishing a vault#Publishing to an XWiki]]) |
| `sinks.xwiki.push.enabled` | off (`shale publish xwiki` and `shale export xwiki` refuse to run) | Settings → Add-ons → XWiki, "Push notes of this vault to an XWiki" |
| `sinks.xwiki.push.url` | empty (the address of the XWiki, `https://…`; `http://` only for this computer) | Settings → Add-ons → XWiki, "Address of the XWiki" |
| `sinks.xwiki.push.wiki` | empty (the main wiki, `xwiki`; capitals do not matter, Shale uses the XWiki's own spelling) | Settings → Add-ons → XWiki, "Wiki" |
| `sinks.xwiki.push.homes` | empty (no row: the plain `home` and `space` below, if the file has them, are read as one row); otherwise a list of at most 20 rows `{ "home": …, "space": … }`: the **home** is a folder of the vault written with `/` (empty: the whole vault, which then is the only row) and the **space** is its target in the XWiki as one text with the names joined by `" / "`, `"Main / Departments / Team X"`, the first a space of the wiki and every other a page below it. A note at `<home>/Infra/Note.md` becomes the page `<space>/Infra/Note`, and only the notes in a home are pushed. No two homes are equal or one inside the other, and no two spaces either (the settings page refuses it and names both rows) | Settings → Add-ons → XWiki, "Home folders and their targets": "Add a row", then "Home folder" (with "Choose…") and "Target in the XWiki": type the names with `/` between them, or paste the address of the page from the browser into the address field |
| `sinks.xwiki.push.home`, `sinks.xwiki.push.space` | only in a file from before the rows: they are not shown any more and count as one row while `homes` has none, the home empty for the whole vault and the target empty for the name of the vault's folder. The dry run says "One home from the old settings" then | not on the page: make a row of "Add a row" to replace them |
| `sinks.xwiki.push.login` | `basic` (a user name and password); `cookie` is the cookies of a browser session, for a wiki behind a company sign-in page; the cookie is in the keyring, put there by "Save the cookie", by "Update cookie" (one paste of the JSESSIONID, which also checks the connection) or `shale publish xwiki --cookie-stdin`, and the page says to paste it again when the session has ended ([[Publishing a vault#Signing in with a browser session]]) | Settings → Add-ons → XWiki, "Login": "User name and password" or "Browser session cookie" |
| `sinks.xwiki.push.user` | empty (the user name of the password login; the password is in the keyring, put there by "Save the password" or `shale publish xwiki --password-stdin`) | Settings → Add-ons → XWiki, "User name" |
| `sinks.xwiki.push.rules` | nothing is chosen (the same keys as `publish`: `all_notes`, `include_folders`, `include_tags`, `exclude_folders`, `exclude_tags`, `exclude_notes`, `private_types`; a note's own `xwiki: true` or `false` wins) | Settings → Add-ons → XWiki, "Notes to push" (the lists, "All notes" and the private kinds) |

**This server is mine: sync private notes too** (Settings → Add-ons → Sync, off) is no key of the settings file: it is kept on this device for the vault and the address of its server, and is never synced ([[Git sync#A server of your own]]).

Not settings of the file but part of the vault and synced with it: the vault's `.gitignore` (edited in Settings → Add-ons → Sync, "What is not synced", [[Git sync]]: Shale's rules for personal data are a block in it, a rule turned off is a line `# off: …`) and `.shale/push-checked.json` (the files you let through with "Push anyway (I checked)": path and the id git gives that version of the file).

Settings → Add-ons → Sync starts with **Turn on sync…** ([[Turn on sync]]), which sets up the history, a folder another app syncs, or a git server; the
address field and **Connect** are under **Advanced**. The wizard adds no setting of its own: it turns `history.enabled` on, and for a server it
sets the vault's `origin` and `sync.enabled`. A token is kept in the system keyring, never in a settings file. Where the vault is (a network
folder or a cloud-synced folder) is a warning, not a setting.

The settings of the git that Shale runs are in the settings file of this computer ([[Git sync]]):

| Setting | Default | Where |
|---|---|---|
| `git` | the group of the two keys below | Settings → Add-ons → Sync |
| `git.choice` | `Auto` (the git of this computer when there is one, else Shale's own; `System`: only the git of `PATH`; `Managed`: Shale's own, where Shale installs only git-lfs the git of `PATH` with that git-lfs) | Settings → Add-ons → Sync, "Git to use" |
| `git.updates` | `Off` (no request; `Notify`: look 30 seconds after the start and weekly and say so; `Install`: and install it) | Settings → Add-ons → Sync, "New versions" (shown once Shale's git is installed) |

The file history ([[File history]]) is set in the settings file of this computer:

| Setting | Default | Where |
|---|---|---|
| `history` | the group of the four keys below | Settings → Add-ons → Sync, "File history" |
| `history.enabled` | on (`false`: no new versions are kept; the old ones stay) | Settings → Add-ons → Sync, "Keep earlier versions of my notes" |
| `history.coalesce_minutes` | 10 (1 to 1440; at most one version of a note in this time while you type) | Settings → Add-ons → Sync, "At most one version of a note every … minutes" |
| `history.idle_seconds` | 60 (5 to 3600; a version when a note had no change for so long) | Settings → Add-ons → Sync, "… no change for … seconds" |
| `history.show_panel` | on (`false`: the history column beside a note is hidden; the History panel of the right sidebar stays) | the **×** of the column, **Show it here** in the panel, ⋯ → "History of this note" |

The git remote itself is git's (`git remote`), set with **Connect** in the same section.

Settings → Vault also has **Check names for Windows and macOS…** (no setting, a tool): it lists the files
and folders whose names would break on Windows or macOS and renames them on request, and in the same run lists
the links to media outside the vault ([[Vault settings]]).

# Vault session state (`<vault>/.shale/state.json`)

In a vault that Shale finds in a cloud-synced or network folder, this file (and the undo histories) is in
Shale's data folder, under the vault's ID, so each computer keeps its own.

Kept by Shale as you work, so a vault opens as you left it ([[Tabs]], [[Import]]). What the sync's privacy check would hold back is not written here but to `.shale/state-private.json`, which stays on this computer ([[Git sync]]).

| Key | Default | Meaning |
|---|---|---|
| `version` | 2 | format version |
| `tabs` | empty | the open tabs in order; each has `tabs[].file` (a note or drawing, relative to the vault) or `tabs[].feed` (a Feeds tab) or `tabs[].chat` (a Chat tab: its `account` and `room`) and `tabs[].pinned`; a note tab also has `tabs[].cursor` (the selection as two character positions, the moving end first), `tabs[].scroll` (the scroll offset in points) and `tabs[].reading` (true in the reading view), all left out when not set; a tab of a view without a file has `tabs[].view` instead (`mail`, `calendar`, `tasks`, `graph`, `boards` or `settings_file`) and, where there is something to keep, `tabs[].mail` (account, folder and the `uid` of the open message), `tabs[].calendar` (`mode` and `day`), `tabs[].tasks` (`query`, `show_done`, `only_due`) `tabs[].graph` (`hide_missing`, `hide_orphans`, `show_all`), the last three only when they are not the default, or `tabs[].board` (the board note the Boards view showed, relative to the vault) |
| `panes` | empty | the panes side by side, left to right ([[Tabs]]); each has `panes[].tabs` (as `tabs`), `panes[].active` (the open tab, an index into its tabs) and `panes[].weight` (its share of the width, 1); a file without `panes` loads as one pane made of `tabs`. `tabs` is also written as the tabs of the first pane |
| `focused_pane` | 0 | the index of the pane that had the focus |
| `highlight_colour`, `font_colour` | not written until a colour is picked (neon yellow `#FFFF00`, red `#E53E3E`) | the current colour of the highlight and font colour buttons of the toolbar as `#RRGGBB` ([[Editor]]); an unreadable value gives the default |
| `folds` | empty | the folded blocks of your notes ([[Editor]], "Folding"): a note's path relative to the vault, each with its folds (`kind`, `title`, `nth`, `line`: what the block is and where its header was); a note with no entry has the folds it starts with, an empty list is a note whose folds were all opened; the entry of a note that is gone is dropped |
| `last_import_folder` | empty | the subfolder of `addons/Mail` used by the last import of mails and events (relative to that source folder; an older Shale kept a vault folder here) |
| `last_social_folder` | empty | the subfolder of `addons/Social` used by the last saved post (relative to that source folder) |
| `keep_line_ends` | empty | the text files (paths in the vault) whose line ends stay as they are, because you chose to keep them when the tab offered to convert them |
| `keep_encoding` | empty | the text files (paths in the vault) whose encoding stays as it is, because you chose to keep it when the tab offered UTF-8 |
| `text_charsets` | empty | the character set you chose for a text file in the menu of its status line, by its path in the vault (for example `ISO-8859-2`); a file without an entry is detected |
| `last_own_folder` | empty | the vault folder of the last import of your own notes and files |
| `recent_tags` | empty | tags used for imports, most recent first |
| `tree_folds` | empty | which branches of the tree in the view of an add-on (Zammad Tickets) you opened or closed, per view; kept in this vault's state, not in the settings, so it does not travel with the vault |
| `tree_filters` | empty | the filters you set above the tree in the view of an add-on (Zammad Tickets), per view: one entry for each filter chip (a time rule, a state, a group, a person, a tag, a department). Kept in this vault's state and not in the settings, because a chip can name a person, so it does not travel with the vault. A chip that Shale cannot read is dropped when the file is read, and so is a chip of a filter the add-on no longer offers; a value that no note has right now stays |
| `latex_export` | `latex` false, `set` and `kind` empty, `setup_seen` false | what the note export dialog had last: `latex` (the LaTeX engine was used), `set` (the folder name of the template set) and `kind` (its id) ([[PDF]], "a note through a template"); `setup_seen` (the guided setup of the LaTeX export has been opened in this vault, so it does not open by itself again: [[PDF]], "the guided setup") |
| `logins` | empty | Settings → Add-ons → Logins: one table `[[logins]]` each: `id` (made from the name, never changed), `name`, `url` (the server) and `user`. The password is **never** in the file: it is in the system keyring as `shale/login/<id>`. |
| `calendars` of the type `addon` | none | a calendar that an add-on offers (the CalDAV calendars you add under Calendars… with an account of the CalDAV add-on, and the ones that moved from an earlier version): `id`, `name`, `color`, `enabled` and `sync_minutes` as for any calendar, `addon` (its id, `caldav`), `account` (the add-on's account) and `collection` (the calendar's address on the server). The server, user name and password are not here: they are the account's login. |
| `addons.caldav.migrated` | set once | marks that the CalDAV calendars of the file were moved to the add-on; the accounts are `[[addons.caldav.accounts]]` with `login` (a login id) and `address` (the calendar's address on the login's server). |

#userguide #settings
