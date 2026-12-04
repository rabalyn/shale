//! The tests of the attachments (ZAM-053, ZAM-054, ZAM-008) against the pretend server.

use super::*;
use crate::secret::Secret;
use crate::zammad::fake_server::{FakeZammad, TOKEN};

fn att(id: u64, name: &str, size: u64, inline: bool) -> Attachment {
    Attachment { id, filename: name.into(), size, inline, content_id: String::new(), mime: if name.ends_with(".png") { "image/png".into() } else { "application/octet-stream".into() } }
}

fn article(id: u64, atts: Vec<Attachment>) -> Article {
    Article {
        id,
        sender: "Customer".into(),
        kind: "email".into(),
        from: String::new(),
        to: String::new(),
        cc: String::new(),
        subject: String::new(),
        created_by: String::new(),
        created_by_id: None,
        internal: false,
        content_type: "text/plain".into(),
        body: String::new(),
        created_at: String::new(),
        attachments: atts,
    }
}

fn setup() -> (FakeZammad, Client, test_dir::TestDir) {
    let fake = FakeZammad::start();
    let client = Client::new(&fake.address(), Secret::new(TOKEN)).unwrap().with_pause(|_| {});
    (fake, client, test_dir::TestDir::new("zammad-attachments"))
}

// spec: ZAM-053
#[test]
fn zam_053_a_file_is_saved_next_to_the_note_under_its_ids_and_not_downloaded_twice() {
    let (fake, client, vault) = setup();
    fake.state.lock().unwrap().attachments.insert((5, 11, 2), b"log text".to_vec());
    let files = Files { client: &client, root: vault.path(), dir: "Zammad-Tickets/data/2026/11/20260005 Hello files", max_bytes: 1000 };
    let a = article(11, vec![att(2, "vpn client.log", 8, false)]);
    let got = files.article(5, &a, &mut HashSet::new()).unwrap();
    assert_eq!(got.files, 1);
    assert_eq!(got.atts, [Att::Saved { id: 2, rel: "Zammad-Tickets/data/2026/11/20260005 Hello files/11-2-vpn client.log.download".into(), name: "vpn client.log".into(), image: false }]);
    assert_eq!(std::fs::read(vault.path().join("Zammad-Tickets/data/2026/11/20260005 Hello files/11-2-vpn client.log.download")).unwrap(), b"log text");
    // the same article again: the file is there with its size, nothing is written and nothing is fetched twice
    let before = fake.requests().len();
    let again = files.article(5, &a, &mut HashSet::new()).unwrap();
    assert_eq!((again.files, again.atts.len()), (0, 1));
    assert_eq!(fake.requests().len(), before, "not asked for again");
}

// spec: ZAM-053
#[test]
fn zam_053_a_file_over_the_cap_is_not_downloaded_and_one_with_a_taken_name_gets_a_number() {
    let (fake, client, vault) = setup();
    fake.state.lock().unwrap().attachments.insert((5, 11, 3), vec![b'x'; 40]);
    let files = Files { client: &client, root: vault.path(), dir: "Z/data/2026/11/1 files", max_bytes: 100 };
    let big = article(11, vec![att(2, "big.csv", 101, false)]);
    let got = files.article(5, &big, &mut HashSet::new()).unwrap();
    assert_eq!((got.files, got.too_big), (0, 1));
    assert_eq!(got.atts, [Att::TooBig { id: 2, name: "big.csv".into(), size: 101 }]);
    assert!(fake.requests().is_empty(), "the size is in the list: no request for it");
    // another file already holds the name: never overwritten
    let dir = vault.path().join("Z/data/2026/11/1 files");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("11-3-a.txt"), b"other").unwrap();
    let a = article(11, vec![att(3, "a.txt", 40, false)]);
    let got = files.article(5, &a, &mut HashSet::new()).unwrap();
    assert_eq!(got.atts, [Att::Saved { id: 3, rel: "Z/data/2026/11/1 files/11-3-a-2.txt".into(), name: "a.txt".into(), image: false }]);
    assert_eq!(std::fs::read(dir.join("11-3-a.txt")).unwrap(), b"other");
}

// spec: ZAM-054
#[test]
fn zam_054_a_tiny_inline_logo_seen_before_is_not_saved_again_and_a_bigger_or_a_new_picture_is_kept() {
    let (fake, client, vault) = setup();
    {
        let mut g = fake.state.lock().unwrap();
        g.attachments.insert((5, 11, 1), b"logo-bytes".to_vec());
        g.attachments.insert((5, 12, 1), b"logo-bytes".to_vec());
        g.attachments.insert((5, 12, 2), b"another-pic".to_vec());
        g.attachments.insert((5, 12, 3), vec![b'z'; 20_000]);
    }
    let files = Files { client: &client, root: vault.path(), dir: "Z/data/2026/11/1 files", max_bytes: 1_000_000 };
    let mut seen = HashSet::new();
    let first = files.article(5, &article(11, vec![att(1, "logo.png", 10, true)]), &mut seen).unwrap();
    assert_eq!((first.files, first.logos), (1, 0), "the first one is saved");
    let second = files.article(5, &article(12, vec![att(1, "logo.png", 10, true), att(2, "shot.png", 11, true), att(3, "big.png", 20_000, true)]), &mut seen).unwrap();
    assert_eq!(second.logos, 1, "the same bytes again under 10 KB");
    assert_eq!(second.files, 2, "another picture and a big one stay");
    assert_eq!(second.atts.len(), 2);
    assert!(second.atts.iter().all(|a| matches!(a, Att::Saved { image: true, .. })));
    // a later run starts from the files that are there
    let seen = logos_seen(&vault.path().join("Z/data/2026/11/1 files"));
    assert_eq!(seen.len(), 2, "the logo and the small picture; the big one is no logo: {seen:?}");
}

