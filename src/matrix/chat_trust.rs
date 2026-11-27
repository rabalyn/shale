//! The trust of the device on the Matrix thread (CHAT-300 to CHAT-319, #760): the devices of the account, the
//! verification with another device (SAS, seven pictures), the recovery key that unlocks secret storage and the key
//! backup, and the keys of old messages coming out of the backup. The SDK does all of the cryptography
//! (`client.encryption()`); this file only drives it and tells the window what happens, in the plain types of
//! `chat::trust`.
//!
//! What it writes to the server is what verification and the key backup need and nothing else: the verification's
//! own events, the signature of this device by the account's identity, and the reading of secret storage and the
//! backup. It never creates or resets cross-signing, secret storage or a backup (CHAT-300).
//!
//! The recovery key travels as a [`Secret`] and is dropped (wiped) as soon as the SDK has used it: it is not stored,
//! not logged and not in an error message (CHAT-305).

use super::chat_rt::{lock, ChatRt, Task};
use crate::chat::trust::{BackupStatus, DeviceRow, Emoji, Recover, Secret, TrustCmd, TrustUpdate, Verify};
use crate::chat::ChatUpdate;
use futures_util::StreamExt;
use matrix_sdk::encryption::backups::BackupState;
use matrix_sdk::encryption::recovery::RecoveryError;
use matrix_sdk::encryption::secret_storage::SecretStorageError;
use matrix_sdk::encryption::verification::{CancelInfo, SasState, SasVerification, Verification, VerificationRequest, VerificationRequestState};
use matrix_sdk::ruma::events::key::verification::cancel::CancelCode;
use matrix_sdk::ruma::events::key::verification::VerificationMethod;
use matrix_sdk::ruma::OwnedUserId;
use std::sync::Arc;

/// The verification that is going on (one at a time): its request, its comparison, the task that follows it and
/// what the window was told last.
#[derive(Default)]
pub(super) struct Flow {
    request: Option<VerificationRequest>,
    sas: Option<SasVerification>,
    task: Option<Task>,
    state: Verify,
}

impl Flow {
    /// A verification is going on and has not ended.
    fn running(&self) -> bool {
        self.state.active() && !self.state.finished()
    }
}

/// How the state of the key backup reads to the window.
pub(super) fn backup_of(state: BackupState) -> BackupStatus {
    match state {
        BackupState::Unknown => BackupStatus::Unknown,
        BackupState::Creating | BackupState::Enabling | BackupState::Resuming | BackupState::Disabling => BackupStatus::Busy,
        BackupState::Downloading => BackupStatus::Restoring,
        BackupState::Enabled => BackupStatus::On,
    }
}

/// Why a verification ended, in words: who stopped it and what the other side said.
pub(super) fn cancel_words(by_us: bool, code: &CancelCode, reason: &str) -> String {
    match code {
        CancelCode::User if by_us => "you cancelled it".to_string(),
        CancelCode::User => "the other device cancelled it".to_string(),
        CancelCode::MismatchedSas => "the pictures did not match, so nothing was verified. If you did not start this yourself, someone may be trying to get at your keys".to_string(),
        CancelCode::Timeout => "it took too long".to_string(),
        CancelCode::Accepted => "another of your devices already took the request".to_string(),
        _ if by_us => format!("this device stopped it ({reason})"),
        _ => format!("the other device stopped it ({reason})"),
    }
}

/// Why the recovery key did not work, in words. Nothing of what was typed is in them.
pub(super) fn recover_words(error: &RecoveryError) -> String {
    match error {
        RecoveryError::SecretStorage(SecretStorageError::SecretStorageKey(_)) => {
            "This is not the recovery key or passphrase of this account. Nothing was changed. Check it for a typing mistake (the key has groups of four letters and numbers).".to_string()
        }
        RecoveryError::SecretStorage(SecretStorageError::MissingKeyInfo { .. }) => "This account has no recovery key set up, so there is nothing to unlock with it. Verify this device with another device instead.".to_string(),
        RecoveryError::SecretStorage(SecretStorageError::InconsistentBackupDecryptionKey | SecretStorageError::MissingOrInvalidBackupDecryptionKey) => {
            "The recovery key is right, but it does not unlock the key backup that is on the server now (the backup was probably replaced). Older messages may stay unreadable.".to_string()
        }
        RecoveryError::BackupExistsOnServer => "A key backup exists on the server that this device could not join. Nothing was changed.".to_string(),
        other => format!("The recovery could not be finished: {other}. Try again."),
    }
}

