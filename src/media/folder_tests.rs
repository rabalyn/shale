//! Every writer of the media folder follows the vault setting (VAULT-053, CFG-091, #924): dated and undated, a folder of
//! the vault's own, and the default for a vault that never chose.

use super::*;
use test_dir::TestDir;

const DATE: (i32, u32, u32) = (2026, 11, 25);

/// A vault folder whose settings choose `folder` (dated or not); `None`: no settings file.
fn vault(tag: &str, choice: Option<(&str, bool)>) -> TestDir {
    let d = TestDir::new(tag);
    if let Some((folder, dated)) = choice {
        fs::create_dir_all(d.join(".shale")).unwrap();
        fs::write(d.join(".shale").join("settings.json"), format!(r#"{{"version": 1, "media": {{"folder": "{folder}", "dated": {dated}}}}}"#)).unwrap();
    }
    d
}

/// A tag, the setting (folder and whether dated) and the folder a file of `DATE` goes to.
type Case = (&'static str, Option<(&'static str, bool)>, PathBuf);

/// The settings a vault can have: the default, a dated folder of its own and an undated one: (tag, setting, the folder
/// a file of `DATE` goes to).
fn settings() -> Vec<Case> {
    vec![
        ("default", None, Path::new("z_media").join("2026").join("11")),
        ("dated", Some(("Files/Pics", true)), Path::new("Files").join("Pics").join("2026").join("11")),
        ("undated", Some(("Attachments", false)), PathBuf::from("Attachments")),
    ]
}

// spec: VAULT-053, EDIT-003, IMP-004
#[test]
fn vault_053_a_saved_file_goes_to_the_folder_of_the_setting_dated_or_not() {
    for (tag, choice, want) in settings() {
        let d = vault(&format!("media-save-{tag}"), choice);
        let rel = save_bytes(crate::git::TreeGuard::shared_test(), &d, "photo.png", b"x", DATE).unwrap();
        assert_eq!(rel, want.join("261125_photo.png"), "{tag}");
        assert_eq!(fs::read(d.join(&rel)).unwrap(), b"x");
        let second = save_bytes(crate::git::TreeGuard::shared_test(), &d, "photo.png", b"y", DATE).unwrap();
        assert_eq!(second, want.join("261125_photo 1.png"), "{tag}: a taken name gets a number in the same folder");
    }
}

// spec: VAULT-053, EDIT-003, EDIT-019
#[test]
fn vault_053_a_picked_a_dropped_and_a_pasted_file_go_to_the_folder_of_the_setting() {
    for (tag, choice, want) in settings() {
        let d = vault(&format!("media-pick-{tag}"), choice);
        let outside = TestDir::new(&format!("media-pick-out-{tag}"));
        fs::write(outside.join("cat.png"), b"cat").unwrap();
        assert_eq!(import_file(crate::git::TreeGuard::shared_test(), &d, &outside.join("cat.png"), DATE).unwrap(), want.join("261125_cat.png"), "{tag}: a pick or a drop");
        let img = eframe::egui::ColorImage::new([2, 1], vec![eframe::egui::Color32::RED; 2]);
        let link = paste_image_to_link(crate::git::TreeGuard::shared_test(), &d, &img, DATE).unwrap();
        let wanted = crate::vault::rel_to_string(&want.join("261125_Pasted image.png"));
        assert_eq!(link, format!("![[{wanted}]]"), "{tag}: a paste");
        // a file inside the vault is linked where it is, whatever the setting is
        fs::write(d.join("in.pdf"), b"p").unwrap();
        assert_eq!(import_file(crate::git::TreeGuard::shared_test(), &d, &d.join("in.pdf"), DATE).unwrap(), PathBuf::from("in.pdf"));
    }
}

// spec: VAULT-053, VAULT-048
#[test]
fn vault_053_a_formula_svg_goes_to_the_folder_of_the_setting_and_counts_its_numbers_there() {
    for (tag, choice, want) in settings() {
        let d = vault(&format!("media-formula-{tag}"), choice);
        let first = formula_svg_path(&d, Path::new("Thesis.md"), DATE).unwrap();
        assert_eq!(first, want.join("261125_Thesis formula 1.svg"), "{tag}");
        fs::write(d.join(&first), "x").unwrap();
        assert_eq!(formula_svg_path(&d, Path::new("Thesis.md"), DATE).unwrap(), want.join("261125_Thesis formula 2.svg"), "{tag}");
    }
}

// spec: VAULT-053
#[test]
fn vault_053_a_bad_setting_is_the_default_and_nothing_leaves_the_vault() {
    for bad in ["../outside", ".shale", "a/../../b"] {
        let d = TestDir::new("media-bad-setting");
        fs::create_dir_all(d.join(".shale")).unwrap();
        fs::write(d.join(".shale").join("settings.json"), format!(r#"{{"media": {{"folder": "{bad}"}}}}"#)).unwrap();
        let rel = save_bytes(crate::git::TreeGuard::shared_test(), &d, "x.png", b"x", DATE).unwrap();
        assert_eq!(rel, Path::new("z_media").join("2026").join("11").join("261125_x.png"), "{bad}");
    }
}

// spec: VAULT-053, SEC-047
#[cfg(unix)]
#[test]
fn vault_053_a_folder_that_is_a_link_out_of_the_vault_is_not_written_through() {
    let d = vault("media-link", Some(("Pics", false)));
    let outside = TestDir::new("media-link-out");
    std::os::unix::fs::symlink(&*outside, d.join("Pics")).unwrap();
    assert!(save_bytes(crate::git::TreeGuard::shared_test(), &d, "a.png", b"x", DATE).is_err());
    assert_eq!(fs::read_dir(&*outside).unwrap().count(), 0, "nothing was written through the link");
}

// spec: VAULT-053, CLIP-056
#[test]
fn vault_053_the_pictures_of_a_pasted_web_page_go_to_the_folder_of_the_setting() {
    for (tag, choice, want) in settings() {
        let d = vault(&format!("media-clip-{tag}"), choice);
        let mut png = Vec::new();
        image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 4, image::Rgb([3, 9, 9]))).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let html = format!("<p><img src=\"data:image/png;base64,{}\" alt=\"a\"></p>", crate::encoding::base64_encode(&png));
        let now = 1_790_000_000;
        let body = crate::clip::paste_markdown(Some(crate::git::TreeGuard::shared_test()), &html, &d, now).unwrap();
        let day = crate::time::civil_from_days(crate::time::utc_to_local(now).0);
        let folder = MediaFolder::load(&d).rel_dir(day);
        let link = body.strip_prefix("![[").and_then(|b| b.split("]]").next()).unwrap_or_else(|| panic!("{tag}: a picture link in {body:?}"));
        let link = std::path::Path::new(link.split('|').next().unwrap_or(""));
        assert_eq!(link.parent().unwrap(), folder, "{tag}");
        assert!(d.join(link).is_file(), "{tag}");
        assert!(folder.starts_with(want.components().next().unwrap()), "{tag}: {folder:?}");
    }
}
