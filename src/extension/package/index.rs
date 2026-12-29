//! The signed index of packages, `addons.json` (EXT-027, EXT-082): the only list an add-on is installed from. Its
//! version only goes up and it expires; the signature is checked before the JSON is read.

use super::file::{plain_id, Expected, MAX_PACKAGE};
use super::target::Target;
use crate::update::check::{safe_name, Version};
use crate::update::sshsig;
use serde::{Deserialize, Serialize};
use shale_source_protocol::Capabilities;

/// The namespace of the index's signature (no package namespace has two parts, EXT-082).
pub const NAMESPACE: &str = "shale-addon/index";
/// The most bytes of the index file.
pub const MAX_INDEX: usize = 1 << 20;

/// One package of the index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub version: String,
    /// `<os>-<arch>`; a system this Shale does not know is kept and never chosen.
    pub target: String,
    pub url: String,
    /// The SHA-256 of the package file, lower case hex.
    pub sha256: String,
    pub size: u64,
    /// What the add-on will ask for, to show before the install (the manifest is the truth, EXT-028).
    #[serde(default)]
    pub capabilities: Capabilities,
    /// The links a first-party add-on asks for before it is installed (EXT-242), as the raw entries of a manifest's `[[links]]` (EXT-238): they are
    /// checked by [`Entry::read_links`], and one that is not valid is ignored without refusing the index.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "shale_source_protocol::link_entries")]
    pub links: Vec<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    /// Only goes up (EXT-027).
    pub version: u64,
    /// Unix seconds; the index is refused at and after this time.
    pub expires: u64,
    pub entries: Vec<Entry>,
}

impl Index {
    /// The index in `bytes` when `signature` is the owner's (`key`) and the index is not older than `last_seen` and has
    /// not expired at `now` (unix seconds); otherwise the reason.
    pub fn verify(bytes: &[u8], signature: &str, key: &[u8; 32], now: u64, last_seen: u64) -> Result<Index, String> {
        if bytes.len() > MAX_INDEX {
            return Err(format!("the index is larger than {} KB: refused", MAX_INDEX >> 10));
        }
        sshsig::verify_bytes(bytes, signature, key, NAMESPACE).map_err(|e| format!("the add-on index is not signed by the owner of Shale's key: {e}"))?;
        let index: Index = serde_json::from_slice(bytes).map_err(|e| format!("the add-on index is damaged ({e})"))?;
        if index.version < last_seen {
            return Err(format!("the add-on index has version {}, and version {last_seen} was seen before: an older index is refused", index.version));
        }
        if now >= index.expires {
            return Err(format!("the add-on index (version {}) expired at unix time {}: it is refused until a new one is published", index.version, index.expires));
        }
        for e in &index.entries {
            e.check()?;
        }
        Ok(index)
    }

    /// The package of add-on `id` for the running Shale `shale_version` on `target`: only an entry of exactly that
    /// version is offered (EXT-030), and only one whose address ends in the package's file name (EXT-082).
    pub fn entry_for(&self, id: &str, shale_version: &str, target: Target) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id && e.version == shale_version && Target::parse(&e.target) == Some(target) && e.url.ends_with(&format!("/{}", e.expected(target).file_name())))
    }

    /// The entries that fit this Shale and system, for the page of add-ons.
    pub fn listing<'a>(&'a self, shale_version: &'a str, target: Target) -> impl Iterator<Item = &'a Entry> {
        self.entries.iter().filter(move |e| e.version == shale_version && Target::parse(&e.target) == Some(target))
    }
}

impl Entry {
    /// What the package of this entry must be.
    pub fn expected(&self, target: Target) -> Expected<'_> {
        Expected { id: &self.id, version: &self.version, target }
    }

    /// The links of the entry checked by the rules of EXT-238 to EXT-240. The page's sections of an add-on that is not installed are not known, so only
    /// the shape of a section id is checked (EXT-242). What is refused is left out.
    pub fn read_links(&self) -> shale_source_protocol::Links {
        shale_source_protocol::read_links(&self.links, None)
    }

    fn check(&self) -> Result<(), String> {
        let bad = |what: &str| Err(format!("the add-on index has an entry for {:?} {:?} with {what}", self.id, self.version));
        if !plain_id(&self.id) {
            return bad("an id that is not a plain one");
        }
        if !safe_name(&self.version) || Version::parse(&self.version).is_none() {
            return bad("a version that is not a plain one");
        }
        if self.sha256.len() != 64 || !self.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return bad("a SHA-256 that is not 64 lower case hex digits");
        }
        if self.size == 0 || self.size > MAX_PACKAGE {
            return bad("a size that is not within the limit of a package");
        }
        if !self.url.starts_with("https://") || self.url.contains(|c: char| c.is_control() || c.is_whitespace()) {
            return bad("an address that is not an https address");
        }
        Ok(())
    }
}
