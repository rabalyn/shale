//! The import of the spool (CLIP-009, CLIP-010, CLIP-012, CLIP-036, CLIP-039, CLIP-046 to CLIP-048, CLIP-066).

use super::import::{import_spool, quarantine, write_clip, write_clip_limited, Cannot, Target, QUARANTINE};
use super::{receive, Clip, Message};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use test_dir::TestDir;

const NOW: i64 = 1_790_000_000;
const ADDONS: &str = "addons";

/// `<YYYY>/<MM>` of NOW in local time (ADDON-010).
fn month() -> PathBuf {
    let (y, m) = crate::addons::layout::month_of(NOW);
    PathBuf::from(format!("{y:04}")).join(format!("{m:02}"))
}

/// The vault-relative folder of the notes of the clip folder `folder` (below the default addons folder) at NOW.
fn notes_of(folder: &str) -> PathBuf {
    Path::new(ADDONS).join(folder).join(month())
}

fn png(seed: u8) -> String {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(4, 4, image::Rgb([seed, 9, 9]))).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    crate::encoding::base64_encode(&out)
}

fn message(title: &str, html: &str, extra: serde_json::Value) -> Vec<u8> {
    let mut v = json!({"version": 1, "scope": "page", "url": "https://example.org/a?x=1", "title": title, "html": html});
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    serde_json::to_vec(&v).unwrap()
}

fn clip(title: &str, html: &str, extra: serde_json::Value) -> Clip {
    match super::parse_message(&message(title, html, extra)).unwrap() {
        Message::Clip(c) => c,
        other => panic!("{other:?}"),
    }
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    out.sort();
    out
}

fn read(root: &Path, rel: &Path) -> String {
    fs::read_to_string(root.join(rel)).unwrap()
}

fn target(root: &Path, show_dialog: bool) -> Target {
    Target { root: root.to_path_buf(), addons: ADDONS.into(), folder: "Clips".into(), show_dialog: Some(show_dialog) }
}

// spec: CLIP-036
// spec: CLIP-012, SYNC-145 (unix: a link to a folder needs no right there; Windows asks for one)
#[cfg(unix)]
#[test]
fn clip_012_a_clip_for_a_vault_reached_through_a_link_is_written_into_it() {
    let dir = test_dir::TestDir::new("clip-link");
    let (vault, link) = (dir.join("v"), dir.join("link"));
    std::fs::create_dir_all(&vault).unwrap();
    std::os::unix::fs::symlink(&vault, &link).unwrap();
    let tree = crate::git::TreeLock::for_vault(&crate::known_vaults::canonical(&link)).hold();
    let picture = json!({"images": [{"src": "https://e.org/1.png", "mime": "image/png", "data": png(1)}]});
    let written = write_clip(&tree, &link, ADDONS, "Clips", &clip("L", "<img src=\"https://e.org/1.png\">", picture), NOW).expect("the clip is written");
    assert!(written.images.len() == 1 && vault.join(&written.images[0]).is_file(), "with its picture");
}

#[test]
fn clip_036_the_note_has_front_matter_with_the_address_the_title_the_time_and_the_type() {
    let vault = TestDir::new("clip-front");
    let written = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &clip("A \"title\"", "<p>text</p>", json!({})), NOW).unwrap();
    let note = read(vault.path(), &written.note);
    assert!(note.starts_with("---\ntype: \"web-clip\"\nurl: \"https://example.org/a?x=1\"\ntitle: \"A \\\"title\\\"\"\ndate: 20"), "{note}");
    assert!(note.contains("\n---\n\n# A \"title\"\n\ntext\n") || note.contains("\n---\n\n# A \"title\"\n\ntext"), "{note}");
    assert!(!note.contains("selection"));
    let selection = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &clip("S", "<p>x</p>", json!({"scope": "selection"})), NOW).unwrap();
    assert!(read(vault.path(), &selection.note).contains("\nselection: true\n"));
}

// spec: CLIP-012
#[test]
fn clip_012_a_hostile_title_makes_a_safe_name_in_the_clip_folder() {
    let vault = TestDir::new("clip-names");
    for title in ["../../evil", "", "   ", "a/b\\c:d*e?", &"long ".repeat(100), "CON", ".hidden", "x\ny"] {
        let written = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips/Web", &clip(title, "<p>t</p>", json!({})), NOW).unwrap();
        assert_eq!(written.note.parent().unwrap(), notes_of("Clips/Web"), "{title}");
        let name = written.note.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("20") && name.ends_with(".md") && name.len() <= 127, "{title}: {name}");
        assert!(!name.contains(['/', '\\', ':', '*', '?', '\n']), "{name}");
        assert!(vault.path().join(&written.note).is_file());
    }
}

// spec: CLIP-012
#[test]
fn clip_012_a_second_clip_of_the_same_page_is_a_second_note() {
    let vault = TestDir::new("clip-twice");
    let a = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &clip("Same", "<p>one</p>", json!({})), NOW).unwrap();
    let b = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &clip("Same", "<p>two</p>", json!({})), NOW).unwrap();
    assert_ne!(a.note, b.note);
    assert!(read(vault.path(), &a.note).contains("one") && read(vault.path(), &b.note).contains("two"));
    assert!(b.note.to_string_lossy().ends_with(" 2.md"), "{:?}", b.note);
}

