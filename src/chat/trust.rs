//! Trust of this device (CHAT-300 to CHAT-319, #760): whether it is verified, whether the keys of the old
//! messages are backed up and restored, the verification with another device of the same account, and the
//! recovery key. No SDK type is here (the module is always compiled): the source maps the SDK's verification,
//! recovery and backup onto these plain types, and `trust_ui` draws them.
//!
//! The recovery key or passphrase is typed into a masked field, travels as a [`Secret`] (which prints nothing and is
//! wiped when it is dropped) to the Matrix thread, and is never stored by Shale: the SDK keeps what it needs in the
//! account's encrypted store. Everything the person is told is in words.

use zeroize::Zeroizing;

/// A recovery key or passphrase on its way to the SDK. It prints nothing (`Debug`, CHAT-005) and its memory is
/// overwritten when it is dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(text: String) -> Secret {
        Secret(Zeroizing::new(text))
    }

    /// The text, for the one call that hands it to the SDK.
    pub fn expose(&self) -> &str {
        self.0.as_str()
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

/// One of the seven pictures of the short authentication string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emoji {
    pub symbol: String,
    /// "Dog", "Lock" …
    pub name: String,
}

/// A device of the account, with whether the account's identity vouches for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceRow {
    pub id: String,
    /// the name the device was given at sign-in (empty: none)
    pub name: String,
    pub verified: bool,
    /// the device this window talks through
    pub this: bool,
}

impl DeviceRow {
    /// "Laptop (ABCDEF)" or the ID alone.
    pub fn label(&self) -> String {
        if self.name.trim().is_empty() {
            self.id.clone()
        } else {
            format!("{} ({})", self.name.trim(), self.id)
        }
    }
}

/// What the key backup is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BackupStatus {
    /// this device does not use a key backup (yet): the account has none, or the device cannot unlock it
    #[default]
    Unknown,
    /// being set up, resumed or switched off
    Busy,
    /// message keys are being downloaded from it
    Restoring,
    /// on: new keys go into it and old ones come out of it
    On,
}

impl BackupStatus {
    pub fn label(self) -> &'static str {
        match self {
            BackupStatus::Unknown => "Key backup: not used by this device yet",
            BackupStatus::Busy => "Key backup: getting ready…",
            BackupStatus::Restoring => "Key backup: restoring the keys of older messages…",
            BackupStatus::On => "Key backup: on",
        }
    }
}

/// How far a verification with another device of the account is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Verify {
    #[default]
    Idle,
    /// the other device asks: Accept, or Cancel
    Incoming { device: String },
    /// waiting for the other device (it has to answer the request, or to start the comparison)
    Waiting { device: String },
    /// the seven pictures: they have to be the same on both devices
    Emoji { device: String, emoji: Vec<Emoji> },
    /// "They match" was clicked; the other device has to confirm too
    Confirmed,
    Done,
    /// stopped, by whom and why in words
    Cancelled { reason: String },
}

impl Verify {
    /// A verification is going on (the dialog stays until it ends and is closed).
    pub fn active(&self) -> bool {
        !matches!(self, Verify::Idle)
    }

    /// The end of the flow, good or bad: only Close is left.
    pub fn finished(&self) -> bool {
        matches!(self, Verify::Done | Verify::Cancelled { .. })
    }
}

/// How far entering the recovery key is.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Recover {
    #[default]
    Idle,
    /// the key is being checked and the secrets read from the server
    Working,
    /// the keys of older messages are being downloaded from the backup (rooms done of rooms in all)
    Restoring { done: u32, total: u32 },
    Done,
    /// in words; nothing was changed
    Failed(String),
}

impl Recover {
    pub fn busy(&self) -> bool {
        matches!(self, Recover::Working | Recover::Restoring { .. })
    }
}

/// What the window asks of the trust of an account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustCmd {
    /// the devices of the account, with their trust: [`TrustUpdate::Devices`]
    ListDevices,
    /// ask another device of the account to verify this one: one device, or every device that is not this one
    Request { device: Option<String> },
    /// accept the request of another device
    Accept,
    /// "They match": the pictures are the same on both devices
    Confirm,
    /// "They do not match"
    Mismatch,
    /// stop the verification (or decline a request)
    Cancel,
    /// unlock secret storage and the key backup with the recovery key or passphrase
    Recover(Secret),
}

