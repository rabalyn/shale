use super::*;
use resvg::usvg;

const HEAD: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"10\" height=\"10\">";

fn png_bytes() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn with_image(href: &str) -> String {
    format!("{HEAD}<image href=\"{href}\" width=\"10\" height=\"10\"/></svg>")
}

fn opts(base: Option<&Path>) -> Options<'static> {
    options(base, Arc::new(fontdb::Database::new()))
}

/// Whether the picture of `href` was read (usvg drops an `<image>` it could not resolve).
fn shows(svg: &str, base: Option<&Path>) -> bool {
    !parse(svg, &opts(base)).unwrap().root().children().is_empty()
}

// spec: SEC-097
#[test]
fn sec_097_a_dtd_is_refused_an_entity_bomb_and_an_external_entity_too() {
    let bomb = "<?xml version=\"1.0\"?><!DOCTYPE svg [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;\"><!ENTITY c \"&b;&b;&b;&b;&b;&b;&b;&b;&b;&b;\">]>\
        <svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><text>&c;</text></svg>";
    assert!(parse(bomb, &opts(None)).is_err());
    let external = "<!DOCTYPE svg [<!ENTITY x SYSTEM \"file:///etc/passwd\">]><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\"><text>&x;</text></svg>";
    assert!(parse(external, &opts(None)).is_err());
    assert!(parse(&format!("{HEAD}</svg>"), &opts(None)).is_ok(), "an SVG without a DTD is read");
}

// spec: SEC-097
#[test]
fn sec_097_a_compressed_a_huge_and_a_deep_svg_is_refused() {
    assert!(parse_bytes(&[0x1f, 0x8b, 8, 0], &opts(None)).unwrap_err().contains("SVGZ"));
    assert!(parse_bytes(&[0xff, 0xfe], &opts(None)).is_err(), "not UTF-8");
    let huge = format!("{HEAD}<!--{}--></svg>", " ".repeat(MAX_SVG_BYTES));
    assert!(parse(&huge, &opts(None)).unwrap_err().contains("larger"));
    let deep = format!("{HEAD}{}{}</svg>", "<g>".repeat(crate::xml_limits::MAX_DEPTH + 1), "</g>".repeat(crate::xml_limits::MAX_DEPTH + 1));
    assert!(parse(&deep, &opts(None)).is_err());
}

// spec: SEC-097, DEV-038
#[test]
fn sec_097_an_svg_with_too_many_attributes_or_namespaces_is_refused_in_words() {
    let attributes: String = (0..257).map(|i| format!(" a{i}=\"1\"")).collect();
    let e = parse(&format!("{HEAD}<g{attributes}/></svg>"), &opts(None)).unwrap_err();
    assert_eq!(e, "the XML has an element with too many attributes (more than 256)");
    let namespaces: String = (0..257).map(|i| format!(" xmlns:p{i}=\"u{i}\"")).collect();
    let e = parse(&format!("<svg xmlns=\"http://www.w3.org/2000/svg\"{namespaces} width=\"10\" height=\"10\"/>"), &opts(None)).unwrap_err();
    assert_eq!(e, "the XML declares too many namespaces (more than 256)");
}

// spec: SEC-097
#[test]
fn sec_097_a_data_address_with_a_png_is_read_with_or_without_a_folder() {
    let href = format!("data:image/png;base64,{}", crate::encoding::base64_encode(&png_bytes()));
    let dir = test_dir::TestDir::new("svg-safe-data");
    assert!(shows(&with_image(&href), None));
    assert!(shows(&with_image(&href), Some(&dir)));
    // the bytes decide, not the type the SVG claims
    let lie = format!("data:image/png;base64,{}", crate::encoding::base64_encode(b"not a picture"));
    assert!(!shows(&with_image(&lie), None));
}

