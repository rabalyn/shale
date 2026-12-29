//! EXT-145 (IMP-089, SEC-062): the input the person chose is checked and unpacked by the host, before the helper is started.

use super::input::{prepare, MAX_DEPTH};
use super::run::Stop;
use super::start::{start, Request};
use super::testkit::{tar_of, Kit, Quiet};
use crate::unpack_tests::{tar_entry, tar_gz};
use shale_source_protocol::ImporterDecl;
use std::path::Path;

fn decl() -> ImporterDecl {
    let m: shale_source_protocol::Manifest = toml::from_str(super::testkit::MANIFEST).unwrap();
    m.importers[0].clone()
}

fn run(kit: &Kit, source: &Path, folder: &str) -> Result<super::start::Done, Stop> {
    let importer = kit.importer();
    let request = Request { importer: &importer, source, vault_root: &kit.vault, folder: Path::new(folder), dry_run: false };
    start(&kit.system.world(), &request, &mut Quiet::default())
}

// spec: EXT-145, IMP-089
#[test]
fn ext_145_a_hostile_tar_is_refused_whole_before_the_helper_starts() {
    let kit = Kit::new("hostile-tar");
    let good = tar_entry("data/pages/a.txt", b'0', b"text");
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
        let mut tar: Vec<u8> = [good.clone(), tar_entry(name, kind, b"x")].concat();
        tar.extend(vec![0u8; 1024]);
        let file = kit.dir.join("hostile.tar");
        std::fs::write(&file, &tar).unwrap();
        let Err(Stop::Failed(why)) = run(&kit, &file, "Wiki") else { panic!("{name} ({kind}) was accepted") };
        assert!(why.contains("refused") || why.contains("damaged"), "{name}: {why}");
        assert!(kit.made.lock().unwrap().is_empty(), "{name}: the helper was started");
        assert!(!kit.vault.join("Wiki").exists() && !kit.dir.join("escape.txt").exists(), "{name}");
    }
    // a name twice
    let mut dup: Vec<u8> = [tar_entry("data/pages/a.txt", b'0', b"1"), tar_entry("data/pages/a.txt", b'0', b"2")].concat();
    dup.extend(vec![0u8; 1024]);
    std::fs::write(kit.dir.join("dup.tar"), dup).unwrap();
    assert!(matches!(run(&kit, &kit.dir.join("dup.tar"), "Wiki"), Err(Stop::Failed(why)) if why.contains("twice")));
    // not an archive at all, though its name says so
    std::fs::write(kit.dir.join("random.tar"), b"not an archive").unwrap();
    assert!(matches!(run(&kit, &kit.dir.join("random.tar"), "Wiki"), Err(Stop::Failed(why)) if why.contains("neither a zip")));
    assert!(kit.made.lock().unwrap().is_empty());
}

// spec: EXT-145, IMP-089
#[test]
fn ext_145_a_folder_with_a_link_or_a_special_file_or_too_deep_is_refused() {
    let kit = Kit::new("hostile-folder");
    let src = kit.dir.join("src");
    std::fs::create_dir_all(src.join("data")).unwrap();
    std::fs::write(src.join("data/a.txt"), "x").unwrap();
    prepare(&src, &decl(), &kit.system.temp).expect("a plain folder is taken");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc", src.join("data/etc")).unwrap();
        let e = prepare(&src, &decl(), &kit.system.temp).unwrap_err();
        assert!(e.contains("link or a special file"), "{e}");
        // the source itself may not be a link
        std::os::unix::fs::symlink(src.join("data"), kit.dir.join("data-link")).unwrap();
        assert!(prepare(&kit.dir.join("data-link"), &decl(), &kit.system.temp).unwrap_err().contains("is a link"));
        std::fs::remove_file(src.join("data/etc")).unwrap();
    }
    // too deep
    let deep = (0..=MAX_DEPTH + 1).fold(kit.dir.join("deep"), |p, i| p.join(format!("d{i}")));
    std::fs::create_dir_all(&deep).unwrap();
    assert!(prepare(&kit.dir.join("deep"), &decl(), &kit.system.temp).unwrap_err().contains("deep"));
    // nothing there
    assert!(prepare(&kit.dir.join("nothing"), &decl(), &kit.system.temp).is_err());
    assert!(kit.made.lock().unwrap().is_empty());
}