// spec: CLIP-012
#[test]
fn clip_012_a_bad_folder_or_a_missing_vault_is_a_reason_to_wait() {
    let vault = TestDir::new("clip-cannot");
    let c = clip("T", "<p>t</p>", json!({}));
    assert!(matches!(write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "../out", &c, NOW), Err(Cannot::Folder(_))));
    assert!(matches!(write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "~/x", &c, NOW), Err(Cannot::Folder(_))));
    assert_eq!(write_clip(crate::git::TreeGuard::shared_test(), &vault.path().join("gone"), ADDONS, "Clips", &c, NOW), Err(Cannot::NoVault));
    assert!(!vault.path().join("gone").exists());
    // a folder that is a file cannot be made
    fs::create_dir(vault.path().join(ADDONS)).unwrap();
    fs::write(vault.path().join(ADDONS).join("Clips"), "x").unwrap();
    assert!(matches!(write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &c, NOW), Err(Cannot::Folder(_))));
}

// spec: CLIP-057, CLIP-012
#[test]
fn clip_057_a_clip_with_an_empty_folder_goes_to_the_default_folder_and_never_to_the_top_of_the_vault() {
    let vault = TestDir::new("clip-top");
    for folder in ["", "/", "."] {
        let written = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, folder, &clip("Top", "<p>t</p>", json!({})), NOW).unwrap();
        assert_eq!(written.note.parent().unwrap(), notes_of("Clips"), "{folder:?}");
    }
    assert!(files(vault.path()).is_empty(), "no note in the top folder");
}

// spec: CLIP-046, CLIP-047, CLIP-048
#[test]
fn clip_046_47_48_a_picture_is_a_file_named_by_its_hash_and_a_failed_one_is_a_link() {
    let vault = TestDir::new("clip-images");
    let html = "<p><img src=\"https://e.org/1.png\" alt=\"A [[x]] | pic\"> <img src=\"https://e.org/1.png\" alt=\"again\"> <img src=\"https://e.org/vec.svg\" alt=\"vec\"> \
                <img src=\"https://e.org/bad.png\" alt=\"bad\"> <img src=\"data:image/png;base64,AAAA\" alt=\"inline\"> <img src=\"../../etc/passwd\" alt=\"..\"></p>";
    let c = clip(
        "Pics",
        html,
        json!({"images": [
            {"src": "https://e.org/1.png", "mime": "image/png", "data": png(1)},
            {"src": "https://e.org/vec.svg", "mime": "image/svg+xml", "data": crate::encoding::base64_encode(b"<svg><script>1</script></svg>")},
            {"src": "https://e.org/bad.png", "mime": "image/png", "data": "AAAA"},
        ]}),
    );
    let written = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &c, NOW).unwrap();
    assert_eq!(written.images.len(), 1);
    let image = &written.images[0];
    let name = image.file_name().unwrap().to_string_lossy().into_owned();
    // spec: ADDON-018 the pictures are in the note's own files folder below data/
    let note_name = written.note.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(image.parent().unwrap(), Path::new(ADDONS).join("Clips/data").join(month()).join(format!("{} files", note_name.strip_suffix(".md").unwrap())));
    assert!(name.len() == 68 && name.ends_with(".png"), "{image:?}");
    assert!(fs::read(vault.path().join(image)).unwrap().starts_with(b"\x89PNG"));
    let path = image.to_string_lossy().replace('\\', "/");
    let note = read(vault.path(), &written.note);
    assert!(note.contains(&format!("![[{path}|A x pic]] ![[{path}|again]] [vec](https://e.org/vec.svg) [bad](https://e.org/bad.png) inline ..")), "{note}");
    // the same picture twice in a clip is one file; a second clip has its own files folder with the same name
    assert_eq!(fs::read_dir(vault.path().join(image.parent().unwrap())).unwrap().count(), 1);
    let again =
        write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &clip("More", "<img src=\"https://e.org/1.png\">", json!({"images": [{"src": "https://e.org/1.png", "mime": "image/png", "data": png(1)}]})), NOW)
            .unwrap();
    assert_eq!(again.images[0].file_name(), image.file_name());
    assert_ne!(again.images[0].parent(), image.parent());
    assert_eq!(fs::read_dir(vault.path().join(image.parent().unwrap())).unwrap().count(), 1);
}

// spec: CLIP-047
#[test]
fn clip_047_an_image_that_stays_a_link_keeps_its_alt_and_its_address() {
    let vault = TestDir::new("clip-image-link");
    let html = "<img src=\"https://e.org/a.png\" alt=\"A cat\"><img src=\"javascript:x\" alt=\"js\"><img src=\"https://e.org/b.png\">";
    let written = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &clip("L", html, json!({})), NOW).unwrap();
    assert!(written.images.is_empty());
    let note = read(vault.path(), &written.note);
    assert!(note.contains("[A cat](https://e.org/a.png)js[image](https://e.org/b.png)"), "{note}");
    assert!(!vault.path().join("z_media").exists() && !vault.path().join(ADDONS).join("Clips/data").exists());
}

