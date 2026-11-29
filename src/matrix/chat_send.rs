//! Where the chat writes (CHAT-501, #847): every call of the SDK that changes something on the server lives in this
//! module and is reached only through a `ChatCommand`. Today: a room's notification mode (CHAT-530, #800).

use crate::chat::notify::NotifyMode;
use matrix_sdk::notification_settings::RoomNotificationMode;
use matrix_sdk::ruma::RoomId;
use matrix_sdk::Client;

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

    // spec: CHAT-530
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
        let code = |s: &str| s[..s.find("#[cfg(test)]").unwrap_or(s.len())].lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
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
