use super::*;

// spec: NBX-007
#[test]
fn nbx_007_a_line_loses_control_and_invisible_characters_and_is_cut() {
    assert_eq!(line(" a\u{0007}b \r\n\t c\u{202E}d\u{200B} ", 100), "ab c d");
    assert_eq!(line(&"ä".repeat(500), 200), "ä".repeat(200));
    assert_eq!(line("ab cd", 3), "ab");
}

// spec: NBX-007
#[test]
fn nbx_007_a_text_keeps_its_line_breaks_and_nothing_else() {
    assert_eq!(block("\n one\r\ntwo\u{001B}[1m\u{2066} ", 100), "one\ntwo[1m");
    assert_eq!(block(&"x\n".repeat(600), 500).chars().count(), 499);
}

// spec: NBX-006
#[test]
fn nbx_006_only_a_plain_web_address_and_a_checked_time_pass() {
    assert!(is_address("https://netbox.example/dcim/devices/1/"));
    for bad in ["", "javascript:alert(1)", "https://netbox.example/a b", "https://netbox.example/\u{202E}", "file:///etc/passwd"] {
        assert!(!is_address(bad), "{bad:?}");
    }
    assert_eq!(time("2026-12-14T10:00:00Z"), "2026-12-14T10:00:00Z");
    assert_eq!(time("yesterday\u{0007}"), "");
}
