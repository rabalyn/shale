//! A vault file opened with the system's program asks first unless its type is on the list (headless): SEC-090.

use super::drops_tests::W;
use super::{Action, Modal};
use std::path::PathBuf;

// spec: SEC-090
#[test]
fn sec_090_a_vault_file_of_an_unlisted_type_asks_first_and_nothing_opens_without_the_yes() {
    let fake = crate::opener::FakeXdgOpen::install();
    let mut w = W::with_files("open-unlisted", &[("scan.pdf", "x"), ("old report.doc", "x"), ("setup.pyz", "x")]);
    // a document opens at once, with no question
    w.app.actions.push(Action::OpenInProgram(PathBuf::from("scan.pdf")));
    w.frames(3);
    assert!(w.app.modal.is_none());
    assert_eq!(fake.calls(1).len(), 1);
    // an unlisted type asks, names the file and its type, and nothing opens
    w.app.actions.push(Action::OpenInProgram(PathBuf::from("old report.doc")));
    w.frames(3);
    match &w.app.modal {
        Some(Modal::OpenUnlisted { path, question }) => {
            assert_eq!(path.file_name().unwrap(), "old report.doc");
            assert!(question.contains("old report.doc") && question.contains("“.doc” file"), "{question}");
        }
        _ => panic!("the question is not shown"),
    }
    assert_eq!(fake.recorded().len(), 1, "not opened before the answer");
    // the answer is not remembered: closing the question opens nothing, and the next try asks again
    w.app.modal = None;
    w.frames(2);
    assert_eq!(fake.recorded().len(), 1);
    w.app.actions.push(Action::OpenInProgram(PathBuf::from("old report.doc")));
    w.frames(3);
    assert!(matches!(w.app.modal, Some(Modal::OpenUnlisted { .. })), "asks every time");
    // a program type is refused with no question
    w.app.modal = None;
    w.app.actions.push(Action::OpenInProgram(PathBuf::from("setup.pyz")));
    w.frames(3);
    assert!(w.app.modal.is_none(), "a program is never offered");
    assert_eq!(fake.recorded().len(), 1);
    // the yes opens it
    let abs = w.app.vault.as_ref().unwrap().root.join("old report.doc");
    w.app.open_in_program_asked(&abs);
    assert_eq!(fake.calls(2).len(), 2);
}
