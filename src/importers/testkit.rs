//! What the tests of the importer point share (EXT-143 to EXT-148): a made-up add-on `wiki` with one importer, a fake helper that proposes
//! what a script says (so a helper that lies, writes outside its folder or hangs can be tested), the launchers that run it in process and
//! write down what they were asked for, and a vault.

#![cfg(test)]

use super::catalog::Importer;
use super::run::Control;
use super::start::System;
use crate::extension::app::testkit::{linux, VERSION};
use crate::extension::app::Launchers;
use crate::extension::launch::{InProcessPipes, Launcher};
use crate::extension::package::installer::installer;
use crate::extension::package::installer::Kind;
use crate::extension::package::store::Store;
use serde_json::json;
use shale_source_protocol::framing::{read_message, write_message, Message, RpcError, INTERNAL_ERROR, METHOD_NOT_FOUND};
use shale_source_protocol::transport::{PipeReader, PipeWriter};
use shale_source_protocol::{feature, methods, BlobHandle, Capabilities, ExtensionInfo, Hello, ImporterEntries, ImporterPage, ImporterRun, ImporterSummary, Proposal, ProtocolVersion, PAGE_SIZE};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use test_dir::TestDir;

/// The manifest of the made-up add-on: one importer that takes a folder or a tar.
pub(crate) const MANIFEST: &str = "id = \"wiki\"\nversion = \"0.9.0\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.1\"\n[capabilities]\n[[importers]]\nid = \"import\"\nname = \"Wiki\"\nmenu_label = \"Import a wiki…\"\ninput = \"folder_or_archive\"\narchive = [\"tar\", \"tar.gz\", \"tgz\"]\ncli_alias = \"wiki\"\n";

/// What the fake helper does.
#[derive(Default)]
pub(crate) struct Script {
    /// the proposals it answers with
    pub entries: Mutex<Vec<Proposal>>,
    /// files it writes into the output folder before it answers: the path below it, and the bytes
    pub blobs: Mutex<Vec<(String, Vec<u8>)>>,
    /// the written files are marked executable
    #[cfg(unix)]
    pub executable: std::sync::atomic::AtomicBool,
    pub summary: Mutex<ImporterSummary>,
    /// the run is answered with this error
    pub fail: Mutex<Option<String>>,
    /// the id it says it is (none: `wiki`)
    pub id: Mutex<Option<String>>,
    /// the features it lists (none: `importers`)
    pub features: Mutex<Option<Vec<String>>>,
    /// how many proposals a page holds (none: [`PAGE_SIZE`])
    pub per_page: Mutex<Option<usize>>,
    /// it says it works, and waits for a cancel before it answers
    pub hang: AtomicBool,
    /// the run params and the cancels it got
    pub runs: Mutex<Vec<ImporterRun>>,
    pub cancels: Mutex<Vec<String>>,
    /// it ends the connection when asked to run
    pub die: AtomicBool,
}

impl Script {
    pub(crate) fn proposes(&self, entries: Vec<Proposal>) {
        *self.entries.lock().unwrap() = entries;
    }

    pub(crate) fn writes(&self, path: &str, bytes: &[u8]) {
        self.blobs.lock().unwrap().push((path.to_string(), bytes.to_vec()));
    }
}

fn hello(script: &Script) -> Hello {
    let features = script.features.lock().unwrap().clone().unwrap_or_else(|| vec![feature::IMPORTERS.to_string()]);
    let features: Vec<&str> = features.iter().map(String::as_str).collect();
    let mut h = Hello::new(vec![ProtocolVersion::CURRENT], &features);
    let id = script.id.lock().unwrap().clone().unwrap_or_else(|| "wiki".to_string());
    h.extension = Some(ExtensionInfo { id, version: "1".into(), manifest_hash: String::new() });
    h
}

