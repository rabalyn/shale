//! Tests of the packages and installing (EXT-026 to EXT-030, EXT-032, EXT-036, EXT-037, EXT-081 to EXT-083). Packages
//! are built here: a tar.gz of a manifest and a helper, a checksum file, and a signature of a key made from a test seed.

use super::compat::{speaks, widened, widened_reads};
use super::file::{plain_id, verify_and_unpack, Context, Downloaded, Expected, MAX_PACKAGE};
use super::index::{Entry, Index, MAX_INDEX, NAMESPACE};
use super::installer::{installer, Kind, Request, Shipped};
use super::state::AddonsState;
use super::store::{Outcome, Store};
use super::target::{Arch, Target};
use crate::digest::sha256_hex;
use crate::unpack_tests::{tar_entry, tar_gz};
use crate::update::kind::Os;
use crate::update::sshsig::testing::{public, sign};
use shale_source_protocol::{Capabilities, Manifest, ProtocolRange, ProtocolVersion};
use std::path::{Path, PathBuf};
use test_dir::TestDir;

const SEED: u8 = 7;
const SHALE: &str = "0.9.0";
const NEXT: &str = "0.9.1";
static HOST: [ProtocolVersion; 1] = [ProtocolVersion::CURRENT];

fn linux() -> Target {
    Target { os: Os::Linux, arch: Arch::X86_64 }
}

fn exp<'a>(id: &'a str, version: &'a str) -> Expected<'a> {
    Expected { id, version, target: linux() }
}

fn manifest(id: &str, version: &str, target: Target, caps: &str, protocol: (&str, &str)) -> String {
    format!("id = \"{id}\"\nversion = \"{version}\"\ntargets = [\"{}\"]\n[protocol]\nmin = \"{}\"\nmax = \"{}\"\n[capabilities]\n{caps}\n", target.triples()[0], protocol.0, protocol.1)
}

fn good_manifest(id: &str, version: &str, caps: &str) -> String {
    manifest(id, version, linux(), caps, ("1.0", "1.0"))
}

/// The archive of a package: the manifest, the helper, and `extra` entries (already tar entries).
fn archive(manifest: &str, helper: &str, extra: &[Vec<u8>]) -> Vec<u8> {
    let mut entries = vec![tar_entry("manifest.toml", b'0', manifest.as_bytes()), tar_entry(helper, b'0', b"#!/bin/sh\nexit 0\n")];
    entries.extend_from_slice(extra);
    tar_gz(&entries)
}

struct Files {
    package: PathBuf,
    sum: PathBuf,
    sig: PathBuf,
}

impl Files {
    fn downloaded(&self) -> Downloaded<'_> {
        Downloaded { package: &self.package, sum: &self.sum, sig: &self.sig }
    }

    fn gone(&self) -> bool {
        !self.package.exists() && !self.sum.exists() && !self.sig.exists()
    }
}

/// The three files of a download of `bytes` as the package `e`, signed with `seed` in `namespace`, in a folder `tag` of `dir`.
fn write_files(dir: &Path, tag: &str, e: &Expected, bytes: &[u8], seed: u8, namespace: &str) -> Files {
    let folder = dir.join(tag);
    std::fs::create_dir_all(&folder).unwrap();
    let name = e.file_name();
    let files = Files { package: folder.join(&name), sum: folder.join(format!("{name}.sha256")), sig: folder.join(format!("{name}.sig")) };
    std::fs::write(&files.package, bytes).unwrap();
    std::fs::write(&files.sum, format!("{}  {name}\n", sha256_hex(bytes))).unwrap();
    std::fs::write(&files.sig, sign(seed, namespace, bytes)).unwrap();
    files
}

/// A good package of `id` at `version` (signed as it should be).
fn good(dir: &Path, tag: &str, id: &str, version: &str, caps: &str) -> Files {
    let e = exp(id, version);
    write_files(dir, tag, &e, &archive(&good_manifest(id, version, caps), &linux().helper_name(id), &[]), SEED, &e.namespace())
}

struct Env {
    dir: TestDir,
    key: [u8; 32],
}

impl Env {
    fn new(tag: &str) -> Env {
        Env { dir: TestDir::new(&format!("package-{tag}")), key: public(SEED) }
    }

    fn store(&self) -> Store {
        Store::new(self.dir.join("data"))
    }

    fn ctx<'a>(&'a self, shale_version: &'a str) -> Context<'a> {
        Context { key: &self.key, shale_version, host_protocol: &HOST }
    }

    fn dest(&self) -> PathBuf {
        self.dir.join("unpacked")
    }
}

fn install(env: &Env, tag: &str, id: &str, version: &str, caps: &str, consent: bool) -> Result<Outcome, String> {
    let files = good(&env.dir, tag, id, version, caps);
    env.store().install(&exp(id, version), &files.downloaded(), &env.ctx(version), consent)
}

fn installed_version(env: &Env, id: &str) -> Option<String> {
    env.store().state().unwrap().installed.get(id).cloned()
}

// ---------------------------------------------------------------- EXT-026: the package

#[test]
fn ext_026_names_namespaces_and_targets_follow_the_scheme() {
    let e = Expected { id: "paperless", version: "0.9.0-rc.1", target: Target { os: Os::Windows, arch: Arch::X86_64 } };
    assert_eq!(e.file_name(), "shale-addon-paperless-0.9.0-rc.1-windows-x86_64.tar.gz");
    assert_eq!(e.namespace(), "shale-addon/paperless/0.9.0-rc.1/windows-x86_64");
    for (name, os, arch) in [("linux-x86_64", Os::Linux, Arch::X86_64), ("linux-arm64", Os::Linux, Arch::Arm64), ("macos-arm64", Os::Mac, Arch::Arm64), ("windows-x86_64", Os::Windows, Arch::X86_64)] {
        let t = Target { os, arch };
        assert_eq!(t.name(), name);
        assert_eq!(Target::parse(name), Some(t));
        assert!(!t.triples().is_empty());
    }
    assert_eq!(Target::parse("freebsd-x86_64"), None);
    assert_eq!(Target::parse("linux-riscv"), None);
    assert_eq!(Target::parse("linux"), None);
    assert_eq!(linux().helper_name("zammad"), "shale-source-zammad");
    assert_eq!(Target { os: Os::Windows, arch: Arch::X86_64 }.helper_name("zammad"), "shale-source-zammad.exe");
    // this system is a target when there are packages for its processor
    if let Some(t) = Target::current() {
        assert_eq!(Target::parse(&t.name()), Some(t));
    }
}

#[test]
fn ext_026_an_id_or_version_that_could_leave_its_folder_is_refused_before_any_file_is_made() {
    for id in ["", "../x", "a/b", "A", "a b", "a.b"] {
        assert!(!plain_id(id), "{id:?}");
        assert!(exp(id, SHALE).check().is_err(), "{id:?}");
    }
    assert!(plain_id("zammad") && plain_id("git_sync-2"));
    for version in ["", "..", "1.0.0/../x", "1", "latest"] {
        assert!(exp("zammad", version).check().is_err(), "{version:?}");
    }
    assert!(exp("zammad", "0.9.0-rc.1").check().is_ok());
    let env = Env::new("026-names");
    let files = good(&env.dir, "dl", "zammad", SHALE, "");
    let e = exp("../evil", SHALE);
    assert!(verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).unwrap_err().contains("not an add-on id"));
    assert!(!env.dest().exists());
}

#[test]
fn ext_026_a_good_package_is_unpacked_and_its_helper_is_a_program() {
    let env = Env::new("026-good");
    let files = good(&env.dir, "dl", "zammad", SHALE, "network = true");
    let got = verify_and_unpack(&exp("zammad", SHALE), &files.downloaded(), &env.ctx(SHALE), &env.dest()).unwrap();
    assert_eq!(got.manifest.id, "zammad");
    assert!(got.manifest.capabilities.network);
    assert_eq!(got.dir, env.dest());
    assert_eq!(got.helper, env.dest().join("shale-source-zammad"));
    assert!(got.helper.is_file() && env.dest().join("manifest.toml").is_file());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&got.helper).unwrap().permissions().mode() & 0o777, 0o755, "the host makes the helper a program, the archive's modes are not used");
    }
}

