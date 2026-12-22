// spec: EXT-109
//! The tests of the files of the articles: the decision half of ZAM-053 and ZAM-054 (what the proposal lists), EXT-101.
//! What the host does with the requests (the spool, the names, the folders, the dedup, the logo check) has its own tests.

use super::*;
use crate::client::Article;
use crate::fake_host::FakeHost;
use base64::Engine as _;
use shale_addon_sdk::host::Host;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{methods, HttpResponse, LayoutProposal, LayoutSection, SectionBody};

fn att(id: u64, name: &str, size: u64, inline: bool) -> Attachment {
    Attachment { id, filename: name.into(), size, inline, content_id: String::new(), mime: if name.ends_with(".png") { "image/png".into() } else { "application/octet-stream".into() } }
}

fn article(id: u64, atts: Vec<Attachment>) -> Article {
    Article {
        id,
        sender: "Customer".into(),
        kind: "email".into(),
        from: String::new(),
        to: String::new(),
        cc: String::new(),
        subject: String::new(),
        created_by: String::new(),
        created_by_id: None,
        internal: false,
        content_type: "text/plain".into(),
        body: String::new(),
        created_at: String::new(),
        attachments: atts,
    }
}

fn client() -> Client {
    Client::new("work", "http://127.0.0.1:3000").unwrap()
}

const URL: &str = "https://zammad.example/#ticket/zoom/5";

// spec: ZAM-053, EXT-101
#[test]
fn zam_053_a_file_is_a_lazy_request_with_its_name_its_size_and_the_download_path() {
    let a = article(11, vec![att(2, "vpn client.log", 8, false)]);
    let got = files(&client(), 5, &a, 1000, URL);
    assert!(got.too_big.is_empty());
    let [f] = &got.files[..] else { panic!("{got:?}") };
    assert_eq!((f.key.as_str(), f.section.as_str(), f.name.as_str(), f.size, f.picture), ("11-2", "11", "11-2-vpn client.log", Some(8), false));
    assert_eq!(f.url_tail.as_deref(), Some("/ticket_attachment/5/11/2"));
    assert_eq!(f.skip_repeat_below, None, "a file that is no inline picture is never taken for a logo");
    assert!(f.request.to_blob && f.request.method == "GET" && f.request.url == "http://127.0.0.1:3000/api/v1/ticket_attachment/5/11/2", "{:?}", f.request);
    assert!(f.request.headers.iter().all(|h| !h.name.eq_ignore_ascii_case("authorization")), "the host adds the token (EXT-094)");
    // the proposal that carries it is one the host accepts
    let proposal = LayoutProposal {
        sections: vec![LayoutSection { id: "11".into(), heading: "h".into(), block: vec!["id: 11".into()], body: SectionBody { kind: shale_source_protocol::BodyKind::Text, text: "see {{file:11-2}}".into() }, callout: None }],
        files: got.files.clone(),
        name: "n".into(),
        month: "2026-11".into(),
        ..LayoutProposal::default()
    };
    proposal.validate().unwrap();
}

// spec: ZAM-053
#[test]
fn zam_053_a_file_over_the_cap_has_no_request_and_a_link_back_and_one_at_the_cap_is_fetched() {
    let a = article(11, vec![att(2, "big.csv", 101, false), att(3, "exact.csv", 100, false)]);
    let got = files(&client(), 5, &a, 100, URL);
    assert_eq!(got.too_big, [TooBigFile { key: "11-2".into(), section: "11".into(), name: "big.csv".into(), size: 101, url: URL.into() }]);
    assert_eq!(got.files.iter().map(|f| f.key.as_str()).collect::<Vec<_>>(), ["11-3"]);
}

// spec: ZAM-054
#[test]
fn zam_054_only_an_inline_picture_may_be_taken_for_a_repeated_logo() {
    let a = article(12, vec![att(1, "logo.png", 10, true), att(2, "shot.png", 11, false), att(3, "doc.pdf", 12, true), att(4, "big.png", 20_000, true)]);
    let got = files(&client(), 5, &a, 1_000_000, URL);
    let below: Vec<(&str, Option<u64>)> = got.files.iter().map(|f| (f.key.as_str(), f.skip_repeat_below)).collect();
    assert_eq!(below, [("12-1", Some(LOGO_MAX)), ("12-2", None), ("12-3", None), ("12-4", Some(LOGO_MAX))], "the host compares the hash and the size");
    assert_eq!(LOGO_MAX, 10_000);
}