fn page(script: &Script, from: usize) -> ImporterPage {
    let all = script.entries.lock().unwrap();
    let size = script.per_page.lock().unwrap().unwrap_or(PAGE_SIZE);
    let end = (from + size).min(all.len());
    ImporterPage { entries: all[from..end].to_vec(), next: (end < all.len()).then(|| end.to_string()), summary: (from == 0).then(|| script.summary.lock().unwrap().clone()) }
}

/// The fake helper: answers on the two ends of its connection until the host closes it.
pub(crate) fn serve(reader: PipeReader, mut writer: PipeWriter, script: Arc<Script>) {
    let mut reader = BufReader::new(reader);
    while let Ok(Some(message)) = read_message(&mut reader) {
        let Message::Request(r) = message else { continue };
        let reply = match r.method.as_str() {
            methods::HELLO => Message::ok(r.id, hello(&script)),
            methods::PING => Message::ok(r.id, json!({})),
            methods::TASKS_CANCEL => {
                script.cancels.lock().unwrap().push(r.params["key"].as_str().unwrap_or_default().to_string());
                Message::ok(r.id, json!({}))
            }
            methods::IMPORTER_RUN => {
                let run: ImporterRun = serde_json::from_value(r.params).unwrap();
                script.runs.lock().unwrap().push(run.clone());
                if script.die.load(Ordering::SeqCst) {
                    return;
                }
                let _ = write_message(&mut writer, &Message::notification(methods::PROGRESS, json!({"key": run.task, "label": "Importing", "step": "reading", "cancellable": true})));
                if script.hang.load(Ordering::SeqCst) {
                    // the helper works until it hears the cancel, then answers with an error
                    loop {
                        match read_message(&mut reader) {
                            Ok(Some(Message::Request(c))) if c.method == methods::TASKS_CANCEL => {
                                script.cancels.lock().unwrap().push(c.params["key"].as_str().unwrap_or_default().to_string());
                                let _ = write_message(&mut writer, &Message::ok(c.id, json!({})));
                                break;
                            }
                            Ok(Some(_)) => {}
                            _ => return,
                        }
                    }
                    Message::err(r.id, RpcError::new(INTERNAL_ERROR, "cancelled"))
                } else if let Some(why) = script.fail.lock().unwrap().clone() {
                    Message::err(r.id, RpcError::new(INTERNAL_ERROR, why))
                } else {
                    for (path, bytes) in script.blobs.lock().unwrap().iter() {
                        let to = Path::new(&run.output).join(path);
                        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                        std::fs::write(&to, bytes).unwrap();
                        #[cfg(unix)]
                        if script.executable.load(std::sync::atomic::Ordering::SeqCst) {
                            std::fs::set_permissions(&to, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755)).unwrap();
                        }
                    }
                    Message::ok(r.id, page(&script, 0))
                }
            }
            methods::IMPORTER_ENTRIES => {
                let entries: ImporterEntries = serde_json::from_value(r.params).unwrap();
                Message::ok(r.id, page(&script, entries.cursor.parse().unwrap()))
            }
            other => Message::err(r.id, RpcError::new(METHOD_NOT_FOUND, format!("no method {other}"))),
        };
        if write_message(&mut writer, &reply).is_err() {
            return;
        }
    }
}

/// What a launcher was asked for.
#[derive(Clone, Debug)]
pub(crate) struct Made {
    pub caps: Capabilities,
    pub input: Option<PathBuf>,
}

/// Launchers that write down what they were asked for and run the fake helper in process.
pub(crate) struct FakeLaunchers {
    pub script: Arc<Script>,
    pub made: Arc<Mutex<Vec<Made>>>,
}

impl FakeLaunchers {
    fn start(&self, caps: Capabilities, input: Option<PathBuf>) -> Box<dyn Launcher> {
        self.made.lock().unwrap().push(Made { caps, input });
        let script = Arc::clone(&self.script);
        Box::new(InProcessPipes::new(move |reader, writer| serve(reader, writer, Arc::clone(&script))))
    }
}

