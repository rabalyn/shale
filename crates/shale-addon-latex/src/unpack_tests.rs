//! Reading archives for the template sets (EXT-273): zip and tar.gz are unpacked, and nothing that could write outside the folder, link out of it or fill the disk is accepted.
//! The archives are built here, byte by byte, so hostile ones can be made too.

use crate::unpack::*;
use shale_source_protocol::{EXPANSION_SLACK, MAX_EXPANSION, MAX_SET_FILES, MAX_SET_FILE_BYTES};
use std::path::Path;
use test_dir::TestDir;

fn temp(tag: &str) -> TestDir {
    TestDir::new(&format!("latex-unpack-{tag}"))
}

/// One entry of a test zip, with the fields a hostile archive would lie in.
pub(crate) struct Z<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    pub deflate: bool,
    /// the Unix mode in the high bits of the external attributes (the zip is then "made on Unix")
    pub mode: Option<u32>,
    pub flags: u16,
    pub claimed_size: Option<u32>,
}

pub(crate) fn z<'a>(name: &'a str, data: &'a [u8]) -> Z<'a> {
    Z { name, data, deflate: false, mode: None, flags: 0, claimed_size: None }
}

pub(crate) fn zip(entries: &[Z]) -> Vec<u8> {
    let (mut body, mut dir) = (Vec::new(), Vec::new());
    for e in entries {
        let packed = if e.deflate { miniz_oxide::deflate::compress_to_vec(e.data, 6) } else { e.data.to_vec() };
        let crc = crc32(e.data);
        let at = body.len() as u32;
        body.extend([0x50, 0x4b, 0x03, 0x04]);
        body.extend([20, 0]);
        body.extend(e.flags.to_le_bytes());
        body.extend((if e.deflate { 8u16 } else { 0 }).to_le_bytes());
        body.extend([0, 0, 0, 0]);
        body.extend(crc.to_le_bytes());
        body.extend((packed.len() as u32).to_le_bytes());
        body.extend((e.data.len() as u32).to_le_bytes());
        body.extend((e.name.len() as u16).to_le_bytes());
        body.extend([0, 0]);
        body.extend(e.name.as_bytes());
        body.extend(&packed);
        dir.extend([0x50, 0x4b, 0x01, 0x02]);
        dir.extend([20u8, if e.mode.is_some() { 3 } else { 0 }]);
        dir.extend([20, 0]);
        dir.extend(e.flags.to_le_bytes());
        dir.extend((if e.deflate { 8u16 } else { 0 }).to_le_bytes());
        dir.extend([0, 0, 0, 0]);
        dir.extend(crc.to_le_bytes());
        dir.extend((packed.len() as u32).to_le_bytes());
        dir.extend(e.claimed_size.unwrap_or(e.data.len() as u32).to_le_bytes());
        dir.extend((e.name.len() as u16).to_le_bytes());
        dir.extend([0, 0, 0, 0, 0, 0, 0, 0]);
        dir.extend((e.mode.unwrap_or(0) << 16).to_le_bytes());
        dir.extend(at.to_le_bytes());
        dir.extend(e.name.as_bytes());
    }
    let (dir_at, dir_len) = (body.len() as u32, dir.len() as u32);
    body.extend(&dir);
    body.extend([0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0]);
    body.extend((entries.len() as u16).to_le_bytes());
    body.extend((entries.len() as u16).to_le_bytes());
    body.extend(dir_len.to_le_bytes());
    body.extend(dir_at.to_le_bytes());
    body.extend([0, 0]);
    body
}

/// A tar header + data.
pub(crate) fn tar_entry(name: &str, kind: u8, data: &[u8]) -> Vec<u8> {
    let mut h = vec![0u8; 512];
    h[..name.len()].copy_from_slice(name.as_bytes());
    h[100..107].copy_from_slice(b"0000644");
    h[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
    h[156] = kind;
    h[257..262].copy_from_slice(b"ustar");
    h[148..156].fill(b' ');
    let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
    h[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    h[155] = b' ';
    let mut out = h;
    out.extend(data);
    out.extend(vec![0u8; (512 - data.len() % 512) % 512]);
    out
}

pub(crate) fn tar_gz(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut tar: Vec<u8> = entries.concat();
    tar.extend(vec![0u8; 1024]);
    let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3];
    gz.extend(miniz_oxide::deflate::compress_to_vec(&tar, 6));
    gz.extend(crc32(&tar).to_le_bytes());
    gz.extend((tar.len() as u32).to_le_bytes());
    gz
}

/// Every file below `dir`, relative, sorted, folders with a trailing `/`.
pub(crate) fn listing(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        let mut es: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
        es.sort_by_key(|e| e.file_name());
        for e in es {
            let rel = e.path().strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            if e.path().is_dir() {
                out.push(format!("{rel}/"));
                walk(base, &e.path(), out);
            } else {
                out.push(rel);
            }
        }
    }
    let mut out = vec![];
    walk(dir, dir, &mut out);
    out
}

