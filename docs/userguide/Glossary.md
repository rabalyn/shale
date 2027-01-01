---
title: Glossary
created: 2026-11-25T22:02:59+01:00
---
Back to [[Start here]]. Every feature of Shale from A to Z, in one line, with the note that explains it, its default keys and the
place of those keys in **Settings → Keybindings** (the *Section* column: the group the action is listed in there; use it to
find the row and change the key). Keys written as `Ctrl+X` are Ctrl on Linux and Windows and Cmd on macOS; where macOS has other
keys the row says so (the app menu and the system keep Cmd+H, Option+arrows and Option+letters, see [[Keyboard shortcuts]]).
**fixed** means the keys are built in and cannot be changed: text editing, vim-style editing and the drawing tools. A key
written `j` is the bare letter; `Space f f` is three keys one after the other. The full tables of keys are in [[Keyboard shortcuts]],
the settings themselves in [[Settings reference]].

# A

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Alternate view | Swap with the view this tab showed just before, and back ([[Tabs]]) | `Ctrl+Tab`; macOS `Cmd+Opt+6`; in vim normal mode `Space Tab` `Ctrl+6` | Everywhere; Vim-style editing, normal mode |
| Add-ons | Separate programs that come with Shale: switch them on or off, see what they may do, start, stop, retry, and what a vault needs ([[Add-ons]]) | none | none |
| Alt keys | Hold Alt to see the key of each button of the toolbar, tab bar, ribbon and open mail ([[Keyboard shortcuts]]); macOS has none by default | `Alt` | Note view, Mail view, Everywhere |

# B

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Back and forward | Step through the places you visited ([[Tabs]]) | `Alt+←` `Alt+→`; macOS `Cmd+[` `Cmd+]` | Everywhere |
| Background work | The spinner, what is running and Cancel ([[Background work]]) | none | none |
| Backlinks | The notes that link to this one ([[Graph and backlinks]]) | none | none |
| Bibliography | A `.bib` file of sources for a thesis; keys, peek and the list of references ([[Writing a thesis]], [[Editor]]) | none | none |
| Boards | Kanban boards, lanes made from queries, cards that are notes ([[Boards]]) | `Space b`; with a card selected `Shift+L` `Shift+H` (or `Alt+Shift+→` `Alt+Shift+←`) move it one lane | Main views (search and find); Boards (a board has the keyboard) |
| Bold, italic, strikethrough, highlight, inline code | Buttons of the formatting toolbar ([[Editor]]) | `Alt+B` `Alt+I` `Alt+S` `Alt+H` `Alt+C` | Note view |

# C

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Calendar | Local and CalDAV calendars, events as notes ([[Calendar]]) | none | none |
| Diagram | A fenced code block with the language `mermaid`, drawn as a flowchart, state, pie, sequence, class or ER diagram in the reading view; one that cannot be drawn stays code with a line that says why ([[Diagrams]]) | none | none |
| Insert menu | The list of the toolbar's **Insert** button, opened with the keyboard in it: arrows and Enter pick, typing narrows ([[Editor]]) | `Alt+Shift+I` | Note view |
| Link menu | The list of the toolbar's **Link** button, opened with the keyboard in it, as the Insert menu is ([[Editor]]) | `Alt+Shift+K` | Note view |
| Callout | A highlighted box made of a quote that starts with `[!type]` (**Insert** → **Callout** in the toolbar writes one, no key until you give it one); 13 types, a fold mark `-` or `+` makes it foldable, and folding writes that one character into the note ([[Callouts]], [[Editor]], [[Reading view]]) | none | none |
| Capture menu | The one-key menu of the drop-ins and captures ([[Templates]]) | `Ctrl+Shift+N` | Everywhere |
| Chat | Read Matrix rooms, threads and files, read-only ([[Chat]]) | none | none |
| Chat input box | Formatting bar (Markdown only), emoji picker and `:shortcode:` completion in the chat's input box ([[Chat]]); `chat.bold`, `chat.italic`, `chat.code`, `chat.link` | `Ctrl+B`, `Ctrl+I`, `Ctrl+E`, `Ctrl+K` | Chat input box (text box has the keyboard) |
| Citations and references | `[@key]` for a source, `@fig:id` for a figure, table, equation or section; numbers are worked out, never typed ([[Writing a thesis]], [[Editor]]) | `Alt+Shift+B`, `Alt+Shift+R`; `note.cite`, `note.reference`; none on macOS | Note view |
| Clear formatting | The button that removes the formatting of the selection ([[Editor]]) | `Alt+X` | Note view |
| Close a pane | Close the pane with all its tabs ([[Window layout]]) | `Ctrl+Shift+W` | Everywhere |
| Close a tab | Close the tab ([[Tabs]]) | `Ctrl+W` | Everywhere |
| Code block | The code block button, and copying the code of the block at the cursor ([[Editor]]) | `Alt+K` `Ctrl+Shift+C` | Note view |
| Colours of text | Highlight colour and font colour, apply the current one or open the palette ([[Editor]]) | `Alt+Y` `Alt+F`; palettes `Alt+Shift+Y` `Alt+Shift+F` | Note view |
| Command line | `shale export pdf`, `export site`, `publish site`, `vault check`, `update check`, `sync now`, `sync status`, `status` without a window, or sent to the running one; `--json`, exit codes ([[Command line]]) | none | none |
| Command palette | A box with a list of commands and the keys they have, found by typing a few letters; some ask a question in the same box ([[Command palette]]) | `Ctrl+Shift+P`; in the list `Ctrl+J` `Ctrl+K` `Ctrl+Shift+J` `Ctrl+Shift+K` `Enter` `Esc` | Everywhere; List windows |

