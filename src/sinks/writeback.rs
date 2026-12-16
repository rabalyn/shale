//! What a sink may write back (EXT-138): two files in its output folder that the host checks and takes after every run, also a failed or
//! cancelled one. `state.json` is the sink's own mapping (kept per vault, never read by the host, given back at the next run); `status.json`
//! is the status of entries as [`crate::push_status`] reads it. Both are hostile input: a file over its limit, not valid or with a secret key
//! is dropped with a line in the result and the old one stays.

use crate::push_status::model::{self, State, Status, MAX_FILE};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The name of the state file in the output folder.
pub const STATE_NAME: &str = "state.json";
/// The name of the status file in the output folder.
pub const STATUS_NAME: &str = "status.json";
/// The largest state file taken, in bytes (EXT-138): room for the 20 000 entries of a plan (EXT-134) with their versions, hashes and attachments.
pub const MAX_STATE: u64 = 16 << 20;

/// The state of a sink, per vault, beside the vault's other settings: `.shale/sinks/<addon-id>/<id>.json` (EXT-138). It travels with the vault.
pub fn state_path(vault: &Path, addon: &str, sink: &str) -> PathBuf {
    vault.join(".shale").join("sinks").join(addon).join(format!("{sink}.json"))
}

/// Looks at the state file before a run hands it to the helper (the helper writes nothing in the vault, #1394): a file that is not there is none, a
/// file that is a JSON object is used, a file that is not is kept beside it as `<name>.broken-<date>` and said (`Ok(Some(line))`), and a file that cannot be
/// read, is over the limit or cannot be set aside is left alone and the push does not start (`Err`).
pub fn settle_state(path: &Path) -> Result<Option<String>, String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("the state of the last push, {}, cannot be read ({e}): it is left as it is and nothing was pushed", path.display())),
    };
    let unusable = |why: String| format!("the state of the last push, {}, {why}: it is left as it is and nothing was pushed", path.display());
    if !meta.is_file() || meta.len() > MAX_STATE {
        return Err(unusable("is not a plain file of a usable size".into()));
    }
    let bytes = crate::fsutil::read(path).map_err(|e| unusable(format!("cannot be read ({e})")))?;
    match serde_json::from_slice::<Value>(&bytes) {
        Ok(v) if v.is_object() => Ok(None),
        other => {
            let why = other.err().map_or_else(|| "it is not a JSON object".to_string(), |e| e.to_string());
            let kept = crate::fsutil::broken_name(path);
            crate::fsutil::rename_noreplace(path, &kept).map_err(|e| unusable(format!("is damaged ({why}) and could not be set aside ({e})")))?;
            Ok(Some(format!("the state of the last push was damaged ({why}): it is kept as {}. Pages that exist in the wiki are refused until their version is taken in", kept.display())))
        }
    }
}

/// The bytes of the state file as a run is given it (after [`settle_state`]): `None` when there is none. The run remembers them, and [`take`] replaces the file only if
/// it still holds them at the end (#1433).
pub fn given_state(path: &Path) -> Option<Vec<u8>> {
    crate::fsutil::read(path).ok()
}

/// The status of a sink, per vault, beside its state: `.shale/sinks/<addon-id>/<id>.status.json` (EXT-138).
pub fn status_path(vault: &Path, addon: &str, sink: &str) -> PathBuf {
    vault.join(".shale").join("sinks").join(addon).join(format!("{sink}.status.json"))
}

/// What was taken and the lines for the result of the run about what was not.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Taken {
    pub state: bool,
    pub status: bool,
    /// The lines that tell what was dropped, in plain words.
    pub lines: Vec<String>,
}

