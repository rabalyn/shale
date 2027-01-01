//! Shale — a native Rust notes vault (GPL-3.0-or-later).
//!
//! Usage:
//!   shale                       open the last vault (or the start screen)
//!   shale --vault <folder>      open a specific folder as vault
//!   shale <group> <verb> …      a command without a window (CLI-001): `shale help` lists them (export pdf, export site, publish site, vault check, update check, sync now, sync status)
//!   shale matrix-versions <server>   the Matrix versions of a server (CHAT-006), asked of the Matrix add-on's helper, without a window
//!   shale matrix-signin [--legacy] <user ID or server>   sign in to a Matrix account with the browser (CHAT-241); `matrix-signout [--forget] <user ID>`, `matrix-whoami <user ID>` and `matrix-accounts [--restore]` end, check and list
//!   shale --screenshot out.png  start with a demo vault, draw ~120 frames, save a picture, exit
//!   shale --screenshot out.png --view tasks|graph|drawing|reading|calendar|mail   (same, other view)
//!   shale --screenshot out.png --keys 'click:@Sync|waitfor:@Compose'   (scripted input, see script.rs)
//!   shale --record out.webm --keys '…'   (the same run as a short video, encoded by ffmpeg; docs/screenshots/regen-clips.sh)
//!   shale --screenshot out.png --size 1400x900   (window size; docs/screenshots/regen.sh makes all pictures)
//!   shale --dev[=content]       the normal window that also writes an event log for developers (dev-logs folder of the cache; `=content` keeps typed text and note paths for this run)
//!   shale --native-host         the web clipper's native messaging host (CLIP-001): one message on stdin, one reply on stdout, no window (a browser starts it with its own arguments too)
//!
//! A release build on Windows has no console window of its own (BUILD-042): it attaches to the one of the terminal it was started from, if any.
//!
//! An unknown option or a missing value is an error (exit code 2), never a vault folder.
//!
//! When the window crashes (a panic of the program), Shale writes a report and starts itself once more as `shale --crash-window <report>`, a small window that shows it (CRASH-005). That start, and `--without-tabs` of its button "Start without the open tabs", are internal: nothing starts them by hand.
//!
//! When the window cannot open (no display, a missing library, no graphics driver) or has to close because of an error, Shale says why, what is missing and what to try, on stderr and on the desktop, and ends with exit code 1 (BUILD-079, BUILD-080).

