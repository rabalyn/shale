//! The catalogue of one-click template sets (TEX-080, EXT-272): data, not code. An entry says where a
//! template comes from (`upstream.toml`: repository and pinned commit, or a pinned archive, or a
//! TeX Live package; what to copy into the set, which `.ins` files to run, which TeX Live packages
//! it needs), what Shale adds (the document kinds, a wrapper `.sty`, the starting settings) and
//! how it is offered (`catalogue.toml`: a description, the licence, the logo slot, what the accent
//! setting is called and may be). The import (`import.rs`), the guided setup and Settings → Add-ons → LaTeX
//! work from these entries and know no template by name.
//!
//! **The entries are the LaTeX add-on's package data** (#1239, EXT-272): the add-on's manifest declares
//! `[catalogue] dir = "sets"`, and the host reads `sets/index.toml` and the files it lists from the
//! installed add-on's package, **only while the add-on is installed and switched on**. Without it the
//! catalogue is empty ([`available`] says so) and nothing else changes. The files are untrusted like
//! any text an add-on gives (EXT-116): plain names, no links, at most 64 entries, 512 files, 256 KB a
//! file and 4 MB in all, UTF-8 without NUL; an entry that breaks a rule is refused with a message in
//! the log and the others stay. The text is read when [`refresh`] first sees the add-on on (at that
//! version) and kept; no frame reads a file.
//!
//! **The helper has no catalogue** (EXT-273): the host sends what the build needs of an entry as its [`Entry::recipe`] (every field of the entry that a set is made of: its files, `copy` and
//! `ins`, the version class, the signature, the logo and the accent), and for a set that is no entry the recipes with a signature that it may be recognised as ([`recognisable`]).
//!
//! The adapters of the real-world templates are the ones of the test ground
//! (`crates/shale-addon-latex/sets/`, TEX-061, TEX-062), so what Shale offers is what was exported and
//! compiled there; the upstream files themselves (licences, logos) are never in the repository, the
//! import fetches them. TU Darmstadt is the first entry; it names no `copy`, so its class files are
//! found in the archive.

use super::import::parse_github;
use super::sets::{AccentChoices, KindManifest, SetSettings, Source};
use serde::Deserialize;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{TemplateAccent, TemplateRecipe, MAX_CATALOGUE_ENTRIES, MAX_CATALOGUE_FILES, MAX_CATALOGUE_FILE_BYTES, MAX_CATALOGUE_TOTAL, MAX_RECIPES, MAX_RECIPE_BYTES};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(not(test))]
use std::sync::Mutex;

/// Whether the export of a fixture must work (the test ground, TEX-062).
#[derive(Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expect {
    #[serde(rename = "pass")]
    Pass,
    #[serde(rename = "known-fail")]
    KnownFail,
}

/// `upstream.toml`: where the template comes from and what of it is copied into the set. The
/// files of the template are fetched, never committed.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Upstream {
    pub name: String,
    /// A git repository at a pinned commit (its GitHub archive may be checked by `sha256` too) ...
    pub repo: Option<String>,
    pub commit: Option<String>,
    /// ... or a pinned archive with its sha256; `copy` paths are then relative to the unzipped root.
    pub zip: Option<String>,
    pub sha256: Option<String>,
    /// ... or none of them: the template is a TeX Live package of this name (listed in `packages`).
    pub ctan: Option<String>,
    /// Pairs of a path in the repository and a path in the set: files or folders of any type.
    #[serde(default)]
    pub copy: Vec<[String; 2]>,
    /// `.ins` files (paths in the set after the copy) that docstrip runs in their folder.
    #[serde(default)]
    pub ins: Vec<String>,
    /// TeX Live packages the template needs beyond Shale's own list.
    #[serde(default)]
    pub packages: Vec<String>,
    pub expect: Expect,
    /// The template's own sample PDF: a URL or a path in the repository (the test ground).
    #[serde(default)]
    pub reference_pdf: Option<String>,
    #[serde(default)]
    pub notes: String,
}

