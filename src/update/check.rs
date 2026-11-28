//! Looking for a newer release (UPD-003 to UPD-006): the request to GitHub, the release it
//! answers with, the comparison of versions, the choice of the file for this computer, and the
//! download of that file into a staging folder, verified against its `.sha256` (UPD-006) and
//! against the signature of the owner of the release key (UPD-022).
//! Everything that touches the network goes through [`crate::download`] (`curl`).

use super::sshsig;
use crate::download::{self, Request};
use crate::pdf::tex::archive::sha256_hex;
use serde::Deserialize;
use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// The API of GitHub; the repository of Shale is [`REPOSITORY`].
pub const API: &str = "https://api.github.com";
pub const REPOSITORY: &str = "rabalyn/shale";

/// The most bytes of the release description from the API, of a checksum file and of a download.
const MAX_API: u64 = 4 << 20;
const MAX_SUM: u64 = 64 << 10;
const MAX_SIG: u64 = sshsig::MAX_SIG;
const MAX_ASSET: u64 = 400 << 20;
/// The most characters of the release notes that are kept.
const MAX_NOTES: usize = 20_000;

/// Where releases are asked for, and whose signature counts. Production: GitHub, https only, the
/// key built into Shale; tests: a pretend server on `127.0.0.1` and a key of the test (there is
/// no setting for either).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    api: String,
    allow_http: bool,
    signer: [u8; 32],
}

impl Source {
    pub fn github() -> Source {
        Source { api: API.to_string(), allow_http: false, signer: sshsig::release_key() }
    }

    /// Tests only: a pretend GitHub at `base` (`http://127.0.0.1:port`), whose releases are
    /// signed with the key of the test seed [`super::fake_github::SIGNER`].
    #[cfg(all(test, unix))]
    pub fn pretend(base: &str) -> Source {
        Source { api: base.trim_end_matches('/').to_string(), allow_http: true, signer: sshsig::testing::public(super::fake_github::SIGNER) }
    }

    /// The address of the newest release.
    pub fn latest_url(&self) -> String {
        format!("{}/repos/{REPOSITORY}/releases/latest", self.api)
    }

    /// Whether a download address of a release may be used: on GitHub only a file of a release of
    /// the repository (https, `<tag>/<file>` below the release folder, each a plain name, so no
    /// `..`, no encoded or odd characters); a pretend server in a test may hand out its own.
    pub fn accepts(&self, url: &str) -> bool {
        if url.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '%' | '?' | '#')) {
            return false;
        }
        if self.allow_http {
            let Some(rest) = url.strip_prefix("http://127.0.0.1:").or_else(|| url.strip_prefix("https://")) else { return false };
            return rest.split('/').skip(1).all(|seg| seg != "." && seg != "..");
        }
        match url.strip_prefix(&format!("https://github.com/{REPOSITORY}/releases/download/")) {
            Some(rest) => {
                let parts: Vec<&str> = rest.split('/').collect();
                parts.len() == 2 && parts.iter().all(|p| safe_name(p))
            }
            None => false,
        }
    }
}

/// Whether `name` is one plain file name: the characters of a release file (letters, digits,
/// `.`, `_`, `-`, `+`) and exactly one normal path component, so it can be put after a folder
/// without leaving it (UPD-026).
pub fn safe_name(name: &str) -> bool {
    use std::path::Component;
    if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+')) {
        return false;
    }
    let mut parts = Path::new(name).components();
    matches!((parts.next(), parts.next()), (Some(Component::Normal(n)), None) if n == std::ffi::OsStr::new(name))
}

// ---------------------------------------------------------------- versions

/// One dot-separated part of a pre-release (`rc`, `1`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Number(u64),
    Text(String),
}

impl Ord for Part {
    fn cmp(&self, other: &Part) -> Ordering {
        match (self, other) {
            (Part::Number(a), Part::Number(b)) => a.cmp(b),
            (Part::Text(a), Part::Text(b)) => a.cmp(b),
            // semver: a number is lower than text
            (Part::Number(_), Part::Text(_)) => Ordering::Less,
            (Part::Text(_), Part::Number(_)) => Ordering::Greater,
        }
    }
}

