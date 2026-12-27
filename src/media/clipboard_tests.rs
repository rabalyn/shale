use super::*;
use eframe::egui::{Color32, Modifiers};

fn key(key: Key, pressed: bool, command: bool) -> Event {
    Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: if command { Modifiers::COMMAND } else { Modifiers::NONE } }
}

fn raw(events: Vec<Event>) -> RawInput {
    RawInput { events, ..Default::default() }
}

fn reader() -> Reader {
    Reader { files: || vec![PathBuf::from("a.png")], picture: || None }
}

fn picture_reader() -> Reader {
    Reader { files: Vec::new, picture: || Some(Ok(ColorImage::filled([1, 1], Color32::RED))) }
}

#[test]
fn media_033_a_release_of_ctrl_v_without_a_press_is_a_paste() {
    let ctx = Context::default();
    let mut watch = Watch::default();
    // egui-winit swallowed the press: only the release arrives
    let mut frame = raw(vec![key(Key::V, false, true)]);
    assert_eq!(watch.arrive(&ctx, &mut frame, &reader()), None);
    assert_eq!(claim_files(&ctx), Some(vec![PathBuf::from("a.png")]));
    assert_eq!(claim_files(&ctx), None, "taken once");
}

#[test]
fn media_033_a_released_key_of_a_seen_press_or_without_ctrl_is_no_paste() {
    for events in [vec![key(Key::V, true, true), key(Key::V, false, true)], vec![key(Key::V, false, false)]] {
        let ctx = Context::default();
        let mut watch = Watch::default();
        assert_eq!(watch.arrive(&ctx, &mut raw(events), &reader()), None);
        assert_eq!(claim_files(&ctx), None);
    }
}

#[test]
fn media_033_the_text_paste_of_the_press_is_not_taken_a_second_time_at_the_release() {
    let ctx = Context::default();
    let mut watch = Watch::default();
    let none = Reader::none();
    assert_eq!(watch.arrive(&ctx, &mut raw(vec![Event::Paste("x".into())]), &none), None);
    assert_eq!(watch.arrive(&ctx, &mut raw(vec![key(Key::V, false, true)]), &none), None, "no message");
}

#[test]
fn media_033_ctrl_let_go_before_v_is_still_a_paste() {
    let ctx = Context::default();
    let mut watch = Watch::default();
    watch.arrive(&ctx, &mut raw(vec![Event::ModifiersChanged(Modifiers::COMMAND)]), &reader());
    watch.arrive(&ctx, &mut raw(vec![Event::ModifiersChanged(Modifiers::NONE), key(Key::V, false, false)]), &reader());
    assert!(claim_files(&ctx).is_some());
}

#[test]
fn media_033_files_win_over_the_text_that_comes_with_them() {
    let ctx = Context::default();
    let mut watch = Watch::default();
    // the macOS Finder puts the bare file name beside the file
    let mut frame = raw(vec![Event::Paste("a.png".into())]);
    watch.arrive(&ctx, &mut frame, &reader());
    ctx.input_mut(|i| i.events = frame.events.clone());
    assert!(matches!(claim(&ctx, || None), Some(Claim::Files(f)) if f.len() == 1));
    assert!(ctx.input(|i| i.events.is_empty()), "the name is not pasted as text too");
}

#[test]
fn media_033_a_picture_is_read_when_there_are_no_files() {
    let ctx = Context::default();
    let mut frame = raw(vec![key(Key::V, false, true)]);
    assert_eq!(Watch::default().arrive(&ctx, &mut frame, &picture_reader()), None);
    assert!(frame.events.iter().any(|e| matches!(e, Event::PasteImage(_))));
}

#[test]
fn media_033_a_paste_with_nothing_to_paste_says_so() {
    let ctx = Context::default();
    let said = Watch::default().arrive(&ctx, &mut raw(vec![key(Key::V, false, true)]), &Reader::none());
    assert_eq!(said, Some(NOTHING.to_string()));
}

#[test]
fn media_033_a_menu_paste_counts_without_a_key_and_without_an_event() {
    let ctx = Context::default();
    let mut watch = Watch::default();
    request_paste(&ctx);
    watch.arrive(&ctx, &mut raw(vec![]), &reader());
    assert_eq!(claim_files(&ctx), None, "egui's answer is not due yet");
    watch.arrive(&ctx, &mut raw(vec![]), &reader());
    assert!(claim_files(&ctx).is_some());
    // and only once
    assert_eq!(watch.arrive(&ctx, &mut raw(vec![]), &reader()), None);
    assert_eq!(claim_files(&ctx), None);
}

// spec: MEDIA-033
#[test]
fn media_033_a_requested_paste_is_answered_once() {
    // eframe's order: the frame after the request has no event, the one after that has egui's answer
    let png = || Event::PasteImage(Arc::new(ColorImage::filled([1, 1], Color32::BLUE)));
    let cases: [(&str, Reader, Option<Event>); 4] = [("text", Reader::none(), Some(Event::Paste("x".into()))), ("picture", picture_reader(), Some(png())), ("a picture egui cannot read", picture_reader(), None), ("files", reader(), None)];
    for (what, reader, answer) in cases {
        let ctx = Context::default();
        let mut watch = Watch::default();
        request_paste(&ctx);
        let (mut pastes, mut files) = (0, 0);
        let frames = [vec![], answer.into_iter().collect(), vec![], vec![]];
        for events in frames {
            let mut frame = raw(events);
            assert_eq!(watch.arrive(&ctx, &mut frame, &reader), None, "{what}: something was there to paste");
            pastes += frame.events.iter().filter(|e| matches!(e, Event::Paste(_) | Event::PasteImage(_))).count();
            files += usize::from(claim_files(&ctx).is_some());
        }
        assert_eq!((pastes, files), if what == "files" { (0, 1) } else { (1, 0) }, "{what}: one key press pastes once");
    }
}

