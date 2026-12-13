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
