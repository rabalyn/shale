//! Paste as Markdown (CLIP-056): the converter of the clips on the HTML of a clipboard.

use super::paste::paste_markdown;
use test_dir::TestDir;

const NOW: i64 = 1_790_000_000;

fn png_data_url(seed: u8) -> String {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 4, image::Rgb([seed, 9, 9]))).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    format!("data:image/png;base64,{}", crate::mail::imap_client::base64_encode(&out))
}

// spec: CLIP-056
#[test]
fn clip_056_the_html_of_the_clipboard_becomes_markdown_through_the_allowlist_of_the_clips() {
    let vault = TestDir::new("clip-paste-text");
    let html = "<h2>Title</h2><p>a <strong>b</strong> <a href=\"https://e.org/p\">link</a> <a href=\"javascript:x\">bad</a></p><script>alert(1)</script>\
                <ul><li>one</li><li>two</li></ul><img src=\"https://e.org/i.png\" alt=\"remote\"><p onclick=\"x()\">[[not a link]] *plain*</p>";
    let md = paste_markdown(html, vault.path(), NOW).unwrap();
    assert_eq!(md, "## Title\n\na **b** [link](https://e.org/p) bad\n\n- one\n- two\n\n[remote](https://e.org/i.png)\n\n\\[\\[not a link\\]\\] \\*plain\\*");
    // nothing but the text: no file was made, nothing was fetched
    assert_eq!(std::fs::read_dir(vault.path()).unwrap().count(), 0);
    // no HTML at all gives nothing to insert
    assert_eq!(paste_markdown("", vault.path(), NOW).unwrap(), "");
}

// spec: CLIP-056, CLIP-040, CLIP-046, CLIP-047
#[test]
fn clip_056_a_data_picture_is_kept_by_the_rules_of_the_clips_and_every_other_picture_stays_a_link() {
    let vault = TestDir::new("clip-paste-images");
    let data = png_data_url(4);
    let svg = format!("data:image/svg+xml;base64,{}", crate::mail::imap_client::base64_encode(b"<svg><script>1</script></svg>"));
    let html = format!("<p><img src=\"{data}\" alt=\"inline pic\"> <img src=\"{svg}\" alt=\"vector\"> <img src=\"https://e.org/x.png\" alt=\"far\"></p>");
    let md = paste_markdown(&html, vault.path(), NOW).unwrap();
    let embeds: Vec<&str> = md.split("![[").skip(1).collect();
    assert_eq!(embeds.len(), 1, "{md}");
    let target = embeds[0].split("|inline pic]]").next().unwrap();
    assert!(target.starts_with("z_media/") && target.ends_with(".png"), "{md}");
    assert!(std::fs::read(vault.path().join(target)).unwrap().starts_with(b"\x89PNG"), "the picture is a file of the vault");
    assert!(md.contains("vector") && !md.contains("<svg") && md.contains("[far](https://e.org/x.png)"), "{md}");
    // the same picture twice is one file (CLIP-046)
    paste_markdown(&html, vault.path(), NOW).unwrap();
    assert_eq!(std::fs::read_dir(vault.path().join(target).parent().unwrap()).unwrap().count(), 1);
}