// spec: EXT-143
#[test]
fn ext_143_the_manifest_of_the_dokuwiki_add_on_declares_one_importer_and_is_accepted() {
    let env = Env::new("143");
    let e = exp("dokuwiki", SHALE);
    let text = shale_addon_dokuwiki::MANIFEST.replace(&format!("version = \"{}\"", env!("CARGO_PKG_VERSION")), &format!("version = \"{SHALE}\"\ntargets = [\"{}\"]", linux().triples()[0]));
    let files = write_files(&env.dir, "dl", &e, &archive(&text, &linux().helper_name("dokuwiki"), &[]), SEED, &e.namespace());
    let got = verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).unwrap();
    assert_eq!(got.manifest.importers.len(), 1);
    let i = &got.manifest.importers[0];
    assert_eq!((i.id.as_str(), i.cli_alias.as_deref(), i.network, i.menu_label.as_str()), ("import", Some("dokuwiki"), false, "Import a DokuWiki…"));
    assert!(!got.manifest.capabilities.network, "the DokuWiki add-on asks for nothing");
    assert!(got.manifest.default_enabled, "and ships switched on");
}

// spec: EXT-144
#[test]
fn ext_144_an_importer_with_network_true_or_an_unknown_input_kind_is_refused() {
    let env = Env::new("144");
    let importer = |extra: &str| format!("{}[[importers]]\nid = \"import\"\nname = \"W\"\nmenu_label = \"Import…\"\ninput = \"folder\"\n{extra}\n", good_manifest("wiki", SHALE, ""));
    let e = exp("wiki", SHALE);
    let try_install = |tag: &str, text: &str| {
        let files = write_files(&env.dir, tag, &e, &archive(text, &linux().helper_name("wiki"), &[]), SEED, &e.namespace());
        verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dir.join(format!("unpacked-{tag}")))
    };
    assert!(try_install("good", &importer("")).is_ok());
    let network = try_install("net", &importer("network = true")).unwrap_err();
    assert!(network.contains("no network"), "{network}");
    let kind = try_install("kind", &importer("").replace("input = \"folder\"", "input = \"zip\"")).unwrap_err();
    assert!(kind.contains("not a manifest"), "{kind}");
    let twice = try_install("twice", &format!("{}[[importers]]\nid = \"import\"\nname = \"W\"\nmenu_label = \"Import…\"\ninput = \"folder\"\n", importer(""))).unwrap_err();
    assert!(twice.contains("declared twice"), "{twice}");
}

// spec: EXT-220
#[test]
fn ext_220_a_package_with_a_bad_engine_is_not_installed() {
    let env = Env::new("220");
    let engine =
        |extra: &str| format!("{}[[engines]]\nid = \"typst\"\nname = \"Typst\"\noutput = \"pdf\"\naccepts = \"typst\"\nlimits = {{ wall_seconds = 60, max_pages = 100, max_bytes = 1000000 }}\n{extra}", good_manifest("wiki", SHALE, ""));
    let e = exp("wiki", SHALE);
    let try_install = |tag: &str, text: &str| {
        let files = write_files(&env.dir, tag, &e, &archive(text, &linux().helper_name("wiki"), &[]), SEED, &e.namespace());
        verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dir.join(format!("unpacked-{tag}")))
    };
    assert_eq!(try_install("good", &engine("")).unwrap().manifest.engines.len(), 1);
    let ceiling = try_install("ceiling", &engine("").replace("wall_seconds = 60", "wall_seconds = 601")).unwrap_err();
    assert!(ceiling.contains("engines.limits.wall_seconds"), "{ceiling}");
    let output = try_install("output", &engine("").replace("output = \"pdf\"", "output = \"html\"")).unwrap_err();
    assert!(output.contains("engines.output"), "{output}");
    let twice = try_install("twice", &format!("{}[[engines]]\nid = \"typst\"\nname = \"Again\"\noutput = \"pdf\"\naccepts = \"typst\"\nlimits = {{ wall_seconds = 60, max_pages = 100, max_bytes = 1000000 }}\n", engine(""))).unwrap_err();
    assert!(twice.contains("declared twice"), "{twice}");
}

// spec: EXT-342
#[test]
fn ext_342_a_package_with_a_bad_file_format_is_not_installed() {
    let env = Env::new("342");
    let format = |extra: &str| {
        format!(
            "{}[[file_formats]]\nid = \"drawio\"\nname = \"draw.io\"\nkind = \"diagram\"\nsuffixes = [\".drawio\", \".drawio.svg\"]\nlimits = {{ max_bytes = 1000000, max_pages = 10, max_items = 1000 }}\n{extra}",
            good_manifest("wiki", SHALE, "")
        )
    };
    let e = exp("wiki", SHALE);
    let try_install = |tag: &str, text: &str| {
        let files = write_files(&env.dir, tag, &e, &archive(text, &linux().helper_name("wiki"), &[]), SEED, &e.namespace());
        verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dir.join(format!("unpacked-{tag}")))
    };
    assert_eq!(try_install("good", &format("")).unwrap().manifest.file_formats.len(), 1);
    let ceiling = try_install("ceiling", &format("").replace("max_pages = 10", "max_pages = 201")).unwrap_err();
    assert!(ceiling.contains("file_formats.limits.max_pages"), "{ceiling}");
    let kind = try_install("kind", &format("").replace("kind = \"diagram\"", "kind = \"map\"")).unwrap_err();
    assert!(kind.contains("file_formats.kind"), "{kind}");
    let owned = try_install("owned", &format("").replace("\".drawio\"", "\".svg\"")).unwrap_err();
    assert!(owned.contains("file_formats.suffixes") && owned.contains("opens itself"), "{owned}");
}

#[test]
fn ext_026_a_damaged_package_a_wrong_checksum_file_and_missing_files_install_nothing() {
    let env = Env::new("026-sum");
    let e = exp("zammad", SHALE);
    let bytes = archive(&good_manifest("zammad", SHALE, ""), "shale-source-zammad", &[]);
    // the checksum is of other bytes
    let files = write_files(&env.dir, "a", &e, &bytes, SEED, &e.namespace());
    std::fs::write(&files.sum, format!("{}  {}\n", sha256_hex(b"other"), e.file_name())).unwrap();
    let why = verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).unwrap_err();
    assert!(why.contains("is damaged"), "{why}");
    // the checksum file names another file
    std::fs::write(&files.sum, format!("{}  shale-addon-other-0.9.0-linux-x86_64.tar.gz\n", sha256_hex(&bytes))).unwrap();
    assert!(verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).unwrap_err().contains("not for"));
    // missing signature and checksum files, and a package that is not there
    std::fs::remove_file(&files.sig).unwrap();
    assert!(verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).is_err());
    std::fs::remove_file(&files.package).unwrap();
    assert!(verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).unwrap_err().contains("cannot be read"));
    assert!(!env.dest().exists(), "nothing was unpacked");
}

#[test]
fn ext_026_a_package_that_is_too_big_is_refused_without_reading_it() {
    let env = Env::new("026-big");
    let e = exp("zammad", SHALE);
    let files = good(&env.dir, "dl", "zammad", SHALE, "");
    let big = std::fs::File::options().write(true).open(&files.package).unwrap();
    big.set_len(MAX_PACKAGE + 1).unwrap();
    assert!(verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).unwrap_err().contains("larger than"));
}

