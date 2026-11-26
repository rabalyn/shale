//! The catalogue of one-click template sets (TEX-080): data, not code. An entry says where a
//! template comes from (`upstream.toml`: repository and pinned commit, or a pinned archive, or a
//! TeX Live package; what to copy into the set, which `.ins` files to run, which TeX Live packages
//! it needs), what Shale adds (the document kinds, a wrapper `.sty`, the starting settings) and
//! how it is offered (`catalogue.toml`: a description, the licence, the logo slot, what the accent
//! setting is called and may be). The import (`import.rs`), the guided setup and Settings → LaTeX
//! work from these entries and know no template by name.
//!
//! The adapters of the real-world templates are the ones of the test ground (`tests/tex-catalogue/`,
//! TEX-061, TEX-062), compiled into the program, so what Shale offers is what was exported and
//! compiled there; the upstream files themselves (licences, logos) are never in the repository, the
//! import fetches them. TU Darmstadt (`assets/tex/sets/tuda/`) is the first entry; it names no
//! `copy`, so its class files are found in the archive.

use super::import::parse_github;
use super::sets::{AccentChoices, KindManifest, SetSettings, Source};
use serde::Deserialize;
use std::path::Path;
use std::sync::OnceLock;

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

/// The files of an entry as the program carries them.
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

/// An entry of the test ground's fixtures: `$id` is the folder of `tests/tex-catalogue/`.
macro_rules! fixture {
    ($id:literal, kinds: [$($kind:literal),+], wrappers: [$($wrapper:literal),*], starters: [$($starter:literal),*]) => {
        Raw {
            id: $id,
            upstream: include_str!(concat!("../../../tests/tex-catalogue/", $id, "/upstream.toml")),
            catalogue: include_str!(concat!("../../../tests/tex-catalogue/", $id, "/catalogue.toml")),
            settings: include_str!(concat!("../../../tests/tex-catalogue/", $id, "/settings.toml")),
            kinds: &[$(($kind, include_str!(concat!("../../../tests/tex-catalogue/", $id, "/kinds/", $kind, ".toml")))),+],
            wrappers: &[$(($wrapper, include_str!(concat!("../../../tests/tex-catalogue/", $id, "/tex/", $wrapper)))),*],
            starters: &[$(($starter, include_str!(concat!("../../../tests/tex-catalogue/", $id, "/starters/", $starter)))),*],
            readme: None,
        }
    };
}

macro_rules! tuda_kind {
    ($id:literal) => {
        ($id, include_str!(concat!("../../../assets/tex/sets/tuda/kinds/", $id, ".toml")))
    };
}

/// Every entry, in the order they are offered: TU Darmstadt first, then the others by name.
const RAW: &[Raw] = &[
    Raw {
        id: "tuda",
        upstream: include_str!("../../../assets/tex/sets/tuda/upstream.toml"),
        catalogue: include_str!("../../../assets/tex/sets/tuda/catalogue.toml"),
        settings: include_str!("../../../assets/tex/sets/tuda/settings.toml"),
        kinds: &[
            tuda_kind!("pub"),
            tuda_kind!("report"),
            tuda_kind!("exercise"),
            tuda_kind!("thesis"),
            tuda_kind!("phd"),
            tuda_kind!("beamer"),
            tuda_kind!("letter"),
            tuda_kind!("poster"),
            tuda_kind!("sciposter"),
            tuda_kind!("leaflet"),
            tuda_kind!("announcement"),
        ],
        wrappers: &[],
        starters: &[],
        readme: Some(include_str!("../../../assets/tex/sets/tuda/README.md")),
    },
    fixture!("hagenberg", kinds: ["thesis"], wrappers: ["hgb-shale.sty"], starters: ["refs.bib", "thesis.md"]),
    fixture!("hsh-slides", kinds: ["beamer"], wrappers: ["hsh-slides.sty"], starters: ["beamer.md"]),
    fixture!("hsh-thesis", kinds: ["thesis"], wrappers: ["hsh-thesis.sty"], starters: ["thesis.md"]),
    fixture!("iodhbwm", kinds: ["thesis"], wrappers: ["iodhbwm-shale.sty"], starters: ["refs.bib", "thesis.md"]),
    fixture!("kaobook", kinds: ["handout", "thesis"], wrappers: ["kaobook-shale.sty"], starters: ["handout.md", "refs.bib", "thesis.md"]),
    fixture!("mitthesis", kinds: ["thesis"], wrappers: ["mitthesis-shale.sty"], starters: ["refs.bib", "thesis.md"]),
    fixture!("scientific-thesis", kinds: ["thesis"], wrappers: ["sthesis-shale.sty"], starters: ["refs.bib", "thesis.md"]),
    fixture!("tudothesis", kinds: ["thesis"], wrappers: [], starters: ["refs.bib", "thesis.md"]),
    fixture!("tudscr", kinds: ["thesis"], wrappers: ["tudscr-koma-compat.sty"], starters: ["refs.bib", "thesis.md"]),
    fixture!("uni-stuttgart-dissertation", kinds: ["thesis"], wrappers: [], starters: ["refs.bib", "thesis.md"]),
];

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

    /// The note in the set's folder.
    pub fn readme_text(&self) -> String {
        if let Some(r) = self.readme {
            return r.to_string();
        }
        format!(
            "# {name}\n\n{desc}\n\nThis folder is a *template set* of Shale, made from Shale's template catalogue (`{id}`): {source}. The templates themselves are fetched when the set is imported and are not part of Shale; their licence: {licence}.\n\n| What | Where |\n|---|---|\n| The templates' class and package files and Shale's wrapper | `tex/` |\n| The document kinds | `kinds/<kind>.toml` |\n| Where the templates came from | `set.toml` |\n| Your choices (language, {accent}, fonts, ...) | `settings.toml` |\n\n\"Update set\" in **Settings → LaTeX → Template sets** fetches the pinned version again and keeps `settings.toml`.\n",
            name = self.name(),
            desc = self.offer.description,
            id = self.id,
            source = self.source().describe(),
            licence = self.offer.licence,
            accent = self.offer.accent.as_ref().map_or("accent colour".to_string(), |a| a.label.to_lowercase()),
        )
    }
}

static ENTRIES: OnceLock<Vec<Entry>> = OnceLock::new();

/// Every entry of the catalogue, TU Darmstadt first (an entry that does not parse is left out; a
/// test parses them all).
pub fn entries() -> &'static [Entry] {
    ENTRIES.get_or_init(|| RAW.iter().filter_map(|r| Entry::parse(r).ok()).collect())
}

/// The entry of an id.
pub fn entry(id: &str) -> Option<&'static Entry> {
    entries().iter().find(|e| e.id == id)
}

/// The entry that a set with these files is: the first whose `signature` is in `tex_dir`.
pub fn recognise(tex_dir: &Path) -> Option<&'static Entry> {
    entries().iter().find(|e| e.offer.signature.as_ref().is_some_and(|s| tex_dir.join(s).is_file()))
}

/// The TeX Live packages the catalogue's templates need: what `install::install_missing` may be
/// asked to install besides Shale's own list.
pub fn packages() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = entries().iter().flat_map(|e| e.upstream.packages.iter().map(String::as_str)).collect();
    all.sort_unstable();
    all.dedup();
    all
}

#[cfg(test)]
pub(super) fn raw() -> &'static [Raw] {
    RAW
}
