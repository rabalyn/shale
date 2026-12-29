use super::*;
use crate::fake_server::{filled, record, FakeNetbox, ACCOUNT, URL};
use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
use shale_addon_sdk::retry::RetryPolicy;
use shale_source_protocol::{Manifest, LINK_FILE};

fn call(service: &NetboxService, net: &FakeNetbox, method: &str, params: Value) -> Result<Value, RpcError> {
    match service.dispatch(net, method, params) {
        Handled::Answer(answer) => answer,
        _ => panic!("{method} got no answer"),
    }
}

fn invoke(service: &NetboxService, net: &FakeNetbox, action: &str, url: Option<&str>) -> Result<Value, RpcError> {
    let record = url.map(|u| record(u, json!({})));
    let params = InvokeParams { account: ACCOUNT.into(), action: action.into(), items: Vec::new(), params: Value::Null, record };
    call(service, net, methods::INVOKE, serde_json::to_value(params).unwrap())
}

fn search(service: &NetboxService, net: &FakeNetbox) -> Result<Value, RpcError> {
    call(service, net, LINK_SEARCH, json!({"account": ACCOUNT, "query": "core", "limit": 20}))
}

fn card(service: &NetboxService, net: &FakeNetbox) -> Result<Value, RpcError> {
    call(service, net, LINK_CARD, json!({"account": ACCOUNT, "url": format!("{URL}/dcim/devices/1/")}))
}

// spec: NBX-002
#[test]
fn nbx_002_a_link_request_without_the_record_of_its_account_is_refused_in_words() {
    let (service, net) = (NetboxService::default(), filled(URL));
    for refused in [search(&service, &net), card(&service, &net)] {
        assert_eq!(refused.unwrap_err().message, "The NetBox add-on was not told of this account.");
    }
    assert!(net.urls().is_empty());
}

// spec: NBX-002
#[test]
fn nbx_002_taking_the_record_sends_nothing_and_the_same_one_is_kept_as_it_is() {
    let (service, net) = (NetboxService::default(), filled(URL));
    assert_eq!(invoke(&service, &net, "account", Some(URL)).unwrap(), json!({}));
    let first = service.account(ACCOUNT).unwrap();
    for _ in 0..3 {
        assert_eq!(invoke(&service, &net, "account", Some(URL)).unwrap(), json!({}));
    }
    assert!(Arc::ptr_eq(&first, &service.account(ACCOUNT).unwrap()), "an unchanged record is not read again");
    assert!(net.urls().is_empty());
    invoke(&service, &net, "account", Some("https://other.example")).unwrap();
    assert!(!Arc::ptr_eq(&first, &service.account(ACCOUNT).unwrap()));
    assert!(invoke(&service, &net, "account", Some("nonsense")).is_err());
    assert!(service.account(ACCOUNT).is_err(), "a record that cannot be used leaves no account");
}

// spec: NBX-002
#[test]
fn nbx_002_after_the_record_a_search_and_a_card_work_until_the_account_is_removed() {
    let (service, net) = (NetboxService::default(), filled(URL));
    invoke(&service, &net, "account", Some(URL)).unwrap();
    assert!(!search(&service, &net).unwrap()["hits"].as_array().unwrap().is_empty());
    assert_eq!(card(&service, &net).unwrap()["card"]["title"], "core-sw1");
    assert_eq!(invoke(&service, &net, methods::ACCOUNT_REMOVED, None).unwrap(), json!({}));
    assert!(search(&service, &net).is_err() && card(&service, &net).is_err());
}

// spec: NBX-009
#[test]
fn nbx_009_check_reads_the_values_of_the_form_and_keeps_no_account() {
    let (service, net) = (NetboxService::default(), filled(URL));
    let answer = invoke(&service, &net, "check", Some(URL)).unwrap();
    assert!(answer["summary"].as_str().unwrap().starts_with("NetBox 4.5.2."), "{answer}");
    assert!(service.account(ACCOUNT).is_err());
}

// spec: NBX-001
#[test]
fn nbx_001_other_requests_are_refused_or_not_the_add_ons() {
    let (service, net) = (NetboxService::default(), filled(URL));
    assert!(invoke(&service, &net, "delete", Some(URL)).is_err());
    assert!(invoke(&service, &net, "account", None).is_err());
    assert!(matches!(service.dispatch(&net, LINK_FILE, json!({})), Handled::Unknown));
    invoke(&service, &net, "account", Some(URL)).unwrap();
    assert!(call(&service, &net, LINK_SEARCH, json!({"account": ACCOUNT, "query": "core", "limit": 0})).is_err());
    assert!(net.urls().is_empty());
}

// spec: EXT-252, NBX-001
#[test]
fn ext_252_the_netbox_helper_conforms_to_the_protocol() {
    let mut manifest: Manifest = toml::from_str(crate::MANIFEST).expect("manifest.toml is a manifest");
    // the shipped file names no target: the build adds it for each platform
    manifest.targets.push("x86_64-unknown-linux-gnu".into());
    let subject = Subject { id: crate::ID.into(), start: Box::new(|| Helper::in_process(serve)), manifest, retry: RetryPolicy::DEFAULT };
    assert_conforms(&subject);
}

// spec: NBX-020
#[test]
fn nbx_020_what_is_learned_of_the_custom_fields_is_forgotten_by_a_check_and_with_the_record() {
    let (service, mut net) = (NetboxService::default(), filled(URL));
    net.define("wing", "text", "loose", &["dcim.location"]);
    let send = |action: &str, url: &str| {
        let record = crate::fake_server::record(url, json!({"custom_fields": [{"name": "wing"}]}));
        let params = InvokeParams { account: ACCOUNT.into(), action: action.into(), items: Vec::new(), params: Value::Null, record: Some(record) };
        call(&service, &net, methods::INVOKE, serde_json::to_value(params).unwrap()).unwrap()
    };
    let definitions = || net.urls().iter().filter(|u| u.contains("extras/custom-fields/?name=")).count();
    send("account", URL);
    search(&service, &net).unwrap();
    send("account", URL);
    search(&service, &net).unwrap();
    assert_eq!(definitions(), 1, "an unchanged record keeps what was learned");
    send("check", URL);
    search(&service, &net).unwrap();
    assert_eq!(definitions(), 2);
}
