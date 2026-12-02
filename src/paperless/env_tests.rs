//! Tests against a real Paperless-ngx 3.x with its fictional seed (`tests/paperless-env/`, DMS-006 to DMS-009, DEV-005, DEV-011).
//! They are ignored unless asked for, because they need the containers:
//!
//! ```text
//! tests/paperless-env/paperless-env.sh up
//! cargo test -- --ignored paperless::env_tests --test-threads=1
//! ```
//!
//! This file holds the smoke test of the stack (phase 1, #966): the API answers version 10 and the seed is there. The tests of the
//! client (phase 2, #967) come next to it. The credentials are the test values of the stack (`compose.yaml`); the tests never read
//! or write Shale's settings or keyring (DEV-047) and never talk to another server than `127.0.0.1`.

use crate::calendar::dav;
use crate::secret::Secret;
use serde_json::Value;

const PORT: u16 = 18100;
const HELP: &str = "Start the environment first: tests/paperless-env/paperless-env.sh up";

fn server() -> String {
    format!("http://127.0.0.1:{PORT}")
}

/// One GET of the API as the admin of the stack with the given `Accept` header; the answer's status and JSON (null when it is none).
fn get_accepting(path: &str, accept: &str) -> (u16, Value) {
    let acct = dav::Account { url: server(), username: "admin".into(), password: Secret::new("shale-test-pw") };
    let r = dav::request_bytes("GET", &format!("{}{path}", server()), &[&format!("Accept: {accept}")], "", &acct, 5_000_000).unwrap_or_else(|e| panic!("Paperless does not answer: {e}. {HELP}"));
    (r.status, serde_json::from_slice(&r.body).unwrap_or(Value::Null))
}

/// One GET of the API with `Accept: application/json; version=10`.
fn api_get(path: &str) -> (u16, Value) {
    get_accepting(path, "application/json; version=10")
}

fn count(path: &str) -> u64 {
    let (status, json) = api_get(path);
    assert_eq!(status, 200, "{path}: {json}");
    json["count"].as_u64().unwrap_or_else(|| panic!("{path} has no count: {json}"))
}

// spec: DMS-006, DMS-007
#[test]
#[ignore = "needs tests/paperless-env/paperless-env.sh up"]
fn dms_006_the_stack_answers_api_version_10_and_holds_the_seed() {
    // the machine-wide lock of the podman stacks (DEV-034)
    crate::env_lock::hold();
    // the server speaks API version 10 and refuses one it does not know (the 406 of DMS-013)
    let (status, json) = api_get("/api/documents/?page_size=1");
    assert_eq!(status, 200, "{json}");
    assert_eq!(get_accepting("/api/documents/?page_size=1", "application/json; version=99").0, 406);
    // the seed of DMS-007: counts, a title with accents and the duplicate pair
    assert_eq!(count("/api/documents/?page_size=1"), 14, "documents");
    assert_eq!(count("/api/correspondents/?page_size=1"), 4, "correspondents");
    assert_eq!(count("/api/document_types/?page_size=1"), 5, "document types");
    assert_eq!(count("/api/tags/?page_size=1"), 5, "tags");
    let (_, found) = api_get("/api/documents/?title__icontains=Caf%C3%A9&fields=id,title");
    assert_eq!(found["results"][0]["title"], "Café Zürich – Quittung");
    // document 14 is document 1 again: the server lists it as its duplicate (on the document itself, not in the list)
    let (_, last) = api_get("/api/documents/?archive_serial_number=14&fields=id");
    let id = last["results"][0]["id"].as_u64().expect("document 14");
    let (_, detail) = api_get(&format!("/api/documents/{id}/"));
    let duplicates = detail["duplicate_documents"].as_array().expect("a list of duplicates");
    assert_eq!(duplicates.len(), 1, "{detail}");
    assert_eq!(duplicates[0]["title"], "Rechnung Müller & Söhne März 2024");
}
