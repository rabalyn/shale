//! Which launcher an add-on gets on this system (EXT-107, #1046): a child process in the sandbox of EXT-031 on Linux, and for the
//! first-party add-on that is linked into the build (`shale-addon-zammad`) the in-process transport on Windows and macOS until their
//! sandboxes are verified for it (temporary, #1046). The behaviour of the add-on is the same in both.

use super::Launchers;
use crate::extension::launch::{Launcher, ProcessLauncher};
use shale_source_protocol::Capabilities;
use std::io;
use std::path::{Path, PathBuf};

/// The real launchers: a child process through the sandbox (EXT-001, EXT-031), with its folder below `data_root` (EXT-022). A system that
/// cannot confine the helper makes `launch` fail with the reason (the host then refuses the add-on); it never falls back to running
/// the add-on inside Shale (EXT-107).
pub(super) struct Processes {
    pub(super) data_root: PathBuf,
}

impl Launchers for Processes {
    fn launcher(&self, id: &str, helper: PathBuf, caps: Capabilities) -> io::Result<Box<dyn Launcher>> {
        Ok(Box::new(ProcessLauncher::new(id, helper, self.data_root.clone())?.capabilities(caps)))
    }

    fn sink_launcher(&self, id: &str, helper: PathBuf, caps: Capabilities, read: Vec<PathBuf>, write: Vec<PathBuf>) -> io::Result<Box<dyn Launcher>> {
        let mut launcher = ProcessLauncher::new(id, helper, self.data_root.clone())?.capabilities(caps);
        for dir in read {
            launcher = launcher.reads(dir);
        }
        for dir in write {
            launcher = launcher.writes(dir);
        }
        Ok(Box::new(launcher))
    }

    fn importer(&self, id: &str, helper: PathBuf, caps: Capabilities, input: &Path) -> io::Result<Box<dyn Launcher>> {
        Ok(Box::new(ProcessLauncher::new(id, helper, self.data_root.clone())?.capabilities(caps).reads(input.to_path_buf())))
    }
}

/// The ids of the add-ons that this build runs inside the process instead of as a helper: none on Linux (EXT-107), the Zammad add-on
/// on Windows and macOS (temporary, #1046).
#[cfg(any(test, windows, target_os = "macos"))]
pub fn in_process_ids() -> &'static [&'static str] {
    #[cfg(any(windows, target_os = "macos"))]
    {
        &[shale_addon_zammad::ID]
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        &[]
    }
}

/// Runs the add-ons of [`in_process_ids`] on a thread of their own over the in-process transport (EXT-008), and every other add-on
/// as a helper process.
#[cfg(any(windows, target_os = "macos"))]
struct Mixed {
    processes: Processes,
}

#[cfg(any(windows, target_os = "macos"))]
impl Launchers for Mixed {
    fn launcher(&self, id: &str, helper: PathBuf, caps: Capabilities) -> io::Result<Box<dyn Launcher>> {
        if !in_process_ids().contains(&id) {
            return self.processes.launcher(id, helper, caps);
        }
        let dir = crate::extension::launch::work_dir(&self.processes.data_root, id);
        Ok(Box::new(crate::extension::launch::InProcessLauncher::new(move |mut end| {
            let _ = std::fs::create_dir_all(&dir);
            if let Err(e) = shale_addon_zammad::server::serve(&mut end, &dir) {
                tracing::warn!("the Zammad add-on ended: {e}");
            }
        })))
    }

    fn sink_launcher(&self, id: &str, helper: PathBuf, caps: Capabilities, read: Vec<PathBuf>, write: Vec<PathBuf>) -> io::Result<Box<dyn Launcher>> {
        // the sink of the XWiki add-on runs in process too until the sandboxes are verified (EXT-107, EXT-141, #1046)
        if id == shale_addon_xwiki::ID {
            return Ok(Box::new(crate::extension::launch::InProcessLauncher::new(move |mut end| {
                if let Err(e) = shale_addon_xwiki::server::serve(&mut end) {
                    tracing::warn!("the XWiki add-on ended: {e}");
                }
            })));
        }
        if in_process_ids().contains(&id) {
            return self.launcher(id, helper, caps);
        }
        self.processes.sink_launcher(id, helper, caps, read, write)
    }

    fn importer(&self, id: &str, helper: PathBuf, caps: Capabilities, input: &Path) -> io::Result<Box<dyn Launcher>> {
        // the importer of the DokuWiki add-on runs in process too until the sandboxes are verified (EXT-107, #1046)
        if id == shale_addon_dokuwiki::ID {
            return Ok(Box::new(crate::extension::launch::InProcessPipes::new(|reader, writer| {
                if let Err(e) = shale_addon_dokuwiki::server::serve(reader, writer) {
                    tracing::warn!("an importer ended: {e}");
                }
            })));
        }
        self.processes.importer(id, helper, caps, input)
    }
}

/// The launchers of this system over `data_root` (`userdirs::data_dir()`).
pub(super) fn system(data_root: PathBuf) -> Box<dyn Launchers + Send> {
    #[cfg(any(windows, target_os = "macos"))]
    {
        Box::new(Mixed { processes: Processes { data_root } })
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        Box::new(Processes { data_root })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-107
    #[test]
    fn ext_107_linux_runs_every_add_on_out_of_process_and_windows_and_macos_run_zammad_in_process() {
        if cfg!(target_os = "linux") {
            assert!(in_process_ids().is_empty(), "no fallback to in process on Linux");
        } else if cfg!(any(windows, target_os = "macos")) {
            assert_eq!(in_process_ids(), ["zammad"]);
        }
    }

    // spec: EXT-107
    #[test]
    fn ext_107_a_process_launcher_is_made_for_a_plain_id_only() {
        let p = Processes { data_root: PathBuf::from("data-root") };
        assert!(p.launcher("zammad", PathBuf::from("shale-source-zammad"), Capabilities::default()).is_ok());
        assert!(p.launcher("../zammad", PathBuf::from("x"), Capabilities::default()).is_err());
    }
}
