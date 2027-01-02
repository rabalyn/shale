//! The settings file as text (CFG-009): TOML with a description comment above every setting.
//! The file is written by `to_toml` and read by `decode`; `Config` itself is still serde, so the
//! file goes through the same versioned loading as the vault's JSON files (CFG-004, CFG-007).
//! Every setting has a description, the keyboard layout of the keymap too (KEY-066, CFG-009).

use super::Config;
use crate::addon_settings::{self, Section};
use crate::registry::Registry;
use serde_json::{Map, Value};

/// The first lines of the file.
const HEADER: &str = "\
# Shale settings (this computer, all vaults).
#
# Edit this file in Shale (Settings, \"Open settings file\") or in any other editor; Shale
# notices the change. Shale writes the whole file again whenever a setting changes and
# writes the comments again too, so comments you add yourself do not stay. Settings that
# this version of Shale does not know are kept as they are. A line you remove takes its
# default. Passwords and tokens are kept in the system keyring when there is one.
";

/// The comment above a setting this version of Shale does not know.
const UNKNOWN: &str = "Not known to this version of Shale (a newer version, or typed by hand); kept as it is.";

/// What the cache settings say for "forever" / "no limit": TOML has no null.
const NONE_WORD: &str = "none";

/// Every setting of the file with its description: the key (nested keys joined with `.`; the
/// entries of a list of tables count as one) and what it does. A setting the file can hold has
/// a row here, or the test `cfg_009_every_key_of_the_file_has_a_description` fails.
const DESCRIPTIONS: &[(&str, &str)] = &[
    ("version", "Format version of this file. Do not change it."),
    ("vault", "The vault that was open last; it opens again at the next start."),
    ("vaults", "The vaults Shale knows, the one opened last first: the start screen lists them. Names are only used on this computer."),
    ("vaults.name", "What the vault is called in the window. An empty name becomes the name of the folder."),
    ("vaults.path", "The folder of the vault."),
    ("reopen_last_vault", "true: Shale opens the vault opened last at start; false: it always starts on the start screen."),
    ("mcp_enabled", "true: an AI tool may use Shale through `shale mcp` (MCP over standard input and output). Tools that change things are confirmed in the Shale window each time. false (the default): `shale mcp` refuses to start (Settings > Vault)."),
    ("ctrl_to_follow", "true: a link is followed only with Ctrl+click; false: a plain click follows it."),
    ("new_notes_next_to_current", "true: a note made from a red link goes next to the current note; false: into the vault's top folder."),
    ("update_links_on_rename", "true: renaming a note changes the links to it in other notes."),
    ("interface_size", "The size of the whole window in percent, 80 to 200 (Settings > Fonts, Ctrl+Plus, Ctrl+Minus or Ctrl and the mouse wheel). It is saved on this computer."),
    ("dark_canvas", "true: drawings are drawn on a dark canvas."),
    ("signal_tints", "true: the boxes of devices in a drawing are tinted by their place in the signal way; the files are not changed."),
    ("language", "The language of the window: \"system\" (the language of the computer; English when Shale has none for it), \"en\", \"de\", or the name of a file in the i18n folder next to this file without .ftl (Settings > Appearance)."),
    ("theme", "The colours of the window. A theme is a built-in one or an Alacritty theme file in the themes folder next to this file (Settings > Appearance)."),
    ("theme.name", "The theme by name, such as \"Shale\", \"Dracula\" or the name of a file in the themes folder. An unknown name gives Shale."),
    ("theme.follow_system", "true: the theme follows the system's light or dark mode, using light and dark below instead of name."),
    ("theme.light", "The theme used while the system is in light mode (needs follow_system)."),
    ("theme.dark", "The theme used while the system is in dark mode (needs follow_system)."),
    ("fonts", "The fonts and text sizes. With same_everywhere on, [fonts.all] is used everywhere and the tables of the single areas are not; with it off, each area has its own."),
    ("fonts.same_everywhere", "true: one font and size (fonts.all) for every area; false: each area uses its own table below."),
    ("fonts.all", "Used for every area while same_everywhere is true. The size is the size of dialogs and menus in points; the editor's text is drawn 11 % larger, as it always was."),
    ("fonts.all.family", "The name of an installed font family such as \"DejaVu Sans\"; leave the line out for Shale's own font. A font that is not installed is replaced by Shale's own."),
    ("fonts.all.size", "The text size in points, 8 to 48."),
    ("fonts.ui", "Dialogs, menus, sidebars and everything not listed below."),
    ("fonts.ui.family", "The name of an installed font family such as \"DejaVu Sans\"; leave the line out for Shale's own font. A font that is not installed is replaced by Shale's own."),
    ("fonts.ui.size", "The text size in points, 8 to 48."),
    ("fonts.editor_raw", "The raw markdown text in the editor, and the raw lines around the cursor in the preview."),
    ("fonts.editor_raw.family", "The name of an installed font family such as \"DejaVu Sans\"; leave the line out for Shale's own font. A font that is not installed is replaced by Shale's own."),
    ("fonts.editor_raw.size", "The text size in points, 8 to 48."),
    ("fonts.editor_rendered", "Rendered text: the lines of the markdown preview and the reading view."),
    ("fonts.editor_rendered.family", "The name of an installed font family such as \"DejaVu Sans\"; leave the line out for Shale's own font. A font that is not installed is replaced by Shale's own."),
    ("fonts.editor_rendered.size", "The text size in points, 8 to 48."),
    ("fonts.mail", "The mail view."),
    ("fonts.mail.family", "The name of an installed font family such as \"DejaVu Sans\"; leave the line out for Shale's own font. A font that is not installed is replaced by Shale's own."),
    ("fonts.mail.size", "The text size in points, 8 to 48."),
    ("fonts.calendar", "The calendar views."),
    ("fonts.calendar.family", "The name of an installed font family such as \"DejaVu Sans\"; leave the line out for Shale's own font. A font that is not installed is replaced by Shale's own."),
    ("fonts.calendar.size", "The text size in points, 8 to 48."),
    ("fonts.social", "The feed view."),
    ("fonts.social.family", "The name of an installed font family such as \"DejaVu Sans\"; leave the line out for Shale's own font. A font that is not installed is replaced by Shale's own."),
    ("fonts.social.size", "The text size in points, 8 to 48."),
    ("readable_width", "true: the text of a note stays in a comfortable column; false: it uses the full width."),
    ("show_left", "true: the left panel (files, search) is shown."),
    ("show_right", "true: the right sidebar is shown."),
    ("forge_icon_placed", "true: the Forges icon was brought to the ribbon once; Shale does not bring it back after it was taken off."),
    ("sidebars", "Where the icons of the window are: the ribbon on the left and the views of the right sidebar."),
    ("sidebars.ribbon", "The icons of the ribbon, top to bottom, by id. Empty: the default order."),
    ("sidebars.right", "The views of the right sidebar, top to bottom. None: one view with all panels."),
    ("sidebars.right.icons", "The icons of this view's menu bar, left to right, by id."),
    ("sidebars.right.active", "The id of the icon this view shows."),
    ("sidebars.right.weight", "The share of the sidebar's height this view takes; 0: an equal share."),
    ("sidebars.hidden", "The icons that were removed; the context menu of the ribbon brings them back."),
    ("file_sort", "The order of the file tree: NameAsc, NameDesc, ModifiedDesc, ModifiedAsc, CreatedDesc or CreatedAsc."),
    ("inline_images", "true: pictures show inside the editor; the link shows while the cursor is on it."),
    ("line_numbers", "true: a column with line numbers sits left of the text in the editor."),
    ("date_prefix_new_notes", "true: a note made by Shale (new note, red link, quick switcher) is named YYMMDD_name.md with today's date; its title line shows the name without the prefix."),
    ("properties_in_editor", "How the editor shows the properties (front matter) of a note: Folded (one line), Card (the typed card of the reading view) or Raw."),
    ("properties_in_reader", "How the reading view shows the properties (front matter) of a note: Folded (one line), Card (the typed card of the reading view) or Raw."),
    ("properties_card_lines", "The most lines of text the card of the properties is high, 3 to 40: a taller card is clipped in the editor (its marker shows all of it) and scrolls in the reading view."),
    ("numbered_headings", "true: the headings of a note (# and deeper) are shown with numbers 1, 1.1, 1.2; a note's front matter numbered-headings: true or false overrides it."),
    ("format_toolbar", "true: the formatting toolbar is shown above the text of a note."),
    ("thesis_toolbar", "true: the thesis bar (citations, references, labels, markers, parts, captions and the formula builder) is shown under the formatting toolbar for every note; false: only for a note with bibliography, thesis-part, float-numbering or latex-template in its properties, or on a tab that switched it on."),
    ("toolbar_size", "The size of the toolbar's buttons in percent of the base size, 80 to 200."),
    ("toolbar_buttons", "The buttons of the formatting toolbar's row, by name: bold, italic, strikethrough, highlight, inline_code, highlight_colour, font_colour, heading, bullet_list, numbered_list, task, quote, align_left, align_center, align_right, link, insert, clear. No key: the standard row. What is not in the row is in its ⋯ menu."),
    ("link_preview_width", "The width of the link preview (Shift+K in vim-style editing) in points; dragging its edges changes it. At least 240, at most the window."),
    ("link_preview_height", "The height of the link preview in points; dragging its edges changes it. At least 160, at most the window."),
    ("peek_hover_delay_ms", "How long the pointer rests on a link to a note, in a note, the reading view or a drawing, until the preview of the note opens, in milliseconds (default 1000); 0 turns it off."),
    ("keyboard_layout", "The keyboard layout of the key labels in the keymap (Settings, Keybindings, Keyboard, and the Keymap tab): us, uk, de (German and Swiss German), fr, es, it, nordic or us-intl. Left out: the layout of the system (Windows: the first keyboard layout of the user; macOS: the current input source; Linux: the KDE or GNOME setting, the X11 or console setting), else the one of the language of the system, else us. Written only when your choice differs from that."),
    ("settings_tab_width", "The width of the tab list of the Settings window in points; dragging its border changes it. At least 60, at most half of the window. Left out: as wide as the longest tab name."),
    ("left_sidebar_width", "The width of the left sidebar in points; dragging its border changes it (at least 170, at most 520). Left out: 260."),
    ("right_sidebar_width", "The width of the right sidebar in points; dragging its border changes it (at least 200, at most 560). Left out: 290."),
    ("addon_tree_width", "The width of the tree beside the reading pane in the view of an add-on (the Zammad tickets) in points; dragging the border between them changes it (at least 240, and the pane keeps at least 320). Left out: about a third of the view."),
    ("font_colours", "The font colours of the toolbar's palette, each as [red, green, blue] (0 to 255)."),
    ("highlight_colours", "The highlight colours of the toolbar's palette, each as [red, green, blue] (0 to 255)."),
    ("note_type_colours", "The colours you chose for the note types of the graph (Settings, Graph), one table per type; a type without one has the colour of the colour scheme. A colour stays here while the add-on of its type is off or removed."),
    ("note_type_colours.id", "The type: person, note, drawing, board, mail, event, clipping, chat, missing, other, or <add-on id>/<type id> for the type of an add-on."),
    ("note_type_colours.colour", "The colour as [red, green, blue] (0 to 255)."),
    ("live_preview", "true: the editor draws every line but the cursor's rendered (Markdown preview)."),
    ("preview_raw_lines", "How many lines before and after the cursor line stay raw in the preview."),
    ("table_cell_edit", "true: a click on the grid of a table edits that cell in place."),
    ("media_volume", "The volume of the media players, 0.0 to 1.0."),
    ("media_play_button_opacity", "How opaque the round play button over a player's artwork is, 0.0 to 1.0."),
    ("media_libraries", "The library folders of this computer: media outside the vault that notes link as ![[@Name/folder/file.mp4]]. The same name on another computer can be another folder."),
    ("media_libraries.name", "The name notes use in the link, after the @ (letters and digits; capitals do not matter)."),
    ("media_libraries.path", "The folder on this computer that the name stands for."),
    ("outside_files", "What a picked, pasted or imported picture, PDF, sound or video from outside the vault gets: Ask, Copy (a copy in the media folder) or Link (the link points to the file where it is). Other files are always copied."),
    ("system_file_dialog", "true: choosing a file or a folder opens the dialog of the system first (the xdg-desktop-portal on Linux, the native dialog of Windows and macOS), and Shale's own picker only when there is none. false: Shale's own picker always (Settings > Vault)."),
    ("web_images", "true: an image from the web, ![](https://…) alone on a line, loads when the editor or the reading view shows it (Shale asks the server for it with curl); false: a box says where it comes from and a click loads that one image."),
    ("calendars", "The calendars of the calendar panel: files on this computer and CalDAV calendars."),
    ("calendars.id", "A name that identifies the calendar; do not reuse it."),
    ("calendars.name", "What the calendar is called in the window."),
    ("calendars.color", "The colour of the calendar's events, as #rrggbb."),
    ("calendars.enabled", "true: the calendar is shown."),
    ("calendars.sync_minutes", "CalDAV: load the calendar again every this many minutes; 0: only at the start and by hand."),
    ("calendars.type", "\"local\" (an .ics file on this computer), \"caldav\" (a server) or \"addon\" (a calendar that an add-on offers)."),
    ("calendars.file", "local: the path of the .ics file."),
    ("calendars.addon", "addon: the id of the add-on that offers the calendar, such as \"caldav\"."),
    ("calendars.account", "addon: the id of the add-on's account the calendar belongs to."),
    ("calendars.collection", "addon: the add-on's own name for the calendar (its address on the server for CalDAV)."),
    ("calendars.url", "caldav: the address of the calendar on the server."),
    ("calendars.username", "caldav: the user name."),
    ("calendars.password", "caldav: the password. It is kept in the system keyring when there is one and then not written here."),
    ("logins", "The logins registry: a server and a user name that more than one add-on may use (Settings > Add-ons > Logins). The password is in the system keyring, never here."),
    ("logins.id", "A short name made when the login was made; accounts and the keyring use it, so do not change it."),
    ("logins.name", "What the login is called in the windows."),
    ("logins.url", "The address of the server."),
    ("logins.user", "The user name; empty for a server that needs no login."),
    ("week_starts_monday", "true: calendar weeks start on Monday; false: on Sunday."),
    ("calendar_own_addresses", "Extra addresses of yours for each CalDAV account, as \"user@host\" = [\"shared@example.com\"]. An event counts as declined only when every address of yours that is invited declined."),
    ("calendar_own_addresses.*", "The other addresses of yours at this CalDAV account (\"user@host\"), such as [\"shared@example.com\"]."),
    ("recent_actions", "Troubleshooting: true keeps the last few minutes of actions (keys pressed, clicks, which windows opened) in memory for a bug report, without note text or typed text. They are never written to disk and never sent by Shale; Settings → Help can copy them."),
    ("input_log", "Troubleshooting: true records the keys pressed, the mouse and what the window shows to a file (JSON Lines), not the text you type or the names of your notes. Nothing is recorded in password fields."),
    ("vim_mode", "true: notes are edited the way Vim does (normal, insert and visual mode)."),
    ("cursor_shape", "The text cursor while typing: bar (before the character), bar_after, block or underline."),
    ("normal_cursor_shape", "The text cursor in vim's normal mode: bar, bar_after, block or underline."),
    ("cursor_blink", "true: the text cursor blinks, and stands still, shown, after 10 seconds without a key or a click; false: it stays on."),
    ("esc_cursor", "Vim-style editing: where Esc from insert mode puts the cursor. stay: on the character right after the typing; step_back: one character back, as in Vim."),
    ("mail_accounts", "The e-mail accounts (IMAP) of the mail view. Passwords are kept in the system keyring, never here."),
    ("mail_accounts.id", "A name that identifies the account (letters, digits, - and _); it is the account's folder in the mail store."),
    ("mail_accounts.name", "What the account is called in the window."),
    ("mail_accounts.host", "The IMAP server."),
    ("mail_accounts.port", "The IMAP port: 993 for ImplicitTls, 143 for StartTls."),
    ("mail_accounts.user", "The user name for the IMAP and SMTP servers."),
    ("mail_accounts.auth", "How the account signs in: Password or OAuth2."),
    ("mail_accounts.security", "How the IMAP connection is secured: ImplicitTls or StartTls. There is no unencrypted choice."),
    ("mail_accounts.oauth_provider", "OAuth2 only: Google, Microsoft or Custom."),
    ("mail_accounts.oauth_client_id", "OAuth2 only: the client ID registered with the provider."),
    ("mail_accounts.oauth_auth_url", "OAuth2 with the Custom provider: the authorization address."),
    ("mail_accounts.oauth_token_url", "OAuth2 with the Custom provider: the token address."),
    ("mail_accounts.oauth_scope", "OAuth2 with the Custom provider: the scope asked for."),
    ("mail_accounts.smtp_host", "The SMTP server that sends mail; empty: sending is not set up."),
    ("mail_accounts.smtp_port", "The SMTP port: 465 for ImplicitTls, 587 for StartTls."),
    ("mail_accounts.smtp_security", "How the SMTP connection is secured: ImplicitTls or StartTls."),
    ("mail_accounts.from_name", "The sender name of sent mail."),
    ("mail_accounts.from_address", "The sender address of sent mail; empty: the user name, when it is an address."),
    ("mail_accounts.signature", "Text added below a new mail and above the quote of a reply."),
    ("mail_accounts.server_stores_sent", "true: the server keeps a copy of sent mail by itself (Gmail), so Shale does not add one."),
    ("mail_accounts.user_agent_header", "true: sent mail carries a User-Agent header (off: more privacy)."),
    ("mail_accounts.pgp_key", "The fingerprint of this account's OpenPGP key in GnuPG; empty: none."),
    ("mail_accounts.smime_key", "The fingerprint of this account's S/MIME certificate in GnuPG; empty: none."),
    ("mail_accounts.sign_by_default", "true: new mail is signed by default."),
    ("mail_accounts.preferred_standard", "The standard a new mail uses to sign and encrypt: OpenPgp or Smime."),
    ("mail_accounts.notify_folders", "Folders of this account whose new mail the notification center announces, such as [\"INBOX\", \"Work\"] (names as the server spells them or as they read). Empty: the Inbox only; a single empty name: no folder. Set by the Notify boxes of the account dialog."),
    ("mail_sync_minutes", "The mail view fetches new mail every this many minutes; 0: only with the Sync button."),
    ("mail_mark_read", "true: opening a message in the mail view marks it read on the server."),
    ("mail_mark_read_secs", "... after this many seconds; 0: at once."),
    ("mail_undo_secs", "Seconds a sent mail waits in the outbox, where it can be pulled back; 0: send at once."),
    ("mail_encryption_consent", "When the consent to decrypted local mail storage was given. Without this line encryption is off. Do not add it by hand."),
    ("auto_convert_canvas", "true: opening an Obsidian canvas turns it into an editable drawing without asking."),
    ("cable_colours", "true: a drawing that is opened shows its cables in colours; set to what was last chosen."),
    ("cable_colours_by_kind", "true: the colours of the cables are one hue for each kind of wiring, not one for each cable."),
    ("cable_hues", "The colour of each kind of cable that is not the default one (Settings > Drawings), by group: picture, extension, network, fibre, audio, control, usb, power, other."),
    ("cable_hues.*", "A colour: red, orange, green, cyan, blue, violet, yellow, brown, grey, or #rrggbb."),
    ("docx_import", "true: a Word file (.docx) that is dropped or added in the Import dialog becomes a note, made by pandoc (Settings > Import). false: it is saved as an attachment."),
    ("pandoc_path", "The pandoc program for the Word import. Empty: it is looked for in PATH and the usual places."),
    (
        "import_header_list",
        "true: an imported e-mail, event or social post also gets its properties as a list (From, To, Date, When, Where, Author, Source, ...) below the title. false: the properties are only in the front matter (Settings > Import).",
    ),
    (
        "import_skip_signatures",
        "true: the Import dialog starts with the signature parts of an e-mail (smime.p7s, signature.asc) and the pictures of its signature block unticked. false: they start ticked like other attachments (Settings > Import).",
    ),
    (
        "import_leave_out_quoted",
        "true: the Import dialog starts with 'Leave out quoted mails' ticked: an imported e-mail keeps only the text its sender wrote, not the earlier mails it quotes. false: the quoted mails stay (Settings > Import).",
    ),
    ("social_accounts", "The Mastodon and Bluesky accounts of the feed view. Their tokens are kept in the system keyring when there is one."),
    ("social_accounts.id", "A name that identifies the account, such as \"mastodon:ada@mastodon.social\"."),
    ("social_accounts.network", "\"mastodon\" or \"bluesky\"."),
    ("social_accounts.server", "The https address of the server (the Mastodon instance, or the Bluesky server)."),
    ("social_accounts.handle", "What you sign in with: \"ada@mastodon.social\" or \"ada.bsky.social\"."),
    ("social_accounts.display_name", "What the account is called in the window."),
    ("social_accounts.scopes", "Mastodon: the permissions the token was given at sign-in, such as \"read write\". Without \"write\" Shale asks you to sign in again before it likes, boosts or posts. Not a secret."),
    ("social_accounts.post_language", "The language the last post of this account had, as a two-letter code such as \"de\" (\"\" = none). The next post of the account starts with it; without it the setting social_post_language decides. Not a secret."),
    ("social_accounts.secret", "The access token or app password. It is written here only when there is no system keyring."),
    ("chat_accounts", "The Matrix accounts of the chat view. The session of a real account is not kept here."),
    ("chat_accounts.id", "A name that identifies the account, such as \"matrix:@ada:example.org\"."),
    ("chat_accounts.user_id", "The Matrix user id, such as \"@ada:example.org\"."),
    ("chat_accounts.homeserver", "The https address of the homeserver."),
    ("chat_accounts.display_name", "What the account is called in the window."),
    ("chat_accounts.demo", "true: a made-up account with made-up rooms, which talks to no server."),
    ("chat_accounts.archive_consent", "When the consent to store this account's decrypted chats as plain notes in the vault was given. Without this line nothing of the account is saved or archived. Do not add it by hand."),
    ("chat_accounts.auto_archive", "The rooms of this account that are archived automatically, one note per room and month."),
    ("chat_accounts.auto_archive.room", "The Matrix id of the room."),
    ("chat_accounts.auto_archive.since", "Seconds since 1970: the messages from then on are archived."),
    ("chat_archive_folder", "The folder, below the addons folder of the vault, that saved and archived chats go into, such as \"Chat\". Below it each account and room has a folder of its own, with the year and the month below that."),
    ("chat_archive_attachments", "true: the pictures and files of rooms that are archived automatically are also saved into the data folder of the chat archive, below the addons folder of the vault, up to the size limit below. Needs the consent of the account."),
    ("chat_hold_hours", "How many hours a note of the chat archive, and the files it links in its data folder, must stay unchanged before the file history and the git sync take it in. A deleted message is then usually deleted before any history holds it. 0 switches the wait off."),
    ("chat_purge_synced", "true: deleted chat messages are also removed from the git history that other devices and the server already have. This rewrites the history and force-pushes it (with a lease), and Shale asks before each run. false (the default): only the file history of this device and commits that were never pushed are purged."),
    ("chat_send_key", "The key that sends a message from the input box of a room: \"ctrl_enter\" (the default; Ctrl+Enter, Cmd+Enter on macOS, sends and Enter adds a line) or \"enter\" (Enter sends and Shift+Enter adds a line). Enter never sends while an input method is composing."),
    ("chat_send_undo_seconds", "Seconds that a sent message is held back on this computer before it goes to the server, so that Undo takes it back (0 to 30; 0 switches the hold off)."),
    ("chat_read_receipts", "Whether other people see that you read a room: \"off\" (the default), \"private\" (only your own devices and the server know) or \"public\" (the room sees it). Applies to every account."),
    ("chat_typing_notices", "true: the room sees that you are typing. false (the default): nothing is sent while you type. Applies to every account."),
    ("chat_exclude_insecure_devices", "true: encrypted messages are sent only to devices that their owner has signed with their own keys. false (the default): as in Element X, to every device except those of a verified person who has an unsigned device or a new identity, which stops the send. Applies to every account."),
    ("chat_preview", "true (the default): the input box of a room shows a preview of the message as other clients will show it, until it is switched off in the box. false: the preview starts off."),
    ("chat_archive_max_file_mb", "The largest file, in megabytes, that the automatic archive saves by itself. A larger one stays \"not saved\" in its note and can be saved by hand from its message."),
    ("social_last", "The account and feed shown last in the feed view."),
    ("social_replies", "true: saving a post includes the replies of other people (the last choice in the Import dialog)."),
    ("social_post_language", "The language a new post in the feed view starts with, as a two-letter code such as \"de\" or \"en\" (ISO 639-1); \"\" names none. It starts as the language of the system. You can change it for each post in the compose box."),
    ("social_check_minutes", "Minutes between looks for new posts in the feeds open in tabs; 0: never."),
    ("caches", "How long each cache is kept. A number, or \"none\" for forever (ages) or no limit (sizes and counts)."),
    ("caches.picture_days", "Social pictures: days since a picture was fetched."),
    ("caches.picture_mb", "Social pictures: the size of the folder in MB."),
    ("caches.web_picture_days", "Pictures from the web: days since an image was fetched."),
    ("caches.web_picture_mb", "Pictures from the web: the size of the folder in MB."),
    ("caches.post_days", "Social post index: days, by the date of the post."),
    ("caches.posts_per_account", "Social post index: posts kept per account."),
    ("caches.mail_backups", "Mail index backups: how many of the newest are kept."),
    ("caches.broken_days", "Damaged mail index copies: days, by the date in their name."),
    ("caches.debug_log_mb", "The key recording of the troubleshooting log: its size in MB."),
    ("caches.undo_days", "Undo histories: days since a step was made."),
    ("tex", "The TeX that exports notes to PDF through LaTeX templates."),
    ("tex.engine", "Which TeX is used: Auto (the managed TeX Live when it is installed, else the lualatex of PATH when it is new enough), System (the lualatex of PATH) or Managed (the TeX Live Shale installs)."),
    ("git", "The git that Shale runs for sync, and the git that Shale can install."),
    ("git.choice", "Which git is used: Auto (the git of PATH when there is one, else the one Shale installs), System (the git of PATH) or Managed (the git that Shale installs; where Shale installs only git-lfs, the git of PATH with that git-lfs)."),
    ("git.updates", "What Shale does about new versions of the git it installed: Off (no request is made), Notify (look 30 seconds after the start and weekly, and say when there is one) or Install (also install it). SHALE_UPDATES=off switches it off."),
    ("history", "The file history: Shale keeps earlier versions of your notes so that you can go back."),
    ("history.enabled", "Keep the file history (true) or not (false). Versions already kept stay."),
    ("history.coalesce_minutes", "At most one version of a note is kept in this many minutes while you type (1 to 1440)."),
    ("history.idle_seconds", "A version is also kept when a note has had no change for this many seconds (5 to 3600)."),
    ("history.show_panel", "Show the history of the note in a column beside it when the window is wide enough (the X of the column hides it)."),
    ("tex.repository", "The TeX Live repository the managed install and update download from."),
    ("search", "The search over notes, mail, posts and chat messages (Ctrl+Shift+F and Space f g): which sources it looks in and the letters that start a query with one source."),
    ("search.prefix_notes", "The one letter that starts a query for notes only: f gives f:banana. Combined letters work too (fm: is notes and mail). A letter that is another source's, or that would spell a field of the mail, post and chat search (to, in), is not accepted."),
    ("search.prefix_mail", "The one letter that starts a query for mail only: m gives m:banana."),
    ("search.prefix_posts", "The one letter that starts a query for posts only: s gives s:banana."),
    ("search.prefix_chat", "The one letter that starts a query for chat messages only: c gives c:banana. The messages are those the window has loaded."),
    ("search.hit_display", "How the lines of notes that a search found are drawn: follow (like the editor shows notes now: rendered when live_preview is on or the note in view is in the reading view, raw otherwise), raw (the markdown as written) or rendered (bold, links by their text, tags, task boxes). The found text is marked in all of them. An unknown word means follow."),
    ("search.advanced", "The last choice of the Advanced switch of the filter and sort form of the search: true shows the query as text, false as rows (the gear button of the picker and of the sidebar search). A query that does not fit the rows is shown as text whatever this says."),
    ("search.sources", "The sources a query without a prefix looks in and lists, from notes, mail, posts and chat. The buttons above the results change it with Shift+click. An empty or unknown list means all four."),
    ("clipper", "The web clipper's clip target: where the notes of saved web pages go. Shale is the only one that changes these settings; the browser extension asks Shale to change them."),
    ("clipper.vault", "The folder of the vault that saved web pages go to; one of the vaults Shale knows. Left out: the vault opened last. A vault that Shale forgot stays here and is shown as missing; the clips wait until another vault is chosen."),
    ("clipper.folder", "The folder, relative to the addons folder of that vault, where the notes of saved web pages go (default Clips; empty: the default)."),
    ("clipper.rev", "Counts every change of the clip target, so the browser extension notices that its copy is old. Do not change it."),
    ("updates", "What Shale does about new releases on GitHub. SHALE_UPDATES=off in the environment switches it off whatever is set here."),
    ("updates.mode", "Ask (not chosen yet: the first update found asks), Off (no request, no notice), Notify (say a new version is out), Download (download and check it in the background) or Install (download, check and install it; you restart when you like)."),
    ("updates.skipped_version", "The version you chose Skip this version for; it is not announced again (empty: none)."),
    ("updates.last_check", "When the last check for a new release succeeded, in seconds since 1970 (0: never)."),
    ("updates.install_on_start", "A downloaded version that is installed at the next start (empty: none)."),
    ("updates.release_notes", "true: the first start of a new version opens its release notes, and those of the versions skipped on the way, in a tab; false: they open only when you ask in Settings > Updates. A fresh install and a return to an older version never open them."),
    ("dismissed_hints", "The hints that you dismissed for good on this computer, by id (such as the line of the template menu that offers to set up an add-on). Settings > Templates lists them and shows one again."),
    ("addons_move_yes", "The vaults whose source folders (the chat archive, the mail and social imports, the web clips) Shale may move into the addons folder on this computer, by their full path. Shale writes a vault here when you press Move in its question, or Move now in Settings > Vault; without the line it asks before it moves anything. It is never kept inside the vault. Remove a line and Shale asks again."),
    ("shared_lists_side", "The list the side bar showed last, for each add-on with shared lists. It is written by Shale when you choose a list in the panel; the three values are the ids the add-on gave."),
    ("shared_lists_side.addon", "The id of the add-on."),
    ("shared_lists_side.account", "The id of the account."),
    ("shared_lists_side.list", "The id of the list."),
    ("enabled_addons", "The add-ons that are switched on, by id, such as [\"zammad\"] (Settings > Add-ons). An add-on that is not in the list never starts; one that is starts only when something needs it, and stops again when it is idle. The id of an add-on that is not installed stays in the list."),
    ("focus_timer", "The focus timer (Settings > Focus timer): a pomodoro-style timer that runs presets of work and break phases."),
    ("focus_timer.sound", "true: a sound plays when a phase ends (each phase says which); false: none."),
    ("focus_timer.volume", "How loud the sound is, 0.0 to 1.0."),
    ("focus_timer.presets", "The presets of the timer. A preset runs its phases one after the other, round after round. An empty list means the three built-in presets (25/5, 50/10 and 10 minutes with a break of 30 seconds)."),
    ("focus_timer.presets.name", "What the preset is called in the widget."),
    ("focus_timer.presets.loops", "How many rounds the phases run, then the timer stops. Left out: round after round until you reset it."),
    ("focus_timer.presets.phases", "The phases of the preset, in the order they run."),
    ("focus_timer.presets.phases.name", "What the phase is called in the widget, the status bar and the overlay."),
    ("focus_timer.presets.phases.seconds", "How long the phase lasts, in seconds (1500 is 25 minutes)."),
    ("focus_timer.presets.phases.kind", "work or break."),
    ("focus_timer.presets.phases.sound", "What plays when the phase ends: chime (Shale's own), file (the file of sound_file) or none."),
    ("focus_timer.presets.phases.sound_file", "The audio file that plays when sound is file (mp3, ogg, opus, m4a, aac, wav or flac). Without it the chime plays."),
    ("focus_timer.presets.phases.overlay", "true: the window is dimmed while the phase runs (the break overlay, with a Skip button; Esc skips too)."),
    ("focus_timer.presets.phases.image", "A picture (png, jpg, webp, gif or bmp) that the overlay shows."),
    ("notifications", "The notification center (the bell in the status bar): which sources tell you that something happened, and how often. A notification names where it happened, never what a message says."),
    ("notifications.tasks", "Open tasks that are due today or overdue."),
    ("notifications.tasks.enabled", "Notify about tasks that are due today or overdue (true) or not (false). Looked at once when a vault is opened and once a day."),
    ("notifications.tasks.min_minutes", "The least time between two notifications about tasks, in minutes (0 to 1440). Tasks that come in sooner are held and become one notification; 0 notifies every time."),
    ("notifications.popup_width", "The width of the bell's window in points; dragging its edges changes it. At least 260, at most the window."),
    ("notifications.popup_height", "The height of the bell's window in points; dragging its edges changes it. At least 240, at most the room above the bell."),
    ("notifications.message_seconds", "How long a short message and a notification card stay in the corner, in seconds (2 to 60; 8 by default), or 0: until you close them. While the pointer is on one, its time stands."),
    ("notifications.system", "When Shale also tells the operating system's notification service about a notification (a desktop notification; a click on it opens the item): off, background (only while Shale's window does not have the focus; the default) or always. It shows the source, the place, the sender and the title, never message text. Do not disturb holds it too."),
    ("notifications.sounds", "The sounds that play with notifications, one group per source (tasks, calendar, feeds, mail). The focus timer plays its own sounds, set under focus_timer."),
    ("notifications.sounds.tasks", "The sound that plays with a notification of tasks that are due."),
    ("notifications.sounds.tasks.sound", "none, chime (Shale's own) or file (the file of sound_file). Played once for each notification that is shown, never more than once in 3 seconds."),
    ("notifications.sounds.tasks.sound_file", "The audio file that plays when sound is file (mp3, ogg, opus, m4a, aac, wav or flac). Without it the chime plays."),
    ("notifications.sounds.tasks.volume", "How loud the sound is, 0.0 to 1.0."),
    ("notifications.sounds.calendar", "The sound that plays with a notification of calendar reminders."),
    ("notifications.sounds.calendar.sound", "none, chime (Shale's own) or file (the file of sound_file). Played once for each notification that is shown, never more than once in 3 seconds."),
    ("notifications.sounds.calendar.sound_file", "The audio file that plays when sound is file (mp3, ogg, opus, m4a, aac, wav or flac). Without it the chime plays."),
    ("notifications.sounds.calendar.volume", "How loud the sound is, 0.0 to 1.0."),
    ("notifications.sounds.feeds", "The sound that plays with a notification of feed notifications."),
    ("notifications.sounds.feeds.sound", "none, chime (Shale's own) or file (the file of sound_file). Played once for each notification that is shown, never more than once in 3 seconds."),
    ("notifications.sounds.feeds.sound_file", "The audio file that plays when sound is file (mp3, ogg, opus, m4a, aac, wav or flac). Without it the chime plays."),
    ("notifications.sounds.feeds.volume", "How loud the sound is, 0.0 to 1.0."),
    ("notifications.sounds.mail", "The sound that plays with a notification of new mail."),
    ("notifications.sounds.mail.sound", "none, chime (Shale's own) or file (the file of sound_file). Played once for each notification that is shown, never more than once in 3 seconds."),
    ("notifications.sounds.mail.sound_file", "The audio file that plays when sound is file (mp3, ogg, opus, m4a, aac, wav or flac). Without it the chime plays."),
    ("notifications.sounds.mail.volume", "How loud the sound is, 0.0 to 1.0."),
    ("notifications.sounds.chat", "The sound that plays with a notification of a chat message."),
    ("notifications.sounds.chat.sound", "none, chime (Shale's own) or file (the file of sound_file). Played once for each notification that is shown, never more than once in 3 seconds."),
    ("notifications.sounds.chat.sound_file", "The audio file that plays when sound is file (mp3, ogg, opus, m4a, aac, wav or flac). Without it the chime plays."),
    ("notifications.sounds.chat.volume", "How loud the sound is, 0.0 to 1.0."),
    ("notifications.dnd", "Do not disturb: notifications are only listed in the bell, with no banner and no sound, and the bell shows a mark. The focus timer's own sounds are not touched."),
    ("notifications.dnd.manual", "true: do not disturb is on now, whatever the time (the box in the bell's list, Settings and the command global.notify_dnd)."),
    ("notifications.dnd.schedule", "true: do not disturb is on every day from `from` to `to`, local time."),
    ("notifications.dnd.from", "When the daily do-not-disturb time starts, as HH:MM (22:00). Later than `to`: it crosses midnight."),
    ("notifications.dnd.to", "When the daily do-not-disturb time ends, as HH:MM (07:00)."),
    ("notifications.dnd.calendar_breaks_through", "true: calendar reminders still get their banner and sound while do not disturb is on."),
    ("notifications.calendar", "The reminders (alarms) of calendar events."),
    ("notifications.calendar.enabled", "Notify when the reminder of a calendar event is due (true) or not (false). Works with the Calendar view closed; a reminder that came due while Shale was closed rings when it is opened, if it is less than 10 minutes late."),
    ("notifications.calendar.min_minutes", "The least time between two notifications about reminders, in minutes (0 to 1440). Reminders that come due sooner are held and become one notification per calendar; 0 notifies every time."),
    ("notifications.timer", "The end of a phase of the focus timer."),
    ("notifications.timer.enabled", "Notify when a phase of the focus timer ends (true) or not (false); skipping a phase makes no notification."),
    ("notifications.timer.min_minutes", "The least time between two notifications about the focus timer, in minutes (0 to 1440). 0 notifies at every phase end."),
    ("notifications.feeds", "Feeds: the notifications of your Mastodon and Bluesky accounts, and new posts in the feeds open in a tab."),
    ("notifications.feeds.enabled", "Notify about new notifications of your feed accounts (who mentioned, replied to, boosted or followed you; never the post text) and about new posts waiting in feeds open in a tab (true) or not (false). With it on, each account's Notifications feed is checked in the background every `social_check_minutes`, also with no Feeds tab open."),
    ("notifications.feeds.min_minutes", "The least time between two notifications about feeds, in minutes (0 to 1440). Items that come in sooner are held and become one notification per account's feed; 0 notifies every time."),
    ("notifications.mail", "New unread mail in the folders chosen per account (mail_accounts[].notify_folders; the Inbox by default)."),
    ("notifications.mail.enabled", "Notify about new unread mail (true) or not (false). It works without the Mail tab: the sync every mail_sync_minutes finds the mail."),
    ("notifications.mail.min_minutes", "The least time between two notifications about mail, in minutes (0 to 1440). Mail that comes in sooner is held and becomes one notification per folder; 0 notifies every time."),
    ("notifications.chat", "New messages of the rooms of your chat accounts that open in a tab (a muted room and a room set to mentions only follow their setting; never the text of a message)."),
    ("notifications.chat.enabled", "Notify about new chat messages (true) or not (false)."),
    ("notifications.chat.min_minutes", "The least time between two notifications about chat, in minutes (0 to 1440). Messages that come in sooner are held and become one notification per room; 0 notifies every time."),
    ("keybindings", "Keys you changed: the id of an action and its keys. An empty list unbinds the action; an action not listed keeps its default."),
    ("keybindings.*", "The keys of this action, such as [\"Ctrl+Shift+P\"]; an empty list leaves the action without a key."),
];

