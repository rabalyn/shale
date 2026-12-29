//! Typst Universe templates without the network (TYP-009 to TYP-011): a fixture package, built here as the archive the registry
//! would send, goes through the store with a fetcher that answers from memory.

use super::packages::{Entry, Fetch, PackageRef, Store};
use crate::digest::sha256_hex;
use crate::unpack_tests::{tar_entry, tar_gz};
use std::sync::atomic::AtomicBool;
use test_dir::TestDir;

pub(crate) const MANIFEST: &str = "[package]\nname = \"fixture-thesis\"\nversion = \"0.1.0\"\nentrypoint = \"lib.typ\"\n";
pub(crate) const LIB: &str =
    "#let thesis(title: \"\", lang: \"en\", author: \"\", number: 0, date: none, body) = {\n  set document(title: title, author: author)\n  set text(lang: lang)\n  align(center)[#text(2em)[#title] \\ #author \\ Nr. #number]\n  body\n}\n";

fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    tar_gz(&files.iter().map(|(n, d)| tar_entry(n, b'0', d)).collect::<Vec<_>>())
}

/// The fixture package as the registry sends it.
pub(crate) fn fixture_archive() -> Vec<u8> {
    archive(&[("typst.toml", MANIFEST.as_bytes()), ("lib.typ", LIB.as_bytes())])
}

/// The catalogue entry of the fixture, pinned to the archive.
pub(crate) fn fixture_entry(sha256: &str) -> Entry {
    let entry = Entry::parse(&format!(
        "id = \"fixture-thesis\"\ntitle = \"Fixture thesis\"\ndescription = \"A package of the tests\"\nlicence = \"MIT\"\nkind = \"thesis\"\nfunction = \"thesis\"\n\n[package]\nname = \"fixture-thesis\"\nversion = \"0.1.0\"\nsha256 = \"{sha256}\"\n\n[[fields]]\nkey = \"author\"\narg = \"author\"\ntype = \"text\"\nrequired = true\n\n[[fields]]\nkey = \"matriculation\"\narg = \"number\"\ntype = \"number\"\n\n[[fields]]\nkey = \"date\"\narg = \"date\"\ntype = \"date\"\n"
    ))
    .unwrap_or_else(|e| panic!("{e}"));
    super::packages::fixtures::add(&entry);
    entry
}

/// A registry in memory: the archive it answers with, and the addresses it was asked for.
pub(crate) struct Fake {
    pub bytes: Vec<u8>,
    pub asked: std::sync::Mutex<Vec<String>>,
}

impl Fake {
    pub fn new(bytes: Vec<u8>) -> Fake {
        Fake { bytes, asked: std::sync::Mutex::new(Vec::new()) }
    }
}

impl Fetch for Fake {
    fn get(&self, url: &str, _: &AtomicBool) -> Result<Vec<u8>, String> {
        self.asked.lock().unwrap().push(url.to_string());
        Ok(self.bytes.clone())
    }
}

fn store(tag: &str) -> (TestDir, Store) {
    let dir = TestDir::new(&format!("typst-packages-{tag}"));
    let store = Store::new(dir.path().join("typst-packages"));
    (dir, store)
}

fn leftovers(store: &Store) -> Vec<String> {
    std::fs::read_dir(&store.root).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect()).unwrap_or_default()
}