/// A path that stays inside the folder it is joined to: not absolute, no `..`.
fn stays_inside(path: &str) -> bool {
    !path.is_empty() && !path.starts_with('/') && !path.contains('\\') && Path::new(path).components().all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir))
}

impl Upstream {
    pub fn parse(text: &str) -> Result<Upstream, String> {
        let u: Upstream = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let hex = |s: &str, len: usize| s.len() == len && s.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'));
        let address = |s: &str| s.starts_with("https://") || s.starts_with("http://");
        match (&u.repo, &u.commit, &u.zip, &u.sha256, &u.ctan) {
            // the class comes from TeX Live (`packages`): nothing is fetched and nothing copied
            (None, None, None, None, Some(name)) => {
                if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c)) {
                    return Err(format!("ctan {name:?} is not a package name"));
                }
                if !u.copy.is_empty() || !u.ins.is_empty() {
                    return Err("a ctan fixture has nothing to copy: the package comes from TeX Live".into());
                }
            }
            (Some(repo), Some(commit), None, sha, None) => {
                if !address(repo) {
                    return Err(format!("repo {repo:?} is not an address"));
                }
                if !hex(commit, 40) {
                    return Err(format!("commit {commit:?} is not a full, pinned sha (40 lower-case hex digits)"));
                }
                if let Some(sha) = sha.as_deref().filter(|s| !hex(s, 64)) {
                    return Err(format!("sha256 {sha:?} is not a checksum (64 lower-case hex digits)"));
                }
            }
            (None, None, Some(zip), Some(sha), _) => {
                if !address(zip) {
                    return Err(format!("zip {zip:?} is not an address"));
                }
                if !hex(sha, 64) {
                    return Err(format!("sha256 {sha:?} is not a checksum (64 lower-case hex digits)"));
                }
            }
            _ => return Err("give either repo and commit, or zip and sha256 (the archive's checksum, which may name a CTAN zip), or only ctan (a TeX Live package)".into()),
        }
        for [from, to] in &u.copy {
            if !stays_inside(from) || !stays_inside(to) {
                return Err(format!("copy {from:?} -> {to:?}: a path is absolute or has .."));
            }
        }
        for p in u.ins.iter().chain(u.reference_pdf.iter().filter(|r| !r.contains("://"))) {
            if !stays_inside(p) {
                return Err(format!("path {p:?} is absolute or has .."));
            }
        }
        if let Some(p) = u.packages.iter().find(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c))) {
            return Err(format!("package {p:?} is not a TeX Live package name"));
        }
        Ok(u)
    }
}

/// `catalogue.toml`: how an entry is offered.
#[derive(Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    /// One or two sentences for the list.
    pub description: String,
    /// The licence of the template, and what of it Shale does not ship.
    pub licence: String,
    /// The set needs a logo the person supplies: the name of its file without extension (TEX-007).
    #[serde(default)]
    pub logo_file: Option<String>,
    /// A file of `tex/` that only this template has: a set imported from elsewhere that has it is
    /// taken for this entry (its kinds and settings are added).
    #[serde(default)]
    pub signature: Option<String>,
    /// The class whose `\ProvidesExplClass{class}{date}{version}` says the version.
    #[serde(default)]
    pub version_class: Option<String>,
    /// What the accent setting is called and may be (a faculty).
    #[serde(default)]
    pub accent: Option<AccentChoices>,
}

/// One entry of the catalogue, parsed: what a set of it is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The folder name below `templates/tex`.
    pub id: String,
    pub upstream: Upstream,
    pub offer: Offer,
    /// The settings a new set starts with; never a name or a department.
    pub settings: SetSettings,
    /// `(id, text of kinds/<id>.toml)`.
    pub kinds: Vec<(&'static str, &'static str)>,
    /// `(file name, text)` of the files Shale adds to the set's `tex/` (a wrapper `.sty`).
    pub wrappers: Vec<(&'static str, &'static str)>,
    /// `(file name, text)` of the hand-written starter notes and the files they name (`starters/`,
    /// TEX-074), which the "New document…" wizard offers.
    pub starters: Vec<(&'static str, &'static str)>,
    /// The note in the set's folder; none: one is made from the entry.
    pub readme: Option<&'static str>,
}