// spec: ZAM-008
#[test]
fn zam_008_a_token_that_may_not_read_attachments_is_named_and_the_rest_of_the_article_is_written() {
    let (fake, client, vault) = setup();
    let files = Files { client: &client, root: vault.path(), dir: "Z/data/2026/11/1 files", max_bytes: 100 };
    let a = article(11, vec![att(1, "a.txt", 3, false)]);
    // the pretend server has no such attachment (404), or the token may not read it (403): the client makes
    // both one answer, "not readable"; it is named, no file is made, and it does not stop the article
    let got = files.article(5, &a, &mut HashSet::new()).unwrap();
    assert!(got.lacked && got.atts.is_empty() && got.files == 0, "{got:?}");
    fake.state.lock().unwrap().forbid_attachments = true;
    let got = files.article(5, &a, &mut HashSet::new()).unwrap();
    assert!(got.lacked && got.atts.is_empty() && got.files == 0, "{got:?}");
    // a server that fails the download is an error of the ticket
    fake.state.lock().unwrap().forbid_attachments = false;
    fake.state.lock().unwrap().fail_503 = 100;
    assert!(matches!(files.article(5, &a, &mut HashSet::new()), Err(Error::Status { code: 503, .. })));
}

// spec: ZAM-053
#[test]
fn names_are_safe_and_the_folder_is_named_like_the_note_or_is_the_one_found_by_the_number() {
    assert_eq!(safe_name("a/b\\c:d.txt"), "a-b-c-d.txt");
    assert_eq!(safe_name("   "), "file");
    let vault = test_dir::TestDir::new("zammad-attachments-dir");
    let month = (2026, 11);
    let (dir, rel) = dir_of(vault.path(), "addons/Zammad-Tickets", month, "2026/0001", "2026-0001 Drucker.md");
    assert_eq!(rel, "addons/Zammad-Tickets/data/2026/11/2026-0001 Drucker files");
    assert_eq!(dir, vault.path().join("addons/Zammad-Tickets/data/2026/11/2026-0001 Drucker files"));
    // a folder that is there for the number is the one, whatever the note is called now; another number is not it
    let data = vault.path().join("addons/Zammad-Tickets/data/2026/11");
    for name in ["2026-0001 Old title files", "2026-00011 Other files", "2026-0001 not a files folder"] {
        std::fs::create_dir_all(data.join(name)).unwrap();
    }
    assert_eq!(dir_of(vault.path(), "addons/Zammad-Tickets", month, "2026/0001", "2026-0001 New name.md").1, "addons/Zammad-Tickets/data/2026/11/2026-0001 Old title files");
    assert_eq!(find_dir(vault.path(), "addons/Zammad-Tickets", month, "2026/0002"), None);
    assert_eq!(find_dir(vault.path(), "addons/Zammad-Tickets", (2025, 1), "2026/0001"), None, "another month is another folder");
}

// spec: ZAM-053, ADDON-026
#[test]
fn zam_053_the_longest_file_name_of_the_articles_is_what_the_windows_limit_counts() {
    let a = article(11, vec![att(2, "a.log", 1, false), att(3, "a-much-longer-name.log", 1, false)]);
    let b = article(12, vec![]);
    assert_eq!(longest_file(&[a, b]), "11-3-a-much-longer-name.log.download".len());
    assert_eq!(longest_file(&[]), 0);
}

// spec: ZAM-121, ADDON-031, IMP-102, IMP-103
#[test]
fn zam_121_an_attachment_whose_bytes_the_vault_holds_is_linked_with_its_name_and_a_second_run_finds_the_same_link() {
    let (fake, client, vault) = setup();
    let data: Vec<u8> = (0..6000u32).map(|i| (i % 251) as u8).collect();
    fake.state.lock().unwrap().attachments.insert((5, 11, 2), data.clone());
    let old = std::path::Path::new("z_media/2026/11/261101_old.pdf");
    std::fs::create_dir_all(vault.path().join("z_media/2026/11")).unwrap();
    std::fs::write(vault.path().join(old), &data).unwrap();
    crate::media::dedup::record(vault.path(), old);
    let dir = "Zammad-Tickets/data/2026/11/20260005 Hello files";
    let files = Files { client: &client, root: vault.path(), dir, max_bytes: 100_000 };
    let a = article(11, vec![att(2, "report.pdf", data.len() as u64, false)]);
    let first = files.article(5, &a, &mut HashSet::new()).unwrap();
    assert_eq!(first.files, 0, "nothing is written");
    assert_eq!(first.atts, [Att::Shared { id: 2, name: "report.pdf".into(), link: "[[z_media/2026/11/261101_old.pdf|report.pdf]]".into() }]);
    assert!(!vault.path().join(dir).exists(), "no files folder for it");
    let second = files.article(5, &a, &mut HashSet::new()).unwrap();
    assert_eq!((second.files, second.atts), (0, first.atts));
}