/// The description of a notification policy of an extension's source (`notifications.extensions."<id>/<name>"`, EXT-063):
/// the entry and its two fields. The sources are not known here (they are registered), so these are not rows of `DESCRIPTIONS`.
fn extension_policy_description(path: &[String]) -> Option<&'static str> {
    match path {
        [n, e] if n == "notifications" && e == "extensions" => Some("The notification policies of the sources that extensions registered, one table for each source under its key <addon-id>/<name>."),
        [n, e, _] if n == "notifications" && e == "extensions" => Some("The policy of one source of notifications that an extension registered, named by its key <addon-id>/<name>. It is kept as it is while the extension is not installed."),
        [n, e, _, f] if n == "notifications" && e == "extensions" && f == "enabled" => Some("Notify about this source (true) or not (false)."),
        [n, e, _, f] if n == "notifications" && e == "extensions" && f == "min_minutes" => Some("The least time between two notifications about this source, in minutes (0 to 1440); 0 notifies every item at once."),
        [c, a] if c == "caches" && a == "addons" => Some("How long the caches that add-ons report are kept, one table for each cache under its key <add-on id>/<cache id> (Settings > Data > How long caches are kept)."),
        [c, a, _] if c == "caches" && a == "addons" => Some("The retention of one cache of an add-on. It is kept as it is while the add-on is not installed."),
        [c, a, _, f] if c == "caches" && a == "addons" && f == "months" => {
            Some("Months since an item's last update after which the add-on's retention removes it (1 to 120); left out: forever, the retention is off. It does nothing until you confirmed it in Data usage.")
        }
        [c, a, _, f] if c == "caches" && a == "addons" && f == "action" => Some("What the retention does: \"delete\" moves the note and its files to the vault's trash, \"anonymize\" keeps the item without the people."),
        [c, a, _, f] if c == "caches" && a == "addons" && f == "confirmed" => Some("true once you said yes to this retention in Data usage; a lower number of months or another action asks again."),
        [c, a, _, f] if c == "caches" && a == "addons" && f == "fetch_months" => Some("The data-collection window, in months since an item's last update: an item not updated within it is not fetched. Left out: every item."),
        [a, _, m] if a == "addons" && m == "migrated" => {
            Some("Set once Shale moved what an older version kept for this add-on (accounts, tokens, data files, retention settings) into the add-on's own places; it is left alone from then on.")
        }
        _ => None,
    }
}