impl PartialOrd for Part {
    fn partial_cmp(&self, other: &Part) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A semantic version (`0.6.7`, `1.0.0-rc.1`, a leading `v` allowed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    core: [u64; 3],
    pre: Vec<Part>,
}

impl Version {
    pub fn parse(text: &str) -> Option<Version> {
        let text = text.trim();
        let text = text.strip_prefix('v').unwrap_or(text);
        // build metadata does not count in the order, but it must be a semantic version's (dot-separated
        // identifiers of letters, digits and `-`): the text becomes part of a file name (UPD-026)
        let (text, meta) = match text.split_once('+') {
            Some((t, m)) => (t, Some(m)),
            None => (text, None),
        };
        if meta.is_some_and(|m| m.split('.').any(|id| id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))) {
            return None;
        }
        let (core, pre) = match text.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (text, None),
        };
        let mut nums = core.split('.').map(|n| if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) { n.parse::<u64>().ok() } else { None });
        let version = [nums.next()??, nums.next()??, nums.next()??];
        if nums.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => vec![],
            Some(p) => p
                .split('.')
                .map(|s| {
                    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                        None
                    } else if s.bytes().all(|b| b.is_ascii_digit()) {
                        s.parse().ok().map(Part::Number)
                    } else {
                        Some(Part::Text(s.to_string()))
                    }
                })
                .collect::<Option<Vec<_>>>()?,
        };
        Some(Version { core: version, pre })
    }

    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Version) -> Ordering {
        self.core.cmp(&other.core).then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            // a release is newer than its own pre-releases
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => self.pre.cmp(&other.pre),
        })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Version) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Whether `latest` is a version newer than `current`; a text that is no version is never newer.
pub fn is_newer(current: &str, latest: &str) -> bool {
    match (Version::parse(current), Version::parse(latest)) {
        (Some(c), Some(l)) => l > c,
        _ => false,
    }
}

// ---------------------------------------------------------------- the release

/// A file of a release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// A published release: its version (`0.6.7`, without the `v`), its notes and its files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct RawAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<RawAsset>,
}

/// The release in the answer of the API. `None` for a draft, a pre-release, or a tag that is
/// not a plain version: those are never offered. An answer that is no release is an error.
pub fn parse_release(json: &str) -> Result<Option<Release>, String> {
    let raw: RawRelease = serde_json::from_str(json).map_err(|e| format!("GitHub's answer is not a release ({e})"))?;
    if raw.draft || raw.prerelease {
        return Ok(None);
    }
    if !Version::parse(&raw.tag_name).is_some_and(|v| !v.is_prerelease()) {
        return Ok(None);
    }
    let version = raw.tag_name.trim().trim_start_matches('v').to_string();
    if !safe_name(&version) {
        return Ok(None);
    }
    let notes: String = raw.body.unwrap_or_default().chars().take(MAX_NOTES).collect();
    let assets = raw.assets.into_iter().map(|a| Asset { name: a.name, url: a.browser_download_url, size: a.size }).collect();
    Ok(Some(Release { version, notes, assets }))
}

/// The name of the download for a system (as `.github/workflows/build.yml` names them), or none
/// when there is no build for it.
pub fn asset_name(version: &str, os: &str, arch: &str) -> Option<String> {
    let (system, ext) = match (os, arch) {
        ("linux", "x86_64") => ("linux-x86_64", "tar.gz"),
        ("macos", "aarch64") => ("macos-arm64", "dmg"),
        ("windows", "x86_64") => ("windows-x86_64", "zip"),
        _ => return None,
    };
    Some(format!("shale-{version}-{system}.{ext}"))
}

/// The download of this system, its checksum file and its signature file, or what is missing in
/// words. A release without a signature file is not installed by Shale (UPD-022): the owner signs
/// the files after GitHub has published them, so older releases and the first hours of a new one
/// have none.
pub fn asset_for<'a>(release: &'a Release, os: &str, arch: &str) -> Result<(&'a Asset, &'a Asset, &'a Asset), String> {
    let name = asset_name(&release.version, os, arch).ok_or_else(|| format!("there is no download of Shale {} for {os} on {arch}", release.version))?;
    let find = |n: &str| release.assets.iter().find(|a| a.name == n);
    let file = find(&name).ok_or_else(|| format!("the release {} has no file {name}", release.version))?;
    let sum = find(&format!("{name}.sha256")).ok_or_else(|| format!("the release {} has no checksum file for {name}, so it is not installed", release.version))?;
    let sig = find(&format!("{name}.sig")).ok_or_else(|| {
        format!(
            "the release {} has no signature file for {name} (it is signed some time after it is published, and older releases are not signed), so Shale does not download or install it by itself; you can download it from {}",
            release.version,
            release_page(&release.version)
        )
    })?;
    Ok((file, sum, sig))
}

