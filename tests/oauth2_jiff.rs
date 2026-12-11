//! The vendored `oauth2` (vendor/oauth2-5.0.0) reads and computes its times with `jiff` instead of `chrono` (BUILD-061, #853,
//! RUSTSEC-2026-0543). `matrix-sdk` is its only user in Shale and touches no time type, so these tests use the crate the way the
//! patch changed it: the time-out of the device code flow and the timestamps of a token introspection answer. What does not
//! fit the types is an error with a sentence, never a panic.

use std::time::Duration;

use oauth2::basic::{BasicClient, BasicTokenType};
use oauth2::{ClientId, EmptyExtraTokenFields, HttpRequest, HttpResponse, RequestTokenError, StandardDeviceAuthorizationResponse, StandardTokenIntrospectionResponse, TokenIntrospectionResponse, TokenUrl};

type Introspection = StandardTokenIntrospectionResponse<EmptyExtraTokenFields, BasicTokenType>;

fn device_answer() -> StandardDeviceAuthorizationResponse {
    serde_json::from_str(r#"{"device_code":"12345","verification_uri":"https://verify/here","user_code":"abcde","expires_in":2,"interval":1}"#).expect("a device authorization answer")
}

/// The message of the error that the device code flow gives for a time-out, with the HTTP client and the sleep never used.
fn timeout_error(timeout: Duration) -> String {
    let client = BasicClient::new(ClientId::new("client".to_string())).set_token_uri(TokenUrl::new("https://example.com/token".to_string()).expect("a URL"));
    let details = device_answer();
    let never = |_: HttpRequest| -> Result<HttpResponse, std::io::Error> { panic!("the time-out is refused before the first request") };
    let err = client.exchange_device_access_token(&details).request(&never, |_| panic!("no sleep before the first request"), Some(timeout)).expect_err("a time-out that does not fit is an error");
    match err {
        RequestTokenError::Other(message) => message,
        other => panic!("expected the error Other, got {other:?}"),
    }
}

#[test]
fn build_061_a_device_code_timeout_longer_than_a_signed_duration_is_an_error_not_a_panic() {
    let message = timeout_error(Duration::MAX);
    assert!(message.contains("failed to convert"), "{message}");
}

#[test]
fn build_061_a_device_code_timeout_that_runs_past_the_last_timestamp_is_an_error_not_a_panic() {
    // fits a signed duration (about 292 billion years) but not a timestamp (year 9999)
    let message = timeout_error(Duration::from_secs(i64::MAX as u64));
    assert!(message.contains("failed to calculate timeout"), "{message}");
}

#[test]
fn build_061_the_times_of_an_introspection_answer_are_read_and_written_as_seconds() {
    let answer: Introspection = serde_json::from_str(r#"{"active":true,"exp":1604073517,"iat":1604073217,"nbf":1604073317,"sub":"demo"}"#).expect("an introspection answer");
    assert_eq!(answer.exp().map(|t| t.as_second()), Some(1604073517));
    assert_eq!(answer.iat().map(|t| t.as_second()), Some(1604073217));
    assert_eq!(answer.nbf().map(|t| t.as_second()), Some(1604073317));

    let written = serde_json::to_value(&answer).expect("serialised");
    assert_eq!(written["exp"], 1604073517);
    assert_eq!(written["iat"], 1604073217);
    assert_eq!(written["nbf"], 1604073317);

    let bare: Introspection = serde_json::from_str(r#"{"active":false}"#).expect("a minimal answer");
    assert!(bare.exp().is_none() && bare.iat().is_none() && bare.nbf().is_none());
    assert!(serde_json::to_value(&bare).expect("serialised").get("exp").is_none());
}

#[test]
fn build_061_a_timestamp_far_outside_the_range_in_an_introspection_answer_is_an_error() {
    for (field, value) in [
        ("exp", "253402300800"),                            // 10000-01-01, past the last timestamp
        ("iat", "-377705116801"),                           // before the first timestamp
        ("nbf", "9223372036854775807"),                     // i64::MAX
        ("exp", "-9223372036854775808"),                    // i64::MIN
        ("exp", "18446744073709551615"),                    // u64::MAX
        ("exp", "340282366920938463463374607431768211455"), // u128::MAX
        ("exp", "1.5"),                                     // not an integer
        ("exp", "\"1604073517\""),                          // a string
    ] {
        let text = format!(r#"{{"active":true,"{field}":{value}}}"#);
        assert!(serde_json::from_str::<Introspection>(&text).is_err(), "{text} is refused");
    }
}
