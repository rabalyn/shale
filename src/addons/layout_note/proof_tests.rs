//! A file of an item is taken for an attachment without a download only when Shale knows it wrote it for that attachment and it still holds those
//! bytes (EXT-415, #1569). The tests count downloads and bytes read and look at content; none looks at a clock (DEV-130).

use super::files::Fetch;
use super::find::Index;
use super::write::{free_hold, write, Ctx};
use super::zammad_fixture::{item, section};
use super::zammad_layout;
use crate::git::TreeGuard;
use crate::media::dedup::hooks;
use shale_source_protocol::{FileRequest, HttpRequest, LayoutProposal};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use test_dir::TestDir;

/// The item's files folder, as a vault path.
const DIR: &str = "addons/Zammad/data/2026/10/20260007 Printer files";

/// A source: the bytes by address, the downloads counted.
#[derive(Default)]
struct Source {
    bodies: Mutex<HashMap<String, Vec<u8>>>,
    calls: AtomicUsize,
}

impl Fetch for Source {
    fn fetch(&self, request: &HttpRequest, _max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.bodies.lock().unwrap().get(&request.url).cloned())
    }
}

/// One item of one vault, written again and again.
struct Rig {
    root: TestDir,
    scratch: TestDir,
    source: Source,
    index: Index,
    p: LayoutProposal,
    max: u64,
    note: PathBuf,
}

impl Rig {
    fn new(tag: &str) -> Rig {
        let mut p = item(7, "Printer");
        p.sections = vec![section("1", "text 0")];
        Rig { root: TestDir::new(tag), scratch: TestDir::new("layout-proof-scratch"), source: Source::default(), index: Index::default(), p, max: 100_000, note: PathBuf::new() }
    }

    /// The attachment `key` of section 1, named `name`, with the bytes `data` at the source and their size.
    fn attach(&mut self, key: &str, name: &str, data: &[u8]) {
        let url = format!("https://z.example/f/{key}");
        self.source.bodies.lock().unwrap().insert(url.clone(), data.to_vec());
        self.p.files.push(FileRequest {
            key: key.into(),
            section: "1".into(),
            name: name.into(),
            display: Some(format!("shown {key}")),
            picture: false,
            content_id: None,
            url_tail: None,
            size: Some(data.len() as u64),
            skip_repeat_below: None,
            request: HttpRequest { account: "a".into(), method: "GET".into(), url, headers: vec![], body: None, follow: true, tail_bytes: None, to_blob: true, from_input: None, from_output: None },
        });
    }

    fn write_with(&mut self, hold: &dyn Fn() -> Result<TreeGuard, String>) -> String {
        let layout = zammad_layout();
        let failed = crate::vault::FailedTexts::default();
        let ctx = Ctx { layout: &layout, account: Path::new("addons/Zammad"), fetch: Some(&self.source), max_file_bytes: self.max, item: None, rescan: None, hold, scratch: &self.scratch, failed: &failed };
        let written = write(&self.root, &ctx, &mut self.index, &self.p).unwrap();
        self.note = self.root.join(written.path);
        std::fs::read_to_string(&self.note).unwrap()
    }

    fn write(&mut self) -> String {
        self.write_with(&free_hold)
    }

    /// The section changes, so its files are looked at again, and the note is written.
    fn change(&mut self) -> String {
        let text = &mut self.p.sections[0].body.text;
        let n: u32 = text.rsplit(' ').next().unwrap().parse().unwrap();
        *text = format!("text {}", n + 1);
        self.write()
    }

    fn calls(&self) -> usize {
        self.source.calls.load(Ordering::SeqCst)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.root.join(DIR).join(name)
    }

    fn files(&self) -> Vec<(String, Vec<u8>)> {
        let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(self.root.join(DIR)).map(|d| d.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap())).collect()).unwrap_or_default();
        out.sort();
        out
    }

    /// The record is gone, as after "clear the cache" or for a file of before the record; the index lists the files again.
    fn forget(&self) {
        let _ = std::fs::remove_file(crate::media::dedup::file_in(&self.root));
        crate::media::dedup::reset(&self.root);
        for (name, _) in self.files() {
            crate::media::dedup::record(&self.root, &Path::new(DIR).join(name));
        }
    }
}