/// The name a person knows a device by: its name and ID, or the ID.
fn device_label(name: Option<&str>, id: &str) -> String {
    DeviceRow { id: id.to_string(), name: name.unwrap_or_default().to_string(), verified: false, this: false }.label()
}

/// The devices as the window lists them: this one first, then by ID.
pub(super) fn sort_devices(rows: &mut [DeviceRow]) {
    rows.sort_by(|a, b| b.this.cmp(&a.this).then_with(|| a.id.cmp(&b.id)));
}

fn emoji_rows(emojis: [matrix_sdk::encryption::verification::Emoji; 7]) -> Vec<Emoji> {
    emojis.iter().map(|e| Emoji { symbol: e.symbol.to_string(), name: e.description.to_string() }).collect()
}

impl ChatRt {
    fn verify_state(&self, state: Verify) {
        lock(&self.flow).state = state.clone();
        self.tell(ChatUpdate::Trust(TrustUpdate::Verify(state)));
    }

    /// A command of the window about the account's trust. Each is a task of its own.
    pub(super) fn trust_command(self: &Arc<Self>, cmd: TrustCmd) {
        let rt = self.clone();
        tokio::spawn(async move { rt.trust_run(cmd).await });
    }

    async fn trust_run(self: Arc<Self>, cmd: TrustCmd) {
        match cmd {
            TrustCmd::ListDevices => self.list_devices().await,
            TrustCmd::Request { device } => self.request_verification(device).await,
            TrustCmd::Accept => {
                let request = lock(&self.flow).request.clone();
                if let Some(r) = request {
                    if let Err(e) = r.accept_with_methods(vec![VerificationMethod::SasV1]).await {
                        self.tell(ChatUpdate::Error(format!("The request could not be accepted: {e}")));
                    }
                }
            }
            TrustCmd::Confirm => {
                let sas = lock(&self.flow).sas.clone();
                if let Some(s) = sas {
                    if let Err(e) = s.confirm().await {
                        self.tell(ChatUpdate::Error(format!("The comparison could not be confirmed: {e}")));
                    }
                }
            }
            TrustCmd::Mismatch => {
                let sas = lock(&self.flow).sas.clone();
                if let Some(s) = sas {
                    if let Err(e) = s.mismatch().await {
                        self.tell(ChatUpdate::Error(format!("The verification could not be stopped: {e}")));
                    }
                }
            }
            TrustCmd::Cancel => self.cancel_flow().await,
            TrustCmd::Recover(secret) => self.recover(secret).await,
        }
    }

    /// Stop the verification (or decline the request); the window hears the end from the flow's own task.
    async fn cancel_flow(&self) {
        let (sas, request) = {
            let flow = lock(&self.flow);
            (flow.sas.clone(), flow.request.clone())
        };
        let result = match (sas, request) {
            (Some(s), _) => s.cancel().await,
            (None, Some(r)) => r.cancel().await,
            (None, None) => Ok(()),
        };
        if let Err(e) = result {
            self.tell(ChatUpdate::Error(format!("The verification could not be stopped: {e}")));
        }
    }