// spec: EXT-145
#[test]
fn ext_145_the_kind_of_input_is_the_one_the_manifest_declares() {
    let kit = Kit::new("kinds");
    let (mut folder_only, mut archive_only) = (decl(), decl());
    folder_only.input = shale_source_protocol::InputKind::Folder;
    archive_only.input = shale_source_protocol::InputKind::Archive;
    let src = kit.dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(kit.dir.join("wiki.tar"), tar_of(&[("a.txt", b"x")])).unwrap();
    std::fs::write(kit.dir.join("wiki.zip"), b"PK\x03\x04").unwrap();
    std::fs::write(kit.dir.join("wiki.tar.bz2"), b"x").unwrap();
    assert!(prepare(&src, &archive_only, &kit.system.temp).unwrap_err().contains("takes an archive"));
    assert!(prepare(&kit.dir.join("wiki.tar"), &folder_only, &kit.system.temp).unwrap_err().contains("takes a folder"));
    assert!(prepare(&kit.dir.join("wiki.tar.bz2"), &decl(), &kit.system.temp).unwrap_err().contains("is not an archive this importer takes"));
    assert!(prepare(&kit.dir.join("wiki.zip"), &decl(), &kit.system.temp).unwrap_err().contains("is not an archive this importer takes"));
    // a zip in the name of a tar is a zip, which no importer declares
    std::fs::write(kit.dir.join("sneaky.tar"), b"PK\x03\x04").unwrap();
    assert!(prepare(&kit.dir.join("sneaky.tar"), &decl(), &kit.system.temp).unwrap_err().contains("zip"));
    // a tar.gz and a tgz are unpacked
    let gz = tar_gz(&[tar_entry("wiki/data/pages/a.txt", b'0', b"text")]);
    for name in ["a.tar.gz", "b.tgz", "C.TAR.GZ"] {
        std::fs::write(kit.dir.join(name), &gz).unwrap();
        let got = prepare(&kit.dir.join(name), &decl(), &kit.system.temp).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(got.dir.join("wiki/data/pages/a.txt").is_file(), "{name}");
        assert_eq!(got.name, name);
    }
}

// spec: EXT-145, EXT-480
#[test]
fn ext_145_the_helper_gets_the_unpacked_folder_read_only_and_no_other_path() {
    let kit = Kit::new("input-handed");
    kit.script.proposes(vec![super::testkit::note("A.md", "text")]);
    std::fs::write(kit.dir.join("wiki.tar"), tar_of(&[("data/pages/a.txt", b"x")])).unwrap();
    run(&kit, &kit.dir.join("wiki.tar"), "Wiki").unwrap();
    let made = kit.made.lock().unwrap();
    assert_eq!(made.len(), 1);
    let input = made[0].input.clone().expect("the launcher is told the folder to open read-only");
    assert_eq!(made[0].caps, shale_source_protocol::Capabilities::default(), "no network, no program, no oauth, whatever the manifest says");
    let said = kit.script.runs.lock().unwrap()[0].clone();
    assert_eq!(Path::new(&said.input), input, "the helper is told the very folder the sandbox opens");
    assert!(input.starts_with(&kit.system.temp), "an archive is unpacked below the private temporary folders: {}", input.display());
    let outputs = if cfg!(windows) { kit.system.temp.clone() } else { crate::extension::launch::host_dir(&kit.system.data_root, "wiki") };
    assert!(Path::new(&said.output).starts_with(&outputs), "the output folder is in the core's own place, not the add-on's (EXT-480): {}", said.output);
    assert_eq!((said.folder_name.as_str(), said.source_name.as_str(), said.importer.as_str()), ("Wiki", "wiki.tar", "import"));
}

