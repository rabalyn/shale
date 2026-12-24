//! Which launcher an add-on gets on this system (EXT-107, #1046): a child process in the sandbox of EXT-031 on Linux and macOS (the Seatbelt
//! profile of EXT-069 and EXT-079), and for the first-party add-ons that are linked into the build the in-process transport on Windows until its
//! sandbox is verified for each of them (temporary, #1046). The behaviour of the add-on is the same in both.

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

/// The memory a helper that reads files of a format may map (as much as the media and Mermaid helpers may).
const FORMAT_HELPER_ADDRESS_SPACE: u64 = 4 << 30;

impl Processes {
    fn process(&self, id: &str, helper: PathBuf, caps: Capabilities, read: Vec<PathBuf>, write: Vec<PathBuf>) -> io::Result<ProcessLauncher> {
        let mut launcher = ProcessLauncher::new(id, helper, self.data_root.clone())?.capabilities(caps);
        for dir in read {
            launcher = launcher.reads(dir);
        }
        for dir in write {
            launcher = launcher.writes(dir);
        }
        Ok(launcher)
    }

    /// [`Processes::process`] for a helper that reads the files of a format: its memory has a limit.
    fn format_process(&self, id: &str, helper: PathBuf, caps: Capabilities, read: Vec<PathBuf>, write: Vec<PathBuf>) -> io::Result<ProcessLauncher> {
        Ok(self.process(id, helper, caps, read, write)?.address_space(FORMAT_HELPER_ADDRESS_SPACE))
    }
}

impl Launchers for Processes {
    fn launcher(&self, id: &str, helper: PathBuf, caps: Capabilities) -> io::Result<Box<dyn Launcher>> {
        // a chat helper has no network of its own: it reaches the account's servers through the connection broker (EXT-173)
        #[cfg(unix)]
        if crate::extension::chat::broker::brokered(id) {
            return Ok(Box::new(crate::extension::chat::broker::BrokeredLauncher::new(id, helper, self.data_root.clone()).storage(caps.storage)));
        }
        Ok(Box::new(ProcessLauncher::new(id, helper, self.data_root.clone())?.capabilities(caps)))
    }

    fn sink_launcher(&self, id: &str, helper: PathBuf, caps: Capabilities, read: Vec<PathBuf>, write: Vec<PathBuf>) -> io::Result<Box<dyn Launcher>> {
        Ok(Box::new(self.process(id, helper, caps, read, write)?))
    }

    fn format_launcher(&self, id: &str, helper: PathBuf, caps: Capabilities, read: Vec<PathBuf>, write: Vec<PathBuf>) -> io::Result<Box<dyn Launcher>> {
        Ok(Box::new(self.format_process(id, helper, caps, read, write)?))
    }

    fn importer(&self, id: &str, helper: PathBuf, caps: Capabilities, input: &Path, output: &Path) -> io::Result<Box<dyn Launcher>> {
        Ok(Box::new(ProcessLauncher::new(id, helper, self.data_root.clone())?.capabilities(caps).reads(input.to_path_buf()).writes(output.to_path_buf())))
    }
}

/// The ids of the add-ons that this build runs inside the process instead of as a helper: none on Linux and macOS (EXT-107), the Zammad, CalDAV and Matrix
/// add-ons on Windows (temporary, #1046; the Matrix one is the owner's decision of 2026-12-12, EXT-178). The XWiki sink, the DokuWiki importer, the Typst and LaTeX engines and the draw.io diagram helper run in process there too, each by its own launcher below.
#[cfg(any(test, windows))]
pub fn in_process_ids() -> &'static [&'static str] {
    #[cfg(windows)]
    {
        &[shale_addon_zammad::ID, shale_addon_caldav::ID, shale_addon_matrix::ID]
    }
    #[cfg(not(windows))]
    {
        &[]
    }
}

/// Runs the add-ons of [`in_process_ids`] on a thread of their own over the in-process transport (EXT-008), and every other add-on
/// as a helper process (Windows only, #1046).
#[cfg(windows)]
struct Mixed {
    processes: Processes,
}

