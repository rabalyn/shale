//! The pages Shale pushes are the form the XWiki editor keeps (XWIKI-165, XWIKI-170, #1410, #1411): every feature, the media note, the page options and each layout are
//! pushed to the stack, then a real browser (Chromium of the pinned Playwright image, `tests/xwiki-env/browser.sh`) views each page and opens and closes the editor
//! with "Done" and nothing typed, as another person and as the person who pushed. None of it may make a version, the text must stay the same, no macro may fail to
//! render, and the next push finds every page unchanged. The browser step needs `tests/ext-env/ext-env.sh setup` once; without it the test fails and says so.

use super::{account, call, Rig, ADMIN, PORT, USER};
use std::process::Stdio;

const SPACE: &str = "ShaleEnvEditor";
/// the second made-up account of `xwiki-env.sh`
const COLLEAGUE: (&str, &str) = ("colleague", "shale-xwiki-env-colleague-1");

/// The notes of the test: the golden notes of the writer's tests (`crates/shale-addon-xwiki/tests/golden/`), the note they link to and include, and the files they show.
fn vault() -> Vec<(String, Vec<u8>)> {
    let golden = |name: &str| std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/shale-addon-xwiki/tests/golden").join(format!("{name}.md"))).unwrap();
    let mut files: Vec<(String, Vec<u8>)> = vec![("All.md".into(), golden("all")), ("Media.md".into(), golden("media")), ("Options.md".into(), golden("options")), ("Other note.md".into(), b"The included note.\n".to_vec())];
    for layout in ["simple", "article", "encyclopedia", "minutes", "techdoc"] {
        files.push((format!("Layout {layout}.md"), golden(&format!("layout-{layout}"))));
    }
    // made-up bytes: the stack stores them and never looks at them
    for name in ["pic.png", "clip.mp4", "clip.webm", "clip.mov", "clip.mkv", "sound.mp3", "doc.pdf"] {
        files.push((name.into(), format!("NOT-REAL-{name}").into_bytes()));
    }
    files
}

fn pages() -> Vec<String> {
    let mut pages: Vec<String> = ["All", "Media", "Options", "Layout simple", "Layout article", "Layout encyclopedia", "Layout minutes", "Layout techdoc"].iter().map(|p| format!("{SPACE}/{p}")).collect();
    pages.sort();
    pages
}

/// What the browser check says: one object per page and person.
fn browse(pages: &[String]) -> Vec<serde_json::Value> {
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/xwiki-env/browser.sh");
    let spec = serde_json::json!({
        "base": format!("http://127.0.0.1:{PORT}"),
        "users": [{"name": COLLEAGUE.0, "password": COLLEAGUE.1}, {"name": USER.0, "password": USER.1}],
        "pages": pages,
    });
    let status = crate::program::unconfined(&script, crate::program::Why::TestOnly).arg("status").stdin(Stdio::null()).output().expect("the browser script runs");
    assert!(status.status.success(), "the browser check is not set up: {}\nrun tests/ext-env/ext-env.sh setup once (it pulls the pinned Playwright image and installs playwright-core)", String::from_utf8_lossy(&status.stderr));
    let mut child = crate::program::unconfined(&script, crate::program::Why::TestOnly).arg("check").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn().expect("the browser check starts");
    std::io::Write::write_all(child.stdin.as_mut().unwrap(), spec.to_string().as_bytes()).unwrap();
    drop(child.stdin.take());
    let out = child.wait_with_output().expect("the browser check ends");
    assert!(out.status.success(), "the browser check failed: {}", String::from_utf8_lossy(&out.stdout));
    String::from_utf8_lossy(&out.stdout).lines().filter(|l| l.starts_with('{')).map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{l}: {e}"))).collect()
}

fn version_of(page: &str) -> String {
    let path: Vec<String> = page.split('/').map(shale_addon_xwiki::names::encode).collect();
    let r = call(&account(USER), "GET", &format!("/wikis/xwiki/spaces/{}/pages/WebHome", path.join("/spaces/")), "");
    super::between(&r.body, "version").to_string()
}

// spec: XWIKI-170, XWIKI-165, XWIKI-167, XWIKI-168, XWIKI-169, XWIKI-166
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up and tests/ext-env/ext-env.sh setup"]
fn xwiki_170_the_pushed_pages_are_the_form_the_editor_keeps_so_viewing_and_editing_make_no_version_and_the_next_push_finds_them_unchanged() {
    crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
    let notes = vault();
    let files: Vec<(&str, &[u8])> = notes.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    let rig = Rig::new("editor-form", SPACE, "basic", "", &files);
    rig.secret("password", USER.1);
    let admin = account(ADMIN);
    for page in pages().iter().chain(std::iter::once(&format!("{SPACE}/Other note"))) {
        let path: Vec<String> = page.split('/').map(shale_addon_xwiki::names::encode).collect();
        call(&admin, "DELETE", &format!("/wikis/xwiki/spaces/{}/pages/WebHome", path.join("/spaces/")), "");
    }
    let pushed = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&pushed, "created"), Rig::count(&pushed, "refused"), Rig::count(&pushed, "failed")), (9, 0, 0), "{}", pushed.text);
    // no page shows a macro error to a reader, and none is a page the editor would change
    let pages = pages();
    let versions: Vec<String> = pages.iter().map(|p| version_of(p)).collect();
    let seen = browse(&pages);
    assert_eq!(seen.len(), pages.len() * 2, "every page, as the colleague and as the person who pushed: {seen:?}");
    for line in &seen {
        let who = format!("{} on {}", line["user"], line["page"]);
        assert!(line["error"].is_null(), "{who}: the browser failed: {line}");
        assert_eq!(line["errors"].as_array().map(Vec::len), Some(0), "{who}: a macro error on the page: {line}");
        assert_eq!(line["before"], line["viewed"], "{who}: viewing made a version: {line}");
        assert_eq!(line["before"], line["edited"], "{who}: the editor made a version with nothing typed: {line}");
        assert_eq!((line["sameText"].as_bool(), line["sameTitle"].as_bool()), (Some(true), Some(true)), "{who}: the editor rewrote the text: {line}");
    }
    // the versions are the ones the push made, and the next push finds every page as it was sent
    for (page, before) in pages.iter().zip(&versions) {
        assert_eq!(&version_of(page), before, "{page}");
    }
    let again = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&again, "unchanged"), Rig::count(&again, "refused"), Rig::count(&again, "changed")), (9, 0, 0), "{}", again.text);
    for page in pages.iter().chain(std::iter::once(&format!("{SPACE}/Other note"))) {
        let path: Vec<String> = page.split('/').map(shale_addon_xwiki::names::encode).collect();
        call(&admin, "DELETE", &format!("/wikis/xwiki/spaces/{}/pages/WebHome", path.join("/spaces/")), "");
    }
    call(&admin, "DELETE", &format!("/wikis/xwiki/spaces/{SPACE}/pages/WebHome"), "");
}