// spec: EXT-145
#[test]
fn ext_145_the_unpacked_folder_is_removed_after_an_error() {
    let kit = Kit::new("input-removed");
    std::fs::write(kit.dir.join("wiki.tar"), tar_of(&[("data/pages/a.txt", b"x")])).unwrap();
    // the helper refuses
    *kit.script.fail.lock().unwrap() = Some("it did not like it".into());
    let Err(Stop::Failed(why)) = run(&kit, &kit.dir.join("wiki.tar"), "Wiki") else { panic!("the run failed") };
    assert!(why.contains("did not like"), "{why}");
    let left = Kit::tree(&kit.system.temp);
    assert!(left.iter().all(|p| !p.contains("unpack-")), "the unpacked archive is gone: {left:?}");
    let data = Kit::tree(&kit.system.data_root);
    assert!(data.iter().all(|p| !p.contains("run-")), "the output folder is gone: {data:?}");
    // and after a good run
    *kit.script.fail.lock().unwrap() = None;
    run(&kit, &kit.dir.join("wiki.tar"), "Wiki").unwrap();
    assert!(Kit::tree(&kit.system.temp).iter().all(|p| !p.contains("unpack-")));
    // the folder the person chose is not removed, whatever happens
    let src = kit.dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    *kit.script.fail.lock().unwrap() = Some("no".into());
    let _ = run(&kit, &src, "Other");
    assert!(src.is_dir());
}

/// The declaration of an importer that names what it reads (#1234): the pages and media of `data/` and one file of `conf/`.
fn decl_reading() -> ImporterDecl {
    let mut d = decl();
    d.reads = ["data/pages", "data/media", "conf/local.php"].map(String::from).to_vec();
    d
}

// Symbolic links need a privilege on Windows, so the links of this test are made on Unix only (DEV-049): the walk looks at
// `symlink_metadata` on every system, and the archive test below has no link to make on disk.
// spec: EXT-145, IMP-108
#[test]
fn ext_145_imp_108_a_folder_is_walked_only_where_the_importer_reads_and_a_link_there_is_left_alone() {
    let kit = Kit::new("reads-folder");
    let src = kit.dir.join("src");
    std::fs::create_dir_all(src.join("data/pages")).unwrap();
    std::fs::create_dir_all(src.join("conf")).unwrap();
    std::fs::create_dir_all(src.join("lib/plugins")).unwrap();
    std::fs::write(src.join("data/pages/a.txt"), "x").unwrap();
    std::fs::write(src.join("conf/local.php"), "<?php").unwrap();
    std::fs::write(src.join("lib/program.php"), "<?php").unwrap();
    // too deep, but not where it is read: not walked, not counted
    let deep = (0..=MAX_DEPTH + 1).fold(src.join("cache"), |p, i| p.join(format!("d{i}")));
    std::fs::create_dir_all(&deep).unwrap();
    assert!(prepare(&src, &decl(), &kit.system.temp).unwrap_err().contains("deep"), "an importer that names nothing has all of it checked");
    let got = prepare(&src, &decl_reading(), &kit.system.temp).expect("what is not read is not walked");
    assert!(got.left_out.is_empty());
    // too deep where it is read
    let deep_read = (0..=MAX_DEPTH + 1).fold(src.join("data/media"), |p, i| p.join(format!("d{i}")));
    std::fs::create_dir_all(&deep_read).unwrap();
    assert!(prepare(&src, &decl_reading(), &kit.system.temp).unwrap_err().contains("deep"));
    std::fs::remove_dir_all(src.join("data/media")).unwrap();
    std::fs::remove_dir_all(src.join("cache")).unwrap();
    #[cfg(unix)]
    {
        // the official image: a link into the program files for a conf file and for each plugin
        std::os::unix::fs::symlink(src.join("lib/program.php"), src.join("conf/license.php")).unwrap();
        std::os::unix::fs::symlink(src.join("lib"), src.join("lib/plugins/acl")).unwrap();
        // and one in what is read: left alone here (the importer says it), never followed
        std::os::unix::fs::symlink(src.join("lib/program.php"), src.join("data/pages/b.txt")).unwrap();
        let got = prepare(&src, &decl_reading(), &kit.system.temp).expect("a link is not a refusal when the importer names what it reads");
        assert!(got.left_out.is_empty(), "a folder is not unpacked, so the importer sees its links itself: {:?}", got.left_out);
        assert!(prepare(&src, &decl(), &kit.system.temp).unwrap_err().contains("link or a special file"), "without names the link refuses it as before");
        // the source itself may still not be a link
        std::os::unix::fs::symlink(&src, kit.dir.join("src-link")).unwrap();
        assert!(prepare(&kit.dir.join("src-link"), &decl_reading(), &kit.system.temp).unwrap_err().contains("is a link"));
    }
}

