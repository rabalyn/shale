//! IMP-088 to IMP-090, IMP-097, IMP-098 of the DokuWiki import: the whole way from a tar or a folder to notes in a vault, the
//! names, the hostile sources and the all-or-nothing write. All data is made up for these tests.

use super::*;
use crate::pdf::tex::archive_tests::{tar_entry, tar_gz};
use names::{file_name, is_start, note_paths, resolve_id, FnEncode, Names};
use std::path::Path;
use test_dir::TestDir;

/// The files of a small made-up DokuWiki folder, below `top` (a tar of the whole folder has one).
fn wiki_files(top: &str) -> Vec<(String, Vec<u8>)> {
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

fn write_tree(root: &Path, files: &[(String, Vec<u8>)]) {
    for (path, bytes) in files {
        let to = root.join(path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
}

fn plain_tar(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut tar: Vec<u8> = files.iter().flat_map(|(p, b)| tar_entry(p, b'0', b)).collect();
    tar.extend(vec![0u8; 1024]);
    tar
}

fn vault(d: &TestDir) -> PathBuf {
    let v = d.join("vault");
    std::fs::create_dir_all(v.join(".shale")).unwrap();
    v
}

fn today_media_dir(v: &Path) -> String {
    let today = crate::time::civil_from_days(crate::time::today());
    rel_to_string(&crate::media::MediaFolder::load(v).rel_dir(today))
}

fn read(p: PathBuf) -> String {
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

// spec: IMP-088, IMP-090, IMP-093, IMP-094, IMP-095, IMP-096, IMP-097
#[test]
fn imp_088_a_tarball_of_a_dokuwiki_becomes_notes_in_a_folder_with_folder_notes_media_and_a_report() {
    let d = TestDir::new("doku-import-tar");
    let v = vault(&d);
    let tgz = tar_gz(&wiki_files("dokuwiki/").iter().map(|(p, b)| tar_entry(p, b'0', b)).collect::<Vec<_>>());
    std::fs::write(d.join("wiki.tar.gz"), tgz).unwrap();
    let plan = plan(&d.join("wiki.tar.gz"), &v, Path::new("Office")).unwrap();
    // nothing is written by the plan
    assert!(!v.join("Office").exists());
    let notes = plan.note_paths();
    assert!(notes.contains(&"Office/Office.md") && notes.contains(&"Office/printers/printers.md") && notes.contains(&"Office/it/network.md"), "{notes:?}");
    let media = plan.media_paths();
    assert_eq!(media.len(), 2, "{media:?}");
    write(&plan, &v).unwrap();
    // names: the start page of the root is the folder note of the folder, `printers:start` that of `printers`, the url-encoded
    // file name is decoded
    assert!(v.join("Office/printers/setup_über.md").is_file());
    let media_dir = today_media_dir(&v);
    let root = read(v.join("Office/Office.md"));
    assert!(root.starts_with("---\ndokuwiki: \"start\"\ntags:\n  - \"office\"\n  - \"welcome\"\n---\n\n# Office wiki\n"), "{root}");
    assert!(root.contains("[[Office/printers/printers]]") && root.contains("[[Office/it/network|the network]]"), "{root}");
    // properties from data/meta, a callout, the media of the media folder
    let printers = read(v.join("Office/printers/printers.md"));
    assert!(printers.contains("dokuwiki: \"printers:start\"\ncreated: 2023-11-14\nmodified: 2024-03-09\nauthor: \"bob\"\n"), "{printers}");
    assert!(printers.contains("> [!tip]\n> Restart the printer first.\n"), "{printers}");
    assert!(printers.contains(&format!("![[{media_dir}/printers-printer.png|100]]")) && printers.contains(&format!("[[{media_dir}/manual.pdf|PDF]]")), "{printers}");
    assert_eq!(std::fs::read(v.join(&media_dir).join("printers-printer.png")).unwrap(), b"PNG-BYTES");
    assert_eq!(std::fs::read(v.join(&media_dir).join("manual.pdf")).unwrap(), b"PDF-BYTES");
    // the table, the interwiki link, the unknown plugin tag and the link to a page that is not there
    let network = read(v.join("Office/it/network.md"));
    assert!(network.contains("| Host | Address |\n| --- | --- |\n| gate | 10.0.0.1 |\n"), "{network}");
    assert!(network.contains("[handbook](https://intranet.example.test/handbook)") && network.contains("<fancy>special</fancy>") && network.contains("```\nping gate\n```"), "{network}");
    // the report note
    let report = read(v.join("Office/DokuWiki import report.md"));
    assert!(report.contains("# DokuWiki import report") && report.contains("4 pages (2 of them folder notes)") && report.contains("2 media files"), "{report}");
    assert!(report.contains("<fancy> markup") && report.contains("[[Office/it/network|it:network]]"), "{report}");
    assert!(report.contains("`gone:page`") && report.contains("`fancy`, `wrap`"), "{report}");
    assert_eq!((plan.report.pages, plan.report.folder_notes, plan.report.media), (4, 2, 2));
    // the staging folder is gone, and so is the unpacked archive
    assert!(!v.join(".shale/import-stage").exists());
}

// spec: IMP-088
#[test]
fn imp_088_a_folder_is_read_in_place_and_data_may_be_the_top_of_a_tar_without_conf() {
    let d = TestDir::new("doku-import-folder");
    let v = vault(&d);
    // the DokuWiki folder itself
    write_tree(&d.join("src"), &wiki_files(""));
    let by_folder = plan(&d.join("src"), &v, Path::new("Wiki/Old")).unwrap();
    assert_eq!(by_folder.report.pages, 4);
    // a tar of data/ alone: no conf/, so the defaults are said in the report
    let only_data: Vec<(String, Vec<u8>)> = wiki_files("").into_iter().filter(|(p, _)| p.starts_with("data/")).map(|(p, b)| (p.strip_prefix("data/").unwrap().to_string(), b)).collect();
    std::fs::write(d.join("data.tar"), plain_tar(&only_data)).unwrap();
    let by_tar = plan(&d.join("data.tar"), &v, Path::new("Wiki/Old")).unwrap();
    assert_eq!(by_tar.report.pages, 4);
    assert!(by_tar.report.notes.iter().any(|n| n.contains("no conf/local.php")), "{:?}", by_tar.report.notes);
    // the folder is made below an existing parent, or the parent is made
    write(&by_tar, &v).unwrap();
    assert!(v.join("Wiki/Old/Old.md").is_file());
    // a folder with no DokuWiki in it
    std::fs::create_dir_all(d.join("empty/stuff")).unwrap();
    assert!(plan(&d.join("empty"), &v, Path::new("X")).unwrap_err().contains("no DokuWiki found"));
}

// spec: IMP-089
#[test]
fn imp_089_a_hostile_tar_is_refused_whole_and_nothing_is_written() {
    let d = TestDir::new("doku-import-hostile");
    let v = vault(&d);
    let good = ("data/pages/a.txt", b'0', b"text".as_slice());
    for (name, kind) in [
        ("../escape.txt", b'0'),
        ("data/../../escape.txt", b'0'),
        ("/etc/escape.txt", b'0'),
        ("C:/escape.txt", b'0'),
        ("data/pages/link", b'2'),
        ("data/pages/hard", b'1'),
        ("data/pages/dev", b'3'),
        ("data/pages/blk", b'4'),
        ("data/pages/fifo", b'6'),
    ] {
        let mut entries = vec![tar_entry(good.0, good.1, good.2), tar_entry(name, kind, b"x")];
        let mut tar: Vec<u8> = entries.drain(..).flatten().collect();
        tar.extend(vec![0u8; 1024]);
        let file = d.join("hostile.tar");
        std::fs::write(&file, &tar).unwrap();
        let e = plan(&file, &v, Path::new("Wiki")).err().unwrap_or_else(|| panic!("{name} ({kind}) was accepted"));
        assert!(e.contains("refused") || e.contains("damaged"), "{name}: {e}");
        assert!(!v.join("Wiki").exists() && !d.join("escape.txt").exists() && !d.join("../escape.txt").exists(), "{name}");
    }
    // a name twice
    let mut dup: Vec<u8> = [tar_entry("data/pages/a.txt", b'0', b"1"), tar_entry("data/pages/a.txt", b'0', b"2")].concat();
    dup.extend(vec![0u8; 1024]);
    std::fs::write(d.join("dup.tar"), dup).unwrap();
    assert!(plan(&d.join("dup.tar"), &v, Path::new("Wiki")).unwrap_err().contains("twice"));
    // no archive at all
    std::fs::write(d.join("random.bin"), b"not an archive").unwrap();
    assert!(plan(&d.join("random.bin"), &v, Path::new("Wiki")).unwrap_err().contains("neither a zip"));
    // a missing source, and a folder that is already in the vault
    assert!(plan(&d.join("nothing"), &v, Path::new("Wiki")).is_err());
    std::fs::create_dir_all(v.join("Taken")).unwrap();
    write_tree(&d.join("src"), &wiki_files(""));
    assert!(plan(&d.join("src"), &v, Path::new("Taken")).unwrap_err().contains("in the vault already"));
    assert!(plan(&d.join("src"), &v, Path::new("")).unwrap_err().contains("folder of its own"));
}

// spec: IMP-089
#[cfg(unix)]
#[test]
fn imp_089_a_folder_with_a_link_in_it_is_refused() {
    let d = TestDir::new("doku-import-link");
    let v = vault(&d);
    write_tree(&d.join("src"), &wiki_files(""));
    std::os::unix::fs::symlink("/etc", d.join("src/data/media/etc")).unwrap();
    let e = plan(&d.join("src"), &v, Path::new("Wiki")).expect_err("a link is refused");
    assert!(e.contains("link or a special file"), "{e}");
    // and the source itself may not be a link
    std::os::unix::fs::symlink(d.join("src/data"), d.join("data-link")).unwrap();
    assert!(plan(&d.join("data-link"), &v, Path::new("Wiki")).expect_err("refused").contains("is a link"));
}

// spec: IMP-089
#[test]
fn imp_089_a_page_that_is_too_big_and_a_name_that_makes_no_id_are_left_out_and_said() {
    let d = TestDir::new("doku-import-bounds");
    let v = vault(&d);
    let mut files = wiki_files("");
    files.push(("data/pages/huge.txt".into(), vec![b'x'; (source::MAX_PAGE_BYTES + 1) as usize]));
    files.push(("data/pages/a%3ab.txt".into(), b"a colon in a name".to_vec()));
    files.push(("data/pages/notes.txt~".into(), b"a backup file".to_vec()));
    write_tree(&d.join("src"), &files);
    let p = plan(&d.join("src"), &v, Path::new("Wiki")).unwrap();
    assert_eq!(p.report.pages, 4);
    assert!(p.report.notes.iter().any(|n| n.contains("page huge") && n.contains("left out")), "{:?}", p.report.notes);
    assert!(p.report.notes.iter().any(|n| n.contains("makes no page id")), "{:?}", p.report.notes);
}

// spec: IMP-090
#[test]
fn imp_090_the_settings_of_local_php_decide_how_names_are_read() {
    let (n, notes) = Names::from_local_php("<?php\n$conf['fnencode'] = 'utf-8';\n$conf[\"start\"] = \"home\";\n$conf['deaccent'] = 2;\n$conf['sepchar'] = '-';\n// $conf['start'] = 'no';\n");
    assert_eq!((n.fnencode, n.start.as_str(), n.deaccent, n.sepchar), (FnEncode::Utf8, "home", 2, '-'));
    assert!(notes.is_empty());
    let (safe, notes) = Names::from_local_php("$conf['fnencode'] = 'safe';\n$conf['start'] = '../x';\n$conf['deaccent'] = 9;\n");
    assert_eq!((safe.fnencode, safe.start.as_str(), safe.deaccent), (FnEncode::Url, "start", 1), "bad values keep the defaults");
    assert!(notes[0].contains("safe"));
    // url names are decoded, utf-8 names are not
    let url = Names::default();
    assert_eq!(url.id_of(&["printers", "setup_%c3%bcber"]).as_deref(), Some("printers:setup_über"));
    assert_eq!(n.id_of(&["setup_%c3%bcber"]).as_deref(), Some("setup_%c3%bcber"));
    assert_eq!(n.id_of(&["setup_über"]).as_deref(), Some("setup_über"));
    // a name that makes no id: a colon, a slash or a control character after decoding
    assert_eq!(url.id_of(&["a%3ab"]), None);
    assert_eq!(url.id_of(&["a%2fb"]), None);
    assert_eq!(url.id_of(&["a%00b"]), None);
    assert_eq!(url.id_of(&[]), None);
}

// spec: IMP-090
#[test]
fn imp_090_a_typed_link_target_is_cleaned_the_way_dokuwiki_cleans_it() {
    let mut n = Names::default();
    assert_eq!(n.clean_id("Wiki:Über Uns!"), "wiki:uber_uns");
    assert_eq!(n.clean_id(":Top:Level Page:"), ":top:level_page:");
    assert_eq!(n.clean_id("a   b__c"), "a_b_c");
    assert_eq!(n.clean_id("ns::double"), "ns:double");
    n.deaccent = 2;
    assert_eq!(n.clean_id("Über Größe"), "ueber_groesse");
    n.deaccent = 0;
    assert_eq!(n.clean_id("Über"), "über");
}

// spec: IMP-090, IMP-093
#[test]
fn imp_090_relative_targets_resolve_from_the_namespace_of_the_page() {
    let r = |cur: &str, t: &str| resolve_id(cur, t);
    assert_eq!(r("a:b:c", "d").as_deref(), Some("a:b:d"));
    assert_eq!(r("c", "d").as_deref(), Some("d"));
    assert_eq!(r("a:b:c", ":d:e").as_deref(), Some("d:e"));
    assert_eq!(r("a:b:c", "d:e").as_deref(), Some("a:b:d:e"), "`ns:page` is relative to the namespace of the page");
    assert_eq!(r("c", "d:e").as_deref(), Some("d:e"));
    assert_eq!(r("a:b:c", ".:d").as_deref(), Some("a:b:d"));
    assert_eq!(r("a:b:c", ".d").as_deref(), Some("a:b:d"));
    assert_eq!(r("a:b:c", "..:d").as_deref(), Some("a:d"));
    assert_eq!(r("a:b:c", "..:..:d:e").as_deref(), Some("d:e"));
    assert_eq!(r("a:b:c", "..:..:..:d"), None);
    assert_eq!(r("a:b:c", ".:").as_deref(), Some("a:b:"));
    assert_eq!(r("a:b:c", "x:").as_deref(), Some("a:b:x:"));
    assert_eq!(r("a:b:c", ":x:").as_deref(), Some("x:"));
}

// spec: IMP-090
#[test]
fn imp_090_start_pages_are_folder_notes_names_are_portable_and_a_clash_gets_a_number() {
    let ids: Vec<String> = ["start", "wiki:start", "wiki:wiki", "wiki:page", "wiki:con", "aux:x", "wiki:trailing.", "docs:docs"].iter().map(|s| s.to_string()).collect();
    let (paths, changed) = note_paths(&ids, "start", "Import");
    assert_eq!(paths["start"], "Import");
    assert_eq!(paths["wiki:start"], "wiki/wiki", "`start` is the folder note");
    assert_eq!(paths["wiki:wiki"], "wiki/wiki 2", "the page named like the namespace comes second");
    assert_eq!(paths["docs:docs"], "docs/docs", "named like the namespace: a start page when there is no `start`");
    assert_eq!(paths["wiki:page"], "wiki/page");
    assert_eq!(paths["wiki:con"], "wiki/_con", "a reserved name of Windows");
    assert_eq!(paths["aux:x"], "_aux/x");
    assert_eq!(paths["wiki:trailing."], "wiki/trailing");
    let said: Vec<&str> = changed.iter().map(|(id, _)| id.as_str()).collect();
    assert!(said.contains(&"wiki:wiki") && said.contains(&"wiki:con") && said.contains(&"aux:x") && said.contains(&"wiki:trailing."), "{said:?}");
    assert!(!said.contains(&"wiki:start") && !said.contains(&"docs:docs") && !said.contains(&"wiki:page"), "{said:?}");
    assert!(is_start("a:b:start", "start") && is_start("a:b:b", "start") && is_start("start", "start") && !is_start("a:b:c", "start"));
    assert_eq!(file_name("a<b>c:d?"), "a_b_c_d_");
    assert_eq!(file_name("..."), "_");
}

// spec: IMP-094, IMP-098
#[test]
fn imp_098_nothing_that_is_there_is_replaced_and_a_media_name_in_use_is_numbered() {
    let d = TestDir::new("doku-import-keep");
    let v = vault(&d);
    write_tree(&d.join("src"), &wiki_files(""));
    let media_dir = today_media_dir(&v);
    std::fs::create_dir_all(v.join(&media_dir)).unwrap();
    std::fs::write(v.join(&media_dir).join("manual.pdf"), "MINE").unwrap();
    let p = plan(&d.join("src"), &v, Path::new("Office")).unwrap();
    write(&p, &v).unwrap();
    assert_eq!(read(v.join(&media_dir).join("manual.pdf")), "MINE", "an existing file is kept");
    assert_eq!(read(v.join(&media_dir).join("manual 2.pdf")), "PDF-BYTES");
    assert!(read(v.join("Office/printers/printers.md")).contains("manual 2.pdf|PDF]]"));
    // a second import into the same folder is refused before anything is read
    assert!(plan(&d.join("src"), &v, Path::new("Office")).unwrap_err().contains("in the vault already"));
}

// spec: IMP-098
#[test]
fn imp_098_a_failed_write_leaves_the_vault_as_it_was() {
    let d = TestDir::new("doku-import-rollback");
    let v = vault(&d);
    write_tree(&d.join("src"), &wiki_files(""));
    let p = plan(&d.join("src"), &v, Path::new("Office")).unwrap();
    // the media folder of the plan is below a file: placing the first media file fails after the notes were put in place
    let media_dir = today_media_dir(&v);
    let top = media_dir.split('/').next().unwrap().to_string();
    std::fs::write(v.join(&top), "a file where the media folder should be").unwrap();
    let e = write(&p, &v).unwrap_err();
    assert!(e.contains("nothing was imported"), "{e}");
    assert!(!v.join("Office").exists(), "the notes that were put in place are removed again");
    assert_eq!(read(v.join(&top)), "a file where the media folder should be");
    assert!(!v.join(".shale/import-stage").exists());
}

// spec: SEC-047, SEC-056, SEC-079
#[test]
fn sec_056_a_linked_media_folder_gets_no_file_and_the_import_is_rolled_back() {
    let d = TestDir::new("doku-import-link");
    let v = vault(&d);
    write_tree(&d.join("src"), &wiki_files(""));
    let p = plan(&d.join("src"), &v, Path::new("Office")).unwrap();
    let outside = d.join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    let top = today_media_dir(&v).split('/').next().unwrap().to_string();
    if !crate::test_links::link_dir(&outside, &v.join(&top)) {
        return;
    }
    let e = write(&p, &v).unwrap_err();
    assert!(e.contains("nothing was imported"), "{e}");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing reached the folder behind the link");
    assert!(!v.join("Office").exists());
}
