//! The one module of the Matrix side that writes to a room (CHAT-501, #847, restating CHAT-100).
//!
//! Every call that sends a message, an attachment, a reply, an edit, a deletion, a reaction, a receipt, a typing
//! notice or a notification setting, or that retries or cancels a send, lives **here and nowhere else**, and is
//! reached only through a variant of [`crate::chat::ChatCommand`] that the window issues when the person acts in the
//! box, the confirmation or the menu. The rest of the chat (`chat_rt.rs`, `chat_sdk.rs`, `chat_map.rs`,
//! `chat_follow.rs`, `backend.rs`, the archive, the notification center) calls none of them; a test reads the sources
//! and says so (`chat_501_only_chat_send_calls_the_sdk_that_writes_and_the_other_files_call_none`).
//!
//! **The first real writer is a room's notification mode** (CHAT-530, #800): `set_notify_mode`. **Sending a message is
//! part 2a-1: a stub.** The command `Send` is refused by the real source: the box is off for a real account
//! (CHAT-502) and nothing reaches an SDK call, because the guards of the owner's condition (the undo window, the
//! encryption line, the trust of devices, CHAT-509 to CHAT-516) are part 2a-2. Each part adds its calls at the end
//! of this file and names them in `ALLOWED_HERE` of its test.

use crate::chat::composer::NOT_ENABLED;
use crate::chat::notify::NotifyMode;
use crate::chat::ChatUpdate;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::Client;

/// The real source's answer to `ChatCommand::Send` while sending is not built (part 2a-1): in words, to the person.
pub(super) fn refuse_send() -> ChatUpdate {
    ChatUpdate::Error(NOT_ENABLED.into())
}

/// The SDK's mode for the chat's (the other way of `chat_sdk::notify_mode`).
pub fn sdk_mode(mode: NotifyMode) -> RoomNotificationMode {
    match mode {
        NotifyMode::All => RoomNotificationMode::AllMessages,
        NotifyMode::Mentions => RoomNotificationMode::MentionsAndKeywordsOnly,
        NotifyMode::Mute => RoomNotificationMode::Mute,
    }
}

/// Change a room's notification mode (CHAT-530): the account's push rules for that room, nothing else. The window
/// learns of the new mode from the settings subscription (CHAT-170); the error says why in words.
pub async fn set_notify_mode(client: &Client, room: &str, mode: NotifyMode) -> Result<(), String> {
    let room_id = RoomId::parse(room).map_err(|_| "This is not the address of a room.".to_string())?;
    client.notification_settings().await.set_room_notification_mode(&room_id, sdk_mode(mode)).await.map_err(|e| format!("The notification setting could not be saved: {e}"))
}

#[cfg(test)]
mod tests {
    use super::super::chat_sdk::notify_mode;
    use super::*;
    use std::path::{Path, PathBuf};

    /// (A call is spelled with its opening bracket: the name of a setting such as `chat_typing_notices` is no call.)
    /// The calls and types that write to a room, send a receipt, a typing notice or a setting, or manage a send that
    /// is under way (CHAT-501's list, and what CHAT-100's test named before it).
    const WRITES: &[&str] = &[
        // messages and what goes with them
        "send_attachment(",
        "send_reply(",
        "send_gallery(",
        "send_location(",
        "send_queue(",
        "SendHandle",
        "unwedge(",
        "retry_send(",
        "edit_with_attachment(",
        "EditedContent",
        ".redact(",
        "toggle_reaction(",
        // receipts, typing, flags
        "send_single_receipt(",
        "send_multiple_receipts(",
        "mark_as_read(",
        "typing_notice(",
        "set_unread_flag(",
        "TimelineReadReceiptTracking::AllEvents",
        "TimelineReadReceiptTracking::MessageLikeEvents",
        // rooms, accounts, notification settings
        "join_room_by_id(",
        "create_room(",
        "invite_user(",
        "set_account_data(",
        "set_room_notification_mode(",
        "set_default_room_notification_mode(",
        "set_push_rule_enabled(",
        "unmute_room(",
        "add_keyword(",
        "remove_keyword(",
        "delete_user_defined_room_rules(",
        // identities
        "withdraw_verification(",
    ];

    /// What `chat_send.rs` itself may contain of [`WRITES`]: a room's notification mode (CHAT-530, the first writer). A part that builds a call adds it
    /// here, and the test then still says that no other file has it.
    const ALLOWED_HERE: &[&str] = &["set_room_notification_mode("];