# D

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Data usage | What Shale keeps on disk and its caches ([[Data usage and caches]]) | `Ctrl+Shift+D` | Everywhere |
| Drawings | Sketches, Obsidian drawings and canvases ([[Drawings]]); the drawing tools have their own keys | fixed | none |

# E

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Edit or read | Switch between editing and the reading view ([[Reading view]]) | `Ctrl+E`; button `Alt+V` | Everywhere; Note view |
| Editing keys | Text editing, lines moved with Alt+↑ / Alt+↓, Tab and Shift+Tab for lists ([[Editor]]) | fixed | none |
| Embeds | Pictures, notes, PDFs and drawings inside a note; the button opens the file picker ([[Notes and links]]) | `Alt+M` | Note view |

# F

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Focus timer | A timer for work and breaks in the right sidebar: presets of phases, a sound and a break overlay ([[Focus timer]]) | `Ctrl+Alt+P` `Ctrl+Shift+S` | Everywhere |
| Feeds | Read Mastodon and Bluesky, save posts to the vault ([[Feeds]]) | none | none |
| File history | Earlier versions of a note, and a deleted note back ([[File history]]) | none | none |
| Follow link | Follow the link under the cursor, as a click does, also without vim-style editing ([[Editor]]) | `Alt+Enter`; in vim normal mode `g t` | Editor (text box has the keyboard); Vim-style editing, normal mode |
| Forges | Read the issues, pull requests, commits and CI of your GitHub, Gitea, Forgejo, Codeberg and GitLab accounts, read only ([[Forges]]); in the tree `↓` `↑` `Home` `End` `Enter` walk it and `S` makes the chosen repository a favourite, or takes it off | `S` | Forge tree (it has the keyboard: arrows, Home, End and Enter walk it, Tab goes on to the list) |
| File list | The files of the vault, with the keyboard in it ([[Window layout]]): `j` `k` or `↓` `↑` next and previous file, `Shift+J` `Shift+K` next and previous folder, `l` into a folder and `h` out of it, `Enter` opens, `Shift+I` inserts a link to the file into the open note, `Esc` back | `Ctrl+Shift+E`; `j` `↓` `k` `↑` `Shift+J` `Shift+K` `l` `→` `h` `←` `Space` `Shift+I` | Everywhere; File list (Ctrl+Shift+E) |
| Find a file | Find a file by name in every main view ([[Search and pickers]]) | `Space f f` | Main views (search and find) |
| Find in a note | The find bar of the note: all matches shaded, the count, match case, whole word and regular expression ([[Find and replace in a note]]) | `Ctrl+F` `F3` `Shift+F3`; macOS `Cmd+F` `Cmd+G` `Cmd+Shift+G` | Note view |
| Find and replace in a note | The find bar with a second row: Replace, Replace all in one undo step, in the selected lines, `$1` groups with a regular expression ([[Find and replace in a note]]); `note.replace` | `Ctrl+H`; macOS `Cmd+Opt+F` | Editor (text box has the keyboard) |
| Folding | Fold a heading, quote, list or code block, one or all ([[Editor]]) | `Ctrl+Shift+[` `Ctrl+Shift+]` `Ctrl+Shift+{` `Ctrl+Shift+}` `Ctrl+K Ctrl+0` `Ctrl+K Ctrl+J`; vim normal mode `z c` `z o` `z Shift+M` `z Shift+R` | Note view; Vim-style editing, normal mode |
| Fonts | The font and text size of the editor, dialogs, mail, calendar and feeds ([[Fonts]]) | none | none |
| Formatting toolbar | Every button of it has a key; the keyboard stays in the text ([[Editor]]) | see Bold, Headings, Lists, Links, Tables, Tasks | Note view |