// spec: CLIP-047
#[test]
fn clip_047_an_unsaved_picture_in_a_link_is_not_written_in_the_text_of_the_link() {
    let vault = TestDir::new("clip-card");
    let html = "<p><a href=\"https://e.org/shaman\"><img src=\"https://e.org/shaman.jpg\" alt=\"Shaman\"><span>Shaman Guide</span></a> \
                <a href=\"https://e.org/saved\"><img src=\"https://e.org/1.png\" alt=\"Saved\"><span>Saved Guide</span></a></p>";
    let c = clip("Cards", html, json!({"images": [{"src": "https://e.org/1.png", "mime": "image/png", "data": png(1)}]}));
    let written = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &c, NOW).unwrap();
    let note = read(vault.path(), &written.note);
    let path = written.images[0].to_string_lossy().replace('\\', "/");
    assert!(note.contains(&format!("[Shaman Guide](https://e.org/shaman) [![[{path}|Saved]]Saved Guide](https://e.org/saved)")), "{note}");
    assert!(!note.contains("[[Shaman"), "{note}");
}

fn spool_with(root: &Path, messages: &[Vec<u8>]) -> PathBuf {
    let spool = root.join("spool");
    for m in messages {
        receive(&spool, m).unwrap();
    }
    spool
}

// spec: CLIP-009
#[test]
fn clip_009_every_file_of_the_spool_becomes_a_note_and_the_spool_is_empty_after() {
    let dir = TestDir::new("clip-spool");
    let vault = dir.path().join("vault");
    fs::create_dir(&vault).unwrap();
    let spool = spool_with(dir.path(), &[message("One", "<p>1</p>", json!({})), message("Two", "<p>2</p>", json!({"images": [{"src": "https://e.org/1.png", "mime": "image/png", "data": png(5)}]}))]);
    let report = import_spool(&spool, &|| Some(target(&vault, false)), NOW, &std::sync::atomic::AtomicBool::new(false));
    assert_eq!(report.imported.len(), 2);
    assert!(report.quarantined.is_empty() && report.for_dialog.is_empty() && report.waiting.is_none() && report.requests.is_empty());
    assert!(files(&spool).is_empty());
    assert_eq!(files(&vault.join(notes_of("Clips"))).len(), 2);
    assert_eq!(report.imported.iter().map(|w| w.images.len()).sum::<usize>(), 1);
}

// spec: SYNC-151, CLIP-009
#[test]
fn sync_151_a_clip_waits_in_the_spool_while_the_files_of_its_vault_are_busy_and_is_written_once_when_they_are_free() {
    let dir = TestDir::new("clip-spool-busy");
    let vault = dir.path().join("vault");
    fs::create_dir(&vault).unwrap();
    let spool = spool_with(dir.path(), &[message("One", "<p>1</p>", json!({}))]);
    let lock = crate::git::TreeLock::for_vault(&crate::known_vaults::canonical(&vault));
    let held = lock.hold();
    // the job is told to stop at once, as when the program ends: it gives up the wait
    // the break: write the clip without `hold_in_steps` in `import_spool`
    let report = import_spool(&spool, &|| Some(target(&vault, false)), NOW, &std::sync::atomic::AtomicBool::new(true));
    assert!(report.imported.is_empty() && report.waiting.is_some(), "{:?}", report.waiting);
    assert_eq!(files(&spool).len(), 1, "the clip stays in the spool");
    assert!(!vault.join(notes_of("Clips")).exists(), "no folder was made");
    drop(held);
    let report = import_spool(&spool, &|| Some(target(&vault, false)), NOW, &std::sync::atomic::AtomicBool::new(false));
    assert_eq!(report.imported.len(), 1);
    assert!(files(&spool).is_empty());
    assert_eq!(files(&vault.join(notes_of("Clips"))).len(), 1, "written once");
    assert!(!lock.is_held(), "the lock is let go");
}

// spec: CLIP-009
#[test]
fn clip_009_the_setting_and_the_action_decide_whether_a_clip_waits_for_the_dialog() {
    let dir = TestDir::new("clip-dialog");
    let vault = dir.path().join("vault");
    fs::create_dir(&vault).unwrap();
    let spool = spool_with(dir.path(), &[message("Save", "<p>1</p>", json!({"action": "save"})), message("Dialog", "<p>2</p>", json!({"action": "dialog"}))]);
    // the setting is off: save is written at once, dialog still waits
    let report = import_spool(&spool, &|| Some(target(&vault, false)), NOW, &std::sync::atomic::AtomicBool::new(false));
    assert_eq!((report.imported.len(), report.for_dialog.len()), (1, 1));
    assert_eq!(report.for_dialog[0].clip.title, "Dialog");
    assert_eq!(files(&spool).len(), 1, "a clip for the dialog stays in the spool until it is confirmed");
    // the setting is on: both wait, nothing is written
    let again = import_spool(&spool, &|| Some(target(&vault, true)), NOW, &std::sync::atomic::AtomicBool::new(false));
    assert_eq!((again.imported.len(), again.for_dialog.len()), (0, 1));
    assert_eq!(files(&vault.join(notes_of("Clips"))).len(), 1);
}

