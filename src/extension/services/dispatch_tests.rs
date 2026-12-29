//! EXT-055: the hook through which the host answers an extension's requests for its services.

use super::testkit::{answer, host, host_featured, invoke};
use super::{Dispatch, ServiceHandler};
use serde_json::json;
use shale_source_protocol::framing::{Message, RpcError, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::{feature, methods};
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

/// The routes of the 1.1 services as the app registers them: the methods of a feature need it, and `layout` of
/// `vault/propose` needs `vault-layout`.
fn featured() -> Arc<dyn ServiceHandler> {
    Arc::new(
        Dispatch::new()
            .route(methods::VAULT_PROPOSE, |p| Ok(json!({"propose": p.get("layout").is_some_and(|v| !v.is_null())})))
            .gate_param(methods::VAULT_PROPOSE, "layout", feature::VAULT_LAYOUT)
            .route_feature(methods::VAULT_LIST, feature::VAULT_RETIRE, |_| Ok(json!({"notes": []})))
            .route_feature(methods::VAULT_RETIRE, feature::VAULT_RETIRE, |_| Ok(json!({"found": false})))
            .route_feature(methods::VAULT_STATE, feature::VAULT_STATE, |_| Ok(json!({}))),
    )
}

fn feature_requests() -> Vec<Message> {
    vec![
        Message::request(1, methods::VAULT_PROPOSE, json!({"account": "a", "layout": {"keys": []}})),
        Message::request(2, methods::VAULT_PROPOSE, json!({"account": "a", "title": "t"})),
        Message::request(3, methods::VAULT_LIST, json!({"account": "a"})),
        Message::request(4, methods::VAULT_RETIRE, json!({"account": "a"})),
        Message::request(5, methods::VAULT_STATE, json!({"op": "get", "key": "k"})),
        Message::request(6, methods::VAULT_PROPOSE, json!({"account": "a", "layout": null})),
    ]
}

// spec: EXT-055, EXT-094, EXT-102, EXT-103
#[test]
fn ext_094_a_method_or_parameter_of_a_feature_is_answered_only_when_both_sides_negotiated_it() {
    // both sides list vault-layout and vault-retire, not vault-state
    let (h, rx) = host_featured("zammad", Some(featured()), feature_requests(), json!("done"), &[feature::VAULT_LAYOUT, feature::VAULT_RETIRE]);
    h.allow_account("a");
    invoke(&h);
    assert_eq!(answer(&rx).unwrap(), json!({"propose": true}), "layout, negotiated");
    assert_eq!(answer(&rx).unwrap(), json!({"propose": false}));
    assert_eq!(answer(&rx).unwrap(), json!({"notes": []}));
    assert_eq!(answer(&rx).unwrap(), json!({"found": false}));
    let refused = answer(&rx).unwrap_err();
    assert!(refused.code == METHOD_NOT_FOUND && refused.message.contains("vault-state"), "{refused:?}");
    assert_eq!(answer(&rx).unwrap(), json!({"propose": false}), "a null layout is no layout");
    drop(h);
    // a host that negotiated none of them: the plain propose still works, the rest is "does not offer"
    let (h, rx) = host_featured("zammad", Some(featured()), feature_requests(), json!("done"), &[]);
    h.allow_account("a");
    invoke(&h);
    assert_eq!(answer(&rx).unwrap_err().code, METHOD_NOT_FOUND, "layout without the feature");
    assert_eq!(answer(&rx).unwrap(), json!({"propose": false}));
    for _ in 0..3 {
        let e = answer(&rx).unwrap_err();
        assert!(e.code == METHOD_NOT_FOUND && e.message.contains("does not offer"), "{e:?}");
    }
    assert_eq!(answer(&rx).unwrap(), json!({"propose": false}));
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

// spec: EXT-410
#[test]
fn ext_410_the_gate_of_a_dispatch_is_asked_first_for_every_request_and_its_error_is_the_answer() {
    use shale_source_protocol::framing::{Id, Request, INTERNAL_ERROR};
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicBool, Ordering};
    let open = Arc::new(AtomicBool::new(true));
    let gate = Arc::clone(&open);
    let dispatch = Dispatch::new().only_when(move |_| if gate.load(Ordering::SeqCst) { Ok(()) } else { Err(RpcError::new(INTERNAL_ERROR, "closed")) }).route(methods::VAULT_PROPOSE, |p| Ok(json!({"echo": p.clone()})));
    let accounts = HashSet::from(["a".to_string()]);
    let ask = |method: &str, params: serde_json::Value| dispatch.handle(&Request { id: Id::Number(1), method: method.to_string(), params }, &accounts, &[]);
    assert_eq!(ask(methods::VAULT_PROPOSE, json!({"account": "a"})).unwrap(), json!({"echo": {"account": "a"}}));
    open.store(false, Ordering::SeqCst);
    // not the account's error, not the route's, not "does not offer": the gate's, for a routed method and for one with no route
    for (method, params) in [(methods::VAULT_PROPOSE, json!({"account": "a"})), (methods::VAULT_PROPOSE, json!({"account": "other"})), (methods::VAULT_STATE, json!({}))] {
        let e = ask(method, params).unwrap_err();
        assert_eq!((e.code, e.message.as_str()), (INTERNAL_ERROR, "closed"));
    }
}
