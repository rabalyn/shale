//! The one function that makes a new note (PAL-024, #1156): Ctrl+N, the file list's "New note", a red link, a
//! template, a board or a drawing all call it, so the naming of VAULT-010 lives in one place and the after-create hooks
//! (PAL-026) see every note. It writes the file and returns its path; it does not open the note (the caller does).
//!
//! The vault is named by its folder on disk, `root`, in every call: there is no hidden state, so a caller on any thread
//! can use it.

use crate::fsutil;
use crate::git::TreeGuard;
use crate::vault::{abs_checked_in, kind_of, new_file_path_in, new_note_path_in, FileKind};
use crate::vault_path::VaultPath;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What runs after a note is written (PAL-026): called with the vault's folder, the folder the note is in and the path of the
/// file just written, all full paths on disk. It may change the file (properties).
type Hook = Arc<dyn Fn(&TreeGuard, &Path, &Path, &Path) -> io::Result<()> + Send + Sync>;

static HOOKS: Mutex<Vec<Hook>> = Mutex::new(Vec::new());

/// Register a hook that runs after every new note (PAL-026): after the file is written and before the caller gets the
/// path. It gets the vault's folder, the folder of the note and the file, all full paths. A hook that fails is logged and
/// stops neither the creation nor the hooks after it. Every Markdown note is handed to the hooks, an empty one and one made
/// with text of its own (a template); a drawing or a board is not.
pub fn on_created(hook: impl Fn(&TreeGuard, &Path, &Path, &Path) -> io::Result<()> + Send + Sync + 'static) {
    HOOKS.lock().unwrap_or_else(|e| e.into_inner()).push(Arc::new(hook));
}

/// Make a new empty note called `name` in `folder` (a path below the vault at `root`, the root is the empty path) and return
/// its path below the root. `None` or an empty name is "Untitled"; the name is sanitised and numbered by VAULT-010; a
/// `/` in it is not a path but is replaced (PAL-021). The folder is made when it is missing; one outside the vault is
/// refused (PAL-024).
pub fn create(tree: &TreeGuard, root: &Path, folder: &Path, name: Option<&str>) -> io::Result<PathBuf> {
    let typed = name.map(str::trim).filter(|n| !n.is_empty()).unwrap_or("Untitled").replace('/', "-");
    make(tree, root, folder, &typed, None)
}

/// [`create`] for a name that may hold folders (`Sub/Name`, a red link, VAULT-018: the name's folders replace `folder`),
/// and with the `content` the file starts with (a template, a drawing's empty scene); `None` is the empty note.
pub fn create_path(tree: &TreeGuard, root: &Path, folder: &Path, typed: &str, content: Option<&str>) -> io::Result<PathBuf> {
    make(tree, root, folder, typed, content)
}

/// A new file that is no note, called `name` (which ends in `suffix`, `.drawio`) in `folder`, with the bytes `bytes`; its path below the root (EXT-515). The
/// name is made as a note's is (VAULT-010: portable, numbered when taken) and an existing file is never replaced or changed. The folder is not made: one
/// that is gone is an error. No hook runs: they are for notes.
pub fn create_file(tree: &TreeGuard, root: &Path, folder: &Path, name: &str, suffix: &str, bytes: &[u8]) -> io::Result<PathBuf> {
    tree.covers(root)?;
    let folder = VaultPath::new(folder).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("“{}”: {e}", folder.display())))?;
    let rel = new_file_path_in(root, folder.as_path(), name, suffix, fsutil::TYPED_NAME_MAX);
    let abs = abs_checked_in(root, &rel)?;
    fsutil::create_new(&abs, bytes)?;
    Ok(rel)
}

fn make(tree: &TreeGuard, root: &Path, folder: &Path, typed: &str, content: Option<&str>) -> io::Result<PathBuf> {
    tree.covers(root)?;
    let folder = VaultPath::new(folder).map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("“{}”: {e}", folder.display())))?;
    let rel = new_note_path_in(root, folder.as_path(), typed, fsutil::TYPED_NAME_MAX);
    let abs = abs_checked_in(root, &rel)?;
    if let Some(dir) = abs.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let kind = kind_of(&rel);
    // a note made from the text of another is a new note: its `created:` and `modified:` come with its first save (VAULT-045)
    let text = match content {
        // (and it never starts with a byte order mark: its properties would be put above it, #1479)
        Some(t) if kind == FileKind::Note => crate::note_props::unstamped(crate::vault::without_mark(t)),
        Some(t) => t.to_string(),
        None => String::new(),
    };
    // a note that holds a NUL is never written (#1487)
    if kind == FileKind::Note {
        crate::vault::check_note_text(&text)?;
    }
    fsutil::create_new(&abs, text.as_bytes())?;
    if kind == FileKind::Note {
        run_hooks(tree, root, abs.parent().unwrap_or(root), &abs);
    }
    Ok(rel)
}

fn run_hooks(tree: &TreeGuard, root: &Path, folder: &Path, file: &Path) {
    let hooks: Vec<Hook> = HOOKS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for hook in hooks {
        if let Err(e) = hook(tree, root, folder, file) {
            tracing::warn!("note_create: a hook failed for {}: {e}", file.display());
        }
    }
}

#[cfg(test)]
mod tests;