// spec: CLIP-010
#[test]
fn clip_010_a_bad_file_is_quarantined_and_never_blocks_the_good_ones() {
    let dir = TestDir::new("clip-quarantine");
    let vault = dir.path().join("vault");
    fs::create_dir(&vault).unwrap();
    let spool = spool_with(dir.path(), &[message("Good", "<p>1</p>", json!({}))]);
    fs::write(spool.join("0-garbage.json"), b"{not json").unwrap();
    fs::write(spool.join("0-shape.json"), br#"{"version":1,"scope":"page","url":"u","title":"t","html":"","extra":1}"#).unwrap();
    fs::write(spool.join("0-action.json"), message("Bad", "", json!({"action": "explode"}))).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for f in files(&spool) {
            fs::set_permissions(f, fs::Permissions::from_mode(0o600)).unwrap();
        }
    }
    let report = import_spool(&spool, &|| Some(target(&vault, false)), NOW, &std::sync::atomic::AtomicBool::new(false));
    assert_eq!((report.imported.len(), report.quarantined.len()), (1, 3));
    assert!(files(&spool).is_empty());
    let kept = files(&spool.join(QUARANTINE));
    assert_eq!(kept.len(), 3);
    #[cfg(unix)]
    for f in &kept {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(f).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // a second run does not read them again
    assert_eq!(import_spool(&spool, &|| Some(target(&vault, false)), NOW, &std::sync::atomic::AtomicBool::new(false)), Default::default());
    // a name that is taken is not overwritten
    fs::write(spool.join("0-garbage.json"), b"{").unwrap();
    quarantine(&spool, &spool.join("0-garbage.json")).unwrap();
    assert_eq!(files(&spool.join(QUARANTINE)).len(), 4);
}

// spec: CLIP-012
#[test]
fn clip_012_a_clip_that_cannot_land_stays_in_the_spool_and_lands_when_it_can() {
    let dir = TestDir::new("clip-waits");
    let vault = dir.path().join("vault");
    let spool = spool_with(dir.path(), &[message("Late", "<p>1</p>", json!({}))]);
    let none = import_spool(&spool, &|| None, NOW, &std::sync::atomic::AtomicBool::new(false));
    assert!(none.waiting.is_some() && none.imported.is_empty());
    let missing = import_spool(&spool, &|| Some(target(&vault, false)), NOW, &std::sync::atomic::AtomicBool::new(false));
    assert!(missing.waiting.unwrap().contains("missing"));
    assert_eq!(files(&spool).len(), 1);
    assert!(!vault.exists());
    fs::create_dir(&vault).unwrap();
    assert_eq!(import_spool(&spool, &|| Some(target(&vault, false)), NOW, &std::sync::atomic::AtomicBool::new(false)).imported.len(), 1);
    assert!(files(&spool).is_empty());
}

// spec: CLIP-009
#[test]
fn clip_009_a_target_request_is_left_in_the_spool() {
    let dir = TestDir::new("clip-request");
    let spool = spool_with(dir.path(), &[br#"{"version":1,"type":"set_target","vault":"abc","folder":"Clips","rev":0}"#.to_vec()]);
    let report = import_spool(&spool, &|| None, NOW, &std::sync::atomic::AtomicBool::new(false));
    assert_eq!((report.requests.len(), report.quarantined.len(), report.waiting.is_none()), (1, 0, true));
    assert_eq!(files(&spool).len(), 1);
}

// spec: CLIP-063, CLIP-010
#[test]
fn clip_063_a_request_file_that_does_not_parse_is_quarantined_and_a_good_one_is_handed_on() {
    let dir = TestDir::new("clip-request-bad");
    let spool = spool_with(dir.path(), &[br#"{"version":1,"type":"set_target","vault":"abc","folder":"Web","rev":3}"#.to_vec()]);
    fs::write(spool.join("0-broken.json"), br#"{"version":1,"type":"set_target","vault":"abc"}"#).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(spool.join("0-broken.json"), fs::Permissions::from_mode(0o600)).unwrap();
    }
    let report = import_spool(&spool, &|| None, NOW, &std::sync::atomic::AtomicBool::new(false));
    assert_eq!(report.quarantined.len(), 1);
    assert_eq!(report.requests.len(), 1);
    assert_eq!(report.requests[0].1, super::SetTarget { vault: "abc".into(), folder: "Web".into(), rev: 3 });
    assert_eq!(files(&spool.join(QUARANTINE)).len(), 1);
}

// spec: CLIP-068, IMP-050, IMP-058
#[test]
fn clip_068_a_clip_note_writes_its_header_once_as_front_matter_like_an_imported_post() {
    let vault = TestDir::new("clip-shape");
    let written = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &clip("A: \"quoted\" #title", "<p>text</p>", json!({"scope": "selection"})), NOW).unwrap();
    let note = read(vault.path(), &written.note);
    // the front matter is the one record of the header, read by the reader every note goes through
    let values = crate::markdown::front_matter_values(&note);
    let get = |k: &str| values.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone());
    assert_eq!(get("type"), Some(vec!["web-clip".to_string()]));
    assert_eq!(get("url"), Some(vec!["https://example.org/a?x=1".to_string()]));
    assert_eq!(get("title"), Some(vec!["A: \"quoted\" #title".to_string()]));
    assert_eq!(get("selection"), Some(vec!["true".to_string()]));
    assert!(get("date").is_some());
    // below it come the title and the text, with no list that repeats the header
    let body: Vec<&str> = note.lines().skip(crate::markdown::front_matter_lines(&note)).collect();
    assert_eq!(body[0], "");
    assert!(body[1].starts_with("# A: ") && body.last() == Some(&"text"), "{body:?}");
    assert!(!note.contains("- **") && !note.contains("## "), "{note}");
    // the name is made by the same rules as an imported mail's (IMP-003, VAULT-012, VAULT-026)
    let name = written.note.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("20") && name.ends_with(".md") && !name.contains('#') && !name.contains(':') && !name.contains('"'), "{name}");
}

// spec: CLIP-049
#[test]
fn clip_049_the_poster_of_a_video_is_a_picture_in_the_vault_and_the_video_stays_a_link() {
    let vault = TestDir::new("clip-video");
    let html = "<video src=\"https://e.org/v.mp4\" title=\"Talk\" alt=\"65\"><img src=\"https://e.org/poster.png\"></video>";
    let c = clip("V", html, json!({"images": [{"src": "https://e.org/poster.png", "mime": "image/png", "data": png(3)}]}));
    let written = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &c, NOW).unwrap();
    assert_eq!(written.images.len(), 1);
    let note = read(vault.path(), &written.note);
    let path = written.images[0].to_string_lossy().replace('\\', "/");
    assert!(note.contains(&format!("![[{path}]]\n\n[Talk](https://e.org/v.mp4) (1:05)")), "{note}");
    // only the poster is a file: no video, nothing else was made
    assert_eq!(fs::read_dir(vault.path().join(written.images[0].parent().unwrap())).unwrap().count(), 1);
}

// spec: CLIP-073, CLIP-009
#[test]
fn clip_073_the_spool_is_read_in_the_order_the_files_arrived_not_by_name() {
    let dir = TestDir::new("clip-order");
    let spool = spool_with(dir.path(), &[message("A", "<p>a</p>", json!({})), message("B", "<p>b</p>", json!({})), message("C", "<p>c</p>", json!({}))]);
    let titles = |dir: &Path| -> Vec<String> {
        let vault = dir.join("vault");
        fs::create_dir_all(&vault).unwrap();
        let report = import_spool(dir.join("spool").as_path(), &|| Some(target(&vault, true)), NOW, &std::sync::atomic::AtomicBool::new(false));
        report.for_dialog.iter().map(|p| p.clip.title.clone()).collect()
    };
    // give the files times in the order of the names, then against it: the order follows the times
    for (reverse, want) in [(false, ["A", "B", "C"]), (true, ["C", "B", "A"])] {
        let mut by_title: Vec<(String, PathBuf)> = files(&spool).into_iter().map(|p| (serde_json::from_slice::<serde_json::Value>(&fs::read(&p).unwrap()).unwrap()["title"].as_str().unwrap().to_string(), p)).collect();
        by_title.sort();
        for (n, (_, path)) in by_title.iter().enumerate() {
            let rank = if reverse { 2 - n } else { n } as u64;
            fs::File::options().write(true).open(path).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + rank * 10)).unwrap();
        }
        assert_eq!(titles(dir.path()), want, "reverse: {reverse}");
    }
}