// no console window next to the app on Windows (BUILD-042); a debug build keeps its console
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
#[cfg(test)]
mod addon_isolation_tests;
// the DokuWiki add-on run end to end in process through the importer point (EXT-143, EXT-148): the tests of the move, the only code of the
// binary that names it besides the in-process launcher of Windows and macOS
#[cfg(test)]
mod addon_dokuwiki;
// the XWiki add-on run end to end in process through the sink point (EXT-141): the tests of the move, the only code of the binary that names it
// besides its in-process launcher and the move of an old vault's settings, keyring entries and files (`addons/migrate_xwiki.rs`)
#[cfg(test)]
mod addon_xwiki;
// the Zammad add-on run end to end in process (EXT-109): the name is the prefix `.forgejo/scripts/addon-envs.map` selects
#[cfg(test)]
mod addon_zammad;
// the CalDAV add-on run end to end (EXT-198): in process and as the real helper in the sandbox, against the Radicale of `tests/caldav-env/`; the name is the
// prefix `.forgejo/scripts/addon-envs.map` selects
#[cfg(test)]
mod addon_caldav;
// the forge add-on run in process behind the window's own host (#1467): the hello, the features and the routing are the app's
#[cfg(test)]
mod addon_forge;
// the typed settings of extensions (EXT-048), registered from the manifests of the installed add-ons
mod addon_settings;
// the note templates that add-ons ship, as a source for the template engine (EXT-127 to EXT-131, EXT-153)
mod addon_templates;
// what Shale draws for an add-on: its views, panel, forms and sign-in steps (EXT-017, EXT-090)
mod addon_ui;
mod addons;
#[cfg(test)]
mod align_ui_tests;
mod app;
mod autostart;
mod bases;
#[cfg(feature = "bench")]
mod bench;
mod bibliography;
#[cfg(test)]
mod bibliography_tests;
mod block_cuts;
#[cfg(test)]
mod block_cuts_tests;
mod board;
mod broker;
mod busy;
mod calendar;
mod callout;
mod caption;
mod carousel;
mod chat;
#[cfg(test)]
mod check_line_ui_tests;
mod cite_assist;
mod cli;
mod clickable;
#[cfg(test)]
mod clickable_ui_tests;
// the web clipper's clip format, spool and native host (CLIP-001 to CLIP-008)
mod clip;
mod code_box;
mod colour_tags;
mod config;
mod conflict;
mod connect;
mod connector_hosts;
mod connlog;
#[cfg(windows)]
mod console;
mod contacts;
#[cfg(test)]
mod core_services_tests;
// a crash of the window: the report and the window that shows it (CRASH-001 to CRASH-008, CRASH-011); the files of the reports (`crash_report`) are base code
mod crash;
mod crash_report;
mod cursor_style;
#[cfg(test)]
mod cursor_ui_tests;
mod data_usage;
#[cfg(test)]
mod dataflow;
#[cfg(test)]
mod dataflow_tests;
// The ids of device details (#1736) are what drawings use; the rest of the module is gated inside it.
mod device_details;
// The adapter to the vault's safe writes is built for the tests only until the panel, its first caller, is added.
#[cfg(test)]
mod device_details_vault;
mod device_local;
mod diag;
mod diagram;
mod diagram_canvas;
mod diagram_embed;
mod diagram_links;
mod dialog;
mod digest;
mod dms;
mod doc_text;
mod docx_export;
mod download;
mod draw_editor;
mod drawing;
mod editor;
mod editor_cache;
#[cfg(test)]
mod editor_keys_ui_tests;
mod editor_preview;
mod embed_size;
mod encoding;
mod env_lock;
#[cfg(all(test, unix))]
mod env_lock_tests;
mod event_link;
mod events;
mod exe_paths;
#[cfg(test)]
mod external_links_tests;
mod eyeballs;
mod field_select;
mod file_drag;
// the host of the extension API (EXT-001, ADR-0056): the app starts the add-ons that are enabled (EXT-086); what it does not
// use yet is built for tests only, submodule by submodule (`extension/mod.rs`)
mod extension;
mod file_picker;
mod find;
mod find_bar;
#[cfg(test)]
mod find_bar_ui_tests;
#[cfg(any(test, target_os = "macos"))]
mod finder_path;
mod focus_timer;
mod fold;
mod fold_ui;
#[cfg(test)]
mod fold_ui_tests;
mod font_list;
mod fonts;
#[cfg(test)]
mod fonts_ui_tests;
mod forge;
mod format;
mod format_bar;
#[cfg(test)]
mod format_bar_ui_tests;
mod formula_builder;
mod formula_menu;
#[cfg(test)]
mod formula_menu_tests;
mod frame_log;
mod front_assist;
mod fsutil;
mod fts_query;
#[cfg(test)]
mod fuzz_tests;
mod galley_index;
mod git;
mod gitsync;
mod grant;
mod graph;
mod graph_tree;
mod heading_levels;
#[cfg(test)]
mod heading_levels_ui_tests;
mod heading_list;
mod history;
mod html_markdown;
mod http_curl;
mod http_redirect;
#[cfg(test)]
mod http_test_client;
mod i18n;
mod icon_pack;
mod image_cache;
mod import;
// the importer contribution point of the add-on API: the entries, the checked input, the helper's run and the write (EXT-143 to EXT-148)
mod importers;
#[cfg(test)]
mod inline_picture_ui_tests;
mod insert_assist;
mod instance;
mod interface_size;
mod job_failure;
mod jobs;
#[cfg(test)]
mod jump_ui_tests;
mod kept_file;
mod key_badges;
mod key_overlay;
#[cfg(test)]
mod key_overlay_ui_tests;
mod keymap_view;
mod keys;
#[cfg(test)]
mod keys_sources_tests;
mod keys_ui;
mod known_vaults;
mod landing;
mod latex_engine;
mod layout;
#[cfg(test)]
mod layout_check;
mod limits;
mod link_assist;
mod link_beside;
mod link_card;
mod link_chip;
#[cfg(test)]
mod link_chip_tests;
// the link-source add-ons run as real helpers against the servers of `tests/netbox-env/`, `tests/immich-env/` and `tests/kitchenowl-env/`
#[cfg(all(test, target_os = "linux"))]
mod link_env_tests;
mod link_file;
mod link_list;
mod link_pages;
mod link_picture;
mod link_prefix;
#[cfg(test)]
mod link_prefix_tests;
mod link_preview;
#[cfg(test)]
mod link_preview_ui_tests;
mod link_row;
mod link_search;
mod linkage;
#[cfg(test)]
mod list_box_ui_tests;
mod list_model;
mod lists;
mod logins;
mod mail;
mod markdown;
#[cfg(test)]
mod markdown_tests;
mod math;
#[cfg(test)]
mod math_ui_tests;
mod media;
mod media_download;
#[cfg(test)]
mod menu_key_ui_tests;
mod mermaid;
#[cfg(test)]
mod mermaid_editor_ui_tests;
mod messages;
#[cfg(test)]
mod modal_keys_ui_tests;
mod modal_sources;
#[cfg(test)]
mod modal_sources_tests;
mod name_match;
mod netguard;
mod netlimits;
#[cfg(test)]
mod netshare_env_tests;
#[cfg(test)]
mod new_note_ui_tests;
mod pulse;
// The block table of the windowed editor (EDIT-231, ADR-0035 step 3, #399).
mod note_blocks;
#[cfg(test)]
mod note_blocks_tests;
mod note_create;
mod note_entries;
mod note_props;
mod note_rules;
mod note_types;
#[cfg(test)]
mod notes_vault_tests;
mod notice_stack;
mod notify;
mod oauth_loopback;
mod one_state;
mod open_sources;
#[cfg(test)]
mod open_sources_tests;
mod opener;
mod outline_follow;
mod overlay;
mod own;
#[cfg(test)]
mod page_break_ui_tests;
mod palette;
mod pandoc_limit;
#[cfg(test)]
mod pandoc_limit_tests;
mod panel_settle;
mod panel_sources;
#[cfg(test)]
mod panel_sources_tests;
mod panels;
#[cfg(test)]
mod panes_ui_tests;
mod paper;
mod path_data;
mod pdf;
mod people;
mod personal_data;
mod picker;
#[cfg(test)]
mod preview_ui_tests;
mod proc_run;
mod program;
mod properties;
mod properties_ui;
#[cfg(test)]
mod properties_ui_tests;
mod property_doc;
#[cfg(test)]
mod property_test_support;
mod publish_rules;
mod push_status;
mod query_block;
#[cfg(test)]
mod query_block_ui_tests;
mod quick_switch;
mod quote_levels;
#[cfg(test)]
mod quote_levels_ui_tests;
mod random;
mod reader;
mod reader_find;
#[cfg(test)]
mod reader_find_ui_tests;
mod recorder;
mod recovery;
mod registry;
mod release_notes;
mod remote_text;
mod ring;
// the mark of a run: how the next start finds out that the last one did not end properly (CRASH-009, CRASH-010)
#[cfg(test)]
mod panel_rows_tests;
mod run_mark;
mod sandbox;
#[cfg(test)]
mod sandbox_profile_tests;
#[cfg(all(test, target_os = "linux"))]
mod sandbox_tests;
mod scheduler;
mod script;
mod script_live;
mod script_pdf;
mod search_all;
mod search_form;
#[cfg(test)]
mod search_form_ui_tests;
mod search_panel;
mod search_render;
mod search_sources;
mod secret;
mod secrets;
mod session_end;
mod settings;
mod settings_file;
#[cfg(test)]
mod settings_file_ui_tests;
mod shapes;
mod shared_lists;
mod sidebar;
mod sidebar_sources;
#[cfg(test)]
mod sidebar_sources_tests;
#[cfg(test)]
mod sidebar_tests;
mod sidebar_ui;
mod sink_doc;
mod sinks;
mod site_export;
mod social;
mod source_folders;
mod spinner;
#[cfg(test)]
mod start_dialog_tests;
mod stitch;
#[cfg(test)]
mod stitch_tests;
mod svg_safe;
mod syntax;
#[cfg(test)]
mod tab_keys_ui_tests;
#[cfg(test)]
mod tab_order_tests;
mod table;
mod table_grid;
mod table_select;
#[cfg(test)]
mod table_tests;
mod tag_assist;
mod task_box;
mod templates;
#[cfg(test)]
mod test_exec;
#[cfg(all(test, unix))]
mod test_exec_tests;
#[cfg(test)]
mod test_links;
#[cfg(test)]
mod test_net;
mod text_buffer;
mod text_memo;
mod text_menu;
mod text_select;
mod text_view;
mod text_views;
mod theme;
#[cfg(test)]
mod theme_switch_ui_tests;
mod themes;
mod thesis;
mod thesis_bar;
mod thread;
#[cfg(test)]
mod thread_tests;
#[cfg(test)]
mod thread_ui_tests;
mod time;
mod today;
mod trash;
mod tree_kit;
mod tree_rows;
mod typed_ahead;
#[cfg(test)]
mod typing_cost_ui_tests;
mod typst_engine;
#[cfg(test)]
mod ui_test_support;
mod ui_text;
mod undo;
#[cfg(test)]
mod undo_tests;
mod unlinked;
mod unpack;
#[cfg(test)]
mod unpack_tests;
mod update;
mod userdirs;
mod userguide;
#[cfg(test)]
mod userguide_ui_tests;
#[cfg(test)]
mod utf8_tests;
mod vault;
mod vault_cache;
mod vault_check;
mod vault_consent;
mod vault_lock;
mod vault_menu;
#[cfg(test)]
mod vault_menu_tests;
mod vault_path;
#[cfg(test)]
mod vault_path_tests;
mod vault_state;
mod vault_watch;
mod view_sources;
#[cfg(test)]
mod view_sources_tests;
mod vim;
mod virtual_list;
// what a person changed at a server, until the server has it (EXT-584 to EXT-592)
mod waiting_changes;
mod web_images;
// what Shale says when its window cannot open or has to close (BUILD-079, BUILD-080)
mod window_error;
mod work_dir;
mod xml_limits;
#[cfg(test)]
mod xml_limits_tests;
#[cfg(test)]
mod xwiki_env_tests;

use eframe::egui;
use std::path::PathBuf;

/// The smallest window, in points: the window cannot be made smaller and `--size` takes no
/// less (NAV-030). A hint to the window manager; a tiling one can still give Shale less.
const MIN_WINDOW: [f32; 2] = [1280.0, 720.0];

/// `1360x840` as window points.
fn parse_size(s: &str) -> Option<[f32; 2]> {
    let (w, h) = s.split_once('x')?;
    let (w, h): (f32, f32) = (w.parse().ok()?, h.parse().ok()?);
    (w >= MIN_WINDOW[0] && h >= MIN_WINDOW[1]).then_some([w, h])
}

/// The Shale app icon (NAV-031), built into the program: the title bar and taskbar on X11 and
/// Windows and the Dock on macOS show it. Wayland takes it from `shale.desktop` instead.
fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon/shale-256.png")).expect("the bundled icon is a PNG")
}

/// The window of a `--screenshot` or `--record` run: it does not take the focus from whatever the person is doing,
/// and it keeps the size asked for. The system would shrink it to the monitor, and a private X display may show a
/// monitor smaller than its screen (xorg-server 26: 1280x1024), which made every larger picture and clip wrong.
fn picture_window(viewport: egui::ViewportBuilder) -> egui::ViewportBuilder {
    viewport.with_active(false).with_clamp_size_to_monitor_size(false)
}

/// The Shale window of `size` points, with its smallest size and the app icon.
fn window(size: [f32; 2]) -> egui::ViewportBuilder {
    egui::ViewportBuilder::default().with_title("Shale").with_app_id("shale").with_icon(icon()).with_inner_size(size).with_min_inner_size(MIN_WINDOW)
}