/// What a run is allowed to write back: where, and what its entries and secrets may be called.
pub struct Scope<'a> {
    pub vault: &'a Path,
    pub addon: &'a str,
    pub sink: &'a str,
    /// The keys of the plan: a status entry names one of them, or is an orphan (a former path).
    pub keys: &'a HashSet<String>,
    /// A push of only some notes (EXT-151): the keys it wrote. The status of the run replaces the entries of these keys in the kept status and
    /// keeps every other entry; an entry of the run that names another key is dropped.
    pub only: Option<&'a [String]>,
    /// The sink's secret fields: no key of the state is named like one.
    pub secret_fields: &'a [String],
    /// The bytes of the state file when the run was given it ([`given_state`]; `None`: there was none): the state of the run replaces the file only if it still holds
    /// these; else the version that is there (a sync brought it while the push ran) is kept beside as a conflict copy first (#1433).
    pub given: Option<&'a [u8]>,
}

/// Takes `state.json` and `status.json` of `out` into the vault's `.shale/sinks/`. A file that is not there is not an error (a dry run
/// leaves none), a link is not followed, and a file that cannot be used leaves the old one in place.
pub fn take(out: &Path, scope: &Scope) -> Taken {
    let mut taken = Taken::default();
    match read_checked(out, STATE_NAME, MAX_STATE) {
        Ok(Some(bytes)) => match check_state(&bytes, scope.secret_fields) {
            Ok(()) => match write_state(scope, &bytes) {
                Ok(line) => {
                    taken.state = true;
                    taken.lines.extend(line);
                }
                Err(e) => taken.lines.push(e),
            },
            Err(e) => taken.lines.push(format!("the state of the sink was not kept: {e}")),
        },
        Ok(None) => {}
        Err(e) => taken.lines.push(format!("the state of the sink was not kept: {e}")),
    }
    match read_checked(out, STATUS_NAME, MAX_FILE) {
        Ok(Some(bytes)) => match take_status(&bytes, scope) {
            Ok((status, mut lines)) => match model::write(&status_path(scope.vault, scope.addon, scope.sink), &status) {
                Ok(()) => {
                    taken.status = true;
                    taken.lines.append(&mut lines);
                }
                Err(e) => taken.lines.push(e),
            },
            Err(e) => taken.lines.push(format!("the status of the entries was not kept: {e}")),
        },
        Ok(None) => {}
        Err(e) => taken.lines.push(format!("the status of the entries was not kept: {e}")),
    }
    taken
}

/// The file `name` of `out` as bytes: none when it is not there, an error when it is a link, not a file or over `limit`.
fn read_checked(out: &Path, name: &str, limit: u64) -> Result<Option<Vec<u8>>, String> {
    let path = out.join(name);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(_) => return Ok(None),
    };
    if !meta.is_file() {
        return Err(format!("{name} is not a plain file"));
    }
    if meta.len() > limit {
        return Err(format!("{name} is larger than {} MB", limit >> 20));
    }
    crate::fsutil::read(&path).map(Some).map_err(|e| e.to_string())
}