// spec: MEDIA-033
#[test]
fn media_033_a_requested_paste_of_an_empty_clipboard_says_so_once() {
    let ctx = Context::default();
    let mut watch = Watch::default();
    request_paste(&ctx);
    let said: Vec<_> = (0..4).filter_map(|_| watch.arrive(&ctx, &mut raw(vec![]), &Reader::none())).collect();
    assert_eq!(said, [NOTHING.to_string()]);
}

#[test]
fn media_033_files_nobody_takes_are_named_at_the_end_of_the_frame() {
    let ctx = Context::default();
    offer(&ctx, vec![PathBuf::from("a")], false);
    assert!(end_frame(&ctx).is_some());
    assert!(end_frame(&ctx).is_none());
    offer(&ctx, vec![PathBuf::from("a")], false);
    claim_files(&ctx);
    assert!(end_frame(&ctx).is_none());
}

// spec: MEDIA-033
#[test]
fn media_033_text_is_never_read_as_a_list_of_files() {
    let uri = crate::media::intake::file_uri(&std::env::temp_dir().join("id_rsa"));
    let text = format!("x-special/nautilus-clipboard\ncopy\n{uri}\n");
    let ctx = Context::default();
    let mut frame = raw(vec![Event::Paste(text.clone())]);
    assert_eq!(Watch::default().arrive(&ctx, &mut frame, &Reader::none()), None);
    assert_eq!(claim_files(&ctx), None);
    assert_eq!(frame.events, vec![Event::Paste(text)]);
}

#[test]
fn media_033_a_png_of_the_clipboard_is_decoded_pixel_for_pixel() {
    let img = ColorImage::filled([3, 2], Color32::from_rgb(1, 2, 3));
    let png = crate::media::png_bytes(&img).unwrap();
    assert_eq!(crate::media::image_of_png(&png), Ok(img));
    assert!(crate::media::image_of_png(b"not a picture").is_err());
}

/// The real clipboard of the system: on Windows and macOS in the normal run; on Linux only for `scripts/clipboard-test.sh`, which starts a
/// private display (DEV-053). One test, so that nothing else of this binary writes the clipboard at the same time.
// spec: MEDIA-033, DEV-053
#[test]
fn media_033_the_real_clipboard_gives_files_and_pictures() {
    if cfg!(target_os = "linux") && std::env::var_os("SHALE_CLIPBOARD_TEST").is_none() {
        eprintln!("skipped: run scripts/clipboard-test.sh (the clipboard of a desktop is never touched)");
        return;
    }
    let Ok(mut board) = arboard::Clipboard::new() else {
        eprintln!("skipped: there is no clipboard here");
        return;
    };
    let dir = test_dir::TestDir::new("clipboard-real");
    let files: Vec<PathBuf> = ["a b.png", "ü.pdf"].iter().map(|n| dir.join(n)).collect();
    files.iter().for_each(|f| std::fs::write(f, b"x").unwrap());
    if let Err(e) = board.set().file_list(&files) {
        eprintln!("skipped: the clipboard takes no files here: {e}");
        return;
    }
    let reader = Reader::system();
    let resolved = |f: &[PathBuf]| f.iter().map(|p| std::fs::canonicalize(p).unwrap()).collect::<Vec<_>>();
    // files only: no paste event, only the release of the key
    let ctx = Context::default();
    assert_eq!(Watch::default().arrive(&ctx, &mut raw(vec![key(Key::V, false, true)]), &reader), None);
    assert_eq!(resolved(&claim_files(&ctx).expect("the files of the clipboard")), resolved(&files));
    // a picture
    let pixels = [200u8, 10, 20, 255].repeat(6);
    board.set_image(arboard::ImageData { width: 3, height: 2, bytes: pixels.into() }).unwrap();
    assert!((reader.files)().is_empty(), "a picture is no file list");
    let got = (reader.picture)().expect("a picture").unwrap();
    assert_eq!((got.size, got.pixels[0]), ([3, 2], Color32::from_rgb(200, 10, 20)));
    #[cfg(target_os = "macos")]
    {
        only_a_png(&crate::media::png_bytes(&got).unwrap());
        assert_eq!((reader.picture)().expect("a picture that is only PNG").unwrap().size, [3, 2]);
    }
    // text is neither
    board.set_text("words").unwrap();
    assert!((reader.files)().is_empty() && (reader.picture)().is_none());
}

#[cfg(target_os = "macos")]
fn only_a_png(png: &[u8]) {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG};
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    // SAFETY: the type is a constant of AppKit that lives as long as the program
    assert!(board.setData_forType(Some(&objc2_foundation::NSData::with_bytes(png)), unsafe { NSPasteboardTypePNG }));
}