# G

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Git sync | The same vault on several computers ([[Git sync]], [[Turn on sync]], [[Git sync sign-in problems]]) | none | none |
| Go to a heading | A list of the headings of the open note: type a few letters, Enter jumps to the heading ([[Editor]]); `global.go_to_heading` | `Ctrl+Shift+O` | Everywhere |
| Graph | How your notes connect ([[Graph and backlinks]]) | none | none |

# H

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Headings | The heading level menu of the toolbar ([[Editor]]) | `Alt+E` | Note view |
| Help | Open this user guide as a vault ([[Start here]]) | `F1` | Everywhere |
| Horizontal rule and page break | Buttons of the toolbar ([[Editor]], [[PDF]]) | `Alt+R` `Alt+J` | Note view |
| Image carousel | The toolbar button (and the right-click menu) that writes a carousel callout ([[Editor]], [[Callouts]]); none on macOS | `Alt+Shift+M` | Note view |
| Hugo | Your notes as a website ([[Publishing a vault]], [[Publishing to a server]]) | none | none |
| Hybrid key exchange | A classical and a post-quantum key exchange used together (X25519MLKEM768 for mail and Matrix connections); see [[Connection security and keys]] | none | none |

# I

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Immich | Link to the pictures of your photo library, see what a link stands for, and save a picture into the vault; it only reads ([[Immich]]) | none | none |
| Import | Mails, events and files become notes, notes become Word files ([[Import]]) | none | none |
| Importing a mail | Import the mail under the cursor to the vault, or the open mail ([[Mail]]) | `i`; button `Alt+I` | Mail view |

# J

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Interface size | The whole window larger or smaller, 80 to 200 % ([[Fonts]]); back to 100 %: the command palette | `Ctrl++` / `Ctrl+=` / `Ctrl+Shift++` larger, `Ctrl+−` smaller | Everywhere |
| Jump list | Go back and forward through the places that `gg` `G` `:12` `/` `n` `N` jumped from, in vim normal mode ([[Editor]]) | `Ctrl+O` `Ctrl+I` (`normal.jump_back`, `normal.jump_forward`) | Vim-style editing, normal mode |

# K

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Kanban | See Boards ([[Boards]]) | `Space b` | Main views (search and find) |
| Keybindings | Change, add, clear and reset the keys of every action ([[Keyboard shortcuts]]) | none | all sections |
| Keymap | The keyboard drawn with every shortcut by system and layer, in a tab of the ribbon (macOS: `Cmd+Shift+Y`) ([[Keyboard shortcuts]]) | `Ctrl+Shift+Y` | Everywhere |