#[test]
fn the_checksums_are_the_standard_ones() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

// spec: EXT-273
#[test]
fn ext_273_a_zip_with_stored_and_deflated_files_and_folders_is_unpacked() {
    let d = temp("zip");
    let big = "A line of text that compresses well.\n".repeat(200);
    let bytes = zip(&[z("pkg/", b""), z("pkg/tex/", b""), Z { deflate: true, ..z("pkg/tex/a.cls", big.as_bytes()) }, z("pkg/readme.md", b"hello"), z("pkg/deep/er/b.sty", b"x")]);
    extract(&bytes, &d).unwrap();
    assert_eq!(listing(&d), ["pkg/", "pkg/deep/", "pkg/deep/er/", "pkg/deep/er/b.sty", "pkg/readme.md", "pkg/tex/", "pkg/tex/a.cls"]);
    assert_eq!(std::fs::read_to_string(d.join("pkg/tex/a.cls")).unwrap(), big);
    assert_eq!(single_root(&d), d.join("pkg"), "the one folder everything is in");
}

// spec: EXT-273
#[test]
fn ext_273_a_tar_gz_of_github_with_its_global_header_and_long_names_is_unpacked() {
    let d = temp("targz");
    let long = format!("repo-abc/{}/file.sty", "d".repeat(120));
    // a pax record is "<length> path=<name>\n", the length counting its own digits
    let rest = format!(" path={long}\n");
    let mut len = rest.len() + 1;
    while format!("{len}{rest}").len() != len {
        len += 1;
    }
    let pax_path = format!("{len}{rest}");
    let gz = tar_gz(&[
        tar_entry("pax_global_header", b'g', b"52 comment=e933be93b07008edc9ce77e33b877d15489a476f\n"),
        tar_entry("repo-abc/", b'5', b""),
        tar_entry("repo-abc/tex/", b'5', b""),
        tar_entry("repo-abc/tex/a.cls", b'0', b"class"),
        tar_entry("PaxHeader", b'x', pax_path.as_bytes()),
        tar_entry("cut", b'0', b"long"),
    ]);
    extract(&gz, &d).unwrap();
    let l = listing(&d);
    assert!(l.contains(&"repo-abc/tex/a.cls".to_string()), "{l:?}");
    assert_eq!(std::fs::read(d.join(&long)).unwrap(), b"long", "the pax path replaces the cut name");
    assert!(!l.iter().any(|n| n.contains("pax_global_header")));
    assert_eq!(single_root(&d), d.join("repo-abc"));
}

// spec: EXT-273
#[test]
fn ext_273_entries_that_climb_out_or_start_at_the_root_are_refused_and_nothing_is_written() {
    for name in ["../escape.txt", "a/../../escape.txt", "/etc/escape.txt", "C:/escape.txt", "a\\..\\escape.txt", "x/..", "a/b:stream", "", "tab\there"] {
        let d = temp("slip");
        let r = extract(&zip(&[z("fine.txt", b"ok"), z(name, b"evil")]), &d);
        assert!(r.is_err(), "{name:?} was accepted");
        assert!(listing(&d).is_empty(), "{name:?}: not even the harmless file was written: {:?}", listing(&d));
        assert!(!d.parent().unwrap().join("escape.txt").exists());
        let r = extract(&tar_gz(&[tar_entry("fine.txt", b'0', b"ok"), tar_entry(name, b'0', b"evil")]), &d);
        assert!(r.is_err(), "tar {name:?} was accepted");
        assert!(listing(&d).is_empty());
    }
    assert_eq!(safe_path("a/./b//c").unwrap(), Path::new("a/b/c"), "dots and double slashes are only skipped");
}