#[test]
fn ext_026_a_signature_of_another_key_namespace_or_file_is_refused_even_with_a_fitting_checksum() {
    let env = Env::new("026-sig");
    let e = exp("zammad", SHALE);
    let bytes = archive(&good_manifest("zammad", SHALE, ""), "shale-source-zammad", &[]);
    // another key
    let files = write_files(&env.dir, "key", &e, &bytes, SEED + 1, &e.namespace());
    assert!(verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).unwrap_err().contains("not signed by the owner"));
    // the owner's key, but for another add-on, another version, another system, or as a release file
    for ns in ["shale-addon/other/0.9.0/linux-x86_64", "shale-addon/zammad/0.8.0/linux-x86_64", "shale-addon/zammad/0.9.0/macos-arm64", "shale-release/shale-addon-zammad-0.9.0-linux-x86_64.tar.gz", NAMESPACE] {
        let files = write_files(&env.dir, "ns", &e, &bytes, SEED, ns);
        assert!(verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).is_err(), "{ns}");
    }
    // the file changed after signing, with a checksum made to fit
    let files = write_files(&env.dir, "swap", &e, &bytes, SEED, &e.namespace());
    let other = archive(&good_manifest("zammad", SHALE, "network = true"), "shale-source-zammad", &[]);
    std::fs::write(&files.package, &other).unwrap();
    std::fs::write(&files.sum, format!("{}  {}\n", sha256_hex(&other), e.file_name())).unwrap();
    assert!(verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).unwrap_err().contains("does not match"));
    // a damaged signature file
    std::fs::write(&files.sig, "not a signature").unwrap();
    assert!(verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).is_err());
    assert!(!env.dest().exists());
}

#[test]
fn ext_026_the_manifest_must_match_the_file_name_the_target_and_the_helper_must_be_there() {
    let env = Env::new("026-manifest");
    let e = exp("zammad", SHALE);
    let helper = "shale-source-zammad";
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("another id", archive(&good_manifest("other", SHALE, ""), helper, &[]), "of the add-on"),
        ("another version", archive(&good_manifest("zammad", "0.8.0", ""), helper, &[]), "of version"),
        ("another target", archive(&manifest("zammad", SHALE, Target { os: Os::Windows, arch: Arch::X86_64 }, "", ("1.0", "1.0")), helper, &[]), "does not name a target"),
        ("no target", archive("id = \"zammad\"\nversion = \"0.9.0\"\n[protocol]\nmin = \"1.0\"\nmax = \"1.0\"\n", helper, &[]), "does not name a target"),
        ("not a manifest", archive("this is = not a [manifest", helper, &[]), "not a manifest"),
        ("no helper", tar_gz(&[tar_entry("manifest.toml", b'0', good_manifest("zammad", SHALE, "").as_bytes())]), "no helper"),
        ("the helper in a folder", tar_gz(&[tar_entry("manifest.toml", b'0', good_manifest("zammad", SHALE, "").as_bytes()), tar_entry("bin/shale-source-zammad", b'0', b"x")]), "no helper"),
        ("a helper of another add-on", archive(&good_manifest("zammad", SHALE, ""), "shale-source-other", &[]), "no helper"),
        ("no manifest", tar_gz(&[tar_entry(helper, b'0', b"x")]), "no readable manifest"),
        ("not gzip", b"just some bytes".to_vec(), ".tar.gz"),
    ];
    for (what, bytes, why) in cases {
        let files = write_files(&env.dir, "m", &e, &bytes, SEED, &e.namespace());
        let got = verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).unwrap_err();
        assert!(got.contains(why), "{what}: {got}");
        assert!(!env.dest().exists(), "{what}: nothing is left");
    }
}

#[test]
fn ext_026_a_hostile_archive_writes_nothing_and_is_refused() {
    let env = Env::new("026-hostile");
    let e = exp("zammad", SHALE);
    let m = good_manifest("zammad", SHALE, "");
    let helper = "shale-source-zammad";
    let many: Vec<Vec<u8>> = (0..2001).map(|i| tar_entry(&format!("data/f{i}"), b'0', b"")).collect();
    let cases: Vec<(&str, Vec<Vec<u8>>)> = vec![
        ("a name that climbs out", vec![tar_entry("../escape", b'0', b"x")]),
        ("a name below a folder that climbs out", vec![tar_entry("data/../../escape", b'0', b"x")]),
        ("an absolute name", vec![tar_entry("/etc/escape", b'0', b"x")]),
        ("a symbolic link", vec![tar_entry("link", b'2', b"")]),
        ("a hard link", vec![tar_entry("link", b'1', b"")]),
        ("a character device", vec![tar_entry("dev", b'3', b"")]),
        ("a block device", vec![tar_entry("dev", b'4', b"")]),
        ("a fifo", vec![tar_entry("fifo", b'6', b"")]),
        ("a name twice", vec![tar_entry("twice", b'0', b"a"), tar_entry("twice", b'0', b"b")]),
        ("the helper twice", vec![tar_entry(helper, b'0', b"again")]),
        ("too many entries", many),
    ];
    for (what, extra) in cases {
        let files = write_files(&env.dir, "h", &e, &archive(&m, helper, &extra), SEED, &e.namespace());
        assert!(verify_and_unpack(&e, &files.downloaded(), &env.ctx(SHALE), &env.dest()).is_err(), "{what}");
        assert!(!env.dest().exists(), "{what}: nothing is left");
        assert!(!env.dir.join("escape").exists() && !env.dir.join("unpacked").exists());
    }
}

#[test]
fn ext_026_a_download_that_fails_is_deleted_and_nothing_is_installed_and_a_good_one_is_deleted_too() {
    let env = Env::new("026-delete");
    let e = exp("zammad", SHALE);
    let store = env.store();
    let bad = write_files(&env.dir, "bad", &e, &archive(&good_manifest("zammad", SHALE, ""), "shale-source-zammad", &[]), SEED + 1, &e.namespace());
    assert!(store.stage(&e, &bad.downloaded(), &env.ctx(SHALE)).is_err());
    assert!(bad.gone(), "the package, its checksum and its signature are deleted");
    assert!(!store.programs_dir().join("zammad").join(".staging").exists());
    assert_eq!(store.state().unwrap(), AddonsState::default());
    assert!(store.helper("zammad", linux()).is_none());
    let ok = good(&env.dir, "ok", "zammad", SHALE, "");
    store.stage(&e, &ok.downloaded(), &env.ctx(SHALE)).map(|s| store.discard(s)).unwrap();
    assert!(ok.gone(), "a download that passed is deleted too, what is installed is the folder");
}

#[test]
fn ext_026_there_is_no_install_from_a_file_or_an_address_only_from_an_entry_and_its_downloads() {
    // the installer takes an `Expected` (id, version, target: the fields of an index entry) and the three downloaded files:
    // an entry gives them (`Entry::expected`), nothing else builds a request from a path or an address
    let entry = entry("zammad", SHALE, "linux-x86_64");
    let e = entry.expected(linux());
    assert_eq!((e.id, e.version, e.target), ("zammad", SHALE, linux()));
}

// ---------------------------------------------------------------- EXT-032

#[test]
fn ext_032_only_the_owners_key_signs_a_package_and_a_package_holds_what_the_manifest_names() {
    let env = Env::new("032");
    let e = exp("zammad", SHALE);
    let bytes = archive(&good_manifest("zammad", SHALE, ""), "shale-source-zammad", &[]);
    let signed_by_someone_else = write_files(&env.dir, "x", &e, &bytes, SEED + 9, &e.namespace());
    assert!(env.store().stage(&e, &signed_by_someone_else.downloaded(), &env.ctx(SHALE)).is_err());
    // the key the app trusts is the updater's key: a key parameter that tests replace, never a setting
    let release = crate::update::sshsig::release_key();
    assert_ne!(release, env.key, "the tests sign with their own key, the app with the built-in one");
    let signed_with_the_test_key = good(&env.dir, "y", "zammad", SHALE, "");
    let app = Context { key: &release, shale_version: SHALE, host_protocol: &HOST };
    assert!(env.store().stage(&e, &signed_with_the_test_key.downloaded(), &app).is_err(), "a package signed with a key that is not the built-in one is refused");
}

// ---------------------------------------------------------------- EXT-027 and EXT-082: the index

fn entry(id: &str, version: &str, target: &str) -> Entry {
    let file = format!("shale-addon-{id}-{version}-{target}.tar.gz");
    Entry {
        id: id.into(),
        version: version.into(),
        target: target.into(),
        url: format!("https://example.test/releases/download/v{version}/{file}"),
        sha256: sha256_hex(file.as_bytes()),
        size: 1234,
        capabilities: Capabilities { network: true, ..Default::default() },
        links: vec![],
    }
}

fn index(version: u64, expires: u64, entries: Vec<Entry>) -> Vec<u8> {
    serde_json::to_vec(&Index { version, expires, entries }).unwrap()
}