# L

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Languages | The language of the window: System, English, Deutsch or a language file you added ([[Translating Shale]]) | none | none |
| Left and right in the layout | Move the keyboard one place left or right: split panes, then the left sidebar ([[Window layout]]); the actions `global.focus_sidebar` and `global.focus_editor` have no default key, use the panes by number | none | Everywhere |
| Links | Link to a note and web link buttons ([[Notes and links]]) | `Alt+L` `Alt+W` | Note view |
| Link or download | Switch link and download for this pick, in the list of Paperless documents and in the file picker ([[Paperless]], [[Notes and links]]); `note.link_download` | `Alt+Shift+L` | Note view |
| Link or download: location | Keep or remove the location of the picture that a link source downloads, for this pick ([[Immich]]); `note.link_location` | `Alt+Shift+G` | Note view |
| Link or download: size | Next size of the picture that a link source downloads, for this pick ([[Immich]]); `note.link_size` | `Alt+Shift+S` | Note view |
| Link preview | Preview the link under the cursor, in vim normal mode ([[Editor]]) | `Shift+K` | Vim-style editing, normal mode |
| Lists | Bullet list, numbered list and task buttons ([[Editor]]) | `Alt+U` `Alt+O` `Alt+T` | Note view |
| List windows | The pickers, the quick switcher and the font list: next, previous, open, close, and the sources of the search of everything | `↓` `Ctrl+J` `↑` `Ctrl+K` `Enter` `Esc` `Shift+Tab` `Tab` `Ctrl+Shift+G` | List windows (pickers, quick switcher) |

# M

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Matrix (sign in, verify, recovery key, Northfield University) | The first run of the Chat view step by step, and other Matrix servers ([[Matrix at Northfield University]]) | none | none |
| Mail | IMAP, writing, signing and encrypting ([[Mail]]); the view opens with `Ctrl+Shift+M` | `Ctrl+Shift+M` | Everywhere |
| Mail view keys | Move: `j` `↓` `k` `↑` and `Shift+J` `Shift+K` (also `Ctrl+J` `Ctrl+K`) for folders, `h` `l` out of and into the pane ([[Mail]]); mark with `x`; search with `/` and `t` | `j` `↓` `k` `↑` `Shift+J` `Ctrl+J` `Shift+K` `Ctrl+K` `h` `l` `x` `/` `t` | Mail view |
| Mail actions | Read `u`, flag `s` `f`, delete `d` `Delete` and `Shift+D` for the local copy, move `m`, write `c`, reply `r`, reply all `Shift+R`, forward `Shift+F`, sync `Ctrl+R`, accounts `a` | `u` `s` `f` `d` `Delete` `Shift+D` `m` `c` `r` `Shift+R` `Shift+F` `Ctrl+R` `a` | Mail view |
| Mail attachments and outbox | Next attachment `]`, open `o`, save `Shift+O`, take a mail back `z`, edit a draft `e`, retry `Shift+S`, sent mails only here `Shift+U`, load from the server `Shift+L`, the menu `Menu` `Shift+F10` | `]` `o` `Shift+O` `z` `e` `Shift+S` `Shift+U` `Shift+L` `Menu` `Shift+F10` | Mail view |
| Mail buttons | The Alt keys of the open mail: import, close, reply, reply all, forward, read, flag, move, delete; none on macOS | `Alt+I` `Alt+C` `Alt+R` `Alt+A` `Alt+F` `Alt+U` `Alt+G` `Alt+M` `Alt+D` | Mail view |
| Markdown preview | The preview button of a note ([[Editor]]) | `Alt+P` | Note view |
| Menu button | The ⋯ menu of a note, and the menu of a note or mail ([[Window layout]]) | `Alt+D` | Note view |

# N

| Feature | What it does | Keys | Section |
|---|---|---|---|
| NetBox | Link to the devices, addresses and networks of your NetBox and see what a link stands for; it only reads ([[NetBox]]) | none | none |
| New note | A new note: name, then folder, asked in the command palette box ([[Command palette]]) | `Ctrl+N` | Everywhere |
| New tab | A new tab ([[Tabs]]) | `Alt+N` | Note view |
| Notifications | The bell in the status bar, the banner and the list of what happened (tasks due today so far), per source on/off and how often ([[Notifications]]) | `Ctrl+Shift+H` `Ctrl+Shift+X` `Ctrl+Shift+R` `Ctrl+Shift+A` | Everywhere |
| Notes and links | A vault is a folder of markdown files that link with `[[wiki links]]` ([[Notes and links]]) | none | none |

