//! The rig of the DokuWiki suite: the add-on as the app sees it (shipped next to the program, its manifest beside it), launchers that run
//! the real helper in process, a vault, and a small made-up wiki.
#![cfg(test)]

use crate::extension::app::testkit::{linux, VERSION};
use crate::extension::app::Launchers;
use crate::extension::launch::{InProcessPipes, Launcher};
use crate::extension::package::installer::{installer, Kind};
use crate::extension::package::store::Store;
use crate::importers::run::{Control, Stop};
use crate::importers::start::{start, Done, Request, System};
use shale_source_protocol::Capabilities;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

/// Launchers that run the real helper of the add-on in process, the same lines as its stdio.
pub(super) struct InProcess;

impl Launchers for InProcess {
    fn launcher(&self, _: &str, _: PathBuf, _: Capabilities) -> std::io::Result<Box<dyn Launcher>> {
        Ok(Box::new(InProcessPipes::new(|reader, writer| {
            let _ = shale_addon_dokuwiki::server::serve(reader, writer);
        })))
    }
}

/// The system with the add-on installed below `dir`: its folders are `shipped`, `addon-data` and `tmp`.
pub(super) fn system_in(dir: &Path) -> System {
    let (data, shipped, temp) = (dir.join("addon-data"), dir.join("shipped"), dir.join("tmp"));
    for d in [&data, &shipped, &temp] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(shipped.join(linux().helper_name(shale_addon_dokuwiki::ID)), b"#!/bin/sh\n").unwrap();
    std::fs::write(shipped.join(format!("shale-source-{}.toml", shale_addon_dokuwiki::ID)), shale_addon_dokuwiki::MANIFEST).unwrap();
    let installer = installer(Kind::InApp, Store::new(data.clone()), linux(), VERSION, shipped);
    System { installer, launchers: Box::new(InProcess), data_root: data, temp }
}

pub(super) struct Kit {
    pub dir: TestDir,
    pub system: System,
    pub vault: PathBuf,
}

impl Kit {
    pub(super) fn new(tag: &str) -> Kit {
        let dir = TestDir::new(&format!("dokuwiki-{tag}"));
        let vault = dir.join("vault");
        std::fs::create_dir_all(vault.join(".shale")).unwrap();
        let system = system_in(&dir);
        Kit { dir, system, vault }
    }

    /// The import of `source` into the new folder `folder`, as the dialog and the command do it.
    pub(super) fn import(&self, source: &Path, folder: &str) -> Result<Done, Stop> {
        let importer = crate::importers::catalog::find(&self.system.importers(&[shale_addon_dokuwiki::ID.to_string()]), "dokuwiki").expect("the DokuWiki importer is installed");
        let request = Request { importer: &importer, source, vault_root: &self.vault, folder: Path::new(folder), dry_run: false };
        start(&self.system.world(), &request, &mut Quiet)
    }
}

/// A run nobody cancels.
pub(super) struct Quiet;

impl Control for Quiet {
    fn cancelled(&self) -> bool {
        false
    }

    fn progress(&mut self, _: &str) {}
}

/// The files of a small made-up DokuWiki folder, below `top` (a tar of the whole folder has one).
pub(super) fn wiki_files(top: &str) -> Vec<(String, Vec<u8>)> {
    let f = |p: &str, t: &str| (format!("{top}{p}"), t.as_bytes().to_vec());
    vec![
        f("conf/local.php", "<?php\n$conf['title'] = 'Office';\n$conf['fnencode'] = 'url';\n$conf['deaccent'] = 1;\n"),
        f("conf/interwiki.conf", "# shortcuts\noffice https://intranet.example.test/{NAME}\n"),
        f("conf/plugins.local.php", "<?php\n$plugins['wrap'] = 1;\n$plugins['fancy'] = 1;\n"),
        f("data/pages/start.txt", "====== Office wiki ======\nWelcome. See [[printers:]] and [[it:network|the network]].\n{{tag>office welcome}}\n"),
        f("data/pages/printers/start.txt", "====== Printers ======\n<note tip>\nRestart the printer first.\n</note>\n\n{{printer.png?100}}\n\nManual: {{:manual.pdf|PDF}}\n"),
        f("data/pages/printers/setup_%c3%bcber.txt", "====== Setup ======\n  * plug it in\n  * switch it on\n"),
        f("data/pages/it/network.txt", "====== Network ======\n^ Host ^ Address ^\n| gate | 10.0.0.1 |\n\n<fancy>special</fancy> and [[gone:page]] and [[office>handbook|handbook]]\n\n<code>\nping gate\n</code>\n"),
        f("data/meta/printers/start.changes", "1700000000\t127.0.0.1\tC\tprinters:start\tada\tcreated\t\n1710000000\t127.0.0.1\tE\tprinters:start\tbob\tedit\t\n"),
        f("data/media/printers/printer.png", "PNG-BYTES"),
        f("data/media/manual.pdf", "PDF-BYTES"),
    ]
}

pub(super) fn write_tree(root: &Path, files: &[(String, Vec<u8>)]) {
    for (path, bytes) in files {
        let to = root.join(path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
}

/// A plain tar of `files`.
pub(super) fn plain_tar(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut tar: Vec<u8> = files.iter().flat_map(|(p, b)| crate::unpack_tests::tar_entry(p, b'0', b)).collect();
    tar.extend(vec![0u8; 1024]);
    tar
}

pub(super) fn today_media_dir(v: &Path) -> String {
    let today = crate::time::civil_from_days(crate::time::today());
    crate::vault::rel_to_string(&crate::media::MediaFolder::load(v).rel_dir(today))
}

pub(super) fn read(p: PathBuf) -> String {
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}
