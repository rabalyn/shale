//! IMP-088 to IMP-098 through the importer point (EXT-148): the whole way from a tar or a folder, through the host's checked input, the
//! real helper over the protocol and the host's write, to notes in a vault. These are the cases of `dokuwiki_import/import_tests.rs` before
//! the move; what changed is said where the expectation differs (a reference the host made a link, raw HTML the host escaped).

use super::kit::{plain_tar, read, today_media_dir, wiki_files, write_tree, Kit};
use crate::importers::run::Stop;
use crate::unpack_tests::{tar_entry, tar_gz};
use std::path::Path;

fn failed(r: Result<crate::importers::start::Done, Stop>) -> String {
    match r {
        Err(Stop::Failed(why)) => why,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

// spec: EXT-148, IMP-088, IMP-090, IMP-093, IMP-094, IMP-095, IMP-096, IMP-097
#[test]
fn ext_148_imp_088_a_tarball_of_a_dokuwiki_becomes_notes_in_a_folder_with_folder_notes_media_and_a_report() {
    let kit = Kit::new("tar");
    let tgz = tar_gz(&wiki_files("dokuwiki/").iter().map(|(p, b)| tar_entry(p, b'0', b)).collect::<Vec<_>>());
    std::fs::write(kit.dir.join("wiki.tar.gz"), tgz).unwrap();
    let done = kit.import(&kit.dir.join("wiki.tar.gz"), "Office").unwrap();
    assert_eq!((done.notes, done.media), (5, 2), "four pages and the report, and two media files");
    // names: the start page of the root is the folder note of the import folder, `printers:start` that of `printers`, the url-encoded
    // file name is decoded
    assert!(kit.vault.join("Office/Office.md").is_file() && kit.vault.join("Office/printers/printers.md").is_file() && kit.vault.join("Office/it/network.md").is_file());
    assert!(kit.vault.join("Office/printers/setup_über.md").is_file());
    let media_dir = today_media_dir(&kit.vault);
    let root = read(kit.vault.join("Office/Office.md"));
    assert!(root.starts_with("---\ndokuwiki: \"start\"\ntags:\n  - \"office\"\n  - \"welcome\"\n---\n\n# Office wiki\n"), "{root}");
    assert!(root.contains("[[Office/printers/printers]]") && root.contains("[[Office/it/network|the network]]"), "{root}");
    // properties from data/meta, a callout, the media of the media folder
    let printers = read(kit.vault.join("Office/printers/printers.md"));
    assert!(printers.contains("dokuwiki: \"printers:start\"\ncreated: 2023-11-14\nmodified: 2024-03-09\nauthor: \"bob\"\n"), "{printers}");
    assert!(printers.contains("> [!tip]\n> Restart the printer first.\n"), "{printers}");
    assert!(printers.contains(&format!("![[{media_dir}/printers-printer.png|100]]")) && printers.contains(&format!("[[{media_dir}/manual.pdf|PDF]]")), "{printers}");
    assert_eq!(std::fs::read(kit.vault.join(&media_dir).join("printers-printer.png")).unwrap(), b"PNG-BYTES");
    assert_eq!(std::fs::read(kit.vault.join(&media_dir).join("manual.pdf")).unwrap(), b"PDF-BYTES");
    // the table, the interwiki link, the unknown plugin tag (its raw HTML is escaped by the host: the exception covers five tags only,
    // EXT-147) and the link to a page that is not there (its text; the report lists it)
    let network = read(kit.vault.join("Office/it/network.md"));
    assert!(network.contains("| Host | Address |\n| --- | --- |\n| gate | 10.0.0.1 |\n"), "{network}");
    assert!(network.contains("[handbook](https://intranet.example.test/handbook)") && network.contains("\\<fancy>special\\</fancy>") && network.contains("```\nping gate\n```"), "{network}");
    assert!(network.contains("and page and"), "{network}");
    // the report note
    let report = read(kit.vault.join("Office/DokuWiki import report.md"));
    assert!(report.starts_with("---\ntype: \"import-report\"\n---\n\n# DokuWiki import report\n"), "{report}");
    assert!(report.contains("4 pages (2 of them folder notes)") && report.contains("2 media files") && report.contains("`wiki.tar.gz`"), "{report}");
    assert!(report.contains("<fancy> markup") && report.contains("[[Office/it/network|it:network]]"), "{report}");
    assert!(report.contains("`gone:page`") && report.contains("`fancy`, `wrap`"), "{report}");
    assert_eq!(done.summary.headline, "4 pages (2 of them folder notes) and 2 media files");
    assert_eq!(done.summary.report.as_deref(), Some("DokuWiki import report.md"));
    // the staging folder is gone, and so is the unpacked archive
    assert!(!kit.vault.join(".shale/import-stage").exists());
    assert!(crate::importers::testkit::Kit::tree(&kit.system.temp).iter().all(|p| !p.contains("unpack-")));
}

// spec: EXT-148, IMP-088
#[test]
fn ext_148_imp_088_a_folder_is_read_in_place_and_data_may_be_the_top_of_a_tar_without_conf() {
    let kit = Kit::new("folder");
    // the DokuWiki folder itself
    write_tree(&kit.dir.join("src"), &wiki_files(""));
    let by_folder = kit.import(&kit.dir.join("src"), "Wiki/Old").unwrap();
    assert_eq!(by_folder.summary.headline, "4 pages (2 of them folder notes) and 2 media files");
    assert!(kit.dir.join("src").join("data/pages/start.txt").is_file(), "the folder the person chose is left as it was");
    // a tar of data/ alone: no conf/, so the defaults are said in the report
    let only_data: Vec<(String, Vec<u8>)> = wiki_files("").into_iter().filter(|(p, _)| p.starts_with("data/")).map(|(p, b)| (p.strip_prefix("data/").unwrap().to_string(), b)).collect();
    std::fs::write(kit.dir.join("data.tar"), plain_tar(&only_data)).unwrap();
    let by_tar = kit.import(&kit.dir.join("data.tar"), "Wiki/Other").unwrap();
    assert!(by_tar.summary.notes.iter().any(|n| n.contains("no conf/local.php")), "{:?}", by_tar.summary.notes);
    // the folder is made below an existing parent, or the parent is made
    assert!(kit.vault.join("Wiki/Old/Old.md").is_file() && kit.vault.join("Wiki/Other/Other.md").is_file());
    // a folder with no DokuWiki in it
    std::fs::create_dir_all(kit.dir.join("empty/stuff")).unwrap();
    assert!(failed(kit.import(&kit.dir.join("empty"), "X")).contains("no DokuWiki found"));
    assert!(!kit.vault.join("X").exists());
}

// spec: EXT-148, IMP-089, EXT-145
#[test]
fn ext_148_imp_089_a_hostile_tar_is_refused_whole_and_nothing_is_written() {
    let kit = Kit::new("hostile");
    let good = ("data/pages/a.txt", b'0', b"text".as_slice());
    for (name, kind) in
        [("../escape.txt", b'0'), ("/etc/escape.txt", b'0'), ("C:/escape.txt", b'0'), ("data/pages/../../escape", b'2'), ("/etc/escape", b'2'), ("data/pages/dev", b'3'), ("lib/dev", b'3'), ("data/pages/fifo", b'6'), ("lib/fifo", b'6')]
    {
        let mut tar: Vec<u8> = [tar_entry(good.0, good.1, good.2), tar_entry(name, kind, b"x")].concat();
        tar.extend(vec![0u8; 1024]);
        let file = kit.dir.join("hostile.tar");
        std::fs::write(&file, &tar).unwrap();
        let why = failed(kit.import(&file, "Wiki"));
        assert!(why.contains("refused") || why.contains("damaged"), "{name}: {why}");
        assert!(!kit.vault.join("Wiki").exists() && !kit.dir.join("escape.txt").exists(), "{name}");
    }
    let mut dup: Vec<u8> = [tar_entry("data/pages/a.txt", b'0', b"1"), tar_entry("data/pages/a.txt", b'0', b"2")].concat();
    dup.extend(vec![0u8; 1024]);
    std::fs::write(kit.dir.join("dup.tar"), dup).unwrap();
    assert!(failed(kit.import(&kit.dir.join("dup.tar"), "Wiki")).contains("twice"));
    // a missing source, and a folder that is already in the vault
    assert!(failed(kit.import(&kit.dir.join("nothing"), "Wiki")).contains("cannot be read"));
    std::fs::create_dir_all(kit.vault.join("Taken")).unwrap();
    write_tree(&kit.dir.join("src"), &wiki_files(""));
    assert!(failed(kit.import(&kit.dir.join("src"), "Taken")).contains("in the vault already"));
    assert!(failed(kit.import(&kit.dir.join("src"), "")).contains("folder of its own"));
}

// A symbolic link needs a privilege on Windows, so the links of this test are made on Unix only (DEV-049); the archive test below
// has no link to make on disk and runs everywhere.
// spec: EXT-148, IMP-089, IMP-108, EXT-145
#[cfg(unix)]
#[test]
fn ext_148_imp_108_a_folder_with_links_imports_and_says_the_links_it_left_out() {
    let kit = Kit::new("link");
    write_tree(&kit.dir.join("src"), &wiki_files(""));
    write_tree(&kit.dir.join("outside"), &[("secret.txt".to_string(), b"SECRET-TEXT".to_vec())]);
    // the official image: links into the program files outside what is read, which must not matter
    write_tree(&kit.dir.join("src"), &[("lib/program/license.php".to_string(), b"<?php".to_vec())]);
    let link = |to: &str, at: &str| std::os::unix::fs::symlink(kit.dir.join(to), kit.dir.join("src").join(at)).unwrap();
    link("src/lib/program/license.php", "conf/license.php");
    link("src/lib/program", "lib/plugins");
    // links in what is read: left out, said, never followed
    link("outside/secret.txt", "data/pages/leak.txt");
    link("src/data", "data/media/loop");
    let done = kit.import(&kit.dir.join("src"), "Wiki").expect("links do not refuse the import");
    assert!(done.summary.headline.starts_with("4 pages"), "{:?}", done.summary);
    let notes = &done.summary.notes;
    assert!(notes.iter().any(|n| n.starts_with("pages/leak.txt: a link or a special file, left out")), "{notes:?}");
    assert!(notes.iter().any(|n| n.starts_with("media/loop: a link or a special file, left out")), "{notes:?}");
    assert!(!notes.iter().any(|n| n.contains("license") || n.contains("plugins")), "a link outside what is read is not looked at: {notes:?}");
    assert!(!read(kit.vault.join("Wiki/DokuWiki import report.md")).contains("SECRET-TEXT"));
    // and the source itself may not be a link
    std::os::unix::fs::symlink(kit.dir.join("src/data"), kit.dir.join("data-link")).unwrap();
    assert!(failed(kit.import(&kit.dir.join("data-link"), "Other")).contains("is a link"));
    assert!(!kit.vault.join("Other").exists());
}

// spec: EXT-148, IMP-108, EXT-145
#[test]
fn ext_148_imp_108_an_export_of_the_docker_image_imports_and_the_links_inside_what_is_read_are_said() {
    let kit = Kit::new("docker-tar");
    // the official image's /storage: the data and the conf of a DokuWiki, with a link for a conf file and for each plugin
    let mut entries: Vec<Vec<u8>> = wiki_files("").iter().map(|(p, b)| crate::unpack_tests::tar_entry(p, b'0', b)).collect();
    entries.push(crate::unpack_tests::tar_entry("lib/program/acl/plugin.info.txt", b'0', b"acl"));
    for (name, kind) in [("conf/license.php", b'2'), ("lib/plugins/acl", b'2'), ("lib/plugins/usermanager", b'2'), ("lib/tpl/dokuwiki", b'2'), ("data/pages/s.txt", b'2'), ("data/media/h.png", b'1')] {
        entries.push(crate::unpack_tests::tar_entry(name, kind, b""));
    }
    std::fs::write(kit.dir.join("storage.tar.gz"), crate::unpack_tests::tar_gz(&entries)).unwrap();
    let done = kit.import(&kit.dir.join("storage.tar.gz"), "Wiki").expect("links do not refuse the import");
    assert!(done.summary.headline.starts_with("4 pages"), "{:?}", done.summary);
    let notes = &done.summary.notes;
    assert!(notes.iter().any(|n| n.starts_with("data/pages/s.txt: a link or a special file, left out")), "{notes:?}");
    assert!(notes.iter().any(|n| n.starts_with("data/media/h.png: a link or a special file, left out")), "{notes:?}");
    assert_eq!(notes.len(), 2, "a link outside what is read is not said: {notes:?}");
    assert!(read(kit.vault.join("Wiki/DokuWiki import report.md")).contains("data/pages/s.txt: a link or a special file, left out"));
}

// spec: EXT-148, IMP-089
#[test]
fn ext_148_imp_089_a_page_that_is_too_big_and_a_name_that_makes_no_id_are_left_out_and_said() {
    let kit = Kit::new("bounds");
    let mut files = wiki_files("");
    files.push(("data/pages/huge.txt".into(), vec![b'x'; (2 << 20) + 1]));
    files.push(("data/pages/a%3ab.txt".into(), b"a colon in a name".to_vec()));
    files.push(("data/pages/notes.txt~".into(), b"a backup file".to_vec()));
    write_tree(&kit.dir.join("src"), &files);
    let done = kit.import(&kit.dir.join("src"), "Wiki").unwrap();
    assert!(done.summary.headline.starts_with("4 pages"), "{:?}", done.summary);
    assert!(done.summary.headline.ends_with("NOT complete: 2 pages were left out, listed in the report"), "{:?}", done.summary);
    let report = read(kit.vault.join("Wiki/DokuWiki import report.md"));
    assert!(report.contains("- `huge`") && report.contains("- `pages/a%3ab.txt`"), "{report}");
}

// spec: EXT-148, IMP-094, IMP-098
#[test]
fn ext_148_imp_098_nothing_that_is_there_is_replaced_and_a_media_name_in_use_is_numbered() {
    let kit = Kit::new("keep");
    write_tree(&kit.dir.join("src"), &wiki_files(""));
    let media_dir = today_media_dir(&kit.vault);
    std::fs::create_dir_all(kit.vault.join(&media_dir)).unwrap();
    std::fs::write(kit.vault.join(&media_dir).join("manual.pdf"), "MINE").unwrap();
    kit.import(&kit.dir.join("src"), "Office").unwrap();
    assert_eq!(read(kit.vault.join(&media_dir).join("manual.pdf")), "MINE", "an existing file is kept");
    assert_eq!(read(kit.vault.join(&media_dir).join("manual 2.pdf")), "PDF-BYTES");
    assert!(read(kit.vault.join("Office/printers/printers.md")).contains("manual 2.pdf|PDF]]"));
    // a second import into the same folder is refused before anything is read
    assert!(failed(kit.import(&kit.dir.join("src"), "Office")).contains("in the vault already"));
}

// spec: EXT-148, IMP-098
#[test]
fn ext_148_imp_098_a_failed_write_leaves_the_vault_as_it_was() {
    let kit = Kit::new("rollback");
    write_tree(&kit.dir.join("src"), &wiki_files(""));
    // the media folder of the plan is below a file: placing the first media file fails after the notes were put in place
    let top = today_media_dir(&kit.vault).split('/').next().unwrap().to_string();
    std::fs::write(kit.vault.join(&top), "a file where the media folder should be").unwrap();
    assert!(failed(kit.import(&kit.dir.join("src"), "Office")).contains("nothing was imported"));
    assert!(!kit.vault.join("Office").exists(), "the notes that were put in place are removed again");
    assert_eq!(read(kit.vault.join(&top)), "a file where the media folder should be");
    assert!(!kit.vault.join(".shale/import-stage").exists());
    let _: &Path = &kit.vault;
}

// spec: EXT-148, IMP-091, EXT-147
#[test]
fn ext_148_imp_091_a_table_with_merged_cells_stays_a_table_in_the_note() {
    let kit = Kit::new("merged");
    let mut files = wiki_files("");
    files.push(("data/pages/grid.txt".into(), b"====== Grid ======\n^ A ^ B ^\n| one | x |\n| ::: | y |\n".to_vec()));
    write_tree(&kit.dir.join("src"), &files);
    kit.import(&kit.dir.join("src"), "Wiki").unwrap();
    let grid = read(kit.vault.join("Wiki/grid.md"));
    assert!(grid.contains("<table>\n") && grid.contains("<td rowspan=\"2\">one</td>"), "{grid}");
    assert!(!grid.contains("\\<table>") && !grid.contains("\\<td"), "the table tags are kept by the host: {grid}");
}
