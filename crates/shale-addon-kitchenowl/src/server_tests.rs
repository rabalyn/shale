use super::*;
use crate::fake_server::{record, FakeKitchenOwl, ACCOUNT, URL};
use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
use shale_addon_sdk::retry::RetryPolicy;
use shale_source_protocol::{with_manifest_texts, Manifest};

fn call(service: &KitchenOwlService, net: &FakeKitchenOwl, method: &str, params: Value) -> Result<Value, RpcError> {
    match service.dispatch(net, method, params) {
        Handled::Answer(answer) => answer,
        _ => panic!("{method} got no answer"),
    }
}

fn invoke(service: &KitchenOwlService, net: &FakeKitchenOwl, action: &str, url: Option<&str>) -> Result<Value, RpcError> {
    let params = InvokeParams { account: ACCOUNT.into(), action: action.into(), items: Vec::new(), params: Value::Null, record: url.map(record) };
    call(service, net, methods::INVOKE, serde_json::to_value(params).unwrap())
}

fn overview(service: &KitchenOwlService, net: &FakeKitchenOwl) -> Result<Value, RpcError> {
    call(service, net, LISTS_OVERVIEW, json!({"account": ACCOUNT}))
}

// spec: KOW-013
#[test]
fn kow_013_requests_for_lists_need_the_record_which_sends_nothing() {
    let (service, net) = (KitchenOwlService::default(), FakeKitchenOwl::new());
    assert!(overview(&service, &net).is_err());
    assert_eq!(invoke(&service, &net, "account", Some(URL)).unwrap(), json!({}));
    assert!(net.asked().is_empty());
    let first = service.account(ACCOUNT).unwrap();
    invoke(&service, &net, "account", Some(URL)).unwrap();
    assert!(Arc::ptr_eq(&first, &service.account(ACCOUNT).unwrap()), "an unchanged record is not read again");
    assert_eq!(overview(&service, &net).unwrap()["groups"].as_array().unwrap().len(), 2);
    let read = call(&service, &net, LISTS_READ, json!({"account": ACCOUNT, "lists": ["7.3"]})).unwrap();
    assert_eq!(read["lists"][0]["id"], "7.3");
    invoke(&service, &net, methods::ACCOUNT_REMOVED, None).unwrap();
    assert!(overview(&service, &net).is_err());
    assert!(invoke(&service, &net, "account", Some("nonsense")).is_err());
}

// spec: KOW-015
#[test]
fn kow_015_check_reads_the_values_of_the_form_and_keeps_no_account() {
    let (service, net) = (KitchenOwlService::default(), FakeKitchenOwl::new());
    let answer = invoke(&service, &net, "check", Some(URL)).unwrap();
    assert_eq!(answer["lines"][0]["key"], "check-version");
    assert!(service.account(ACCOUNT).is_err());
    assert_eq!(invoke(&service, &net, "check", Some("nonsense")).unwrap()["lines"][0]["key"], "check-address");
}

// spec: KOW-012
#[test]
fn kow_012_everything_asked_is_a_get_and_other_requests_are_not_the_add_ons() {
    let (service, net) = (KitchenOwlService::default(), FakeKitchenOwl::new());
    assert!(invoke(&service, &net, "delete", Some(URL)).is_err());
    assert!(matches!(service.dispatch(&net, "link/search", json!({})), Handled::Unknown));
    invoke(&service, &net, "account", Some(URL)).unwrap();
    overview(&service, &net).unwrap();
    call(&service, &net, LISTS_READ, json!({"account": ACCOUNT, "lists": ["7.3"]})).unwrap();
    invoke(&service, &net, "check", Some(URL)).unwrap();
    let log = net.log.lock().unwrap();
    assert!(!log.is_empty() && log.iter().all(|r| r.method == "GET" && r.body.is_none()));
}

/// The manifest as the host reads it: its keys resolved from the English file.
fn manifest() -> Manifest {
    let english = include_str!("../i18n/en.ftl");
    let value: Value = toml::from_str(crate::MANIFEST).expect("manifest.toml");
    let text = |key: &str| english.lines().find_map(|l| l.split_once('=').filter(|(k, _)| k.trim() == key).map(|(_, v)| v.trim().to_string()));
    let value = with_manifest_texts(value, &text).expect("every key of the manifest");
    serde_json::from_value(value).expect("manifest.toml is a manifest")
}

// spec: KOW-012
#[test]
fn kow_012_the_helper_conforms_to_the_protocol() {
    let mut manifest = manifest();
    // the shipped file names no target: the build adds it for each platform
    manifest.targets.push("x86_64-unknown-linux-gnu".into());
    assert_conforms(&Subject { id: crate::ID.to_string(), start: Box::new(|| Helper::in_process(serve)), manifest, retry: RetryPolicy::DEFAULT });
}
