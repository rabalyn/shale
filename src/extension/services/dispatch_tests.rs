//! EXT-055: the hook through which the host answers an extension's requests for its services.

use super::testkit::{answer, host, invoke};
use super::{Dispatch, ServiceHandler};
use serde_json::json;
use shale_source_protocol::framing::{Message, RpcError, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::methods;
use std::sync::Arc;

fn handler() -> Arc<dyn ServiceHandler> {
    Arc::new(Dispatch::new().route(methods::VAULT_PROPOSE, |p| Ok(json!({"echo": p.clone()}))).route(methods::BLOB_PUT, |_| Err(RpcError::new(INVALID_PARAMS, "no"))))
}

// spec: EXT-055
#[test]
fn ext_055_a_service_request_is_routed_by_method_and_answered() {
    let sent = vec![Message::request(7, methods::VAULT_PROPOSE, json!({"x": 1})), Message::request(8, methods::BLOB_PUT, json!({})), Message::request(9, methods::OAUTH_START, json!({}))];
    let (h, rx) = host("zammad", Some(handler()), sent);
    h.allow_account("a");
    invoke(&h);
    assert_eq!(answer(&rx).unwrap(), json!({"echo": {"x": 1}}));
    assert_eq!(answer(&rx).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(answer(&rx).unwrap_err().code, METHOD_NOT_FOUND, "a method with no route is refused");
    assert_eq!(h.dropped(), 0, "a request for a service is answered, not dropped");
}

// spec: EXT-055
#[test]
fn ext_055_without_a_handler_every_service_request_is_refused() {
    let (h, rx) = host("zammad", None, vec![Message::request(7, methods::VAULT_PROPOSE, json!({}))]);
    invoke(&h);
    assert_eq!(answer(&rx).unwrap_err().code, METHOD_NOT_FOUND);
}

// spec: EXT-005, EXT-055
#[test]
fn ext_005_a_service_request_naming_a_foreign_or_malformed_account_is_refused_before_its_route() {
    let sent = vec![Message::request(1, methods::VAULT_PROPOSE, json!({"account": "a"})), Message::request(2, methods::VAULT_PROPOSE, json!({"account": "other"})), Message::request(3, methods::VAULT_PROPOSE, json!({"account": 5}))];
    let (h, rx) = host("zammad", Some(handler()), sent);
    h.allow_account("a");
    invoke(&h);
    assert_eq!(answer(&rx).unwrap(), json!({"echo": {"account": "a"}}));
    assert_eq!(answer(&rx).unwrap_err().code, INVALID_PARAMS);
    assert_eq!(answer(&rx).unwrap_err().code, INVALID_PARAMS);
}