/// The files of an entry as the add-on's package has them (the text is kept for as long as the program runs).
#[derive(Clone, Copy)]
pub(super) struct Raw {
    pub(super) id: &'static str,
    pub(super) upstream: &'static str,
    pub(super) catalogue: &'static str,
    pub(super) settings: &'static str,
    pub(super) kinds: &'static [(&'static str, &'static str)],
    pub(super) wrappers: &'static [(&'static str, &'static str)],
    pub(super) starters: &'static [(&'static str, &'static str)],
    pub(super) readme: Option<&'static str>,
}

impl Entry {
    pub(super) fn parse(raw: &Raw) -> Result<Entry, String> {
        let id = raw.id;
        let fail = |what: &str, e: String| format!("{id}: {what}: {e}");
        if super::sets::id_from(id) != id {
            return Err(format!("{id}: not a folder name of a set"));
        }
        let upstream = Upstream::parse(raw.upstream).map_err(|e| fail("upstream.toml", e))?;
        if let Some(repo) = &upstream.repo {
            parse_github(repo, "").map_err(|e| fail("upstream.toml", e))?;
        }
        // third-party TeX code goes into the person's runs: what is downloaded must be the checked archive
        if upstream.ctan.is_none() && upstream.sha256.is_none() {
            return Err(format!("{id}: an offered entry pins the sha256 of the archive it downloads"));
        }
        let offer: Offer = toml::from_str(raw.catalogue).map_err(|e| fail("catalogue.toml", e.message().to_string()))?;
        if upstream.name.is_empty() || offer.description.is_empty() || offer.licence.is_empty() {
            return Err(format!("{id}: a name, a description and a licence are needed"));
        }
        if let Some(f) = offer.logo_file.iter().chain(offer.signature.iter()).chain(offer.version_class.iter()).find(|f| f.is_empty() || !f.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))) {
            return Err(format!("{id}: catalogue.toml: {f:?} is not a plain name"));
        }
        let mut settings: SetSettings = toml::from_str(raw.settings).map_err(|e| fail("settings.toml", e.message().to_string()))?;
        settings.check().map_err(|e| fail("settings.toml", e))?;
        // the person's own details are never shipped
        settings.author.clear();
        settings.department.clear();
        if let Some(a) = &offer.accent {
            let plain = |v: &str| !v.is_empty() && SetSettings { accent: v.to_string(), ..SetSettings::default() }.check().is_ok();
            if a.label.is_empty() || a.options.is_empty() || !a.options.iter().all(|[v, t]| plain(v) && !t.is_empty()) || !a.options.iter().any(|[v, _]| *v == settings.accent) {
                return Err(format!("{id}: catalogue.toml: the accent needs a label and options, and the settings' accent {:?} must be one of them", settings.accent));
            }
        }
        let mut kinds = 0;
        for (kind_id, text) in raw.kinds {
            let kind = KindManifest::parse(text).map_err(|e| fail(&format!("kinds/{kind_id}.toml"), e))?;
            if kind.uses_accent() && settings.accent.is_empty() {
                return Err(format!("{id}: kinds/{kind_id}.toml uses {{accent}} and the settings give none"));
            }
            kinds += 1;
        }
        if kinds == 0 {
            return Err(format!("{id}: no document kind"));
        }
        for (name, _) in raw.wrappers {
            if name.is_empty() || name.contains(['/', '\\']) || upstream.copy.iter().any(|[_, to]| to == &format!("tex/{name}")) {
                return Err(format!("{id}: the wrapper {name:?} is not a plain file name or is also copied from upstream"));
            }
        }
        Ok(Entry { id: id.to_string(), upstream, offer, settings, kinds: raw.kinds.to_vec(), wrappers: raw.wrappers.to_vec(), starters: raw.starters.to_vec(), readme: raw.readme })
    }

    /// The name shown in lists.
    pub fn name(&self) -> &str {
        &self.upstream.name
    }

    /// The entry names what to copy, or is a TeX Live package: its set is laid out as the entry
    /// says. Without both, the class files are found in the archive.
    pub fn is_adapter(&self) -> bool {
        !self.upstream.copy.is_empty() || self.upstream.ctan.is_some()
    }

    /// The version a set of this entry shows when its classes do not say one: the pinned commit.
    pub fn version(&self) -> Option<String> {
        self.upstream.commit.as_ref().map(|c| c.chars().take(7).collect())
    }

    /// The address of the archive to fetch, `None` for a TeX Live package.
    pub fn archive_url(&self) -> Option<String> {
        match (&self.upstream.repo, &self.upstream.commit, &self.upstream.zip) {
            (Some(repo), Some(commit), _) => parse_github(repo, commit).ok().map(|(repo, commit)| super::import::github_archive_url(&repo, &commit)),
            (_, _, Some(zip)) => Some(zip.clone()),
            _ => None,
        }
    }

    /// Where a set of this entry says it came from.
    pub fn source(&self) -> Source {
        match (&self.upstream.repo, &self.upstream.commit, &self.upstream.ctan) {
            (Some(repo), Some(commit), _) => {
                let repo = parse_github(repo, commit).map(|(r, _)| r).unwrap_or_default();
                Source::Github { repo, reference: commit.clone(), sha256: self.upstream.sha256.clone() }
            }
            (_, _, Some(name)) => Source::Ctan { url: format!("https://ctan.org/pkg/{name}") },
            _ => Source::Archive { url: self.upstream.zip.clone().unwrap_or_default(), sha256: self.upstream.sha256.clone().unwrap_or_default() },
        }
    }

    /// What the helper builds a set of this entry from (EXT-273): the files and the settings as texts, the `copy` and `ins` lists, and what the set says of itself. The protocol checks it
    /// with the limits of the reader above, so an entry that passed the reader passes (an error says which entry and why when it does not).
    pub fn recipe(&self) -> Result<TemplateRecipe, String> {
        let files = |f: &[(&str, &str)]| f.iter().map(|(name, text)| (name.to_string(), text.to_string())).collect::<Vec<_>>();
        let recipe = TemplateRecipe {
            id: self.id.clone(),
            name: self.name().to_string(),
            version: self.version(),
            signature: self.offer.signature.clone(),
            version_class: self.offer.version_class.clone(),
            adapter: self.is_adapter(),
            copy: self.upstream.copy.clone(),
            ins: self.upstream.ins.clone(),
            wrappers: files(&self.wrappers[..]),
            kinds: files(&self.kinds[..]),
            starters: files(&self.starters[..]),
            settings: super::sets::settings_text(&self.settings)?,
            readme: self.readme_text(),
            packages: self.upstream.packages.clone(),
            logo_file: self.offer.logo_file.clone(),
            accent: self.offer.accent.as_ref().map(|a| TemplateAccent { label: a.label.clone(), options: a.options.clone() }),
        };
        recipe.validate().map_err(|e| format!("{}: the entry cannot be sent to the add-on: {e}", self.id))?;
        Ok(recipe)
    }

    /// The note in the set's folder.
    pub fn readme_text(&self) -> String {
        if let Some(r) = self.readme {
            return r.to_string();
        }
        format!(
            "# {name}\n\n{desc}\n\nThis folder is a *template set* of Shale, made from Shale's template catalogue (`{id}`): {source}. The templates themselves are fetched when the set is imported and are not part of Shale; their licence: {licence}.\n\n| What | Where |\n|---|---|\n| The templates' class and package files and Shale's wrapper | `tex/` |\n| The document kinds | `kinds/<kind>.toml` |\n| Where the templates came from | `set.toml` |\n| Your choices (language, {accent}, fonts, ...) | `settings.toml` |\n\n\"Update set\" in **Settings → Add-ons → LaTeX → Template sets** fetches the pinned version again and keeps `settings.toml`.\n",
            name = self.name(),
            desc = self.offer.description,
            id = self.id,
            source = self.source().describe(),
            licence = self.offer.licence,
            accent = self.offer.accent.as_ref().map_or("accent colour".to_string(), |a| a.label.to_lowercase()),
        )
    }
}