// spec: TYP-009
#[test]
fn typ_009_an_entry_is_data_with_pinned_packages_and_becomes_a_template() {
    let sha = sha256_hex(&fixture_archive());
    let e = fixture_entry(&sha);
    assert_eq!(e.package, PackageRef { name: "fixture-thesis".into(), version: "0.1.0".into(), sha256: sha.clone() });
    assert_eq!(e.package.url(), "https://packages.typst.org/preview/fixture-thesis-0.1.0.tar.gz");
    assert_eq!(e.package.spec(), "@preview/fixture-thesis:0.1.0");
    let t = e.template();
    assert_eq!((t.id, t.file, t.function, t.source), ("fixture-thesis", "@preview/fixture-thesis:0.1.0", "thesis", ""));
    assert_eq!(t.kind, super::template::Kind::Thesis);
    assert_eq!(t.fields.iter().map(|f| (f.key, f.arg, f.required)).collect::<Vec<_>>(), [("author", "author", true), ("matriculation", "number", false), ("date", "date", false)]);
    assert!(t.pass_lang && super::packages::find("no-such-template").is_none());
    // what is refused: an unknown key, a version that is no version, a checksum of the wrong shape, a name that is none
    let ok = format!("id = \"x\"\ntitle = \"X\"\ndescription = \"d\"\nlicence = \"MIT\"\nkind = \"pub\"\nfunction = \"f\"\n[package]\nname = \"x\"\nversion = \"1.0.0\"\nsha256 = \"{sha}\"\n");
    assert!(Entry::parse(&ok).is_ok());
    for (from, to, why) in [
        ("version = \"1.0.0\"", "version = \"latest\"", "never latest"),
        ("version = \"1.0.0\"", "version = \"1.0\"", "three numbers"),
        (&sha[..], "abc", "a checksum"),
        ("name = \"x\"", "name = \"../x\"", "a package name"),
        ("function = \"f\"", "function = \"f(\"", "a function name"),
        ("kind = \"pub\"", "kind = \"book\"", "a kind"),
        ("licence = \"MIT\"", "licence = \"MIT\"\nextra = 1", "an unknown key"),
    ] {
        assert!(Entry::parse(&ok.replacen(from, to, 1)).is_err(), "{why}");
    }
}

// spec: TYP-009
#[test]
fn typ_009_the_shipped_entry_is_the_hsh_thesis_with_its_pinned_packages_and_the_fields_of_its_function() {
    let e = super::packages::find("modern-hsh-thesis").expect("the shipped entry");
    assert_eq!((e.package.name.as_str(), e.package.version.as_str(), e.licence.as_str()), ("modern-hsh-thesis", "1.1.2", "MIT"));
    assert_eq!(e.deps.iter().map(|d| format!("{} {}", d.name, d.version)).collect::<Vec<_>>(), ["hydra 0.6.0", "codly 1.3.0", "oxifmt 0.2.1"]);
    let t = e.template();
    assert_eq!((t.file, t.function, t.pass_lang, t.kind), ("@preview/modern-hsh-thesis:1.1.2", "project", false, super::template::Kind::Thesis));
    let note = "---\ntitle: Eine Arbeit\nauthor: Ada\nsubtitle: Bachelorarbeit\nemail: ada@example.org\nmatriculation: 1234567\nsupervisor: Prof. A\nsecond-supervisor: Prof. B\ndate: 01. August 2026\n---\n# Eine Arbeit\n\n## Einleitung\n\nText.\n";
    let written = super::writer::write(note, &super::writer::Options { template: t, bib_file: "refs.bib", bib_keys: None });
    assert!(
        written.source.starts_with("#import \"@preview/modern-hsh-thesis:1.1.2\": project\n#show: project.with(\n  title: \"Eine Arbeit\",\n  author: \"Ada\",\n  subtitle: \"Bachelorarbeit\",\n  author-email: \"ada@example.org\",\n  matrikelnummer: 1234567,\n  prof: \"Prof. A\",\n  second-prof: \"Prof. B\",\n  date: \"01. August 2026\",\n)\n"),
        "no lang argument, the number bare: {}",
        written.source
    );
}

