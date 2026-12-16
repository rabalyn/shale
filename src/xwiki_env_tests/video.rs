//! An embedded video is a player on the page, against the real stock XWiki of `tests/xwiki-env/` (XWIKI-146, #1195): a note with a video alone on its line and one in
//! a line of text, each with a label, is pushed with the file, the rendered page is read as a browser gets it, and the path the player names is downloaded. Run with the filter `xwiki_env`
//! (the parent module's). What the visual editor keeps of the macro is proved by the media note of `editor.rs`.

use super::{account, call, Rig, ADMIN, PORT, USER};
use shale_addon_xwiki::names::PageRef;

const SPACE: &str = "ShaleEnvVideo";

fn clean(note: &str) {
    for names in [vec![SPACE.to_string(), note.to_string()], vec![SPACE.to_string()]] {
        call(&account(ADMIN), "DELETE", &format!("/wikis/xwiki{}", PageRef(names).rest_path()), "");
    }
}

// spec: XWIKI-146
#[test]
#[ignore = "needs tests/xwiki-env/xwiki-env.sh up"]
fn xwiki_146_a_pushed_video_embed_renders_as_a_player_whose_source_downloads_the_pushed_bytes() {
    crate::env_lock::hold(); // the machine-wide lock of the podman stacks (DEV-034)
    clean("Clips");
    // made-up bytes: the stack stores them and never looks at them
    let bytes: &[u8] = b"NOT-REALLY-A-VIDEO-0123456789";
    let note = "# Clips\n\n![[clip.mp4|A clip]]\n\n![[clip.mp4|Both label]]\n*Written line*\n\nA line with ![[clip.mp4|Inline label|320]] in it.\n";
    let rig = Rig::new("video", SPACE, "basic", "", &[("Clips.md", note.as_bytes()), ("clip.mp4", bytes)]);
    rig.secret("password", USER.1);
    let pushed = rig.publish(&[]).unwrap();
    assert_eq!((Rig::count(&pushed, "created"), Rig::count(&pushed, "refused"), Rig::count(&pushed, "failed")), (1, 0, 0), "{}", pushed.text);
    // the page as a reader gets it
    let view = format!("http://127.0.0.1:{PORT}/bin/view/{SPACE}/Clips/");
    let shown = crate::http_curl::request_with("GET", &view, &[], "", &account(USER)).unwrap();
    assert_eq!(shown.status, 200, "{view}");
    let source = format!("/bin/download/{SPACE}/Clips/WebHome/clip.mp4");
    assert!(!shown.body.contains("xwikirenderingerror"), "a macro error on the page: {}", shown.body);
    assert_eq!(shown.body.matches("<video").count(), 3, "all three videos are players: {}", shown.body);
    let video = &shown.body[shown.body.find("<video").unwrap()..];
    let tag = &video[..video.find('>').unwrap()];
    assert!(tag.contains("controls"), "the player has its controls: {tag}");
    assert!(shown.body.contains(&format!("src=\"{source}\"")), "the source is the root-relative download path: {}", shown.body);
    assert!(shown.body.contains("width=\"320\""), "the width of the embed: {}", shown.body);
    // the label of an embed is its caption: in italics below the player of a video alone on its line, after the player in a line of text, and never inside the player (XWIKI-146)
    assert!(shown.body.contains("<em>A clip</em>") && shown.body.contains("<em>Inline label</em>"), "both labels are shown in italics: {}", shown.body);
    assert_eq!((shown.body.matches("A clip").count(), shown.body.matches("Inline label").count()), (1, 1), "each label once, not in the player: {}", shown.body);
    // a label and another written caption stay on two lines: a hard line break between them, not a space (XWIKI-146, XWIKI-086)
    let after = &shown.body[shown.body.find("<em>Both label</em>").expect("the label of the second video") + "<em>Both label</em>".len()..];
    let after: String = after.split_whitespace().collect();
    assert!(after.starts_with("<br/><em>Writtenline</em>") || after.starts_with("<br><em>Writtenline</em>"), "a line break between the two captions: {}", shown.body);
    assert_eq!((shown.body.matches("Both label").count(), shown.body.matches("Written line").count()), (1, 1), "{}", shown.body);
    // the path is a download of the pushed bytes
    let url = format!("http://127.0.0.1:{PORT}{source}");
    let got = crate::http_curl::request_bytes("GET", &url, &[], "", &account(USER), 8 << 20).unwrap();
    assert_eq!((got.status, got.body.as_slice()), (200, bytes), "{url}");
    clean("Clips");
}
