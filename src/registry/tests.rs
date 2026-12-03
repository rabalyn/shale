use super::*;

// spec: EXT-043
#[test]
fn a_key_is_an_addon_id_and_a_name() {
    let k = Key::parse("mail-extra/inbox_2").unwrap();
    assert_eq!((k.addon(), k.name(), k.as_str()), ("mail-extra", "inbox_2", "mail-extra/inbox_2"));
    assert_eq!(k.to_string(), "mail-extra/inbox_2");
    assert_eq!(format!("{k:?}"), "Key(mail-extra/inbox_2)");
    assert_eq!(Key::new("mail-extra", "inbox_2").unwrap(), k);
    assert_eq!("shale/notes".parse::<Key>().unwrap(), Key::core("notes").unwrap());
    assert!(Key::core("notes").unwrap().is_core() && !k.is_core());
}

// spec: EXT-043
#[test]
fn a_key_with_a_bad_part_is_refused() {
    for bad in ["", "notes", "/notes", "shale/", "shale/a/b", "Shale/notes", "shale/No", "shale/a b", "shale/a:b", "-x/y", "x/_y", "shale/näme", "a/b\n"] {
        assert!(Key::parse(bad).is_err(), "{bad:?}");
    }
    let long = "x".repeat(MAX_PART + 1);
    assert!(matches!(Key::new(&long, "a"), Err(Error::BadPart { part: "addon id", .. })));
    assert!(matches!(Key::new("a", &long), Err(Error::BadPart { part: "name", .. })));
    assert!(Key::new(&"x".repeat(MAX_PART), "a").is_ok());
    assert!(Key::parse("noslash").unwrap_err().to_string().contains("<addon-id>/<name>"));
}

// spec: EXT-043
#[test]
fn a_registry_keeps_the_order_and_refuses_a_key_twice() {
    let mut r = Registry::new();
    assert_eq!(r.register(Key::core("b").unwrap(), 1), Ok(0));
    assert_eq!(r.register(Key::core("a").unwrap(), 2), Ok(1));
    let again = r.register(Key::core("b").unwrap(), 3);
    assert_eq!(again, Err(Error::Duplicate(Key::core("b").unwrap())));
    assert!(again.unwrap_err().to_string().contains("shale/b"));
    assert_eq!(r.len(), 2);
    assert_eq!(r.iter().map(|(k, v)| (k.as_str(), *v)).collect::<Vec<_>>(), [("shale/b", 1), ("shale/a", 2)], "registration order, the first value kept");
    assert_eq!(r.position(&Key::core("zz").unwrap()), None);
    assert_eq!(r.position(&Key::core("a").unwrap()), Some(1));
    assert_eq!(r.at(0).map(|(k, _)| k.as_str()), Some("shale/b"));
    assert!(r.at(2).is_none());
    assert!(r.contains(&Key::core("a").unwrap()) && !r.contains(&Key::new("x", "a").unwrap()));
    assert_eq!(Error::Refused("no".into()).to_string(), "no");
}

// spec: EXT-050
#[test]
fn ext_050_a_registry_grows_without_a_limit_and_finds_each_entry_by_key() {
    let mut r = Registry::new();
    for i in 0..1000 {
        assert_eq!(r.register(Key::new("x", &format!("n{i}")).unwrap(), i), Ok(i));
    }
    assert_eq!(r.len(), 1000);
    assert_eq!(r.position(&Key::new("x", "n999").unwrap()), Some(999));
    assert_eq!(r.position(&Key::new("x", "n0").unwrap()), Some(0));
    assert_eq!(r.at(500).map(|(k, v)| (k.as_str(), *v)), Some(("x/n500", 500)));
    assert_eq!(r.register(Key::new("x", "n7").unwrap(), 0), Err(Error::Duplicate(Key::new("x", "n7").unwrap())), "a refused key leaves the lookup as it was");
    assert_eq!(r.position(&Key::new("x", "n7").unwrap()), Some(7));
}

// spec: EXT-050
#[test]
fn ext_050_a_key_is_stored_as_its_text_and_a_bad_text_is_refused_when_read() {
    let k = Key::new("mail-extra", "inbox").unwrap();
    assert_eq!(serde_json::to_string(&k).unwrap(), "\"mail-extra/inbox\"");
    assert_eq!(serde_json::from_str::<Key>("\"mail-extra/inbox\"").unwrap(), k);
    for bad in ["\"inbox\"", "\"A/b\"", "\"a/\"", "7"] {
        assert!(serde_json::from_str::<Key>(bad).is_err(), "{bad}");
    }
}
