//! Versions, `ssp/hello` and its negotiation (EXT-004, EXT-006).

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// `MAJOR.MINOR` of the protocol, apart from Shale's version (EXT-006). On the wire a string such as `"1.0"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProtocolVersion {
    pub major: u32,
    pub minor: u32,
}

impl ProtocolVersion {
    /// The version this crate speaks.
    pub const CURRENT: ProtocolVersion = ProtocolVersion { major: 1, minor: 0 };

    pub const fn new(major: u32, minor: u32) -> ProtocolVersion {
        ProtocolVersion { major, minor }
    }

    pub fn parse(s: &str) -> Option<ProtocolVersion> {
        let (major, minor) = s.split_once('.')?;
        Some(ProtocolVersion { major: major.parse().ok()?, minor: minor.parse().ok()? })
    }
}

impl fmt::Display for ProtocolVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)
    }
}

impl Serialize for ProtocolVersion {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for ProtocolVersion {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        ProtocolVersion::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("not a MAJOR.MINOR version: {s:?}")))
    }
}

/// An inclusive range of protocol versions, as a manifest declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolRange {
    pub min: ProtocolVersion,
    pub max: ProtocolVersion,
}

/// Who an extension is, in its `hello`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionInfo {
    pub id: String,
    pub version: String,
    /// Hash of the manifest, hex.
    #[serde(default)]
    pub manifest_hash: String,
}

/// The params of `ssp/hello` (both sides send it, EXT-004). The host leaves `extension` out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    /// Every protocol version this side speaks.
    pub protocol: Vec<ProtocolVersion>,
    /// A feature is used only when both sides list it. A name that starts with `x-` is experimental.
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extension: Option<ExtensionInfo>,
}

impl Hello {
    pub fn new(protocol: Vec<ProtocolVersion>, features: &[&str]) -> Hello {
        Hello { protocol, features: features.iter().map(|f| (*f).to_string()).collect(), extension: None }
    }
}

/// Whether a feature name is experimental (`x-`, EXT-007). Refusing one outside a dev build is the host's job.
pub fn is_experimental(feature: &str) -> bool {
    feature.starts_with("x-")
}

/// What two `hello`s agree on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Negotiated {
    /// The highest common major, with the lower of the two highest minors of it.
    pub version: ProtocolVersion,
    /// The features both sides list, in the order of the local side.
    pub features: Vec<String>,
}

impl Negotiated {
    pub fn has(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }
}

/// The two sides speak no major in common.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoCommonMajor {
    pub local: Vec<ProtocolVersion>,
    pub remote: Vec<ProtocolVersion>,
}

impl fmt::Display for NoCommonMajor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |v: &[ProtocolVersion]| v.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        write!(f, "no protocol major in common (this side: {}; the other: {})", list(&self.local), list(&self.remote))
    }
}

impl std::error::Error for NoCommonMajor {}

fn highest_minor(versions: &[ProtocolVersion], major: u32) -> Option<u32> {
    versions.iter().filter(|v| v.major == major).map(|v| v.minor).max()
}

/// The highest common major wins; its minor is the lower of the two sides' highest; a feature is kept when both
/// list it (EXT-004).
pub fn negotiate(local: &Hello, remote: &Hello) -> Result<Negotiated, NoCommonMajor> {
    let major = local.protocol.iter().map(|v| v.major).filter(|m| highest_minor(&remote.protocol, *m).is_some()).max();
    let Some(major) = major else { return Err(NoCommonMajor { local: local.protocol.clone(), remote: remote.protocol.clone() }) };
    let minor = highest_minor(&local.protocol, major).unwrap_or(0).min(highest_minor(&remote.protocol, major).unwrap_or(0));
    let mut features: Vec<String> = Vec::new();
    for f in &local.features {
        if remote.features.contains(f) && !features.contains(f) {
            features.push(f.clone());
        }
    }
    Ok(Negotiated { version: ProtocolVersion { major, minor }, features })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello(versions: &[(u32, u32)], features: &[&str]) -> Hello {
        Hello::new(versions.iter().map(|(a, b)| ProtocolVersion::new(*a, *b)).collect(), features)
    }

    #[test]
    fn ext_004_highest_common_major_wins() {
        let n = negotiate(&hello(&[(1, 0), (2, 1)], &[]), &hello(&[(1, 3), (2, 0), (3, 0)], &[])).unwrap();
        assert_eq!(n.version, ProtocolVersion::new(2, 0), "major 2 is common and higher, minor is the lower of 1 and 0");
        let n = negotiate(&hello(&[(1, 5)], &[]), &hello(&[(1, 2)], &[])).unwrap();
        assert_eq!(n.version, ProtocolVersion::new(1, 2));
    }

    #[test]
    fn ext_004_no_common_major_is_an_error() {
        let e = negotiate(&hello(&[(1, 0)], &[]), &hello(&[(2, 0)], &[])).unwrap_err();
        assert_eq!(e.local, vec![ProtocolVersion::new(1, 0)]);
        assert!(e.to_string().contains("no protocol major in common"));
        assert!(negotiate(&hello(&[], &[]), &hello(&[(1, 0)], &[])).is_err());
    }

    #[test]
    fn ext_004_features_are_the_intersection() {
        let n = negotiate(&hello(&[(1, 0)], &["threads", "reactions", "x-new"]), &hello(&[(1, 0)], &["x-new", "polls", "threads", "threads"])).unwrap();
        assert_eq!(n.features, vec!["threads".to_string(), "x-new".to_string()]);
        assert!(n.has("threads") && !n.has("polls") && !n.has("reactions"));
    }

    #[test]
    fn ext_004_experimental_features_start_with_x_dash() {
        assert!(is_experimental("x-vault-v2"));
        assert!(!is_experimental("threads") && !is_experimental("xylophone"));
    }

    #[test]
    fn ext_004_a_hello_round_trips_and_ignores_unknown_fields() {
        let mut h = hello(&[(1, 0)], &["threads"]);
        h.extension = Some(ExtensionInfo { id: "mail".into(), version: "0.1.0".into(), manifest_hash: "ab".into() });
        let text = serde_json::to_string(&h).unwrap();
        assert!(text.contains("\"protocol\":[\"1.0\"]"));
        assert_eq!(serde_json::from_str::<Hello>(&text).unwrap(), h);
        let h2: Hello = serde_json::from_str(r#"{"protocol":["1.2"],"future":{"a":1},"extension":{"id":"m","version":"1","more":true}}"#).unwrap();
        assert_eq!(h2.protocol, vec![ProtocolVersion::new(1, 2)]);
        assert!(h2.features.is_empty());
        assert_eq!(h2.extension.unwrap().manifest_hash, "");
    }

    #[test]
    fn ext_006_a_version_is_major_dot_minor() {
        assert_eq!(ProtocolVersion::CURRENT.to_string(), "1.0");
        assert_eq!(ProtocolVersion::parse("2.10"), Some(ProtocolVersion::new(2, 10)));
        for bad in ["1", "a.b", "1.", ".1", "1.0.0", ""] {
            assert_eq!(ProtocolVersion::parse(bad), None, "{bad}");
        }
        assert!(serde_json::from_str::<ProtocolVersion>("\"x\"").is_err());
        assert!(ProtocolVersion::new(1, 9) < ProtocolVersion::new(2, 0));
    }

    #[test]
    fn ext_006_the_crate_root_re_exports_the_current_major() {
        let a: crate::ProtocolVersion = crate::v1::ProtocolVersion::CURRENT;
        assert_eq!(a.major, 1);
    }
}
