//! The system's file watching for the vault (VAULT-005, NET-020, NET-021, #926): inotify, FSEvents
//! and ReadDirectoryChangesW through the `notify` crate. A watcher here only says that something
//! changed (or that events may have been lost); the scan of NET-013 finds out what.

use notify::{Event, EventKind, RecursiveMode, Watcher as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What the watcher tells the frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signal {
    /// A file or folder of the vault changed (the first path that told)
    Changed(PathBuf),
    /// Events may have been lost (the event queue overflowed): scan everything now (NET-021)
    Rescan,
    /// The watcher failed: it is of no use any more (NET-021)
    Failed(String),
}

/// Where the signals go; called on the watcher's thread.
pub type Sink = Arc<dyn Fn(Signal) + Send + Sync>;

/// A running watcher; dropping it stops the watching.
pub struct Watcher {
    _inner: notify::RecommendedWatcher,
}

/// Start watching `root` and everything below it. An error says why the system cannot (no more
/// inotify watches, a file system without events), and the vault is polled instead (NET-021).
pub fn start(root: &Path, sink: Sink) -> Result<Watcher, String> {
    let root = root.canonicalize().map_err(|e| format!("{}: {e}", root.display()))?;
    let base = root.clone();
    let mut inner = notify::recommended_watcher(move |ev: notify::Result<Event>| {
        if let Some(signal) = classify(&base, ev) {
            sink(signal);
        }
    })
    .map_err(|e| e.to_string())?;
    inner.watch(&root, RecursiveMode::Recursive).map_err(|e| e.to_string())?;
    Ok(Watcher { _inner: inner })
}

/// What an event of the system means for the vault, if anything (NET-020, NET-021).
pub fn classify(root: &Path, ev: notify::Result<Event>) -> Option<Signal> {
    let ev = match ev {
        Ok(ev) => ev,
        Err(e) => return Some(Signal::Failed(e.to_string())),
    };
    if ev.need_rescan() {
        return Some(Signal::Rescan);
    }
    // reading a file changes nothing; an event of an unknown kind may be a change
    if matches!(ev.kind, EventKind::Access(_)) {
        return None;
    }
    ev.paths.iter().find(|p| !hidden(root, p)).map(|p| Signal::Changed(p.clone()))
}

/// A path inside a hidden name of the vault (`.git`, `.shale`, `.shale-tmp-*`, `.trash`): the
/// scan lists no such name. A path that is not below `root` is not hidden, the safe side.
fn hidden(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|rel| rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')))
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::event::{AccessKind, CreateKind, Flag, ModifyKind};
    use std::sync::mpsc::{channel, Receiver};
    use std::time::{Duration, Instant};

    fn event(kind: EventKind, path: &Path) -> notify::Result<Event> {
        Ok(Event::new(kind).add_path(path.to_path_buf()))
    }

    /// Wait (at most 20 s) for a signal that `want` accepts; the other signals are passed over.
    fn wait_for(rx: &Receiver<Signal>, what: &str, want: impl Fn(&Signal) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while let Some(left) = end.checked_duration_since(Instant::now()) {
            match rx.recv_timeout(left) {
                Ok(s) if want(&s) => return,
                Ok(_) => {}
                Err(_) => break,
            }
        }
        panic!("the watcher did not report {what}");
    }

    fn touches(name: &'static str) -> impl Fn(&Signal) -> bool {
        move |s| matches!(s, Signal::Changed(p) if p.file_name().is_some_and(|f| f == name))
    }

    // spec: NET-020
    #[test]
    fn net_020_an_outside_create_modify_rename_and_delete_are_seen() {
        let d = test_dir::TestDir::new("watch-ops");
        std::fs::create_dir(d.join("sub")).unwrap();
        for f in ["modify.md", "from.md", "delete.md"] {
            std::fs::write(d.join(f), "one\n").unwrap();
        }
        let (tx, rx) = channel();
        let sink: Sink = Arc::new(move |s| {
            let _ = tx.send(s);
        });
        let _w = start(&d, sink).expect("the watcher starts on a local folder");
        std::fs::write(d.join("sub").join("create.md"), "new\n").unwrap();
        wait_for(&rx, "a created file in a subfolder", touches("create.md"));
        std::fs::write(d.join("modify.md"), "two\n").unwrap();
        wait_for(&rx, "a modified file", touches("modify.md"));
        std::fs::rename(d.join("from.md"), d.join("to.md")).unwrap();
        wait_for(&rx, "a renamed file", touches("to.md"));
        std::fs::remove_file(d.join("delete.md")).unwrap();
        wait_for(&rx, "a deleted file", touches("delete.md"));
    }

    // spec: NET-020
    #[test]
    fn net_020_hidden_names_and_reads_are_dropped() {
        let dir = test_dir::TestDir::new("watch-classify");
        let root: &Path = &dir;
        let change = EventKind::Modify(ModifyKind::Any);
        for hidden in [".git/index", ".shale/state.json", ".shale-tmp-x", "sub/.trash/a.md", ".trash/b.md"] {
            assert_eq!(classify(root, event(change, &root.join(hidden))), None, "{hidden}");
        }
        let note = root.join("sub").join("a.md");
        assert_eq!(classify(root, event(EventKind::Create(CreateKind::File), &note)), Some(Signal::Changed(note.clone())));
        assert_eq!(classify(root, event(EventKind::Access(AccessKind::Any), &note)), None, "a read is no change");
        // a vault below a hidden folder is not hidden itself, and a path the watcher names in another
        // form (a symlinked temp folder on macOS) is not dropped
        let hidden_root = Path::new(".config").join("vault");
        assert_eq!(classify(&hidden_root, event(change, &hidden_root.join("a.md"))), Some(Signal::Changed(hidden_root.join("a.md"))));
        let other = Path::new("elsewhere").join("a.md");
        assert_eq!(classify(root, event(change, &other)), Some(Signal::Changed(other)));
        // one event with a hidden path and a visible one
        let both = Event::new(change).add_path(root.join(".git").join("x")).add_path(note.clone());
        assert_eq!(classify(root, Ok(both)), Some(Signal::Changed(note)));
    }

    // spec: NET-021
    #[test]
    fn net_021_the_rescan_flag_and_errors_are_signals() {
        let root = Path::new("vault");
        let lost = Event::new(EventKind::Other).set_flag(Flag::Rescan);
        assert_eq!(classify(root, Ok(lost)), Some(Signal::Rescan), "an overflow asks for a full scan");
        let with_a_hidden_path = Event::new(EventKind::Other).set_flag(Flag::Rescan).add_path(root.join(".git"));
        assert_eq!(classify(root, Ok(with_a_hidden_path)), Some(Signal::Rescan));
        let failed = classify(root, Err(notify::Error::generic("no more watches")));
        assert_eq!(failed, Some(Signal::Failed("no more watches".into())));
        let missing = start(&root.join("does-not-exist"), Arc::new(|_| {}));
        assert!(missing.is_err(), "a folder that is not there cannot be watched");
    }
}
