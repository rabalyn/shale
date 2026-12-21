//! The files of a layout proposal and the files the vault holds already (IMP-101, ZAM-121, #1531): the candidates are read before the vault's lock is taken,
//! never under it.

use super::files::Fetch;
use super::find::Index;
use super::write::{free_hold, write, Ctx};
use super::zammad_fixture::{item, section};
use super::zammad_layout;
use crate::media::dedup::hooks;
use shale_source_protocol::{FileRequest, HttpRequest};
use std::cell::Cell;
use std::path::Path;
use test_dir::TestDir;

/// A source whose every file has the same bytes.
struct Fixed(Vec<u8>);

impl Fetch for Fixed {
    fn fetch(&self, _request: &HttpRequest, _max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
        Ok(Some(self.0.clone()))
    }
}

// spec: IMP-101, ZAM-121
#[test]
fn imp_101_the_writer_reads_the_files_of_the_vault_before_it_takes_the_lock_and_reads_none_under_it() {
    let root = TestDir::new("layout-reuse");
    let scratch = TestDir::new("layout-reuse-scratch");
    let data: Vec<u8> = (0..6000u32).map(|i| (i % 251) as u8).collect();
    // the vault holds these bytes already below its media folder, and the index lists them
    std::fs::create_dir_all(root.join("z_media/old")).unwrap();
    std::fs::write(root.join("z_media/old/a.bin"), &data).unwrap();
    crate::media::dedup::record(&root, Path::new("z_media/old/a.bin"));
    let layout = zammad_layout();
    let failed = crate::vault::FailedTexts::default();
    let at_lock = Cell::new(None);
    let hold = || {
        at_lock.set(Some(hooks::read_so_far()));
        free_hold()
    };
    let fetch = Fixed(data.clone());
    let ctx = Ctx { layout: &layout, account: Path::new("addons/Zammad"), fetch: Some(&fetch), max_file_bytes: 100_000, item: None, rescan: None, hold: &hold, scratch: &scratch, failed: &failed };
    let mut p = item(7, "Printer");
    p.sections = vec![section("1", "text")];
    p.files = vec![FileRequest {
        key: "f".into(),
        section: "1".into(),
        name: "log.bin".into(),
        display: Some("the log.bin".into()),
        picture: false,
        content_id: None,
        url_tail: None,
        size: None,
        skip_repeat_below: None,
        request: HttpRequest { account: "a".into(), method: "GET".into(), url: "https://z.example/f".into(), headers: vec![], body: None, follow: true, to_blob: true, from_input: None, from_output: None },
    }];
    hooks::reset();
    let written = write(&root, &ctx, &mut Index::default(), &p).unwrap();
    let before_lock = at_lock.get().expect("the lock was taken");
    // the break: in `write` call `files::prove` after the lock is taken (inside `commit`), or give `place` `Reuse::Read`: the read is counted after the lock
    assert_eq!(before_lock.0, data.len() as u64, "the candidate was read before the lock was taken");
    assert_eq!(hooks::read_so_far(), before_lock, "and nothing was read under the lock");
    let text = std::fs::read_to_string(root.join(&written.path)).unwrap();
    assert!(text.contains("[[z_media/old/a.bin|the log.bin]]"), "the old file is linked: {text}");
}
