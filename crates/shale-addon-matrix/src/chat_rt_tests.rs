//! The status line of a failed sync says why (#1360, EXT-285), without a server: `sync_state` is a function of the two services' states.

use crate::chat_rt::sync_state;
use crate::model::SyncState;
use matrix_sdk_ui::room_list_service::State as ListState;
use matrix_sdk_ui::sync_service::State as SyncServiceState;

fn failed() -> ListState {
    ListState::Error { from: Box::new(ListState::Running) }
}

// spec: EXT-285
#[test]
fn ext_285_a_failed_room_list_carries_the_reason_of_the_sdk() {
    let state = sync_state(&SyncServiceState::Running, &failed(), Some("Http(502 Bad Gateway)"));
    assert_eq!(state, SyncState::Error("the room list could not be synced: Http(502 Bad Gateway)".into()));
}

// spec: EXT-285
#[test]
fn ext_285_a_failed_room_list_without_a_reason_names_the_state_it_failed_in() {
    let SyncState::Error(why) = sync_state(&SyncServiceState::Running, &failed(), None) else { panic!("an error state") };
    assert!(why.starts_with("the room list could not be synced"), "{why}");
    assert!(why.contains("Running"), "{why}");
}

// spec: EXT-285
#[test]
fn ext_285_the_other_states_keep_their_words() {
    assert_eq!(sync_state(&SyncServiceState::Running, &ListState::Running, Some("old")), SyncState::Syncing);
    assert_eq!(sync_state(&SyncServiceState::Offline, &failed(), None), SyncState::Error("the server cannot be reached; trying again".into()));
    assert_eq!(sync_state(&SyncServiceState::Idle, &ListState::Init, None), SyncState::Offline);
}

// spec: EXT-165, #1532
#[test]
fn ext_165_an_outcome_carries_the_number_of_its_command_and_one_without_a_number_is_bare() {
    // to fail: return `update` unchanged for a tag with a number or an ID in `numbered`
    use crate::chat_rt::numbered;
    use crate::model::{ChatUpdate, Tag};
    let queued = || ChatUpdate::Queued { room: "!r:x".into() };
    assert_eq!(format!("{:?}", numbered(Tag::default(), queued())), format!("{:?}", queued()));
    match numbered(Tag::connection(9), queued()) {
        ChatUpdate::Outcome { tag, update } => assert_eq!((tag, format!("{update:?}")), (Tag::connection(9), format!("{:?}", queued()))),
        other => panic!("{other:?}"),
    }
    // the ID of the message (EXT-340) alone makes an outcome too, and comes back with the number
    let both = Tag { connection: Some(2), send_id: Some("0123456789abcdef0123456789abcdef".into()) };
    assert!(matches!(numbered(Tag { connection: None, send_id: both.send_id.clone() }, queued()), ChatUpdate::Outcome { tag, .. } if tag.send_id == both.send_id && tag.connection.is_none()));
    assert!(matches!(numbered(both.clone(), queued()), ChatUpdate::Outcome { tag, .. } if tag == both));
}
