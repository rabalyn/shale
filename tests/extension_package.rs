//! How the web clipper's browser extension is packed and delivered (BUILD-048, rabalyn/shale#620): `scripts/extension-pack.sh` makes
//! the two store packages (and, with the owner's key from outside, a signed CRX, which `tests/ext-env/` checks without a browser),
//! and the release workflow carries them. The upload to a store and the signing by it are the owner's. Linux only (`zip`, GNU `touch -d`).
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use test_dir::TestDir;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Runs the pack script into `out`, from another working directory; `src` is the extension folder to pack (none: the real one).
fn pack(out: &Path, label: &str, src: Option<&Path>) -> Output {
    let mut cmd = Command::new("sh");
    cmd.arg(root().join("scripts/extension-pack.sh")).args(["--out"]).arg(out).args(["--label", label]).current_dir(out.parent().unwrap()).env_remove("SHALE_EXTENSION_KEY").env_remove("SHALE_EXTENSION_SRC");
    if let Some(src) = src {
        cmd.env("SHALE_EXTENSION_SRC", src);
    }
    cmd.output().expect("sh runs")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

/// The names in a zip, in the order of the archive.
fn names(zip: &Path) -> Vec<String> {
    let o = Command::new("unzip").arg("-Z1").arg(zip).output().expect("unzip runs");
    assert!(o.status.success(), "{}", text(&o));
    String::from_utf8_lossy(&o.stdout).lines().map(str::to_owned).collect()
}

fn member(zip: &Path, name: &str) -> Vec<u8> {
    let o = Command::new("unzip").arg("-p").arg(zip).arg(name).output().expect("unzip runs");
    assert!(o.status.success(), "{}", text(&o));
    o.stdout
}

/// An extension folder of our own: a manifest with a key and a version, and one script.
fn fake_extension(dir: &Path, version: &str, with_key: bool) {
    fs::create_dir_all(dir).unwrap();
    let key = if with_key { "  \"key\": \"QUJD\",\n" } else { "" };
    fs::write(dir.join("manifest.json"), format!("{{\n  \"manifest_version\": 3,\n  \"name\": \"x\",\n  \"version\": \"{version}\",\n{key}  \"action\": {{}}\n}}\n")).unwrap();
    fs::write(dir.join("background.js"), "// b\n").unwrap();
}

// spec: BUILD-048
#[test]
fn build_048_the_two_packages_hold_the_files_of_the_extension_and_only_the_firefox_one_lacks_the_key() {
    let base = TestDir::new("ext-pack-real");
    let out = base.join("out");
    let r = pack(&out, "1.2.3", None);
    assert!(r.status.success(), "{}", text(&r));
    let chromium = out.join("shale-web-clipper-1.2.3-chromium.zip");
    let firefox = out.join("shale-web-clipper-1.2.3-firefox.zip");
    assert!(text(&r).contains("\nversion ") || text(&r).starts_with("version "), "the script names the manifest version: {}", text(&r));

    // the files of extension/ and nothing else, flat, in byte order
    // (and the files of its one folder, vendor/, which holds the libraries it ships, CLIP-079)
    fn files_below(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        for e in fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let name = format!("{prefix}{}", e.file_name().to_string_lossy());
            if e.path().is_dir() {
                files_below(&e.path(), &format!("{name}/"), out);
            } else {
                out.push(name);
            }
        }
    }
    let mut want: Vec<String> = Vec::new();
    files_below(&root().join("extension"), "", &mut want);
    want.sort();
    // the library and both licence files (Apache-2.0 section 4(a)) ship in the package
    for file in ["vendor/Readability.js", "vendor/Readability-LICENSE.md", "vendor/Apache-2.0.txt", "vendor/readability.json"] {
        assert!(want.iter().any(|n| n == file), "{file} is not in {want:?}");
    }
    assert_eq!(names(&chromium), want);
    assert_eq!(names(&firefox), want);
    for n in &want {
        let original = fs::read(root().join("extension").join(n)).unwrap();
        assert_eq!(member(&chromium, n), original, "{n} in the Chromium package");
        if n != "manifest.json" {
            assert_eq!(member(&firefox, n), original, "{n} in the Firefox package");
        }
    }
    // the Chromium package keeps the key (the ID of CLIP-013 comes from it), the Firefox one has none and is the same manifest otherwise
    let with = String::from_utf8(member(&chromium, "manifest.json")).unwrap();
    let without = String::from_utf8(member(&firefox, "manifest.json")).unwrap();
    assert!(with.contains("\"key\": \"") && !without.contains("\"key\""));
    let stripped: String = with.lines().filter(|l| !l.starts_with("  \"key\": ")).map(|l| format!("{l}\n")).collect();
    assert_eq!(without, stripped);
    assert!(without.contains("\"id\": \"web-clipper@shale.rabalyn.de\""), "the Firefox ID stays");
    // both manifests are JSON and the store packages have no CRX without a key
    for m in [&with, &without] {
        assert!(m.trim_start().starts_with('{') && m.trim_end().ends_with('}'));
    }
    assert_eq!(fs::read_dir(&out).unwrap().count(), 2, "no CRX without the owner's key");
}

