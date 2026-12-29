//! The picture file of the exports (TEX-015, DOCX-025): PNG and JPEG as they are, other formats as PNG.

use super::picture_file;

fn written(dir: &std::path::Path, name: &str, format: image::ImageFormat) -> std::path::PathBuf {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 2).write_to(&mut bytes, format).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, bytes.into_inner()).unwrap();
    path
}

// spec: DOCX-025
#[test]
fn docx_025_png_and_jpeg_stay_as_they_are_webp_and_bmp_become_png_and_a_file_that_is_no_picture_is_none() {
    let dir = test_dir::TestDir::new("picturefile");
    for (name, format, ext) in [("a.png", image::ImageFormat::Png, "png"), ("a.jpg", image::ImageFormat::Jpeg, "jpg"), ("a.webp", image::ImageFormat::WebP, "png"), ("a.bmp", image::ImageFormat::Bmp, "png")] {
        let path = written(&dir, name, format);
        let (got, bytes) = picture_file(&path).unwrap_or_else(|| panic!("{name} is read"));
        assert_eq!(got, ext, "{name}");
        if ext == "png" {
            assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']), "{name} is PNG bytes");
        }
        if name == "a.png" || name == "a.jpg" {
            assert_eq!(bytes, std::fs::read(&path).unwrap(), "{name} is not touched");
        }
    }
    std::fs::write(dir.join("x.webp"), b"no picture").unwrap();
    assert!(picture_file(&dir.join("x.webp")).is_none());
    assert!(picture_file(&dir.join("missing.webp")).is_none());
}