fn signed(bytes: &[u8]) -> String {
    sign(SEED, NAMESPACE, bytes)
}

const NOW: u64 = 1_800_000_000;

#[test]
fn ext_082_a_signed_index_is_read_and_a_listing_is_per_version_and_system() {
    let bytes = index(5, NOW + 100, vec![entry("zammad", SHALE, "linux-x86_64"), entry("zammad", SHALE, "macos-arm64"), entry("zammad", "0.8.0", "linux-x86_64"), entry("future", SHALE, "freebsd-x86_64")]);
    let got = Index::verify(&bytes, &signed(&bytes), &public(SEED), NOW, 0).unwrap();
    assert_eq!((got.version, got.expires, got.entries.len()), (5, NOW + 100, 4));
    assert_eq!(got.entries[0].size, 1234);
    assert!(got.entries[0].capabilities.network);
    let listed: Vec<&str> = got.listing(SHALE, linux()).map(|e| e.id.as_str()).collect();
    assert_eq!(listed, ["zammad"], "only the running version and this system, and an unknown system is never chosen");
    assert!(got.entry_for("zammad", SHALE, linux()).is_some());
}

#[test]
fn ext_027_a_lower_version_is_refused_with_the_reason_and_the_same_version_is_the_same_index() {
    let bytes = index(5, NOW + 100, vec![]);
    let sig = signed(&bytes);
    let why = Index::verify(&bytes, &sig, &public(SEED), NOW, 6).unwrap_err();
    assert!(why.contains("version 5") && why.contains("version 6") && why.contains("older"), "{why}");
    assert!(Index::verify(&bytes, &sig, &public(SEED), NOW, 5).is_ok());
    assert!(Index::verify(&bytes, &sig, &public(SEED), NOW, 4).is_ok());
}

#[test]
fn ext_027_an_expired_index_is_refused_with_the_reason() {
    let bytes = index(5, NOW, vec![]);
    let sig = signed(&bytes);
    let why = Index::verify(&bytes, &sig, &public(SEED), NOW, 0).unwrap_err();
    assert!(why.contains("expired"), "{why}");
    assert!(Index::verify(&bytes, &sig, &public(SEED), NOW - 1, 0).is_ok(), "the last second before it expires");
    assert!(Index::verify(&bytes, &sig, &public(SEED), NOW + 1, 0).is_err());
}

#[test]
fn ext_082_an_index_with_another_key_namespace_or_changed_bytes_is_refused_before_it_is_read() {
    let bytes = index(5, NOW + 100, vec![]);
    let key = public(SEED);
    assert!(Index::verify(&bytes, &sign(SEED + 1, NAMESPACE, &bytes), &key, NOW, 0).unwrap_err().contains("not signed by the owner"));
    assert!(Index::verify(&bytes, &sign(SEED, "shale-addon/zammad/0.9.0/linux-x86_64", &bytes), &key, NOW, 0).is_err(), "a package's signature is not an index");
    assert!(Index::verify(&bytes, &sign(SEED, "shale-release/addons.json", &bytes), &key, NOW, 0).is_err());
    let other = index(9, NOW + 100, vec![]);
    assert!(Index::verify(&other, &signed(&bytes), &key, NOW, 0).is_err(), "changed after signing");
    // signed but not an index: damaged, said so
    let junk = b"[1, 2, 3]".to_vec();
    assert!(Index::verify(&junk, &signed(&junk), &key, NOW, 0).unwrap_err().contains("damaged"));
    let big = vec![b' '; MAX_INDEX + 1];
    assert!(Index::verify(&big, &signed(&big), &key, NOW, 0).unwrap_err().contains("larger"));
}

#[test]
fn ext_082_one_bad_entry_refuses_the_whole_index() {
    let key = public(SEED);
    let mut cases: Vec<(&str, Entry)> = Vec::new();
    for (what, change) in [
        ("an id with a slash", (|e: &mut Entry| e.id = "a/b".into()) as fn(&mut Entry)),
        ("a version that is a path", |e| e.version = "../1.0.0".into()),
        ("a short hash", |e| e.sha256 = "abc".into()),
        ("a hash in upper case", |e| e.sha256 = "A".repeat(64)),
        ("no size", |e| e.size = 0),
        ("a size over the limit", |e| e.size = MAX_PACKAGE + 1),
        ("an http address", |e| e.url = e.url.replacen("https", "http", 1)),
        ("a file address", |e| e.url = "file:///etc/passwd".into()),
        ("a space in the address", |e| e.url = format!("{} x", e.url)),
    ] {
        let mut e = entry("zammad", SHALE, "linux-x86_64");
        change(&mut e);
        cases.push((what, e));
    }
    for (what, bad) in cases {
        let bytes = index(5, NOW + 100, vec![entry("fine", SHALE, "linux-x86_64"), bad]);
        assert!(Index::verify(&bytes, &signed(&bytes), &key, NOW, 0).is_err(), "{what}");
    }
}

#[test]
fn ext_030_the_index_offers_only_the_running_version_and_an_address_that_names_the_package() {
    let mut elsewhere = entry("zammad", NEXT, "linux-x86_64");
    elsewhere.url = "https://example.test/releases/download/v0.9.1/something-else.tar.gz".into();
    let idx = Index { version: 1, expires: NOW + 1, entries: vec![entry("zammad", NEXT, "linux-x86_64"), entry("zammad", SHALE, "linux-x86_64"), entry("other", SHALE, "windows-x86_64"), elsewhere] };
    assert_eq!(idx.entry_for("zammad", SHALE, linux()).unwrap().version, SHALE);
    assert_eq!(idx.entry_for("zammad", NEXT, linux()).unwrap().version, NEXT);
    assert!(idx.entry_for("zammad", "0.8.0", linux()).is_none(), "a package built for another Shale is not offered");
    assert!(idx.entry_for("other", SHALE, linux()).is_none());
    assert!(idx.entry_for("other", SHALE, Target { os: Os::Windows, arch: Arch::X86_64 }).is_some());
    let only_wrong_address = Index { version: 1, expires: NOW + 1, entries: vec![idx.entries[3].clone()] };
    assert!(only_wrong_address.entry_for("zammad", NEXT, linux()).is_none(), "the address must end in the package's file name");
}

#[test]
fn ext_082_the_last_seen_version_is_kept_in_the_state_and_a_damaged_state_is_not_an_empty_one() {
    let env = Env::new("082-state");
    let store = env.store();
    assert_eq!(store.state().unwrap(), AddonsState::default(), "no file: version 0");
    let mut state = AddonsState { index_version: 12, ..Default::default() };
    state.installed.insert("zammad".into(), SHALE.into());
    state.save(&store.state_path()).unwrap();
    assert_eq!(store.state().unwrap(), state);
    assert_eq!(store.state().unwrap().index_version, 12);
    std::fs::write(store.state_path(), "{ not json").unwrap();
    let why = store.state().unwrap_err();
    assert!(why.contains("damaged") && why.contains("not replaced"), "{why}");
    assert!(store.clean().is_err() && store.stage(&exp("zammad", SHALE), &good(&env.dir, "d", "zammad", SHALE, "").downloaded(), &env.ctx(SHALE)).is_err());
    assert!(!env.dir.join("data").join("shale").join("addon-programs").join("zammad").join(".staging").exists());
}

// ---------------------------------------------------------------- EXT-028: re-consent

#[test]
fn ext_028_widening_names_what_was_off_and_is_on_now() {
    let none = Capabilities::default();
    let all = Capabilities { network: true, oauth: true, programs: true, notify: true, archive: true, compose: true, storage: false };
    assert_eq!(widened(&none, &all), ["network", "oauth", "programs", "notify", "archive", "compose"]);
    assert!(widened(&all, &none).is_empty(), "less is not asked");
    assert!(widened(&all, &all).is_empty());
    assert_eq!(widened(&Capabilities { network: true, ..Default::default() }, &Capabilities { network: true, oauth: true, ..Default::default() }), ["oauth"]);
}

