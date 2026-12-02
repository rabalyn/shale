//! Templates of Typst Universe in the catalogue (TYP-009 to TYP-011, #815, #703): an entry is data (a pinned package of
//! `packages.typst.org` with its checksum, the packages it imports, the kind of document it makes and which property of the
//! note goes into which argument), the store is the folder where the installed packages are unpacked, and what is
//! fetched is only what an entry pins, only when the person asks, and only after its SHA-256 is right.
//!
//! No package is part of the program, and nothing here starts a download by itself: [`Store::install`] is called by a button.
//! A package that holds a WebAssembly plugin is refused (a plugin runs code in the process).

use super::template::{Arg, Field, Kind, Template};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Where packages are downloaded from (the address scheme of the Typst command line).
pub const REGISTRY: &str = "https://packages.typst.org/preview";

/// A pinned package: it is fetched as `<REGISTRY>/<name>-<version>.tar.gz` and must have this SHA-256.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PackageRef {
    pub name: String,
    pub version: String,
    pub sha256: String,
}

fn yes() -> bool {
    true
}

impl PackageRef {
    /// The address of the archive.
    pub fn url(&self) -> String {
        format!("{REGISTRY}/{}-{}.tar.gz", self.name, self.version)
    }

    /// What a document writes to import it: `@preview/name:1.0.0`.
    pub fn spec(&self) -> String {
        format!("@preview/{}:{}", self.name, self.version)
    }

    fn check(&self) -> Result<(), String> {
        let word = |s: &str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        let version = |s: &str| {
            let parts: Vec<&str> = s.split('.').collect();
            parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.len() <= 9 && p.chars().all(|c| c.is_ascii_digit()))
        };
        if !word(&self.name) {
            return Err(format!("{:?} is no package name", self.name));
        }
        if !version(&self.version) {
            return Err(format!("{:?} is no version of {} (three numbers, never \"latest\")", self.version, self.name));
        }
        if self.sha256.len() != 64 || !self.sha256.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')) {
            return Err(format!("the sha256 of {} {} is no 64 digit lower case hex number", self.name, self.version));
        }
        Ok(())
    }
}

/// How a value is written (the type of a field of an entry).
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Text,
    List,
    Date,
    Number,
}

/// One value of the template: a property of the note and the named argument that gets it.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EntryField {
    pub key: String,
    pub arg: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    #[serde(default)]
    pub required: bool,
}

/// The kinds of document of an entry, the ones of the built-in templates (`template::Kind`).
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    Thesis,
    Pub,
    Beamer,
}

/// A template of Typst Universe as the catalogue offers it.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    /// What the PDF dialog and the property `typst-template` call it (`modern-hsh-thesis`).
    pub id: String,
    pub title: String,
    pub description: String,
    pub licence: String,
    pub kind: EntryKind,
    /// The function the document is shown through (`#show: project.with(…)`).
    pub function: String,
    /// Whether the function takes the language of the note as `lang:` (a template that sets its own language does not).
    #[serde(default = "yes")]
    pub pass_lang: bool,
    pub package: PackageRef,
    /// The packages the template imports, each pinned the same way: only these are ever served.
    #[serde(default)]
    pub deps: Vec<PackageRef>,
    #[serde(default)]
    pub fields: Vec<EntryField>,
}

impl Entry {
    /// An entry of its TOML text, or what is wrong with it.
    pub fn parse(text: &str) -> Result<Entry, String> {
        let e: Entry = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let word = |s: &str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !word(&e.id) {
            return Err(format!("{:?} is no id (letters, digits, - and _)", e.id));
        }
        if !word(&e.function) {
            return Err(format!("{:?} is no function name", e.function));
        }
        for p in e.packages() {
            p.check()?;
        }
        for f in &e.fields {
            if !word(&f.key) || !word(&f.arg) {
                return Err(format!("the field {:?} to {:?} has a name that is none", f.key, f.arg));
            }
        }
        Ok(e)
    }

    /// The package and its dependencies, the main one first.
    pub fn packages(&self) -> impl Iterator<Item = &PackageRef> {
        std::iter::once(&self.package).chain(self.deps.iter())
    }

