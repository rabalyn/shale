use super::*;

// spec: KOW-022
#[test]
fn kow_022_a_line_loses_hidden_and_control_characters_and_is_cut() {
    assert_eq!(line("  Milk\n\t\u{202E}and\u{0007}  eggs ", 200), "Milk and eggs");
    assert_eq!(line("🥛 Dairy", 200), "🥛 Dairy");
    assert_eq!(line("abcdef", 3), "abc");
    assert!(is_address("https://lists.example"));
    assert!(!is_address("https://lists .example") && !is_address(""));
}