/// Installs `zammad` at `version` with `head` as the top-level keys of its manifest.
fn install_reading(env: &Env, tag: &str, version: &str, head: &str) -> Outcome {
    let e = exp("zammad", version);
    let text = format!("{head}\n{}", good_manifest("zammad", version, ""));
    let files = write_files(&env.dir, tag, &e, &archive(&text, &linux().helper_name("zammad"), &[]), SEED, &e.namespace());
    env.store().install(&e, &files.downloaded(), &env.ctx(version), false).unwrap()
}

// spec: EXT-028, EXT-442
#[test]
fn ext_442_an_update_that_may_write_more_names_the_key_and_a_narrower_one_does_not() {
    let reading = |head: &str| toml::from_str::<Manifest>(&format!("{head}\n{}", good_manifest("zammad", SHALE, ""))).unwrap();
    let never = reading("");
    let only = reading("read_only = true");
    let search = reading("read_only = true\nread_posts = [\"/api/search\"]");
    let other = reading("read_only = true\nread_posts = [\"/api/other\"]");
    assert_eq!(widened_reads(&only, &never), Some("read_only"));
    assert_eq!(widened_reads(&search, &never), Some("read_only"));
    assert_eq!(widened_reads(&only, &search), Some("read_posts"));
    assert_eq!(widened_reads(&search, &other), Some("read_posts"));
    for (old, new) in [(&search, &only), (&search, &search), (&never, &only), (&never, &search), (&never, &never)] {
        assert_eq!(widened_reads(old, new), None);
    }
}

// spec: EXT-028, EXT-442
#[test]
fn ext_442_an_update_that_drops_read_only_or_adds_a_post_path_asks_again() {
    let env = Env::new("442-ask");
    assert!(matches!(install_reading(&env, "v1", SHALE, "read_only = true"), Outcome::Installed(_)));
    let Outcome::AsksAgain(staged) = install_reading(&env, "v2", NEXT, "read_only = true\nread_posts = [\"/api/search\"]") else { panic!("a new post path should ask") };
    assert_eq!(staged.added, ["read_posts"]);
    env.store().discard(*staged);
    let Outcome::AsksAgain(staged) = install_reading(&env, "v3", NEXT, "") else { panic!("dropping read_only should ask") };
    assert_eq!(staged.added, ["read_only"]);
    assert_eq!(installed_version(&env, "zammad").as_deref(), Some(SHALE), "the old version is still the one in use");
}

// spec: EXT-028, EXT-593
#[test]
fn ext_593_an_update_that_adds_or_widens_a_write_form_asks_again() {
    let reading = |forms: &[(&str, &str)]| {
        let forms: String = forms.iter().map(|(m, p)| format!("[[shared_lists.write]]\nmethod = \"{m}\"\npath = \"{p}\"\n")).collect();
        toml::from_str::<Manifest>(&format!("read_only = true\n{}\n[shared_lists]\nname = \"Lists\"\nicon = \"list\"\n{forms}", good_manifest("zammad", SHALE, ""))).unwrap()
    };
    let none = reading(&[]);
    let put = reading(&[("PUT", "/api/a/1")]);
    let wider = reading(&[("PUT", "/api/a/{id}")]);
    let other = reading(&[("DELETE", "/api/a/1")]);
    let both = reading(&[("PUT", "/api/a/1"), ("DELETE", "/api/a/1")]);
    for (old, new) in [(&none, &put), (&put, &wider), (&put, &other), (&put, &both)] {
        assert_eq!(widened_reads(old, new), Some("shared_lists.write"));
    }
    for (old, new) in [(&put, &put), (&put, &none), (&both, &put)] {
        assert_eq!(widened_reads(old, new), None);
    }
}

// spec: EXT-028, EXT-490
#[test]
fn ext_490_an_update_that_adds_or_widens_the_storage_asks_again() {
    let env = Env::new("490-ask");
    let storage = |files: &str, size: u64| {
        let entries: String = files.split(' ').map(|f| format!("[[storage.files]]\nglob = \"{f}\"\n")).collect();
        format!("[storage]\nwhy = \"Keys\"\nmax_size = {size}\n{entries}")
    };
    assert!(matches!(install(&env, "v1", "zammad", SHALE, "", false).unwrap(), Outcome::Installed(_)));
    let Outcome::AsksAgain(staged) = install(&env, "v2", "zammad", NEXT, &storage("a.db", 10), false).unwrap() else { panic!("a new storage should ask") };
    assert_eq!(staged.added, ["storage"]);
    env.store().discard(*staged);
    assert!(matches!(install(&env, "v3", "zammad", NEXT, &storage("a.db", 10), true).unwrap(), Outcome::Installed(_)));
    // the same and less is not asked
    assert!(matches!(install(&env, "v4", "zammad", SHALE, &storage("a.db", 5), false).unwrap(), Outcome::Installed(_)));
    for (tag, wider) in [("v5", storage("a.db", 6)), ("v6", storage("a.db b.db", 5))] {
        let Outcome::AsksAgain(staged) = install(&env, tag, "zammad", NEXT, &wider, false).unwrap() else { panic!("{wider} should ask") };
        assert_eq!(staged.added, ["storage"]);
        env.store().discard(*staged);
    }
}

#[test]
fn ext_028_an_update_that_widens_the_capabilities_asks_again_and_installs_nothing_until_it_is_confirmed() {
    let env = Env::new("028-ask");
    install(&env, "v1", "zammad", SHALE, "network = true", false).unwrap();
    let Outcome::AsksAgain(staged) = install(&env, "v2", "zammad", NEXT, "network = true\nprograms = true\noauth = true", false).unwrap() else { panic!("it should ask again") };
    assert_eq!(staged.added, ["oauth", "programs"]);
    assert_eq!((staged.id.as_str(), staged.version.as_str(), staged.target), ("zammad", NEXT, linux()));
    assert!(staged.manifest.capabilities.programs);
    assert_eq!(installed_version(&env, "zammad").as_deref(), Some(SHALE), "the old version is still the one in use");
    assert!(env.store().helper("zammad", linux()).unwrap().starts_with(env.store().program_dir("zammad", SHALE)));
    assert!(staged.dir.is_dir(), "the unpacked package waits, so the person's yes needs no second download");
    let done = installer(Kind::InApp, env.store(), linux(), NEXT, PathBuf::new()).confirm(*staged).unwrap();
    assert_eq!((done.id.as_str(), done.version.as_str()), ("zammad", NEXT));
    assert_eq!(installed_version(&env, "zammad").as_deref(), Some(NEXT));
    assert_eq!(env.store().helper("zammad", linux()), Some(done.helper));
}

#[test]
fn ext_028_a_no_deletes_the_waiting_package_and_keeps_the_old_version() {
    let env = Env::new("028-no");
    install(&env, "v1", "zammad", SHALE, "", false).unwrap();
    let Outcome::AsksAgain(staged) = install(&env, "v2", "zammad", NEXT, "network = true", false).unwrap() else { panic!("it should ask again") };
    let dir = staged.dir.clone();
    installer(Kind::InApp, env.store(), linux(), NEXT, PathBuf::new()).cancel(*staged);
    assert!(!dir.exists());
    assert_eq!(installed_version(&env, "zammad").as_deref(), Some(SHALE));
    assert!(env.store().helper("zammad", linux()).is_some());
}

#[test]
fn ext_028_the_same_less_and_a_first_install_ask_nothing_and_a_given_consent_installs() {
    let env = Env::new("028-fine");
    // a first install: the click on Install is the consent
    assert!(matches!(install(&env, "v1", "zammad", SHALE, "network = true\noauth = true", false).unwrap(), Outcome::Installed(_)));
    // the same capabilities and fewer
    assert!(matches!(install(&env, "v2", "zammad", NEXT, "network = true\noauth = true", false).unwrap(), Outcome::Installed(_)));
    assert!(matches!(install(&env, "v3", "zammad", SHALE, "network = true", false).unwrap(), Outcome::Installed(_)));
    // wider, with the consent given
    let Outcome::Installed(i) = install(&env, "v4", "zammad", NEXT, "network = true\ncompose = true", true).unwrap() else { panic!("consent was given") };
    assert_eq!(i.version, NEXT);
    assert!(env.store().manifest_of("zammad").unwrap().capabilities.compose);
}

// ---------------------------------------------------------------- EXT-030: same tag and protocol