/// The description of a setting by its path in the file (nested keys joined with `.`).
pub fn description(path: &[String]) -> Option<&'static str> {
    let find = |p: &str| DESCRIPTIONS.iter().find(|(k, _)| *k == p).map(|(_, d)| *d);
    if let Some(d) = extension_policy_description(path) {
        return Some(d);
    }
    if let Some(d) = find(&path.join(".")) {
        return Some(d);
    }
    // the entries of a table whose keys are made by the user (the action ids of the keybindings)
    let (_, parent) = path.split_last()?;
    find(&format!("{}.*", parent.join(".")))
}

/// The keys that have a description, for the test that the Settings dialog knows every setting
/// (`settings/registry.rs`).
#[cfg(test)]
pub fn described_keys() -> Vec<&'static str> {
    DESCRIPTIONS.iter().map(|(k, _)| *k).filter(|k| !k.ends_with('*')).collect()
}

/// Where the description of a setting stands in the table: the order of the file; the settings of the
/// registered extensions come after the core's, in the order they were registered.
fn rank(sections: &Registry<Section>, path: &[String]) -> usize {
    let at = |p: &str| DESCRIPTIONS.iter().position(|(k, _)| *k == p);
    let core = at(&path.join(".")).or_else(|| path.split_last().and_then(|(_, parent)| at(&format!("{}.*", parent.join(".")))));
    let core = core.or_else(|| addon_settings::rank(sections, path).map(|i| DESCRIPTIONS.len() + i));
    core.unwrap_or(usize::MAX)
}