// ---------------------------------------------------------------- the package of the add-on

/// The most kinds, wrappers or starters one entry of the index may list (EXT-272).
const MAX_PARTS: usize = 64;

/// `sets/index.toml`: the entries, in the order they are offered. A key an older host does not know is ignored.
#[derive(Deserialize)]
struct Index {
    #[serde(default)]
    entries: Vec<IndexEntry>,
}

/// One entry of the index: the folder `<id>/` holds `upstream.toml`, `catalogue.toml` and `settings.toml`, and the files named here.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IndexEntry {
    id: String,
    /// `kinds/<kind>.toml`
    #[serde(default)]
    kinds: Vec<String>,
    /// `tex/<name>`
    #[serde(default)]
    wrappers: Vec<String>,
    /// `starters/<name>`
    #[serde(default)]
    starters: Vec<String>,
    /// `README.md`
    #[serde(default)]
    readme: bool,
}

/// A name of a file or folder of the package: plain characters, no `..`, no leading dot, nothing Windows would refuse (EXT-272).
fn plain_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && !name.starts_with('.') && !name.contains("..") && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) && crate::fsutil::portable_problems(name, 100).is_empty()
}

/// A real folder, not a link to one (a junction on Windows counts as a link).
fn real_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && !crate::fsutil::is_link(&m))
}