// spec: CLIP-066
#[test]
fn clip_066_a_vault_gets_the_note_and_the_pictures_and_nothing_else() {
    let dir = TestDir::new("clip-local");
    let vault = dir.path().join("vault");
    fs::create_dir(&vault).unwrap();
    let spool = spool_with(dir.path(), &[message("P", "<img src=\"https://e.org/1.png\">", json!({"images": [{"src": "https://e.org/1.png", "mime": "image/png", "data": png(2)}]}))]);
    import_spool(&spool, &|| Some(target(&vault, false)), NOW, &std::sync::atomic::AtomicBool::new(false));
    let mut top: Vec<String> = fs::read_dir(&vault).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    top.sort();
    assert_eq!(top, ["addons"], "the pictures are below the clip folder, not in z_media/");
    assert!(!vault.join(".shale").exists());
}

// spec: CLIP-083
#[test]
fn clip_083_a_small_picture_keeps_the_size_the_page_drew_it_at_and_a_large_one_does_not() {
    let vault = TestDir::new("clip-small");
    let html = "<p>Fire <img src=\"https://e.org/i.png\" alt=\"Fireball\" width=\"18\" height=\"18\"> then \
                <img src=\"https://e.org/i.png\" alt=\"again\" width=\"64\" height=\"32\"> and <img src=\"https://e.org/i.png\" alt=\"wide\" width=\"65\" height=\"32\"> \
                <img src=\"https://e.org/i.png\" alt=\"tall\" width=\"18\" height=\"33\"> <img src=\"https://e.org/i.png\" alt=\"none\"> <img src=\"https://e.org/i.png\" alt=\"bad\" width=\"18px\" height=\"18\"></p>\
                <p><img src=\"https://e.org/gone.png\" alt=\"Gone\" width=\"18\" height=\"18\"></p>";
    let c = clip("Icons", html, json!({"images": [{"src": "https://e.org/i.png", "mime": "image/png", "data": png(1)}]}));
    let written = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &c, NOW).unwrap();
    // the same picture is one file, whatever size it is drawn at
    assert_eq!(written.images.len(), 1);
    let path = written.images[0].to_string_lossy().replace('\\', "/");
    let note = read(vault.path(), &written.note);
    // small: the size, in the form Obsidian reads, and no words; larger, without a size or with a bad one: as before
    assert!(note.contains(&format!("Fire ![[{path}|18x18]] then ![[{path}|64x32]] and ![[{path}|wide]] ![[{path}|tall]] ![[{path}|none]] ![[{path}|bad]]")), "{note}");
    // a picture that stays a link is a link, whatever size it was
    assert!(note.contains("[Gone](https://e.org/gone.png)"), "{note}");
}

