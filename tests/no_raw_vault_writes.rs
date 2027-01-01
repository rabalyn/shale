//! The importers and the sync code write the files of a vault only through the helpers that never
//! follow a link (SEC-056): `fsutil::write_atomic_in`, `create_new`, `copy_new`, `Vault::abs_checked`,
//! `vault::write_path`. A raw `fs::write`, `File::create` or `create_dir_all` in these modules is a
//! write that could leave the vault through a link, unless it is on a list below with its reason.

use std::fs;
use std::path::{Path, PathBuf};

#[path = "rs_scan/cut.rs"]
mod cut;

/// The modules that write vault files from outside data: a folder (below `src/`) or a file.
const MODULES: &[&str] = &["import", "import.rs", "git", "git.rs", "gitsync", "gitsync.rs", "chat/archive", "media", "social", "clip", "calendar", "board"];

const CALLS: &[&str] = &["fs::write(", "File::create(", "create_dir_all("];

/// `(file, trimmed text of the line, reason)`: single raw calls that are fine.
const ALLOWED_LINES: &[(&str, &str, &str)] = &[
    ("src/git.rs", "let _ = std::fs::create_dir_all(&dir);", "the folder of the hooks blocker, in Shale's own data folder"),
    (
        "src/gitsync/foreign.rs",
        r#"std::fs::create_dir_all(parent).map_err(|e| Cant::other(format!("could not make {}: {e}", parent.display()), true))?;"#,
        "the folder of a file that comes back after a merge, whose path went through `vault::write_path` just before (a link in an existing part of it is refused there); the file itself is made with `create_new`",
    ),
    ("src/calendar/store.rs", "None => std::fs::create_dir_all(dir),", "a calendar in a folder of its own, which is in no vault; in a vault `make_dirs_for` makes it (DATA-050)"),
    ("src/git/guard.rs", r#"std::fs::create_dir_all(d).map_err(|e| format!("The list of checked files could not be saved: {e}"))?;"#, "the `.shale` folder; the file itself is written with `write_atomic_in`"),
    (
        "src/git/incoming.rs",
        r#"std::fs::create_dir_all(path).map_err(|e| format!("could not make {}: {e}", path.display()))"#,
        "the folder of a conflict copy (the path went through `vault::write_path` just before) or of the kept text in the git folder; the file itself is made with `create_new` or `write_atomic`",
    ),
    ("src/gitsync/trail/store.rs", "std::fs::create_dir_all(folder(vault)).map_err(failed)?;", "the `.shale/trail` folder, after `ensure_no_links`; the file itself is written with `create_new` or `replace_if_unchanged_in`"),
    ("src/gitsync/trail/store.rs", "std::fs::create_dir_all(dir).map_err(failed)?;", "the folder of this device's state, in Shale's own data folder"),
    (
        "src/git/partial.rs",
        "std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;",
        "the folder of a file that comes back after a pull that did not finish, whose path went through `vault::write_path` just before; the file itself is made with `create_new`",
    ),
    ("src/git/lfs/transfer.rs", "std::fs::create_dir_all(&folder).map_err(unwritable)?;", "`tmp` of the LFS folder of the git folder, not a file of the vault"),
    ("src/git/lfs/transfer.rs", "std::fs::create_dir_all(parent).map_err(unwritable)?;", "the folder of an object in the LFS store of the git folder, not a file of the vault"),
    ("src/git/lfs.rs", "if let Err(e) = std::fs::create_dir_all(&bad).and_then(|()| crate::fsutil::rename_replace(&object, &bad.join(&p.oid))) {", "`bad` of the LFS folder of the git folder, not a file of the vault"),
    ("src/git/exclude.rs", "std::fs::create_dir_all(&info)?;", "`info` in the git folder, not a file of the vault, after `ensure_no_links`"),
    ("src/git/ignore.rs", r#"std::fs::create_dir_all(&dir).map_err(|e| format!("No place for the preview: {e}"))?;"#, "a scratch folder in a private temp folder, never the vault"),
];

const ALLOWED_FILES: &[(&str, &str)] = &[
    ("src/gitsync/trail/keep.rs", "the folder of the key on this device, in Shale's own data folder, never the vault"),
    ("src/git/host/hostkey.rs", "`~/.ssh` of the person, not the vault"),
    ("src/git/host/ssh.rs", "the folder of the generated ssh key, not the vault"),
    ("src/git/install.rs", "the download of git-lfs into Shale's own data folder"),
    ("src/gitsync/moveout.rs", "the folder the history store moves to, never the vault"),
    ("src/git/known.rs", "Shale's own list of trusted repositories"),
    ("src/git/drives.rs", "Shale's own note of the drives of a vault, in its data folder"),
    ("src/git/own_server.rs", "the switch \"this server is mine\" of this device, in Shale's data folder"),
    ("src/git/purge.rs", "the pending purge, in the history store (outside the vault)"),
    ("src/git/transfer/folder.rs", "the private temp folder of a transfer, never the vault"),
    ("src/git/history.rs", "the history store, and the id file, whose path went through `write_path`"),
    ("src/import/docx.rs", "`prepare` checks the month folder with `vault::write_path` before `create_dir_all`; the temp folder is below it"),
    ("src/import/docx_look.rs", "a private temp folder of the look conversion"),
    ("src/social/clips.rs", "Shale's own cache folder"),
    ("src/image_cache.rs", "Shale's own cache folder"),
    ("src/social/demo.rs", "a demo folder in the temp folder"),
    ("src/social/post_index.rs", "Shale's own cache folder"),
    ("src/clip/import.rs", "writes through the vault's own checks (`abs_checked`)"),
    ("src/clip/manifest.rs", "the browser's native-messaging folder, not the vault"),
    ("src/clip/spool.rs", "the spool folder in Shale's own data folder"),
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.ends_with("tests.rs") || name.starts_with("ui_test") || rel.contains("/tests/")
}

/// The lines of production code, with their line numbers: every test-only item is cut where it ends
/// (`tests/rs_scan/cut.rs`; a file with `#![cfg(test)]` has none), so the code after a test helper, a
/// test-only import or a test module is looked at too (#1420). Comment lines are left out.
fn production_lines(text: &str) -> Vec<(usize, String)> {
    cut::cut_tests(text, false).lines().enumerate().filter(|(_, line)| !line.trim_start().starts_with("//")).map(|(i, line)| (i + 1, line.to_string())).collect()
}

/// `file:line: text` of every raw write call in the modules that is allowed neither by its line nor by its file.
fn raw_writes(files: &[(String, String)]) -> Vec<String> {
    let mut bad = Vec::new();
    for (rel, text) in files {
        let inside = MODULES.iter().any(|m| rel == &format!("src/{m}") || rel.starts_with(&format!("src/{m}/")));
        if !inside || is_test_file(rel) || ALLOWED_FILES.iter().any(|(f, _)| f == rel) {
            continue;
        }
        for (n, line) in production_lines(text) {
            if CALLS.iter().any(|c| line.contains(c)) && !ALLOWED_LINES.iter().any(|(f, l, _)| f == rel && *l == line.trim()) {
                bad.push(format!("{rel}:{n}: {}", line.trim()));
            }
        }
    }
    bad
}

fn read_sources() -> Vec<(String, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut paths = Vec::new();
    sources(&root.join("src"), &mut paths);
    paths.sort();
    paths.iter().map(|p| (p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/"), fs::read_to_string(p).unwrap())).collect()
}

// spec: SEC-056, SEC-062
#[test]
fn sec_056_importers_and_sync_write_vault_files_only_through_the_helpers() {
    let files = read_sources();
    assert!(files.iter().filter(|(rel, _)| rel.starts_with("src/git/") || rel.starts_with("src/import/")).count() >= 10, "the modules are found");
    let bad = raw_writes(&files);
    assert!(bad.is_empty(), "write a vault file with `fsutil::write_atomic_in`, `create_new` or `copy_new`, or list the call with its reason (SEC-056):\n{}", bad.join("\n"));
    for (f, _) in ALLOWED_FILES {
        assert!(files.iter().any(|(rel, _)| rel == f), "{f} is listed but does not exist");
    }
}

// spec: SEC-056
#[test]
fn sec_056_the_scan_finds_a_raw_write_and_leaves_tests_alone() {
    let files = [
        ("src/import/a.rs".to_string(), "fn f() {\n    std::fs::write(p, b)?;\n    // fs::write(in a comment)\n}\n#[cfg(test)]\nmod tests {\n    fn t() { std::fs::write(p, b); }\n}\n".to_string()),
        ("src/other/b.rs".to_string(), "fn f() { std::fs::write(p, b); }\n".to_string()),
        ("src/import/c_tests.rs".to_string(), "fn f() { std::fs::write(p, b); }\n".to_string()),
    ];
    assert_eq!(raw_writes(&files), ["src/import/a.rs:2: std::fs::write(p, b)?;"]);
}

// spec: SEC-056
#[test]
fn sec_056_a_raw_write_after_a_test_only_item_is_found() {
    // #1420: the scan ended a file at its first `#[cfg(test)]`, so everything after a helper, an import or a field of the tests was never looked at;
    // without the fix the write on the line named in each case is not reported
    let after = |text: &str| raw_writes(&[("src/import/a.rs".to_string(), text.to_string())]);
    assert_eq!(after("#[cfg(test)]\nfn helper() {}\nfn f() { std::fs::write(p, b); }\n"), ["src/import/a.rs:3: fn f() { std::fs::write(p, b); }"], "after a test helper");
    assert_eq!(after("#[cfg(test)]\nuse std::fs::File;\nfn f() { File::create(p); }\n"), ["src/import/a.rs:3: fn f() { File::create(p); }"], "after a test-only import");
    assert_eq!(after("struct S {\n    #[cfg(test)]\n    a: u8,\n    b: u8,\n}\nfn f() { std::fs::create_dir_all(d); }\n"), ["src/import/a.rs:6: fn f() { std::fs::create_dir_all(d); }"], "after a test-only field");
    assert_eq!(after("#[cfg(test)]\nthread_local! {\n    static A: u8 = 1;\n}\nfn f() { std::fs::write(p, b); }\n"), ["src/import/a.rs:5: fn f() { std::fs::write(p, b); }"], "after a test-only macro block");
    assert_eq!(after("#[cfg(test)]\nmod tests {\n    fn t() { std::fs::write(p, b); }\n}\nfn f() { std::fs::write(p, b); }\n"), ["src/import/a.rs:5: fn f() { std::fs::write(p, b); }"], "after the test module, but not inside it");
    assert!(after("#![cfg(test)]\nfn f() { std::fs::write(p, b); }\n").is_empty(), "a file of tests as a whole");
}

/// Where the files of a vault are written (SYNC-160): a folder (below `src/`) or a file. Not listed, and so not scanned: the
/// small files of the device that the other modules keep for themselves (the recent commands, the cache of the check for personal
/// data, the recovery copies) and the files of other programs' folders.
const LOCKED: &[&str] = &[
    "actions",
    "addons",
    "app",
    "app.rs",
    "board",
    "calendar",
    "chat",
    "clip",
    "contacts",
    "device_local.rs",
    "dms",
    "editor.rs",
    "extension",
    "git",
    "git.rs",
    "gitsync",
    "gitsync.rs",
    "graph",
    "graph.rs",
    "import",
    "import.rs",
    "media",
    "note_create.rs",
    "pdf",
    "personal_data/memory.rs",
    "sinks",
    "social",
    "templates",
    "trash.rs",
    "vault",
    "vault.rs",
    "vault_state.rs",
];

/// What makes, replaces, renames or removes a file.
const WRITES: &[&str] = &[
    "write_atomic",
    "create_new(",
    "create_new_private(",
    "replace_unchanged_with(",
    "remove_if_unchanged_in(",
    "remove_if_in(",
    "copy_new(",
    "copy_new_plain(",
    "copy_new_plain_from(",
    "rename_noreplace(",
    "keep_beside(",
    "save_private(",
    "fs::write(",
    "fs::rename(",
    "fs::copy(",
    "remove_file(",
    "remove_dir(",
    "remove_dir_all(",
];

/// What shows that a function runs under the vault's lock: the guard in its signature, or the lock
/// taken or checked in its body.
const HOLDS: &[&str] = &["for_vault(", "try_hold", "hold_sync_tree", ".hold()", "hold_in_steps(", "hold_for(", "tree.covers(", "held.covers(", "self.tree()", "io.tree()"];

/// `(file, function, reason)`: functions that write without showing the lock. The reason says why
/// that is right: the target is not in a vault, or only a caller that shows the lock reaches it.
const UNLOCKED: &[(&str, &str, &str)] = &[
    ("src/app/move_frame.rs", "remove_safety_copy", "removes a safety copy and its empty folders in the recovery folder, which is in no vault (DATA-042)"),
    ("src/app/diagram_tab/recover.rs", "mark_done", "the target is in the recovery folder, which is in no vault"),
    ("src/app/diagram_tab/written.rs", "record", "the target is in the data folder of the app, which is in no vault"),
    ("src/app/addons_move.rs", "addons_folder_move", "removes the journal of the move from the data folder of the computer, never from a vault (VAULT-075)"),
    ("src/vault/move_journal.rs", "write_record", "writes the journal of a move into the data folder of the computer, never into a vault (VAULT-075)"),
    ("src/extension/sink/run.rs", "push", "only the folders of the run, in the data folder of the computer; what goes into the vault is written under `files_of`"),
    ("src/extension/launch.rs", "retire_old_places", "moves and removes the core's own files in the data folder of the computer, never a vault"),
    ("src/git/exclude.rs", "add_line", "writes `info/exclude` in the git folder, not a file of the working tree; written only while it is unchanged"),
    ("src/git/staged.rs", "drop", "removes the temporary index in the git folder, not a file of the working tree"),
    ("src/addons/layout_note/files.rs", "keep", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/addons/layout_note/files.rs", "put_picked", "only reached from functions that hold the guard: `files::place`"),
    ("src/addons/migrate.rs", "remove_empty_folders", "only reached from functions that hold the guard: `migrate::run`"),
    ("src/addons/migrate.rs", "remove_empty_parents", "only reached from functions that hold the guard: `migrate::run`"),
    ("src/addons/migrate/journal.rs", "finish", "only reached from functions that hold the guard: `migrate::run`"),
    ("src/addons/migrate/journal.rs", "open", "only reached from functions that hold the guard: `migrate::run`"),
    ("src/addons/migrate/open_links.rs", "write", "only reached from functions that hold the guard: `migrate::run`"),
    ("src/addons/migrate/retry.rs", "write", "only reached from functions that hold the guard: `migrate::run`"),
    ("src/addons/migrate_zammad.rs", "move_data_files", "the target is in no vault: Shale's data folder"),
    ("src/app.rs", "build_with", "the target is in no vault: the demo vault of a screenshot run, made in a temporary folder before a window opens it"),
    ("src/app.rs", "seed_start_screen", "the target is in no vault: the demo vault of a screenshot run, made in a temporary folder before a window opens it"),
    ("src/app.rs", "start_vault_path", "the target is in no vault: the demo vault of a screenshot run, made in a temporary folder before a window opens it"),
    ("src/app/chat_archive.rs", "save_media", "only reached from functions that hold the guard: the archive writer, whose `tree` is the guard it was made with"),
    ("src/app/clip_dialog.rs", "clip_dialog_done", "the target is in no vault: a spool of Shale's data folder (the taken clips)"),
    ("src/app/clip_dialog.rs", "clip_dialog_tick", "the target is in no vault: a spool of Shale's data folder (the taken clips)"),
    ("src/app/clip_import.rs", "clip_apply_request", "the target is in no vault: a spool of Shale's data folder (the taken clips)"),
    ("src/app/events.rs", "start_input_log", "the target is in no vault: the log file the person named on the command line"),
    ("src/app/group_seen.rs", "groups_save_record", "not a file of the notes: the record of this computer (`groups-seen.json` in `local_dir`), never committed"),
    ("src/app/screenshot.rs", "save_png", "the target is in no vault: the screenshot file the person named"),
    ("src/app/screenshot.rs", "write_report", "the target is in no vault: the screenshot file the person named"),
    ("src/calendar/store.rs", "keep_copy", "the target is in no vault: Shale's data folder (`.calendar-trash`)"),
    ("src/chat/archive/purge.rs", "remove_file", "only reached from functions that hold the guard: the purge of a chat archive"),
    ("src/chat/archive/questions.rs", "write", "the target is in no vault: Shale's data folder"),
    ("src/chat/undelivered.rs", "clear_all", "the target is in no vault: Shale's data folder"),
    ("src/chat/undelivered.rs", "write", "the target is in no vault: Shale's data folder"),
    ("src/clip/import.rs", "quarantine", "the target is in no vault: a spool of Shale's data folder"),
    ("src/clip/manifest.rs", "install", "the target is in no vault: the browsers' folders for native messaging"),
    ("src/clip/manifest.rs", "remove", "the target is in no vault: the browsers' folders for native messaging"),
    ("src/clip/spool.rs", "receive", "the target is in no vault: a spool of Shale's data folder"),
    ("src/device_local.rs", "remove_conflicts", "only reached from functions that hold the guard: `sweep`"),
    ("src/dms/origin.rs", "read_record", "only reached from functions that hold the guard: `record`"),
    ("src/dms/seam.rs", "discard", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/dms/transfer.rs", "download", "the target is in no vault: a spool of Shale's data folder"),
    ("src/dms/upload.rs", "drop", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/dms/upload.rs", "upload_bytes", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/extension/app/runs.rs", "drop", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/extension/app/services.rs", "new", "the target is in no vault: Shale's data folder"),
    ("src/extension/app/wired.rs", "submit", "the target is in no vault: a spool of Shale's data folder"),
    ("src/extension/chat/accounts_file.rs", "moved_in_file", "the target is in no vault: Shale's data folder"),
    ("src/extension/chat/migrate.rs", "move_account", "the target is in no vault: Shale's data folder"),
    ("src/extension/chat/migrate.rs", "run_with", "the target is in no vault: Shale's data folder"),
    ("src/extension/chat/migrate.rs", "write_list", "the target is in no vault: Shale's data folder"),
    ("src/extension/diagram/files.rs", "drop", "the target is in no vault: a temporary folder of Shale's own (the run folder of a diagram helper)"),
    ("src/extension/diagram/worker/index.rs", "put_copies", "the target is in no vault: the copies that a diagram helper reads, in the run folder"),
    ("src/extension/diagram/files.rs", "put_session", "the target is in no vault: the copy that a diagram helper reads, in the run folder"),
    ("src/extension/diagram/files.rs", "sweep", "the target is in no vault: run folders that ended processes left in the data folder"),
    ("src/extension/lists/kept.rs", "forget", "the kept state of an account's shared lists, in the data folder of the computer (EXT-567)"),
    ("src/extension/diagram/index_cache.rs", "flush", "the cache file of the diagram texts, in the data folder of the computer"),
    ("src/extension/diagram/files.rs", "drop_session", "the target is in no vault: a temporary folder of Shale's own (the run folder of a diagram helper)"),
    ("src/extension/engine/folder.rs", "clear", "the target is in no vault: a temporary folder of Shale's own (the job folder of an engine)"),
    ("src/extension/engine/folder.rs", "drop", "the target is in no vault: a temporary folder of Shale's own (the job folder of an engine)"),
    ("src/extension/engine/folder.rs", "put_file", "the target is in no vault: a temporary folder of Shale's own (the job folder of an engine)"),
    ("src/extension/engine/templates.rs", "check_set", "the target is in no vault: Shale's data folder (a template set)"),
    ("src/extension/package/file.rs", "delete", "the target is in no vault: Shale's data folder (add-on packages)"),
    ("src/extension/package/file.rs", "verify_and_unpack", "the target is in no vault: Shale's data folder (add-on packages)"),
    ("src/extension/package/store/install.rs", "clean", "the target is in no vault: Shale's data folder (the add-on store)"),
    ("src/extension/package/store/install.rs", "commit", "the target is in no vault: Shale's data folder (the add-on store)"),
    ("src/extension/package/store/install.rs", "discard", "the target is in no vault: Shale's data folder (the add-on store)"),
    ("src/extension/package/store/install.rs", "place", "the target is in no vault: Shale's data folder (the add-on store)"),
    ("src/extension/package/store/install.rs", "remove_other_versions", "the target is in no vault: Shale's data folder (the add-on store)"),
    ("src/extension/package/store/install.rs", "stage_checked", "the target is in no vault: Shale's data folder (the add-on store)"),
    ("src/extension/services/device_state.rs", "drop_mark", "the target is in no vault: Shale's data folder"),
    ("src/extension/services/device_state.rs", "note", "the target is in no vault: Shale's data folder"),
    ("src/extension/services/device_state.rs", "remove_old", "the target is in no vault: the old files of an add-on in Shale's data folder"),
    ("src/extension/services/device_state.rs", "remove_files", "the target is in no vault: Shale's data folder"),
    ("src/extension/services/device_state.rs", "set_aside", "the target is in no vault: Shale's data folder"),
    ("src/extension/services/device_state.rs", "store", "the target is in no vault: Shale's data folder"),
    ("src/extension/services/device_state_takeover.rs", "take_over", "the target is in no vault: Shale's data folder"),
    ("src/extension/services/index.rs", "forget_in_file", "the target is in no vault: Shale's data folder"),
    ("src/extension/services/ledger.rs", "rewrite", "the target is in no vault: Shale's data folder"),
    ("src/extension/services/spool.rs", "clean", "the target is in no vault: a spool of Shale's data folder"),
    ("src/extension/services/spool.rs", "put", "the target is in no vault: a spool of Shale's data folder"),
    ("src/extension/services/spool.rs", "put_aside", "the target is in no vault: a spool or an old cache of Shale's data folder"),
    ("src/extension/services/spool.rs", "remove", "the target is in no vault: a spool of Shale's data folder"),
    ("src/extension/services/spool.rs", "remove_on_thread", "the target is in no vault: a spool or an old cache of Shale's data folder"),
    ("src/extension/services/spool.rs", "take", "the target is in no vault: a spool of Shale's data folder"),
    ("src/extension/sink/review.rs", "review", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/git.rs", "hooks_blocker", "the target is in no vault: Shale's data folder"),
    ("src/git/askpass_channel.rs", "drop", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/git/history.rs", "ensure", "the target is in no vault: Shale's own files in the git folder, which no sync of the files carries"),
    ("src/git/history/thin.rs", "write_stamp", "the target is in no vault: Shale's own files in the git folder, which no sync of the files carries"),
    ("src/git/ignore.rs", "ignored_by", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/git/incoming.rs", "place_copy_except", "only reached from functions that hold the guard: the merge of the sync and the joining of a history"),
    ("src/git/incoming.rs", "restore_kept", "only reached from functions that hold the guard: the merge of the sync and the joining of a history"),
    ("src/git/incoming.rs", "shelve_in", "only reached from functions that hold the guard: the merge of the sync and the joining of a history"),
    ("src/git/install.rs", "build", "the target is in no vault: the git Shale installs for itself"),
    ("src/git/install.rs", "put_in_place", "the target is in no vault: the git Shale installs for itself"),
    ("src/git/install.rs", "remove", "the target is in no vault: the git Shale installs for itself"),
    ("src/git/install.rs", "unpack", "the target is in no vault: the git Shale installs for itself"),
    ("src/git/interrupted.rs", "end", "the target is in no vault: Shale's own files in the git folder, which no sync of the files carries"),
    ("src/git/interrupted.rs", "write", "the target is in no vault: Shale's own files in the git folder, which no sync of the files carries"),
    ("src/git/login/store.rs", "drop", "removes the lock file beside the person's git credential file, which is in no vault (SEC-122)"),
    ("src/git/login/store.rs", "take", "makes the lock file beside the person's git credential file, which is in no vault (SEC-122)"),
    ("src/git/lfs/transfer.rs", "drop", "the target is in no vault: a temporary file of the LFS folder of the git folder"),
    ("src/git/transfer/folder.rs", "drop", "removes the private folder of a transfer, which is in no vault (SEC-121)"),
    ("src/git/transfer/folder.rs", "sweep", "removes private folders of transfers that were left behind, which are in no vault (SEC-121)"),
    ("src/git/transfer/keep.rs", "drop", "removes only a `.keep` marker of Shale's own in the object folder of git, never a note, a position or an object; git locks what it does there itself (SYNC-251)"),
    ("src/git/transfer/keep.rs", "sweep", "removes only an old `.keep` marker with Shale's own text in the object folder of git, never a note, a position or an object (SYNC-251)"),
    ("src/git/known.rs", "record", "the target is in no vault: Shale's data folder"),
    ("src/git/drives.rs", "write", "the target is in no vault: Shale's data folder"),
    ("src/git/own_server.rs", "write", "the target is in no vault: Shale's data folder"),
    ("src/git/purge.rs", "read_queue_to_write", "the target is in no vault: Shale's data folder or the git folder (the queue of a chat purge)"),
    ("src/git/purge.rs", "recover_synced", "only reached from functions that hold the guard: the cycle of the sync"),
    ("src/git/purge.rs", "synced", "only reached from functions that hold the guard: the cycle of the sync"),
    ("src/git/purge.rs", "write_json", "the target is in no vault: Shale's data folder or the git folder (the queue of a chat purge)"),
    ("src/git/purge.rs", "write_queue", "the target is in no vault: Shale's data folder or the git folder (the queue of a chat purge)"),
    ("src/git/purge/build.rs", "build", "the target is in no vault: Shale's own files in the git folder, which no sync of the files carries"),
    ("src/git/purge/earlier_state.rs", "write", "the target is in no vault: Shale's data folder"),
    ("src/git/purge/open.rs", "write", "the target is in no vault: Shale's data folder"),
    ("src/git/purge/recovery.rs", "remove_note", "the target is in no vault: Shale's own files in the git folder, which no sync of the files carries"),
    ("src/git/purge/recovery.rs", "write_recovery", "the target is in no vault: Shale's own files in the git folder, which no sync of the files carries"),
    ("src/git/purge/report.rs", "dismiss", "the target is in no vault: Shale's data folder"),
    ("src/git/purge/report.rs", "read_to_write", "the target is in no vault: Shale's data folder"),
    ("src/git/purge/report.rs", "write", "the target is in no vault: Shale's data folder"),
    ("src/git/same_name.rs", "move_aside", "only reached from functions that hold the guard: the cycle of the sync"),
    ("src/git/same_name.rs", "probe", "only reached from functions that hold the guard: the cycle of the sync"),
    ("src/git/same_name.rs", "remove_after_move", "only reached from functions that hold the guard: the cycle of the sync"),
    ("src/git/taken_in.rs", "moved_on", "the target is in no vault: Shale's own files in the git folder, which no sync of the files carries"),
    ("src/git/taken_in.rs", "write", "the target is in no vault: Shale's own files in the git folder, which no sync of the files carries"),
    ("src/gitsync/conflict_file.rs", "create_again", "only reached from functions that hold the guard: the cycle of the sync"),
    ("src/gitsync/conflict_file.rs", "keep_copy", "only reached from functions that hold the guard: the cycle of the sync"),
    ("src/gitsync/movein.rs", "copy_check_and_place", "only reached from functions that hold the guard: `move_in`"),
    ("src/gitsync/movein.rs", "remove_dir", "only reached from functions that hold the guard: `move_in`"),
    ("src/gitsync/moveout.rs", "copy_and_check", "only reached from functions that hold the guard: `move_out`; the target is Shale's history folder"),
    ("src/gitsync/moveout.rs", "copy_dir", "only reached from functions that hold the guard: `move_out`; the target is Shale's history folder"),
    ("src/graph/views.rs", "forget", "only reached from functions that hold the guard: `GraphViews::forget`"),
    ("src/graph/views.rs", "keep_copy", "only reached from functions that hold the guard: the save of the views"),
    ("src/import/docx.rs", "copy_folder", "only reached from functions that hold the guard: `Prepared::commit`"),
    ("src/import/docx.rs", "place_folder", "only reached from functions that hold the guard: `Prepared::commit`"),
    ("src/import/docx.rs", "prepare", "the target is in no vault: a temporary folder of Shale's own (the conversion runs outside the vault; an empty month folder of a failed commit goes under its guard)"),
    ("src/import/docx.rs", "remove_empty_above", "the target is in no vault: a temporary folder of Shale's own (the conversion runs outside the vault; an empty month folder of a failed commit goes under its guard)"),
    ("src/import/docx.rs", "remove_temp", "the target is in no vault: a temporary folder of Shale's own (the conversion runs outside the vault; an empty month folder of a failed commit goes under its guard)"),
    ("src/import/docx_look.rs", "analyse", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/import/docx_look.rs", "write_zip", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/import/tagwords.rs", "save", "only reached from functions that hold the guard: `TagLearner::keep`"),
    ("src/media/dedup/index.rs", "write_cache", "the cache of the duplicate check, which is rebuilt when it is lost and no sync carries; a writer flushes it after its own writes"),
    ("src/media/take_back.rs", "take_back", "only reached from functions that hold the guard: `import::docx::import_item`, and the importers' `write`, whose caller holds the exclusive lock of the vault"),
    ("src/pdf/tex/compile.rs", "keep_failed_log", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/pdf/tex/import.rs", "clean_up", "the target is in no vault: Shale's data folder (the template sets)"),
    ("src/pdf/tex/import.rs", "write", "the target is in no vault: Shale's data folder (the template sets)"),
    ("src/pdf/tex/install.rs", "install", "the target is in no vault: Shale's data folder (the TeX Shale installs)"),
    ("src/pdf/tex/install.rs", "install_into", "the target is in no vault: Shale's data folder (the TeX Shale installs)"),
    ("src/pdf/tex/install.rs", "remove", "the target is in no vault: Shale's data folder (the TeX Shale installs)"),
    ("src/pdf/tex/sets.rs", "save_settings", "the target is in no vault: Shale's data folder"),
    ("src/pdf/typst/packages.rs", "get", "the target is in no vault: Shale's data folder (the package cache)"),
    ("src/pdf/typst/packages.rs", "unpack", "the target is in no vault: Shale's data folder (the package cache)"),
    ("src/sinks/confirmed.rs", "save", "the target is in no vault: Shale's data folder"),
    ("src/sinks/spool.rs", "finish", "the target is in no vault: a spool of Shale's data folder"),
    ("src/sinks/spool.rs", "open", "the target is in no vault: a spool of Shale's data folder"),
    ("src/sinks/writeback.rs", "set_status_aside", "only reached from functions that hold the guard: `writeback::write`"),
    ("src/social/actions.rs", "copy_of", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/social/actions.rs", "drop", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/social/actions.rs", "new", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/social/clips.rs", "fetch", "the target is in no vault: Shale's data folder (cache)"),
    ("src/social/compose.rs", "attach_pasted", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/social/compose.rs", "forget_pasted", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/social/compose.rs", "remove_picture", "the target is in no vault: a temporary folder of Shale's own"),
    ("src/social/draft_keep.rs", "copy_pasted", "the target is in no vault: Shale's data folder (the kept post)"),
    ("src/social/draft_keep.rs", "prune_media", "the target is in no vault: Shale's data folder (the kept post)"),
    ("src/social/draft_keep.rs", "release_newer", "the target is in no vault: Shale's data folder (the kept post)"),
    ("src/social/draft_keep.rs", "remove", "the target is in no vault: Shale's data folder (the kept post)"),
    ("src/social/draft_keep.rs", "store", "the target is in no vault: Shale's data folder (the kept post)"),
    ("src/social/post_index.rs", "open", "the target is in no vault: Shale's data folder"),
    ("src/trash.rs", "stored_state", "only reached from functions that hold the guard: `change_manifest`"),
    ("src/vault.rs", "keep_as_conflict", "only reached from functions that hold the guard: `settle_hidden`"),
    ("src/vault.rs", "settle_taken", "only reached from functions that hold the guard: `settle_hidden`"),
    ("src/vault.rs", "settle_trash_copy", "only reached from functions that hold the guard: `Vault::trash`"),
    ("src/vault_state.rs", "keep_copy", "the copy of the vault settings is made by their save, which holds the guard; other callers keep copies of Shale's own files"),
    ("src/vault_state.rs", "set_aside_outside", "only for a file outside every `.shale` folder: settings and lists of the computer"),
    ("src/vault_state.rs", "rescue_settings", "the target is in no vault: Shale's data folder (the rescue folder)"),
    ("src/vault_state.rs", "save_as", "writes Shale's own files; a vault's settings are written by their save with the guard, or by `examples::create` under the lock"),
    ("src/vault_state.rs", "set_aside_rescue", "the target is in no vault: Shale's data folder (the rescue folder)"),
    ("src/gitsync/trail/keep.rs", "into_keyring", "the target is in no vault: the folder of the key on this device"),
    ("src/gitsync/trail/keep.rs", "remove", "the target is in no vault: the folder of the key on this device"),
    ("src/gitsync/trail/keep.rs", "save", "the target is in no vault: the folder of the key on this device"),
    ("src/gitsync/trail/store.rs", "save", "the target is in no vault: the state of this device"),
];

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// `(name, start, end of the signature, end of the body)` of every function with a body. `text` has
/// no braces in comments or strings.
fn functions(text: &str) -> Vec<(String, usize, usize, usize)> {
    let b = text.as_bytes();
    let mut found = Vec::new();
    for (start, _) in text.match_indices("fn ") {
        if start > 0 && is_ident(b[start - 1]) {
            continue;
        }
        let name: String = text[start + 3..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let (mut depth, mut at) = (0i32, start);
        while at < b.len() && !(depth == 0 && matches!(b[at], b'{' | b';')) {
            depth += match b[at] {
                b'(' | b'[' => 1,
                b')' | b']' => -1,
                _ => 0,
            };
            at += 1;
        }
        if name.is_empty() || at >= b.len() || b[at] == b';' {
            continue;
        }
        let (mut braces, mut end) = (0i32, at);
        while end < b.len() {
            braces += match b[end] {
                b'{' => 1,
                b'}' => -1,
                _ => 0,
            };
            end += 1;
            if braces == 0 {
                break;
            }
        }
        found.push((name, start, at, end));
    }
    found
}

/// `(file, function)` of every function that writes and shows no lock.
fn unlocked_writes(files: &[(String, String)]) -> Vec<(String, String)> {
    let mut bad = std::collections::BTreeSet::new();
    for (rel, text) in files {
        let inside = LOCKED.iter().any(|m| rel == &format!("src/{m}") || rel.starts_with(&format!("src/{m}/")));
        if !inside || is_test_file(rel) || rel.contains("_tests/") || rel.ends_with("/testdata.rs") {
            continue;
        }
        let code: String = cut::cut_tests(text, true).lines().map(|l| if l.trim_start().starts_with("//") { "" } else { l }).collect::<Vec<_>>().join("\n");
        let all = functions(&code);
        for call in WRITES {
            for (at, _) in code.match_indices(call) {
                // the definition of a function with such a name is no call
                if code[..at].ends_with("fn ") {
                    continue;
                }
                let around: Vec<_> = all.iter().filter(|(_, start, _, end)| *start <= at && at < *end).collect();
                let holds = around.iter().any(|(_, start, body, end)| ["TreeGuard", "ExportPlace"].iter().any(|g| code[*start..*body].contains(g)) || HOLDS.iter().any(|h| code[*body..*end].contains(h)));
                if let Some((name, ..)) = around.iter().max_by_key(|(_, start, ..)| *start).filter(|_| !holds) {
                    bad.insert((rel.clone(), name.clone()));
                }
            }
        }
    }
    bad.into_iter().collect()
}

// spec: SYNC-160
#[test]
fn sync_160_a_function_that_writes_a_vault_file_takes_the_guard_or_the_lock() {
    let found = unlocked_writes(&read_sources());
    let listed = |f: &(String, String)| UNLOCKED.iter().any(|(file, name, _)| *file == f.0 && *name == f.1);
    let new: Vec<String> = found.iter().filter(|f| !listed(f)).map(|(f, n)| format!("{f} {n}")).collect();
    assert!(new.is_empty(), "a write inside a vault takes `&TreeGuard` (SYNC-160); a write outside every vault is listed in UNLOCKED with its reason:\n{}", new.join("\n"));
    let stale: Vec<String> = UNLOCKED.iter().filter(|(file, name, _)| !found.iter().any(|f| f.0 == *file && f.1 == *name)).map(|(file, name, _)| format!("{file} {name}")).collect();
    assert!(stale.is_empty(), "listed in UNLOCKED and no longer needed:\n{}", stale.join("\n"));
}

// spec: SYNC-160
#[test]
fn sync_160_the_scan_finds_a_write_without_the_guard_and_accepts_one_with_it() {
    let code = "fn bare(p: &Path) { crate::fsutil::write_atomic(p, b\"}\"); }\nfn held(tree: &TreeGuard, p: &Path) { create_new(p, b); }\nfn takes(p: &Path) { let g = lock.try_hold(); create_new(p, b); }\nfn outer(tree: &TreeGuard) { fn inner(p: &Path) { remove_file(p); } }\n#[cfg(test)]\nfn t() { create_new(p, b); }\n";
    let files = [("src/app/a.rs".to_string(), code.to_string()), ("src/other.rs".to_string(), code.to_string())];
    assert_eq!(unlocked_writes(&files), [("src/app/a.rs".to_string(), "bare".to_string())]);
}

/// Files that write into a vault. A folder in a vault is made with `fsutil::make_dirs_in` (or `make_dirs_for`, `make_state_dirs`), which never
/// makes the root of the vault; `create_dir_all` would make a vault that is gone again (DATA-050, #1933).
const VAULT_WRITERS: &[&str] = &[
    "src/addons/layout_note/files.rs",
    "src/addons/layout_note/write.rs",
    "src/addons/migrate.rs",
    "src/addons/migrate/open_links.rs",
    "src/addons/migrate/retry.rs",
    "src/addons/migrate_xwiki.rs",
    "src/addons/shared.rs",
    "src/app/history.rs",
    "src/app/shared_edit.rs",
    "src/app/tex_newdoc.rs",
    "src/board/file_notice.rs",
    "src/calendar/store.rs",
    "src/clip/import.rs",
    "src/device_details_vault.rs",
    "src/dms/origin.rs",
    "src/extension/sink/export.rs",
    "src/graph/views.rs",
    "src/import/addon.rs",
    "src/import/docx.rs",
    "src/import/tagwords.rs",
    "src/importers/write.rs",
    "src/media/dedup/index.rs",
    "src/media/in_folder.rs",
    "src/media/mod.rs",
    "src/note_create.rs",
    "src/palette/recent.rs",
    "src/pdf/tex/dialog.rs",
    "src/pdf/tex/sets.rs",
    "src/people/colour/auto.rs",
    "src/people/waiting/store.rs",
    "src/personal_data/clean.rs",
    "src/personal_data/memory.rs",
    "src/sinks/writeback.rs",
    "src/templates/examples.rs",
    "src/templates/source.rs",
    "src/vault.rs",
    "src/vault_state.rs",
];

/// `(file, trimmed text of the line, reason)`: the `create_dir_all` calls of the vault writers that reach no vault root.
const ALLOWED_DIRS: &[(&str, &str, &str)] = &[
    ("src/calendar/store.rs", "None => std::fs::create_dir_all(dir),", "a calendar in a folder of its own, outside every vault"),
    ("src/templates/examples.rs", "std::fs::create_dir_all(under(root, &f))?;", "`create`: the examples of a vault that was made just now"),
    ("src/vault.rs", "let made = if inside { fsutil::make_dirs_in(root, dir) } else { fs::create_dir_all(dir) };", "an export outside the vault"),
];

/// The `create_dir_all` calls of `files` (vault writers) that are not listed.
fn made_folders(files: &[(String, String)]) -> Vec<(String, String)> {
    let writers = files.iter().filter(|(rel, _)| VAULT_WRITERS.contains(&rel.as_str()));
    writers.flat_map(|(rel, text)| production_lines(text).into_iter().filter(|(_, l)| l.contains("create_dir_all(")).map(|(_, l)| (rel.clone(), l.trim().to_string()))).collect()
}

// spec: DATA-050
#[test]
fn data_050_no_vault_writer_makes_folders_that_can_make_the_vault_again() {
    // the break: `fsutil::make_dirs_in(&self.root, p)?` in `write_checked` of vault.rs put back to `std::fs::create_dir_all(p)?`
    let files = read_sources();
    for f in VAULT_WRITERS {
        assert!(files.iter().any(|(rel, _)| rel == f), "{f} is listed but does not exist");
    }
    let found = made_folders(&files);
    let listed = |f: &(String, String)| ALLOWED_DIRS.iter().any(|(file, line, _)| *file == f.0 && *line == f.1);
    let new: Vec<String> = found.iter().filter(|f| !listed(f)).map(|(f, l)| format!("{f}: {l}")).collect();
    assert!(new.is_empty(), "a folder in a vault is made with `fsutil::make_dirs_in`; another `create_dir_all` is listed with its reason:\n{}", new.join("\n"));
    let stale: Vec<&str> = ALLOWED_DIRS.iter().filter(|(file, line, _)| !found.iter().any(|f| f.0 == *file && f.1 == *line)).map(|(file, ..)| *file).collect();
    assert!(stale.is_empty(), "listed in ALLOWED_DIRS and no longer there: {stale:?}");
}