    /// The devices of the account with their trust (asked of the server first, so a device that joined lately is in it).
    async fn list_devices(&self) {
        let Some(own) = self.client.user_id().map(ToOwned::to_owned) else { return };
        let encryption = self.client.encryption();
        // the answer is only a refresh of what the store has: a failure is not worth telling
        let _ = encryption.request_user_identity(&own).await;
        let devices = match encryption.get_user_devices(&own).await {
            Ok(d) => d,
            Err(e) => return self.tell(ChatUpdate::Error(format!("The devices of the account could not be listed: {e}"))),
        };
        let me = self.client.device_id().map(ToOwned::to_owned);
        let mut rows: Vec<DeviceRow> =
            devices.devices().map(|d| DeviceRow { id: d.device_id().to_string(), name: d.display_name().unwrap_or_default().to_string(), verified: d.is_verified_with_cross_signing(), this: me.as_deref() == Some(d.device_id()) }).collect();
        sort_devices(&mut rows);
        self.tell(ChatUpdate::Trust(TrustUpdate::Devices(rows)));
    }

    /// Ask the other devices of the account (or one of them) to verify this one.
    async fn request_verification(self: &Arc<Self>, device: Option<String>) {
        if lock(&self.flow).running() {
            return self.tell(ChatUpdate::Error("A verification is going on already. Finish or cancel it first.".into()));
        }
        let Some(own) = self.client.user_id().map(ToOwned::to_owned) else { return };
        let encryption = self.client.encryption();
        let methods = vec![VerificationMethod::SasV1];
        let requested = match &device {
            Some(id) => match encryption.get_device(&own, id.as_str().into()).await {
                Ok(Some(d)) => d.request_verification_with_methods(methods).await.map_err(|e| e.to_string()),
                Ok(None) => Err("This device of the account is not known (any more).".to_string()),
                Err(e) => Err(e.to_string()),
            },
            None => match encryption.has_devices_to_verify_against().await {
                Ok(false) => Err("This account has no other device that can verify this one. Use the recovery key instead.".to_string()),
                Err(e) => Err(e.to_string()),
                Ok(true) => match encryption.request_user_identity(&own).await {
                    Ok(Some(identity)) => identity.request_verification_with_methods(methods).await.map_err(|e| e.to_string()),
                    Ok(None) => Err("This account has no cross-signing set up, so no device can verify another. Use the recovery key instead.".to_string()),
                    Err(e) => Err(e.to_string()),
                },
            },
        };
        match requested {
            Ok(request) => self.track(request),
            Err(why) => self.tell(ChatUpdate::Error(format!("The verification could not be started: {why}"))),
        }
    }

    /// A request of another device of the account arrived (CHAT-303); requests of other people are not answered here.
    pub(super) async fn incoming(self: &Arc<Self>, sender: OwnedUserId, flow_id: String) {
        if self.client.user_id() != Some(sender.as_ref()) {
            return;
        }
        if let Some(request) = self.client.encryption().get_verification_request(&sender, &flow_id).await {
            self.track(request);
        }
    }

    /// Follow a verification request to its end. One at a time: a second request while one is going on is declined.
    fn track(self: &Arc<Self>, request: VerificationRequest) {
        let mut flow = lock(&self.flow);
        if flow.running() {
            drop(flow);
            tokio::spawn(async move {
                let _ = request.cancel().await;
            });
            return;
        }
        flow.request = Some(request.clone());
        flow.sas = None;
        flow.state = Verify::Idle;
        flow.task = Some(Task(tokio::spawn(self.clone().follow(request))));
    }

