//! System notifications (NOTIF-151 to NOTIF-159, #806): what the single `deliver` step hands to the
//! notification service of the operating system, who decides it, what it says and what a click on it does.
//!
//! The bus decides (`Notifier::wants_system`: the setting, the window's focus and do not disturb);
//! this module builds the text ([`note_of`], only the fields of NOTIF-011), sends it on a thread of
//! its own so that the interface never waits for the service ([`spawn_sender`]), says once when the
//! service is not there ([`Once`]) and passes a click back as the id of the notification ([`Clicks`]).
//! The per-system part is one `send` function: freedesktop D-Bus on Linux (`system_linux.rs`),
//! `notify-rust` on Windows (`system_native.rs`), nothing elsewhere (macOS: #811).

use super::Notification;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, OnceLock};

/// When Shale tells the system about a notification (`notifications.system`, NOTIF-151).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum SystemMode {
    /// never: the banner and the list only
    Off,
    /// while the window does not have the system's focus
    #[default]
    Background,
    /// every time, with the banner when the window has the focus
    Always,
}

impl SystemMode {
    pub const ALL: [SystemMode; 3] = [SystemMode::Off, SystemMode::Background, SystemMode::Always];

    pub fn label(self) -> &'static str {
        match self {
            SystemMode::Off => "Off",
            SystemMode::Background => "When Shale is in the background",
            SystemMode::Always => "Always",
        }
    }

    /// Does a notification go to the system now (NOTIF-151, before do not disturb is asked)?
    pub fn applies(self, window_focused: bool) -> bool {
        match self {
            SystemMode::Off => false,
            SystemMode::Background => !window_focused,
            SystemMode::Always => true,
        }
    }
}

/// What the system is told: the id of the notification (for a click), a summary and a body (NOTIF-152).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemNote {
    pub id: u64,
    pub summary: String,
    pub body: String,
}

/// The text of the system notification: the source's name as the summary; the place and, below it,
/// who and the title as the body. Exactly the fields of NOTIF-011, never anything else (NOTIF-152).
pub fn note_of(n: &Notification) -> SystemNote {
    let mut body = n.place.label();
    match (&n.who, &n.title) {
        (Some(w), Some(t)) => body = format!("{body}\n{w}: {t}"),
        (Some(x), None) | (None, Some(x)) => body = format!("{body}\n{x}"),
        (None, None) => {}
    }
    SystemNote { id: n.id, summary: n.source.label().to_string(), body }
}

/// The name the system shows for Shale (NOTIF-152).
#[cfg(any(target_os = "linux", target_os = "windows"))]
pub const APP_NAME: &str = "Shale";

/// Where a click on a system notification goes: the id of the notification, to the interface
/// thread, which is woken (NOTIF-153).
#[cfg(any(target_os = "linux", target_os = "windows"))]
#[derive(Clone)]
pub struct Clicks {
    tx: Sender<u64>,
    wake: Arc<OnceLock<eframe::egui::Context>>,
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
impl Clicks {
    pub(super) fn new(tx: Sender<u64>, wake: Arc<OnceLock<eframe::egui::Context>>) -> Clicks {
        Clicks { tx, wake }
    }

    /// A click on the notification `id`.
    pub fn click(&self, id: u64) {
        if self.tx.send(id).is_ok() {
            if let Some(ctx) = self.wake.get() {
                ctx.request_repaint();
            }
        }
    }
}

/// Says something once (NOTIF-154): the first call returns true.
#[derive(Default)]
pub struct Once(AtomicBool);

impl Once {
    pub fn first(&self) -> bool {
        !self.0.swap(true, Ordering::Relaxed)
    }
}

/// What a failure of the service is told to: the first one is logged, the rest are not.
#[derive(Clone)]
pub struct Failures {
    once: Arc<Once>,
    log: Arc<dyn Fn(&str) + Send + Sync>,
}

impl Failures {
    pub fn new(log: impl Fn(&str) + Send + Sync + 'static) -> Failures {
        Failures { once: Arc::new(Once::default()), log: Arc::new(log) }
    }

    /// The log of a run: the standard error stream.
    pub fn stderr() -> Failures {
        Failures::new(|m| eprintln!("{m}"))
    }

    pub fn report(&self, why: &str) {
        if self.once.first() {
            (self.log)(&format!("Shale: system notifications are not available ({why}); notifications show in Shale only"));
        }
    }
}

/// A function that takes a note on the thread that runs it; what [`spawn_sender`] runs.
pub type Send1 = Box<dyn FnMut(&SystemNote) -> Result<(), String> + Send>;

/// Sends notes with `send` on a thread of its own, so the interface never waits for the service
/// (NOTIF-154). An `Err` goes to `failures`; the next note tries again, so a service that starts
/// later is found. The thread ends with the returned sender.
pub fn spawn_sender(mut send: Send1, failures: Failures) -> Box<dyn FnMut(SystemNote) + Send> {
    let (tx, rx) = channel::<SystemNote>();
    let spawned = std::thread::Builder::new().name("shale-system-notify".into()).spawn(move || {
        while let Ok(note) = rx.recv() {
            if let Err(why) = send(&note) {
                failures.report(&why);
            }
        }
    });
    match spawned {
        Ok(_) => Box::new(move |note| {
            let _ = tx.send(note);
        }),
        Err(e) => {
            // no thread: nothing is sent, and it is said once
            let failures = Failures::stderr();
            failures.report(&e.to_string());
            Box::new(|_| {})
        }
    }
}

/// The sender of this system: clicks go to `tx` and wake the window through `wake`.
pub fn real(tx: Sender<u64>, wake: Arc<OnceLock<eframe::egui::Context>>, failures: Failures) -> Box<dyn FnMut(SystemNote) + Send> {
    spawn_sender(platform_sender(tx, wake, failures.clone()), failures)
}

#[cfg(target_os = "linux")]
fn platform_sender(tx: Sender<u64>, wake: Arc<OnceLock<eframe::egui::Context>>, _: Failures) -> Send1 {
    super::system_linux::sender(Clicks::new(tx, wake))
}

#[cfg(target_os = "windows")]
fn platform_sender(tx: Sender<u64>, wake: Arc<OnceLock<eframe::egui::Context>>, failures: Failures) -> Send1 {
    super::system_native::sender(Clicks::new(tx, wake), failures)
}

/// No service that Shale talks to on this system (macOS, others; NOTIF-156, NOTIF-158).
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn platform_sender(_: Sender<u64>, _: Arc<OnceLock<eframe::egui::Context>>, _: Failures) -> Send1 {
    Box::new(|_| Err("Shale has no system notifications for this operating system yet".into()))
}