// spec: EXT-273
#[test]
fn ext_273_an_archive_of_dot_slash_names_unpacks_with_its_own_folder_entry_skipped_and_dot_dot_stays_refused() {
    let d = temp("dotslash");
    let tar = tar_gz(&[tar_entry("./", b'5', b""), tar_entry("./a.cls", b'0', b"m"), tar_entry("./sub/", b'5', b""), tar_entry("./sub/lib.sty", b'0', b"l")]);
    extract(&tar, &d).unwrap();
    assert_eq!(listing(&d), ["a.cls", "sub/", "sub/lib.sty"]);
    let d = temp("dotslash-zip");
    extract(&zip(&[z("./", b""), z("./a.txt", b"a")]), &d).unwrap();
    assert_eq!(listing(&d), ["a.txt"]);
    for (name, kind) in [(".", b'0'), ("./", b'0'), ("./../", b'5'), ("../", b'5'), ("/", b'5'), ("./..", b'5')] {
        let d = temp("dotslash-bad");
        assert!(extract(&tar_gz(&[tar_entry("ok.txt", b'0', b"ok"), tar_entry(name, kind, b"x")]), &d).is_err(), "tar {name:?} type {}", kind as char);
        assert!(listing(&d).is_empty());
    }
    for name in ["./../", "../", "/", "./../x"] {
        let d = temp("dotslash-bad-zip");
        assert!(extract(&zip(&[z("ok.txt", b"ok"), z(name, b"")]), &d).is_err(), "zip {name:?}");
    }
}

// spec: EXT-273
#[test]
fn ext_273_links_devices_and_pipes_are_refused() {
    let d = temp("links");
    // a zip made on Unix whose entry is a symlink (mode 0120777) or a fifo
    let r = extract(&zip(&[Z { mode: Some(0o120777), ..z("link", b"/etc/passwd") }]), &d);
    assert!(r.unwrap_err().contains("link or a special file"));
    assert!(extract(&zip(&[Z { mode: Some(0o010644), ..z("fifo", b"") }]), &d).is_err());
    // regular files and folders with a mode are fine
    extract(&zip(&[Z { mode: Some(0o100644), ..z("ok", b"x") }, Z { mode: Some(0o040755), ..z("dir/", b"") }]), &d).unwrap();
    // tar: symlink, hard link, character and block device, fifo
    for kind in *b"21346" {
        let d2 = temp("tarlink");
        let r = extract(&tar_gz(&[tar_entry("l", kind, b"")]), &d2);
        assert!(r.unwrap_err().contains("link or a special file"), "type {}", kind as char);
        assert!(listing(&d2).is_empty());
    }
}

// spec: EXT-273
#[test]
fn ext_273_doubles_encryption_and_lies_about_sizes_are_refused() {
    let d = temp("lies");
    assert!(extract(&zip(&[z("a", b"1"), z("a", b"2")]), &d).unwrap_err().contains("twice"));
    assert!(extract(&zip(&[z("a", b"1"), z("a/b", b"2")]), &d).unwrap_err().contains("file and as a folder"));
    assert!(extract(&zip(&[Z { flags: 1, ..z("secret", b"x") }]), &d).unwrap_err().contains("encrypted"));
    // a header that claims more than the limit, with a few bytes of data: refused before anything is inflated
    let r = extract(&zip(&[Z { deflate: true, claimed_size: Some((MAX_SET_FILE_BYTES + 1) as u32), ..z("bomb", b"tiny") }]), &d);
    assert!(r.unwrap_err().contains("larger than"));
    // a claim that is less than the truth, or a changed byte: the checksum or the size says so
    let mut ok = zip(&[z("a", b"hello")]);
    assert!(extract(&ok, &d).is_ok());
    let at = ok.windows(5).position(|w| w == b"hello").unwrap();
    ok[at] = b'j';
    assert!(extract(&ok, &d).unwrap_err().contains("damaged"));
    assert!(extract(&zip(&[Z { deflate: true, claimed_size: Some(3), ..z("short", b"hello world, hello world") }]), &d).is_err());
    // not an archive (a plain tar is none either), and a cut-off one
    assert!(extract(b"just some text", &d).unwrap_err().contains("neither a zip"));
    let mut plain: Vec<u8> = tar_entry("a", b'0', b"x");
    plain.extend(vec![0u8; 1024]);
    assert!(extract(&plain, &d).unwrap_err().contains("neither a zip"));
    assert!(extract(&zip(&[z("a", b"x")])[..20], &d).is_err());
    let gz = tar_gz(&[tar_entry("a", b'0', b"x")]);
    assert!(extract(&gz[..gz.len() - 3], &d).is_err());
    let mut bad_tar = tar_gz(&[tar_entry("a", b'0', b"x")]);
    let n = bad_tar.len();
    bad_tar[n - 8] ^= 1;
    assert!(extract(&bad_tar, &d).unwrap_err().contains("checksum"));
}