    /// The template of the entry for the writer (TYP-002). The strings and the fields are kept for the life of the program:
    /// an entry is made once and there are a handful of them.
    pub fn template(&self) -> &'static Template {
        let leak = |s: &str| -> &'static str { Box::leak(s.to_string().into_boxed_str()) };
        let fields: Vec<Field> = self
            .fields
            .iter()
            .map(|f| Field {
                key: leak(&f.key),
                arg: leak(&f.arg),
                kind: match f.kind {
                    FieldType::Text => Arg::Text,
                    FieldType::List => Arg::List,
                    FieldType::Date => Arg::Date,
                    FieldType::Number => Arg::Number,
                },
                required: f.required,
            })
            .collect();
        let kind = match self.kind {
            EntryKind::Thesis => Kind::Thesis,
            EntryKind::Pub => Kind::Pub,
            EntryKind::Beamer => Kind::Beamer,
        };
        Box::leak(Box::new(Template { id: leak(&self.id), kind, file: leak(&self.package.spec()), function: leak(&self.function), pass_lang: self.pass_lang, source: "", fields: Box::leak(fields.into_boxed_slice()) }))
    }
}

/// The entries the program ships (TYP-009): `modern-hsh-thesis`. An entry is a file of `assets/typst/templates/` that is listed here.
const SHIPPED: [&str; 1] = [include_str!("../../../assets/typst/templates/modern-hsh-thesis.toml")];

/// The catalogue.
pub fn catalogue() -> &'static [Entry] {
    static ALL: std::sync::OnceLock<Vec<Entry>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| SHIPPED.iter().map(|t| Entry::parse(t).unwrap_or_else(|e| panic!("a shipped Typst template entry is damaged: {e}"))).collect())
}

/// The catalogue entry of an id.
pub fn find(id: &str) -> Option<&'static Entry> {
    catalogue().iter().find(|e| e.id == id)
}

/// Where the bytes of a package come from: the registry in the program, a fake in tests.
pub trait Fetch: Send + Sync {
    fn get(&self, url: &str, cancel: &AtomicBool) -> Result<Vec<u8>, String>;
}

/// The registry over https (the `curl` download of the other downloads, with a size limit).
pub struct Http;

impl Fetch for Http {
    fn get(&self, url: &str, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
        if !url.starts_with(REGISTRY) {
            return Err(format!("{url} is not an address of {REGISTRY}"));
        }
        let dir = crate::fsutil::private_temp_root("shale-typst-package").map_err(|e| format!("no temporary folder ({e})"))?;
        let file = dir.join(format!("{}.tar.gz", &crate::pdf::tex::archive::sha256_hex(url.as_bytes())[..16]));
        let done = crate::download::to_file(cancel, &crate::download::Request { url, max_bytes: MAX_ARCHIVE, timeout: std::time::Duration::from_secs(120), allow_http: false, headers: &[] }, &file)
            .and_then(|()| crate::fsutil::read(&file).map_err(|e| e.to_string()));
        let _ = std::fs::remove_file(&file);
        done
    }
}

/// The most bytes of one archive and of what it unpacks to.
const MAX_ARCHIVE: u64 = 20 << 20;

/// Where the program keeps the packages it installed (a folder of the app's data, which Data usage lists, USE-028).
pub fn default_store() -> Store {
    Store::new(crate::userdirs::data_dir().unwrap_or_else(crate::userdirs::no_home_dir).join("shale").join("typst-packages"))
}

/// What the export says of a template whose packages are not installed (TYP-011): where the button is.
pub fn not_installed(e: &Entry) -> String {
    format!(
        "The Typst template “{}” is not installed: choose it in the Typst template list of the PDF dialog and press Install, or run `shale typst-template install {}` (it downloads {} package(s) from packages.typst.org, {}).",
        e.title,
        e.id,
        e.packages().count(),
        e.licence
    )
}

/// The folder the installed packages are unpacked into, laid out as the Typst command line does: `preview/<name>/<version>/`.
#[derive(Clone, Debug)]
pub struct Store {
    pub root: PathBuf,
}

impl Store {
    pub fn new(root: PathBuf) -> Store {
        Store { root }
    }

    /// The folder of an installed package.
    pub fn dir(&self, p: &PackageRef) -> PathBuf {
        self.root.join("preview").join(&p.name).join(&p.version)
    }

    /// Whether the package and what it imports are all installed.
    pub fn installed(&self, e: &Entry) -> bool {
        e.packages().all(|p| self.dir(p).join("typst.toml").is_file())
    }

