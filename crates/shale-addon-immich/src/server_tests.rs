use super::*;
use crate::fake_server::{filled, id, record, FakeImmich, Fault, ACCOUNT, URL};
use shale_addon_sdk::conformance::{assert_conforms, Helper, Subject};
use shale_addon_sdk::retry::RetryPolicy;
use shale_source_protocol::Manifest;
use shale_source_protocol::LINK_FILE_FORBIDDEN;

fn call(service: &ImmichService, net: &FakeImmich, method: &str, params: Value) -> Result<Value, RpcError> {
    match service.dispatch(net, method, params) {
        Handled::Answer(answer) => answer,
        _ => panic!("{method} got no answer"),
    }
}

fn invoke(service: &ImmichService, net: &FakeImmich, action: &str, url: Option<&str>) -> Result<Value, RpcError> {
    let record = url.map(|u| record(u, json!({})));
    let params = InvokeParams { account: ACCOUNT.into(), action: action.into(), items: Vec::new(), params: Value::Null, record };
    call(service, net, methods::INVOKE, serde_json::to_value(params).unwrap())
}

fn search(service: &ImmichService, net: &FakeImmich) -> Result<Value, RpcError> {
    call(service, net, LINK_SEARCH, json!({"account": ACCOUNT, "query": "beach", "limit": 20}))
}

fn card(service: &ImmichService, net: &FakeImmich) -> Result<Value, RpcError> {
    call(service, net, LINK_CARD, json!({"account": ACCOUNT, "url": format!("{URL}/photos/{}", id(1))}))
}

fn file(service: &ImmichService, net: &FakeImmich, variant: &str) -> Result<Value, RpcError> {
    call(service, net, LINK_FILE, json!({"account": ACCOUNT, "url": format!("{URL}/photos/{}", id(1)), "variant": variant}))
}

// spec: IMM-002
#[test]
fn imm_002_a_link_request_without_the_record_of_its_account_is_refused_in_words() {
    let (service, net) = (ImmichService::default(), filled(URL));
    for refused in [search(&service, &net), card(&service, &net)] {
        assert_eq!(refused.unwrap_err().message, "The Immich add-on was not told of this account.");
    }
    assert!(net.asked().is_empty());
}

// spec: IMM-002
#[test]
fn imm_002_taking_the_record_sends_nothing_and_the_same_one_is_kept_as_it_is() {
    let (service, net) = (ImmichService::default(), filled(URL));
    assert_eq!(invoke(&service, &net, "account", Some(URL)).unwrap(), json!({}));
    let first = service.account(ACCOUNT).unwrap();
    for _ in 0..3 {
        assert_eq!(invoke(&service, &net, "account", Some(URL)).unwrap(), json!({}));
    }
    assert!(Arc::ptr_eq(&first, &service.account(ACCOUNT).unwrap()), "an unchanged record is not read again");
    assert!(net.asked().is_empty());
    invoke(&service, &net, "account", Some("https://other.example")).unwrap();
    assert!(!Arc::ptr_eq(&first, &service.account(ACCOUNT).unwrap()));
    assert!(invoke(&service, &net, "account", Some("nonsense")).is_err());
    assert!(service.account(ACCOUNT).is_err(), "a record that cannot be used leaves no account");
}

// spec: IMM-002
#[test]
fn imm_002_after_the_record_a_search_and_a_card_work_until_the_account_is_removed() {
    let (service, net) = (ImmichService::default(), filled(URL));
    invoke(&service, &net, "account", Some(URL)).unwrap();
    assert!(!search(&service, &net).unwrap()["hits"].as_array().unwrap().is_empty());
    assert_eq!(card(&service, &net).unwrap()["card"]["title"], "Evening at the beach");
    assert_eq!(invoke(&service, &net, methods::ACCOUNT_REMOVED, None).unwrap(), json!({}));
    assert!(search(&service, &net).is_err() && card(&service, &net).is_err());
}

// spec: IMM-010
#[test]
fn imm_010_check_reads_the_values_of_the_form_and_keeps_no_account() {
    let (service, net) = (ImmichService::default(), filled(URL));
    let answer = invoke(&service, &net, "check", Some(URL)).unwrap();
    assert!(answer["summary"].as_str().unwrap().starts_with("Immich 2.5.1."), "{answer}");
    assert!(service.account(ACCOUNT).is_err());
}

// spec: IMM-001
#[test]
fn imm_001_other_requests_are_refused_or_not_the_add_ons() {
    let (service, net) = (ImmichService::default(), filled(URL));
    assert!(invoke(&service, &net, "delete", Some(URL)).is_err());
    assert!(invoke(&service, &net, "account", None).is_err());
    assert!(matches!(service.dispatch(&net, "link/other", json!({})), Handled::Unknown));
    invoke(&service, &net, "account", Some(URL)).unwrap();
    assert!(call(&service, &net, LINK_SEARCH, json!({"account": ACCOUNT, "query": "core", "limit": 0})).is_err());
    assert!(net.asked().is_empty());
}