// spec: ZAM-053
#[test]
fn zam_053_pictures_are_told_by_their_type_or_their_name_and_a_file_without_a_name_gets_one() {
    assert!(is_image(&att(1, "a.png", 1, false)));
    assert!(is_image(&Attachment { filename: "photo.JPG".into(), mime: String::new(), ..att(1, "x", 1, false) }));
    assert!(is_image(&Attachment { filename: "noext".into(), mime: "image/webp".into(), ..att(1, "x", 1, false) }));
    assert!(!is_image(&att(1, "a.pdf", 1, false)));
    let a = article(11, vec![att(7, "  ", 3, false), att(8, "two\nlines.txt", 3, false)]);
    let got = files(&client(), 5, &a, 100, URL);
    assert_eq!(got.files[0].name, "11-7-file-7");
    assert_eq!(got.files[1].name, "11-8-two-lines.txt", "a name is one link-safe line");
}

// spec: ZAM-058
#[test]
fn zam_058_an_inline_picture_names_its_content_id_and_its_download_path_for_the_img_of_the_body() {
    let mut logo = att(1, "image001.png", 10, true);
    logo.content_id = "image001@01D".into();
    let got = files(&client(), 5, &article(11, vec![logo, att(2, "a.pdf", 3, false)]), 100, URL);
    assert_eq!(got.files[0].content_id.as_deref(), Some("image001@01D"));
    assert_eq!(got.files[0].url_tail.as_deref(), Some("/ticket_attachment/5/11/1"));
    assert_eq!(got.files[1].content_id, None);
}

// spec: EXT-101
#[test]
fn ext_101_the_request_of_a_listed_file_answers_the_bytes_when_the_host_runs_it() {
    let mut host = FakeHost::new();
    host.zammad.attachments.insert((5, 11, 2), b"log text".to_vec());
    let got = files(&client(), 5, &article(11, vec![att(2, "a.log", 8, false)]), 1000, URL);
    let answer: HttpResponse = serde_json::from_value(host.call(methods::HTTP_REQUEST, serde_json::to_value(&got.files[0].request).unwrap()).unwrap()).unwrap();
    assert_eq!((answer.status, base64::engine::general_purpose::STANDARD.decode(answer.body_base64).unwrap()), (200, b"log text".to_vec()));
    // a token that may not read attachments gets the host's 403 answer, which the host reports for the file (ZAM-008)
    host.zammad.forbid_attachments = true;
    let answer: HttpResponse = serde_json::from_value(host.call(methods::HTTP_REQUEST, serde_json::to_value(&got.files[0].request).unwrap()).unwrap()).unwrap();
    assert_eq!(answer.status, 403);
}

// spec: ZAM-053, EXT-101
#[test]
fn zam_053_a_file_is_named_article_attachment_name_as_before_so_the_files_of_an_existing_note_keep_matching() {
    let a = att(2, "vpn client.log", 8, false);
    assert_eq!(file_name(11, &a), "11-2-vpn client.log");
    assert_eq!(file_name(11, &att(3, "a/b:c?.txt", 1, false)), "11-3-a-b-c-.txt", "no character a system forbids");
    assert_eq!(file_name(11, &att(4, "", 1, false)), "11-4-file-4");
    assert_eq!(file_name(11, &att(5, "CON", 1, false)), "11-5-CON_", "a device name is not one, as in the names of the notes of today");
    assert!(file_name(11, &att(6, &"n".repeat(300), 1, false)).len() <= "11-6-".len() + 90);
    // the name shown for a file that is too big stays as Zammad has it
    let got = files(&client(), 5, &article(11, vec![att(2, "big.csv", 101, false)]), 100, URL);
    assert_eq!(got.too_big[0].name, "big.csv");
}
