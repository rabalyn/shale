//! The files of a layout proposal and the files the vault holds already (IMP-101, ZAM-121, #1531): the candidates are read before the vault's lock is taken,
//! never under it.

use super::files::{put_picked, Fetch, Target};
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

// spec: IMP-101, ZAM-121, ZAM-054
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
        request: HttpRequest { account: "a".into(), method: "GET".into(), url: "https://z.example/f".into(), headers: vec![], body: None, follow: true, tail_bytes: None, to_blob: true, from_input: None, from_output: None },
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

// spec: DATA-013, ZAM-121
#[test]
fn data_013_a_name_that_another_program_takes_between_the_choice_and_the_write_is_not_taken_for_the_file() {
    let root = TestDir::new("layout-put-race");
    let dir = root.join("files");
    let t = Target { root: &root, dir: &dir, rel_dir: "files", item: "item", max_bytes: 100_000 };
    let mut picks = 0;
    // the first choice is a free name, which another program takes before the write
    let got = put_picked(&t, b"the download", || {
        picks += 1;
        if picks == 1 {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("a.log"), b"someone else's words").unwrap();
            (dir.join("a.log"), "a.log".into())
        } else {
            (dir.join("a-2.log"), "a-2.log".into())
        }
    })
    .unwrap();
    // the break: in `put_picked` return the chosen name when a file is there (`path.exists()`) without comparing its bytes: `a.log` is linked
    assert_eq!(got, Path::new("files").join("a-2.log"));
    assert_eq!(std::fs::read(dir.join("a-2.log")).unwrap(), b"the download");
    assert_eq!(std::fs::read(dir.join("a.log")).unwrap(), b"someone else's words", "nothing is overwritten");
    // a file with the same bytes at the chosen name is that file, and nothing is written
    assert_eq!(put_picked(&t, b"the download", || (dir.join("a-2.log"), "a-2.log".into())).unwrap(), Path::new("files").join("a-2.log"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
}
