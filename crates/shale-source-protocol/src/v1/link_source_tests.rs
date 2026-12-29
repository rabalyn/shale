use crate::v1::*;
use crate::validate::Validate;
use serde_json::json;

fn refused<T: Validate>(v: &T, field: &str) {
    let e = v.validate().unwrap_err();
    assert!(e.field.contains(field), "{e}");
}

fn hit() -> LinkHit {
    LinkHit { title: "switch-1".into(), detail: "rack A".into(), kind: "device".into(), url: "https://netbox.example.org/dcim/devices/1/".into(), file: false, picture: false }
}

fn card() -> LinkCard {
    LinkCard {
        title: "switch-1".into(),
        kind: "device".into(),
        state: "active".into(),
        fields: vec![LinkField { key: "site".into(), label: "Site".into(), text: "Home\nrack A".into() }],
        tags: vec!["core".into()],
        changed: "2026-12-22T10:00:00Z".into(),
        picture: None,
    }
}

fn source() -> LinkSourceDecl {
    LinkSourceDecl { name: "NetBox".into(), icon: "server".into(), card_paths: vec!["/dcim/devices/{id}/".into()], insert: None }
}

fn reading_manifest() -> Manifest {
    let v = json!({"id": "netbox", "version": "1", "protocol": {"min": "1.0", "max": "1.0"}, "link_assist": "n", "read_only": true, "read_posts": ["/api/search/metadata"],
        "link_source": {"name": "NetBox", "icon": "server", "card_paths": ["/dcim/devices/{id}/"]}});
    serde_json::from_value(v).unwrap()
}

// spec: EXT-430
#[test]
fn ext_430_the_link_source_feature_and_its_methods_are_new_names_beside_the_frozen_list() {
    assert_eq!(feature::LINK_SOURCE, "link-source");
    assert!(!is_experimental(feature::LINK_SOURCE));
    assert_eq!(LINK_METHODS, ["link/search", "link/card", "link/file", "link/picture"]);
    for m in LINK_METHODS {
        assert!(!methods::ALL.contains(&m));
    }
}

// spec: EXT-431
#[test]
fn ext_431_a_search_answer_is_refused_as_a_whole_over_its_limits_and_the_error_holds_no_content() {
    let ok = LinkSearchAnswer { hits: vec![hit(); MAX_LINK_HITS], ..Default::default() };
    ok.validate().unwrap();
    refused(&LinkSearchAnswer { hits: vec![hit(); MAX_LINK_HITS + 1], ..Default::default() }, "hits");
    refused(&LinkHit { title: "é".repeat(MAX_LINK_LINE + 1), ..hit() }, "title");
    refused(&LinkHit { title: String::new(), ..hit() }, "title");
    refused(&LinkHit { url: String::new(), ..hit() }, "url");
    refused(&LinkHit { url: "file:///etc/passwd".into(), ..hit() }, "url");
    let e = LinkHit { detail: "hidden-word\n".into(), ..hit() }.validate().unwrap_err();
    assert!(!e.to_string().contains("hidden-word"), "{e}");
    let params = LinkSearchParams { account: "home".into(), query: "sw".into(), limit: 8, cursor: None };
    params.validate().unwrap();
    refused(&LinkSearchParams { limit: 0, ..params.clone() }, "limit");
    refused(&LinkSearchParams { limit: MAX_LINK_HITS as u32 + 1, ..params.clone() }, "limit");
    refused(&LinkSearchParams { query: String::new(), ..params }, "query");
}

// spec: EXT-432
#[test]
fn ext_432_a_card_or_a_typed_reason_is_checked() {
    let answer = LinkCardAnswer::Card(card());
    answer.validate().unwrap();
    assert_eq!(serde_json::from_value::<LinkCardAnswer>(serde_json::to_value(&answer).unwrap()).unwrap(), answer);
    for word in ["gone", "forbidden", "refused_key", "offline", "moved"] {
        let a: LinkCardAnswer = serde_json::from_value(json!({ "reason": word })).unwrap();
        a.validate().unwrap();
        assert_eq!(serde_json::to_value(&a).unwrap(), json!({ "reason": word }));
    }
    refused(&LinkCard { fields: vec![card().fields[0].clone(); MAX_LINK_FIELDS + 1], ..card() }, "fields");
    refused(&LinkCard { tags: vec!["t".into(); MAX_LINK_TAGS + 1], ..card() }, "tags");
    refused(&LinkCard { changed: "yesterday".into(), ..card() }, "changed");
    refused(&LinkCard { picture: Some("ftp://x".into()), ..card() }, "picture");
    let field = LinkField { text: "é".repeat(MAX_LINK_FIELD_TEXT), ..card().fields[0].clone() };
    field.validate().unwrap();
    refused(&LinkField { text: "é".repeat(MAX_LINK_FIELD_TEXT + 1), ..field.clone() }, "text");
    refused(&LinkField { text: "a\u{7}".into(), ..field }, "text");
}