/// A key as TOML writes it: bare when it can be, quoted otherwise.
fn key(k: &str) -> String {
    if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        k.to_string()
    } else {
        toml::Value::String(k.to_string()).to_string()
    }
}

fn dotted(path: &[String]) -> String {
    path.iter().map(|k| key(k)).collect::<Vec<_>>().join(".")
}

/// A value on one line.
fn inline(v: &Value) -> String {
    match v {
        Value::Null => format!("\"{NONE_WORD}\""),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => toml::Value::String(s.clone()).to_string(),
        Value::Array(a) => format!("[{}]", a.iter().filter(|v| !v.is_null()).map(inline).collect::<Vec<_>>().join(", ")),
        Value::Object(m) if m.is_empty() => "{}".into(),
        Value::Object(m) => format!("{{ {} }}", m.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| format!("{} = {}", key(k), inline(v))).collect::<Vec<_>>().join(", ")),
    }
}

/// A value, as one line when it is short, otherwise a list with one entry per line.
fn value_text(v: &Value) -> String {
    let line = inline(v);
    match v {
        Value::Array(a) if line.chars().count() > 80 && a.len() > 1 => {
            let items: Vec<String> = a.iter().filter(|v| !v.is_null()).map(|v| format!("  {},", inline(v))).collect();
            format!("[\n{}\n]", items.join("\n"))
        }
        _ => line,
    }
}