# P

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Page keys | Move the cursor a page (the visible height less a line) down or up in the same column, Shift extends the selection; in vim normal mode a whole page like vim and half a page ([[Editor]]) | `Page Down` `Page Up`; in vim normal mode `Ctrl+F` `Ctrl+B` (`normal.page_down`, `normal.page_up`) and `Ctrl+D` `Ctrl+U` (`normal.half_page_down`, `normal.half_page_up`) | Note view; Vim-style editing, normal mode |
| Paste as Markdown | Paste the web page on the clipboard as Markdown at the cursor, with scripts and styles dropped ([[Editor]], [[Keyboard shortcuts]]) | `Ctrl+Alt+V` (macOS: `Cmd+Option+V`; Windows: none, you bind one) | Note view |
| Panes | Split right, and move through the panes ([[Window layout]]): `Ctrl+0` the left sidebar, `Ctrl+1` to `Ctrl+9` the Nth pane; in vim normal mode `Space w h` `Space w l` one place left and right, `Space w j` `Space w k` next and previous pane | `Ctrl+\` `F6` `Shift+F6` `Ctrl+0` `Ctrl+1` `Ctrl+2` `Ctrl+3` `Ctrl+4` `Ctrl+5` `Ctrl+6` `Ctrl+7` `Ctrl+8` `Ctrl+9` `Space w h` `Space w l` `Space w j` `Space w k` | Everywhere; Main views (search and find) |
| Paperless | Find, link, download and upload documents of a Paperless-ngx server; nothing is sent until you type the completion prefix or ask for an upload ([[Paperless]]) | none | none |
| Paste as Markdown | Paste the web page on the clipboard as Markdown at the cursor ([[Web clipper]]) | none (bind one in Settings → Keybindings) | Format |
| PDF | Export notes, read PDFs ([[PDF]]) | none | none |
| People | Contact notes ([[Tags and people]]) | none | none |
| Post-quantum | Keys and connections that a future quantum computer cannot read from recorded traffic; which ones Shale uses and what to choose ([[Connection security and keys]]) | none | none |

# Q

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Base | A `.base` file opens in a tab with the table of each of its views; `![[x.base]]` and a `base` block draw one in a note ([[Bases]]) | double-click an entry to open it | Tabs, reading view |
| Query block | A fenced block `shale-query` lists the notes a query finds, as a list or a table, and follows the vault ([[Query blocks]]) | in vim normal mode `j` `k` `Shift+K` `Enter` `i` | Vim-style editing, normal mode |
| Quick switcher | Find or create a note by typing a few letters ([[Search and pickers]]) | `Ctrl+P` `Ctrl+O` | Everywhere |
| Quote | The quote button ([[Editor]]) | `Alt+Q` | Note view |

# R

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Reading view | The note without the markup ([[Reading view]]) | `Ctrl+E` | Everywhere |
| Reopen a closed tab | Open the tab you closed last in this pane again, at its place ([[Tabs]]); `global.reopen_tab` | `Ctrl+Shift+T` | Everywhere |
| Ribbon | The first ten items of the ribbon by position ([[Window layout]]); none on macOS | `Alt+1` `Alt+2` `Alt+3` `Alt+4` `Alt+5` `Alt+6` `Alt+7` `Alt+8` `Alt+9` `Alt+0` | Everywhere |

# S

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Save | Save now (notes also save by themselves) ([[Notes and links]]) | `Ctrl+S` | Everywhere |
| Search | Search notes, mail and posts, sources and the filter form ([[Search and pickers]], [[Search syntax]]) | `Ctrl+Shift+F`; in the results `j` `↓` `k` `↑` `Shift+J` `Ctrl+J` `Shift+K` `Ctrl+K` `Shift+Tab` `Tab` `Ctrl+Shift+G` | Everywhere; Search results |
| Search everything | Search the text of notes, mail and posts from every main view ([[Search and pickers]]) | `Space f g` | Main views (search and find) |
| Settings | The settings window ([[Settings reference]]) | `Ctrl+,` | Everywhere |
| Shared lists | The shopping lists of a household and other lists of an add-on such as [[KitchenOwl]]; tick off, add and change amounts ([[Shared lists]]); *Show the shared lists* (`global.shared_lists`) has no key until you give it one | `↑` `↓` `Home` `End` `PageUp` `PageDown` `←` `→` `Ctrl+↑` `Ctrl+↓` `Enter` `/` `Tab` `Shift+Tab` `Esc` `F5` `o` `Shift+A` `l` `Space` `e` `a` `Ctrl+Z` `w` | Shared lists (the view or the panel has the keyboard); Everywhere |
| Sidebars | Show or hide the left and the right sidebar ([[Window layout]]); the right one has no key on macOS | `Ctrl+B` `Alt+,` `Alt+.`; macOS `Cmd+B` | Everywhere |
| Sounds and videos | Players for audio and video in your notes ([[Sounds and videos]]) | none | none |

# T

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Table | The table button; in a table cell Shift+arrows select cells (fixed) ([[Editor]]) | `Alt+A` | Note view |
| Tabs | Next and previous tab, in the order of the tab bar; macOS `Cmd+Opt+←` `Cmd+Opt+→` only ([[Tabs]]) | `Ctrl+PageUp` `Ctrl+PageDown` | Everywhere |
| Tags | Tags and tag suggestions ([[Tags and people]]) | none | none |
| Tasks | Every to-do of the vault in one list; check a task in vim normal mode, the reading view and the list ([[Tasks]]) | `Space Space` | Main views (search and find) |
| Templates | New note from template in the file list's menus, Insert template in the note's ⋯ menu; `{{date}}`, `{{prompt:…}}` and other placeholders ([[Templates]]) | none | none |
| Themes | Light and dark colour themes ([[Themes]]) | none | none |
| Text file | A text or source code file opens in a tab you can edit (saved as typed) with line numbers and the colours of its language; `![[tool.rs#L10-L40]]` embeds lines of it, `[[tool.rs#L120]]` scrolls to a line ([[Text and code files]]) | none | none |
| Thesis bar | A second row of buttons for citations, labels, markers and parts; off at first ([[Writing a thesis]], [[Editor]]) | none at first (`note.thesis_bar`) | Note view |
| Thesis bar menus | The Insert, Part and Captions menus as lists with the keyboard in them ([[Editor]]); `note.thesis_insert`, `note.thesis_part`, `note.thesis_captions`; none on macOS | `Alt+Shift+T`, `Alt+Shift+P`, `Alt+Shift+C` | Note view |
| Thesis bar label and formula | Label what the cursor is on; open the formula builder ([[Editor]]); `note.label`, `note.formula`; none on macOS | `Alt+Shift+N`, `Alt+Shift+E` | Note view |
| Thesis sample | A complete small thesis as a folder of notes, to read, export and copy ([[Writing a thesis]]) | none | none |
| Thread view | The mails of one conversation: previous and next message, and the overview, which has no default key ([[Thread view]]) | `Ctrl+Shift+PageUp` `Ctrl+Shift+PageDown` | Everywhere |

# U

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Unlinked notes | The notes and drawings no link connects: orphans or without backlinks, by date changed or name; the ribbon icon after the keyboard ([[Unlinked notes]]) | none | none |
| Updates | New releases: notify, download or install ([[Updates]]) | none | none |
| User guide | This guide, built into Shale ([[Start here]]) | `F1` | Everywhere |

# V

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Vault settings | What travels with a vault ([[Vault settings]]) | none | none |
| Vim-style editing | Normal mode, counts (`3j`, `2dd`), `d` `c` `y` with motions and text objects (`ciw`, `di"`), the jump list, `Space` sequences, folds with `zc` `zo` `zM` `zR` ([[Editor]]) | fixed (and the entries of Alternate view, Find a file, Search everything, Tasks, Boards, Link preview, Panes, Folding) | Vim-style editing, normal mode; Main views (search and find) |

# W

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Web clipper | A browser extension saves the page or the selection you are reading as a note, with its pictures ([[Web clipper]]) | none | none |
| Wiki links | Link to a note by name, with suggestions ([[Notes and links]]) | `Alt+L` | Note view |
| Window layout | Ribbon, sidebars and dialogs ([[Window layout]]) | see Ribbon, Sidebars, Panes | Everywhere |
| Writing a thesis | Chapters as notes, citations, numbered figures, tables and equations, front matter, the lists and the exports ([[Writing a thesis]]) | none | none |

# Z

| Feature | What it does | Keys | Section |
|---|---|---|---|
| Zammad | The tickets of your helpdesk as notes: queries, an incremental sync on one computer, attachments and tags ([[Zammad]]) | none | none |