    /// The code of a source: without its tests and without comment lines.
    fn code(source: &str) -> String {
        let end = source.find("#[cfg(test)]").unwrap_or(source.len());
        source[..end].lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
    }

    /// The `.rs` files below a folder of `src/`, except the files that are only tests.
    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let name = path.file_name().unwrap().to_string_lossy();
                if !(name == "tests.rs" || name.ends_with("_tests.rs")) {
                    out.push(path);
                }
            }
        }
    }

    // spec: CHAT-501, CHAT-100, CHAT-150, CHAT-170, CHAT-513
    #[test]
    fn chat_501_only_chat_send_calls_the_sdk_that_writes_and_the_other_files_call_none() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![];
        sources(&src.join("chat"), &mut files);
        sources(&src.join("matrix"), &mut files);
        assert!(files.len() > 30, "the chat's sources are read ({})", files.len());
        let this = src.join("matrix").join("chat_send.rs");
        let mut seen_this = false;
        for path in files {
            let name = path.strip_prefix(&src).unwrap().display().to_string();
            let text = std::fs::read_to_string(&path).unwrap();
            let code = code(&text);
            if path == this {
                seen_this = true;
                for w in WRITES {
                    // (this file's own list and its test are after `#[cfg(test)]`, which `code` drops)
                    assert!(!code.contains(w) || ALLOWED_HERE.contains(w), "{name} has {w}, which is not in ALLOWED_HERE");
                }
                continue;
            }
            for w in WRITES {
                assert!(!code.contains(w), "{name} uses {w}: only matrix/chat_send.rs writes to a room (CHAT-501)");
            }
            // the command that sends is made by the window, and is matched by the real source's runtime: not issued by
            // the sources of the chat's reading, the archive or the notification center
            let reads = ["matrix/chat_sdk.rs", "matrix/chat_map.rs", "matrix/chat_follow.rs", "matrix/backend.rs", "chat/backend.rs", "chat/notify.rs", "chat/rooms.rs", "chat/timeline.rs"];
            let norm = name.replace('\\', "/");
            if reads.contains(&norm.as_str()) || norm.starts_with("chat/archive/") {
                assert!(!code.contains("ChatCommand::Send"), "{name} names ChatCommand::Send: the window issues it (CHAT-501, CHAT-513)");
            }
        }
        assert!(seen_this, "chat_send.rs is among the files");
        // the real source's receipts stay off (CHAT-100; CHAT-517 makes them a setting later)
        assert!(code(include_str!("chat_rt.rs")).contains("TimelineReadReceiptTracking::Disabled"), "the timelines track no read receipts, so the SDK sends none");
    }

    // spec: CHAT-501
    #[test]
    fn chat_501_the_real_source_refuses_a_send_in_words() {
        assert_eq!(refuse_send(), ChatUpdate::Error("Sending is not enabled in this build.".into()));
    }

    // spec: CHAT-530, CHAT-174
    #[test]
    fn chat_530_each_mode_is_the_sdks_room_notification_mode() {
        assert_eq!(sdk_mode(NotifyMode::All), RoomNotificationMode::AllMessages);
        assert_eq!(sdk_mode(NotifyMode::Mentions), RoomNotificationMode::MentionsAndKeywordsOnly);
        assert_eq!(sdk_mode(NotifyMode::Mute), RoomNotificationMode::Mute);
        for mode in [NotifyMode::All, NotifyMode::Mentions, NotifyMode::Mute] {
            assert_eq!(notify_mode(sdk_mode(mode)), mode, "what is written is what is read back");
        }
    }

    // spec: CHAT-530, CHAT-501
    #[test]
    fn chat_530_the_call_is_this_modules_alone_and_the_runtime_reaches_it_through_the_command() {
        assert!(code(include_str!("chat_send.rs")).contains(".set_room_notification_mode("));
        let rt = code(include_str!("chat_rt.rs"));
        assert!(!rt.contains("set_room_notification_mode"), "chat_rt.rs does not write itself");
        assert!(rt.contains("ChatCommand::SetNotifyMode") && rt.contains("chat_send::set_notify_mode"), "the command is the way in");
    }

    // spec: CHAT-530
    #[test]
    fn chat_530_an_address_that_is_no_room_is_an_error_in_words_before_any_call() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_time().build().expect("a runtime");
        let why = rt.block_on(async {
            let client = Client::builder().homeserver_url("http://127.0.0.1:9").build().await.expect("a client without a session");
            set_notify_mode(&client, "not a room", NotifyMode::Mute).await.unwrap_err()
        });
        assert_eq!(why, "This is not the address of a room.");
    }
}
