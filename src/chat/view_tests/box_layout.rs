//! The input box's chip line and its size, drawn headless (CHAT-546, CHAT-547, #1298): typing into a box that has a linked file
//! never takes its chips away for a frame, and a long text wraps at the box's width and grows the box up to six rows.

use super::files::attaching;
use super::*;

/// A box with this text in it and the keyboard, over a vault folder with these files; its frames stand still.
fn focused(tag: &str, files: &[(&str, &[u8])], text: &str) -> H {
    let (mut h, _script) = attaching(tag, Encryption::Encrypted, files, text);
    h.click("composer");
    h.settle_box();
    h
}

/// Type `typed` in one frame and let the box find its size.
fn type_in(h: &mut H, typed: &str) {
    h.frame(vec![Event::Text(typed.into())]);
    h.settle_box();
    h.settle_box();
}

/// The height of the visible box (the scroll area around the field).
fn box_height(h: &H) -> f32 {
    h.rect("composer-box").expect("the box is drawn").height()
}

// spec: CHAT-546
#[test]
fn chat_546_typing_into_a_box_with_a_linked_file_keeps_its_chips_and_its_height_in_every_frame() {
    let mut h = focused("chat-546-chips", &[("A.txt", b"alpha")], "see [[A.txt]] and ");
    let chat = h.chat.clone().unwrap();
    assert!(h.rect("attach-chip:0").is_some(), "{:?}", h.text);
    let (send, height) = (h.rect("composer-send").unwrap(), box_height(&h));
    // one key per frame, with nothing but the frame in between (the test does not resolve the links for the box: the box does)
    for (i, c) in "abc def ghi".chars().enumerate() {
        h.frame(vec![Event::Text(c.to_string())]);
        assert!(h.rect("attach-chip:0").is_some() && h.has_part("📎 A.txt · file · 5 bytes"), "no chip in the frame of key {i}: {:?}", h.text);
        assert_eq!(h.rect("composer-send").unwrap(), send, "the box moved in the frame of key {i}");
        assert_eq!(box_height(&h), height);
        assert_eq!(h.st.composer.links(&chat).len(), 1, "the links of the text as it is now, in the frame of key {i}");
    }
    assert_eq!(h.st.composer.text(&chat), "see [[A.txt]] and abc def ghi");
    // what is sent stays strict: a text the links were not resolved for gives no file, and no cross acts on a stale chip
    h.st.composer.draft(&chat).text.push('!');
    assert!(h.st.composer.candidates(&chat).is_empty());
    h.st.composer.remove_link(&chat, 0);
    assert_eq!(h.st.composer.text(&chat), "see [[A.txt]] and abc def ghi!", "the cross of a chip of another text takes nothing out");
    // the next frame resolves it, and the cross then takes the link out of the text it was resolved for
    h.frame(vec![]);
    assert_eq!(h.st.composer.candidates(&chat).len(), 1);
    h.click("attach-chip-remove:0");
    assert_eq!(h.st.composer.text(&chat), "see  and abc def ghi!");
}

// spec: CHAT-547
#[test]
fn chat_547_a_long_line_wraps_at_the_width_of_the_box_and_the_box_grows_with_its_rows() {
    let mut h = focused("chat-547-wrap", &[], "");
    let panel_right = h.width;
    // (the empty box shows its hint: the height of one row is that of a field with one short word in it)
    type_in(&mut h, "word");
    let one_row = h.rect("composer").unwrap().height();
    // words: the line breaks between them
    type_in(&mut h, &" word".repeat(150));
    let field = h.rect("composer").unwrap();
    assert!(field.max.x <= panel_right && field.width() < h.width, "the field stays within the panel: {field:?} in {panel_right}");
    assert!(field.height() > one_row * 2.0, "the text is more than one row high: {} against {one_row}", field.height());
    // one word without a space (a link) breaks at the width, too
    let mut h = focused("chat-547-word", &[], "");
    type_in(&mut h, &"x".repeat(1500));
    let field = h.rect("composer").unwrap();
    assert!(field.max.x <= panel_right, "{field:?}");
    assert!(field.height() > one_row * 2.0, "{field:?}");
}

// spec: CHAT-547, CHAT-502
#[test]
fn chat_547_the_box_stops_growing_at_six_rows_and_scrolls() {
    let mut h = focused("chat-547-six", &[], "");
    type_in(&mut h, "word");
    let one_row = box_height(&h);
    type_in(&mut h, &" word".repeat(400));
    let (full, field) = (box_height(&h), h.rect("composer").unwrap().height());
    assert!(full > one_row + 10.0 && field > full, "more rows than the box shows: box {full}, text {field}");
    // twice the text: the box is as high as before, the text behind it is higher
    type_in(&mut h, &" word".repeat(400));
    assert_eq!(box_height(&h), full, "six rows at most");
    assert!(h.rect("composer").unwrap().height() > field);
    // hard lines are rows too, and stop at the same height
    let mut h = focused("chat-547-lines", &[], "");
    let chat = h.chat.clone().unwrap();
    h.st.composer.draft(&chat).text = "line\n".repeat(30);
    h.settle_box();
    h.settle_box();
    assert_eq!(box_height(&h), full, "30 lines are as high as wrapped ones");
}