// spec: TYP-010
#[test]
fn typ_010_a_package_is_fetched_once_checked_and_unpacked_where_the_compile_reads_it() {
    let (_dir, store) = store("install");
    let archive = fixture_archive();
    let e = fixture_entry(&sha256_hex(&archive));
    assert!(!store.installed(&e));
    let fake = Fake::new(archive);
    store.install(&e, &fake, &AtomicBool::new(false)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(*fake.asked.lock().unwrap(), ["https://packages.typst.org/preview/fixture-thesis-0.1.0.tar.gz"]);
    assert!(store.installed(&e) && store.dir(&e.package).join("lib.typ").is_file());
    assert_eq!(leftovers(&store), Vec::<String>::new(), "no temporary folder stays");
    // installed: nothing is fetched again
    store.install(&e, &fake, &AtomicBool::new(false)).unwrap();
    assert_eq!(fake.asked.lock().unwrap().len(), 1);
    // what the compile gets: the files of an installed package, laid out as the add-on reads them (EXT-223), and no name that climbs out of the folder
    let mut folder = crate::extension::engine::folder::InputFolder::create(&_dir.join("run")).unwrap();
    folder.put_package("fixture-thesis", "0.1.0", &store.dir(&e.package)).unwrap();
    assert!(folder.dirs().input().join("packages").join("preview").join("fixture-thesis").join("0.1.0").join("lib.typ").is_file());
    assert!(folder.put_package("..", "0.1.0", &store.dir(&e.package)).is_err());
    // the Data usage numbers: the files of every depth
    let held = crate::data_usage::files::tree_stats(&store.root);
    assert_eq!((held.bytes, held.entries), ((MANIFEST.len() + LIB.len()) as u64, 2));
}

// spec: TYP-010
#[test]
fn typ_010_an_archive_with_the_wrong_checksum_a_bad_name_a_plugin_or_another_manifest_is_refused_and_nothing_stays() {
    let good = fixture_archive();
    let e = fixture_entry(&sha256_hex(&good));
    let run = |tag: &str, served: Vec<u8>, entry: &Entry| {
        let (_dir, store) = store(tag);
        let result = store.install(entry, &Fake::new(served), &AtomicBool::new(false));
        assert!(!store.installed(entry), "{tag}: nothing is installed");
        assert_eq!(leftovers(&store), Vec::<String>::new(), "{tag}: no temporary folder stays");
        assert!(!store.dir(&entry.package).exists(), "{tag}: no folder");
        result.expect_err(tag)
    };
    // the bytes are not the pinned ones
    let other = archive(&[("typst.toml", MANIFEST.as_bytes()), ("lib.typ", b"#let thesis(..) = none\n")]);
    assert!(run("sum", other, &e).contains("checksum"));
    // a hostile name, pinned correctly: the archive reader refuses it
    let climbing = archive(&[("typst.toml", MANIFEST.as_bytes()), ("../escape.typ", b"x")]);
    let pinned = |bytes: &[u8]| fixture_entry(&sha256_hex(bytes));
    assert!(run("climb", climbing.clone(), &pinned(&climbing)).contains("refused"));
    // a dot-slash prefix is no way out: "./../x" and a bare ".." folder are still refused
    for (tag, name, kind) in [("dotdot", "./../escape.typ", b'0'), ("dotdotdir", "./../", b'5'), ("dotfile", "./", b'0')] {
        let hostile = tar_gz(&[tar_entry("./", b'5', b""), tar_entry("./typst.toml", b'0', MANIFEST.as_bytes()), tar_entry("./lib.typ", b'0', LIB.as_bytes()), tar_entry(name, kind, b"x")]);
        assert!(run(tag, hostile.clone(), &pinned(&hostile)).contains("refused"), "{tag}");
    }
    // a plugin, by its name and by its magic number
    let plugin = archive(&[("typst.toml", MANIFEST.as_bytes()), ("lib.typ", LIB.as_bytes()), ("plugin/x.wasm", b"\0asm\x01\0\0\0")]);
    assert!(run("wasm", plugin.clone(), &pinned(&plugin)).contains("WebAssembly"));
    let disguised = archive(&[("typst.toml", MANIFEST.as_bytes()), ("lib.typ", LIB.as_bytes()), ("data.bin", b"\0asm\x01\0\0\0")]);
    assert!(run("magic", disguised.clone(), &pinned(&disguised)).contains("WebAssembly"));
    // another package than the one asked for, and no manifest
    let wrong = archive(&[("typst.toml", b"[package]\nname = \"fixture-thesis\"\nversion = \"9.9.9\"\n"), ("lib.typ", LIB.as_bytes())]);
    assert!(run("version", wrong.clone(), &pinned(&wrong)).contains("9.9.9"));
    let bare = archive(&[("lib.typ", LIB.as_bytes())]);
    assert!(run("bare", bare.clone(), &pinned(&bare)).contains("typst.toml"));
    // not an archive at all
    let junk = b"not an archive".to_vec();
    assert!(!run("junk", junk.clone(), &pinned(&junk)).is_empty());
    // an address outside the registry is never asked for
    assert!(super::packages::Http.get("https://example.org/x.tar.gz", &AtomicBool::new(false)).unwrap_err().contains("not an address"));
}

// spec: TYP-010
#[test]
fn typ_010_the_dependencies_of_an_entry_are_fetched_with_it_and_a_missing_one_is_said() {
    let (_dir, store) = store("deps");
    let main = fixture_archive();
    let dep = archive(&[("typst.toml", b"[package]\nname = \"helper\"\nversion = \"2.0.0\"\n"), ("lib.typ", b"#let help() = none\n")]);
    let text = format!(
        "id = \"a\"\ntitle = \"T\"\ndescription = \"d\"\nlicence = \"MIT\"\nkind = \"thesis\"\nfunction = \"thesis\"\n[package]\nname = \"fixture-thesis\"\nversion = \"0.1.0\"\nsha256 = \"{}\"\n[[deps]]\nname = \"helper\"\nversion = \"2.0.0\"\nsha256 = \"{}\"\n",
        sha256_hex(&main),
        sha256_hex(&dep)
    );
    let a = Entry::parse(&text).unwrap();
    // a registry that has both
    struct Two(Vec<(String, Vec<u8>)>);
    impl Fetch for Two {
        fn get(&self, url: &str, _: &AtomicBool) -> Result<Vec<u8>, String> {
            self.0.iter().find(|(u, _)| u == url).map(|(_, b)| b.clone()).ok_or_else(|| format!("{url}: 404"))
        }
    }
    let registry = Two(vec![(a.package.url(), main), (a.deps[0].url(), dep)]);
    store.install(&a, &registry, &AtomicBool::new(false)).unwrap_or_else(|e| panic!("{e}"));
    assert!(store.installed(&a) && store.dir(&a.deps[0]).join("lib.typ").is_file());
    // a registry that lacks the dependency: the entry is not installed and the error names the package
    let (_dir2, other) = store_with_missing_dep(&a);
    assert!(!other.installed(&a));
}

fn store_with_missing_dep(a: &Entry) -> (TestDir, Store) {
    let (dir, store) = store("missing");
    struct OnlyMain(String, Vec<u8>);
    impl Fetch for OnlyMain {
        fn get(&self, url: &str, _: &AtomicBool) -> Result<Vec<u8>, String> {
            if url == self.0 {
                Ok(self.1.clone())
            } else {
                Err(format!("{url}: 404"))
            }
        }
    }
    let err = store.install(a, &OnlyMain(a.package.url(), fixture_archive()), &AtomicBool::new(false)).unwrap_err();
    assert!(err.contains("404") && err.contains("helper"), "{err}");
    (dir, store)
}

// The real packages from packages.typst.org: run by hand (`cargo nextest run --run-ignored only typ_010_real`); it downloads about 40 kB.
// spec: TYP-010
#[test]
#[ignore = "downloads from packages.typst.org"]
fn typ_010_real_the_hsh_thesis_installs_with_its_pinned_sums_and_a_note_compiles_through_it() {
    let dir = TestDir::new("typst-hsh-real");
    let store = Store::new(dir.path().join("store"));
    let e = super::packages::find("modern-hsh-thesis").expect("the shipped entry");
    store.install(e, &super::packages::Http, &AtomicBool::new(false)).unwrap_or_else(|why| panic!("{why}"));
    assert!(store.installed(e));
    let note = "---\ntitle: Eine Arbeit\nauthor: Ada Lovelace\nmatriculation: 1234567\nsupervisor: Prof. Dr. A\ndate: 01. August 2026\n---\n# Eine Arbeit\n\n## Einleitung\n\nText mit `Code` und $x^2$.\n";
    let engine = super::test_engine::fresh();
    let done =
        super::export::export(note, e.template(), None, dir.path(), &super::reads::Reads { root: dir.path(), web: &[], cancel: None, engine: Some(&engine), vault: None, people: None }, &super::fonts::Selection::default(), Some(&store))
            .unwrap_or_else(|errors| panic!("{errors:?}"));
    assert!(done.pdf.starts_with(b"%PDF-") && done.pages >= 2, "{} pages", done.pages);
}
