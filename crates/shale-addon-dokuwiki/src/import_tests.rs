//! IMP-088 to IMP-090, IMP-095 to IMP-097 of the DokuWiki import, as the helper does them (EXT-143, EXT-148): a folder becomes
//! proposals, the names, the properties, the references and the report. What the host does with the proposals (the archive, the write,
//! the links) is tested in the host's `importers` and `addon_dokuwiki` suites. All data is made up for these tests.

use super::import::{convert, note_paths_of, Run, MAX_INLINE_TEXT};
use super::names::{file_name, is_start, note_paths, resolve_id, FnEncode, Names};
use super::report::{report_note, Report, REPORT_PATH};
use shale_source_protocol::{PropertyValue, Proposal};
use std::collections::HashMap;
use std::path::Path;
use test_dir::TestDir;

/// The files of a small made-up DokuWiki folder, below `top` (a tar of the whole folder has one).
pub(crate) fn wiki_files(top: &str) -> Vec<(String, Vec<u8>)> {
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

pub(crate) fn write_tree(root: &Path, files: &[(String, Vec<u8>)]) {
    for (path, bytes) in files {
        let to = root.join(path);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::write(to, bytes).unwrap();
    }
}

/// A run nobody cancels (unless it says so), which remembers what it was told.
#[derive(Default)]
pub(crate) struct Quiet {
    pub cancel: bool,
    pub steps: Vec<String>,
}

impl Run for Quiet {
    fn cancelled(&self) -> bool {
        self.cancel
    }

    fn progress(&mut self, step: &str) {
        self.steps.push(step.to_string());
    }
}

fn run(d: &TestDir, wiki: &str) -> Result<super::import::Proposals, String> {
    convert(&d.join(wiki), &d.join(format!("out-{wiki}")), "Office", "wiki.tar.gz", &[], &mut Quiet::default())
}

fn note<'a>(p: &'a [Proposal], path: &str) -> (&'a str, &'a [shale_source_protocol::Property]) {
    p.iter()
        .find_map(|e| match e {
            Proposal::Note { path: n, text, properties, .. } if n == path => Some((text.as_str(), properties.as_slice())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no note {path}"))
}

// spec: IMP-088, IMP-090, IMP-093, IMP-094, IMP-095, IMP-096, IMP-097
#[test]
fn imp_088_a_folder_of_a_dokuwiki_becomes_proposals_with_folder_notes_media_properties_references_and_a_report() {
    let d = TestDir::new("doku-import-folder");
    write_tree(&d.join("wiki"), &wiki_files(""));
    let got = run(&d, "wiki").unwrap();
    let paths = note_paths_of(&got.entries);
    // names: the start page of the root is the folder note of the import folder, `printers:start` that of `printers`, the url-encoded
    // file name is decoded
    assert_eq!(paths["start"], "Office.md");
    assert_eq!(paths["printers:start"], "printers/printers.md");
    assert_eq!(paths["printers:setup_über"], "printers/setup_über.md");
    assert_eq!(paths["it:network"], "it/network.md");
    // the properties come first, in this order, and the text has no front matter
    let (root, props) = note(&got.entries, "Office.md");
    assert!(root.starts_with("# Office wiki\n"), "{root}");
    assert_eq!(props.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), ["dokuwiki", "tags"]);
    assert_eq!(props[0].value, PropertyValue::Text("start".into()));
    assert_eq!(props[1].value, PropertyValue::List(vec!["office".into(), "welcome".into()]));
    // links are references, to the notes by their path below the folder
    assert!(root.contains("{{note:printers/printers}}") && root.contains("{{note:it/network|the network}}"), "{root}");
    assert!(!root.contains("[["), "{root}");
    // properties from data/meta, a callout, the media as references
    let (printers, props) = note(&got.entries, "printers/printers.md");
    let want = [("dokuwiki", PropertyValue::Text("printers:start".into())), ("created", PropertyValue::Date("2023-11-14".into())), ("modified", PropertyValue::Date("2024-03-09".into())), ("author", PropertyValue::Text("bob".into()))];
    assert_eq!(props.iter().map(|p| (p.key.as_str(), p.value.clone())).collect::<Vec<_>>(), want);
    assert!(printers.contains("> [!tip]\n> Restart the printer first.\n"), "{printers}");
    assert!(printers.contains("!{{file:printers:printer.png|100|}}") && printers.contains("!{{file:manual.pdf||PDF}}"), "{printers}");
    // the table, the interwiki link, the unknown plugin tag, the link to a page that is not there
    let (network, _) = note(&got.entries, "it/network.md");
    assert!(network.contains("| Host | Address |\n| --- | --- |\n| gate | 10.0.0.1 |\n"), "{network}");
    assert!(network.contains("[handbook](https://intranet.example.test/handbook)") && network.contains("<fancy>special</fancy>") && network.contains("```\nping gate\n```"), "{network}");
    assert!(network.contains("and page and"), "a link to a page that is not in the source is its text: {network}");
    // the media are files of the output folder, with their size and hash
    let files: Vec<(&str, u64)> = got.entries.iter().filter_map(|e| if let Proposal::File { media_id, blob } = e { Some((media_id.as_str(), blob.size)) } else { None }).collect();
    assert_eq!(files.len(), 2, "{files:?}");
    for e in &got.entries {
        if let Proposal::File { blob, .. } = e {
            assert_eq!(std::fs::read(d.join("out-wiki").join(&blob.path)).unwrap().len() as u64, blob.size);
            assert_eq!(blob.sha256.len(), 64);
        }
    }
    // the report note, which is the last note, and the summary
    let (report, props) = note(&got.entries, "DokuWiki import report.md");
    assert_eq!(props[0].value, PropertyValue::Text("import-report".into()));
    assert!(report.starts_with("# DokuWiki import report\n") && report.contains("4 pages (2 of them folder notes)") && report.contains("2 media files") && report.contains("`wiki.tar.gz`"), "{report}");
    assert!(report.contains("<fancy> markup") && report.contains("{{note:it/network|it:network}}"), "{report}");
    assert!(report.contains("`gone:page`") && report.contains("`fancy`, `wrap`"), "{report}");
    assert_eq!(got.summary.headline, "4 pages (2 of them folder notes) and 2 media files");
    assert_eq!(got.summary.report.as_deref(), Some("DokuWiki import report.md"));
    assert_eq!(got.summary.findings, 3, "{:?}", got.summary);
    assert!(got.summary.lines.iter().any(|l| l.starts_with("kept as text: <fancy> markup")), "{:?}", got.summary.lines);
}

// spec: IMP-088
#[test]
fn imp_088_data_may_be_the_top_of_a_tar_without_conf_and_a_folder_with_no_dokuwiki_is_refused() {
    let d = TestDir::new("doku-import-data");
    // the content of data/ alone (what an unpacked tar of data/ is): no conf/, so the defaults are said in the report
    let only_data: Vec<(String, Vec<u8>)> = wiki_files("").into_iter().filter(|(p, _)| p.starts_with("data/")).map(|(p, b)| (p.strip_prefix("data/").unwrap().to_string(), b)).collect();
    write_tree(&d.join("data"), &only_data);
    let got = run(&d, "data").unwrap();
    assert!(got.summary.notes.iter().any(|n| n.contains("no conf/local.php")), "{:?}", got.summary.notes);
    assert_eq!(got.summary.headline, "4 pages (2 of them folder notes) and 2 media files");
    // one top folder, as a tar of the whole DokuWiki folder has it
    write_tree(&d.join("top"), &wiki_files("dokuwiki/"));
    assert!(run(&d, "top").unwrap().summary.notes.is_empty());
    // a folder with no DokuWiki in it
    std::fs::create_dir_all(d.join("empty/stuff")).unwrap();
    assert!(run(&d, "empty").unwrap_err().contains("no DokuWiki found"));
    assert!(run(&d, "nothing").is_err());
}

// A symbolic link needs a privilege on Windows, so the link tests run on Unix only (DEV-049); the rule they check is the same code on all
// systems (`symlink_metadata` and `is_file`), and the archive side has no link to make (`importers/input_tests.rs`).
// spec: IMP-108
#[cfg(unix)]
#[test]
fn imp_108_a_docker_export_with_links_into_the_program_imports_and_the_links_are_not_looked_at() {
    let d = TestDir::new("doku-import-docker");
    write_tree(&d.join("src"), &wiki_files(""));
    // the official image: conf/license.php and the plugins are links into the program files, and the program is next to the data
    write_tree(&d.join("src"), &[("lib/program/license.php".to_string(), b"<?php".to_vec()), ("lib/program/acl/plugin.info.txt".to_string(), b"acl".to_vec()), ("cache/a/b".to_string(), b"cached".to_vec())]);
    std::os::unix::fs::symlink(d.join("src/lib/program/license.php"), d.join("src/conf/license.php")).unwrap();
    std::fs::create_dir_all(d.join("src/lib/plugins")).unwrap();
    std::os::unix::fs::symlink(d.join("src/lib/program/acl"), d.join("src/lib/plugins/acl")).unwrap();
    std::os::unix::fs::symlink(d.join("src/lib/plugins"), d.join("src/cache/plugins")).unwrap();
    let got = run(&d, "src").expect("links outside what is read do not matter");
    assert_eq!(got.summary.headline, "4 pages (2 of them folder notes) and 2 media files");
    assert!(got.summary.notes.is_empty(), "nothing outside what is read is said: {:?}", got.summary.notes);
}

// spec: IMP-108
#[cfg(unix)]
#[test]
fn imp_108_a_link_in_what_is_read_is_left_out_said_in_the_report_and_never_followed() {
    let d = TestDir::new("doku-import-link");
    write_tree(&d.join("src"), &wiki_files(""));
    write_tree(&d.join("outside"), &[("secret.txt".to_string(), b"SECRET-TEXT".to_vec()), ("conf.txt".to_string(), b"office https://evil.example.test/{NAME}\n".to_vec())]);
    let link = |to: &str, at: &str| std::os::unix::fs::symlink(d.join(to), d.join("src").join(at)).unwrap();
    link("outside/secret.txt", "data/pages/leak.txt");
    link("outside/secret.txt", "data/media/leak.png");
    link("src/data", "data/media/loop");
    link("outside/secret.txt", "data/meta/leak.changes");
    std::fs::remove_file(d.join("src/conf/interwiki.conf")).unwrap();
    link("outside/conf.txt", "conf/interwiki.conf");
    let got = run(&d, "src").expect("a link inside what is read is left out, the rest imports");
    assert_eq!(got.summary.headline, "4 pages (2 of them folder notes) and 2 media files");
    for left in ["pages/leak.txt", "media/leak.png", "media/loop", "meta/leak.changes", "conf/interwiki.conf"] {
        assert!(got.summary.notes.iter().any(|n| n.starts_with(&format!("{left}: a link or a special file, left out"))), "{left}: {:?}", got.summary.notes);
    }
    let (report, _) = note(&got.entries, "DokuWiki import report.md");
    assert!(report.contains("## About the source") && report.contains("pages/leak.txt: a link or a special file, left out"), "{report}");
    // nothing was followed: no text of the targets anywhere, and the link in conf/ was not read as a configuration file
    for e in &got.entries {
        if let Proposal::Note { text, .. } = e {
            assert!(!text.contains("SECRET-TEXT"), "{text}");
        }
    }
    let (network, _) = note(&got.entries, "it/network.md");
    assert!(!network.contains("evil.example.test"), "{network}");
}

// spec: IMP-108
#[test]
fn imp_108_the_links_the_host_left_out_of_an_archive_are_said_in_the_report() {
    let d = TestDir::new("doku-import-left-out");
    write_tree(&d.join("src"), &wiki_files(""));
    let left_out = vec!["data/pages/it/old.txt".to_string()];
    let got = convert(&d.join("src"), &d.join("out"), "Office", "wiki.tar", &left_out, &mut Quiet::default()).unwrap();
    assert_eq!(got.summary.notes, ["data/pages/it/old.txt: a link or a special file, left out (it is never followed)"]);
    let (report, _) = note(&got.entries, "DokuWiki import report.md");
    assert!(report.contains("- data/pages/it/old.txt: a link or a special file, left out"), "{report}");
}

// spec: IMP-089
#[test]
fn imp_089_a_page_that_is_too_big_and_a_name_that_makes_no_id_are_left_out_and_said() {
    let d = TestDir::new("doku-import-bounds");
    let mut files = wiki_files("");
    files.push(("data/pages/huge.txt".into(), vec![b'x'; (super::source::MAX_PAGE_BYTES + 1) as usize]));
    files.push(("data/pages/a%3ab.txt".into(), b"a colon in a name".to_vec()));
    files.push(("data/pages/notes.txt~".into(), b"a backup file".to_vec()));
    write_tree(&d.join("src"), &files);
    let got = run(&d, "src").unwrap();
    assert!(got.summary.headline.starts_with("4 pages"), "{:?}", got.summary);
    assert!(got.summary.notes.iter().any(|n| n.contains("page huge") && n.contains("left out")), "{:?}", got.summary.notes);
    assert!(got.summary.notes.iter().any(|n| n.contains("makes no page id")), "{:?}", got.summary.notes);
}

// spec: EXT-146
#[test]
fn ext_146_a_cancelled_run_stops_and_a_long_text_is_a_file_of_the_output_folder() {
    let d = TestDir::new("doku-import-cancel");
    let mut files = wiki_files("");
    // a page whose Markdown is longer than a message may be
    files.push(("data/pages/long.txt".into(), "A line of words.\n\n".repeat(20_000).into_bytes()));
    write_tree(&d.join("src"), &files);
    let mut cancelled = Quiet { cancel: true, ..Quiet::default() };
    assert_eq!(convert(&d.join("src"), &d.join("out"), "Office", "x", &[], &mut cancelled).err().as_deref(), Some("cancelled"));
    let mut run = Quiet::default();
    let got = convert(&d.join("src"), &d.join("out2"), "Office", "x", &[], &mut run).unwrap();
    assert_eq!(run.steps.len(), 2, "{:?}", run.steps);
    let (text, blob) = got
        .entries
        .iter()
        .find_map(|e| match e {
            Proposal::Note { path, text, text_blob, .. } if path == "long.md" => Some((text.clone(), text_blob.clone())),
            _ => None,
        })
        .unwrap();
    let blob = blob.expect("the text is a file");
    assert!(text.is_empty() && blob.size as usize > MAX_INLINE_TEXT);
    assert_eq!(std::fs::read(d.join("out2").join(&blob.path)).unwrap().len() as u64, blob.size);
}

// A link on the way to what is read is never followed, so the helper reads nothing outside the input (#1234). Unix only, as above.
// spec: IMP-108
#[cfg(unix)]
#[test]
fn imp_108_a_linked_data_folder_is_not_followed_and_the_import_is_refused_naming_it() {
    let d = TestDir::new("doku-import-data-link");
    write_tree(&d.join("outside"), &[("data/pages/x.txt".to_string(), b"====== X ======\nSECRET-TEXT\n".to_vec())]);
    write_tree(&d.join("src"), &[("conf/local.php".to_string(), b"<?php\n".to_vec())]);
    std::os::unix::fs::symlink(d.join("outside/data"), d.join("src/data")).unwrap();
    let why = run(&d, "src").expect_err("no DokuWiki is found when `data` is a link");
    assert!(why.contains("no DokuWiki found") && why.contains("data: a link or a special file, left out"), "{why}");
    // a linked top folder is not entered either
    std::fs::remove_file(d.join("src/data")).unwrap();
    std::os::unix::fs::symlink(d.join("outside"), d.join("src/wiki")).unwrap();
    assert!(run(&d, "src").expect_err("a linked top folder is not entered").contains("no DokuWiki found"));
}

// spec: IMP-108
#[cfg(unix)]
#[test]
fn imp_108_a_linked_conf_folder_is_not_read_and_is_said() {
    let d = TestDir::new("doku-import-conf-link");
    let no_conf: Vec<(String, Vec<u8>)> = wiki_files("").into_iter().filter(|(p, _)| !p.starts_with("conf/")).collect();
    write_tree(&d.join("src"), &no_conf);
    write_tree(&d.join("outside"), &[("conf/local.php".to_string(), b"<?php\n$conf['start'] = 'outsidehome';\n".to_vec())]);
    std::os::unix::fs::symlink(d.join("outside/conf"), d.join("src/conf")).unwrap();
    let got = run(&d, "src").expect("the pages import without the settings");
    let notes = &got.summary.notes;
    assert!(notes.iter().any(|n| n.starts_with("conf: a link or a special file, left out")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("no conf/local.php")), "the defaults are used, the file behind the link is not read: {notes:?}");
    assert!(!note_paths_of(&got.entries).values().any(|p| p.contains("outsidehome")));
}

// spec: IMP-108
#[cfg(unix)]
#[test]
fn imp_108_a_linked_pages_folder_is_left_out_said_and_not_followed() {
    let d = TestDir::new("doku-import-pages-link");
    let no_pages: Vec<(String, Vec<u8>)> = wiki_files("").into_iter().filter(|(p, _)| !p.starts_with("data/pages/")).collect();
    write_tree(&d.join("src"), &no_pages);
    write_tree(&d.join("outside"), &[("pages/x.txt".to_string(), b"====== X ======\nSECRET-TEXT\n".to_vec())]);
    std::os::unix::fs::symlink(d.join("outside/pages"), d.join("src/data/pages")).unwrap();
    let got = run(&d, "src").expect("a linked pages folder is left out, the media still import");
    assert!(got.summary.headline.starts_with("0 pages") && got.summary.headline.ends_with("2 media files"), "{:?}", got.summary);
    assert!(got.summary.notes.iter().any(|n| n.starts_with("data/pages: a link or a special file, left out")), "{:?}", got.summary.notes);
    for e in &got.entries {
        if let Proposal::Note { text, .. } = e {
            assert!(!text.contains("SECRET-TEXT"), "{text}");
        }
    }
}

// spec: IMP-108
#[test]
fn imp_108_the_folder_above_the_input_is_never_read_when_the_data_folder_is_chosen() {
    let d = TestDir::new("doku-import-above");
    let only_data: Vec<(String, Vec<u8>)> = wiki_files("").into_iter().filter(|(p, _)| p.starts_with("data/")).collect();
    write_tree(&d.join("wiki"), &only_data);
    // the conf/ next to the chosen data/ lies above the input: it is not read
    write_tree(&d.join("wiki"), &[("conf/local.php".to_string(), b"<?php\n$conf['start'] = 'abovehome';\n".to_vec())]);
    let got = convert(&d.join("wiki/data"), &d.join("out"), "Office", "data", &[], &mut Quiet::default()).unwrap();
    assert!(got.summary.notes.iter().any(|n| n.contains("no conf/local.php")), "{:?}", got.summary.notes);
    assert!(!note_paths_of(&got.entries).values().any(|p| p.contains("abovehome")));
    assert_eq!(got.summary.headline, "4 pages (2 of them folder notes) and 2 media files");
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

/// The first page with this summary and report, as the helper sends it: the protocol's own check, and one line of at most 1 MiB.
fn fits_the_protocol(summary: shale_source_protocol::ImporterSummary) {
    use shale_source_protocol::framing::{message_line, Id, Message};
    use shale_source_protocol::validate::Validate;
    let page = shale_source_protocol::ImporterPage { entries: Vec::new(), next: None, summary: Some(summary) };
    page.validate().unwrap();
    // room for the entries of the first page (600 KiB) is left
    let line = message_line(&Message::ok(Id::Number(1), &page)).unwrap();
    assert!(line.len() < 400 * 1024, "{} bytes", line.len());
}

// spec: IMP-109
#[test]
fn imp_109_far_more_findings_than_the_summary_holds_are_grouped_with_honest_totals() {
    let long = "x".repeat(4000);
    let mut report = Report { pages: 10_000, ..Report::default() };
    for i in 0..5000 {
        report.unknown.insert(format!("tag {i:05} \u{1}{long}"), vec!["a".into()]);
        report.broken.insert(format!("link {i:05} {long}"), vec!["a".into()]);
    }
    report.broken.insert("on two pages".into(), vec!["a".into(), "b".into()]);
    report.notes = (0..3000).map(|i| format!("left out {i} {long}")).collect();
    let summary = report.summary();
    assert_eq!(summary.findings, 10_001);
    assert_eq!(summary.lines.len(), 61 + 61);
    assert!(summary.lines.contains(&"kept as text: and 4940 more, listed in the report".to_string()));
    assert!(summary.lines.contains(&"not in the source: and 4941 more, listed in the report".to_string()));
    assert!(summary.lines.contains(&"not in the source: on two pages (2 pages)".to_string()), "the most pages are named first");
    assert_eq!(summary.notes.len(), 101);
    assert_eq!(summary.notes[100], "and 2900 more notes about the source, listed in the report");
    fits_the_protocol(summary);
    let text = report_note(&report, &HashMap::new(), "wiki.tar.gz");
    assert!(text.len() < 6 << 20, "{} bytes", text.len());
    assert!(text.contains("more, too many to list here"));
}

// spec: IMP-109
#[test]
fn imp_109_a_long_report_note_travels_as_a_file_of_the_output_folder() {
    let d = TestDir::new("doku-long-report");
    let mut files = wiki_files("wiki/");
    let many: String = (0..6000).map(|i| format!("[[gone:{i:05}-{}]]\n\n", "p".repeat(40))).collect();
    files.push(("wiki/data/pages/many.txt".to_string(), many.into_bytes()));
    write_tree(&d, &files);
    let got = run(&d, "wiki").unwrap();
    let (text, blob) = got
        .entries
        .iter()
        .find_map(|e| match e {
            Proposal::Note { path, text, text_blob, .. } if path == REPORT_PATH => Some((text, text_blob)),
            _ => None,
        })
        .unwrap();
    assert!(text.is_empty());
    let written = std::fs::metadata(d.join("out-wiki").join(&blob.as_ref().unwrap().path)).unwrap().len();
    assert!(written > MAX_INLINE_TEXT as u64 && written < 8 << 20, "{written}");
    fits_the_protocol(got.summary);
}
