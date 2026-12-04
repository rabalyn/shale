//! XWIKI-047, XWIKI-048: the login kind of the settings and the cleaning of the pasted cookies.

use super::login::{cookie_line, cookie_names, LoginKind};
use crate::vault_state::XwikiSettings;

// spec: XWIKI-048
#[test]
fn xwiki_048_a_bare_line_and_a_cookie_header_line_are_the_same_cookie_line() {
    assert_eq!(cookie_line("JSESSIONID=abc123; username=ada").unwrap(), "JSESSIONID=abc123; username=ada");
    assert_eq!(cookie_line("  Cookie: JSESSIONID=abc123;username=ada;  ").unwrap(), "JSESSIONID=abc123; username=ada");
    assert_eq!(cookie_line("cookie:JSESSIONID=abc123").unwrap(), "JSESSIONID=abc123");
    assert_eq!(cookie_line("JSESSIONID=abc123\n").unwrap(), "JSESSIONID=abc123", "the line break at the end of a paste is no part of it");
    // a remember-me cookie value as XWiki writes it (percent signs, equals signs of base64)
    let line = cookie_line("JSESSIONID=ABCDEF0123456789.node1; username=ada; password=a%2Bb%3D%3D; validation=x9; rememberme=true").unwrap();
    assert_eq!(cookie_names(&line), ["JSESSIONID", "username", "password", "validation", "rememberme"]);
}

// spec: XWIKI-048
#[test]
fn xwiki_048_only_cookie_pairs_are_kept_and_a_name_that_comes_twice_keeps_its_last_value() {
    assert_eq!(cookie_line("JSESSIONID=abc; Path=/xwiki; HttpOnly; Secure; SameSite=Lax; Max-Age=3600").unwrap(), "JSESSIONID=abc", "the attributes of a Set-Cookie line are no cookies");
    assert_eq!(cookie_line("a=1; b=2; a=3").unwrap(), "a=3; b=2");
    assert_eq!(cookie_line("empty=; a=1").unwrap(), "empty=; a=1", "an empty value is a value");
}

// spec: XWIKI-048
#[test]
fn xwiki_048_line_breaks_control_characters_and_what_is_no_cookie_are_refused_without_repeating_them() {
    for bad in ["JSESSIONID=abc\nusername=ada", "JSESSIONID=abc\r\nX-Evil: 1", "a=b\u{0}c", "a=b\tc", "a=b\u{7f}"] {
        let e = cookie_line(bad).unwrap_err();
        assert!(e.contains("one line"), "{e}");
        assert!(!e.contains("abc") && !e.contains("evil"), "{e}");
    }
    for bad in ["", "   ", "Cookie:", "; ;", "Path=/; HttpOnly"] {
        assert!(cookie_line(bad).unwrap_err().contains("no cookie found"), "{bad:?}");
    }
    for bad in ["zzword", "=zzvalue", "bad zzname=1", "a=zz b", "a=\"zz\"", "a=zz,c", "a=zz\\c", "zz(me)=1", "zzä=1", "a=zzü"] {
        let e = cookie_line(bad).unwrap_err();
        assert!(e.contains("name=value"), "{bad:?}: {e}");
        assert!(!e.contains("zz"), "the error repeats what was pasted: {e}");
    }
    let long = format!("JSESSIONID={}", "x".repeat(4000));
    assert!(cookie_line(&long).unwrap_err().contains("too long"));
}

// spec: XWIKI-047
#[test]
fn xwiki_047_the_login_kind_is_basic_unless_the_settings_say_cookie_and_holds_no_secret() {
    let none: XwikiSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(none.login, LoginKind::Basic, "a vault from before the cookie login keeps its Basic login");
    let cookie: XwikiSettings = serde_json::from_str("{\"login\": \"cookie\", \"url\": \"https://wiki.example.org\"}").unwrap();
    assert_eq!(cookie.login, LoginKind::Cookie);
    assert!(serde_json::from_str::<XwikiSettings>("{\"login\": \"token\"}").is_err(), "no other kind of login is known");
    let saved = serde_json::to_string(&cookie).unwrap();
    assert!(saved.contains("\"login\":\"cookie\"") && !saved.to_ascii_lowercase().contains("jsessionid"), "{saved}");
    assert!(XwikiSettings::default().is_default(), "the default login makes no setting");
}
