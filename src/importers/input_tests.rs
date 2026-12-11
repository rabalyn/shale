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

// spec: EXT-145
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
    assert!(Path::new(&said.output).starts_with(crate::extension::launch::work_dir(&kit.system.data_root, "wiki")), "the output folder is below the add-on's own data folder");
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
