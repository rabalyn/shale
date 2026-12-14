//! The status line of a failed sync says why (#1360, EXT-290), without a server: `sync_state` is a function of the two services' states.

use crate::chat_rt::sync_state;
use crate::model::SyncState;
use matrix_sdk_ui::room_list_service::State as ListState;
use matrix_sdk_ui::sync_service::State as SyncServiceState;

fn failed() -> ListState {
    ListState::Error { from: Box::new(ListState::Running) }
}

// spec: EXT-290
#[test]
fn ext_290_a_failed_room_list_carries_the_reason_of_the_sdk() {
    let state = sync_state(&SyncServiceState::Running, &failed(), Some("Http(502 Bad Gateway)"));
    assert_eq!(state, SyncState::Error("the room list could not be synced: Http(502 Bad Gateway)".into()));
}

// spec: EXT-290
#[test]
fn ext_290_a_failed_room_list_without_a_reason_names_the_state_it_failed_in() {
    let SyncState::Error(why) = sync_state(&SyncServiceState::Running, &failed(), None) else { panic!("an error state") };
    assert!(why.starts_with("the room list could not be synced"), "{why}");
    assert!(why.contains("Running"), "{why}");
}

// spec: EXT-290
#[test]
fn ext_290_the_other_states_keep_their_words() {
    assert_eq!(sync_state(&SyncServiceState::Running, &ListState::Running, Some("old")), SyncState::Syncing);
    assert_eq!(sync_state(&SyncServiceState::Offline, &failed(), None), SyncState::Error("the server cannot be reached; trying again".into()));
    assert_eq!(sync_state(&SyncServiceState::Idle, &ListState::Init, None), SyncState::Offline);
}
