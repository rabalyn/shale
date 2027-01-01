use super::*;

// spec: KOW-013
#[test]
fn kow_013_the_api_is_below_the_address_and_its_path() {
    let base = Base::parse("https://Lists.Example:443/kitchen/?x=1").unwrap();
    assert_eq!(base.api("household"), "https://lists.example/kitchen/api/household");
    assert_eq!(Base::parse("http://127.0.0.1:8080").unwrap().api("user"), "http://127.0.0.1:8080/api/user");
}

// spec: KOW-013
#[test]
fn kow_013_an_address_that_cannot_be_used_is_refused() {
    for url in ["", "lists.example", "http://lists.example", "ftp://lists.example", "https://anna@lists.example", "https://lists.example/a/../b", "https://lists.example/%2e%2e", "https://lists.example:99999"] {
        assert!(Base::parse(url).is_none(), "{url}");
    }
}