const USAGE: &str = "usage: shale [<folder> | --vault <folder>] [(--screenshot <file.png> | --record <file.webm>) [--view <name>] [--size WIDTHxHEIGHT] [--keys <script>] [--record-limit <seconds>] [--result <file.json>] [--events <file.jsonl> [--events-content]]] [--overlay keys]
       shale [<folder> | --vault <folder>] (--screenshot <file.png> | --record <file.webm>) --replay <file.jsonl>   (the input of an event log, instead of --keys)\n       shale [<folder> | --vault <folder>] [--dev[=content]]   (a window that also writes an event log for developers)\n       shale <command> [<arguments>] [<options>]   (shale help lists the commands: export pdf, export site, publish site, vault check, update check, sync status)";

/// What the command line asked for.
#[derive(Debug, PartialEq)]
struct Cli {
    screenshot: Option<PathBuf>,
    /// testing aid: the same run as a video, `<file>.webm` (needs ffmpeg, DEV-019)
    record: Option<PathBuf>,
    vault: Option<PathBuf>,
    /// testing aid for screenshots: tasks | graph | drawing | reading | …
    view: Option<String>,
    /// testing aid with --screenshot: scripted input, e.g. "text:[!/|key:Down|key:Tab"
    keys: Option<String>,
    /// testing aid with --screenshot: the window size in points
    size: [f32; 2],
    /// `--size` was given: a recording then has to be this many pixels (DEV-019)
    size_given: bool,
    /// testing aid with --keys: where the report of the run goes, as JSON (DEV-083)
    result: Option<PathBuf>,
    /// testing aid with --keys: where the event log of the run goes, as JSON Lines (DEV-137)
    events: Option<PathBuf>,
    /// `--events-content`: the event log also holds typed text and note paths (DEV-135)
    events_content: bool,
    /// `--replay <file.jsonl>`: the input of an event log is fed back, with --screenshot or --record and not --keys (DEV-147)
    replay: Option<PathBuf>,
    /// `--overlay keys`: show the keys pressed at the bottom right of the window, in any run (KEY-082)
    overlay_keys: bool,
    /// `--record-limit <seconds>`: how long a recording may be before the run fails (DEV-144)
    record_limit: Option<u32>,
    /// `--frame-log <file>`: how long every frame took goes to this new file (PERF-081); a developer option, not in the usage
    frame_log: Option<PathBuf>,
    /// `--dev`: the normal window with an event log of the run in the dev-logs folder (DEV-150)
    dev: bool,
    /// `--dev=content`: that log also holds typed text and note paths, for this run only (DEV-150)
    dev_content: bool,
    /// `--restarted`: started by an update's "Restart now"; waits for the old Shale to end (UPD-019)
    restarted: bool,
    /// `--without-tabs`: started by the crash window's "Start without the open tabs"; the first vault opens no tab (CRASH-008)
    without_tabs: bool,
    /// `--after-crash <start of the crashed run>`: started by the crash window's "Start again"; waits for the old Shale like `--restarted`, but hands nothing to a Shale that crashed (CRASH-007)
    after_crash: Option<Option<u64>>,
    /// `--after-update <start of the run that updated>`: given by an update's "Restart now" after `--restarted`, so the new Shale can tell the old one from another Shale (UPD-019, #1494)
    after_update: Option<u64>,
}

/// The result of reading the command line.
#[derive(Debug, PartialEq)]
enum Parsed {
    Run(Box<Cli>),
    /// `-h`: print the usage and end with success
    Help,
    /// something that cannot be used: the message for stderr; the exit code is 2
    Bad(String),
}

/// Read the arguments after the program name (DEV-013), without any output or exit. Anything it
/// does not understand is an error, so the value of an unknown option never becomes a vault
/// folder (BUILD-019); a bare word is the vault folder, and only one is allowed.
fn parse_args(args: impl IntoIterator<Item = String>) -> Parsed {
    read_args(args).unwrap_or_else(Parsed::Bad)
}

fn read_args(args: impl IntoIterator<Item = String>) -> Result<Parsed, String> {
    let mut cli = Cli {
        screenshot: None,
        record: None,
        vault: None,
        view: None,
        keys: None,
        size: [1360.0, 840.0],
        size_given: false,
        result: None,
        events: None,
        events_content: false,
        replay: None,
        overlay_keys: false,
        record_limit: None,
        frame_log: None,
        dev: false,
        dev_content: false,
        restarted: false,
        without_tabs: false,
        after_crash: None,
        after_update: None,
    };
    let mut args = args.into_iter();
    while let Some(opt) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{opt} needs a value"));
        match opt.as_str() {
            "--screenshot" => cli.screenshot = Some(PathBuf::from(value()?)),
            "--record" => {
                let v = value()?;
                if !recorder::is_clip(std::path::Path::new(&v)) {
                    return Err(format!("--record needs a file name ending in .webm, not {v}"));
                }
                cli.record = Some(PathBuf::from(v));
            }
            "--record-limit" => {
                let v = value()?;
                let secs = v.parse::<u32>().ok().filter(|s| (1..=recorder::MAX_LIMIT_SECS).contains(s));
                cli.record_limit = Some(secs.ok_or_else(|| format!("--record-limit needs a number of seconds from 1 to {}, not {v}", recorder::MAX_LIMIT_SECS))?);
            }
            "--restarted" => cli.restarted = true,
            "--without-tabs" => cli.without_tabs = true,
            "--after-crash" => {
                let v = value()?;
                cli.after_crash = Some(if v == "unknown" { None } else { Some(v.parse::<u64>().map_err(|_| format!("--after-crash needs the start of the crashed run in seconds since 1970, or unknown, not {v}"))?) });
            }
            "--after-update" => {
                let v = value()?;
                cli.after_update = Some(v.parse::<u64>().map_err(|_| format!("--after-update needs the start of the run that updated in seconds since 1970, not {v}"))?);
            }
            "--vault" => cli.vault = Some(PathBuf::from(value()?)),
            "--view" => cli.view = Some(value()?),
            "--keys" => cli.keys = Some(value()?),
            "--result" => cli.result = Some(PathBuf::from(value()?)),
            "--events" => cli.events = Some(PathBuf::from(value()?)),
            "--events-content" => cli.events_content = true,
            "--replay" => cli.replay = Some(PathBuf::from(value()?)),
            "--overlay" => match value()?.as_str() {
                "keys" => cli.overlay_keys = true,
                other => return Err(format!("--overlay needs keys, not {other}")),
            },
            "--frame-log" => cli.frame_log = Some(PathBuf::from(value()?)),
            "--dev" => cli.dev = true,
            "--dev=content" => {
                cli.dev = true;
                cli.dev_content = true;
            }
            o if o.starts_with("--dev=") => return Err(format!("--dev takes no value, or =content, not {o}")),
            "--size" => {
                let v = value()?;
                cli.size = parse_size(&v).ok_or_else(|| format!("--size needs WIDTHxHEIGHT (at least 1280x720), e.g. 1360x840, not {v}"))?;
                cli.size_given = true;
            }
            "-h" | "--help" => return Ok(Parsed::Help),
            o if o.starts_with('-') => return Err(format!("unknown option {o}")),
            folder => match &cli.vault {
                None => cli.vault = Some(PathBuf::from(folder)),
                Some(v) => return Err(format!("one vault folder only, got {} and {folder}", v.display())),
            },
        }
    }
    check_together(&cli)?;
    script::parse(cli.keys.as_deref().unwrap_or("")).map_err(|e| format!("--keys: {e}"))?;
    Ok(Parsed::Run(Box::new(cli)))
}

/// The options that do not go together, or go only with another one.
fn check_together(cli: &Cli) -> Result<(), String> {
    if cli.screenshot.is_some() && cli.record.is_some() {
        return Err("--screenshot and --record are two modes; use one of them".into());
    }
    if cli.result.is_some() && cli.screenshot.is_none() && cli.record.is_none() {
        return Err("--result goes with --screenshot or --record".into());
    }
    if cli.record_limit.is_some() && cli.record.is_none() {
        return Err("--record-limit goes with --record".into());
    }
    if cli.events.is_some() && cli.screenshot.is_none() && cli.record.is_none() {
        return Err("--events goes with --screenshot or --record".into());
    }
    if cli.events_content && cli.events.is_none() {
        return Err("--events-content goes with --events".into());
    }
    if cli.replay.is_some() && cli.screenshot.is_none() && cli.record.is_none() {
        return Err("--replay goes with --screenshot or --record".into());
    }
    if cli.replay.is_some() && cli.keys.is_some() {
        return Err("--replay and --keys are two ways to give input; use one of them".into());
    }
    if cli.dev && (cli.screenshot.is_some() || cli.record.is_some()) {
        return Err("--dev is for a normal window, not --screenshot or --record (--events writes the log of a script run)".into());
    }
    Ok(())
}