/// Write the state of this run (#1433). The state file may have changed while the push ran (a sync, another program): it is replaced only if it still holds the bytes the run
/// was given ([`Scope::given`]). When it holds others, they are kept beside it as a conflict copy first (a version the run has not seen), then the state of this run, which
/// knows the pages just pushed, is written over exactly the bytes that were copied; the answer names the copy. No copy, no write, and an error that says so. A file that was
/// deleted meanwhile is written anew. When another program saves it between the look and the replace the look is made again, at most `NOTE_TRIES` times in all.
fn write_state(scope: &Scope, bytes: &[u8]) -> Result<Option<String>, String> {
    let path = state_path(scope.vault, scope.addon, scope.sink);
    let rel = path.strip_prefix(scope.vault).map_err(|_| format!("{} is not in the vault", path.display()))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{} could not be made ({e})", dir.display()))?;
    }
    let mut copies: Vec<PathBuf> = Vec::new();
    for _ in 0..crate::vault::NOTE_TRIES {
        let now = match crate::fsutil::read(&path) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("the state file {} could not be read ({e}): the state of this run was not written", path.display())),
        };
        if let Some(other) = now.as_deref().filter(|n| Some(*n) != scope.given) {
            let copy = crate::vault::write_conflict_copy(scope.vault, rel, other)
                .map_err(|e| format!("the state file {} was changed while the push ran and its other version could not be kept ({e}): the state of this run was not written", path.display()))?;
            copies.push(copy);
        }
        match crate::vault::write_file_bytes(scope.vault, rel, now.as_deref(), bytes) {
            Ok(crate::vault::BytesWrite::Written) => {
                return Ok((!copies.is_empty()).then(|| {
                    format!(
                        "the state file was changed while the push ran (by a sync?): the other version is kept as {}; the state of this run was written",
                        copies.iter().map(|c| scope.vault.join(c).display().to_string()).collect::<Vec<_>>().join(", ")
                    )
                }));
            }
            Ok(crate::vault::BytesWrite::Changed { .. }) => {}
            // deleted meanwhile: nothing of anyone's is there, the state of this run is written at the next look
            Err(e) if now.is_some() && e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{} could not be written ({e})", path.display())),
        }
    }
    Err(format!("the state file {} was changed again and again while it was written: the state of this run was not written", path.display()))
}

/// The state is a JSON object with no key, at any depth, named like a secret field of the sink (EXT-138).
pub fn check_state(bytes: &[u8], secret_fields: &[String]) -> Result<(), String> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| format!("it is not JSON ({e})"))?;
    if !value.is_object() {
        return Err("it is not a JSON object".into());
    }
    match secret_key(&value, secret_fields) {
        Some(key) => Err(format!("it has a key named like a secret field ({key})")),
        None => Ok(()),
    }
}

fn secret_key(value: &Value, secret_fields: &[String]) -> Option<String> {
    match value {
        Value::Object(map) => map.iter().find_map(|(k, v)| secret_fields.iter().any(|s| s.eq_ignore_ascii_case(k)).then(|| k.clone()).or_else(|| secret_key(v, secret_fields))),
        Value::Array(items) => items.iter().find_map(|v| secret_key(v, secret_fields)),
        _ => None,
    }
}

/// The status as the host keeps it: entries named like nothing of the plan are dropped unless they are orphans, and the lines say how many.
fn take_status(bytes: &[u8], scope: &Scope) -> Result<(Status, Vec<String>), String> {
    let (mut status, dropped) = Status::parse(bytes)?;
    let mut lines = Vec::new();
    if dropped.entries > 0 {
        lines.push(format!("{} entries of the status were dropped: no vault path, there twice or in sync without the hash that was sent", dropped.entries));
    }
    if dropped.orphans > 0 {
        lines.push(format!("{} more pages that are in the remote and have no note were not listed", dropped.orphans));
    }
    let before = status.entries.len();
    // an orphan may name a former path, but never a hidden folder or file (`.shale`, `.git`): the host shows no ghost row there
    status.entries.retain(|e| if e.state == State::Orphan { !e.entry.split('/').any(|part| part.starts_with('.')) } else { scope.keys.contains(&e.entry) });
    let outside = before - status.entries.len();
    if outside > 0 {
        lines.push(format!("{outside} entries of the status named something that is not in the plan, or a hidden path, and were dropped"));
    }
    if let Some(only) = scope.only {
        let before = status.entries.len();
        status.entries.retain(|e| only.contains(&e.entry));
        if status.entries.len() < before {
            lines.push(format!("{} entries of the status named a note that was not pushed and were dropped", before - status.entries.len()));
        }
        // the kept status stays: only the entries of the chosen keys are replaced (a status that cannot be read is as good as none)
        if let Ok(Some((mut kept, _))) = model::read(&status_path(scope.vault, scope.addon, scope.sink)) {
            kept.entries.retain(|e| !only.contains(&e.entry));
            kept.entries.append(&mut status.entries);
            status.entries = kept.entries;
        }
    }
    Ok((status, lines))
}