#[test]
fn ext_030_the_protocol_range_is_checked_against_what_the_host_speaks_as_values() {
    let v = ProtocolVersion::new;
    let range = |a: (u32, u32), b: (u32, u32)| ProtocolRange { min: v(a.0, a.1), max: v(b.0, b.1) };
    assert!(speaks(&range((1, 0), (1, 0)), &[v(1, 0)]));
    assert!(speaks(&range((1, 0), (1, 3)), &[v(1, 0)]), "the host's minor is the lower, the add-on copes");
    assert!(speaks(&range((1, 0), (1, 0)), &[v(1, 2)]), "an older add-on of a newer host: the lower minor");
    assert!(!speaks(&range((1, 1), (1, 3)), &[v(1, 0)]), "an add-on that needs a newer minor than the host has");
    assert!(!speaks(&range((2, 0), (2, 1)), &[v(1, 0)]), "a newer major");
    assert!(!speaks(&range((1, 0), (1, 9)), &[v(2, 0)]), "an add-on that stops at an older major");
    assert!(speaks(&range((1, 0), (2, 0)), &[v(1, 0), v(2, 0)]));
    assert!(!speaks(&range((1, 0), (1, 0)), &[]));
}

#[test]
fn ext_030_a_package_for_another_shale_version_is_not_installed() {
    let env = Env::new("030-tag");
    let files = good(&env.dir, "dl", "zammad", NEXT, "");
    let why = env.store().stage(&exp("zammad", NEXT), &files.downloaded(), &env.ctx(SHALE)).unwrap_err();
    assert!(why.contains("same tag"), "{why}");
    assert!(files.gone());
    assert!(env.store().state().unwrap().installed.is_empty());
    // a manifest that says another version than the file name is refused as well (EXT-026), so the pair cannot be played
    let e = exp("zammad", SHALE);
    let lie = write_files(&env.dir, "lie", &e, &archive(&good_manifest("zammad", NEXT, ""), "shale-source-zammad", &[]), SEED, &e.namespace());
    assert!(env.store().stage(&e, &lie.downloaded(), &env.ctx(SHALE)).is_err());
}

#[test]
fn ext_030_a_newer_add_on_the_host_cannot_speak_keeps_the_old_one() {
    let env = Env::new("030-protocol");
    install(&env, "v1", "zammad", SHALE, "", false).unwrap();
    let helper = env.store().helper("zammad", linux()).unwrap();
    let e = exp("zammad", NEXT);
    let future = write_files(&env.dir, "v2", &e, &archive(&manifest("zammad", NEXT, linux(), "", ("2.0", "2.4")), "shale-source-zammad", &[]), SEED, &e.namespace());
    let why = env.store().install(&e, &future.downloaded(), &env.ctx(NEXT), true).unwrap_err();
    assert!(why.contains("protocol") && why.contains("2.0") && why.contains("stays"), "{why}");
    assert!(future.gone());
    assert_eq!(installed_version(&env, "zammad").as_deref(), Some(SHALE));
    assert_eq!(env.store().helper("zammad", linux()), Some(helper));
    assert!(env.store().helper("zammad", linux()).unwrap().is_file());
}

// ---------------------------------------------------------------- EXT-081: where it lives, and atomic

#[test]
fn ext_081_a_package_is_in_a_program_folder_apart_from_the_data_folder_of_its_add_on() {
    let env = Env::new("081-layout");
    let store = env.store();
    let data = env.dir.join("data");
    assert_eq!(store.program_dir("zammad", SHALE), data.join("shale").join("addon-programs").join("zammad").join(SHALE));
    assert_eq!(store.state_path(), data.join("shale").join("addons-state.json"));
    let work = crate::extension::launch::work_dir(&data, "zammad");
    assert!(!store.program_dir("zammad", SHALE).starts_with(&work) && !work.starts_with(store.programs_dir()), "the helper's folder to write and its program do not overlap");
    install(&env, "v1", "zammad", SHALE, "", false).unwrap();
    let helper = store.helper("zammad", linux()).unwrap();
    assert_eq!(helper, store.program_dir("zammad", SHALE).join("shale-source-zammad"));
    assert!(!work.exists(), "installing makes no data folder: the helper's first start does");
    // the sandbox policy of a helper with `[storage]` writes only its data folder and reads the program
    let policy = crate::extension::sandbox::policy(&helper, &work, &Capabilities { storage: true, ..Capabilities::default() });
    let abs = |p: &Path| std::path::absolute(p).unwrap();
    assert!(policy.write.iter().all(|w| !abs(&helper).starts_with(w)), "the program is not writable: {:?}", policy.write);
    assert!(policy.write.contains(&abs(&work)));
}

#[test]
fn ext_081_an_install_puts_the_new_version_in_place_and_removes_the_old_one_after_the_state_names_it() {
    let env = Env::new("081-upgrade");
    install(&env, "v1", "zammad", SHALE, "", false).unwrap();
    install(&env, "other", "paperless", SHALE, "", false).unwrap();
    assert!(env.store().program_dir("zammad", SHALE).is_dir());
    install(&env, "v2", "zammad", NEXT, "", false).unwrap();
    let store = env.store();
    assert!(store.program_dir("zammad", NEXT).is_dir());
    assert!(!store.program_dir("zammad", SHALE).exists(), "the old version is removed");
    assert!(!store.programs_dir().join("zammad").join(".staging").exists());
    assert_eq!(installed_version(&env, "zammad").as_deref(), Some(NEXT));
    assert_eq!(installed_version(&env, "paperless").as_deref(), Some(SHALE), "another add-on is not touched");
    assert!(store.program_dir("paperless", SHALE).is_dir());
    assert_eq!(store.manifest_of("zammad").unwrap().version, NEXT);
}

#[test]
fn ext_081_a_failed_update_leaves_the_old_version_installed_and_runnable() {
    let env = Env::new("081-failed");
    install(&env, "v1", "zammad", SHALE, "", false).unwrap();
    let helper = env.store().helper("zammad", linux()).unwrap();
    // a package that fails each check in turn
    let e = exp("zammad", NEXT);
    let m = good_manifest("zammad", NEXT, "");
    let bad_sig = write_files(&env.dir, "a", &e, &archive(&m, "shale-source-zammad", &[]), SEED + 1, &e.namespace());
    let no_helper = write_files(&env.dir, "b", &e, &tar_gz(&[tar_entry("manifest.toml", b'0', m.as_bytes())]), SEED, &e.namespace());
    let escape = write_files(&env.dir, "c", &e, &archive(&m, "shale-source-zammad", &[tar_entry("../x", b'0', b"x")]), SEED, &e.namespace());
    for files in [bad_sig, no_helper, escape] {
        assert!(env.store().install(&e, &files.downloaded(), &env.ctx(NEXT), true).is_err());
        assert!(files.gone());
        assert_eq!(installed_version(&env, "zammad").as_deref(), Some(SHALE));
        assert_eq!(env.store().helper("zammad", linux()), Some(helper.clone()));
        assert!(env.store().program_dir("zammad", SHALE).join("manifest.toml").is_file());
        assert!(!env.store().program_dir("zammad", NEXT).exists());
        assert!(!env.store().programs_dir().join("zammad").join(".staging").exists());
    }
}

#[test]
fn ext_081_a_commit_that_fails_puts_the_installed_version_back() {
    let env = Env::new("081-commit");
    install(&env, "v1", "zammad", SHALE, "", false).unwrap();
    // the same version again: the installed folder is put aside to make room, and must come back when the move fails
    let files = good(&env.dir, "v1b", "zammad", SHALE, "");
    let staged = env.store().stage(&exp("zammad", SHALE), &files.downloaded(), &env.ctx(SHALE)).unwrap();
    std::fs::remove_dir_all(&staged.dir).unwrap();
    assert!(env.store().commit(staged).unwrap_err().contains("stays"));
    assert_eq!(installed_version(&env, "zammad").as_deref(), Some(SHALE));
    assert!(env.store().helper("zammad", linux()).unwrap().is_file());
    assert!(!env.store().programs_dir().join("zammad").join(format!(".old-{SHALE}")).exists());
    // and a new install of the same version replaces it
    // (the new manifest widens the capabilities, so it needs the person's yes, EXT-028)
    install(&env, "v1c", "zammad", SHALE, "network = true", true).unwrap();
    assert!(env.store().manifest_of("zammad").unwrap().capabilities.network);
    assert!(!env.store().programs_dir().join("zammad").join(format!(".old-{SHALE}")).exists());
}