// spec: CLIP-081
#[test]
fn clip_081_the_title_is_not_repeated_when_the_note_starts_with_the_same_heading() {
    let vault = TestDir::new("clip-title");
    let note_of = |title: &str, html: &str| {
        let written = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &clip(title, html, json!({})), NOW).unwrap();
        read(vault.path(), &written.note)
    };
    let same = note_of("Shaman Guide", "<h1>Shaman  guide</h1><p>text</p>");
    assert!(same.contains("\n---\n\n# Shaman guide\n\ntext"), "{same}");
    assert_eq!(same.matches("# ").count(), 1, "{same}");
    // any level, and the escaping of the title is the same as of the heading
    let level2 = note_of("Guide [1]", "<h2>Guide [1]</h2><p>t</p>");
    assert_eq!(level2.matches("Guide \\[1\\]").count(), 1, "{level2}");
    // another heading, a heading that is not first, or only text that has the words: the title stays
    for html in ["<h1>Other</h1><p>t</p>", "<p>t</p><h1>Same</h1>", "<p>Same</p>", "<h1>Same thing</h1>"] {
        let note = note_of("Same", html);
        assert!(note.contains("\n---\n\n# Same\n\n"), "{html}: {note}");
    }
}

// spec: ADDON-017, CLIP-012
#[test]
fn addon_017_the_note_goes_to_the_month_of_the_capture_time_below_the_clip_folder_and_keeps_its_name() {
    let vault = TestDir::new("clip-month");
    let written = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &clip("A page", "<p>t</p>", json!({})), NOW).unwrap();
    assert_eq!(written.note.parent().unwrap(), notes_of("Clips"));
    let (y, m, d) = crate::time::civil_from_days(crate::time::utc_to_local(NOW).0);
    assert_eq!(written.note.file_name().unwrap().to_string_lossy(), format!("{y:04}-{m:02}-{d:02} A page.md"));
    // another capture time is another month, in the same clip folder
    let later = NOW + 60 * 86_400;
    let other = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &clip("A page", "<p>t</p>", json!({})), later).unwrap();
    let (y2, m2) = crate::addons::layout::month_of(later);
    assert_eq!(other.note.parent().unwrap(), Path::new(ADDONS).join("Clips").join(format!("{y2:04}")).join(format!("{m2:02}")));
    assert_ne!(other.note.parent(), written.note.parent());
    // the addons folder is the vault's setting, and the clip folder is relative to it
    let own = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), "Zusatz", "Web/Clips", &clip("A page", "<p>t</p>", json!({})), NOW).unwrap();
    assert_eq!(own.note.parent().unwrap(), Path::new("Zusatz").join(notes_of("Web/Clips").strip_prefix(ADDONS).unwrap()));
}

// spec: ADDON-018, CLIP-046
#[test]
fn addon_018_the_pictures_go_to_data_month_and_the_files_folder_of_the_note_named_by_their_hash() {
    let vault = TestDir::new("clip-data");
    let c = clip(
        "Pics",
        "<img src=\"https://e.org/1.png\"><img src=\"https://e.org/2.png\">",
        json!({"images": [{"src": "https://e.org/1.png", "mime": "image/png", "data": png(1)}, {"src": "https://e.org/2.png", "mime": "image/png", "data": png(2)}]}),
    );
    let one = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &c, NOW).unwrap();
    let two = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &c, NOW).unwrap();
    let dir_of = |w: &super::import::Written| Path::new(ADDONS).join("Clips/data").join(month()).join(format!("{} files", w.note.file_stem().unwrap().to_string_lossy()));
    assert_eq!(one.images.len(), 2);
    for (w, n) in [(&one, ""), (&two, " 2")] {
        assert_eq!(w.images.iter().map(|i| i.parent().unwrap().to_path_buf()).collect::<Vec<_>>(), [dir_of(w), dir_of(w)], "note{n}");
        assert!(w.images.iter().all(|i| vault.path().join(i).is_file()));
    }
    assert_ne!(dir_of(&one), dir_of(&two), "each note has its own files folder");
    assert!(dir_of(&two).to_string_lossy().ends_with(" 2 files"));
    // the note embeds them by their vault path
    let note = read(vault.path(), &one.note);
    assert!(note.contains(&format!("![[{}]]", one.images[0].to_string_lossy().replace('\\', "/"))), "{note}");
    assert!(!vault.path().join("z_media").exists());
}