/// What a run adds to the app besides its options: the files and switches of the testing aids and of `--dev`.
struct Extras {
    /// the `--result` file (DEV-083)
    result: Option<PathBuf>,
    /// the `--events` file and whether it holds content (DEV-137)
    events: Option<(PathBuf, bool)>,
    overlay_keys: bool,
    record_limit: Option<u32>,
    /// `--size` of a recording, in pixels: the size the clip must have (DEV-019)
    record_size: Option<[usize; 2]>,
    /// `--frame-log`, opened before the window (PERF-081); off by default
    frame_log: frame_log::FrameLog,
    /// `--dev`, and whether its log holds content (DEV-150)
    dev: Option<bool>,
    /// the input of `--replay`, read before the window opened (DEV-147)
    replay: Option<events::replay::Replay>,
}

/// The app of this run, with what `extras` asks for.
fn new_app(cc: &eframe::CreationContext<'_>, opts: app::Options, handover: Option<instance::Handover>, extras: Extras) -> app::ShaleApp {
    let mut app = app::ShaleApp::new(cc, opts, handover);
    if extras.overlay_keys {
        app.show_key_overlay();
    }
    app.set_script_result(extras.result);
    if let Some(seconds) = extras.record_limit {
        app.set_record_limit(seconds);
    }
    if let Some(size) = extras.record_size {
        app.set_record_size(size);
    }
    app.set_frame_log(extras.frame_log);
    if let Some((path, content)) = extras.events {
        app.start_events_file(&path, content);
    }
    if let Some(content) = extras.dev {
        app.start_dev(content);
    }
    if let Some(replay) = extras.replay {
        app.set_replay(replay);
    }
    app
}

/// A recording needs ffmpeg: without it the run ends with exit code 1 before a window opens (BUILD-018).
fn probe_ffmpeg(recording: bool) {
    if recording {
        if let Err(e) = recorder::probe(recorder::FFMPEG) {
            eprintln!("shale: {e}");
            std::process::exit(1);
        }
    }
}

/// `--replay`: the input of the log at `path` (a refusal ends the run with exit code 2, a note about what cannot be exact goes to
/// stderr), and the script of the run: a replay run is a script run without steps, so it has the empty script (DEV-147).
fn read_replay(path: Option<&std::path::Path>, keys: Option<String>) -> (Option<events::replay::Replay>, Option<String>) {
    let replay = match path.map(events::replay::load).transpose() {
        Ok(replay) => replay,
        Err(message) => {
            eprintln!("shale: {message}");
            std::process::exit(2);
        }
    };
    if let Some(note) = replay.as_ref().and_then(|r| r.note.as_deref()) {
        eprintln!("shale: --replay: {note}");
    }
    let keys = if replay.is_some() { Some(String::new()) } else { keys };
    (replay, keys)
}

/// `--frame-log`: the new file of the log; a refusal ends the run with exit code 2 (PERF-081).
fn open_frame_log(path: Option<&std::path::Path>) -> frame_log::FrameLog {
    match path.map(frame_log::FrameLog::open).transpose() {
        Ok(log) => log.unwrap_or_default(),
        Err(message) => {
            eprintln!("shale: {message}");
            std::process::exit(2);
        }
    }
}

/// The modes that run before anything else of the app and end with an exit code, or `None` for any other start: on Linux the image
/// that confines a program (SEC-060, `sandbox/confine_exec.rs`), then on Unix `shale --broker` (the connection broker of one
/// confined run, SEC-067, SEC-071, ADR-0065) and `shale --relay <socket> <host> <port>` (the `ProxyCommand` of ssh, SEC-076). They
/// hold no secret, are started by Shale itself and come before the process is hardened (the image must be dumpable to write the id
/// maps of its user namespace), before logging, configuration, the keyring, a vault or a window.
fn early_mode() -> Option<i32> {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    #[cfg(target_os = "linux")]
    if sandbox::confine_exec::requested(&args) {
        return Some(sandbox::confine_exec::run(&args));
    }
    broker::mode(&args)
}

fn main() -> eframe::Result {
    // the confining image and the broker modes: the very first thing (see `early_mode`)
    if let Some(code) = early_mode() {
        std::process::exit(code);
    }
    // first of all: nothing below prints before the streams point at the terminal (BUILD-042)
    #[cfg(windows)]
    console::attach_parent();
    // the programs the app starts as helpers, and the benchmark harness: modes of their own, no window
    helper_modes();
    // started from Finder or the Dock, macOS gives no Homebrew folders on the PATH (BUILD-018); first, before any thread
    #[cfg(target_os = "macos")]
    finder_path::apply();
    // release builds: no core dumps, no memory reads by other processes (SEC-019)
    if let Err(e) = secret::harden_process(cfg!(not(debug_assertions))) {
        eprintln!("shale: could not make the process undumpable: {e}");
    }
    // the commands and helpers that never open a window (askpass, Matrix, the crash window, the command line)
    windowless_modes();
    let Cli { screenshot, record, vault, view, keys, size, size_given, result, events, events_content, replay, overlay_keys, record_limit, frame_log, dev, dev_content, restarted, without_tabs, after_crash, after_update } =
        match parse_args(std::env::args().skip(1)) {
            Parsed::Run(cli) => *cli,
            Parsed::Help => {
                println!("{USAGE}");
                return Ok(());
            }
            Parsed::Bad(message) => {
                eprintln!("shale: {message}\n{USAGE}");
                std::process::exit(2);
            }
        };

    // a log to replay is read first: another format or version ends the run before a window opens (DEV-147)
    let (replay, keys) = read_replay(replay.as_deref(), keys);

    // the code grammars compile in the background, so the first block of TypeScript does not stall a frame (EDIT-118)
    syntax::prewarm_in_background();

    // a recording is a screenshot run that ends in a clip; ffmpeg must be there before a window opens (BUILD-018)
    let record_size = (record.is_some() && size_given).then(|| [size[0] as usize, size[1] as usize]);
    probe_ffmpeg(record.is_some());
    let screenshot = screenshot.or(record);
    // a script run of the UI tests may slow its background jobs down, to look at them and cancel them (DEV-117)
    script_live::init_job_delay(screenshot.is_some(), keys.is_some());

    // Not for screenshots: they use their own temporary folders and may run beside the real app. A script run of the UI
    // tests that asks for it (SHALE_SCRIPT_INSTANCE=1, in the fence's profile of its own) is the one exception (DEV-103).
    let start = start_of(after_crash, restarted, after_update);
    let (_instance_lock, handover) = claim_instance(screenshot.is_none() || script_live::keeps_instance(true, keys.is_some()), start, vault.as_slice(), frame_log.is_some());
    // after the claim: a start that gives up to the running Shale leaves no file behind (PERF-081)
    let frame_log = open_frame_log(frame_log.as_deref());

    // the system ending the session (logout, shutdown, kill, a closed terminal) is heard in a window run only, never in a script or picture run (DATA-038)
    let windowed = screenshot.is_none();
    if windowed {
        session_end::install();
    }
    // a panic of the normal window ends in a report and the crash window, never in a run of the testing aids (CRASH-011)
    let report_crashes = crash::takes_part(screenshot.is_some(), keys.is_some());
    if report_crashes {
        crash::install(crash::launch::start_window);
        if without_tabs {
            crash::tabs::ask_without_tabs();
        }
    }
    // the mark of the run: only the normal window that holds the lock of the single instance writes and reads it (CRASH-009)
    if run_mark::writes(report_crashes, instance::is_owner()) {
        run_mark::start();
    }
    let mut viewport = window(size);
    if screenshot.is_some() {
        viewport = picture_window(viewport);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    if screenshot.is_some() {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        options.event_loop_builder = Some(Box::new(|b| {
            b.with_activate_ignoring_other_apps(false);
        }));
    }
    // the testing aids (screenshots, recordings, scripts) never show a dialog on the desktop when the window fails (BUILD-080)
    let script_run = screenshot.is_some() || keys.is_some();
    let opts = app::Options { screenshot, vault, view, keys };
    let extras = Extras { result, events: events.map(|path| (path, events_content)), overlay_keys, record_limit, record_size, frame_log, dev: dev.then_some(dev_content), replay };
    let ran = crash::guard(report_crashes, || open_window(options, opts, handover, extras));
    // a run that ended without a crash: in good order, or with a window that could not open and said why; a crash keeps its mark, and its report explains it (CRASH-010)
    if matches!(ran, crash::Guarded::Done(_)) {
        run_mark::end();
    }
    // the instance lock goes before the program ends with a message; the hand-over socket went with the app
    drop(_instance_lock);
    let failure = match ran {
        crash::Guarded::Done(failure) => failure,
        // the report is written; the crash window shows it, and "Start again" finds the lock free (CRASH-005, CRASH-007)
        crash::Guarded::Crashed(crashed) => crashed.end(&crash::launch::start_window),
    };
    if let Some(failure) = failure {
        failure.end(script_run);
    }
    Ok(())
}

/// The helpers that the app starts itself and the benchmark harness: each is a mode of its own that ends the program, started before the process is hardened.
fn helper_modes() {
    // the web clipper's native host, started by a browser (CLIP-001): before anything else of the app, so no
    // window, vault or instance lock is ever touched; the browser's pipes have handles, so the attach left them alone
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if clip::requested(&args) {
            std::process::exit(clip::run(&args));
        }
    }
    // the layout helper of the Mermaid diagrams (MERM-019, SEC-064): started confined by the app, reads one request on its
    // standard input and writes the paint list on its standard output; before anything of the app, so no window, vault or
    // instance lock is touched
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if mermaid::helper::requested(&args) {
            std::process::exit(mermaid::helper::run_stdio());
        }
    }
    // the trampoline of the Windows sandbox (SEC-060, ADR-0055): lowers its own token, starts the program and ends with its
    // exit code; before anything of the app, so no window, vault or instance lock is touched
    #[cfg(windows)]
    {
        let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
        if let Some(start) = sandbox::trampoline::decode(&args) {
            std::process::exit(match start {
                Ok(inv) => sandbox::windows::run(inv),
                Err(e) => {
                    eprintln!("shale: {e}");
                    sandbox::windows::FAILED
                }
            });
        }
        // permissions that a confined run left on the person's files when it died (ADR-0055, SEC-B14) come off again
        drop(std::thread::Builder::new().name("confine-sweep".into()).spawn(sandbox::container::sweep_stale));
    }
    // the benchmark harness (BUILD-038): modes of their own, before the process is hardened (perf cannot attach to an undumpable one)
    #[cfg(feature = "bench")]
    if let Some(parsed) = bench::cli::parse(&std::env::args().skip(1).collect::<Vec<_>>()) {
        match parsed {
            Ok(command) => std::process::exit(bench::run(command)),
            Err(message) => {
                eprintln!("shale: {message}\n{}", bench::cli::USAGE);
                std::process::exit(2);
            }
        }
    }
}

