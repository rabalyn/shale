//! A page marked hidden against the real stock XWiki of `tests/xwiki-env/` (XWIKI-171, #1413): the listing of its attachments is an empty list although every
//! file is there, so the push must not take a file for missing, send it again or delete it. Run with the filter `xwiki_env` (the parent module's).

use super::{account, between, call, Rig, ADMIN, PORT, USER};
use shale_addon_xwiki::names::PageRef;

const SPACE: &str = "ShaleEnvHidden";

fn rest_path(space: &str, note: &str) -> String {
    format!("/wikis/xwiki{}", PageRef(vec![space.to_string(), note.to_string()]).rest_path())
}

fn clean(space: &str, note: &str) {
    call(&account(ADMIN), "DELETE", &rest_path(space, note), "");
    call(&account(ADMIN), "DELETE", &format!("/wikis/xwiki{}", PageRef(vec![space.to_string()]).rest_path()), "");
}

/// The `GET` of one file of the page as the add-on asks for it, `…/attachments/{name}`.
fn file_status(space: &str, note: &str, name: &str) -> u16 {
    let url = format!("http://127.0.0.1:{PORT}/rest{}/attachments/{name}", rest_path(space, note));
    crate::http_curl::request_with("GET", &url, &[], "", &account(USER)).unwrap().status
}

fn versions(space: &str, note: &str) -> usize {
    let r = call(&account(USER), "GET", &format!("{}/history?number=100", rest_path(space, note)), "");
    assert_eq!(r.status, 200, "{}", r.body);
    r.body.matches("<historySummary>").count()
}

// spec: XWIKI-171, XWIKI-141, XWIKI-063, XWIKI-166
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_171_a_hidden_page_that_lists_no_file_is_taken_over_untouched_sends_nothing_and_a_file_no_note_shows_is_deleted_by_its_version() {
    crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
    let space = format!("{SPACE}Pics");
    clean(&space, "Pics");
    let rig = Rig::new("hidden", &space, "basic", "", &[("Pics.md", b"Two pictures.\n\n![[a.png]]\n\n![[b.png]]\n"), ("a.png", b"AAA"), ("b.png", b"BBB")]);
    rig.secret("password", USER.1);
    let first = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&first, "created"), Rig::count(&first, "attachments sent"), Rig::count(&first, "failed")), (1, 2, 0), "{}", first.text);
    // somebody marks the page hidden: the XWiki lists no file of it from now on, although a request for each file is answered
    let page = call(&account(USER), "GET", &rest_path(&space, "Pics"), "");
    let hidden = format!("<page xmlns=\"http://www.xwiki.org\"><title>{}</title><syntax>xwiki/2.1</syntax><hidden>true</hidden><content>{}</content></page>", between(&page.body, "title"), between(&page.body, "content"));
    assert_eq!(call(&account(USER), "PUT", &rest_path(&space, "Pics"), &hidden).status, 202);
    let list = call(&account(USER), "GET", &format!("{}/attachments", rest_path(&space, "Pics")), "");
    assert_eq!(list.body.matches("<name>").count(), 0, "the stack's listing of a hidden page is empty: {}", list.body);
    assert_eq!((file_status(&space, "Pics", "a.png"), file_status(&space, "Pics", "b.png")), (200, 200));
    let before = versions(&space, "Pics");
    // hiding made a version, which is a change of the page; its title and text are exactly what Shale sends and the answer that has the page's version has the files
    // (`?attachments=true`, also for a hidden page), so the page is taken over untouched: nothing is sent, no version is made, nothing is deleted
    let again = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&again, "unchanged"), Rig::count(&again, "refused"), Rig::count(&again, "attachments sent"), Rig::count(&again, "attachments deleted")), (1, 0, 0, 0), "{}", again.text);
    assert_eq!(versions(&space, "Pics"), before, "no version was made");
    assert_eq!((file_status(&space, "Pics", "a.png"), file_status(&space, "Pics", "b.png")), (200, 200), "both files are still there");
    // the note stops showing b.png: it is the file that was sent (its version is in the answer), so it goes; a.png stays
    rig.write("Pics.md", "One picture, no more.\n\n![[a.png]]\n");
    let changed = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&changed, "changed"), Rig::count(&changed, "refused"), Rig::count(&changed, "attachments deleted")), (1, 0, 1), "{}", changed.text);
    assert_eq!((file_status(&space, "Pics", "a.png"), file_status(&space, "Pics", "b.png")), (200, 404));
    assert!(!changed.text.contains("was deleted in the XWiki"), "{}", changed.text);
    clean(&space, "Pics");
}
