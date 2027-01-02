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

    /// Protocol 1.2 (#1021, EXT-162): the chat additions. A side that speaks it lists it next to [`ProtocolVersion::CURRENT`] and 1.1 in its `hello`.
    pub const V1_2: ProtocolVersion = ProtocolVersion { major: 1, minor: 2 };

    /// Protocol 1.3 (#1329, EXT-300): the forge feature. A side that speaks it lists it next to the lower versions in its `hello`.
    pub const V1_3: ProtocolVersion = ProtocolVersion { major: 1, minor: 3 };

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
    /// The build id of a development build (EXT-281): a hash of the protocol crate's sources. A release build leaves it out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_id: Option<String>,
}

impl Hello {
    pub fn new(protocol: Vec<ProtocolVersion>, features: &[&str]) -> Hello {
        Hello { protocol, features: features.iter().map(|f| (*f).to_string()).collect(), extension: None, build_id: build_id().map(str::to_string) }
    }
}

/// The build id of this build (EXT-281): in a development build the hash of the protocol crate's sources, made by `build.rs`; in a
/// release build none, because the helpers shipped with a release come from the same build.
pub fn build_id() -> Option<&'static str> {
    if cfg!(debug_assertions) {
        Some(env!("SHALE_SSP_BUILD_ID"))
    } else {
        None
    }
}

/// The two sides of a handshake come from different sources of the protocol (EXT-281).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildMismatch {
    pub ours: String,
    pub theirs: String,
}

impl fmt::Display for BuildMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "this add-on's program was built from other sources than Shale (build {} here, {} there): rebuild it so both come from the same checkout", self.ours, self.theirs)
    }
}

impl std::error::Error for BuildMismatch {}

/// EXT-281: in a development build (`dev`) two `hello`s that both carry a build id must carry the same one. A side without an id (a release
/// build, or a program from before the id) is not refused, because it cannot be told from a release helper; in a release build (`dev` false)
/// nothing is checked: the version and the features are enough.
pub fn check_build_id(ours: &Hello, theirs: &Hello, dev: bool) -> Result<(), BuildMismatch> {
    match (dev, &ours.build_id, &theirs.build_id) {
        (true, Some(a), Some(b)) if a != b => Err(BuildMismatch { ours: a.clone(), theirs: b.clone() }),
        _ => Ok(()),
    }
}

/// The feature names of protocol 1.1 (#1020, EXT-094 to EXT-105). Each announces additive v1 changes (EXT-004,
/// EXT-006): a side that does not list a name does not use what it announces, and the other side does not expect it.
pub mod feature {
    /// The manifest's `note_layout`, `layout` in `vault/propose` (and the counts of its result), and the zone as a
    /// POSIX TZ rule in the sync params (EXT-095, EXT-096, EXT-097, EXT-098, EXT-099, EXT-101).
    pub const VAULT_LAYOUT: &str = "vault-layout";
    /// `usage` with `retention`, `usage/prune`, `vault/list` and `vault/retire` (EXT-102).
    pub const VAULT_RETIRE: &str = "vault-retire";
    /// `vault/state` and the opaque vault id in the sync params (EXT-103).
    pub const VAULT_STATE: &str = "vault-state";
    /// `to_blob` in `http/request` and the `blob` of its answer (EXT-101).
    pub const HTTP_BLOB: &str = "http-blob";
    /// `large` in the answer of `http/request` and the method `http/read` (EXT-110).
    pub const HTTP_READ: &str = "http-read";
    /// The manifest's `credential` and the `{"stored": true}` answer of a sign-in field (EXT-094).
    pub const CREDENTIAL_STORED: &str = "credential-stored";
    /// The manifest's `account_schema`, with the `secret` and `list` field kinds, and the account's record in the params of `sync`,
    /// `invoke` and `usage/prune` (EXT-104).
    pub const ACCOUNT_SCHEMA: &str = "account-schema";
    /// `confirmed` in the sync params, and `needs_confirm` and `counts` in its result (EXT-105, ZAM-035).
    pub const SYNC_CONFIRM: &str = "sync-confirm";
    /// The manifest's `note_layouts` and the `family`, `folder`, `subfolder`, `address_book` and `leading_union_keys` of a layout, the
    /// `family` of `vault/propose`, `vault/list` and `vault/retire`, and the link values `link` and `links` (EXT-111 to EXT-114).
    /// Needs `vault-layout`.
    pub const VAULT_FAMILIES: &str = "vault-families";