#[test]
fn ext_081_clean_removes_staging_folders_and_versions_the_state_does_not_name() {
    let env = Env::new("081-clean");
    install(&env, "v1", "zammad", SHALE, "", false).unwrap();
    let store = env.store();
    let id_dir = store.programs_dir().join("zammad");
    std::fs::create_dir_all(id_dir.join(".staging")).unwrap();
    std::fs::create_dir_all(id_dir.join(".old-0.9.0")).unwrap();
    std::fs::create_dir_all(id_dir.join("0.8.0")).unwrap();
    std::fs::create_dir_all(store.programs_dir().join("gone").join("0.9.0")).unwrap();
    store.clean().unwrap();
    let mut left: Vec<String> = std::fs::read_dir(&id_dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    left.sort();
    assert_eq!(left, [SHALE]);
    assert!(!store.programs_dir().join("gone").exists(), "an add-on the state does not know");
    assert!(store.helper("zammad", linux()).is_some());
    Store::new(env.dir.join("nothing-here")).clean().unwrap();
}

// ---------------------------------------------------------------- EXT-036, EXT-037, EXT-083: installers

fn mac() -> Target {
    Target { os: Os::Mac, arch: Arch::Arm64 }
}

#[test]
fn ext_036_the_installer_is_chosen_by_system_as_values() {
    assert_eq!(Kind::choose(Os::Linux, false), Kind::InApp);
    assert_eq!(Kind::choose(Os::Windows, false), Kind::InApp);
    assert_eq!(Kind::choose(Os::Mac, false), Kind::MacBundle);
    assert_eq!(Kind::choose(Os::Linux, true), Kind::Flatpak);
    assert_eq!(Kind::choose(Os::Mac, true), Kind::Flatpak);
    assert!(Kind::InApp.refusal().is_none());
    assert!(Kind::MacBundle.refusal().unwrap().contains("macOS"));
    assert!(Kind::Flatpak.refusal().unwrap().contains("Flatpak"));
    assert!(linux().downloads() && Target { os: Os::Windows, arch: Arch::X86_64 }.downloads() && !mac().downloads());
}

#[test]
fn ext_036_nothing_is_downloaded_for_macos_even_when_asked_directly() {
    let env = Env::new("036-mac");
    let e = Expected { id: "zammad", version: SHALE, target: mac() };
    let files = write_files(&env.dir, "dl", &e, &archive(&manifest("zammad", SHALE, mac(), "", ("1.0", "1.0")), "shale-source-zammad", &[]), SEED, &e.namespace());
    let why = env.store().stage(&e, &files.downloaded(), &env.ctx(SHALE)).unwrap_err();
    assert!(why.contains("part of the app"), "{why}");
    assert!(env.store().state().unwrap().installed.is_empty());
}

#[test]
fn ext_037_every_kind_is_an_installer_and_a_build_that_ships_its_add_ons_refuses_an_install() {
    let env = Env::new("037");
    let shipped = env.dir.join("shipped");
    std::fs::create_dir_all(&shipped).unwrap();
    std::fs::write(shipped.join("shale-source-zammad"), b"x").unwrap();
    for kind in [Kind::InApp, Kind::MacBundle, Kind::Flatpak] {
        let target = if kind == Kind::MacBundle { mac() } else { linux() };
        let inst = installer(kind, env.store(), target, SHALE, shipped.clone());
        assert_eq!(inst.kind(), kind);
        let files = good(&env.dir, "dl", "paperless", SHALE, "");
        let e = exp("paperless", SHALE);
        let req = Request { expected: e, files: files.downloaded(), context: env.ctx(SHALE), consent: false };
        let got = inst.install(&req);
        match kind {
            Kind::InApp => {
                assert!(matches!(got, Ok(Outcome::Installed(_))));
                let both = [Shipped { id: "paperless".into(), version: SHALE.into() }, Shipped { id: "zammad".into(), version: SHALE.into() }];
                assert_eq!(inst.installed(), both, "the download and the helper that ships next to the executable");
                assert!(inst.helper("paperless").is_some());
                assert_eq!(inst.helper("zammad"), Some(shipped.join("shale-source-zammad")));
            }
            _ => {
                assert_eq!(got.unwrap_err(), kind.refusal().unwrap());
                assert!(files.package.exists(), "it is no download of the app's to delete");
                assert_eq!(inst.installed(), [Shipped { id: "zammad".into(), version: SHALE.into() }], "what the build ships");
                assert_eq!(inst.helper("zammad"), Some(shipped.join("shale-source-zammad")));
                assert!(inst.helper("paperless").is_none());
            }
        }
    }
}

#[test]
fn ext_037_a_waiting_package_cannot_be_confirmed_by_an_installer_that_installs_nothing() {
    let env = Env::new("037-confirm");
    install(&env, "v1", "zammad", SHALE, "", false).unwrap();
    let Outcome::AsksAgain(staged) = install(&env, "v2", "zammad", NEXT, "network = true", false).unwrap() else { panic!("it should ask again") };
    let flatpak = installer(Kind::Flatpak, env.store(), linux(), SHALE, env.dir.join("none"));
    let dir = staged.dir.clone();
    assert!(flatpak.confirm(*staged).unwrap_err().contains("Flatpak"));
    assert!(dir.is_dir(), "a refusal does not touch the waiting package");
    let Outcome::AsksAgain(staged) = install(&env, "v3", "zammad", NEXT, "network = true", false).unwrap() else { panic!("it should ask again") };
    flatpak.cancel(*staged);
}

#[test]
fn ext_083_what_a_build_ships_is_listed_by_its_helper_files_at_shales_version() {
    let env = Env::new("083");
    let dir = env.dir.join("bundle");
    std::fs::create_dir_all(dir.join("shale-source-folder")).unwrap();
    for name in ["shale-source-zammad", "shale-source-paperless", "shale-source-Bad", "shale-source-", "shale-source-a.b", "shale", "shale-source-win.exe", "notes.txt"] {
        std::fs::write(dir.join(name), b"x").unwrap();
    }
    let bundled = installer(Kind::MacBundle, env.store(), mac(), SHALE, dir.clone());
    let ids = |i: &dyn crate::extension::package::installer::Installer| i.installed().into_iter().map(|s| s.id).collect::<Vec<_>>();
    assert_eq!(ids(bundled.as_ref()), ["paperless", "zammad"], "a folder, an invalid id and other files are not helpers, and `.exe` is a suffix only of a Windows helper");
    assert!(bundled.installed().iter().all(|s| s.version == SHALE));
    assert_eq!(bundled.helper("zammad"), Some(dir.join("shale-source-zammad")));
    assert_eq!(bundled.helper("folder"), None, "a folder is no helper");
    assert_eq!(bundled.helper("../zammad"), None);
    let windows = Target { os: Os::Windows, arch: Arch::X86_64 };
    let on_windows = installer(Kind::Flatpak, env.store(), windows, SHALE, dir.clone());
    assert_eq!(ids(on_windows.as_ref()), ["win"], "the helper of a Windows build is `shale-source-<id>.exe`");
    assert_eq!(on_windows.helper("win"), Some(dir.join("shale-source-win.exe")));
    assert_eq!(on_windows.helper("zammad"), None);
    let missing = installer(Kind::MacBundle, env.store(), mac(), SHALE, env.dir.join("missing"));
    assert!(missing.installed().is_empty());
}

// spec: EXT-083 (owner decision of 2026-12-04, EXT-106, EXT-107)
#[test]
fn ext_083_a_helper_next_to_the_executable_wins_over_a_download_and_is_not_installed_over() {
    let env = Env::new("083-next-to");
    install(&env, "v1", "zammad", SHALE, "", false).unwrap();
    install(&env, "v2", "paperless", SHALE, "", false).unwrap();
    let dir = env.dir.join("exe-dir");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shale-source-zammad"), b"x").unwrap();
    std::fs::write(dir.join("shale-source-calendar"), b"x").unwrap();
    let inst = installer(Kind::InApp, env.store(), linux(), SHALE, dir.clone());
    let at = |id: &str, version: &str| Shipped { id: id.into(), version: version.into() };
    assert_eq!(inst.installed(), [at("calendar", SHALE), at("paperless", SHALE), at("zammad", SHALE)], "each id once, the shipped ones at Shale's version");
    assert_eq!(inst.helper("zammad"), Some(dir.join("shale-source-zammad")), "the shipped helper is preferred to the downloaded one");
    assert_eq!(inst.helper("paperless"), env.store().helper("paperless", linux()), "a download of an id that does not ship stays");
    let files = good(&env.dir, "dl", "calendar", SHALE, "");
    let req = Request { expected: exp("calendar", SHALE), files: files.downloaded(), context: env.ctx(SHALE), consent: false };
    assert!(inst.install(&req).unwrap_err().contains("ships with the app"));
    assert!(files.package.exists(), "a refused install does not delete the download");
    assert!(env.store().helper("calendar", linux()).is_none() && !env.store().state().unwrap().installed.contains_key("calendar"));
    let windows = Target { os: Os::Windows, arch: Arch::X86_64 };
    std::fs::write(dir.join("shale-source-win.exe"), b"x").unwrap();
    let on_windows = installer(Kind::InApp, env.store(), windows, SHALE, dir.clone());
    assert_eq!(on_windows.installed().iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["paperless", "win", "zammad"], "on Windows only `.exe` helpers ship; the state's downloads stay listed");
}

// spec: EXT-106, EXT-086
#[test]
fn ext_106_the_manifest_next_to_a_shipped_helper_is_read_and_one_of_another_add_on_is_not() {
    let env = Env::new("106-manifest");
    let dir = env.dir.join("exe-dir-manifest");
    std::fs::create_dir_all(&dir).unwrap();
    for id in ["zammad", "other", "plain"] {
        std::fs::write(dir.join(format!("shale-source-{id}")), b"x").unwrap();
    }
    std::fs::write(dir.join("shale-source-zammad.toml"), good_manifest("zammad", SHALE, "network = true")).unwrap();
    // a manifest that says another id, and one that is not a manifest, are not the add-on's
    std::fs::write(dir.join("shale-source-other.toml"), good_manifest("zammad", SHALE, "")).unwrap();
    std::fs::write(dir.join("shale-source-plain.toml"), "this is = not a [manifest").unwrap();
    for kind in [Kind::InApp, Kind::MacBundle, Kind::Flatpak] {
        let inst = installer(kind, env.store(), linux(), SHALE, dir.clone());
        let m = inst.manifest("zammad").expect("the shipped manifest is read");
        assert!(m.capabilities.network && m.id == "zammad", "{kind:?}");
        assert!(inst.manifest("other").is_none() && inst.manifest("plain").is_none() && inst.manifest("absent").is_none(), "{kind:?}");
    }
    assert_eq!(crate::extension::package::installer::shipped_manifest_name("zammad"), "shale-source-zammad.toml");
    // a manifest without its helper is nobody's
    std::fs::remove_file(dir.join("shale-source-zammad")).unwrap();
    assert!(installer(Kind::InApp, env.store(), linux(), SHALE, dir).manifest("zammad").is_none());
}

#[test]
fn ext_083_the_helper_path_for_the_launcher_comes_from_the_installer() {
    let env = Env::new("083-launch");
    install(&env, "v1", "zammad", SHALE, "", false).unwrap();
    let inst = installer(Kind::InApp, env.store(), linux(), SHALE, PathBuf::new());
    let helper = inst.helper("zammad").unwrap();
    let launcher = crate::extension::launch::ProcessLauncher::new("zammad", helper, env.dir.join("data"));
    assert!(launcher.is_ok());
}

// ---------------------------------------------------------------- EXT-132: the sinks of a manifest

fn with_sink(extra: &str) -> String {
    format!("{}\n[[sinks]]\nid = \"push\"\nname = \"Wiki\"\npush_label = \"Push to the wiki\"\n{extra}\n", good_manifest("zammad", SHALE, ""))
}

fn stage_manifest(env: &Env, tag: &str, manifest: &str) -> Result<(), String> {
    let e = exp("zammad", SHALE);
    let files = write_files(&env.dir, tag, &e, &archive(manifest, "shale-source-zammad", &[]), SEED, &e.namespace());
    env.store().stage(&e, &files.downloaded(), &env.ctx(SHALE)).map(|_| ())
}

// spec: EXT-132
#[test]
fn ext_132_a_sink_with_a_bad_key_or_an_unknown_choose_is_refused() {
    let env = Env::new("132-sinks");
    stage_manifest(&env, "good", &with_sink("choose = \"publish_rules\"")).unwrap();
    for (tag, extra) in [("choose", "choose = \"everything\""), ("login", "credentials = [\"kerberos\"]")] {
        let env = Env::new(&format!("132-sinks-{tag}"));
        let why = stage_manifest(&env, tag, &with_sink(extra)).unwrap_err();
        assert!(why.contains("sink"), "{tag}: {why}");
        assert!(env.store().state().unwrap().installed.is_empty());
    }
    let env = Env::new("132-sinks-key");
    let why = stage_manifest(&env, "key", &with_sink("").replace("id = \"push\"", "id = \"Push/..\"")).unwrap_err();
    assert!(why.contains("sink.id"), "{why}");
}

// ---------------------------------------------------------------- EXT-238 to EXT-242: links

// spec: EXT-240
#[test]
fn ext_240_a_package_with_an_unknown_place_installs_and_keeps_its_valid_links() {
    let env = Env::new("240-install");
    let links = "network = true\n[[links]]\nplace = \"on.the.moon\"\nlabel = \"Far\"\n[[links]]\nplace = \"view.chat\"\nlabel = \"Chat\"\nlabels = { de = \"Gespräch\" }\n";
    install(&env, "v1", "zammad", SHALE, links, false).expect("a link never refuses a package");
    assert_eq!(installed_version(&env, "zammad").as_deref(), Some(SHALE));
    let read = env.store().manifest_of("zammad").expect("the manifest is read").read_links();
    assert_eq!(read.accepted.len(), 1);
    assert_eq!((read.accepted[0].id.as_str(), read.accepted[0].label_for("de")), ("link-2", "Gespräch"), "the default id counts the refused entry too");
    assert_eq!(read.refused.len(), 1);
    assert_eq!(read.refused[0].name, "Far");
}

// spec: EXT-242
#[test]
fn ext_242_an_index_entry_may_carry_links_and_one_that_is_not_valid_is_ignored_without_refusing_the_index() {
    let key = public(SEED);
    let mut with_links = entry("dokuwiki", SHALE, "linux-x86_64");
    with_links.links = vec![
        serde_json::json!({"place": "dialog.import", "label": "DokuWiki import…", "section": "importer.import"}),
        serde_json::json!({"place": "on.the.moon", "label": "Far"}),
        serde_json::json!({"place": "view.chat", "label": "Chat", "target": "section"}),
    ];
    let bytes = index(5, NOW + 100, vec![with_links, entry("plain", SHALE, "linux-x86_64")]);
    let idx = Index::verify(&bytes, &signed(&bytes), &key, NOW, 0).expect("the index with links verifies");
    assert!(idx.entries[1].links.is_empty() && idx.entries[1].read_links().accepted.is_empty(), "an entry without links has none");
    let read = idx.entries[0].read_links();
    assert_eq!(read.accepted.len(), 1);
    assert_eq!((read.accepted[0].place.as_str(), read.accepted[0].section()), ("dialog.import", Some("importer.import")), "the section is only checked for its shape: an add-on that is not installed has no manifest");
    assert_eq!(read.refused.len(), 2, "an unknown place and a section target without a section are ignored: {:?}", read.refused);
    // a `links` value that is not a list does not refuse the index either
    let odd = serde_json::to_string(&idx).unwrap().replacen("\"links\":[", "\"links\":7,\"unused\":[", 1).into_bytes();
    let idx = Index::verify(&odd, &signed(&odd), &key, NOW, 0).expect("a wrong typed links value is only ignored");
    assert_eq!(idx.entries[0].read_links().refused.len(), 1);
}