/// `text` as `# ` lines of at most `width` characters.
fn comment(out: &mut String, text: &str) {
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + 1 + word.chars().count() > 92 {
            out.push_str(&format!("# {line}\n"));
            line.clear();
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push_str(&format!("# {line}\n"));
    }
}

struct Writer<'a> {
    /// The settings sections of the extensions that are registered (EXT-048)
    sections: &'a Registry<Section>,
    out: String,
    /// the settings without a description
    missing: Vec<String>,
    /// every setting written (tests)
    #[cfg(test)]
    keys: Vec<String>,
    /// a table header was written and nothing after it
    fresh: bool,
}

impl Writer<'_> {
    /// A blank line, unless there is one (or a table header, whose settings follow closely).
    fn gap(&mut self) {
        if !self.fresh && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
        self.fresh = false;
    }

    fn describe(&mut self, path: &[String]) {
        #[cfg(test)]
        self.keys.push(path.join("."));
        let known = description(path);
        let known = known.or_else(|| addon_settings::describe(self.sections, path));
        match known {
            Some(d) => comment(&mut self.out, d),
            None => {
                self.missing.push(path.join("."));
                comment(&mut self.out, UNKNOWN);
            }
        }
    }

    /// The header of a table: an `[addons.<id>]` table that holds what the host keeps for the add-on (its accounts, the marker of the
    /// move from an older version, EXT-104, EXT-108) is described even when the add-on has no settings section of its own.
    fn describe_table(&mut self, path: &[String], map: &Map<String, Value>) {
        let host_keys = matches!(path, [a, _] if a == "addons") && ["accounts", "migrated"].iter().any(|k| map.contains_key(*k));
        if host_keys && description(path).or_else(|| addon_settings::describe(self.sections, path)).is_none() {
            #[cfg(test)]
            self.keys.push(path.join("."));
            comment(&mut self.out, "The settings of one extension that Shale keeps itself: its accounts and the marker of the move from an older version; the extension's own settings, if its manifest has any, are below.");
        } else {
            self.describe(path);
        }
    }

    /// A table: its plain settings first, then its tables and lists of tables.
    fn table(&mut self, map: &Map<String, Value>, path: &mut Vec<String>) {
        let is_list = |v: &Value| v.as_array().is_some_and(|a| !a.is_empty() && a.iter().all(|e| e.is_object()));
        // in the order of the table of descriptions (the order of the fields); what is not in it last, by name
        let mut map: Vec<(&String, &Value)> = map.iter().collect();
        map.sort_by_cached_key(|(k, _)| {
            path.push((*k).clone());
            let r = rank(self.sections, path);
            path.pop();
            (r, (*k).clone())
        });
        for &(k, v) in map.iter().filter(|(_, v)| !v.is_null() && !v.is_object() && !is_list(v)) {
            path.push(k.clone());
            self.gap();
            self.describe(path);
            self.out.push_str(&format!("{} = {}\n", key(k), value_text(v)));
            path.pop();
        }
        for &(k, v) in &map {
            path.push(k.clone());
            match v {
                Value::Object(m) => {
                    self.fresh = false;
                    self.gap();
                    self.describe_table(path, m);
                    self.out.push_str(&format!("[{}]\n", dotted(path)));
                    self.fresh = true;
                    self.table(m, path);
                }
                Value::Array(a) if is_list(v) => {
                    self.fresh = false;
                    self.gap();
                    self.describe(path);
                    for (i, e) in a.iter().enumerate() {
                        if i > 0 {
                            self.fresh = false;
                            self.gap();
                        }
                        self.out.push_str(&format!("[[{}]]\n", dotted(path)));
                        self.fresh = true;
                        if let Value::Object(m) = e {
                            self.table(m, path);
                        }
                    }
                }
                _ => {}
            }
            path.pop();
        }
    }
}