// spec: BUILD-048
#[test]
fn build_048_the_same_files_make_the_same_zip_bytes_every_time() {
    let base = TestDir::new("ext-pack-same");
    let a = base.join("a");
    let b = base.join("b");
    assert!(pack(&a, "x", None).status.success());
    // another time, another folder, later: the same bytes (sorted names, one fixed time, no extra attributes)
    std::thread::sleep(std::time::Duration::from_millis(2100));
    assert!(pack(&b, "x", None).status.success());
    for n in ["shale-web-clipper-x-chromium.zip", "shale-web-clipper-x-firefox.zip"] {
        assert_eq!(fs::read(a.join(n)).unwrap(), fs::read(b.join(n)).unwrap(), "{n}");
    }
}

// spec: BUILD-048
#[test]
fn build_048_without_a_label_the_version_of_the_manifest_names_the_files_and_a_bad_one_is_refused() {
    let base = TestDir::new("ext-pack-label");
    let src = base.join("src");
    fake_extension(&src, "2.0.4", true);
    let out = base.join("out");
    let mut cmd = Command::new("sh");
    cmd.arg(root().join("scripts/extension-pack.sh")).arg("--out").arg(&out).env("SHALE_EXTENSION_SRC", &src).env_remove("SHALE_EXTENSION_KEY");
    let r = cmd.output().unwrap();
    assert!(r.status.success(), "{}", text(&r));
    assert!(out.join("shale-web-clipper-2.0.4-chromium.zip").exists() && out.join("shale-web-clipper-2.0.4-firefox.zip").exists());

    for (version, key, why) in [("1.0.0-rc.1", true, "is not one to four numbers"), ("01.2", true, "is not one to four numbers"), ("1.2.3", false, "has no \"key\"")] {
        let bad = base.join(format!("bad-{version}-{key}"));
        fake_extension(&bad, version, key);
        let r = pack(&base.join("bad-out"), "l", Some(&bad));
        assert!(!r.status.success(), "{version}: {}", text(&r));
        assert!(text(&r).contains(why), "{version}: {}", text(&r));
    }
    // a label with a path in it is not a file name
    let r = pack(&base.join("bad-out"), "../x", Some(&src));
    assert!(!r.status.success() && text(&r).contains("characters outside"), "{}", text(&r));
    // a folder in the extension is refused: the packages are flat, except for vendor/ (CLIP-079), which has files only
    fs::create_dir_all(src.join("vendor")).unwrap();
    fs::write(src.join("vendor/lib.js"), "x").unwrap();
    let r = pack(&base.join("vendor-out"), "l", Some(&src));
    assert!(r.status.success(), "{}", text(&r));
    assert!(names(&base.join("vendor-out/shale-web-clipper-l-chromium.zip")).contains(&"vendor/lib.js".to_string()));
    fs::create_dir_all(src.join("vendor/deeper")).unwrap();
    fs::write(src.join("vendor/deeper/a.js"), "x").unwrap();
    let r = pack(&base.join("bad-out"), "l", Some(&src));
    assert!(!r.status.success() && text(&r).contains("has a folder"), "{}", text(&r));
    fs::remove_dir_all(src.join("vendor")).unwrap();
    fs::create_dir_all(src.join("sub")).unwrap();
    fs::write(src.join("sub/a.js"), "x").unwrap();
    let r = pack(&base.join("bad-out"), "l", Some(&src));
    assert!(!r.status.success() && text(&r).contains("has a folder"), "{}", text(&r));
}