    /// The states of the request, then of the comparison it turns into (#803). This runs as a task of its own until the
    /// request is done or cancelled, whatever happens to the command that began it. Once the request is ready, the other
    /// side gets a moment to start the comparison, then this device starts it itself (Element X accepts and waits for
    /// the requester, and a phone that requested may wait for this device); a start of the other side is followed at once.
    async fn follow(self: Arc<Self>, request: VerificationRequest) {
        let mut started = false;
        let mut start_at: Option<tokio::time::Instant> = None;
        let mut changes = request.changes();
        let mut state = Some(request.state());
        loop {
            if let Some(sdk) = state.take() {
                start_at = None;
                match req_step(req_of(&sdk), started) {
                    ReqStep::Tell(v) => self.verify_state(v),
                    ReqStep::TellThenStart { verify, after } => {
                        self.verify_state(verify);
                        start_at = Some(tokio::time::Instant::now() + after);
                    }
                    ReqStep::FollowSas => {
                        if let VerificationRequestState::Transitioned { verification: Verification::SasV1(sas) } = sdk {
                            return self.follow_sas(sas).await;
                        }
                    }
                    ReqStep::Verified => return self.verified().await,
                    ReqStep::Ended(v) => return self.verify_state(v),
                    ReqStep::Wait => {}
                }
            }
            let next = match start_at {
                Some(at) => match tokio::time::timeout_at(at, changes.next()).await {
                    Ok(next) => next,
                    Err(_) => {
                        start_at = None;
                        started = true;
                        self.start_comparison(&request).await;
                        continue;
                    }
                },
                None => changes.next().await,
            };
            match next {
                Some(next) => state = Some(next),
                None => return,
            }
        }
    }

    /// Start the comparison of the seven pictures on a ready request; the request's own changes tell what follows.
    async fn start_comparison(&self, request: &VerificationRequest) {
        match request.start_sas().await {
            Ok(Some(_)) => {}
            Ok(None) => {
                let _ = request.cancel().await;
                self.verify_state(Verify::Cancelled { reason: "the other device cannot compare pictures, and Shale compares pictures only".into() });
            }
            Err(e) => self.tell(ChatUpdate::Error(format!("The comparison could not be started: {e}"))),
        }
    }

    /// The comparison of the seven pictures.
    async fn follow_sas(self: &Arc<Self>, sas: SasVerification) {
        lock(&self.flow).sas = Some(sas.clone());
        let device = device_label(sas.other_device().display_name(), sas.other_device().device_id().as_str());
        let mut changes = sas.changes();
        // accepting does nothing unless the other device started the comparison (the SDK's `we_started` says who sent
        // the request, not who sent the start, so it cannot tell)
        if let Err(e) = sas.accept().await {
            self.tell(ChatUpdate::Error(format!("The comparison could not be accepted: {e}")));
        }
        while let Some(state) = changes.next().await {
            match sas_step(sas_of(&state, &sas), &device) {
                SasStep::Tell(v) => self.verify_state(v),
                SasStep::NoPictures => {
                    // Shale compares pictures only
                    let _ = sas.cancel().await;
                    return self.verify_state(Verify::Cancelled { reason: "the other device can only compare numbers, and Shale compares pictures".into() });
                }
                SasStep::Verified => return self.verified().await,
                SasStep::Ended(v) => return self.verify_state(v),
                SasStep::Ignore => {}
            }
        }
    }

    /// The verification is done: the window hears it, and the devices are listed again.
    async fn verified(&self) {
        self.verify_state(Verify::Done);
        // the other device signs this one and uploads the signature a moment after the comparison ended: ask the server
        // again until this device is signed (the SDK then counts it as verified), for half a minute at most
        if let Some(own) = self.client.user_id().map(ToOwned::to_owned) {
            for _ in 0..15 {
                let _ = self.client.encryption().request_user_identity(&own).await;
                if matches!(self.client.encryption().get_own_device().await, Ok(Some(d)) if d.is_cross_signed_by_owner()) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
        }
        self.list_devices().await;
    }

    /// Unlock secret storage and the key backup with the recovery key or passphrase, then download the keys of the old
    /// messages of every encrypted room (CHAT-306). The secret is dropped, and wiped, when this returns.
    async fn recover(self: &Arc<Self>, secret: Secret) {
        self.tell(ChatUpdate::Trust(TrustUpdate::Recover(Recover::Working)));
        let recovery = self.client.encryption().recovery();
        let result = recovery.recover(secret.expose()).await;
        drop(secret);
        if let Err(e) = result {
            return self.tell(ChatUpdate::Trust(TrustUpdate::Recover(Recover::Failed(recover_words(&e)))));
        }
        let rooms: Vec<_> = self.client.joined_rooms().into_iter().filter(|r| r.encryption_state().is_encrypted()).map(|r| r.room_id().to_owned()).collect();
        let total = u32::try_from(rooms.len()).unwrap_or(u32::MAX);
        for (i, room) in rooms.iter().enumerate() {
            self.tell(ChatUpdate::Trust(TrustUpdate::Recover(Recover::Restoring { done: u32::try_from(i).unwrap_or(u32::MAX), total })));
            // a room without keys in the backup is no failure: the keys of its messages may be on other devices
            let _ = self.client.encryption().backups().download_room_keys_for_room(room).await;
        }
        self.tell(ChatUpdate::Trust(TrustUpdate::Recover(Recover::Done)));
        self.list_devices().await;
    }
}

/// How long a device waits, once the request is ready, for the other side to start the comparison before it starts
/// it itself (two devices that start at once stall: the SDK does not settle that).
const START_GRACE: std::time::Duration = std::time::Duration::from_secs(3);

/// A verification request as the state machine sees it (the SDK's state without the SDK's types).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Req {
    Created,
    Requested {
        device: String,
    },
    Ready {
        device: String,
    },
    /// turned into the comparison of pictures
    Sas,
    /// turned into something else (a QR code: never offered, never started)
    OtherMethod,
    Done,
    Cancelled(String),
}

