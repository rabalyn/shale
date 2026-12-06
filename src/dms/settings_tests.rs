//! The tests of the vault's Paperless settings (DMS-003, DMS-025, DMS-027, DMS-029) and of the test of the connection (DMS-028).

use super::*;
use crate::dms::client::{Client, Error};
use crate::dms::fake_server::{FakePaperless, Request, Response, TOKEN};
use crate::secret::Secret;
use serde_json::json;

// spec: DMS-025, DMS-003
#[test]
fn dms_025_the_settings_are_the_vaults_and_leave_the_file_while_they_are_the_default() {
    use crate::vault_state::VaultSettings;
    let mut s = VaultSettings::default();
    assert!(s.paperless.is_default() && !s.paperless.is_configured());
    assert_eq!((s.paperless.prefix.as_str(), s.paperless.pick), ("d", Pick::Link), "the default is [[d and a link");
    let text = serde_json::to_string(&s).unwrap();
    assert!(!text.contains("paperless"), "nothing of it while it is unset: {text}");
    s.paperless = PaperlessVault { url: "https://paperless.example".into(), aliases: vec!["https://paperless.lan".into()], prefix: "x".into(), pick: Pick::Download };
    let text = serde_json::to_string(&s).unwrap();
    assert!(text.contains("\"paperless\"") && text.contains("\"download\"") && !text.to_lowercase().contains("token"), "{text}");
    let back: VaultSettings = serde_json::from_str(&text).unwrap();
    assert_eq!(back.paperless, s.paperless, "one server per vault, read back");
    // a file with a half-written section still reads: the missing parts are the defaults
    let part: VaultSettings = serde_json::from_str(r#"{"paperless": {"url": "https://p.example", "prefix": ""}}"#).unwrap();
    assert_eq!((part.paperless.pick, part.paperless.prefix_or_default()), (Pick::Link, "d"));
}

// spec: DMS-027
#[test]
fn dms_027_the_address_is_checked_in_words_and_cleaned() {
    assert_eq!(clean_address(" https://paperless.example/ "), Ok("https://paperless.example".into()));
    assert_eq!(clean_address("https://paperless.example/api/"), Ok("https://paperless.example".into()), "an /api suffix goes");
    assert_eq!(clean_address("https://example.org/paperless/api"), Ok("https://example.org/paperless".into()), "a path stays");
    assert_eq!(clean_address("http://127.0.0.1:8000"), Ok("http://127.0.0.1:8000".into()), "http for this computer");
    for (bad, word) in [
        ("", "Type the address"),
        ("http://paperless.example", "https"),
        ("https://user:secret@paperless.example", "user name"),
        ("https://paperless.example/?a=b", "query"),
        ("https://paperless.example/#top", "fragment"),
        ("https://paper less.example", "blanks"),
    ] {
        let e = clean_address(bad).expect_err(bad);
        assert!(e.contains(word), "{bad}: {e}");
    }
    assert!(clean_address("ftp://paperless.example").is_err() && clean_address("paperless.example").is_err(), "no other scheme, no bare name");
    let e = clean_address("https://user:secret@paperless.example").unwrap_err();
    assert!(!e.contains("secret"), "the password is never repeated: {e}");
    // aliases: one per line or after commas, cleaned like the address, the address itself and repeats dropped
    assert_eq!(clean_aliases("https://a.example/\nhttps://b.example, https://a.example\nhttps://p.example", "https://p.example"), Ok(vec!["https://a.example".to_string(), "https://b.example".to_string()]));
    let e = clean_aliases("https://a.example\nhttp://plain.example", "https://p.example").unwrap_err();
    assert!(e.starts_with("http://plain.example: "), "the bad line is named: {e}");
    assert!(clean_aliases(&(0..9).map(|i| format!("https://a{i}.example")).collect::<Vec<_>>().join("\n"), "https://p.example").is_err(), "too many");
}

// spec: DMS-029
#[test]
fn dms_029_the_prefix_is_one_to_three_letters_or_digits_and_not_one_that_is_taken() {
    assert_eq!(clean_prefix(" D "), Ok("d".into()));
    assert_eq!(clean_prefix("doc"), Ok("doc".into()));
    assert_eq!(clean_prefix("7"), Ok("7".into()));
    for bad in ["", "  ", "docs", "d!", "ä", "d x", "#", "!"] {
        assert!(clean_prefix(bad).is_err(), "{bad:?}");
    }
    let e = clean_prefix("p").unwrap_err();
    assert!(e.contains("[[p") && e.contains("another completion"), "{e}");
}

// spec: DMS-028
#[test]
fn dms_028_test_connection_says_the_api_version_the_user_and_the_documents_the_token_may_read() {
    let fake = FakePaperless::start(|r: &Request| {
        if r.header("authorization") != Some(&format!("Token {TOKEN}")) {
            return Response::json(401, &json!({"detail": "Invalid token."}));
        }
        match r.path() {
            "/api/documents/" => Response::json(200, &json!({"count": 14, "results": [{"id": 1}]})),
            "/api/ui_settings/" => Response::json(200, &json!({"user": {"id": 2, "username": "ad\nmin"}})),
            _ => Response::json(404, &json!({})),
        }
    });
    let client = |token: &str| Client::new(&fake.address(), Secret::new(token)).unwrap().with_pause(|_| {});
    let found = client(TOKEN).check().unwrap();
    assert_eq!(found, Checked { user: "ad min".into(), documents: 14 });
    assert_eq!(found.lines(), ["Paperless-ngx answers API version 10.", "Signed in as ad min.", "The token may read documents (14 found)."]);
    // a refused token is said in words
    assert_eq!(client("wrong").check(), Err(Error::Unauthorized));
    // a server that does not say who the user is still passes
    let quiet = FakePaperless::start(|r: &Request| if r.path() == "/api/documents/" { Response::json(200, &json!({"count": 0, "results": []})) } else { Response::json(403, &json!({})) });
    let c = Client::new(&quiet.address(), Secret::new("t")).unwrap().with_pause(|_| {});
    let found = c.check().unwrap();
    assert_eq!(found.lines(), ["Paperless-ngx answers API version 10.", "The token may read documents (0 found)."]);
    // an older server: 406 in words
    let old = FakePaperless::start(|_| Response::json(406, &json!({})));
    let c = Client::new(&old.address(), Secret::new("t")).unwrap().with_pause(|_| {});
    assert_eq!(c.check(), Err(Error::Unsupported));
}