/// `config` as the text of the settings file, the settings that had no description and (tests) every setting written.
fn render(config: &Config) -> (String, Vec<String>, Vec<String>) {
    render_with(config, &addon_settings::sections())
}

/// [`render`] with the settings sections of the extensions that are registered in `sections` (EXT-048).
fn render_with(config: &Config, sections: &Registry<Section>) -> (String, Vec<String>, Vec<String>) {
    // through the JSON text, so that a number is what serde wrote (an f32 of 0.8 stays 0.8)
    let json = serde_json::to_string(config).unwrap_or_default();
    let mut map = match serde_json::from_str::<Value>(&json) {
        Ok(Value::Object(m)) => m,
        _ => Map::new(),
    };
    // "forever" and "no limit" are written, not left out: a missing line takes the default
    if let Some(Value::Object(caches)) = map.get_mut("caches") {
        for v in caches.values_mut().filter(|v| v.is_null()) {
            *v = Value::String(NONE_WORD.into());
        }
    }
    // a registered section is written whole; every other table of `addons` is written as it was read
    let addons = match map.remove("addons") {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    let addons = {
        let mut addons = addons;
        addon_settings::normalize(sections, &mut addons);
        addons
    };
    if !addons.is_empty() {
        map.insert("addons".into(), Value::Object(addons));
    }
    let mut w = Writer {
        sections,
        out: String::new(),
        missing: vec![],
        #[cfg(test)]
        keys: vec![],
        fresh: false,
    };
    w.table(&map, &mut vec![]);
    #[cfg(test)]
    let keys = w.keys;
    #[cfg(not(test))]
    let keys = vec![];
    (format!("{HEADER}\n{}", w.out.trim_start_matches('\n')), w.missing, keys)
}

/// `config` as the text of the settings file with the sections of `sections` instead of the published ones (tests: they
/// never share the published registry).
#[cfg(test)]
pub fn to_toml_with(config: &Config, sections: &Registry<Section>) -> String {
    render_with(config, sections).0
}

/// `config` as the text of the settings file (CFG-009).
pub fn to_toml(config: &Config) -> String {
    render(config).0
}

/// The text of a settings file as a map for the versioned loading (`vault_state::parse_with`).
pub fn decode(bytes: &[u8]) -> Result<Map<String, Value>, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("not UTF-8 text: {e}"))?;
    let mut map: Map<String, Value> = toml::from_str(text).map_err(|e| e.to_string())?;
    if let Some(Value::Object(caches)) = map.get_mut("caches") {
        for v in caches.values_mut() {
            if v.as_str().is_some_and(|s| matches!(s.trim().to_lowercase().as_str(), "none" | "forever" | "unlimited" | "no limit")) {
                *v = Value::Null;
            }
        }
    }
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{CacheRetention, MailAccount, RightViewCfg, SidebarCfg};
    use crate::media::outside::Library;
    use crate::social::{Account, Network, SocialAccountEntry};

    /// A config in which every collection holds something and every setting that can be left out is set.
    fn full() -> Config {
        let fc = |n: &str| crate::fonts::FontChoice { family: Some(n.into()), size: 16.0 };
        use crate::calendar::store::{CalendarSource, SourceKind};
        let mut c = Config {
            vault: Some("/v".into()),
            // a file for every notification sound, which is not written without one
            notifications: crate::notify::NotifyConfig {
                sounds: {
                    let with = |f: &str| crate::notify::SourceSound { sound_file: Some(f.into()), ..Default::default() };
                    crate::notify::NotifySounds { tasks: with("/s/a.wav"), calendar: with("/s/b.wav"), feeds: with("/s/c.wav"), mail: with("/s/d.wav"), chat: with("/s/e.wav") }
                },
                ..Default::default()
            },
            vaults: serde_json::from_str(r#"[{"name":"V","path":"/v"},{"name":"w","path":"/w"}]"#).unwrap(),
            toolbar_buttons: Some(vec!["bold".into()]),
            fonts: crate::fonts::FontsCfg {
                same_everywhere: false,
                all: crate::fonts::FontChoice { family: Some("Sans".into()), size: 17.0 },
                ui: fc("Ui"),
                editor_raw: fc("Raw"),
                editor_rendered: fc("Rendered"),
                mail: fc("Mail"),
                calendar: fc("Cal"),
                social: fc("Soc"),
            },
            sidebars: SidebarCfg { ribbon: vec!["files".into(), "mail".into()], right: vec![RightViewCfg { icons: vec!["outline".into()], active: "outline".into(), weight: 2 }], hidden: vec!["graph".into()] },
            calendars: vec![
                CalendarSource { id: "a".into(), name: "Home".into(), color: "#ff0000".into(), enabled: true, sync_minutes: 15, kind: SourceKind::Local { file: "/x/a.ics".into() } },
                CalendarSource { id: "b".into(), name: "Work".into(), color: "#00ff00".into(), enabled: false, sync_minutes: 5, kind: SourceKind::Caldav { url: "https://dav".into(), username: "u".into(), password: "p".into() } },
                CalendarSource {
                    id: "c".into(),
                    name: "Team".into(),
                    color: "#0000ff".into(),
                    enabled: true,
                    sync_minutes: 10,
                    kind: SourceKind::Addon { addon: "caldav".into(), account: "c".into(), collection: "https://dav.example.com/cal/team/".into() },
                },
            ],
            logins: vec![crate::logins::Login { id: "work".into(), name: "Work".into(), url: "https://dav.example.com".into(), user: "ada".into() }],
            mail_accounts: vec![MailAccount { id: "m1".into(), name: "Mail".into(), host: "imap.example.com".into(), user: "ada".into(), signature: "Ada\nLovelace".into(), ..MailAccount::default() }],
            clipper: crate::clip::ClipperConfig { vault: Some("/w".into()), folder: "webclipper".into(), rev: 2 },
            settings_tab_width: Some(150),
            enabled_addons: vec!["zammad".into()],
            dismissed_hints: vec!["templates.sink-hint".into()],
            addons_move_yes: vec!["/w/vault".into()],
            interface: crate::config::InterfaceCfg { shared_lists_side: vec![crate::config::SideList { addon: "lists".into(), account: "a1".into(), list: "l1".into() }], ..Default::default() },
            keyboard_layout: Some("de".into()),
            widths: crate::config::WidthsCfg { left_sidebar_width: Some(280), right_sidebar_width: Some(310), addon_tree_width: Some(333) },
            mail_encryption_consent: Some("2026-11-14 12:00".into()),
            social_accounts: vec![SocialAccountEntry {
                account: Account { scopes: Some("read write".into()), post_language: Some("de".into()), ..Account::new(Network::Mastodon, "https://m.test", "ada@m.test", "Ada") },
                secret: "tok".into(),
            }],
            chat_accounts: vec![crate::chat::ChatAccountEntry {
                archive_consent: Some("2026-11-20 10:00".into()),
                auto_archive: vec![crate::chat::archive::AutoRoom { room: "!dev:demo.test".into(), since: 1_800_000_000, attachments: None }],
                ..crate::chat::fake::entry()
            }],
            social_last: Some(("a".into(), "home".into())),
            media_volume: 0.8,
            outside_files: crate::media::intake::OutsideFiles::Link,
            note_type_colours: vec![crate::config::TypeColour { id: "person".into(), colour: [230, 159, 0] }],
            media_libraries: vec![Library { name: "Videos".into(), path: "/media/ada/Videos".into() }, Library { name: "Pictures".into(), path: "/home/ada/Pictures".into() }],
            focus_timer: crate::focus_timer::FocusTimerConfig {
                presets: vec![crate::focus_timer::Preset {
                    name: "Study".into(),
                    loops: Some(3),
                    phases: vec![crate::focus_timer::config::Phase {
                        name: "Read".into(),
                        seconds: 90,
                        kind: crate::focus_timer::config::Kind::Break,
                        sound: crate::focus_timer::config::SoundChoice::File,
                        sound_file: Some("/home/ada/Music/bell.ogg".into()),
                        overlay: true,
                        image: Some("/home/ada/Pictures/sea.png".into()),
                    }],
                }],
                ..Default::default()
            },
            ..Config::default()
        };
        c.keybindings.insert("some.action".into(), vec!["Ctrl+K".into()]);
        c.keybindings.insert("cleared".into(), vec![]);
        c.interface.cable_hues = serde_json::json!({"picture": "#102030"});
        c.calendar.calendar_own_addresses.insert("ada@example.com".into(), vec!["shared@example.com".into()]);
        c
    }

    fn as_json(c: &Config) -> Value {
        serde_json::to_value(c).unwrap()
    }

    /// The paths (tables separated by dots) of the lists in `v` that hold objects, not looking inside a list.
    fn lists_of_objects(v: &Value, at: &str, out: &mut Vec<String>) {
        let Value::Object(m) = v else { return };
        for (k, v) in m {
            let path = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
            match v {
                Value::Array(a) if a.iter().any(Value::is_object) => out.push(path),
                other => lists_of_objects(other, &path, out),
            }
        }
    }

    // spec: CFG-095
    #[test]
    fn cfg_095_every_list_of_objects_has_a_decision() {
        use crate::config::merge::{LISTS, ONE_VALUE};
        let mut found = Vec::new();
        lists_of_objects(&as_json(&full()), "", &mut found);
        assert!(found.len() >= 10, "the sample holds the lists: {found:?}");
        // the break: in `merge.rs` delete the line of `calendars` from `LISTS` (a list of the sample has no decision)
        let undecided: Vec<&String> = found.iter().filter(|p| !LISTS.iter().any(|l| l.path == p.as_str()) && !ONE_VALUE.iter().any(|(path, _)| path == p)).collect();
        assert!(undecided.is_empty(), "a list of objects was added to the settings: decide in `config/merge.rs` whether its entries have an identity (`LISTS`) or the list is one value (`ONE_VALUE`, with the reason): {undecided:?}");
        // and no decision is left over for a list that is gone
        for l in LISTS.iter().filter(|l| !l.key.is_empty()) {
            assert!(found.iter().any(|p| p == l.path), "{} is in LISTS but the sample has no such list", l.path);
        }
        for (path, why) in ONE_VALUE {
            assert!(found.iter().any(|p| p == path) && !why.is_empty(), "{path} is in ONE_VALUE but the sample has no such list");
        }
    }

    // spec: CFG-009, CFG-020, CFG-030, CFG-069, CFG-070, UPD-001, FOCUS-001
    #[test]
    fn cfg_009_every_key_of_the_file_has_a_description() {
        let (text, missing, keys) = render(&full());
        assert!(missing.is_empty(), "these settings have no description in config/text.rs (DESCRIPTIONS): {missing:?}");
        // and no description is left over for a setting that is gone
        for (k, _) in DESCRIPTIONS.iter().filter(|(k, _)| !k.ends_with('*')) {
            assert!(keys.iter().any(|w| w == k), "{k:?} has a description but is never written:\n{text}");
        }
        // a setting that has none is found
        let mut c = full();
        c.other.insert("brand_new".into(), Value::Bool(true));
        assert_eq!(render(&c).1, ["brand_new"]);
    }

    // spec: CFG-009
    #[test]
    fn cfg_009_the_file_has_a_description_above_every_setting_and_reads_back_the_same() {
        let c = full();
        let text = to_toml(&c);
        assert!(text.starts_with("# Shale settings"), "{text}");
        assert!(text.contains("writes the whole file again") && text.contains("kept as they are"), "the header says how the file is handled");
        let lines: Vec<&str> = text.lines().collect();
        let mut in_list = false;
        let mut in_text = false;
        for (i, l) in lines.iter().enumerate() {
            if in_text || in_list {
                // the rest of a list or of a text over several lines
                in_text ^= l.matches("\"\"\"").count() % 2 == 1;
                in_list = in_list && *l != "]";
                continue;
            }
            in_text = l.matches("\"\"\"").count() % 2 == 1;
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            in_list = l.ends_with('[');
            let again = l.starts_with("[[") && lines[..i].iter().any(|p| p == l);
            assert!(again || lines[i - 1].starts_with('#'), "no description above {l:?}:\n{text}");
        }
        assert!(text.contains("# The font colours of the toolbar"), "{text}");
        assert!(
            text.contains("[[calendars]]\n# A name that identifies the calendar")
                && text.contains("[[mail_accounts]]")
                && text.contains("[sidebars]")
                && text.contains("[[sidebars.right]]")
                && text.contains("[caches]")
                && text.contains("[keybindings]"),
            "{text}"
        );
        assert!(text.contains("size = 17.0") && text.contains("media_volume = 0.8\n"), "numbers are written as they are: {text}");
        let (back, newer) = Config::parse_text(&text).unwrap();
        assert!(!newer);
        assert_eq!(as_json(&back), as_json(&c), "{text}");
        // written again, it is the same text
        assert_eq!(to_toml(&back), text);
    }

    // spec: CFG-009
    #[test]
    fn cfg_009_a_setting_without_a_value_is_left_out_and_forever_is_written_as_none() {
        let c = Config::default();
        assert!(c.vault.is_none() && c.mail_encryption_consent.is_none() && c.social_last.is_none() && c.caches.broken_days.is_none());
        let text = to_toml(&c);
        assert!(!text.contains("null"), "{text}");
        for k in ["vault", "mail_encryption_consent", "social_last"] {
            assert!(!text.lines().any(|l| l.starts_with(&format!("{k} "))), "{k} is left out: {text}");
        }
        assert!(text.contains("broken_days = \"none\""), "forever is written: {text}");
        let (back, _) = Config::parse_text(&text).unwrap();
        assert_eq!(back.caches, c.caches);
        assert_eq!((back.vault, back.social_last, back.mail_encryption_consent), (None, None, None));
        // typed by hand: any of the words, and a number
        let (hand, _) = Config::parse_text("[caches]\npicture_days = \"forever\"\npicture_mb = 12\nundo_days = \"none\"\n").unwrap();
        assert_eq!((hand.caches.picture_days, hand.caches.picture_mb, hand.caches.undo_days), (None, Some(12), None));
        // a line that is left out takes its default
        assert_eq!(hand.caches.post_days, CacheRetention::default().post_days);
    }

    // spec: CFG-009, CFG-007
    #[test]
    fn cfg_009_what_is_not_known_is_kept_and_says_so() {
        let (c, newer) = Config::parse_text("toolbar_size = 18\nmedia_autoplay = true\n[future]\nx = 1\n").unwrap();
        assert!(!newer);
        assert_eq!(c.toolbar_size, 18);
        let text = to_toml(&c);
        let at = |l: &str| text.lines().position(|x| x == l).unwrap_or_else(|| panic!("{l:?} not in\n{text}"));
        assert!(text.lines().nth(at("media_autoplay = true") - 1).unwrap().starts_with("# Not known to this version"));
        assert!(text.lines().nth(at("[future]") - 1).unwrap().starts_with("# Not known to this version"));
        let (back, _) = Config::parse_text(&text).unwrap();
        assert_eq!(back.other, c.other);
        // a file of a newer Shale is recognised by its version
        assert!(Config::parse_text("version = 9\n").unwrap().1);
        // a file that is not valid TOML, or a value of the wrong kind, is an error
        assert!(Config::parse_text("toolbar_size = [").is_err());
        assert!(Config::parse_text("toolbar_size = \"big\"").is_err());
    }

    // spec: CFG-009, SEC-011
    #[test]
    fn cfg_009_the_file_holds_no_password() {
        let mut c = full();
        // the keyring holds the secrets: the entries have none
        c.social_accounts[0].secret = Default::default();
        for s in c.calendars.iter_mut() {
            if let crate::calendar::store::SourceKind::Caldav { password, .. } = &mut s.kind {
                *password = Default::default();
            }
        }
        let text = to_toml(&c);
        for l in text.lines().filter(|l| !l.starts_with('#')) {
            let l = l.to_lowercase();
            // the caldav entry has a place for a password; it is empty while the keyring holds it
            let k = l.split(" =").next().unwrap_or_default();
            assert!(!matches!(k, "secret" | "token" | "access_token" | "refresh_token") && (!k.contains("password") || l == "password = \"\""), "{l}");
        }
        assert!(c.mail_accounts[0].host == "imap.example.com" && text.contains("host = \"imap.example.com\""));
    }

    // spec: EXT-048
    #[test]
    fn ext_048_a_registered_section_is_written_whole_and_described_and_the_others_round_trip_unchanged() {
        let reg = crate::addon_settings::tests::registry();
        let hand = "[addons.mail-extra]\nsync_minutes = 99\nadded_later = true\n[addons.gone]\nx = 1\n[addons.gone.deep]\ny = \"z\"\n";
        let (c, _) = Config::parse_text(hand).unwrap();
        assert_eq!(c.addons.len(), 2, "the sections are kept as they were read");
        let (text, missing, _) = render_with(&c, &reg);
        for line in ["[addons.mail-extra]", "sync_minutes = 60", "enabled = true", "folder = \"INBOX\"", "mode = \"fast\"", "added_later = true", "[addons.gone]"] {
            assert!(text.lines().any(|l| l == line), "{line:?} is not in\n{text}");
        }
        assert!(text.contains("# The folder of the extension.") && text.contains("# Settings of the mail-extra extension."), "{text}");
        assert!(text.contains("# The settings of extensions, one table [addons.<id>]"), "{text}");
        assert!(missing.contains(&"addons.mail-extra.added_later".to_string()) && missing.contains(&"addons.gone".to_string()), "{missing:?}");
        assert!(!missing.iter().any(|m| m.starts_with("addons.mail-extra.folder") || m == "addons.mail-extra"), "{missing:?}");
        // what was written reads back; the section of an extension that is not installed is the same
        let (back, _) = Config::parse_text(&text).unwrap();
        assert_eq!(back.addons["gone"], c.addons["gone"]);
        assert_eq!(back.addons["mail-extra"]["added_later"], Value::Bool(true));
        assert_eq!(back.addons["mail-extra"]["sync_minutes"], Value::from(60));
        // without the extension (no section registered) nothing is touched or added
        let bare = render_with(&c, &Registry::new()).0;
        assert!(bare.lines().any(|l| l == "sync_minutes = 99"), "{bare}");
        assert_eq!(Config::parse_text(&bare).unwrap().0.addons, c.addons);
        assert!(!render_with(&Config::default(), &Registry::new()).0.contains("[addons"), "a file without extensions has no table for them");
    }

    // spec: EXT-063
    #[test]
    fn ext_063_the_notification_policy_of_an_extension_source_is_described_and_kept_as_read() {
        let (c, _) = Config::parse_text("[notifications.extensions.\"zammad/tickets\"]\nenabled = false\nmin_minutes = 10\nfuture = 1\n").unwrap();
        let text = to_toml(&c);
        assert!(text.lines().any(|l| l == "[notifications.extensions.\"zammad/tickets\"]"), "{text}");
        assert!(text.contains("# Notify about this source (true) or not (false)."), "{text}");
        assert!(text.contains("# The least time between two notifications about this source"), "{text}");
        assert_eq!(render(&c).1, ["notifications.extensions.zammad/tickets.future"], "only the field nobody knows has no description");
        assert_eq!(Config::parse_text(&text).unwrap().0.notifications, c.notifications);
        assert!(!to_toml(&Config::default()).contains("[notifications.extensions"));
    }

    // spec: USE-029, EXT-108, CFG-009
    #[test]
    fn use_029_the_retention_of_an_add_ons_cache_is_a_described_table_that_round_trips_and_the_marker_of_the_move_is_described() {
        let hand = "[caches.addons.\"zammad/tickets\"]\nmonths = 12\naction = \"anonymize\"\nconfirmed = true\nfetch_months = 24\n[addons.zammad]\nmigrated = 1\n";
        let (c, _) = Config::parse_text(hand).unwrap();
        let r = &c.caches.addons["zammad/tickets"];
        assert_eq!((r.months, r.action, r.confirmed, r.fetch_months), (Some(12), crate::config::RetentionAction::Anonymize, true, Some(24)));
        let (text, missing, _) = render(&c);
        assert!(text.lines().any(|l| l == "[caches.addons.\"zammad/tickets\"]"), "{text}");
        assert!(text.contains("# The retention of one cache of an add-on.") && text.contains("# Months since an item's last update") && text.contains("# The data-collection window"), "{text}");
        assert!(text.contains("# Set once Shale moved what an older version kept for this add-on"), "{text}");
        assert!(!missing.iter().any(|m| m.starts_with("caches.addons") || m == "addons.zammad.migrated"), "every key of it has a description: {missing:?}");
        let back = Config::parse_text(&text).unwrap().0;
        assert_eq!(back.caches.addons, c.caches.addons);
        assert_eq!(back.addons["zammad"]["migrated"], Value::from(1));
        // a retention that is off says nothing: the file stays as short as before
        assert!(!to_toml(&Config::default()).contains("[caches.addons"));
        let mut off = Config::default();
        off.caches.addons.insert("zammad/tickets".into(), crate::config::AddonRetention::default());
        let off_text = to_toml(&off);
        // (the words are in the descriptions of the other keys: the lines of the two keys are not)
        assert!(!off_text.lines().any(|l| l.trim_start().starts_with("months =") || l.trim_start().starts_with("fetch_months =")), "{off_text}");
    }

    // spec: CFG-009
    #[test]
    fn cfg_009_keys_that_need_quotes_are_quoted_and_long_lists_take_a_line_per_entry() {
        let mut c = Config::default();
        c.keybindings.insert("tabs.next one".into(), vec!["Ctrl+Tab".into()]);
        c.sidebars.hidden = (0..6).map(|i| format!("/home/someone/Documents/a-long-folder-name/vault-number-{i}")).collect();
        let text = to_toml(&c);
        assert!(text.contains("\"tabs.next one\" = [\"Ctrl+Tab\"]"), "{text}");
        assert!(text.contains("hidden = [\n  \"/home/someone/Documents/a-long-folder-name/vault-number-0\",\n"), "{text}");
        assert_eq!(Config::parse_text(&text).unwrap().0.sidebars.hidden, c.sidebars.hidden);
        assert_eq!(Config::parse_text(&text).unwrap().0.keybindings, c.keybindings);
    }
}
