# Shared modules: look here before you write a helper

One line for each module of the **base** and **shared** layers of [`tests/layers.txt`](../tests/layers.txt)
([ADR-0066](decisions/0066-ui-structure.md), DEV-124): what it does, and when to use it. If your
task needs something that sounds like a line below, use that module; do not write a second one
(DRY is a MUST). If nothing fits, `grep` for the verb you are about to write before you start
(`(sel + 1) %`, `try_recv`, `DEBOUNCE`, `Window::new`), and put what two features need in a shared
module, not in one feature.

`tests/layers.rs` checks that every base and shared module has a line here and that no line names a
module that is gone. A line is `- ` + the module in backticks + what it does and when to use it, written
from the module's own doc comment. Add yours when you add a module of those layers, under the
heading of its purpose.

Layers: **base** has no window and no feature; **shared** may use base and shared; a feature uses
base and shared, never another feature.

## Files, paths and the vault on disk

- `fsutil` the one place that writes user data to disk (atomic writes, create-new, copy-new, no following of links); use it for every file you save, never `fs::write` or `File::create`. A settings file of Shale's own that holds secrets and that a person may keep as a link (`config.toml`) is replaced with `fsutil::replace_if_unchanged_private` (owner-only, follows a link at the path), only after the file was read and, when it changed, taken in (`Config::save`, CFG-095, #1534). The write, create, copy, rename and read functions are the crate `crates/shale-fsio`, which `fsutil` re-exports and the add-ons depend on, so there is one implementation (DATA-004, #1366); a place that must call `fs::write` and the like itself is a named exception of `fsutil/guard_tests.rs`, never an unmarked call. A change of a note that was read goes through `vault::replace_note_file` (`Vault::edit_note` and the callers that hold no vault), which replaces the note only if it still holds the bytes that were read (`fsutil::replace_existing_if_unchanged_in`, #1430), never `fsutil::write_atomic_in` over an existing note's text. Code that works on bytes (a merge conflict, a file with markers, the contacts run, the layout note, a canvas, the scrub of purged text) uses its byte core `vault::replace_file_bytes(root, rel, read, bytes)` (and `vault::write_file_bytes(root, rel, Some(read) | None, bytes)` when the file may not have been there at the look: `None` makes it only if it is still not there, #1433), which answers `Written` or `Changed { copy }` (the conflict copy made of a third version, if any), and `NOTE_TRIES` for the number of tries (#1432).
- `vault_consent` the yes that is given once per vault to something that writes into it (`given`, `give`, one file per asker, device-local, never in the vault); ask with it before any first write of a feature that fetches files.
- `vault_path` a path inside the vault that has been checked (relative, no `..`, no root); turn every path a person types into a `VaultPath` before it reaches the disk.
- `userdirs` the only place that asks for the user's folders (settings, data, cache, home, documents); use it instead of the `dirs` crate, so a test never touches the real folders.
- `work_dir` a private temporary folder for one run of a program that works in files, removed when dropped; use it for a TeX compile or an unpacking.
- `device_local` where the state of a vault that a cloud client or share carries lives (outside the vault, per computer); use it to place `state.json` and undo files.
- `conflict` parses the file names of conflict copies of cloud clients and of Shale and finds the original; use it to recognise a conflict copy by name.
- `unpack` reads a `.zip` or `.tar.gz` archive into a folder with one checked rule for names and kinds of entry; use it for templates and any archive from outside.
- `limits` the named caps for everything decoded or parsed from outside (bytes, items, pixels, time budgets, image formats); use it for the size or time limit of a decoder, never a number of your own.
- `xml_limits` parses XML from outside with limits on the depth, the attributes of an element and the namespaces; use it instead of `roxmltree::Document::parse`. `shale-dav` and the XWiki add-on keep an equal copy of it (a test checks that).
- `svg_safe` parses SVG from outside (no DTD, no svgz, a depth and size limit) and resolves its pictures only inside the given folder; use it instead of `usvg::Tree::from_data`.
- `known_vaults` the vaults Shale knows (name and canonical path), kept in the global config; use it to list, add or find a vault.
- `logins` the logins registry (EXT-194): the name, server and user name of a login that add-ons' accounts can name, with its password in the keyring (`shale/login/<id>`); use it for a login of a server that more than one add-on may use, never to keep a password in a file.
- `vault_state` versioned JSON files with migrations, and the per-vault files in `<vault>/.shale/`; use it for any settings or state file that must survive a format change. `vault_state::keep_copy` keeps a version of a file that is not replaced as `<name>.conflict-<date>` beside it, once for each version (a copy of the same bytes is found, not made again, CFG-095); use it, not `aside_name` and `create_new`, for a conflict copy of a settings file.
- `crash_report` the report of a crash of the window (CRASH-002 to CRASH-008): its text and limits, the folder `<data>/shale/crashes` (user only, the 10 newest kept, a mark for a report that was not shown), the rule of a crash that repeats and the copies of tab lists; use it to write, list or read a report, and read a report file only through `load`, which checks it as input.
- `notice_stack` draws the notices at the bottom left of the window (the recovery folder, a crash that could not show its window, a kept post) one above the other by their measured height; draw every such notice with `notice`, never at a place of its own.
- `recovery` puts text that could not be saved at exit into the recovery folder and tells the person at the next start; use it when a buffer cannot be written.
- `trash` what is in the vault's `.trash/<date>/` and its automatic emptying; use it to list or tidy the trash (moving to it is in `vault`).
- `source_folders` the one function that says which folders Shale itself fills from an outside source; use it to leave them out of orphan and link rules, ignore rules, publishing and the personal-data check.

## The vault and its index

- `vault` the vault: a folder of notes and drawings with an index of links, tasks and tags; use it to read the notes, backlinks, outgoing links and file entries. A note's bytes are read as text with `vault::decode_note` / `read_note_bytes` (a byte order mark and a single-byte encoding stay in the form) and written with `encode_note`; `vault::bytes_may_hold(bytes, text)` says whether a file that cannot be decoded (`decode_note`) may still hold a text, also as UTF-16 with or without a mark, for the code that must name such a file and not pass it over (CHAT-577).
- `vault_cache` what the window works out from the whole vault (backlinks, unlinked mentions, tasks) and keeps while the vault is unchanged; use it when a view needs those and must not scan again each frame.
- `vault_watch` the system's file watching (inotify, FSEvents, ReadDirectoryChangesW); it only says that something changed or events may be lost, the scan finds out what.
- `linkage` the one rule for which notes and drawings are linked (behind `orphan`, `no-backlinks` and the unlinked view); use it, do not count links yourself.
- `tree_kit` the parts of a tree view beside a reading pane: the shape of a tree, its visible rows and folds, the row painting helpers and the two columns with a draggable border; use it for a new tree view (the ticket tree and the forge view do).
- `tree_rows` the rows of the file list, made once per state of the vault, sort and open folders; use it to draw the file list, not to walk the vault per frame.
- `note_create` the one function that makes a new note (`create(root, folder, name)`, `create_path`): VAULT-010 naming, the folder made, after-create hooks (`on_created`); use it for every note a person creates, never `new_note_path_in` and `create_file`.
- `note_props` the `created:`, `modified:` and `priority:` properties in a note's front matter and how a save stamps them; use it to read or set those.
- `note_types` the registry of what a note can be (Shale's types and those the add-ons declare, the `type:` values of the vault), for the colours and the filter of the graph; use it to ask the type of a note or the colour of a type, never to match `type:` text yourself. `note_types::known` is the one list of the `type:` values (name, keys, folder, private, whether a person may change a note to it).
- `note_rules` the registry of text rules for notes that add-ons write (is it a note of its own, how an item is redacted, and for the history search by block id (`reach`): who a note is, whether it holds an item, the previews of a quote, the copies, how an item is taken out by its block id, which items are deleted and not vouched for as typed by a check line; and how a note of a registered layout follows a rewrite by the host: `register_layouts`, `rewritten`); use it in history purge, holding window and link rewrites without naming an add-on.
- `publish_rules` the vault's publishing rules (which notes are private or chosen, which files may leave); use it in every export and publisher, so none applies its own.
- `name_match` the names a person types against (file names, paths, titles, aliases) normalised once and kept until the vault's names change, and the typed text normalised once (`Needle`); use it to score typed text against names in any list, never `fuzzy_score` per name per frame.
- `search_all` the one search over notes, the mail index and the post index as grouped hits; use it for the picker and the sidebar search.
- `search_sources` the registry of sources the search over everything looks at (notes, mail, posts, chat), with label and prefix letter; use it to add or list a search source.
- `search_form` the filter and sort form widget (tag, property, due, orphan, folder, text, all/any) that edits a query text; use it for boards, sidebar search and picker.
- `search_render` how a search hit is drawn: the line rendered like the editor, or raw, with the found text marked; use it to draw hits.
- `fts_query` builds the FTS5 query from what a person typed, never raw; use it for mail search and the post index.

## Windows, dialogs, pickers and keys

- `dialog` the `Dialog` window every dialog goes through (movable, resizable, scrolls, modal dim, Esc and close); use it for a dialog, never `egui::Window::new`.
- `field_select` selects all the text of a one-line field (the palette, the search box, a lane rename, the find bar) through one function; use it instead of loading and storing a `TextEditState` yourself.
- `file_picker` one file and folder picker for the whole app (`ask` with a key, `take` the answer on a later frame); use it whenever you need a path from the person.
- `picker` the picker window (text field, filtered hits, keyboard) over a `Source`; use it for a quick-open style list of choices.
- `overlay` the one owner of Esc for the layers on top of the window; a layer calls `register` each frame it is open and `take_esc`, so one press closes one layer.
- `palette` the command palette (Ctrl+Shift+P): a registry of commands (`set_source`, `Command`, `When`, `Run`) listed with fuzzy match and recent first, and `Palette::ask(Step::Text | Choice | Folder | Person | Event)` for a flow of questions in the same box (`Event` takes its rows as data, `palette::EventRow`, so the palette imports no calendar); use it for a command that should be findable, or for a question that would otherwise be a dialog of its own.
- `clickable` what a clickable label or row looks like and does (pointing hand, hover, focus, no selection); use `clickable` or `button_like` for anything that is a button but not a button widget.
- `key_badges` the badges that show the Alt key of a button while Alt is held; use it for buttons that have a key.
- `key_overlay` the overlay that shows the keys pressed (`--overlay keys`): chips of the last chords and the vim mode and command, for recordings and screen sharing; it needs no feature, the app feeds it.
- `keys` the key registry: every definable action with id, label, scope and default bindings, and the `Keymap` that finds the action of a key press; use it to add a keyboard action (one line in `actions!`).
- `virtual_list` a long list of rows of different heights that draws only the rows in view; use it for any list that can have thousands of rows.
- `file_drag` what a drop of files from the file list does on a note, a mail or a chosen target, and the text of the link it makes; use it for drag and drop of files.
- `registry` the registry core: ordered entries under a validated key `<addon-id>/<name>`; use it when a part of the app lists sources, engines or views without a closed `enum`.
- `vault_lock` the lock on a vault that the window and every `shale` command take (CLI-013), shared to work and exclusive to import or sync; take it before a process of its own changes files of a vault.
- `one_state` one reading of a vault that no sync, restore, move or import is in the middle of (DATA-040); use it around everything that reads notes and files to send or write elsewhere.
- `busy` what runs in the background now (tasks with a label and Cancel, no second start of the same action); use it to show and guard every long job.
- `diag` the facts about this Shale that a bug report or a log may carry (version, system, size class of the vault, add-ons, settings that differ), allow-listed by construction; use it for any text that leaves the computer and describes the setup, never collect those facts by hand.
- `diagram_canvas` the canvas of a diagram view that names no diagram format: the world-to-screen view with zoom and pan, the grid, the undo history, the hit-test and selection-box geometry, colour helpers and the chrome of floating panels (DRAW-022); a drawing view and a later diagram view use it, never the other way round.
- `events` the UI event log `shale-events` (JSON Lines: input, script steps, views, tabs, dialogs, vim mode, jobs), off unless a run asks, with an allow-listed event type, no text of a person without the content opt-in and only a marker while a secret is typed; use `EventLog::record` for anything a recording, a test or a bug report should see of what the window did.
- `sinks` the plan, the input folder and the write-back of a push of a sink (an add-on that sends notes elsewhere): limits, pages of 500, hashes by size and time, copies on demand, the checked taking of `state.json` and `status.json`; `sinks::held_names` finds the names of held-back files that a sent note writes by hand (a property, HTML, a note sent whole) and gives the words (ADDON-046); `sinks::new_note` marks a note made or moved into a sink's home folder with the sink's note property (the first after-create hook); `sinks::footnotes` says which footnotes of a note a sink is not sent or may not show (ADDON-045); `sinks::shown` chooses the lines of a result the page draws (errors first) and words what it leaves out (EXT-203); use it for anything that hands a run's notes to an add-on.
- `push_status` the push state of notes (in sync, changed, refused, never sent) as a file, its marks for the file list and their colours; use it for any source that pushes notes.

## Background jobs, programs, network and secrets

- `run_mark` the mark of a run in the data folder (version, start of the run, start of the computer), written by the normal window that holds the instance lock and removed at every end that is no crash; the next start reads it first and keeps a notice that the last run did not end properly (CRASH-009, CRASH-010); use `end` or `settle` where a new way of ending the program is added.
- `session_end` hears the system end the session (SIGTERM, SIGHUP, SIGINT; `WM_ENDSESSION` on Windows) and sets a flag the window reads in `logic`; `install` it only for a start with a window, read `process().requested()`, say `finish()` when the saving is done (DATA-038, DATA-027).
- `jobs` background jobs that always end, with a result or the message of a panic; start every slow job through it, never a bare `thread::spawn`. `jobs::catch_job(Job::…)` where a panic is an error in Shale; `jobs::catch` where it is an expected result (a damaged file).
- `job_failure` the name of a job that failed (the enum `Job`, with its translated sentence), one report for each place and run in the folder of crash reports, kept apart from the reports of crashes, and the notes the window shows (CRASH-012); add a value of `Job` for a new kind of job, never a text of your own.
- `scheduler` when an idle window next needs a frame: a tick names its due time (`wake_at`, `wake_in`), the window asks egui for one repaint at the earliest and for a safety frame at least once a minute; use it for every timer that is looked at in a tick (autosave, state save, undo, a day change), never a `request_repaint_after` of your own for a due time, and `scheduler::now` / `advance` for the clock a test moves.
- `program` finds the external programs (ffmpeg, pandoc) and starts them confined or unconfined, with the usual folders added to `PATH`; use it to run or find an external program.
- `proc_run` runs a program without a shell, in its own process group, with timeout and cancel, and ends its children too; use it for TeX and managed installs.
- `sandbox` runs a program with only the files and network it needs (the policy is yours to compute); use it for programs that run what a note or template carries.
- `exe_paths` finds programs and measures their folders (`path_with`, `find_in_path`, `folder_bytes`) for code that runs a program Shale installed or the person has.
- `finder_path` the `PATH` of an app macOS starts from Finder, with the Homebrew folders appended; use it before looking for a program.
- `pandoc_limit` the memory limit of every pandoc run (`run`, `run_with`); use it, never a bare pandoc call.
- `download` downloads a file with `curl` (size limit, timeout, stop flag; the redirects are followed by `http_redirect`, public addresses and https only); use it for the TeX install and the update check.
- `media_download` downloads a public media file (https only, no login, only public servers) for the picture cache, feeds and the clipper.
- `http_curl` the HTTP client for account-based features (CalDAV, forges, Zammad, social, OAuth2, link previews), on the system `curl`, with credentials on stdin; use it for every HTTP request.
- `http_redirect` the one redirect core (hop limit, every hop checked and pinned); `http_curl` and the host connections go through it, so do not follow redirects yourself.
- `connector_hosts` the hosts the person allowed redirects to for each connector (Settings, Data) and the question about a redirect to a host that is not on its list; use it to build the `Grant` of a connector's server (`http_curl::server_grant`), never to follow a redirect.
- `connlog` the local connection log (`connections.log` in the data folder: time, who, host, port, verdict, bytes, duration; never a path, header or content; 30 days, 5 MiB): `record(&Line)` for every connection made or refused, `read()` newest first and `clear()` for Settings, Data, Connections; use it from every place that opens a connection, and never write a log of your own.
- `grant` the hosts and ports a connection may reach (the account's own server and the hosts it names), pure data and matching; `connect::Grant` is the same type, re-exported; used by `http_redirect`, `http_curl` and `download`.
- `netguard` classifies addresses only this computer or its network can reach and pins a request to the checked address; use it before a request to a server name a stranger supplied.
- `netlimits` the numbers of one connection and one run (connect, idle and handshake timeouts, the 2 GiB byte budget, 8 connections at once) that the broker and the host-opened streams of extensions share; use them, never a number of your own.
- `eyeballs` connects to a list of checked addresses like Happy Eyeballs (families interleaved, a new attempt every 250 ms, the first to connect wins, SEC-099); use it for every connection to resolved addresses, never a loop of `connect_timeout`.
- `broker` the connection broker for confined programs (`shale --broker`, `shale --relay`): a SOCKS5 endpoint per sandbox run that checks the peer, the grant, the addresses and the first bytes (SNI or Host), splices the bytes and logs each connection; talk to it only through `BrokerSpec`, `write_spec`, `read_ready` and `write_peer`.
- `oauth_loopback` the generic half of a browser sign-in: loopback listener, check of the answer and PKCE; use it for any OAuth2 sign-in.
- `secret` `Secret`: a password or token wiped from memory when dropped and locked out of swap; use it for every secret in memory.
- `secrets` account secrets in the system keyring instead of the settings file; use it to store or load a password or token. `secrets::for_file` only adds to the keyring; `secrets::forget_unused` removes the entries of accounts that a saved list no longer uses, and is called once the file is known to hold that list (CFG-095). The entries of a removed mail, social, login or add-on account are **noted** (`secrets::leaving::Leaving`, owned by the window) and deleted by the one save function (`settings_file::save_settings`) after a save that left the file holding the settings (`SaveOutcome::in_file`), never at the removal, and never an entry that was stored again after the note (CFG-096). The Paperless token of a vault is noted the same way (`note_paperless`) and settled by that vault's own save (`app/paperless_token.rs`, DMS-064).
- `git` the core git service: runs the system `git` with argument lists (never a shell), confined, with file history, ignore rules, the personal-data guard, LFS, credentials, trust, install and the history purge (its long parts run without the tree lock, `git/purge/local.rs`, and a stopped run is finished by the next one, `git/purge/recovery.rs`, CHAT-573; the one-time new search for messages deleted earlier is `git/purge/earlier*.rs`, CHAT-576); use it for any git call (the remote sync cycle is `gitsync`). Its parts: `git::TreeLock` and `git::TreeGuard` are the lock on the files of one vault (SYNC-013, SYNC-145): `TreeLock::for_vault(root)` is the same lock for the same root (stored form of the path) for every caller in the process, `no_vault()` a free lock of none; a write takes it or is handed the `TreeGuard`, calls `covers(root)` first and counts renames, moves, trash and restore with `moved()`; a path worked out before the lock is compared with `moves()` under it. Never `TreeLock::default()` (tests only). `git::names` is file names as git gives them (bytes), without loss: `paths`/`path_of` (bytes to `PathBuf`), `key`/`key_bytes`/`path_of_key`/`show_key` (a path as a key in a stored list: the text, or a NUL and the hex of the bytes; the way back; CHAT-563), `literal`/`exclude_literal`/`rev_path` (`:(literal)…`, `<rev>:<path>` as `OsString`), `os_string` (an argument made of bytes), `show` (lossy, for words only), `refuse_unholdable` (a name that is not UTF-8 on a system that cannot hold it); use it for every name that comes from or goes back to git, never `String::from_utf8_lossy` or `rel_to_string` for it (SYNC-140). `git::same_name` is names that the disk of the vault takes as one (`Note.md` and `note.md`, one name in two Unicode forms): `find_pairs` (pure, near linear, the disk confirms with `disk_takes_as_one`), `result_names`/`refuse_result` (the names of a merge's result before anything is touched), `head_pairs`/`head_pair_names` (what `HEAD` holds already: leave these names out of every commit, `unstage`), `words`, and `core_ignorecase` (the `-c` setting of every git call); use it before any new commit path adds or commits names in the vault's own repository (SYNC-142, SYNC-143).
- `instance` one Shale per user: a second start hands its folder or file to the running one over a user-only socket; use it for single-instance and the command line to the running app.
- `opener` opens things with another program (browser, mail program, viewer) after checking them; the only place that starts `xdg-open`, `open` or `ShellExecuteW`.
- `own` the rule for the person's own text in a note that Shale or an add-on keeps up to date (OWN-001 to OWN-028): the check line, the blocks, the three-way update of a part, the rebase after a rewrite by the host (it keeps the source's value, so the source's old text is nothing new), the merge of two versions, the note kinds that the host reads (`kinds`) and the note for an export (`output`). Pure: text in, text out.
- `autostart` adds or removes the entry that starts Shale at login (XDG, LaunchAgent, Windows); the system entry is the truth.
- `console` attaches the Windows release build to the console of its parent, for command-line output.
- `env_lock` the machine-wide lock of the podman test stacks; every ignored env test calls `hold` first.

## Text, data and time helpers

- `markdown` pure Markdown parsing: wiki links, tasks, tags, headings, fences, embeds; use it for any reading of note text; `markdown::without_yaml_comments` cuts the YAML comments (`# …`) off the front matter before its values are read; `markdown::line_index` answers which line a byte is on, how many lines there are and where a line starts, from the lines found once per text, so use it instead of counting the `\n` from the top. Its parts for raw HTML tags: `markdown::html_raw`, `html_attrs`, `html_url` the raw HTML tags of a text: where the blocks and tags are, their attributes and `ADDRESS_ATTRS`, and what an address is (`html_url::kind`: the one place that says what a web, mail or phone address is); `markdown::html_out` is the one step that takes a tag with an address out of the text for the PDF, LaTeX and Typst exports (`export_prep::raw_html_out`); use them, not a scheme list of your own.
- `text_memo` what is worked out of a text (its fenced lines, its front matter, the outline's headings, the toolbar's pressed buttons) kept while the text is the same, compared with a kept copy so that a stale answer is impossible (`get_with`: an answer that depends on more, such as the selection, is made again when that changes); use it to make a whole-note scan once per change of the text, not once per place that asks.
- `doc_text` the text of an open note (`NoteDoc::text`) with a revision that every write moves (`DerefMut`), so what is worked out of the whole text is kept under a number and a frame compares the number, not the text or a hash of it (EDIT-291); the text box edits through `DocText::edit`, which moves it only when the editor reports a change.
- `html_markdown` HTML to Markdown and small text helpers for networks, chat and the clipper (entities, safe link addresses, plain text of a post); use it for converting outside HTML.
- `remote_text` makes text from other people inert before it is written into a note (links, embeds); use it for every post, chat message and mail you import. `remote_text::replace_nul` turns U+0000 into U+FFFD at every entry of text from outside (#1487).
- `ui_text` helpers to shape a line of text for a label, a post's links and opening a web address; use it so no source uses another for this.
- `encoding` base64 (standard and URL), percent and form encoding (`percent_path` for a path with its `/`), and the character sets of text (UTF-8, UTF-16, Windows-1252, ISO-8859-1, -2 and -15, Windows-1250 and -1251, KOI8-R: hand-written tables, `Charset::decode_single`, `encode_single`, `from_label`, and `detect`, which finds the set a file is in, ADR-0079); use it for any text that is not UTF-8 and for base64 and percent encoding, never a crate or a second table.
- `digest` SHA-256 (bytes or hex), SHA-1 (only to find a broken transfer) and FNV-1a (a short stable file name for an address).
- `kept_file` the read, the write and the remove of a file that Shale keeps on this computer for later, outside a vault (the kept post, the chat messages that could not leave): a read of at most a given size, a whole atomic write into a folder of 0700 with a file of 0600, and a remove that does not mind a missing file; use it for such a file, never your own `fs` calls.
- `random` random bytes and ids from the operating system; use it for ids and nonces.
- `time` date and time without a date library: civil dates, day numbers, local time, named time zones, a freezable clock; use it for every date calculation and for the month names (`MONTHS`, `MONTHS_SHORT`: English, also what RFC 2822 and IMAP need), never a list of your own.
- `today` today's date as a name; use it to name folders and records by day.
- `config` the app settings, saved as commented TOML in the config folder; use it to read or add a setting. Its part `config/merge.rs` is the three-way merge of `config.toml` for lists whose entries have an identity (`LISTS`, `ONE_VALUE`); add a list of objects to `Config` only with a decision there (a test fails otherwise); `vault_state::merge_value` is for the vault settings and keeps a list as one value (CFG-095).

For add-ons (crate `shale-source-protocol`): `words` splits the text of a search into words and says whether texts hold them (EXT-520); use it in every add-on that searches word by word.

## Appearance: theme, fonts, colours

- `pulse` the soft box in the accent colour that beats and fades, to pull the eye to a place (a picked setting, the line a jump landed on); use it for any such highlight.
- `i18n` the texts of the window as Fluent messages (`i18n/<tag>.ftl`, English the source, German first-class, drop-in files untrusted) with per-key fallback; use `tr("key")`, `tr_args` and `tr_count` for every text of a translated area, never a literal.
- `theme` the palette and egui style of the theme, and the spacing raster; use it for every colour and spacing, never a literal.
- `themes` the themes of the window (Shale's own, built-in, the user's folder) and which one is in use.
- `fonts` fonts and text sizes per area of the window and the egui fonts that follow from the settings; use it to get the font of an area.
- `font_list` the fonts of the font picker, each family drawn in its own font, loaded only for rows in view.
- `syntax` syntax highlighting of fenced code blocks and inline code, cached per block; use it for any code you colour.
- `cursor_style` the shape of the note editor's text cursor, its rectangle, blink phase and the rest after 10 s without input.

## Note content: blocks, tables, formulas, pictures

- `callout` callouts (`> [!type] Title`): the head of the line, types and aliases, model, palette and icons; use it to read or draw one.
- `carousel` a `> [!carousel]` quote of embeds: finding it, its slides and the flat form the exports use.
- `caption` the caption under an embedded picture, drawing, PDF, video or sound, and how it is cut to the room; editor and PDF share it.
- `embed_size` how big an embed is drawn, one rule for the editor and the PDF export.
- `code_box` fenced code drawn as a box with a language badge and a copy button in the editor preview.
- `colour_tags` coloured highlight and font colour as inline HTML (`<mark>`, `<span style>`, `<u>`, `<sub>`, `<sup>`): read tolerantly, written in one form.
- `quote_levels` the level of a `>` line and the colour and width of each level's bar; use it for reader and editor.
- `task_box` paints the box of a task and the dot of a list bullet; use it where text makes room for them.
- `table` Markdown pipe tables: find, parse, column widths, and lay out as a grid; editor and reader both use it.
- `table_grid` editing a cell in place and resizing a table drawn as a grid in the editor.
- `table_select` the rectangular selection of table cells in the grid.
- `math` math typesetting in pure Rust (TeX subset parsed, laid out, drawn on screen or in PDF); use it for a formula.
- `formula_builder` the dialog that writes or changes a formula of a note, and the text edits an insert makes.
- `formula_menu` the right-click menu on a formula (copy as text or image, edit).
- `media` inserting files with `[!` (path completion, copy into the media folder) and the media kinds and file types; use it to classify or insert a file. `media::remake` makes the picture a download saves (EXT-449 to EXT-452: size and location); use it for every picture that must be saved without its location, never a metadata edit of your own.
- `image_cache` pictures of feeds, chat and web notes fetched by worker threads into a cache folder; use it for avatars and previews, the window never waits.
- `web_images` images from the web alone on a line of a note, shown from a cache file.
- `people` the people of the address books beyond one note each: which notes are in an address book (`people::books::in_books`, the one comparison of a path with the book folders) and contact groups (`people::groups`: what a group note is, the group block with its markers, what changed in a save or since `groups-seen.json` last knew the note (`people::groups::seen`), the update of the notes that hold a block); use it to ask whether a note is in a book or a group, never compare book folders yourself. Also the colours of the people (`people::colour`: `is_person`, `with_colours` for a pass over many links, `of_email`, `of_name`, `views` for a dot or a text on the screen, `export` for paper and web) and written addresses (`people::addresses`: `parse_addresses`, `emails_in`, `clean_name`). `people::groups::is_second_copy` says whether a path is the conflict copy of a note that exists: a copy is no second person, so every list of people leaves it out (SYNC-133). The merge of a person note by its properties in a sync is internal to `gitsync` (`people_front`, `people_merge`, `people_step`, SYNC-130). What waits for the person's answer (`people::waiting`, PPL-060): `list` is the one list for every view, the waiting files are read and written only through `store`, and an answer only through `answer`.
- `properties` the display model of a note's front matter (summary line, typed card, which keys are technical); no UI.
- `properties_ui` draws the front matter in the reading view from the `properties` model.
- `lists` smart editing of lists, to-dos and headings (Enter continues, Tab indents; `take_key_edit` is the key handling of the note editor and the capture window text box) and finding web links in text.
- `format` the text transforms of the formatting toolbar, pure functions on a string and selection.
- `format_bar` the formatting toolbar above a note; it returns the command of a click.
- `note_entries` the one list of what can be put into a note: name, what is typed for it, and the action whose key does it (EDIT-328); a menu or button that offers an entry takes it from here.
- `heading_levels` the bar that warns when headings skip levels and moves them.

## The note editor and reading view

- `landing` the landing of a jump from elsewhere (a search hit, a heading link, a task, a backlink): the view scrolls to the place again until the heights above it are known; use it (`Landing`, `start`, `give_way`) for a jump that opens a place in a note, never a single scroll.
- `editor` the markdown editor text box: colours markdown, shows links, follows clicks, suggests note names; use it to show editable note text. Its `view` layer is the only code that reads the text box's state and galley text and converts between positions of the note and of the box (`Base`, `View`, `Sel`).
- `editor_cache` what the editor works out from the whole text and keeps (parse, layout, galley, marks), so a blinking cursor does no work.
- `editor_preview` which lines of the editor's preview stay raw.
- `block_cuts` the one rule that cuts a note into blocks (after a blank line, never inside front matter, a fence, a formula, a comment or a wrapper), read line by line by the editor's format and the block table of the windowed editor; use it to find where a note may be cut, never write a second rule.
- `note_blocks` the block table of a note: its blocks (the cuts of `block_cuts`) with their bytes, chars, lines and heights, found by byte, char, line or height, followed by edits; the editor's window is made from it (#399); use it to find a place of the note or the height above it without reading the note.
- `stitch` lays the note out block by block and stitches the galley, so a typed key lays out one block.
- `text_buffer` the note's `String` as egui's text box edits it, with the byte of a char found by counting 64 bytes at a time instead of walking the chars; use it for the text box of a long text.
- `text_select` selecting and copying the text a view shows: `paint` and `label` draw a selectable text, `region` is what Select all is about, `view` gives a view its menu, `entries`/`more_entries` are the menu entries; use it for any text a view paints itself.
- `text_menu` the right-click menu (Cut, Copy, Paste, Select all) of a one-line text box: `text_menu::edit` draws the box and adds it; use it for a field that a person pastes a path or a name into.
- `galley_index` a lookup over a laid-out note (which char starts which line and row) so markers and badges are placed without asking egui for each position.
- `fold` the blocks of a note that can be folded, the fold state and its commands; no UI.
- `fold_ui` what the editor draws for folds (marker, badge, summaries).
- `find` the match engine of the find bar and Vim's `/`, pure functions over text (regex, linear time); use it for any text search with options.
- `find_bar` the find bar of an open note: state, search and the one line it draws.
- `reader` the reading view: renders a note without markdown syntax, with clickable links, toggling checkboxes and embeds.
- `reader_find` the find bar over the reading view, matches painted over each block.
- `outline_follow` which line of the note is at the top of the visible text, per tab, for the Outline panel, and what the panel reads of the note's text (`parsed`: headings, their lines and links, once per text).
- `panel_settle` when the panels that read the open note's text look at it again: a copy of the text and an `epoch` that moves 0.3 s after the last key (at most twice a second), at once for another note, a click or a change of the vault, plus the due time for the scheduler (`Settle::tick`, `due`); use it for anything a side panel or the status bar works out from the open note's text, never a timer of your own.
- `vim` Vim-lite editing on note text with a character cursor and no UI.
- `undo` the undo history of notes, kept per note and stored as small edits, and its files in the vault.
- `link_assist` link helpers for any text box: `[[` suggests notes and drawings, `[[p ` people, `[!` the file picker.
- `link_list` what the `[[` and `![[` list shows besides the file name (kind, folder, written text, order).
- `link_pages` a list of hits that a server gives page by page: where one search goes on (`Feed`), what the last line says (`Rest`) and the drawn part of a long list, which asks for more only when the person moved near its end (`Scroll`); use it for any list of a server's search (EXT-464).
- `link_beside` the card beside the open list of a link source: what the list reports, when the card is asked for (`Beside`, egui's clock given by the caller) and where it stands (`place`); it draws and asks nothing.
- `link_card` the card of a web link that an add-on knows: which addresses have one (`source_for`: server, path and the manifest's forms), the cards kept in memory (`Cards`, the time given by the caller) and their drawing; it asks nobody.
- `link_chip` the chips of web addresses that an add-on knows (the state and the title in place of a bare address, a hover card): a registry of decorators that answer from what the host holds; use it to draw such an address, never a lookup of your own, and note that it changes only the look. `active` says whether anything can be asked at all and `generation` moves when the answers may have changed (the reading view and the editor's rendered lines, FRG-217, use them).
- `link_prefix` the `[[x ` completions of add-ons (`p` and `d` are Shale's): one registry of link sources (owner, name, icon, prefix in force; `entries`), a registry of prefixes with the source that lists rows from the host's own data, the open list, and `markdown_link`, which makes the `[label](address)` of a pick safe for a label and an address from outside; use it for any link that text from a forge, a mail or a server goes into.
- `link_preview` the floating link preview of Vim-lite normal mode and the web page reader behind it.
- `link_picture` the small pictures of link sources: what is drawn notes a wish, the window takes the wishes (two out per add-on) and hands the answer back, decoded off the window's thread and kept in memory only (`Pictures`, `Shown`); use it for any picture a link source answers, never a blob or a file.
- `link_search` a link source that asks a server while the person types: when a search leaves and for which account (pause, one out per account, what is kept), the rows and links made from checked hits, with no egui and the caller's clock (`Search`), and the registry's source for it (`Server`); use it for the list of any add-on's link source, do not ask a server from a `link_prefix::Source` another way.
- `link_file` what a download through a link source is made of before any byte moves: the choice of size and location and its words, what a name ending already says (HEIC, RAW), the ending told by the content and a safe file name (`file_name`, `ending_of`); use it for any saved picture that a server names.
- `link_row` the links of add-ons (`[[links]]`) at the host's places: draws them dimmed or not with "and N more" and hands back the click; use it for any place of EXT-239, do not draw an add-on link yourself.
- `tag_assist` tag completion while typing and the list assist it shares with link completion.
- `cite_assist` completion of citation keys and labels while typing; the source of the list entries.
- `insert_assist` the callout-type list after `[!` and the `!` menu of insert actions.