    /// The manifest's `[[importers]]` and the methods `importer/run` and `importer/entries` (EXT-144 to EXT-147).
    pub const IMPORTERS: &str = "importers";

    /// Every feature of 1.1, in the order of the rows.
    pub const V1_1: [&str; 9] = [CREDENTIAL_STORED, VAULT_LAYOUT, HTTP_BLOB, HTTP_READ, VAULT_RETIRE, VAULT_STATE, ACCOUNT_SCHEMA, SYNC_CONFIRM, VAULT_FAMILIES];

    /// The manifest's `[[sinks]]` and the methods `sink/check`, `sink/push`, `sink/entries` and `sink/open` (EXT-132 to EXT-139, #1146).
    /// Used only when both sides list it; within a major it changes only by adding.
    pub const SINKS: &str = "sinks";
    /// The manifest's sink key `review = true`, the method `sink/review` and the push's `overwrite` and the result's `stale` (EXT-418, EXT-416, #1414, #1179). Needs
    /// `sinks`. Used only when both sides list it; within a major it changes only by adding. It is not one of [`V1_1`]: like `sinks` it has no minor of its own.
    pub const SINK_REVIEW: &str = "sink-review";

    /// The helper of a sink knows the `held_back` list of `sink/push` and keeps a file on the target that the list names (EXT-200, #1515). A helper that does not
    /// list it ignores the list and deletes such a file, so the host does not push to it while a file is held back. Used only when both sides list it; it needs `sinks`.
    pub const SINK_HELD_BACK: &str = "sink-held-back";

    /// The chat timeline: `chat/open`, `chat/close`, `chat/paginate`, the `chat_event` payload, the room list and the notices (EXT-163, EXT-164, #1021).
    pub const CHAT_TIMELINE: &str = "chat-timeline";
    /// `chat/command` and its answers (EXT-165, #1021).
    pub const CHAT_SEND: &str = "chat-send";
    /// `chat/trust`: devices, verification, key backup and the recovery key (EXT-166, #1021).
    pub const CHAT_TRUST: &str = "chat-trust";
    /// Media and archive files by blob handle, and the archive requests (EXT-167, EXT-169, #1021).
    pub const CHAT_MEDIA: &str = "chat-media";
    /// `account/open` with the session secret for the add-on of that account only, and the flow step that hands the OAuth redirect back (EXT-168, EXT-171, #1021).
    pub const SESSION_SECRET: &str = "session-secret";
    /// `net/allow`: a host that appears at run time asks to be put on the account's list (EXT-172, #1021).
    pub const NET_ALLOW: &str = "net-allow";

    /// Every feature of 1.2, in the order of the rows. Each is used only when both sides list it (EXT-162).
    pub const V1_2: [&str; 6] = [CHAT_TIMELINE, CHAT_SEND, CHAT_TRUST, CHAT_MEDIA, SESSION_SECRET, NET_ALLOW];

    /// `pending` in the params of `sync`: the proposals the host accepted (`vault/propose` was answered) and has not written, which the add-on
    /// proposes again at the next run whatever its sync point says (EXT-289, #1390). Used only when both sides list it; within a major it changes
    /// only by adding. It is not one of [`V1_1`], like `sinks` and `importers`.
    pub const SYNC_PENDING: &str = "sync-pending";

    /// `device/state` and the manifest's `[[state]]` (EXT-485 to EXT-488, #1395). Used only when both sides list it; within a major it changes only by adding. Like
    /// [`SINKS`] it has no minor of its own.
    pub const DEVICE_STATE: &str = "device-state";

    /// The forge requests, `forge/repos`, `forge/list`, `forge/item`, `forge/comments`, `forge/runs`, `forge/run`, `forge/statuses`, `forge/search`, `forge/view`,
    /// `forge/act`, `forge/act_lookup` and `forge/job_log`, and the notification `forge/changed` (EXT-301 to EXT-304, EXT-326, EXT-327, EXT-416, #1329, #1335, #1501). Used only when both sides list it.
    pub const FORGE: &str = "forge";