// spec: EXT-433
#[test]
fn ext_433_a_file_request_has_a_known_variant_and_its_name_is_a_plain_one() {
    let params = LinkFileParams { account: "home".into(), url: "https://immich.example.org/photos/1".into(), variant: LinkVariant::Thumb };
    params.validate().unwrap();
    refused(&LinkFileParams { variant: LinkVariant::Other("huge".into()), ..params }, "variant");
    let blob = BlobHandle { path: "a/b".into(), size: 1, sha256: "0".repeat(64) };
    let answer = LinkFileAnswer { blob, name: "a.jpg".into(), sha1: None, size: None };
    answer.validate().unwrap();
    for bad in ["", "..", "a/b.jpg", "a\\b.jpg"] {
        refused(&LinkFileAnswer { name: bad.into(), ..answer.clone() }, "name");
    }
}

// spec: EXT-433
#[test]
fn ext_433_what_the_server_says_about_a_file_is_a_sha1_of_40_lowercase_hex_digits_and_a_size_above_zero() {
    let blob = BlobHandle { path: "a/b".into(), size: 1, sha256: "0".repeat(64) };
    let plain = LinkFileAnswer { blob, name: "a.jpg".into(), sha1: None, size: None };
    let value = serde_json::to_value(&plain).unwrap();
    assert!(value.get("sha1").is_none() && value.get("size").is_none(), "left out when absent: {value}");
    assert_eq!(serde_json::from_value::<LinkFileAnswer>(value).unwrap(), plain);
    let said = LinkFileAnswer { sha1: Some("0123456789abcdef".repeat(3)[..40].to_string()), size: Some(1), ..plain.clone() };
    said.validate().unwrap();
    assert_eq!(serde_json::from_value::<LinkFileAnswer>(serde_json::to_value(&said).unwrap()).unwrap(), said);
    for bad in ["", &"a".repeat(39), &"a".repeat(41), &"A".repeat(40), &"g".repeat(40)] {
        refused(&LinkFileAnswer { sha1: Some(bad.into()), ..plain.clone() }, "sha1");
    }
    refused(&LinkFileAnswer { size: Some(0), ..plain }, "size");
}

// spec: EXT-434
#[test]
fn ext_434_card_paths_are_plain_absolute_paths_with_id_segments() {
    source().validate().unwrap();
    for bad in ["dcim/{id}", "/dcim/{name}/", "/dcim/x{id}/", "/dcim/../{id}/", "/dcim//{id}/", "/a?q=1", "/a#b", "/a%2fb", "/a\\b", "/"] {
        refused(&LinkSourceDecl { card_paths: vec![bad.into()], ..source() }, "card_paths");
    }
    refused(&LinkSourceDecl { card_paths: vec!["/a".into(); MAX_LINK_CARD_PATHS + 1], ..source() }, "card_paths");
    refused(&LinkSourceDecl { name: String::new(), ..source() }, "name");
    refused(&LinkSourceDecl { icon: "i".repeat(MAX_LINK_ICON + 1), ..source() }, "icon");
}

// spec: EXT-445
#[test]
fn ext_445_the_insert_of_a_source_has_a_checked_label_and_icon() {
    let insert = LinkInsertDecl { label: "Picture from Immich".into(), icon: "image".into() };
    LinkSourceDecl { insert: Some(insert.clone()), ..source() }.validate().unwrap();
    refused(&LinkSourceDecl { insert: Some(LinkInsertDecl { label: "l".repeat(MAX_LINK_NAME + 1), ..insert.clone() }), ..source() }, "insert.label");
    refused(&LinkSourceDecl { insert: Some(LinkInsertDecl { icon: String::new(), ..insert }), ..source() }, "insert.icon");
    assert!(serde_json::to_value(source()).unwrap().get("insert").is_none());
}

// spec: EXT-434, EXT-442
#[test]
fn ext_442_read_posts_goes_only_with_read_only_and_takes_exact_paths() {
    let m = reading_manifest();
    m.validate().unwrap();
    assert_eq!(serde_json::from_value::<Manifest>(serde_json::to_value(&m).unwrap()).unwrap(), m);
    refused(&Manifest { read_only: false, ..m.clone() }, "read_posts");
    refused(&Manifest { link_assist: None, ..m.clone() }, "link_assist");
    for bad in ["api", "/api?x=1", "/api/../x", "/api/{id}", "/api/%2e"] {
        refused(&Manifest { read_posts: vec![bad.into()], ..m.clone() }, "read_posts");
    }
    refused(&Manifest { capabilities: Capabilities { network: true, ..Capabilities::default() }, ..m }, "read_only");
}