/// The modes that need the process hardened and never open a window: git's askpass helper, the Matrix commands, the crash window and the commands of `shale`.
fn windowless_modes() {
    // the crash window (CRASH-005): started by a program that crashed, it only shows the report the argument names; after the hardening of the process and before the rest of the app, so no
    // window of the app, vault, setting or instance lock is touched, and it never starts another crash window (CRASH-006)
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let Some(report) = crash::launch::requested(&args) {
            std::process::exit(crash::window::run(&report));
        }
    }
    // git's askpass helper (SYNC-054): answers one prompt from the keyring, opens nothing
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if git::credentials::askpass_requested(std::env::var_os(git::credentials::ASKPASS_ENV).as_deref(), &args) {
            std::process::exit(git::credentials::run_askpass(&args[0]));
        }
    }
    // the Matrix add-on's commands: a server's versions (CHAT-006), and sign-in, sign-out, who-am-I and the list of accounts (CHAT-241); no window, no instance lock
    if std::env::args().nth(1).as_deref() == Some("matrix-versions") {
        std::process::exit(extension::chat::cli::run(std::env::args().skip(2)));
    }
    if let Some(command) = std::env::args().nth(1).filter(|c| matches!(c.as_str(), "matrix-signin" | "matrix-signout" | "matrix-whoami" | "matrix-accounts")) {
        std::process::exit(extension::chat::cli::run_account(&command, std::env::args().skip(2)));
    }
    // a command: no window, no instance lock, the exit code says how it went (CLI-001, CLI-008, SITE-011, BOOK-011)
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if let Some(code) = cli::run(&args) {
            std::process::exit(code);
        }
    }
}

/// How this start came about, from its options: `--after-crash` wins over `--restarted` and `--after-update`; a bare `--restarted` is a start after an update whose old run
/// is not known (an older Shale started it).
fn start_of(after_crash: Option<Option<u64>>, restarted: bool, after_update: Option<u64>) -> instance::Start {
    match (after_crash, restarted || after_update.is_some()) {
        (Some(started), _) => instance::Start::AfterCrash { started },
        (None, true) => instance::Start::AfterUpdate { started: after_update },
        (None, false) => instance::Start::Normal,
    }
}

/// Takes the lock of the single instance when `wanted` and starts the hand-over socket; a second start hands its folders `vault` to the running Shale and ends
/// (DATA-015). A start after an update waits for the old Shale to let go of the lock (UPD-019) and, when it does not, hands nothing to it either (#1494). A start from the crash window waits too, but hands nothing to the
/// Shale that crashed, and when it does not let go says so in a window with "Try again" (CRASH-007). What each kind does is `instance::decide`.
/// With `own_process` (`--frame-log`) the run is about this process: it never hands over, but says so and ends with exit code 1 (PERF-081).
fn claim_instance(wanted: bool, start: instance::Start, vault: &[PathBuf], own_process: bool) -> (Option<fsutil::FileLock>, Option<instance::Handover>) {
    // (before anything else of the start: the run's start time is the one a crash report and `shale/hello` tell)
    instance::run_started();
    let mut handover = None;
    if !wanted {
        return (None, handover);
    }
    let dir = instance::default_dir();
    let claim = instance::claim(&dir, start.wait());
    let step = instance::decide(instance::Found::from(&claim), start, || start.old().map_or(instance::Who::Other, |old| instance::who_holds(&dir, old)));
    // DATA-015: the running Shale takes the folder or file and comes forward
    let hand_over_and_end = || -> Option<fsutil::FileLock> {
        if own_process {
            eprintln!("shale: --frame-log logs the Shale it starts, but Shale already runs with this profile; quit it first");
            std::process::exit(1)
        }
        if instance::hand_over(&dir, vault) {
            std::process::exit(0);
        }
        instance::show_already_running();
        std::process::exit(1)
    };
    let owned = |lock, handover: &mut Option<instance::Handover>| {
        instance::mark_owner();
        match instance::listen(&dir) {
            Ok(h) => *handover = Some(h),
            Err(e) => eprintln!("Shale could not open its hand-over socket ({e}); a second start cannot pass its files on."),
        }
        Some(lock)
    };
    let lock = match (claim, step) {
        (instance::Claim::Owner(lock), _) => owned(lock, &mut handover),
        (instance::Claim::Unchecked(e), _) => {
            // a broken data folder must not lock the person out of their notes
            eprintln!("Shale could not check whether it is already running ({e}); starting anyway.");
            None
        }
        (_, instance::Step::StillRunning(old, pid)) => match instance::wait_for_old(&dir, old, pid) {
            // Linux: winit allows one event loop per process and the wait made it, so Shale starts itself again (`instance::go_on_after_wait`); elsewhere it goes on here
            #[cfg(target_os = "linux")]
            instance::Waited::Got(lock) => instance::go_on_after_wait(lock),
            #[cfg(not(target_os = "linux"))]
            instance::Waited::Got(lock) => owned(lock, &mut handover),
            // the old Shale ended and another one runs now: it is not blamed, it gets the folders as a normal start gives them
            instance::Waited::HandOver => hand_over_and_end(),
            instance::Waited::Quit => std::process::exit(1),
        },
        (_, instance::Step::HandOver) => hand_over_and_end(),
        (_, _) => {
            instance::show_already_running();
            std::process::exit(1);
        }
    };
    (lock, handover)
}