// spec: EXT-145, IMP-108
#[test]
fn ext_145_imp_108_an_archive_link_outside_what_is_read_is_dropped_one_inside_is_listed_and_hostile_entries_still_refuse() {
    let kit = Kit::new("reads-archive");
    let file = |name: &str| tar_entry(name, b'0', b"text");
    let write = |name: &str, entries: &[Vec<u8>]| {
        std::fs::write(kit.dir.join(name), tar_gz(entries)).unwrap();
        kit.dir.join(name)
    };
    let plain = write(
        "plain.tar.gz",
        &[file("data/pages/a.txt"), file("conf/local.php"), tar_entry("conf/license.php", b'2', b""), tar_entry("lib/plugins/acl", b'2', b""), tar_entry("data/pages/s.txt", b'2', b""), tar_entry("data/media/h.png", b'1', b"")],
    );
    let got = prepare(&plain, &decl_reading(), &kit.system.temp).expect("links outside what is read are dropped, the rest unpacks");
    let mut left_out = got.left_out.clone();
    left_out.sort();
    assert_eq!(left_out, ["data/media/h.png", "data/pages/s.txt"], "only the links inside what is read are listed");
    assert!(got.dir.join("data/pages/a.txt").is_file() && got.dir.join("conf/local.php").is_file());
    for gone in ["conf/license.php", "lib/plugins/acl", "data/pages/s.txt", "data/media/h.png"] {
        assert!(std::fs::symlink_metadata(got.dir.join(gone)).is_err(), "{gone} is not made");
    }
    // below one top folder, as a tar of the whole folder has it
    let top = write("top.tar.gz", &[file("wiki/data/pages/a.txt"), tar_entry("wiki/data/pages/l.txt", b'2', b""), tar_entry("wiki/lib/plugins/x", b'2', b"")]);
    assert_eq!(prepare(&top, &decl_reading(), &kit.system.temp).unwrap().left_out, ["wiki/data/pages/l.txt"]);
    // an importer that names nothing refuses every link, as before
    assert!(prepare(&plain, &decl(), &kit.system.temp).unwrap_err().contains("refused"));
    // what is still refused, inside and outside what is read: a name that climbs out, an absolute one, a device, a pipe
    for (name, kind) in [("../escape", b'2'), ("data/pages/../../escape", b'2'), ("/etc/escape", b'2'), ("lib/dev", b'3'), ("data/pages/blk", b'4'), ("data/pages/fifo", b'6'), ("lib/fifo", b'6'), ("../escape.txt", b'0')] {
        let hostile = write("hostile.tar.gz", &[file("data/pages/a.txt"), tar_entry(name, kind, b"")]);
        let why = prepare(&hostile, &decl_reading(), &kit.system.temp).expect_err(name);
        assert!(why.contains("refused"), "{name}: {why}");
    }
}

// spec: EXT-145, IMP-108
#[test]
fn ext_145_imp_108_the_helper_is_told_the_links_the_host_left_out_of_an_archive() {
    let kit = Kit::new("reads-told");
    kit.script.proposes(vec![super::testkit::note("A.md", "text")]);
    let tar = tar_gz(&[tar_entry("data/pages/a.txt", b'0', b"x"), tar_entry("data/pages/s.txt", b'2', b""), tar_entry("lib/plugins/acl", b'2', b"")]);
    std::fs::write(kit.dir.join("wiki.tar.gz"), tar).unwrap();
    let mut importer = kit.importer();
    importer.decl.reads = decl_reading().reads;
    let source = kit.dir.join("wiki.tar.gz");
    let request = Request { importer: &importer, source: &source, vault_root: &kit.vault, folder: Path::new("Wiki"), dry_run: false };
    start(&kit.system.world(), &request, &mut Quiet::default()).expect("the import runs");
    let said = kit.script.runs.lock().unwrap()[0].clone();
    assert_eq!(said.left_out, ["data/pages/s.txt"]);
}