// spec: EXT-433
#[test]
fn ext_433_the_full_picture_variant_has_the_wire_word_full() {
    assert_eq!(serde_json::to_value(LinkVariant::Full).unwrap(), json!("full"));
    assert_eq!(serde_json::from_value::<LinkVariant>(json!("full")).unwrap(), LinkVariant::Full);
}

// spec: EXT-457
#[test]
fn ext_457_a_picture_answer_is_refused_empty_or_over_the_limit_and_shows_only_its_length() {
    assert_eq!(feature::LINK_PICTURE, "link-picture");
    let params = LinkPictureParams { account: "home".into(), url: "https://immich.example.org/photos/1".into() };
    params.validate().unwrap();
    refused(&LinkPictureParams { account: String::new(), ..params.clone() }, "account");
    refused(&LinkPictureParams { url: "file:///etc/passwd".into(), ..params }, "url");
    let longest = MAX_LINK_PICTURE.div_ceil(3) * 4;
    LinkPictureAnswer { data_base64: "A".repeat(longest) }.validate().unwrap();
    refused(&LinkPictureAnswer { data_base64: "A".repeat(longest + 1) }, "data_base64");
    refused(&LinkPictureAnswer::default(), "data_base64");
    let e = LinkPictureAnswer { data_base64: "secretbytes".repeat(longest) }.validate().unwrap_err();
    assert!(!e.to_string().contains("secretbytes"), "{e}");
    assert_eq!(format!("{:?}", LinkPictureAnswer { data_base64: "secretbytes".into() }), "LinkPictureAnswer { len: 11 }");
    let hit = serde_json::to_value(hit()).unwrap();
    assert!(hit.get("picture").is_none(), "left out when there is none: {hit}");
}

// spec: EXT-460
#[test]
fn ext_460_a_cursor_is_bounded_plain_text_and_left_out_when_there_is_none() {
    assert_eq!(feature::LINK_MORE, "link-more");
    let params = LinkSearchParams { account: "home".into(), query: "sw".into(), limit: 20, cursor: None };
    assert!(serde_json::to_value(&params).unwrap().get("cursor").is_none());
    let answer = serde_json::to_value(LinkSearchAnswer::default()).unwrap();
    assert!(answer.get("next").is_none() && answer.get("capped").is_none(), "as before: {answer}");
    // (an add-on or a host without the feature reads and writes what it did)
    assert_eq!(serde_json::from_value::<LinkSearchAnswer>(json!({"hits": []})).unwrap(), LinkSearchAnswer::default());
    let with = |cursor: &str| LinkSearchParams { cursor: Some(cursor.into()), ..params.clone() };
    let next = |cursor: &str| LinkSearchAnswer { next: Some(cursor.into()), ..Default::default() };
    with("").validate().unwrap();
    let longest = "a".repeat(MAX_LINK_CURSOR);
    for good in ["n:2.3;c:1.0", "0.5,1-_=", longest.as_str()] {
        with(good).validate().unwrap();
        next(good).validate().unwrap();
    }
    refused(&next(""), "next");
    for bad in ["secret word", "secret&x=1", "secret/..", "secret%20", "secret\n", "secretü", &"secret".repeat(MAX_LINK_CURSOR)] {
        for e in [with(bad).validate().unwrap_err(), next(bad).validate().unwrap_err()] {
            assert!(!e.to_string().contains("secret"), "{e}");
        }
    }
}

// spec: EXT-460
#[test]
fn ext_460_a_page_takes_only_from_the_front_of_each_search_and_counts_what_it_used() {
    let list = |things: &[Option<(u8, &'static str)>]| things.to_vec();
    let mut lists = [list(&[Some((0, "a")), Some((2, "b")), Some((0, "c"))]), list(&[None, Some((1, "a")), Some((1, "d"))])];
    let (taken, used) = merge_fronts(&mut lists, 3, |t| t.0, |t| t.1.to_string());
    // ("c" is behind "b" in its search: it can't be taken before it, and "a" is taken once)
    assert_eq!(taken, [(0, "a"), (1, "d"), (2, "b")]);
    assert_eq!(used, [2, 3]);
    let mut lists = [list(&[Some((0, "a")), None, Some((0, "a"))])];
    assert_eq!(merge_fronts(&mut lists, 1, |t| t.0, |t| t.1.to_string()).1, [3], "what is left out is used up, also after the page is full");
}