/// Makes the window and runs the app in it until it ends. `None` when the window ended the way the person asked; else why it did not
/// open or had to close (BUILD-079). The failure happens before `new_app`, so it never touches the vault or the settings.
#[cfg(target_os = "linux")]
fn open_window(options: eframe::NativeOptions, opts: app::Options, handover: Option<instance::Handover>, extras: Extras) -> Option<window_error::Failure> {
    // no display and no keyboard library are found here, before winit panics or fails on them
    if let Some(failure) = window_error::session::preflight() {
        return Some(failure);
    }
    // eframe only logs the error that ends its window and then returns success: keep that one record
    window_error::capture::install();
    // Our own event loop, so drops from other programs can be listened for on Wayland
    // before the clipboard helper starts (see wl_drop).
    let event_loop = match winit::event_loop::EventLoop::<eframe::UserEvent>::with_user_event().build() {
        Ok(event_loop) => event_loop,
        Err(e) => return Some(window_error::Failure::connection(&e.to_string())),
    };
    import::wl_drop::attach(&event_loop);
    let windowed = opts.screenshot.is_none();
    let app = eframe::create_native(
        "Shale",
        options,
        Box::new(move |cc| {
            window_error::window_is_open();
            Ok(Box::new(crash::Reported::new(crash::border(|| new_app(cc, opts, handover, extras)))))
        }),
        &event_loop,
    );
    // a lost X server is a request to end the session too, and saves (DATA-029): every callback of the application passes the watch of the display
    let mut app = session_end::x11::watch(app, &event_loop, windowed);
    let ran = event_loop.run_app(&mut app).map_err(|e| e.to_string());
    window_error::outcome(ran, window_error::capture::recorded())
}

/// Makes the window and runs the app in it (see the Linux one): `eframe::run_native` returns the error itself here.
#[cfg(not(target_os = "linux"))]
fn open_window(options: eframe::NativeOptions, opts: app::Options, handover: Option<instance::Handover>, extras: Extras) -> Option<window_error::Failure> {
    let ran = eframe::run_native(
        "Shale",
        options,
        Box::new(move |cc| {
            window_error::window_is_open();
            Ok(Box::new(crash::Reported::new(crash::border(|| new_app(cc, opts, handover, extras)))))
        }),
    );
    window_error::outcome(ran.map_err(|e| e.to_string()), None)
}

#[cfg(test)]
mod tests {
    use super::{icon, instance, parse_args, parse_size, start_of, window, Cli, Parsed, MIN_WINDOW};
    use eframe::egui;
    use std::path::PathBuf;

    fn parse(args: &[&str]) -> Parsed {
        parse_args(args.iter().map(|s| s.to_string()))
    }

    fn cli(p: Parsed) -> Cli {
        match p {
            Parsed::Run(c) => *c,
            other => panic!("{other:?}"),
        }
    }

    fn bad(args: &[&str]) -> String {
        match parse(args) {
            Parsed::Bad(m) => m,
            other => panic!("{args:?}: {other:?}"),
        }
    }

    // spec: BUILD-042 (#328: a release build opened a console window next to the app on Windows)
    #[test]
    fn build_042_a_release_build_is_a_windows_program_that_attaches_to_the_console_of_its_terminal_first() {
        let source = include_str!("main.rs");
        let code = source.split("\nmod tests {").next().expect("the program part");
        assert!(code.contains("#![cfg_attr(not(debug_assertions), windows_subsystem = \"windows\")]"), "no console window in a release build, a console in a debug build");
        let main = &code[code.find("fn main() -> eframe::Result {").expect("main")..];
        let attach = main.find("console::attach_parent();").expect("main attaches to the parent console");
        assert!(main[..attach].ends_with("#[cfg(windows)]\n    "), "only on Windows");
        for first_output in ["bench::cli::parse(", "askpass_requested(", "parse_args(", "eprintln!", "println!", "harden_process("] {
            assert!(attach < main.find(first_output).expect(first_output), "the attach comes before {first_output}");
        }
    }

    // spec: SEC-019
    #[test]
    fn sec_019_a_release_build_hardens_the_process_at_start_and_a_failure_only_tells_stderr() {
        let source = include_str!("main.rs");
        let code = source.split("\nmod tests {").next().expect("the program part");
        let main = &code[code.find("fn main() -> eframe::Result {").expect("main")..];
        let call = "if let Err(e) = secret::harden_process(cfg!(not(debug_assertions))) {";
        let at = main.find(call).expect("main hardens the process, in a release build only");
        let body = &main[at + call.len()..];
        let body = &body[..body.find("\n    }").expect("the end of the failure branch")];
        assert!(body.contains("eprintln!(\"shale: could not make the process undumpable: {e}\")"), "{body}");
        assert!(!body.contains("exit") && !body.contains("return") && !body.contains("panic") && !body.contains('?'), "a failure never stops the program: {body}");
        // before anything reads or holds a secret: the git askpass helper and the window come after it
        assert!(at < main.find("askpass_requested(").expect("askpass"), "hardened before the askpass helper runs");
        assert!(at < main.find("eframe::run_native").expect("the window"), "hardened before the window opens");
    }

    // spec: CLI-020
    #[test]
    fn cli_020_the_process_is_hardened_before_a_command_is_dispatched() {
        let source = include_str!("main.rs");
        let code = source.split("\nmod tests {").next().expect("the program part");
        let main = &code[code.find("fn main() -> eframe::Result {").expect("main")..];
        let hardened = main.find("secret::harden_process(").expect("main hardens the process");
        assert!(hardened < main.find("cli::run(").expect("main dispatches the commands"), "a command (mail fetch, MCP) reads secrets: the hardening comes first");
    }

    // spec: CRASH-008
    #[test]
    fn crash_008_without_tabs_is_an_option_that_changes_nothing_else() {
        assert!(cli(parse(&["--without-tabs"])).without_tabs);
        assert!(!cli(parse(&["--restarted"])).without_tabs && !cli(parse(&[])).without_tabs);
        let c = cli(parse(&["--restarted", "--without-tabs", "--vault", "/v"]));
        assert!(c.restarted && c.without_tabs && c.vault == Some(PathBuf::from("/v")));
    }

    // spec: CRASH-007
    #[test]
    fn crash_007_after_crash_is_an_option_with_the_start_of_the_crashed_run() {
        assert_eq!(cli(parse(&[])).after_crash, None);
        let c = cli(parse(&["--restarted", "--after-crash", "1765900000", "--without-tabs"]));
        assert_eq!((c.after_crash, c.restarted, c.without_tabs), (Some(Some(1_765_900_000)), true, true));
        // a report that could not be read: the run is not known, and the option still says that it is a start from the crash window
        assert_eq!(cli(parse(&["--restarted", "--after-crash", "unknown"])).after_crash, Some(None));
        for bad in [&["--after-crash"][..], &["--after-crash", "soon"], &["--after-crash", "-1"]] {
            assert!(matches!(parse(bad), Parsed::Bad(_)), "{bad:?}");
        }
    }

    // spec: CRASH-007
    #[test]
    fn crash_007_the_arguments_after_the_wait_parse_as_a_normal_start_with_the_rest_unchanged() {
        let original = ["--restarted", "--after-crash", "unknown", "--without-tabs", "--view", "--restarted", "--vault", "/v"];
        let before = cli(parse(&original));
        assert!(before.restarted && before.after_crash == Some(None), "the start of the crash window");
        let after: Vec<String> = instance::args_after_wait(original.iter().map(std::ffi::OsString::from)).into_iter().map(|a| a.into_string().unwrap()).collect();
        let c = cli(parse_args(after));
        assert_eq!((c.restarted, c.after_crash), (false, None), "a normal start: it never waits in a window");
        assert_eq!((c.without_tabs, c.view, c.vault), (before.without_tabs, before.view, before.vault), "everything else is as it was: the value `--restarted` of `--view` too");
    }

    // spec: UPD-019
    #[test]
    fn upd_019_restarted_is_a_flag_that_changes_nothing_else() {
        assert!(!cli(parse(&[])).restarted);
        assert!(cli(parse(&["--restarted"])).restarted);
        let c = cli(parse(&["--restarted", "--vault", "/v"]));
        assert!(c.restarted && c.vault == Some(PathBuf::from("/v")), "the vault folder is not eaten by the flag");
    }