/// How many pictures lie inside each other: an `<image>` that holds an SVG with an `<image>`...
fn levels(group: &usvg::Group) -> usize {
    group
        .children()
        .iter()
        .map(|node| match node {
            usvg::Node::Group(g) => levels(g),
            usvg::Node::Image(image) => match image.kind() {
                ImageKind::SVG(tree) => 1 + levels(tree.root()),
                _ => 1,
            },
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

// spec: SEC-097
#[test]
fn sec_097_a_nested_svg_reads_no_file_and_nests_only_so_deep() {
    let dir = test_dir::TestDir::new("svg-safe-nested");
    std::fs::write(dir.join("p.png"), png_bytes()).unwrap();
    let encode = |svg: &str| format!("data:image/svg+xml;base64,{}", crate::encoding::base64_encode(svg.as_bytes()));
    // the inner SVG names a file that is in the folder, and still gets nothing: one level (the SVG), no picture in it
    let tree = parse(&with_image(&encode(&with_image("p.png"))), &opts(Some(&dir))).unwrap();
    assert_eq!(levels(tree.root()), 1, "the nested SVG is drawn, its file is not read");
    // a chain of nested SVGs stops after MAX_NESTING levels inside the outer one
    let mut svg = with_image(&encode(&format!("{HEAD}</svg>")));
    for _ in 0..5 {
        svg = with_image(&encode(&svg));
    }
    assert_eq!(levels(parse(&svg, &opts(None)).unwrap().root()), usize::from(MAX_NESTING));
}

// spec: SEC-097
#[test]
fn sec_097_a_file_in_the_folder_is_read_one_outside_it_is_not() {
    let dir = test_dir::TestDir::new("svg-safe-files");
    let vault = dir.join("vault");
    std::fs::create_dir_all(vault.join("sub")).unwrap();
    std::fs::write(vault.join("p.png"), png_bytes()).unwrap();
    std::fs::write(vault.join("sub").join("q.png"), png_bytes()).unwrap();
    std::fs::write(dir.join("outside.png"), png_bytes()).unwrap();
    assert!(shows(&with_image("p.png"), Some(&vault)), "a file in the folder");
    assert!(shows(&with_image("./sub/q.png"), Some(&vault)), "a file in a folder below");
    assert!(shows(&with_image("sub/../p.png"), Some(&vault)), "a .. that stays inside");
    assert!(!shows(&with_image("p.png"), None), "no folder, no file");
    // outside the folder: `..`, a deeper `..`, an absolute path (the file exists), a file address
    assert!(!shows(&with_image("../outside.png"), Some(&vault)), "../ out of the folder");
    assert!(!shows(&with_image("sub/../../outside.png"), Some(&vault)));
    let absolute = dir.join("outside.png");
    assert!(!shows(&with_image(&absolute.display().to_string()), Some(&vault)), "an absolute path");
    assert!(!shows(&with_image(&format!("file://{}", absolute.display())), Some(&vault)), "a file address");
    assert!(!shows(&with_image("/etc/passwd"), Some(&vault)));
    assert!(!shows(&with_image("missing.png"), Some(&vault)));
    assert!(!shows(&with_image("sub"), Some(&vault)), "a folder is no picture");
    // a text file in the folder is no picture, and its bytes are not shown
    std::fs::write(vault.join("note.png"), b"secret text").unwrap();
    assert!(!shows(&with_image("note.png"), Some(&vault)));
}

// spec: SEC-097
#[test]
fn sec_097_a_remote_address_is_not_fetched() {
    let dir = test_dir::TestDir::new("svg-safe-remote");
    for href in ["https://example.invalid/p.png", "http://127.0.0.1:9/p.png", "//example.invalid/p.png", "ftp://example.invalid/p.png", "C:\\Windows\\win.png"] {
        assert!(!shows(&with_image(href), Some(&dir)), "{href}");
        assert!(!shows(&with_image(href), None), "{href}");
    }
}

// spec: SEC-097
#[cfg(unix)]
#[test]
fn sec_097_a_link_in_the_folder_that_leads_out_of_it_is_not_followed() {
    // Windows makes a link only with a privilege the tests may lack; the check there is the same `canonicalize` and
    // `starts_with`, and the `..` and absolute-path cases above run on every system
    let dir = test_dir::TestDir::new("svg-safe-link");
    let vault = dir.join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    std::fs::write(dir.join("outside.png"), png_bytes()).unwrap();
    std::os::unix::fs::symlink(dir.join("outside.png"), vault.join("link.png")).unwrap();
    std::os::unix::fs::symlink(&dir, vault.join("up")).unwrap();
    assert!(!shows(&with_image("link.png"), Some(&vault)), "a link to a file outside");
    assert!(!shows(&with_image("up/outside.png"), Some(&vault)), "a link to a folder outside");
    // a link that stays inside is fine
    std::fs::write(vault.join("p.png"), png_bytes()).unwrap();
    std::os::unix::fs::symlink(vault.join("p.png"), vault.join("inside.png")).unwrap();
    assert!(shows(&with_image("inside.png"), Some(&vault)));
}

// spec: SEC-097
#[test]
fn sec_097_a_picture_file_of_exactly_the_cap_is_read_and_one_byte_more_is_not() {
    let dir = test_dir::TestDir::new("svg-cap");
    let cap = crate::limits::MAX_DECODED_BYTES;
    // a sparse file of zeros: nothing like 64 MiB is written
    std::fs::File::create(dir.join("a.png")).unwrap().set_len(cap as u64).unwrap();
    let bytes = read_below(&dir, "a.png").expect("a file of exactly the cap is read");
    assert_eq!(bytes.len(), cap);
    std::fs::File::create(dir.join("a.png")).unwrap().set_len(cap as u64 + 1).unwrap();
    assert!(read_below(&dir, "a.png").is_none(), "one byte more is refused");
}