/// What the source tells about trust (besides `AccountInfo`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustUpdate {
    Devices(Vec<DeviceRow>),
    Verify(Verify),
    Recover(Recover),
}

/// Which dialog of an account is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dialog {
    #[default]
    None,
    /// "Verify this device": the two ways
    Choose,
    /// the masked field
    Recovery,
}

/// What the window holds of an account's trust between frames.
#[derive(Debug, Default)]
pub struct TrustRt {
    pub devices: Vec<DeviceRow>,
    pub verify: Verify,
    pub recover: Recover,
    pub dialog: Dialog,
    /// what is typed in the masked field; emptied (and its memory wiped) when it is sent or the dialog closes
    pub typed: Zeroizing<String>,
}

impl TrustRt {
    pub fn apply(&mut self, update: TrustUpdate) {
        match update {
            TrustUpdate::Devices(d) => self.devices = d,
            TrustUpdate::Verify(v) => {
                // an incoming request pops the dialog of the verification up, whatever else was open
                if matches!(v, Verify::Incoming { .. }) {
                    self.dialog = Dialog::None;
                }
                self.verify = v;
            }
            TrustUpdate::Recover(r) => {
                if r == Recover::Done {
                    self.dialog = Dialog::None;
                }
                self.recover = r;
            }
        }
    }

    /// Close what is open and forget what was typed.
    pub fn close(&mut self) {
        self.dialog = Dialog::None;
        self.typed = Zeroizing::default();
        if self.verify.finished() {
            self.verify = Verify::Idle;
        }
        if matches!(self.recover, Recover::Failed(_) | Recover::Done) {
            self.recover = Recover::Idle;
        }
    }

    /// Take what is typed as a secret for the source (the field is empty afterwards). None: nothing typed.
    pub fn take_secret(&mut self) -> Option<Secret> {
        let typed = std::mem::take(&mut self.typed);
        let text = typed.trim();
        if text.is_empty() {
            return None;
        }
        Some(Secret::new(text.to_string()))
    }
}

/// What a person is told about the verification, in the words of the dialog's body.
pub fn verify_text(v: &Verify) -> String {
    match v {
        Verify::Idle => String::new(),
        Verify::Incoming { device } => format!("{device} wants to verify this device. Accept only if you started this yourself."),
        Verify::Waiting { device } => format!("Waiting for {device}… Open the request on that device and accept it."),
        Verify::Emoji { device, .. } => format!("Compare these pictures with the ones on {device}. They must be the same, in the same order."),
        Verify::Confirmed => "Waiting for the other device to confirm too…".into(),
        Verify::Done => "Done. This device is verified: it can read your encrypted messages.".into(),
        Verify::Cancelled { reason } => format!("The verification stopped: {reason}"),
    }
}