/// What was read of one package folder: the entries that passed every check, the texts they were made from (the same order) and the reason
/// of each entry or file that was refused. `declared` is false for an add-on without a `[catalogue]` table.
#[derive(Default)]
struct Loaded {
    declared: bool,
    entries: Vec<Entry>,
    #[cfg(test)]
    raws: Vec<Raw>,
    problems: Vec<String>,
}

/// The files read so far, against the limits of one package.
struct Reader {
    files: usize,
    bytes: usize,
}

impl Reader {
    /// One file of the package as text: a plain file (no link), UTF-8 without NUL, at most 256 KB, within the counts of the package.
    fn read(&mut self, path: &Path, what: &str) -> Result<String, String> {
        let meta = std::fs::symlink_metadata(path).map_err(|_| format!("{what} is missing"))?;
        if !meta.is_file() || crate::fsutil::is_link(&meta) {
            return Err(format!("{what} is not a plain file (a link or a folder)"));
        }
        if self.files >= MAX_CATALOGUE_FILES {
            return Err(format!("{what}: a catalogue has at most {MAX_CATALOGUE_FILES} files"));
        }
        let text = crate::fsutil::read_small_to_string(path, MAX_CATALOGUE_FILE_BYTES + 1).ok_or_else(|| format!("{what} is not UTF-8 text or is larger than {} KB", MAX_CATALOGUE_FILE_BYTES / 1024))?;
        if text.contains('\0') {
            return Err(format!("{what} has a NUL"));
        }
        if self.bytes + text.len() > MAX_CATALOGUE_TOTAL {
            return Err(format!("{what}: the files of a catalogue are larger than {} MB in all", MAX_CATALOGUE_TOTAL >> 20));
        }
        self.files += 1;
        self.bytes += text.len();
        Ok(text)
    }

