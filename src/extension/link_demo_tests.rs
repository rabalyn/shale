use super::*;
use crate::link_card::{on_server, Cards, Source};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{AccountRecord, Manifest};

// spec: DEV-007, EXT-431
#[test]
fn dev_007_the_made_up_answers_pass_the_checks_of_a_real_one_and_no_hit_is_dropped() {
    for (made_up, text) in ACCOUNTS.iter().zip([NETBOX_TEXT, IMMICH_TEXT]) {
        let answer: LinkSearchAnswer = serde_json::from_value(search(made_up.addon, text)).expect("an answer");
        answer.validate().expect("it passes the checks");
        assert_eq!(answer.hits.len(), 5, "{}", made_up.addon);
        assert!(answer.hits.iter().all(|h| on_server(&h.url, made_up.server)), "a hit off the server is not listed");
        let other: LinkSearchAnswer = serde_json::from_value(search(made_up.addon, "other text")).expect("an answer");
        assert!(other.hits.is_empty());
    }
}

// spec: DEV-007, EXT-432
#[test]
fn dev_007_the_made_up_cards_pass_the_checks_and_have_the_form_the_manifest_names() {
    let manifests = [include_str!("../../crates/shale-addon-netbox/manifest.toml"), include_str!("../../crates/shale-addon-immich/manifest.toml")];
    let notes = [include_str!("../../docs/screenshots/fixtures/link-sources-vault/Server room.md"), include_str!("../../docs/screenshots/fixtures/link-sources-vault/Weekend at the lake.md")];
    for (((made_up, url), manifest), note) in ACCOUNTS.iter().zip([NETBOX_CARD, IMMICH_CARD]).zip(manifests).zip(notes) {
        let manifest: Manifest = toml::from_str(manifest).expect("the manifest");
        let card_paths = manifest.link_source.expect("a link source").card_paths;
        let record = AccountRecord { url: made_up.server.into(), ..Default::default() };
        let mut cards = Cards::default();
        cards.set_sources(vec![Source { addon: made_up.addon.into(), name: made_up.name.into(), account: made_up.name.into(), record, card_paths, on: true }]);
        assert!(cards.key_for(url).is_some(), "{url} has a card");
        assert!(note.contains(url), "the note links to {url}");
        let answer: LinkCardAnswer = serde_json::from_value(card(made_up.addon, url)).expect("an answer");
        answer.validate().expect("it passes the checks");
        assert!(matches!(answer, LinkCardAnswer::Card(_)));
    }
}

// spec: DEV-007, EXT-457
#[test]
fn dev_007_the_made_up_small_picture_passes_the_checks_and_can_be_decoded() {
    let immich = &ACCOUNTS[1];
    let answer: LinkPictureAnswer = serde_json::from_value(picture(immich.addon, IMMICH_CARD)).expect("an answer");
    answer.validate().expect("it passes the checks");
    let bytes = crate::encoding::base64_decode(answer.data_base64.as_bytes());
    let image = crate::limits::decode_small_image(&bytes, crate::limits::MAX_LINK_PICTURE_SIDE).expect("a picture");
    assert_eq!((image.width(), image.height()), PICTURE_SIZE);
}