// spec: BUILD-048
#[test]
fn build_048_the_key_of_the_owner_is_a_path_from_outside_and_is_never_printed_or_stored() {
    let base = TestDir::new("ext-pack-key");
    let src = base.join("src");
    fake_extension(&src, "1.0.0", true);
    // a key file that cannot be read stops the script before a CRX is made, and the output names no key text
    let out = base.join("out");
    let r = Command::new("sh").arg(root().join("scripts/extension-pack.sh")).arg("--out").arg(&out).env("SHALE_EXTENSION_SRC", &src).env("SHALE_EXTENSION_KEY", base.join("no-such-key.pem")).output().unwrap();
    assert!(!r.status.success());
    assert!(text(&r).contains("SHALE_EXTENSION_KEY names a file that cannot be read"), "{}", text(&r));
    assert!(!out.join("shale-web-clipper-1.0.0.crx").exists());
    // the script and the workflow never mention a key file of the repository, and CI has none
    let script = fs::read_to_string(root().join("scripts/extension-pack.sh")).unwrap();
    assert!(script.contains("$SHALE_EXTENSION_KEY") && !script.contains("cat \"$SHALE_EXTENSION_KEY\"") && !script.contains("echo \"$SHALE_EXTENSION_KEY"));
    let wf = fs::read_to_string(root().join(".github/workflows/build.yml")).unwrap();
    assert!(!wf.contains("SHALE_EXTENSION_KEY"), "the owner's key is not in CI");
    for f in ["extension/manifest.json", "scripts/extension-pack.sh", "scripts/extension-crx.mjs"] {
        assert!(!fs::read_to_string(root().join(f)).unwrap().contains("PRIVATE KEY"), "{f} holds a private key");
    }
}

// spec: BUILD-048
#[test]
fn build_048_the_release_carries_both_packages_with_checksums_and_an_attestation() {
    let gh = fs::read_to_string(root().join(".github/workflows/build.yml")).unwrap();
    assert!(gh.contains(r#"sh scripts/extension-pack.sh --out release --label "$LABEL""#), "the Linux job does not pack the extension");
    assert!(gh.contains(r#"for f in "$ASSET" "$GUIDE" "$PDF" "$KEYMAP" "$GUIDE_SITE" "$EXT_CHROMIUM" "$EXT_FIREFOX"; do sha256sum"#), "the packages have no checked .sha256 file");
    assert!(gh.contains(r#"echo "extchromium=shale-web-clipper-${LABEL}-chromium.zip" >> "$GITHUB_OUTPUT""#));
    assert!(gh.contains(r#"echo "extfirefox=shale-web-clipper-${LABEL}-firefox.zip" >> "$GITHUB_OUTPUT""#));
    assert!(gh.contains("outputs.guidesite }} ${{ steps.files.outputs.extchromium }} ${{ steps.files.outputs.extfirefox }}"), "the release job does not check the files");
    assert!(gh.contains(r#"test "$(ls | wc -l)" = 14"#), "the release holds fourteen files (BUILD-086)");
    for f in ["extchromium", "extfirefox"] {
        assert!(gh.contains(&format!("release/${{{{ steps.files.outputs.{f} }}}}\n")) && gh.contains(&format!("release/${{{{ steps.files.outputs.{f} }}}}.sha256\n")), "{f} is not attested");
    }
    assert!(gh.contains(r#""$EXTCHROMIUM" "$EXTCHROMIUM.sha256" "$EXTFIREFOX" "$EXTFIREFOX.sha256" "#), "the packages are not verified against the attestation");
    assert_eq!(gh.matches("EXTCHROMIUM: ${{ steps.files.outputs.extchromium }}").count(), 2, "the verify and publish steps do not know the packages");
    assert!(gh.contains("## Web clipper extension"), "the release notes do not name the packages");
    // the release uploads everything in release/
    assert!(gh.contains("gh release upload \"$GITHUB_REF_NAME\" release/*"));
}

// spec: BUILD-049
#[test]
fn build_049_the_release_scripts_ask_for_a_higher_extension_version_when_it_changed() {
    // the behaviour is checked by scripts/test-release.sh (run by tests/release_scripts.rs); here the wiring
    let lib = fs::read_to_string(root().join("scripts/release-lib.sh")).unwrap();
    assert!(lib.contains("extension_version_check()") && lib.contains(r#"if [ "$kind" = release ]; then extension_version_check "$main"; fi"#));
    let t = fs::read_to_string(root().join("scripts/test-release.sh")).unwrap();
    assert!(t.contains("build_049: a changed file with the version of the last release stops the release"));
}

// spec: CLIP-088
#[test]
fn clip_088_the_manifest_version_is_0_2_0_or_higher_and_a_valid_store_version() {
    let manifest = fs::read_to_string(root().join("extension/manifest.json")).unwrap();
    let version = manifest.lines().find_map(|l| l.strip_prefix("  \"version\": \"")?.strip_suffix("\",")).expect("the manifest has a version line");
    let numbers: Vec<u32> = version.split('.').map(|n| n.parse().expect("numbers only")).collect();
    assert_eq!(numbers.len(), 3, "x.y.z: {version}");
    assert!(numbers >= vec![0, 2, 0], "the clipper's test builds were 0.1.0: {version}");
}