/// What the dialog says when a recovery attempt is under way or failed.
pub fn recover_text(r: &Recover) -> Option<String> {
    match r {
        Recover::Idle | Recover::Done => None,
        Recover::Working => Some("Checking the key…".into()),
        Recover::Restoring { done, total } => Some(format!("Restoring the keys of older messages… ({done} of {total} rooms)")),
        Recover::Failed(why) => Some(why.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: CHAT-005, CHAT-305
    #[test]
    fn a_secret_prints_nothing_and_a_command_with_it_prints_nothing_either() {
        let s = Secret::new("EsTc 1234 abcd".into());
        assert_eq!(format!("{s:?}"), "Secret(…)");
        let cmd = TrustCmd::Recover(s.clone());
        let shown = format!("{cmd:?} {:?}", crate::chat::ChatCommand::Trust(cmd.clone()));
        assert!(!shown.contains("EsTc") && !shown.contains("1234"), "{shown}");
        assert_eq!(s.expose(), "EsTc 1234 abcd");
        assert_eq!(cmd, TrustCmd::Recover(Secret::new("EsTc 1234 abcd".into())));
    }

    // spec: CHAT-305
    #[test]
    fn what_is_typed_is_taken_once_trimmed_and_the_field_is_empty_afterwards() {
        let mut t = TrustRt::default();
        assert!(t.take_secret().is_none());
        *t.typed = "   ".to_string();
        assert!(t.take_secret().is_none(), "blanks are no key");
        *t.typed = "  EsTc abcd \n".to_string();
        assert_eq!(t.take_secret().unwrap().expose(), "EsTc abcd");
        assert!(t.typed.is_empty());
        *t.typed = "left over".to_string();
        t.dialog = Dialog::Recovery;
        t.close();
        assert!(t.typed.is_empty() && t.dialog == Dialog::None);
    }

    // spec: CHAT-301, CHAT-303, CHAT-306
    #[test]
    fn updates_move_the_state_and_an_incoming_request_pops_the_dialog_up_and_a_good_key_closes_it() {
        let mut t = TrustRt { dialog: Dialog::Recovery, ..Default::default() };
        t.apply(TrustUpdate::Verify(Verify::Incoming { device: "Phone (AB12)".into() }));
        assert_eq!((t.dialog, t.verify.active(), t.verify.finished()), (Dialog::None, true, false));
        t.apply(TrustUpdate::Verify(Verify::Cancelled { reason: "the other device cancelled".into() }));
        assert!(t.verify.finished());
        t.close();
        assert_eq!(t.verify, Verify::Idle, "closing a finished verification resets it");
        t.dialog = Dialog::Recovery;
        t.apply(TrustUpdate::Recover(Recover::Working));
        assert!(t.recover.busy() && t.dialog == Dialog::Recovery);
        t.apply(TrustUpdate::Recover(Recover::Restoring { done: 1, total: 3 }));
        assert!(t.recover.busy());
        t.apply(TrustUpdate::Recover(Recover::Done));
        assert!(!t.recover.busy() && t.dialog == Dialog::None);
        t.apply(TrustUpdate::Recover(Recover::Failed("no".into())));
        t.close();
        assert_eq!(t.recover, Recover::Idle);
        t.apply(TrustUpdate::Devices(vec![DeviceRow { id: "A".into(), name: "".into(), verified: true, this: true }]));
        assert_eq!(t.devices.len(), 1);
    }

    // spec: CHAT-301, CHAT-302, CHAT-306
    #[test]
    fn the_words_name_the_device_and_the_step() {
        let d = DeviceRow { id: "ABCDEF".into(), name: " Laptop ".into(), verified: false, this: false };
        assert_eq!(d.label(), "Laptop (ABCDEF)");
        assert_eq!(DeviceRow { name: String::new(), ..d.clone() }.label(), "ABCDEF");
        assert!(verify_text(&Verify::Incoming { device: d.label() }).contains("Laptop (ABCDEF) wants to verify"));
        assert!(verify_text(&Verify::Waiting { device: "X".into() }).contains("accept it"));
        assert!(verify_text(&Verify::Emoji { device: "X".into(), emoji: vec![] }).contains("same, in the same order"));
        assert!(verify_text(&Verify::Confirmed).contains("other device"));
        assert!(verify_text(&Verify::Done).contains("verified"));
        assert!(verify_text(&Verify::Cancelled { reason: "r".into() }).ends_with("r"));
        assert_eq!(verify_text(&Verify::Idle), "");
        assert_eq!(recover_text(&Recover::Idle), None);
        assert_eq!(recover_text(&Recover::Restoring { done: 1, total: 4 }).unwrap(), "Restoring the keys of older messages… (1 of 4 rooms)");
        assert_eq!(recover_text(&Recover::Failed("bad".into())).as_deref(), Some("bad"));
        assert!(recover_text(&Recover::Working).is_some());
        for s in [BackupStatus::Unknown, BackupStatus::Busy, BackupStatus::Restoring, BackupStatus::On] {
            assert!(s.label().starts_with("Key backup"));
        }
    }
}