    /// The manifest's `[link_source]` and the requests `link/search`, `link/card` and `link/file` (EXT-430 to EXT-434, #1584). Used only when both sides list it;
    /// within a major it changes only by adding. Like [`SINKS`] it has no minor of its own.
    pub const LINK_SOURCE: &str = "link-source";

    /// The request `link/picture` and the `picture` of a hit: the small pictures of a link source (EXT-457, #1600). Used only when both sides list it; it goes only with
    /// [`LINK_SOURCE`]; within a major it changes only by adding. Like [`SINKS`] it has no minor of its own.
    pub const LINK_PICTURE: &str = "link-picture";

    /// The cursor of `link/search` and of its answer: further pages of the hits (EXT-460, #1614). Used only when both sides list it; it goes only with
    /// [`LINK_SOURCE`]; within a major it changes only by adding. Like [`SINKS`] it has no minor of its own.
    pub const LINK_MORE: &str = "link-more";

    /// The add-on keeps the `send_id` of a message, edit or file command in its account's own store after the client stored the request, returns it on the outcome, and
    /// answers `chat/stored` (EXT-414, #1545). Used only when both sides list it; it needs `chat-send`. Within a major it changes only by adding. It is not one of
    /// [`V1_2`], like `sync-pending` it has no minor of its own: a host or an add-on without it behaves as before.
    pub const CHAT_STORED: &str = "chat-stored";

    /// The add-on holds messages that waited longer than a day until the person says (EXT-500, #1548): the notice `held` and the command `held`, and it sends what waits
    /// again when the connection is back. Used only when both sides list it; it needs `chat-send`. Like [`CHAT_STORED`] it has no minor of its own.
    pub const CHAT_HELD: &str = "chat-held";

    /// `tail_bytes` in `http/request` and `tail_of` in its answer: the host keeps only the end of a big answer, never on the disk (EXT-418, #1501). Offered to the forge
    /// add-on only. Used only when both sides list it.
    pub const HTTP_TAIL: &str = "http-tail";

    /// Every feature of 1.3, in the order of the rows. Each is used only when both sides list it (EXT-300).
    pub const V1_3: [&str; 2] = [FORGE, HTTP_TAIL];

    /// The manifest's `[[engines]]` and the methods `engine/check` and `engine/compile`, answered with `engine/result` (EXT-220 to EXT-222, #1026, ADR-0073).
    /// Used only when both sides list it; within a major it changes only by adding. It is not one of [`V1_1`]: like `sinks` and `importers` it has no minor of its own.
    pub const ENGINES: &str = "engines";

    /// The manifest's `[[file_formats]]` and the methods `diagram/open`, `diagram/page`, `diagram/index` and `diagram/close` (EXT-340, EXT-343, EXT-344, #1435, ADR-0083).
    /// Used only when both sides list it; within a major it changes only by adding (`diagram/relink` comes later). Like
    /// `engines` it has no minor of its own and is not one of [`V1_1`].
    pub const DIAGRAMS: &str = "diagrams";

    /// `version` in an item's envelope (EXT-192, #1023).
    pub const ITEM_VERSIONS: &str = "item-versions";
    /// The actions `put` and `delete` of `invoke`, with `expected_version` and the typed answer `WriteResult` (EXT-192).
    pub const ITEM_WRITE: &str = "item-write";
    /// The action `collections` of `invoke` and the `color` and `url` of a `Collection` (EXT-192).
    pub const COLLECTION_DISCOVERY: &str = "collection-discovery";

    /// The manifest's `[shared_lists]` and the methods `lists/overview` and `lists/read` (EXT-561, #1780, ADR-0091). Used only when both sides list it; within a major
    /// it changes only by adding. Like [`SINKS`] it has no minor of its own.
    pub const SHARED_LISTS: &str = "shared-lists";

    /// The methods `lists/write` and `lists/look` and the manifest's `[[shared_lists.write]]` (EXT-593, #1797). Used only when both sides list it; within a major it
    /// changes only by adding. Like [`SINKS`] it has no minor of its own.
    pub const SHARED_LISTS_WRITE: &str = "shared-lists-write";

    /// The manifest's `languages` and texts as keys, common words and content (EXT-577, EXT-578, #1230, ADR-0092). The forms other than plain text are sent only when
    /// both sides list it; within a major it changes only by adding. Like [`SINKS`] it has no minor of its own.
    pub const TEXTS: &str = "texts";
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
    use crate::validate::Validate;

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