    // spec: UPD-019
    #[test]
    fn upd_019_after_update_is_an_option_with_the_start_of_the_run_that_updated() {
        assert_eq!(cli(parse(&[])).after_update, None);
        let c = cli(parse(&["--restarted", "--after-update", "1765900000", "--without-tabs", "--vault", "/v"]));
        assert_eq!((c.after_update, c.restarted, c.without_tabs, c.vault), (Some(1_765_900_000), true, true, Some(PathBuf::from("/v"))));
        // the strictness of `--after-crash`: a number of seconds, nothing else (there is no "unknown": the old Shale always knows its start)
        for bad in [&["--after-update"][..], &["--after-update", "soon"], &["--after-update", "-1"], &["--after-update", "unknown"]] {
            assert!(matches!(parse(bad), Parsed::Bad(_)), "{bad:?}");
        }
        // the kind of start: a bare `--restarted` does not know the old run, `--after-crash` wins when both are given
        let start = |args: &[&str]| {
            let c = cli(parse(args));
            start_of(c.after_crash, c.restarted, c.after_update)
        };
        assert_eq!(start(&[]), instance::Start::Normal);
        assert_eq!(start(&["--restarted"]), instance::Start::AfterUpdate { started: None });
        assert_eq!(start(&["--restarted", "--after-update", "77"]), instance::Start::AfterUpdate { started: Some(77) });
        assert_eq!(start(&["--restarted", "--after-update", "77", "--after-crash", "88"]), instance::Start::AfterCrash { started: Some(88) });
        assert_eq!(start(&["--restarted", "--after-update", "77", "--after-crash", "unknown"]), instance::Start::AfterCrash { started: None });
    }

    // spec: UPD-019
    #[test]
    fn upd_019_the_arguments_after_the_wait_of_an_update_parse_as_a_normal_start() {
        let original = ["--restarted", "--after-update", "1765900000", "--without-tabs", "--view", "--after-update", "--vault", "/v"];
        let before = cli(parse(&original));
        assert!(before.restarted && before.after_update == Some(1_765_900_000), "the start after an update");
        let after: Vec<String> = instance::args_after_wait(original.iter().map(std::ffi::OsString::from)).into_iter().map(|a| a.into_string().unwrap()).collect();
        let c = cli(parse_args(after));
        assert_eq!((c.restarted, c.after_update, c.after_crash), (false, None, None), "a normal start: it never waits in a window");
        assert_eq!((c.without_tabs, c.view, c.vault), (before.without_tabs, before.view, before.vault), "everything else is as it was: the value `--after-update` of `--view` too");
    }

    // spec: BUILD-019 (#85: an old build skipped --size and opened "1360x840" as a new vault)
    #[test]
    fn an_unknown_option_is_an_error_not_a_vault() {
        assert_eq!(bad(&["--sise", "1360x840"]), "unknown option --sise");
        assert_eq!(bad(&["-x"]), "unknown option -x");
        assert_eq!(bad(&["notes", "1360x840"]), "one vault folder only, got notes and 1360x840");
        assert_eq!(bad(&["--vault", "a", "b"]), "one vault folder only, got a and b");
        assert!(bad(&["--size", "1360"]).contains("not 1360"));
    }

    // spec: DEV-083
    #[test]
    fn dev_083_result_names_a_file_and_needs_a_screenshot_or_a_recording() {
        let c = cli(parse(&["--screenshot", "o.png", "--keys", "expect:@Sync", "--result", "r.json"]));
        assert_eq!(c.result, Some(PathBuf::from("r.json")));
        assert_eq!(cli(parse(&["--record", "c.webm", "--result", "r.json"])).result, Some(PathBuf::from("r.json")));
        assert_eq!(bad(&["--keys", "dump", "--result", "r.json"]), "--result goes with --screenshot or --record");
        assert_eq!(cli(parse(&[])).result, None);
    }

    // spec: DEV-137
    #[test]
    fn dev_137_events_name_a_file_need_a_screenshot_or_a_recording_and_content_needs_events() {
        let c = cli(parse(&["--screenshot", "o.png", "--keys", "key:Tab", "--events", "e.jsonl"]));
        assert_eq!((c.events, c.events_content), (Some(PathBuf::from("e.jsonl")), false));
        let c = cli(parse(&["--record", "c.webm", "--events", "e.jsonl", "--events-content"]));
        assert_eq!((c.events, c.events_content), (Some(PathBuf::from("e.jsonl")), true));
        assert_eq!(bad(&["--keys", "dump", "--events", "e.jsonl"]), "--events goes with --screenshot or --record");
        assert_eq!(bad(&["--screenshot", "o.png", "--events-content"]), "--events-content goes with --events");
        let c = cli(parse(&[]));
        assert_eq!((c.events, c.events_content), (None, false));
    }

    // spec: DEV-147
    #[test]
    fn dev_147_replay_names_a_file_needs_a_screenshot_or_a_recording_and_never_goes_with_keys() {
        let c = cli(parse(&["--screenshot", "o.png", "--replay", "e.jsonl"]));
        assert_eq!((c.replay, c.keys), (Some(PathBuf::from("e.jsonl")), None));
        let c = cli(parse(&["--record", "c.webm", "--replay", "e.jsonl", "--events", "n.jsonl", "--result", "r.json"]));
        assert_eq!((c.replay, c.events), (Some(PathBuf::from("e.jsonl")), Some(PathBuf::from("n.jsonl"))));
        assert_eq!(cli(parse(&["--screenshot", "o.png"])).replay, None);
        assert_eq!(bad(&["--replay", "e.jsonl"]), "--replay goes with --screenshot or --record");
        assert_eq!(bad(&["--screenshot", "o.png", "--replay", "e.jsonl", "--keys", "key:Tab"]), "--replay and --keys are two ways to give input; use one of them");
        assert_eq!(bad(&["--screenshot", "o.png", "--keys", "", "--replay", "e.jsonl"]), "--replay and --keys are two ways to give input; use one of them");
        assert_eq!(bad(&["--replay"]), "--replay needs a value");
    }

    // spec: KEY-082
    #[test]
    fn key_082_overlay_keys_switches_the_key_overlay_on_and_nothing_else_does() {
        assert!(!cli(parse(&[])).overlay_keys, "off unless asked for");
        assert!(cli(parse(&["--overlay", "keys"])).overlay_keys);
        assert!(cli(parse(&["--record", "c.webm", "--overlay", "keys"])).overlay_keys, "in a recording");
        assert!(cli(parse(&["--screenshot", "o.png", "--overlay", "keys"])).overlay_keys, "in a screenshot run");
        assert_eq!(bad(&["--overlay", "mouse"]), "--overlay needs keys, not mouse");
        assert_eq!(bad(&["--overlay"]), "--overlay needs a value");
    }

    // spec: DEV-144
    #[test]
    fn dev_144_record_limit_is_seconds_from_1_to_1800_and_goes_with_record() {
        assert_eq!(cli(parse(&["--record", "c.webm"])).record_limit, None);
        assert_eq!(cli(parse(&["--record", "c.webm", "--record-limit", "600"])).record_limit, Some(600));
        assert_eq!(cli(parse(&["--record", "c.webm", "--record-limit", "1800", "--size", "1920x1080"])).size, [1920.0, 1080.0]);
        for wrong in ["0", "1801", "x", "-5", "1.5"] {
            assert!(bad(&["--record", "c.webm", "--record-limit", wrong]).contains("--record-limit needs a number of seconds from 1 to 1800"), "{wrong}");
        }
        assert_eq!(bad(&["--screenshot", "o.png", "--record-limit", "90"]), "--record-limit goes with --record");
    }

    // spec: BUILD-019
    // spec: DEV-150
    #[test]
    fn dev_150_dev_and_dev_content_turn_the_dev_log_on_and_go_with_a_normal_window() {
        let c = cli(parse(&["--dev"]));
        assert_eq!((c.dev, c.dev_content), (true, false));
        let c = cli(parse(&["--dev=content", "--vault", "/v", "--size", "1400x900"]));
        assert_eq!((c.dev, c.dev_content, c.vault), (true, true, Some(PathBuf::from("/v"))));
        let c = cli(parse(&["/v", "--keys", "key:Down", "--dev"]));
        assert!(c.dev, "scripted keys of a normal window are fine");
        let c = cli(parse(&[]));
        assert_eq!((c.dev, c.dev_content), (false, false));
        assert_eq!(bad(&["--dev=all"]), "--dev takes no value, or =content, not --dev=all");
        assert!(bad(&["--dev", "--screenshot", "o.png"]).starts_with("--dev is for a normal window"));
        assert!(bad(&["--record", "c.webm", "--dev=content"]).starts_with("--dev is for a normal window"));
        assert!(matches!(parse(&["--dev", "--help"]), Parsed::Help));
    }