/// What to do about a state of the request.
#[derive(Debug, PartialEq, Eq)]
enum ReqStep {
    Tell(Verify),
    /// tell, then start the comparison after this long unless the other side starts it first
    TellThenStart {
        verify: Verify,
        after: std::time::Duration,
    },
    FollowSas,
    Verified,
    Ended(Verify),
    Wait,
}

fn req_of(state: &VerificationRequestState) -> Req {
    let label = |d: &matrix_sdk_base::crypto::DeviceData| device_label(d.display_name(), d.device_id().as_str());
    match state {
        VerificationRequestState::Created { .. } => Req::Created,
        VerificationRequestState::Requested { other_device_data, .. } => Req::Requested { device: label(other_device_data) },
        VerificationRequestState::Ready { other_device_data, .. } => Req::Ready { device: label(other_device_data) },
        VerificationRequestState::Transitioned { verification: Verification::SasV1(_) } => Req::Sas,
        VerificationRequestState::Transitioned { .. } => Req::OtherMethod,
        VerificationRequestState::Done => Req::Done,
        VerificationRequestState::Cancelled(info) => Req::Cancelled(cancelled(info)),
    }
}

/// The next step for a state of the request. `started`: the comparison was
/// started from here already.
fn req_step(req: Req, started: bool) -> ReqStep {
    match req {
        Req::Created => ReqStep::Tell(Verify::Waiting { device: "your other device".into() }),
        Req::Requested { device } => ReqStep::Tell(Verify::Incoming { device }),
        Req::Ready { device } if started => ReqStep::Tell(Verify::Waiting { device }),
        Req::Ready { device } => ReqStep::TellThenStart { verify: Verify::Waiting { device }, after: START_GRACE },
        Req::Sas => ReqStep::FollowSas,
        Req::OtherMethod => ReqStep::Wait,
        Req::Done => ReqStep::Verified,
        Req::Cancelled(reason) => ReqStep::Ended(Verify::Cancelled { reason }),
    }
}

/// A state of the comparison without the SDK's types.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SasSt {
    /// the pictures are known (`None`: the other device only offers numbers)
    Keys(Option<Vec<Emoji>>),
    Confirmed,
    Done,
    Cancelled(String),
    Other,
}

#[derive(Debug, PartialEq, Eq)]
enum SasStep {
    Tell(Verify),
    NoPictures,
    Verified,
    Ended(Verify),
    Ignore,
}

fn sas_of(state: &SasState, sas: &SasVerification) -> SasSt {
    match state {
        SasState::KeysExchanged { .. } => SasSt::Keys(sas.emoji().map(emoji_rows)),
        SasState::Confirmed => SasSt::Confirmed,
        SasState::Done { .. } => SasSt::Done,
        SasState::Cancelled(info) => SasSt::Cancelled(cancelled(info)),
        _ => SasSt::Other,
    }
}