// spec: EXT-273
#[test]
fn ext_273_too_many_entries_are_refused() {
    let d = temp("many");
    let names: Vec<String> = (0..MAX_SET_FILES + 1).map(|i| format!("f{i}")).collect();
    let entries: Vec<Z> = names.iter().map(|n| z(n, b"")).collect();
    assert!(extract(&zip(&entries), &d).unwrap_err().contains("more than"));
    let tars: Vec<Vec<u8>> = names.iter().map(|n| tar_entry(n, b'0', b"")).collect();
    assert!(extract(&tar_gz(&tars), &d).unwrap_err().contains("more than"));
}

// spec: EXT-273
#[test]
fn ext_273_an_archive_whose_files_add_up_to_more_than_the_total_limit_is_refused_and_nothing_is_written() {
    // small limits, so that a real archive can go over them: each file is under the limit for one file, together they are over
    let lim = Limits { total: 10, file: 8, entries: 100 };
    let d = temp("total");
    assert!(extract_with(&zip(&[z("a", b"123456")]), &d, lim).is_ok(), "one file of 6 bytes is within both limits");
    std::fs::remove_dir_all(&d).unwrap();
    std::fs::create_dir_all(&d).unwrap();
    let refused = extract_with(&zip(&[z("a", b"123456"), z("b", b"abcdef")]), &d, lim).unwrap_err();
    assert!(refused.contains("unpacks to more than"), "{refused}");
    // a tar is cut off while it is gunzipped, before any entry is read
    let big = vec![b'x'; 3 << 20];
    assert!(extract_with(&tar_gz(&[tar_entry("a", b'0', &big)]), &d, Limits { total: 1024, file: 8, entries: 100 }).is_err());
    let roomy = temp("total-roomy");
    assert!(extract_with(&tar_gz(&[tar_entry("a", b'0', b"123456")]), &roomy, Limits { total: 4096, file: 8, entries: 100 }).is_ok(), "the same tar goes through with room");
    // one file over the limit for a file
    let refused = extract_with(&zip(&[z("a", b"123456789")]), &d, lim).unwrap_err();
    assert!(refused.contains("larger than"), "{refused}");
    assert!(std::fs::read_dir(&d).unwrap().next().is_none(), "nothing was written");
}

// spec: EXT-273
#[test]
fn ext_273_an_archive_that_grows_far_beyond_its_own_size_is_a_zip_bomb_and_is_refused() {
    // the limits follow the size of the archive
    assert_eq!(Limits::for_archive(1000).total, 1000 * MAX_EXPANSION + EXPANSION_SLACK);
    assert_eq!(Limits::for_archive(u64::MAX).total, 256 << 20, "never more than the cap of the protocol");
    // 40 MB of zeros deflate to a few dozen KB: the ratio is far over the allowed one
    let zeros = vec![0u8; 40 << 20];
    let bomb = zip(&[Z { deflate: true, ..z("zeros.tex", &zeros) }]);
    assert!(bomb.len() < 200 << 10, "the bomb is small: {}", bomb.len());
    let d = temp("bomb");
    let r = extract(&bomb, &d).unwrap_err();
    assert!(r.contains("far more than its own size"), "{r}");
    assert!(listing(&d).is_empty());
    let gz = tar_gz(&[tar_entry("zeros.tex", b'0', &zeros)]);
    assert!(extract(&gz, &d).is_err());
    assert!(listing(&d).is_empty());
    // an archive of text that compresses well, by less than the ratio, is fine
    let text = "\\ProvidesClass{x}\n".repeat(20_000);
    extract(&zip(&[Z { deflate: true, ..z("x.cls", text.as_bytes()) }]), &temp("text")).unwrap();
}