// spec: IMM-008
#[test]
fn imm_008_a_key_without_the_download_permission_is_answered_with_the_code_that_lets_the_host_take_the_servers_picture() {
    let (service, mut net) = (ImmichService::default(), filled(URL));
    net.permissions = vec!["asset.read", "asset.view"];
    invoke(&service, &net, "account", Some(URL)).unwrap();
    let refused = file(&service, &net, "original").unwrap_err();
    assert_eq!((refused.code, refused.message.as_str()), (LINK_FILE_FORBIDDEN, "This key lacks the permission asset.download."));
    for variant in ["full", "preview"] {
        assert_eq!(file(&service, &net, variant).unwrap()["name"], "beach.heic", "{variant}");
    }
    // without the permission to read the asset the code is the same
    net.permissions = vec!["asset.view"];
    assert_eq!(file(&service, &net, "full").unwrap_err().code, LINK_FILE_FORBIDDEN);
    // every other failure keeps the code of an error
    net.permissions = vec!["asset.read", "asset.view", "asset.download"];
    net.faults.insert(format!("assets/{}/original", id(1)), Fault::Status(502));
    assert_eq!(file(&service, &net, "original").unwrap_err().code, INTERNAL_ERROR);
    // a variant that the protocol does not know is refused before anything is asked
    assert_eq!(file(&service, &net, "huge").unwrap_err().code, shale_source_protocol::framing::INVALID_PARAMS);
}

// spec: IMM-001
#[test]
fn imm_001_everything_is_a_get_but_the_two_searches_of_the_manifest() {
    let (service, net) = (ImmichService::default(), filled(URL));
    invoke(&service, &net, "account", Some(URL)).unwrap();
    search(&service, &net).unwrap();
    card(&service, &net).unwrap();
    for variant in ["thumb", "preview", "full", "original"] {
        assert_eq!(file(&service, &net, variant).unwrap()["name"], "beach.heic", "{variant}");
    }
    assert!(file(&service, &net, "huge").is_err());
    invoke(&service, &net, "check", Some(URL)).unwrap();
    let manifest: Manifest = toml::from_str(crate::MANIFEST).expect("manifest.toml is a manifest");
    let posts: Vec<String> = manifest.read_posts.iter().map(|p| format!("{URL}{p}")).collect();
    for request in net.log.lock().unwrap().iter() {
        assert!(request.method == "GET" || (request.method == "POST" && posts.contains(&request.url)), "{} {}", request.method, request.url);
        assert!(!request.follow && request.from_input.is_none() && request.from_output.is_none());
        assert!(request.headers.iter().all(|h| matches!(h.name.as_str(), "Accept" | "Content-Type")));
    }
}

// spec: EXT-252, IMM-001
#[test]
fn ext_252_the_immich_helper_conforms_to_the_protocol() {
    let mut manifest: Manifest = toml::from_str(crate::MANIFEST).expect("manifest.toml is a manifest");
    // the shipped file names no target: the build adds it for each platform
    manifest.targets.push("x86_64-unknown-linux-gnu".into());
    let subject = Subject { id: crate::ID.into(), start: Box::new(|| Helper::in_process(serve)), manifest, retry: RetryPolicy::DEFAULT };
    assert_conforms(&subject);
}

// spec: IMM-012
#[test]
fn imm_012_the_small_picture_is_answered_to_link_picture_and_the_feature_is_listed() {
    assert!(hello().features.iter().any(|f| f == feature::LINK_PICTURE));
    let (service, net) = (ImmichService::default(), filled(URL));
    let params = json!({"account": ACCOUNT, "url": format!("{URL}/photos/{}", id(1))});
    assert!(call(&service, &net, LINK_PICTURE, params.clone()).is_err(), "an account that was not told");
    invoke(&service, &net, "account", Some(URL)).unwrap();
    let answer = call(&service, &net, LINK_PICTURE, params).unwrap();
    assert!(!answer["data_base64"].as_str().unwrap().is_empty());
    assert_eq!(net.asked(), [format!("assets/{}/thumbnail?size=thumbnail", id(1))]);
    let mut net = filled(URL);
    net.permissions = vec!["asset.read"];
    let refused = call(&service, &net, LINK_PICTURE, json!({"account": ACCOUNT, "url": format!("{URL}/photos/{}", id(1))})).unwrap_err();
    assert_eq!(refused.code, LINK_FILE_FORBIDDEN);
}