fn sas_step(st: SasSt, device: &str) -> SasStep {
    match st {
        SasSt::Keys(Some(emoji)) => SasStep::Tell(Verify::Emoji { device: device.to_string(), emoji }),
        SasSt::Keys(None) => SasStep::NoPictures,
        SasSt::Confirmed => SasStep::Tell(Verify::Confirmed),
        SasSt::Done => SasStep::Verified,
        SasSt::Cancelled(reason) => SasStep::Ended(Verify::Cancelled { reason }),
        SasSt::Other => SasStep::Ignore,
    }
}

/// The end of a verification as a sentence.
fn cancelled(info: &CancelInfo) -> String {
    cancel_words(info.cancelled_by_us(), info.cancel_code(), info.reason())
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-300, CHAT-308
    #[test]
    fn the_state_of_the_backup_reads_as_unknown_busy_restoring_or_on() {
        let all = [BackupState::Unknown, BackupState::Creating, BackupState::Enabling, BackupState::Resuming, BackupState::Disabling, BackupState::Downloading, BackupState::Enabled];
        let got: Vec<BackupStatus> = all.into_iter().map(backup_of).collect();
        use BackupStatus::*;
        assert_eq!(got, [Unknown, Busy, Busy, Busy, Busy, Restoring, On]);
    }

    // spec: CHAT-302
    #[test]
    fn the_end_of_a_verification_names_who_stopped_it_and_why() {
        assert_eq!(cancel_words(true, &CancelCode::User, "x"), "you cancelled it");
        assert_eq!(cancel_words(false, &CancelCode::User, "x"), "the other device cancelled it");
        assert!(cancel_words(false, &CancelCode::MismatchedSas, "x").contains("did not match"));
        assert!(cancel_words(true, &CancelCode::Timeout, "x").contains("too long"));
        assert!(cancel_words(false, &CancelCode::Accepted, "x").contains("another of your devices"));
        assert_eq!(cancel_words(true, &CancelCode::UnknownTransaction, "the transaction is unknown"), "this device stopped it (the transaction is unknown)");
        assert_eq!(cancel_words(false, &CancelCode::UnknownTransaction, "r"), "the other device stopped it (r)");
    }

    // spec: CHAT-307
    #[test]
    fn a_recovery_that_failed_is_told_in_words_without_what_was_typed() {
        use matrix_sdk_base::crypto::secret_storage::DecodeError;
        let key = RecoveryError::SecretStorage(SecretStorageError::SecretStorageKey(DecodeError::Parity(1, 2)));
        assert!(recover_words(&key).starts_with("This is not the recovery key or passphrase of this account. Nothing was changed."));
        assert!(recover_words(&RecoveryError::SecretStorage(SecretStorageError::MissingKeyInfo { key_id: None })).contains("no recovery key set up"));
        for e in [SecretStorageError::InconsistentBackupDecryptionKey, SecretStorageError::MissingOrInvalidBackupDecryptionKey] {
            assert!(recover_words(&RecoveryError::SecretStorage(e)).contains("does not unlock the key backup"));
        }
        assert!(recover_words(&RecoveryError::BackupExistsOnServer).contains("could not join"));
        let other = RecoveryError::SecretStorage(SecretStorageError::Json(serde_json::from_str::<u8>("x").unwrap_err()));
        assert!(recover_words(&other).starts_with("The recovery could not be finished:") && recover_words(&other).ends_with("Try again."));
    }

    // spec: CHAT-300
    #[test]
    fn the_trust_code_never_creates_or_resets_cross_signing_secret_storage_or_the_backup() {
        // the code of this file and of the chat, without their tests and comments
        let code = |source: &str| {
            let end = source.find("#[cfg(test)]").unwrap_or(source.len());
            source[..end].lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
        };
        // what would change the account's identity or its keys: creating, resetting, switching off, replacing
        let forbidden = [
            "bootstrap_cross_signing",
            "reset_cross_signing",
            "reset_identity",
            "recover_and_reset",
            "recover_and_fix_backup",
            "reset_key",
            ".enable(",
            "enable_backup",
            "disable_and_delete",
            ".disable(",
            "backups().create",
            "secret_storage().create",
            "create_secret_store",
            "export_secrets",
            "import_secrets_bundle",
        ];
        for (name, source) in [("chat_trust.rs", include_str!("chat_trust.rs")), ("chat_rt.rs", include_str!("chat_rt.rs"))] {
            let code = code(source);
            for f in forbidden {
                assert!(!code.contains(f), "{name} uses {f}: phase 1 never creates or resets keys (CHAT-300)");
            }
        }
        assert!(code(include_str!("chat_trust.rs")).contains("recovery.recover("), "the recovery key unlocks what is there");
    }

    // spec: CHAT-302, CHAT-303, CHAT-312
    #[test]
    fn a_request_that_is_ready_is_started_from_here_after_a_moment_unless_the_other_side_did() {
        let ready = || Req::Ready { device: "Phone (AB)".into() };
        let waiting = Verify::Waiting { device: "Phone (AB)".into() };
        // whoever asked or accepted: the other side may start, else this one does
        assert_eq!(req_step(ready(), false), ReqStep::TellThenStart { verify: waiting.clone(), after: START_GRACE });
        // started already: only the state is told
        assert_eq!(req_step(ready(), true), ReqStep::Tell(waiting));
    }

    // spec: CHAT-302, CHAT-303, CHAT-312
    #[test]
    fn the_other_states_of_a_request_are_told_followed_or_ended() {
        assert_eq!(req_step(Req::Created, false), ReqStep::Tell(Verify::Waiting { device: "your other device".into() }));
        assert_eq!(req_step(Req::Requested { device: "P".into() }, false), ReqStep::Tell(Verify::Incoming { device: "P".into() }));
        assert_eq!(req_step(Req::Sas, false), ReqStep::FollowSas);
        assert_eq!(req_step(Req::OtherMethod, false), ReqStep::Wait);
        assert_eq!(req_step(Req::Done, true), ReqStep::Verified);
        assert_eq!(req_step(Req::Cancelled("you cancelled it".into()), true), ReqStep::Ended(Verify::Cancelled { reason: "you cancelled it".into() }));
        assert!(START_GRACE > std::time::Duration::ZERO);
    }

    // spec: CHAT-302, CHAT-312
    #[test]
    fn the_comparison_shows_the_pictures_confirms_and_ends_in_words() {
        let pics = vec![Emoji { symbol: "x".into(), name: "X".into() }];
        assert_eq!(sas_step(SasSt::Keys(Some(pics.clone())), "P"), SasStep::Tell(Verify::Emoji { device: "P".into(), emoji: pics }));
        assert_eq!(sas_step(SasSt::Keys(None), "P"), SasStep::NoPictures);
        assert_eq!(sas_step(SasSt::Confirmed, "P"), SasStep::Tell(Verify::Confirmed));
        assert_eq!(sas_step(SasSt::Done, "P"), SasStep::Verified);
        assert_eq!(sas_step(SasSt::Cancelled("r".into()), "P"), SasStep::Ended(Verify::Cancelled { reason: "r".into() }));
        assert_eq!(sas_step(SasSt::Other, "P"), SasStep::Ignore);
    }

    // spec: CHAT-301
    #[test]
    fn the_devices_list_this_one_first_and_a_device_is_named_by_its_name_and_id() {
        let row = |id: &str, this: bool| DeviceRow { id: id.into(), name: String::new(), verified: false, this };
        let mut rows = vec![row("B", false), row("C", true), row("A", false)];
        sort_devices(&mut rows);
        assert_eq!(rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["C", "A", "B"]);
        assert_eq!(device_label(Some("Phone"), "AB12"), "Phone (AB12)");
        assert_eq!(device_label(None, "AB12"), "AB12");
    }
}