    /// The bytes of a file of an installed package (`@preview/name:version`, the path inside it), none for anything else: a
    /// package of another namespace, one that is not installed, a path that leaves the package.
    pub fn read(&self, namespace: &str, name: &str, version: &str, path: &str) -> Option<Vec<u8>> {
        let safe = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && s != "." && s != "..";
        if namespace != "preview" || !safe(name) || !safe(version) {
            return None;
        }
        let rel = Path::new(path);
        if !rel.components().all(|c| matches!(c, std::path::Component::Normal(_))) {
            return None;
        }
        crate::fsutil::read(self.root.join("preview").join(name).join(version).join(rel)).ok()
    }

    /// Fetch, check and unpack what an entry pins that is not installed yet. Each archive must have the pinned SHA-256 (a mismatch is an
    /// error and nothing is unpacked), must unpack with the checks of [`crate::pdf::tex::archive`] (no path out of the folder, no link, sizes
    /// limited), must hold no WebAssembly plugin and must be the package it is said to be (its `typst.toml`). The folder appears at its
    /// place only when all of this holds.
    pub fn install(&self, e: &Entry, fetch: &dyn Fetch, cancel: &AtomicBool) -> Result<(), String> {
        for p in e.packages() {
            if self.dir(p).join("typst.toml").is_file() {
                continue;
            }
            let bytes = fetch.get(&p.url(), cancel).map_err(|why| format!("{} {}: {why}", p.name, p.version))?;
            self.unpack(p, &bytes).map_err(|why| format!("{} {}: {why}", p.name, p.version))?;
        }
        Ok(())
    }

    fn unpack(&self, p: &PackageRef, bytes: &[u8]) -> Result<(), String> {
        let sum = crate::pdf::tex::archive::sha256_hex(bytes);
        if sum != p.sha256 {
            return Err(format!("the file has the checksum {sum}, not the pinned {}: nothing was unpacked", p.sha256));
        }
        let tmp = self.root.join(format!(".unpack-{}-{}", p.name, p.version));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).map_err(|e| format!("{} could not be made ({e})", tmp.display()))?;
        let result = (|| {
            crate::pdf::tex::archive::extract_with(bytes, &tmp, crate::pdf::tex::archive::Limits { total: MAX_ARCHIVE, file: MAX_ARCHIVE, entries: crate::pdf::tex::archive::MAX_ENTRIES })?;
            if let Some(plugin) = find_plugin(&tmp) {
                return Err(format!("it holds the WebAssembly plugin {plugin}, which would run code in Shale: refused"));
            }
            let manifest = crate::fsutil::read_to_string(tmp.join("typst.toml")).map_err(|_| "it has no typst.toml".to_string())?;
            check_manifest(&manifest, p)?;
            let to = self.dir(p);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{} could not be made ({e})", parent.display()))?;
            }
            crate::fsutil::rename_noreplace(&tmp, &to).map_err(|e| format!("{} could not be put in place ({e})", to.display()))
        })();
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&tmp);
        }
        result
    }
}

/// The first file of an unpacked package that is a WebAssembly module: by its name, or by the magic number at its start.
fn find_plugin(dir: &Path) -> Option<String> {
    let read = std::fs::read_dir(dir).ok()?;
    for entry in read.flatten() {
        let path = entry.path();
        let file_type = entry.file_type().ok()?;
        if file_type.is_dir() {
            if let Some(found) = find_plugin(&path) {
                return Some(found);
            }
        } else if file_type.is_file() {
            let named = path.extension().is_some_and(|x| x.eq_ignore_ascii_case("wasm"));
            let magic = crate::fsutil::open_read(&path).ok().is_some_and(|mut f| {
                let mut head = [0u8; 4];
                std::io::Read::read_exact(&mut f, &mut head).is_ok() && head == *b"\0asm"
            });
            if named || magic {
                return Some(path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            }
        }
    }
    None
}

/// Whether the `typst.toml` of an unpacked archive is the package that was asked for.
fn check_manifest(text: &str, p: &PackageRef) -> Result<(), String> {
    let value: toml::Value = toml::from_str(text).map_err(|e| format!("its typst.toml is damaged ({})", e.message()))?;
    let package = value.get("package").ok_or("its typst.toml has no [package]")?;
    let say = |key: &str| package.get(key).and_then(|v| v.as_str()).unwrap_or("").to_string();
    if say("name") != p.name || say("version") != p.version {
        return Err(format!("its typst.toml says {} {}, not {} {}", say("name"), say("version"), p.name, p.version));
    }
    Ok(())
}