/// A frame of the view as the window draws it with a pane at its right edge and a tab bar or header that is wider than the
/// pane (it makes egui widen the Ui of the tab): the view gets what `layout::body_rect` and `in_rect` give it. The left edge
/// of the pane.
fn frame_beside_a_pane(h: &mut H, events: Vec<Event>) -> f32 {
    h.t += 0.05;
    h.st.clock = h.t;
    h.st.poll();
    h.st.tick_hold();
    h.st.tick_files();
    let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(h.width, 4000.0))), time: Some(h.t), events, ..Default::default() };
    let tab = TabCtx { chat: h.chat.clone(), vault: h.vault.as_ref(), account_attachments: h.account_attachments, links: Default::default() };
    let mut pane_left = 0.0;
    let mut out = h.ctx.run_ui(raw, |ui| {
        let pane = egui::Panel::right("test-pane").exact_size(515.0).resizable(false).show(ui, |_| {});
        pane_left = pane.response.rect.min.x;
        egui::CentralPanel::default().show(ui, |ui| {
            let full = ui.max_rect();
            ui.expand_to_include_x(full.max.x + 600.0);
            let body = crate::layout::body_rect(ui, full);
            crate::layout::in_rect(ui, body, |ui| drop(view::show(ui, &mut h.st, &h.entries, &tab)));
        });
    });
    // (the frame's texture changes are not painted here: they must not be dropped unhandled)
    out.textures_delta.clear();
    pane_left
}

// spec: CHAT-547
#[test]
fn chat_547_the_view_wraps_at_the_visible_width_when_a_pane_is_beside_it_and_the_tab_is_widened() {
    let mut h = H::demo("chat-547-pane", Some(DEV));
    let chat = h.chat.clone().unwrap();
    let mut pane_left = 0.0;
    for i in 0..60 {
        if i == 30 {
            h.st.composer.draft(&chat).text = "word ".repeat(300);
        }
        pane_left = frame_beside_a_pane(&mut h, vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    let items: Vec<Rect> = h.st.rects.iter().filter(|r| r.0.starts_with("item:")).map(|r| r.1).collect();
    assert!(!items.is_empty() && h.rect("composer").is_some(), "{:?}", h.st.rects.iter().map(|r| &r.0).collect::<Vec<_>>());
    for r in items.iter().chain(h.rect("composer").iter()).chain(h.rect("composer-box").iter()).chain(h.rect("composer-send").iter()) {
        assert!(r.max.x <= pane_left + 0.5, "{r:?} reaches under the pane at {pane_left}");
    }
    assert!(h.rect("composer").unwrap().height() > 40.0, "the long draft is wrapped into rows: {:?}", h.rect("composer"));
}

/// How many chips of files (attached or refused) were drawn in the last frame.
fn chips_drawn(h: &H) -> usize {
    h.st.rects.iter().filter(|r| r.0.starts_with("attach-chip:") || r.0.starts_with("attach-chip-refused:")).count()
}

/// The room's box with this text and a thread's box of the same room open beside it, over a vault with `A.txt`.
fn room_and_thread(tag: &str, text: &str) -> (H, super::composer::BoxRef) {
    let (mut h, s) = attaching(tag, Encryption::Encrypted, &[("A.txt", b"alpha")], text);
    let chat = h.chat.clone().unwrap();
    h.st.open_thread(&chat.account, "!a", "$theirs:x");
    let TimelineItem::Event(root) = text_event("$theirs:x", 71, "their words") else { unreachable!() };
    s.push(ChatUpdate::Timeline { id: TimelineId::thread("!a", "$theirs:x"), diffs: vec![TimelineDiff::Reset(vec![TimelineItem::Event(root)])] });
    h.settle("the thread's box", |h| h.rect("in-thread-composer").is_some());
    h.frame(vec![]);
    (h, super::composer::BoxRef::thread(&chat, "$theirs:x"))
}

// spec: CHAT-524
#[test]
fn chat_524_a_thread_box_shows_no_chips_of_the_rooms_draft_and_its_cross_edits_nothing() {
    let (mut h, thread) = room_and_thread("chat-524-thread-room-draft", "see [[A.txt]]");
    let chat = h.chat.clone().unwrap();
    // the room's chip is drawn once, for the room's box; the thread's box has no draft and draws none
    assert!(h.rect("attach-chip:0").is_some() && h.rect("in-thread-composer").is_some());
    assert_eq!(chips_drawn(&h), 1, "{:?}", h.text);
    assert_eq!(h.st.composer.links(&chat).len(), 1);
    assert!(h.st.composer.links(&thread).is_empty());
    // a cross aimed at the thread's box takes nothing out of the room's text
    h.st.composer.remove_link(&thread, 0);
    assert_eq!(h.st.composer.text(&chat), "see [[A.txt]]");
    assert_eq!(h.st.composer.links(&chat).len(), 1);
}

// spec: CHAT-524, CHAT-523
#[test]
fn chat_524_a_thread_box_with_a_link_of_its_own_shows_no_chip_and_the_link_goes_as_text() {
    let (mut h, thread) = room_and_thread("chat-524-thread-own-link", "");
    h.st.composer.draft(&thread).text = "see [[A.txt]]".into();
    h.frame(vec![]);
    h.frame(vec![]);
    assert_eq!(chips_drawn(&h), 0, "{:?}", h.text);
    assert!(h.st.composer.links(&thread).is_empty());
    // (the draft's links are resolved, but the box takes no file: they are the plain text of their names)
    assert!(h.st.composer.take(&thread).is_some_and(|t| t.message.is_some()));
}