fn link(name: &str) -> String {
    format!("- [[{DIR}/{name}]]")
}

/// Bytes the media index lists (IMP-106), so that it could be tempted to link them.
fn big(seed: u8) -> Vec<u8> {
    (0..6000u32).map(|i| (i % 251) as u8 ^ seed).collect()
}

// spec: EXT-415, ZAM-053
#[test]
fn ext_415_two_attachments_of_one_name_and_size_with_other_bytes_are_two_files_and_two_links() {
    let mut r = Rig::new("layout-proof-twins");
    r.attach("a", "log.bin", b"first one");
    r.attach("b", "log.bin", b"other one");
    let text = r.write();
    assert_eq!(r.files(), [("log-2.bin".to_string(), b"other one".to_vec()), ("log.bin".to_string(), b"first one".to_vec())]);
    assert!(text.contains(&format!("{}\n{}\n", link("log.bin"), link("log-2.bin"))), "{text}");
    // and each keeps its own when the section changes, with no download
    let text = r.change();
    assert!(text.contains(&format!("{}\n{}\n", link("log.bin"), link("log-2.bin"))), "{text}");
    assert_eq!(r.calls(), 2);
}

// spec: EXT-415, DATA-013
#[test]
fn ext_415_a_file_changed_to_other_bytes_of_the_same_size_is_not_linked_and_stays() {
    let mut r = Rig::new("layout-proof-changed");
    r.attach("a", "log.bin", b"the download");
    r.write();
    std::fs::write(r.file("log.bin"), b"my own words").unwrap();
    let text = r.change();
    assert_eq!(r.calls(), 2, "downloaded again and compared");
    assert_eq!(r.files(), [("log-2.bin".to_string(), b"the download".to_vec()), ("log.bin".to_string(), b"my own words".to_vec())]);
    assert!(text.contains(&link("log-2.bin")) && !text.contains(&link("log.bin")), "{text}");
    // the new file is the one that is known now
    let text = r.change();
    assert_eq!(r.calls(), 2);
    assert!(text.contains(&link("log-2.bin")), "{text}");
}

// spec: EXT-415, EXT-101
#[test]
fn ext_415_an_unchanged_item_and_a_known_file_download_nothing_also_after_a_restart() {
    let mut r = Rig::new("layout-proof-known");
    r.attach("a", "log.bin", b"the download");
    let first = r.write();
    assert_eq!(r.write(), first);
    assert_eq!(r.calls(), 1, "an unchanged item asks for nothing");
    // the record is read from the disk
    crate::media::dedup::reset(&r.root);
    let text = r.change();
    assert_eq!(r.calls(), 1, "the file that was written for this attachment is not downloaded again");
    assert!(text.contains(&link("log.bin")), "{text}");
    // another size at the source is another file
    r.source.bodies.lock().unwrap().insert("https://z.example/f/a".into(), b"a longer download".to_vec());
    r.p.files[0].size = Some(17);
    let text = r.change();
    assert_eq!(r.calls(), 2);
    assert!(text.contains(&link("log-2.bin")), "{text}");
}

// spec: EXT-415, DATA-013
#[test]
fn ext_415_a_file_without_a_record_is_downloaded_once_kept_and_not_downloaded_again() {
    let mut r = Rig::new("layout-proof-legacy");
    let (one, two) = (big(1), big(2));
    r.attach("a", "log.bin", &one);
    r.attach("b", "log.bin", &two);
    r.write();
    let files = r.files();
    r.forget();
    let text = r.change();
    assert_eq!(r.calls(), 4, "each is downloaded once and compared");
    assert_eq!(r.files(), files, "the same bytes keep the files: no duplicate");
    assert!(text.contains(&format!("{}\n{}\n", link("log.bin"), link("log-2.bin"))), "the links stay as they were: {text}");
    r.change();
    assert_eq!(r.calls(), 4, "the record was made");
}