    // spec: EXT-281
    #[test]
    fn ext_281_a_different_build_id_is_refused_in_a_dev_build_only() {
        let mut ours = hello(&[(1, 0)], &[]);
        let mut theirs = hello(&[(1, 0)], &[]);
        ours.build_id = Some("aaaa".into());
        theirs.build_id = Some("bbbb".into());
        let e = check_build_id(&ours, &theirs, true).unwrap_err();
        assert!(e.to_string().contains("built from other sources than Shale") && e.to_string().contains("rebuild"), "{e}");
        assert!(check_build_id(&ours, &theirs, false).is_ok(), "a release build checks no id");
        theirs.build_id = Some("aaaa".into());
        assert!(check_build_id(&ours, &theirs, true).is_ok(), "an equal id passes");
        theirs.build_id = None;
        assert!(check_build_id(&ours, &theirs, true).is_ok(), "a helper without an id (a release build) is not refused");
        assert!(check_build_id(&theirs, &ours, true).is_ok());
    }

    // spec: EXT-281
    #[test]
    fn ext_281_a_dev_hello_carries_the_build_id_and_it_is_optional_on_the_wire() {
        let h = hello(&[(1, 0)], &[]);
        assert_eq!(h.build_id.as_deref(), build_id(), "Hello::new sends this build's id");
        if cfg!(debug_assertions) {
            let id = build_id().unwrap();
            assert_eq!(id.len(), 16);
            assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
            assert!(serde_json::to_string(&h).unwrap().contains("build_id"));
        }
        let old: Hello = serde_json::from_str(r#"{"protocol":["1.0"]}"#).unwrap();
        assert_eq!(old.build_id, None);
        assert!(!serde_json::to_string(&old).unwrap().contains("build_id"));
    }

    // spec: EXT-111
    #[test]
    fn ext_111_vault_families_is_a_1_1_feature_and_the_host_lists_it() {
        assert_eq!(feature::VAULT_FAMILIES, "vault-families");
        assert_eq!(feature::V1_1.len(), 9);
        assert_eq!(feature::V1_1[8], feature::VAULT_FAMILIES);
        assert!(!is_experimental(feature::VAULT_FAMILIES));
        let ours = Hello::new(vec![ProtocolVersion::new(1, 1)], &feature::V1_1);
        let theirs = Hello::new(vec![ProtocolVersion::new(1, 1)], &[feature::VAULT_LAYOUT]);
        assert!(!negotiate(&ours, &theirs).unwrap().has(feature::VAULT_FAMILIES), "an add-on that does not list it does not use it");
        let both = Hello::new(vec![ProtocolVersion::new(1, 1)], &[feature::VAULT_LAYOUT, feature::VAULT_FAMILIES]);
        assert!(negotiate(&ours, &both).unwrap().has(feature::VAULT_FAMILIES));
    }

    // spec: EXT-094, EXT-095, EXT-101, EXT-102, EXT-103, EXT-104, EXT-105
    #[test]
    fn ext_094_the_features_of_1_1_are_plain_names_in_a_hello_and_negotiate_by_intersection() {
        assert_eq!(feature::V1_1, ["credential-stored", "vault-layout", "http-blob", "http-read", "vault-retire", "vault-state", "account-schema", "sync-confirm", "vault-families"]);
        for f in feature::V1_1 {
            assert!(!is_experimental(f), "{f}");
        }
        let ours = Hello::new(vec![ProtocolVersion::new(1, 1)], &feature::V1_1);
        ours.validate().unwrap();
        let theirs = Hello::new(vec![ProtocolVersion::new(1, 1)], &[feature::VAULT_LAYOUT, feature::HTTP_BLOB, "x-other"]);
        let n = negotiate(&ours, &theirs).unwrap();
        assert!(n.has(feature::VAULT_LAYOUT) && n.has(feature::HTTP_BLOB));
        assert!(!n.has(feature::VAULT_RETIRE) && !n.has(feature::SYNC_CONFIRM), "a feature the other side does not list is not used");
        let old = Hello::new(vec![ProtocolVersion::new(1, 0)], &[]);
        assert!(negotiate(&ours, &old).unwrap().features.is_empty(), "a 1.0 side agrees on none of them");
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