    /// The files of one entry of the index, as the [`Raw`] that [`Entry::parse`] checks.
    fn entry(&mut self, root: &Path, e: &IndexEntry) -> Result<Raw, String> {
        let id = e.id.as_str();
        let fail = |why: String| format!("{id}: {why}");
        if !plain_name(id) {
            return Err(fail("the id is not a plain name".into()));
        }
        let dir = root.join(id);
        if !real_folder(&dir) {
            return Err(fail("there is no folder of this name (or it is a link)".into()));
        }
        for (what, names) in [("kinds", &e.kinds), ("wrappers", &e.wrappers), ("starters", &e.starters)] {
            if names.len() > MAX_PARTS {
                return Err(fail(format!("more than {MAX_PARTS} {what}")));
            }
            if let Some(bad) = names.iter().find(|n| !plain_name(n)) {
                return Err(fail(format!("{bad:?} is not a plain name")));
            }
            if names.iter().enumerate().any(|(i, n)| names[..i].contains(n)) {
                return Err(fail(format!("a name is listed twice in {what}")));
            }
        }
        let mut part = |sub: &str, file: &str| -> Result<String, String> {
            let folder = if sub.is_empty() { dir.clone() } else { dir.join(sub) };
            if !real_folder(&folder) {
                return Err(fail(format!("{sub} is not a folder (or it is a link)")));
            }
            self.read(&folder.join(file), &format!("{id}/{}{file}", if sub.is_empty() { String::new() } else { format!("{sub}/") })).map_err(|why| if why.starts_with(id) { why } else { fail(why) })
        };
        let upstream = part("", "upstream.toml")?;
        let catalogue = part("", "catalogue.toml")?;
        let settings = part("", "settings.toml")?;
        let kinds = e.kinds.iter().map(|k| Ok::<_, String>((leak(k.clone()), leak(part("kinds", &format!("{k}.toml"))?)))).collect::<Result<Vec<_>, String>>()?;
        let wrappers = e.wrappers.iter().map(|w| Ok::<_, String>((leak(w.clone()), leak(part("tex", w)?)))).collect::<Result<Vec<_>, String>>()?;
        let starters = e.starters.iter().map(|s| Ok::<_, String>((leak(s.clone()), leak(part("starters", s)?)))).collect::<Result<Vec<_>, String>>()?;
        let readme = if e.readme { Some(leak(part("", "README.md")?)) } else { None };
        Ok(Raw { id: leak(id.to_string()), upstream: leak(upstream), catalogue: leak(catalogue), settings: leak(settings), kinds: Vec::leak(kinds), wrappers: Vec::leak(wrappers), starters: Vec::leak(starters), readme })
    }
}

/// A text that lives as long as the program: a catalogue is read once for as long as the add-on stays on, and its text is bounded (4 MB).
fn leak(text: String) -> &'static str {
    Box::leak(text.into_boxed_str())
}

/// Read the catalogue of the package folder `dir` (`sets/` of the add-on): the index, then each entry of it that passes every check
/// (EXT-272). Nothing here panics or stops on a bad file: the entry is refused and the reason is in `problems`.
fn read_package(dir: &Path) -> Loaded {
    let mut out = Loaded { declared: true, ..Loaded::default() };
    if !real_folder(dir) {
        out.problems.push(format!("the folder {} of the catalogue is missing (or a link)", dir.display()));
        return out;
    }
    let mut reader = Reader { files: 0, bytes: 0 };
    let index = match reader.read(&dir.join("index.toml"), "index.toml").and_then(|t| toml::from_str::<Index>(&t).map_err(|e| format!("index.toml: {}", e.message()))) {
        Ok(i) => i,
        Err(why) => {
            out.problems.push(why);
            return out;
        }
    };
    if index.entries.len() > MAX_CATALOGUE_ENTRIES {
        out.problems.push(format!("index.toml lists {} entries: only the first {MAX_CATALOGUE_ENTRIES} are read", index.entries.len()));
    }
    for e in index.entries.iter().take(MAX_CATALOGUE_ENTRIES) {
        if out.entries.iter().any(|o| o.id == e.id) {
            out.problems.push(format!("{}: the id is listed twice", e.id));
            continue;
        }
        match reader.entry(dir, e).and_then(|raw| Entry::parse(&raw).map(|entry| (raw, entry))) {
            Ok((_raw, entry)) => {
                #[cfg(test)]
                out.raws.push(_raw);
                out.entries.push(entry);
            }
            Err(why) => out.problems.push(why),
        }
    }
    out
}