/// The page of all releases on GitHub.
pub fn releases_page() -> String {
    format!("https://github.com/{REPOSITORY}/releases")
}

/// The page of a release on GitHub.
pub fn release_page(version: &str) -> String {
    format!("https://github.com/{REPOSITORY}/releases/tag/v{version}")
}

/// The hash in a `.sha256` file (`<hex>  <name>`, as `sha256sum` and `shasum -a 256` write it),
/// which must name `name`.
pub fn parse_checksum(text: &str, name: &str) -> Result<String, String> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).ok_or("the checksum file is empty")?;
    let mut words = line.split_whitespace();
    let hash = words.next().unwrap_or("").to_ascii_lowercase();
    let file = words.next().map(|f| f.trim_start_matches('*'));
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the checksum file does not hold a SHA-256 hash".into());
    }
    match file {
        Some(f) if f != name => Err(format!("the checksum file is for {f}, not for {name}")),
        _ => Ok(hash),
    }
}

// ---------------------------------------------------------------- asking GitHub

/// The newest release as GitHub tells it (`None`: nothing that may be offered).
pub fn fetch_latest(source: &Source, cancel: &AtomicBool) -> Result<Option<Release>, String> {
    let _flow = tracing::info_span!("flow.update_check", peer = "app").entered();
    let dir = crate::userdirs::temp_dir().join(format!("shale-update-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
    // a new folder of the person alone, never one that already exists
    crate::fsutil::create_private_dir_new(&dir).map_err(|e| format!("no temporary folder ({e})"))?;
    let file = dir.join("latest.json");
    let url = source.latest_url();
    let request = Request { url: &url, max_bytes: MAX_API, timeout: Duration::from_secs(60), allow_http: source.allow_http, headers: &["Accept: application/vnd.github+json", "X-GitHub-Api-Version: 2022-11-28"] };
    let got = tracing::info_span!("flow.update_check.request", peer = "github")
        .in_scope(|| download::to_file(cancel, &request, &file))
        .and_then(|()| tracing::info_span!("flow.update_check.read_answer", peer = "disk").in_scope(|| crate::fsutil::read_to_string(&file)).map_err(|e| format!("the answer could not be read ({e})")));
    let _ = std::fs::remove_dir_all(&dir);
    parse_release(&got?)
}

// ---------------------------------------------------------------- the download

/// A release file that was downloaded and whose checksum and signature matched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Staged {
    pub version: String,
    /// The folder of this version in the staging area.
    pub dir: PathBuf,
    pub archive: PathBuf,
    /// The SHA-256 of the bytes that were verified; the install checks the file against it again (UPD-027).
    pub sha256: String,
}

/// Where the downloads of updates are kept: `<data>/shale/updates`, a folder of the person alone
/// (UPD-006). Empty when the system names no data folder: there is no fallback to a shared
/// temporary folder, and [`stage`] refuses an empty one.
pub fn staging_root() -> PathBuf {
    crate::userdirs::data_dir().map(|d| d.join("shale").join("updates")).unwrap_or_default()
}

/// The checksum of `name` in the text of its `.sha256` file against `bytes`; the digest on success.
pub(super) fn verify_bytes(bytes: &[u8], sum_text: &str, name: &str) -> Result<String, String> {
    let want = parse_checksum(sum_text, name).map_err(|e| format!("{e}. Nothing was installed."))?;
    let got = sha256_hex(bytes);
    if got == want {
        Ok(got)
    } else {
        Err(format!("{name} is damaged: its SHA-256 is {got}, the release says {want}. It was deleted and nothing was installed."))
    }
}

/// Whether `sig_text` is the signature of `bytes` by the owner of `signer`, in the namespace of the file `name`.
fn verify_signature(bytes: &[u8], sig_text: &str, name: &str, signer: &[u8; 32]) -> Result<(), String> {
    sshsig::verify_bytes(bytes, sig_text, signer, &sshsig::namespace(name)).map_err(|e| {
        format!(
            "{name} is not signed by the owner of Shale's release key: {e}. It was deleted and nothing was installed. Do not use this file; tell the owner of Shale, and download the release by hand from {} only if you trust it.",
            releases_page()
        )
    })
}

/// Download the file of `release` for this system, its checksum and its signature into
/// `<root>/<version>/` and verify both, on the one buffer that was read from the disk. A file that
/// is already there and passes is not downloaded again. On any error the folder of this version
/// is removed.
pub fn stage(source: &Source, release: &Release, os: &str, arch: &str, root: &Path, cancel: &AtomicBool) -> Result<Staged, String> {
    let _flow = tracing::info_span!("flow.update_download", peer = "app").entered();
    if root.as_os_str().is_empty() {
        return Err("there is no folder of your own for the download of an update".into());
    }
    if !safe_name(&release.version) {
        return Err(format!("the release names the version {:?}, which is not a version: refused", release.version));
    }
    let (file, sum, sig) = asset_for(release, os, arch)?;
    for a in [file, sum, sig] {
        if !source.accepts(&a.url) {
            return Err(format!("the release names the address {:?} for {}, which is not a download of Shale: refused", a.url, a.name));
        }
    }
    let dir = tracing::info_span!("flow.update_download.prepare", peer = "disk").in_scope(|| {
        crate::fsutil::ensure_private_dir(root).map_err(|e| format!("{} could not be made ({e})", root.display()))?;
        clear_other_versions(root, &release.version);
        let dir = root.join(&release.version);
        crate::fsutil::ensure_private_dir(&dir).map(|()| dir.clone()).map_err(|e| format!("{} could not be made ({e})", dir.display()))
    })?;
    let staged = stage_in(source, (file, sum, sig), &dir, &release.version, cancel);
    if staged.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    staged
}

fn stage_in(source: &Source, (file, sum, sig): (&Asset, &Asset, &Asset), dir: &Path, version: &str, cancel: &AtomicBool) -> Result<Staged, String> {
    let (archive, sum_file, sig_file) = (dir.join(&file.name), dir.join(&sum.name), dir.join(&sig.name));
    let get = |a: &Asset, to: &Path, max: u64, secs: u64| download::to_file(cancel, &Request { url: &a.url, max_bytes: max, timeout: Duration::from_secs(secs), allow_http: source.allow_http, headers: &[] }, to);
    // the checksum and the signature are always fetched anew: a download that was kept is checked against the current ones
    tracing::info_span!("flow.update_download.checksum_download", peer = "github").in_scope(|| get(sum, &sum_file, MAX_SUM, 120))?;
    tracing::info_span!("flow.update_download.signature_download", peer = "github").in_scope(|| get(sig, &sig_file, MAX_SIG, 120))?;
    let sum_text = crate::fsutil::read_to_string(&sum_file).map_err(|e| format!("the checksum file could not be read ({e}). Nothing was installed."))?;
    let sig_text = crate::fsutil::read_to_string(&sig_file).map_err(|e| format!("the signature file could not be read ({e}). Nothing was installed."))?;
    let check = |bytes: &[u8]| verify_bytes(bytes, &sum_text, &file.name).and_then(|digest| verify_signature(bytes, &sig_text, &file.name, &source.signer).map(|()| digest));
    let kept = if archive.is_file() { crate::fsutil::read(&archive).ok().and_then(|bytes| check(&bytes).ok()) } else { None };
    let sha256 = match kept {
        Some(digest) => digest,
        None => {
            let _ = std::fs::remove_file(&archive);
            tracing::info_span!("flow.update_download.archive_download", peer = "github").in_scope(|| get(file, &archive, MAX_ASSET, 30 * 60))?;
            let bytes = crate::fsutil::read(&archive).map_err(|e| format!("the download could not be read ({e}). Nothing was installed."))?;
            tracing::info_span!("flow.update_download.verify", peer = "disk").in_scope(|| verify_bytes(&bytes, &sum_text, &file.name))?;
            tracing::info_span!("flow.update_download.verify_signature", peer = "disk").in_scope(|| verify_signature(&bytes, &sig_text, &file.name, &source.signer))?;
            sha256_hex(&bytes)
        }
    };
    Ok(Staged { version: version.to_string(), dir: dir.to_path_buf(), archive, sha256 })
}

/// The folders of other versions in the staging area, which an update that went through can remove.
pub fn clear_other_versions(root: &Path, keep: &str) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    for e in entries.flatten() {
        if e.file_name().to_string_lossy() != keep && e.path().is_dir() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}