// spec: ADDON-006, ADDON-004, ADDON-017
#[test]
fn addon_006_a_clip_path_that_fails_the_check_on_use_writes_nothing_and_names_the_setting() {
    let dir = TestDir::new("clip-refused");
    let vault = dir.path().join("vault");
    let c = clip("T", "<img src=\"https://e.org/1.png\">", json!({"images": [{"src": "https://e.org/1.png", "mime": "image/png", "data": png(1)}]}));
    fs::create_dir_all(vault.join(ADDONS)).unwrap();
    let outside = dir.path().join("outside");
    fs::create_dir(&outside).unwrap();
    // the clip folder: a name the rules refuse (text check)
    for folder in ["../x", "C:/x", "a/../../b"] {
        let Err(Cannot::Folder(why)) = write_clip(crate::git::TreeGuard::shared_test(), &vault, ADDONS, folder, &c, NOW) else { panic!("{folder}") };
        assert!(why.contains("Clip folder"), "{why}");
    }
    // the addons folder: the vault root, `.shale` and a name that leaves the vault
    for addons in [".", ".shale", "../out", ""] {
        let Err(Cannot::Folder(why)) = write_clip(crate::git::TreeGuard::shared_test(), &vault, addons, "Clips", &c, NOW) else { panic!("{addons:?}") };
        assert!(why.contains("Addons folder"), "{why}");
    }
    // a link that leads out of the addons folder, in the clip folder, in the month or in data/: checked on use
    #[cfg(unix)]
    for link in ["Clips".to_string(), "Clips/data".to_string(), format!("Clips/{}", month().display()), format!("Clips/data/{}", month().display())] {
        let link = link.as_str();
        let _ = fs::remove_dir_all(vault.join(ADDONS));
        fs::create_dir_all(vault.join(ADDONS).join(Path::new(link).parent().unwrap())).unwrap();
        std::os::unix::fs::symlink(&outside, vault.join(ADDONS).join(link)).unwrap();
        let Err(Cannot::Folder(why)) = write_clip(crate::git::TreeGuard::shared_test(), &vault, ADDONS, "Clips", &c, NOW) else { panic!("{link}") };
        assert!(why.contains("Clip folder") || why.contains("Addons folder"), "{link}: {why}");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{link}: nothing was written outside");
    }
    // a spool clip with such a folder stays in the spool and says why
    #[cfg(unix)]
    {
        let spool = spool_with(dir.path(), &[message("Late", "<p>1</p>", json!({}))]);
        let report = import_spool(&spool, &|| Some(Target { root: vault.clone(), addons: ADDONS.into(), folder: "Clips".into(), show_dialog: Some(false) }), NOW, &std::sync::atomic::AtomicBool::new(false));
        assert!(report.imported.is_empty() && report.waiting.as_deref().is_some_and(|w| w.contains("Clip folder")), "{report:?}");
        assert_eq!(files(&spool).len(), 1);
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }
}

// spec: ADDON-026, ADDON-017
#[test]
fn addon_026_a_path_over_the_limit_shortens_only_the_title_part_of_the_note_name() {
    let vault = TestDir::new("clip-fit");
    let title = "A very long title of a web page that does not fit into a note path with a limit";
    let c = clip(title, "<p>t</p>", json!({}));
    let full = write_clip_limited(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &c, NOW, None).unwrap();
    let fits = |w: &super::import::Written, limit: usize| {
        let units = |p: &Path| vault.path().join(p).to_string_lossy().encode_utf16().count();
        units(&w.note) < limit && w.images.iter().all(|i| units(i) < limit)
    };
    // with no limit the name is whole
    assert!(full.note.file_name().unwrap().to_string_lossy().ends_with(&format!("{title}.md")));
    // a limit that the whole name passes: the date stays, the title is cut, the note and its pictures fit
    let root_len = vault.path().to_string_lossy().encode_utf16().count();
    let limit = root_len + 150;
    let c = clip(title, "<img src=\"https://e.org/1.png\">", json!({"images": [{"src": "https://e.org/1.png", "mime": "image/png", "data": png(1)}]}));
    let short = write_clip_limited(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &c, NOW, Some(limit)).unwrap();
    let name = short.note.file_name().unwrap().to_string_lossy().into_owned();
    let (y, m, d) = crate::time::civil_from_days(crate::time::utc_to_local(NOW).0);
    assert!(name.starts_with(&format!("{y:04}-{m:02}-{d:02} A very")) && name.len() < full.note.file_name().unwrap().len(), "{name}");
    assert!(fits(&short, limit), "{short:?}");
    // the full title stays inside the note
    assert!(read(vault.path(), &short.note).contains(&format!("title: \"{title}\"")));
    assert!(read(vault.path(), &short.note).contains(&format!("# {title}\n")));
}

// spec: CLIP-039
#[test]
fn clip_039_the_importer_has_no_network_use() {
    for file in ["convert.rs", "image.rs", "import.rs", "../app/clip_import.rs"] {
        let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/clip").join(file)).unwrap();
        // only the code is looked at, not the comments that say it has none
        let code: String = text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        let code = code.split("#[cfg(test)]").next().unwrap();
        for word in ["TcpStream", "UdpSocket", "std::net", "reqwest", "ureq", "curl", "Command::new", "http_get", "fetch(", "download"] {
            assert!(!code.contains(word), "{file} uses {word}");
        }
    }
}