/// An add-on that is on and declares a `[catalogue]` (EXT-272): what the app layer finds with the installer (`app/templates.rs`) and hands to [`refresh`], so that this module
/// knows nothing of add-ons or installers. The catalogue of a package is read once for each `(id, version)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    /// The id of the add-on.
    pub id: String,
    /// Its version: another version is another package.
    pub version: String,
    /// The folder of the catalogue in the add-on's package (its `sets/`); none when the add-on declares one that cannot be used (the manifest names no plain folder, or the add-on
    /// has no helper to take the folder from).
    pub dir: Option<PathBuf>,
}

/// What a package gives: its catalogue read, or an empty one that says why in the log.
fn load(package: &Package) -> Loaded {
    let loaded = package.dir.as_deref().map_or_else(|| Loaded { declared: true, problems: vec!["the catalogue folder is not named or the add-on has no helper".into()], ..Loaded::default() }, read_package);
    for why in &loaded.problems {
        tracing::warn!(extension = %package.id, "the template catalogue: {}", why);
    }
    loaded
}

// ---------------------------------------------------------------- what is on now

/// What the add-ons give now: the entries, and whether an add-on that is on offers a catalogue at all.
struct State {
    now: Published,
    available: bool,
    /// the add-ons that were on at the last [`refresh`]; in memory, so asking whether they changed reads no disk
    seen: Option<Vec<String>>,
    /// what was read, by add-on id and version, **for as long as the program runs**: the texts of a package are leaked to be `&'static` (the entries are handed out as such), so a
    /// package that is switched off and on again, or removed and installed again at the same version, is not read and leaked a second time
    cache: Option<HashMap<(String, String), Arc<Loaded>>>,
    /// every list of entries that was offered so far: the same list offered again is the same slice, not a new copy of its texts
    history: Vec<Published>,
    /// a test that did not call [`refresh`] gets the package of this repository (see [`globals`])
    #[cfg(test)]
    touched: bool,
}

/// One list of entries, leaked: what [`entries`] hands out.
#[derive(Clone, Copy)]
struct Published {
    entries: &'static [Entry],
    #[cfg(test)]
    raws: &'static [Raw],
}

impl State {
    const NEW: State = State {
        now: Published {
            entries: &[],
            #[cfg(test)]
            raws: &[],
        },
        available: false,
        seen: None,
        cache: None,
        history: Vec::new(),
        #[cfg(test)]
        touched: false,
    };

    /// Make `loaded` what is offered: the entries in the order of the add-ons, the first of an id wins.
    fn publish(&mut self, loaded: &[Arc<Loaded>]) {
        let mut entries: Vec<Entry> = Vec::new();
        for e in loaded.iter().flat_map(|l| &l.entries) {
            if !entries.iter().any(|o| o.id == e.id) {
                entries.push(e.clone());
            }
        }
        self.available = loaded.iter().any(|l| l.declared);
        // a refresh that changes nothing keeps the slice it has, and a list that was offered before is the same slice again
        if entries == self.now.entries {
            return;
        }
        if let Some(before) = self.history.iter().find(|p| p.entries == &entries[..]) {
            self.now = *before;
            return;
        }
        #[cfg(test)]
        let raws: Vec<Raw> = entries.iter().filter_map(|e| loaded.iter().find_map(|l| l.entries.iter().position(|o| o.id == e.id).map(|i| l.raws[i]))).collect();
        let now = Published {
            entries: Box::leak(entries.into_boxed_slice()),
            #[cfg(test)]
            raws: Box::leak(raws.into_boxed_slice()),
        };
        self.history.push(now);
        self.now = now;
    }
}

#[cfg(not(test))]
static STATE: Mutex<State> = Mutex::new(State::NEW);

#[cfg(test)]
thread_local! {
    static STATE: std::cell::RefCell<State> = const { std::cell::RefCell::new(State::NEW) };
}

/// Work on what is offered: one value for the whole program, or for each thread in a test (a test runs its window on its own thread, so
/// tests never see each other's add-ons). **A test that never called [`refresh`] sees the package of this repository**
/// (`crates/shale-addon-latex/sets/`, read by the same reader), so the tests of the import, the setup and the dialogs need no add-on rig.
fn globals<R>(f: impl FnOnce(&mut State) -> R) -> R {
    #[cfg(not(test))]
    {
        f(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()))
    }
    #[cfg(test)]
    {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            if !s.touched {
                s.touched = true;
                let loaded = Arc::new(read_package(&Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/shale-addon-latex/sets")));
                s.publish(&[loaded]);
            }
            f(&mut s)
        })
    }
}

