//! The add-on's `ssp/hello` (EXT-004), built the same way by every add-on.

use crate::error::{internal, invalid};
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, NO_COMMON_VERSION};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{check_build_id, feature, negotiate, ExtensionInfo, Hello, Negotiated, ProtocolVersion};

/// Protocol 1.0 and 1.1: what an add-on of the first minors lists.
pub const V1_1: [ProtocolVersion; 2] = [ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1)];

/// Protocol 1.0, 1.1 and 1.2 (the chat additions, EXT-162).
pub const V1_2: [ProtocolVersion; 3] = [ProtocolVersion::CURRENT, ProtocolVersion::new(1, 1), ProtocolVersion::V1_2];

/// The add-on's `ssp/hello`: the versions and features it speaks and who it is. `manifest_hash` is the hex hash of the manifest the helper is built
/// with (the add-on computes it, the SDK has no crypto of its own); the host sees when it changed.
pub fn hello(id: &str, version: &str, manifest_hash: &str, protocol: &[ProtocolVersion], features: &[&str]) -> Hello {
    let mut h = Hello::new(protocol.to_vec(), features);
    h.extension = Some(ExtensionInfo { id: id.to_string(), version: version.to_string(), manifest_hash: manifest_hash.to_string() });
    h
}

/// The host's `ssp/hello`, for both request loops (EXT-281): the params are parsed and validated (sizes), the build id is checked (a development build
/// only, EXT-281), and ours is negotiated with the host's (EXT-004). Returns what was agreed and our own hello as the answer; a refusal is an error
/// (`INVALID_PARAMS`, or `NO_COMMON_VERSION` with a text) and the caller keeps what it had agreed before.
pub(crate) fn answer_host_hello(ours: Hello, params: Value) -> Result<(Negotiated, Value), RpcError> {
    let theirs: Hello = serde_json::from_value(params).map_err(invalid)?;
    theirs.validate().map_err(invalid)?;
    check_build_id(&ours, &theirs, cfg!(debug_assertions)).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))?;
    let negotiated = negotiate(&ours, &theirs).map_err(|e| RpcError::new(NO_COMMON_VERSION, e.to_string()))?;
    let answer = serde_json::to_value(ours).map_err(internal)?;
    Ok((negotiated, answer))
}

/// Every feature name this version of the protocol crate defines, for the checks of the conformance kit and for a host that offers all of them.
pub fn known_features() -> Vec<&'static str> {
    let mut all: Vec<&'static str> = feature::V1_1.to_vec();
    all.extend(feature::V1_2);
    all.extend([
        feature::SINKS,
        feature::SINK_HELD_BACK,
        feature::SINK_REVIEW,
        feature::IMPORTERS,
        feature::ENGINES,
        feature::DIAGRAMS,
        feature::ITEM_VERSIONS,
        feature::ITEM_WRITE,
        feature::COLLECTION_DISCOVERY,
        feature::SYNC_PENDING,
        feature::SHARED_LISTS,
        feature::SHARED_LISTS_WRITE,
        feature::TEXTS,
    ]);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-004
    #[test]
    fn ext_251_the_hello_says_who_the_add_on_is_and_what_it_speaks() {
        let h = hello("demo", "1.2.3", "abc", &V1_1, &[feature::SINKS]);
        assert_eq!(h.protocol, vec![ProtocolVersion::new(1, 0), ProtocolVersion::new(1, 1)]);
        assert_eq!(h.features, vec!["sinks".to_string()]);
        let e = h.extension.unwrap();
        assert_eq!((e.id.as_str(), e.version.as_str(), e.manifest_hash.as_str()), ("demo", "1.2.3", "abc"));
        assert_eq!(V1_2.last(), Some(&ProtocolVersion::V1_2));
    }

    #[test]
    fn ext_251_the_known_features_have_no_duplicates() {
        let mut all = known_features();
        let n = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), n);
    }
}