// spec: EXT-415, ZAM-054
#[test]
fn ext_415_a_logo_without_a_record_is_not_taken_for_a_repeat_of_itself() {
    let mut r = Rig::new("layout-proof-logo");
    r.attach("a", "logo.png", b"a tiny logo");
    r.p.files[0].skip_repeat_below = Some(10_000);
    r.write();
    r.forget();
    let text = r.change();
    assert!(text.contains(&link("logo.png")), "{text}");
    assert_eq!(r.files().len(), 1);
}

// spec: EXT-415, ZAM-053
#[test]
fn ext_415_a_file_over_the_cap_is_left_out_without_a_download_also_when_one_of_its_name_and_size_is_there() {
    let mut r = Rig::new("layout-proof-cap");
    r.max = 4;
    r.attach("a", "log.bin", b"too large");
    let text = r.write();
    assert!(!text.contains("log.bin") && r.files().is_empty(), "{text}");
    std::fs::create_dir_all(r.root.join(DIR)).unwrap();
    std::fs::write(r.file("log.bin"), b"not these").unwrap();
    let text = r.change();
    assert!(!text.contains("log.bin"), "an unknown file is not linked for the attachment: {text}");
    assert_eq!(r.calls(), 0);
}

// spec: EXT-415, IMP-101
#[test]
fn ext_415_the_known_file_is_read_before_the_lock_and_not_under_it() {
    let mut r = Rig::new("layout-proof-lock");
    let data = big(3);
    r.attach("a", "log.bin", &data);
    r.write();
    r.p.sections[0].body.text = "text 1".into();
    let at_lock = std::cell::Cell::new(None);
    hooks::reset();
    r.write_with(&|| {
        at_lock.set(Some(hooks::read_so_far()));
        free_hold()
    });
    assert_eq!(at_lock.get().expect("the lock was taken").0, data.len() as u64, "read before the lock");
    assert_eq!(hooks::read_so_far(), at_lock.get().unwrap(), "nothing read under the lock");
    assert_eq!(r.calls(), 1);
}

// spec: EXT-415, IMP-101
#[test]
fn ext_415_a_known_file_that_changes_between_its_read_and_the_lock_is_not_linked() {
    let mut r = Rig::new("layout-proof-race");
    r.attach("a", "log.bin", b"the download");
    r.write();
    r.p.sections[0].body.text = "text 1".into();
    let (path, done) = (r.file("log.bin"), std::cell::Cell::new(false));
    let text = r.write_with(&|| {
        if !done.replace(true) {
            // (longer, so that the stamp differs whatever the clock's step is)
            std::fs::write(&path, b"changed by another program").unwrap();
        }
        free_hold()
    });
    assert!(text.contains(&link("log-2.bin")) && !text.contains(&link("log.bin")), "{text}");
    assert_eq!(std::fs::read(&path).unwrap(), b"changed by another program");
    assert_eq!(r.calls(), 2);
}

// spec: EXT-415, DATA-013
#[test]
fn ext_415_the_record_on_disk_holds_no_address_and_no_file_key() {
    let mut rig = Rig::new("layout-proof-secret");
    rig.attach("filekey-at-the-source", "log.bin", &big(1));
    rig.write();
    let cache = crate::media::dedup::file_in(&rig.root);
    let on_disk = std::fs::read_to_string(&cache).unwrap();
    assert!(on_disk.contains("log.bin"), "the record is there: {on_disk}");
    assert!(!on_disk.contains("z.example"), "no address of a request: {on_disk}");
    assert!(!on_disk.contains("filekey-at-the-source"), "no key of a file at the source: {on_disk}");

    // a row whose key is no hash is dropped when the file is read, and is gone when it is written again
    let mut disk: serde_json::Value = serde_json::from_str(&on_disk).unwrap();
    disk["written"].as_array_mut().unwrap().push(serde_json::json!(["https://z.example/plain?token=t", "a.bin", 1, "0".repeat(64)]));
    std::fs::write(&cache, serde_json::to_vec(&disk).unwrap()).unwrap();
    crate::media::dedup::reset(&rig.root);
    rig.attach("another", "other.bin", &big(2));
    rig.change();
    rig.write();
    let on_disk = std::fs::read_to_string(&cache).unwrap();
    assert!(on_disk.contains("other.bin") && !on_disk.contains("z.example"), "{on_disk}");
}