/// Tell the catalogue which add-ons are switched on (`enabled`) and, when that changed, which of them offer a catalogue (`packages`, a plain list the app layer makes with the installer:
/// an add-on that is on and declares `[catalogue]`, EXT-272). Called every frame and free when `enabled` is as it was (the list is not even made, and no disk is read); a package is
/// read only the first time an add-on, at that version, is seen on, and the read is kept for as long as the program runs ([`State::cache`]). Without a package the catalogue is empty.
pub fn refresh(enabled: &[String], packages: impl FnOnce() -> Vec<Package>) {
    let changed = globals(|g| {
        let same = g.seen.as_deref() == Some(enabled);
        g.seen = Some(enabled.to_vec());
        !same
    });
    if !changed {
        return;
    }
    let packages = packages();
    globals(|g| {
        let cache = g.cache.get_or_insert_with(HashMap::new);
        let loaded: Vec<Arc<Loaded>> = packages.iter().map(|p| cache.entry((p.id.clone(), p.version.clone())).or_insert_with(|| Arc::new(load(p))).clone()).collect();
        g.publish(&loaded);
    });
}

/// Whether an add-on that is installed and switched on offers a catalogue. When it does not (the LaTeX add-on is missing or off), the
/// catalogue is empty and the pages that list it say where it comes from ([`missing_note`], EXT-272).
pub fn available() -> bool {
    globals(|g| g.available)
}

/// The line a page shows in place of the catalogue while no add-on offers one.
pub fn missing_note() -> Option<&'static str> {
    (!available()).then_some("The template sets come with the LaTeX add-on. It is not installed or not switched on: install it and switch it on in Settings → Add-ons.")
}

/// Every entry of the catalogue, TU Darmstadt first (an entry that does not parse is left out); none while no add-on offers one.
pub fn entries() -> &'static [Entry] {
    globals(|g| g.now.entries)
}

/// The entry of an id.
pub fn entry(id: &str) -> Option<&'static Entry> {
    entries().iter().find(|e| e.id == id)
}

/// The recipes a set that is no entry may be recognised as (EXT-273): those entries that have a `signature`, in the order of the catalogue, as many as a request may carry
/// ([`MAX_RECIPES`] of them, [`MAX_RECIPE_BYTES`] of text in all; an entry over the budget is left out and the log says so). The helper takes the first whose signature file is in the set's `tex/`.
pub fn recognisable() -> Vec<TemplateRecipe> {
    let (mut chosen, mut bytes) = (Vec::new(), 0);
    for entry in entries().iter().filter(|e| e.offer.signature.is_some()) {
        match entry.recipe() {
            Ok(r) if chosen.len() < MAX_RECIPES && bytes + r.text_bytes() <= MAX_RECIPE_BYTES => {
                bytes += r.text_bytes();
                chosen.push(r);
            }
            Ok(_) => tracing::warn!("the template catalogue: {} is left out of the entries a set is recognised as: too many, or too much text for one request", entry.id),
            Err(why) => tracing::warn!("the template catalogue: {why}"),
        }
    }
    chosen
}

/// The TeX Live packages the catalogue's templates need: what `install::install_missing` may be
/// asked to install besides Shale's own list. Empty without the add-on (EXT-272).
pub fn packages() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = entries().iter().flat_map(|e| e.upstream.packages.iter().map(String::as_str)).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// The texts every entry was made from.
#[cfg(test)]
pub(super) fn raw() -> &'static [Raw] {
    globals(|g| g.now.raws)
}

/// Read the package folder `dir` as the host does: for the tests of the reader. The entries and the reasons of the refusals.
#[cfg(test)]
pub(super) fn read_for_test(dir: &Path) -> (Vec<Entry>, Vec<String>) {
    let l = read_package(dir);
    (l.entries, l.problems)
}
