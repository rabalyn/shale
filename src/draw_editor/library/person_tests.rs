use super::person::*;
use crate::shapes::Origin;

// spec: SHAPE-022
#[test]
fn shape_022_the_twenty_shapes_used_last_are_kept_newest_first_and_once() {
    let mut recent = vec![];
    for i in 0..25 {
        used(&mut recent, format!("vault|s/f/{i}"));
    }
    used(&mut recent, "vault|s/f/10".into());
    assert_eq!(recent.len(), RECENT);
    assert_eq!(recent[..2], ["vault|s/f/10".to_string(), "vault|s/f/24".to_string()]);
    assert_eq!(recent.iter().filter(|k| *k == "vault|s/f/10").count(), 1);
}

// spec: SHAPE-022
#[test]
fn shape_022_a_key_says_where_the_set_comes_from_and_only_a_known_origin_is_read() {
    assert_eq!(origin_key(&Origin::Vault), "vault");
    assert_eq!(parse_key("addon:demo|s/f/x"), Some((Origin::Addon("demo".into()), "s/f/x")));
    assert_eq!(parse_key("vault|s/f/x"), Some((Origin::Vault, "s/f/x")));
    assert_eq!(parse_key("elsewhere|s/f/x"), None);
    assert_eq!(parse_key("no-bar"), None);
}
