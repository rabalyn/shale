//! What stays with the writer, drawn headless (CHAT-570, #1480): the line under the buttons that says why nothing is sent (or how many private
//! parts stay), Send and the send key that do nothing in doubt, and a linked file that opens no dialog for a text in doubt.

use super::files::{attaching, resolve_links, writes};
use super::*;

// spec: CHAT-570, CHAT-505, #1480
#[test]
fn chat_570_a_box_in_doubt_says_why_and_neither_send_nor_the_key_sends_and_a_closed_comment_is_sent_without_its_text() {
    let (mut h, s) = written("chat-570-doubt", Encryption::Encrypted, "50 %% x\n%%SECRET%%");
    let chat = h.chat.clone().unwrap();
    // the line names the sign and the line, not the text; no preview is drawn of it
    assert!(h.has_part("Not sent: the “%%” in line "), "{:?}", h.text);
    assert!(h.rect("composer-private-doubt").is_some() && h.rect("composer-private").is_none());
    assert!(h.rect("composer-preview").is_none(), "no preview of a text in doubt");
    // Send does nothing, and neither does the key (it is taken, so it adds no line either)
    h.click("composer-send");
    h.click("composer");
    tap(&mut h, egui::Key::Enter, ctrl());
    h.settle_box();
    assert!(sent_texts(&s).is_empty() && h.st.hold.is_empty(), "{:?}", sent_texts(&s));
    assert_eq!(h.st.composer.text(&chat), "50 %% x\n%%SECRET%%", "the text stays in the box");
    // the comments are closed: the quiet line counts them, the preview is back, and Send sends the text without them
    h.st.composer.draft(&chat).text = "ok %%SECRET%% and <!-- SECRET -->".into();
    h.settle_box();
    assert!(h.has_part("2 private parts stay here and are not sent."), "{:?}", h.text);
    assert!(h.rect("composer-private").is_some() && h.rect("composer-private-doubt").is_none() && !h.has_part("Not sent:"));
    assert!(h.rect("composer-preview").is_some());
    h.click("composer-send");
    h.settle("the message", |_| !sent_texts(&s).is_empty());
    assert_eq!(sent_texts(&s), ["ok  and"]);
    assert_eq!(h.st.composer.text(&chat), "");
    // the key sends it as well
    h.st.composer.draft(&chat).text = "two <!-- SECRET -->".into();
    h.settle_box();
    assert!(h.has_part("1 private part stays here and is not sent."), "{:?}", h.text);
    h.click("composer");
    tap(&mut h, egui::Key::Enter, ctrl());
    h.settle("the second message", |_| sent_texts(&s).len() == 2);
    assert_eq!(sent_texts(&s), ["ok  and", "two"]);
    assert!(sent_texts(&s).iter().all(|t| !t.contains("SECRET")));
}

// spec: CHAT-570, CHAT-524, #1480
#[test]
fn chat_570_a_linked_file_in_a_text_that_is_in_doubt_opens_no_dialog_and_a_link_in_a_comment_is_no_chip() {
    // `%[[A.txt]]%` is `%%` once the link is a file: nothing is sent and no dialog opens
    let (mut h, s) = attaching("chat-570-file", Encryption::Encrypted, &[("A.txt", b"alpha")], "%[[A.txt]]%");
    let chat = h.chat.clone().unwrap();
    assert!(h.rect("attach-chip:0").is_some(), "{:?}", h.text);
    assert!(h.has_part("Not sent: the “%%” in line "), "{:?}", h.text);
    h.click("composer-send");
    h.click("composer");
    tap(&mut h, egui::Key::Enter, ctrl());
    for _ in 0..5 {
        h.frame(vec![]);
    }
    assert!(h.st.files.front().is_none() && !h.has_part("File: ") && writes(&s).is_empty(), "{:?}", h.text);
    assert_eq!(h.st.composer.text(&chat), "%[[A.txt]]%", "the box keeps its text");
    // a link that stands in a comment is no chip
    h.st.composer.draft(&chat).text = "see %%[[A.txt]]%% and <!-- ![[A.txt]] -->".into();
    resolve_links(&mut h);
    assert!(h.rect("attach-chip:0").is_none(), "{:?}", h.text);
    // the comment closed beside a live link: the dialog of the file opens, and the line counts the comment
    h.st.composer.draft(&chat).text = "ok %%SECRET%% [[A.txt]]".into();
    resolve_links(&mut h);
    assert!(h.has_part("1 private part stays here and is not sent."), "{:?}", h.text);
    h.click("composer-send");
    h.settle("the dialog of the file", |h| h.st.files.front().is_some());
    assert!(writes(&s).is_empty(), "nothing leaves before the answer");
}