// spec: EXT-273
#[test]
fn ext_273_an_archive_file_that_is_a_link_or_too_large_is_refused() {
    let d = temp("file");
    let dest = temp("file-dest");
    let bytes = zip(&[z("a.cls", b"x")]);
    let good = d.join("good.zip");
    std::fs::write(&good, &bytes).unwrap();
    extract_file(&good, &dest).unwrap();
    assert_eq!(listing(&dest), ["a.cls"]);
    assert!(extract_file(&d.join("missing.zip"), &temp("file-dest2")).unwrap_err().contains("cannot be read"));
    assert!(extract_file(&d, &temp("file-dest3")).unwrap_err().contains("not a plain file"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&good, d.join("link.zip")).unwrap();
        assert!(extract_file(&d.join("link.zip"), &temp("file-dest4")).unwrap_err().contains("not a plain file"), "a link is not followed");
    }
}

// spec: EXT-273
#[test]
fn ext_273_a_folder_is_copied_and_a_link_in_it_is_refused() {
    let src = temp("copy-src");
    std::fs::create_dir_all(src.join("tex/sub")).unwrap();
    std::fs::write(src.join("tex/a.cls"), "a").unwrap();
    std::fs::write(src.join("tex/sub/b.sty"), "b").unwrap();
    let dest = temp("copy-dest");
    copy_folder(&src, &dest).unwrap();
    assert_eq!(listing(&dest), ["tex/", "tex/a.cls", "tex/sub/", "tex/sub/b.sty"]);
    assert!(copy_folder(&src.join("tex/a.cls"), &dest).unwrap_err().contains("not a folder"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/etc/passwd", src.join("tex/evil.sty")).unwrap();
        let dest2 = temp("copy-dest2");
        assert!(copy_folder(&src, &dest2).unwrap_err().contains("link or a special file"));
    }
}

// spec: EXT-273
#[test]
fn ext_273_the_root_folder_of_an_archive_is_stepped_into_only_when_it_is_the_only_thing() {
    let d = temp("root");
    std::fs::create_dir_all(d.join("only")).unwrap();
    assert_eq!(single_root(&d), d.join("only"));
    std::fs::write(d.join("file.txt"), "x").unwrap();
    assert_eq!(single_root(&d), d.to_path_buf(), "a folder and a file: no root folder");
    let e = temp("root-tex");
    std::fs::create_dir_all(e.join("tex")).unwrap();
    assert_eq!(single_root(&e), e.to_path_buf(), "a folder named tex is the set's own folder, not a wrapper");
}

// spec: EXT-273
#[test]
fn ext_273_an_archive_entry_with_a_windows_device_name_or_a_trailing_dot_or_space_is_refused() {
    for name in ["con", "a/NUL.txt", "dir/com1", "lpt3.tex", "a/b.", "a./b", "a/b ", "x/aux.sty", "a/b?.tex", "a/<b>.tex"] {
        assert!(safe_path(name).is_err(), "{name:?} was accepted");
    }
    assert_eq!(safe_path("a/console.tex").unwrap(), Path::new("a/console.tex"));
    assert_eq!(safe_path("a/com0.tex").unwrap(), Path::new("a/com0.tex"), "com0 is no device name");
}

// spec: EXT-273
#[test]
fn ext_273_a_damaged_archive_is_told_from_one_that_is_refused_for_what_it_holds() {
    let d = temp("damage");
    let ok = zip(&[z("a.txt", b"hello")]);
    // cut off, a flipped byte, no archive: damaged
    for bytes in [ok[..ok.len() / 2].to_vec(), b"PK this is cut off".to_vec(), b"<html>an error page</html>".to_vec(), tar_gz(&[tar_entry("a.txt", b'0', b"x")])[..20].to_vec()] {
        let why = extract(&bytes, &d).unwrap_err();
        assert!(is_damage(&why), "{why}");
    }
    // refused for what it holds: not damaged, another copy would be refused too
    for bytes in [zip(&[z("../x", b"x")]), tar_gz(&[tar_entry("l", b'2', b"")])] {
        let why = extract(&bytes, &d).unwrap_err();
        assert!(!is_damage(&why), "{why}");
    }
    let tiny = Limits { total: 8, file: 8, entries: 4 };
    let why = extract_with(&zip(&[z("a.txt", &[b'a'; 64])]), &d, tiny).unwrap_err();
    assert!(!is_damage(&why), "{why}");
    assert!(!is_damage("the archive is larger than 256 MB: refused") && !is_damage("zip64 files are not supported"));
}