impl Launchers for FakeLaunchers {
    fn launcher(&self, _: &str, _: PathBuf, caps: Capabilities) -> std::io::Result<Box<dyn Launcher>> {
        Ok(self.start(caps, None))
    }

    fn importer(&self, _: &str, _: PathBuf, caps: Capabilities, input: &Path, _output: &Path) -> std::io::Result<Box<dyn Launcher>> {
        Ok(self.start(caps, Some(input.to_path_buf())))
    }
}

/// A system with the made-up add-on installed (shipped), a vault and the fake helper.
pub(crate) struct Kit {
    pub dir: TestDir,
    pub system: System,
    pub script: Arc<Script>,
    pub made: Arc<Mutex<Vec<Made>>>,
    pub vault: PathBuf,
}

impl Kit {
    pub(crate) fn new(tag: &str) -> Kit {
        let dir = TestDir::new(&format!("importers-{tag}"));
        let (data, shipped, temp, vault) = (dir.join("data"), dir.join("shipped"), dir.join("tmp"), dir.join("vault"));
        for d in [&data, &shipped, &temp, &vault.join(".shale")] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(shipped.join(linux().helper_name("wiki")), b"#!/bin/sh\n").unwrap();
        std::fs::write(shipped.join("shale-source-wiki.toml"), MANIFEST).unwrap();
        let script = Arc::new(Script::default());
        let made = Arc::new(Mutex::new(Vec::new()));
        let launchers = FakeLaunchers { script: Arc::clone(&script), made: Arc::clone(&made) };
        let installer = installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped);
        Kit { dir, system: System { installer, launchers: Box::new(launchers), data_root: data, temp }, script, made, vault }
    }

    pub(crate) fn importer(&self) -> Importer {
        super::catalog::find(&self.system.importers(&["wiki".to_string()]), "wiki").unwrap()
    }

    /// The files and folders below `root`, as paths with `/`, sorted: what a test compares to see that nothing was left.
    pub(crate) fn tree(root: &Path) -> Vec<String> {
        fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
            let Ok(entries) = std::fs::read_dir(dir) else { return };
            for e in entries.flatten() {
                let p = e.path();
                out.push(crate::vault::rel_to_string(p.strip_prefix(base).unwrap()));
                if p.is_dir() {
                    walk(&p, base, out);
                }
            }
        }
        let mut out = Vec::new();
        walk(root, root, &mut out);
        out.sort();
        out
    }
}

/// A note proposal.
pub(crate) fn note(path: &str, text: &str) -> Proposal {
    Proposal::Note { path: path.to_string(), name_hint: path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_string(), text: text.to_string(), properties: Vec::new(), text_blob: None }
}

/// A file proposal for `bytes` that the fake helper writes to `blob` in the output folder.
pub(crate) fn file(id: &str, blob: &str, bytes: &[u8]) -> Proposal {
    Proposal::File { media_id: id.to_string(), blob: BlobHandle { path: blob.to_string(), size: bytes.len() as u64, sha256: crate::digest::sha256_hex(bytes) } }
}

/// A run nobody cancels (unless it is told to), which remembers the steps it was told.
#[derive(Default)]
pub(crate) struct Quiet {
    pub cancel: Arc<AtomicBool>,
    pub steps: Vec<String>,
    /// cancel when the first step is told
    pub cancel_on_progress: bool,
}

impl Control for Quiet {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn progress(&mut self, step: &str) {
        self.steps.push(step.to_string());
        if self.cancel_on_progress {
            self.cancel.store(true, Ordering::SeqCst);
        }
    }
}

/// A tar of `files` (the path, the bytes), as the host's tests make one.
pub(crate) fn tar_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tar: Vec<u8> = files.iter().flat_map(|(p, b)| crate::unpack_tests::tar_entry(p, b'0', b)).collect();
    tar.extend(vec![0u8; 1024]);
    tar
}

/// The `.md` text of a made-up note as it is read back.
pub(crate) fn read(path: PathBuf) -> String {
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}