    // spec: BUILD-019
    #[test]
    fn an_option_needs_its_value() {
        for o in ["--screenshot", "--record", "--vault", "--view", "--keys", "--size", "--result", "--events", "--record-limit", "--frame-log"] {
            assert_eq!(bad(&[o]), format!("{o} needs a value"));
        }
    }

    // spec: DEV-019, DEV-145
    #[test]
    fn dev_019_the_window_of_a_picture_run_is_not_shrunk_to_the_monitor() {
        let w = super::picture_window(window([1920.0, 1080.0]));
        assert_eq!((w.clamp_size_to_monitor_size, w.inner_size), (Some(false), Some(eframe::egui::vec2(1920.0, 1080.0))));
    }

    // spec: PERF-081
    #[test]
    fn perf_081_frame_log_takes_a_file_goes_with_a_normal_window_and_is_not_in_the_usage() {
        assert_eq!(cli(parse(&[])).frame_log, None);
        assert_eq!(cli(parse(&["--frame-log", "f.log", "--vault", "/v"])).frame_log, Some(PathBuf::from("f.log")));
        assert!(!super::USAGE.contains("--frame-log"), "a developer option of measurements");
    }

    // spec: DEV-007
    #[test]
    fn a_window_size_is_width_x_height_and_not_tiny() {
        assert_eq!(parse_size("1360x840"), Some([1360.0, 840.0]));
        assert_eq!(parse_size("100x100"), None);
        assert_eq!(parse_size("1360"), None);
        assert_eq!(parse_size("axb"), None);
    }
    // spec: DEV-013
    #[test]
    fn no_arguments_start_with_the_defaults() {
        assert_eq!(
            cli(parse(&[])),
            Cli {
                screenshot: None,
                record: None,
                vault: None,
                view: None,
                keys: None,
                size: [1360.0, 840.0],
                size_given: false,
                result: None,
                events: None,
                events_content: false,
                replay: None,
                overlay_keys: false,
                record_limit: None,
                frame_log: None,
                dev: false,
                dev_content: false,
                restarted: false,
                without_tabs: false,
                after_crash: None,
                after_update: None
            }
        );
    }

    // spec: DEV-013
    #[test]
    fn every_option_is_read() {
        let c = cli(parse(&["--vault", "/v", "--screenshot", "out.png", "--view", "tasks", "--keys", "key:Down|key:Tab", "--size", "1400x900"]));
        assert_eq!(
            c,
            Cli {
                screenshot: Some("out.png".into()),
                record: None,
                vault: Some("/v".into()),
                view: Some("tasks".into()),
                keys: Some("key:Down|key:Tab".into()),
                size: [1400.0, 900.0],
                size_given: true,
                result: None,
                events: None,
                events_content: false,
                replay: None,
                overlay_keys: false,
                record_limit: None,
                frame_log: None,
                dev: false,
                dev_content: false,
                restarted: false,
                without_tabs: false,
                after_crash: None,
                after_update: None
            }
        );
    }

    // spec: DEV-013, BUILD-019
    #[test]
    fn a_bare_word_is_the_vault_and_a_second_one_is_an_error() {
        assert_eq!(cli(parse(&["/notes"])).vault, Some(PathBuf::from("/notes")));
        assert_eq!(cli(parse(&["/b", "--vault", "/a"])).vault, Some(PathBuf::from("/a")), "--vault after a bare word wins");
        assert_eq!(bad(&["--vault", "/a", "/b"]), "one vault folder only, got /a and /b");
        assert_eq!(bad(&["/a", "/b"]), "one vault folder only, got /a and /b");
    }

    // spec: DEV-013, BUILD-019
    #[test]
    fn unknown_options_and_missing_values_are_errors() {
        assert_eq!(bad(&["--nonsense", "--vault"]), "unknown option --nonsense");
        assert_eq!(bad(&["--vault"]), "--vault needs a value");
        assert_eq!(bad(&["--screenshot"]), "--screenshot needs a value");
        assert_eq!(bad(&["-x", "--view"]), "unknown option -x");
    }

    // spec: DEV-013
    #[test]
    fn help_ends_with_success_before_anything_else_is_judged() {
        assert_eq!(parse(&["-h"]), Parsed::Help);
        assert_eq!(parse(&["--vault", "/v", "--help"]), Parsed::Help);
        assert_eq!(parse(&["--help", "--size", "bad"]), Parsed::Help);
    }

    // spec: DEV-013, BUILD-019, NAV-030
    #[test]
    fn a_bad_size_is_an_error_for_exit_code_2() {
        for bad_args in [&["--size", "100x100"][..], &["--size", "1279x720"], &["--size", "1280x719"], &["--size", "1360"], &["--size", "axb"], &["--size"]] {
            let m = self::bad(bad_args);
            assert!(m.contains("--size needs"), "{m}");
        }
        assert_eq!(cli(parse(&["--size", "1280x720"])).size, MIN_WINDOW, "the smallest window is allowed");
    }

    // spec: NAV-030
    #[test]
    fn nav_030_the_window_cannot_be_made_smaller_than_1280x720() {
        let w = window([1360.0, 840.0]);
        assert_eq!(w.inner_size, Some(egui::vec2(1360.0, 840.0)));
        assert_eq!(w.min_inner_size, Some(egui::vec2(1280.0, 720.0)));
        assert_eq!(MIN_WINDOW, [1280.0, 720.0]);
    }

    // spec: NAV-031
    #[test]
    fn nav_031_every_shale_window_carries_the_app_icon() {
        let i = icon();
        assert_eq!((i.width, i.height, i.rgba.len()), (256, 256, 256 * 256 * 4));
        assert!(i.rgba.chunks(4).any(|p| p[3] == 0), "the corners around the rounded square are transparent");
        assert_eq!(window([1360.0, 840.0]).icon.as_deref(), Some(&i));
        assert_eq!(crate::instance::already_running_window().icon.as_deref(), Some(&i));
    }

    // spec: NAV-031
    #[test]
    fn nav_031_the_linux_download_has_a_desktop_file_that_matches_the_window() {
        let desktop = std::fs::read_to_string("assets/icon/shale.desktop").unwrap();
        for line in ["[Desktop Entry]", "Type=Application", "Name=Shale", "Exec=shale", "Icon=shale", "StartupWMClass=shale"] {
            assert!(desktop.lines().any(|l| l == line), "shale.desktop lacks {line}");
        }
        assert_eq!(window([1360.0, 840.0]).app_id.as_deref(), Some("shale"), "the app id is what Wayland matches the desktop file by");
        let build = std::fs::read_to_string(".github/workflows/build.yml").unwrap();
        assert!(build.contains("cp assets/icon/shale.desktop assets/icon/shale.svg scripts/install.sh dist/shale/"), "the release tarball has the desktop file and the icon");
    }

    // spec: DEV-013
    // spec: DEV-019, DEV-013
    #[test]
    fn dev_019_record_takes_a_webm_name_and_excludes_screenshot() {
        let c = cli(parse(&["--record", "c.webm", "--keys", "key:Down", "--size", "1400x900"]));
        assert_eq!((c.record, c.screenshot, c.size), (Some("c.webm".into()), None, [1400.0, 900.0]));
        assert!(bad(&["--record", "c.png"]).contains("ending in .webm"));
        assert_eq!(bad(&["--record"]), "--record needs a value");
        assert!(bad(&["--record", "c.webm", "--screenshot", "o.png"]).contains("two modes"));
        assert!(bad(&["--record", "c.webm", "--keys", "nonsense:x"]).starts_with("--keys: "));
    }

    // spec: DEV-013
    #[test]
    fn bad_keys_are_an_error_for_exit_code_2() {
        match parse(&["--screenshot", "o.png", "--keys", "nonsense:thing"]) {
            Parsed::Bad(m) => assert!(m.starts_with("--keys: "), "{m}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(parse(&["--keys", "key:Down|click:@Sync"]), Parsed::Run(_)));
        assert!(matches!(parse(&["--keys", ""]), Parsed::Run(_)));
    }
}