#[cfg(windows)]
impl Launchers for Mixed {
    fn launcher(&self, id: &str, helper: PathBuf, caps: Capabilities) -> io::Result<Box<dyn Launcher>> {
        if !in_process_ids().contains(&id) {
            return self.processes.launcher(id, helper, caps);
        }
        let dir = crate::extension::launch::work_dir(&self.processes.data_root, id);
        // the Matrix add-on serves the protocol on in-process pipes like its helper does on stdio, in its own folder, with the program's checked resolver for the
        // direct route (EXT-178): its keyring is the host's `account/session` and `account/open`, so no keyring is linked to it
        if id == shale_addon_matrix::ID {
            crate::extension::chat::hosts::hosts_for(id).set_in_process();
            let exchange = crate::extension::launch::exchange_dir(&self.processes.data_root, id);
            return Ok(Box::new(crate::extension::launch::InProcessPipes::new(move |reader, writer| {
                let _ = std::fs::create_dir_all(&dir);
                let resolver = std::sync::Arc::new(crate::extension::chat::inproc::CheckedResolver::default());
                for side in [crate::extension::services::spool::IN, crate::extension::services::spool::OUT] {
                    let _ = std::fs::create_dir_all(exchange.join(side));
                }
                if let Err(e) = shale_addon_matrix::server::serve_with(reader, Box::new(writer), dir.clone(), Some(exchange.clone()), shale_addon_matrix::net::Route::Direct, resolver) {
                    tracing::warn!("the Matrix add-on ended: {e}");
                }
            })));
        }
        if id == shale_addon_caldav::ID {
            return Ok(Box::new(crate::extension::launch::InProcessLauncher::new(move |mut end| {
                if let Err(e) = shale_addon_caldav::server::serve(&mut end) {
                    tracing::warn!("the CalDAV add-on ended: {e}");
                }
            })));
        }
        Ok(Box::new(crate::extension::launch::InProcessLauncher::new(move |mut end| {
            if let Err(e) = shale_addon_zammad::server::serve(&mut end) {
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
        // the engine of the Typst add-on runs in process too until the sandboxes are verified (EXT-224, ADR-0073 decision 8, #1046): a run of an engine is started
        // like a sink's, with the folders it may read and write, and the in-process engine reads them from the request it gets
        // the engine of the LaTeX add-on runs in process there as well, and its TeX programs are started by the host's confined starter (EXT-279, EXT-271, owner 2026-12-13,
        // "keep the sandbox"): a plain start by the add-on would run `lualatex` outside every sandbox, which the host's own export does not
        if id == shale_addon_latex::ID {
            return Ok(Box::new(crate::extension::launch::InProcessPipes::new(|reader, writer| {
                let starter: shale_addon_latex::server::Starter =
                    std::sync::Arc::new(|latex: &shale_source_protocol::LatexOptions| Box::new(crate::extension::engine::programs::ConfinedPrograms::new(latex)) as Box<dyn shale_source_protocol::Programs>);
                if let Err(e) = shale_addon_latex::server::serve_with(reader, writer, starter) {
                    tracing::warn!("the LaTeX add-on ended: {e}");
                }
            })));
        }
        if id == shale_addon_typst::ID {
            return Ok(Box::new(crate::extension::launch::InProcessPipes::new(|reader, writer| {
                if let Err(e) = shale_addon_typst::server::serve(reader, writer) {
                    tracing::warn!("the Typst add-on ended: {e}");
                }
            })));
        }
        // the diagram helper of the draw.io add-on runs in process there as well (EXT-359, DIO-096, #1046): it reads one file of its input folder and writes new files into its
        // output folder, which it is given in each `diagram/open`
        if id == shale_addon_drawio::server::ID {
            return Ok(Box::new(crate::extension::launch::InProcessPipes::new(|reader, writer| {
                if let Err(e) = shale_addon_drawio::server::serve(reader, writer) {
                    tracing::warn!("the draw.io add-on ended: {e}");
                }
            })));
        }
        if in_process_ids().contains(&id) {
            return self.launcher(id, helper, caps);
        }
        self.processes.sink_launcher(id, helper, caps, read, write)
    }

    fn importer(&self, id: &str, helper: PathBuf, caps: Capabilities, input: &Path, output: &Path) -> io::Result<Box<dyn Launcher>> {
        // the importer of the DokuWiki add-on runs in process too until the sandboxes are verified (EXT-107, #1046)
        if id == shale_addon_dokuwiki::ID {
            return Ok(Box::new(crate::extension::launch::InProcessPipes::new(|reader, writer| {
                if let Err(e) = shale_addon_dokuwiki::server::serve(reader, writer) {
                    tracing::warn!("an importer ended: {e}");
                }
            })));
        }
        self.processes.importer(id, helper, caps, input, output)
    }
}

/// The launchers of this system over `data_root` (`userdirs::data_dir()`).
pub(super) fn system(data_root: PathBuf) -> Box<dyn Launchers + Send> {
    #[cfg(windows)]
    {
        Box::new(Mixed { processes: Processes { data_root } })
    }
    #[cfg(not(windows))]
    {
        Box::new(Processes { data_root })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-107, EXT-197, EXT-178
    #[test]
    fn ext_107_linux_and_macos_run_every_add_on_out_of_process_and_windows_runs_zammad_caldav_and_matrix_in_process() {
        if cfg!(windows) {
            assert_eq!(in_process_ids(), ["zammad", "caldav", "matrix"]);
        } else {
            assert!(in_process_ids().is_empty(), "no fallback to in process on Linux and macOS");
        }
    }

    // spec: EXT-224
    #[test]
    fn ext_224_the_engine_of_the_typst_add_on_runs_in_process_on_windows_and_as_its_own_program_on_linux_and_macos() {
        let dir = test_dir::TestDir::new("launchers-engine");
        let launchers = system(dir.to_path_buf());
        let mut launcher = launchers.sink_launcher(shale_addon_typst::ID, PathBuf::from("no-such-helper"), Capabilities::default(), Vec::new(), Vec::new()).expect("a launcher is made");
        let launched = launcher.launch();
        if cfg!(windows) {
            let link = launched.unwrap_or_else(|e| panic!("in process no program is needed: {e}"));
            assert!(link.process.is_none(), "the add-on runs on a thread of this process");
        } else {
            // a program of its own, in the sandbox: the helper that is not there is not started, and nothing falls back to running the compiler in Shale (EXT-107)
            assert!(launched.is_err());
        }
    }

    // spec: EXT-279
    #[test]
    fn ext_279_the_engine_of_the_latex_add_on_runs_in_process_on_windows_and_as_its_own_program_on_linux_and_macos() {
        let dir = test_dir::TestDir::new("launchers-latex-engine");
        let launchers = system(dir.to_path_buf());
        let mut launcher = launchers.sink_launcher(shale_addon_latex::ID, PathBuf::from("no-such-helper"), Capabilities::default(), Vec::new(), Vec::new()).expect("a launcher is made");
        let launched = launcher.launch();
        if cfg!(windows) {
            let link = launched.unwrap_or_else(|e| panic!("in process no program is needed: {e}"));
            assert!(link.process.is_none(), "the add-on runs on a thread of this process");
        } else {
            // a program of its own, in the sandbox: nothing falls back to running LuaLaTeX in Shale's process (EXT-107)
            assert!(launched.is_err());
        }
    }

    // spec: DIO-096
    #[test]
    fn dio_096_the_diagram_helper_of_the_drawio_add_on_runs_in_process_on_windows_and_as_its_own_program_on_linux_and_macos() {
        let dir = test_dir::TestDir::new("launchers-diagram");
        let launchers = system(dir.to_path_buf());
        // (the id is the add-on's: on Linux and macOS `shale` links none of its code, so the test names it as the host does, by its id)
        let mut launcher = launchers.sink_launcher("drawio", PathBuf::from("no-such-helper"), Capabilities::default(), Vec::new(), Vec::new()).expect("a launcher is made");
        let launched = launcher.launch();
        if cfg!(windows) {
            let link = launched.unwrap_or_else(|e| panic!("in process no program is needed: {e}"));
            assert!(link.process.is_none(), "the add-on runs on a thread of this process");
        } else {
            // a program of its own, in the sandbox: nothing falls back to running the draw.io reader in Shale's process (EXT-107)
            assert!(launched.is_err());
        }
    }

    // spec: EXT-107, EXT-143
    #[test]
    fn ext_107_the_importer_of_the_dokuwiki_add_on_runs_in_process_on_windows_and_as_its_own_program_on_linux_and_macos() {
        let dir = test_dir::TestDir::new("launchers-importer");
        let launchers = system(dir.to_path_buf());
        let mut launcher = launchers.importer(shale_addon_dokuwiki::ID, PathBuf::from("no-such-helper"), Capabilities::default(), &dir.join("input"), &dir.join("output")).expect("a launcher is made");
        let launched = launcher.launch();
        if cfg!(windows) {
            assert!(launched.is_ok_and(|link| link.process.is_none()), "the importer runs on a thread of this process");
        } else {
            assert!(launched.is_err(), "a program of its own: the helper that is not there is not started");
        }
    }

    // spec: EXT-107
    #[test]
    fn ext_107_a_process_launcher_is_made_for_a_plain_id_only() {
        let p = Processes { data_root: PathBuf::from("data-root") };
        assert!(p.launcher("zammad", PathBuf::from("shale-source-zammad"), Capabilities::default()).is_ok());
        assert!(p.launcher("../zammad", PathBuf::from("x"), Capabilities::default()).is_err());
    }

    // spec: EXT-031, EXT-360
    #[test]
    fn ext_360_a_helper_that_reads_a_file_format_has_a_limit_on_its_memory_and_another_has_none() {
        let dir = test_dir::TestDir::new("format-helper");
        let processes = Processes { data_root: dir.to_path_buf() };
        let exe = std::env::current_exe().unwrap();
        let made = |format: bool| {
            let (caps, id) = (Capabilities::default(), "a");
            let launcher = if format { processes.format_process(id, exe.clone(), caps, Vec::new(), Vec::new()) } else { processes.process(id, exe.clone(), caps, Vec::new(), Vec::new()) };
            launcher.unwrap().policy(&dir).budget.address_space
        };
        assert_eq!(made(true), Some(4 << 30));
        assert_eq!(made(false), None);
    }
}