/// A picture whose PNG is above the 4 KiB limit of the index (IMP-106): noise, so it does not compress.
fn noisy_png(seed: u32) -> String {
    let mut state = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    let mut img = image::RgbImage::new(64, 64);
    for p in img.pixels_mut() {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *p = image::Rgb([(state >> 8) as u8, (state >> 16) as u8, (state >> 24) as u8]);
    }
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(img).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
    crate::encoding::base64_encode(&out)
}

// spec: CLIP-090, CLIP-091, CLIP-092, ADDON-035, IMP-102
#[test]
fn clip_090_a_picture_whose_bytes_are_anywhere_in_the_vault_is_linked_and_a_new_one_goes_to_the_clips_own_folder() {
    let vault = TestDir::new("clip-dedup");
    let image = |alt: &str| format!("<p><img src=\"https://e.org/1.png\" alt=\"{alt}\"></p>");
    let extra = json!({"images": [{"src": "https://e.org/1.png", "mime": "image/png", "data": noisy_png(1)}]});
    let first = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Clips", &clip("One", &image("Logo"), extra.clone()), NOW).unwrap();
    assert_eq!(first.images.len(), 1, "a new picture is written into the clip's own folder (CLIP-091)");
    // another clip folder: the same bytes are linked, not written again (vault-wide, not per clip folder)
    let second = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Other", &clip("Two", &image("Same logo"), extra), NOW).unwrap();
    assert!(second.images.is_empty(), "nothing was written: {:?}", second.images);
    let path = first.images[0].to_string_lossy().replace('\\', "/");
    let note = read(vault.path(), &second.note);
    assert!(note.contains(&format!("![[{path}|Same logo]]")), "the alt text is the text of the link to the existing file (CLIP-092): {note}");
    assert!(!vault.path().join(ADDONS).join("Other").join("data").exists(), "no files folder was made");
    // another picture is new again
    let third = write_clip(crate::git::TreeGuard::shared_test(), vault.path(), ADDONS, "Other", &clip("Three", &image("Other"), json!({"images": [{"src": "https://e.org/1.png", "mime": "image/png", "data": noisy_png(2)}]})), NOW).unwrap();
    assert_eq!(third.images.len(), 1);
}

// spec: CLIP-046, CLIP-091
#[test]
fn clip_091_a_picture_name_that_another_file_holds_is_not_taken_for_the_same_picture_and_a_free_numbered_name_is_used() {
    use super::import::render_body;
    use crate::media::dedup::Reuse;
    let vault = TestDir::new("clip-name-taken");
    let c = clip("T", "<p><img src=\"https://e.org/1.png\" alt=\"x\"></p>", json!({"images": [{"src": "https://e.org/1.png", "mime": "image/png", "data": png(7)}]}));
    let media = Path::new("z_media/pics");
    let (_, first) = render_body(Some(crate::git::TreeGuard::shared_test()), vault.path(), &c, media, &Reuse::Never).unwrap();
    assert_eq!(first.len(), 1);
    let own = vault.path().join(&first[0]);
    assert!(fs::read(&own).unwrap().starts_with(b"\x89PNG"));
    // the person edits the file: other bytes under the picture's name
    fs::write(&own, b"my own words, not a picture").unwrap();
    // the break: in `put_picture` take the file at the name for the same picture whatever it holds (answer `AlreadyExists` with `Ok(rel)`): the link points at the edited file
    let (body, second) = render_body(Some(crate::git::TreeGuard::shared_test()), vault.path(), &c, media, &Reuse::Never).unwrap();
    assert_eq!(second.len(), 1);
    assert_ne!(second[0], first[0], "a free numbered name: {second:?}");
    assert!(second[0].to_string_lossy().ends_with("-2.png"), "{second:?}");
    assert_eq!(fs::read(&own).unwrap(), b"my own words, not a picture", "their file is left as it is");
    assert!(fs::read(vault.path().join(&second[0])).unwrap().starts_with(b"\x89PNG"));
    assert!(body.contains(&second[0].to_string_lossy().replace('\\', "/")), "the note links the new file: {body}");
    // the same picture again is the file that was made for it, not a third
    let (_, third) = render_body(Some(crate::git::TreeGuard::shared_test()), vault.path(), &c, media, &Reuse::Never).unwrap();
    assert_eq!(third, second);
    assert_eq!(files(&vault.path().join(media)).len(), 2);
}

// spec: DATA-064
#[test]
fn data_064_a_clip_is_not_written_to_a_drive_that_is_away() {
    // the break: `write_clip_limited` without `write_path`
    let d = test_dir::TestDir::new("clip-drive");
    let root = crate::known_vaults::canonical(&d);
    crate::git::drives::testing::away_drive(&root, ADDONS);
    let tree = crate::git::TreeLock::for_vault(&root).hold();
    assert!(write_clip(&tree, &root, ADDONS, "Clips", &clip("L", "<p>x</p>", json!({})), NOW).is_err());
    assert_eq!(fs::read_dir(root.join(ADDONS)).unwrap().count(), 0);
}
