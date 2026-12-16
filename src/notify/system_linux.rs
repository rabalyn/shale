//! System notifications on Linux (NOTIF-155): the freedesktop notification service on the session
//! bus. `Notify` shows one with a "default" action, which the service reports as `ActionInvoked`
//! when the notification is clicked; `NotificationClosed` forgets it.

use super::system::{Clicks, Send1, SystemNote, APP_NAME};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::Value;

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// The icon's name in the icon theme: `assets/icon/shale.desktop` names the same.
const ICON: &str = "shale";

/// The service's ids of the notifications that are showing, to the bus's ids.
type Ids = Arc<Mutex<HashMap<u32, u64>>>;

/// The sender for the session bus of this login.
pub(super) fn sender(clicks: Clicks) -> Send1 {
    sender_with(clicks, Connection::session)
}

/// The sender for a bus that `connect` opens (a test opens its own).
pub(super) fn sender_with(clicks: Clicks, connect: impl Fn() -> zbus::Result<Connection> + Send + 'static) -> Send1 {
    let ids = Ids::default();
    let mut conn: Option<Connection> = None;
    Box::new(move |note| {
        if conn.is_none() {
            let c = connect().map_err(|e| e.to_string())?;
            listen(&c, ids.clone(), clicks.clone()).map_err(|e| e.to_string())?;
            conn = Some(c);
        }
        let c = conn.as_ref().expect("connected above");
        match notify(c, note) {
            Ok(service_id) => {
                ids.lock().unwrap_or_else(|e| e.into_inner()).insert(service_id, note.id);
                Ok(())
            }
            Err(e) => {
                // connect again for the next one
                conn = None;
                Err(e.to_string())
            }
        }
    })
}

/// The body of a notification as the service reads it: the services show `<b>`, `<a href>` and `<img>` of a body as
/// markup, so the text of a message (which another person wrote) is escaped to stay text (SEC-052).
fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// `Notify`: the id the service gave the notification.
fn notify(conn: &Connection, note: &SystemNote) -> zbus::Result<u32> {
    // the sound is Shale's own (NOTIF-157); the entry ties the notification to Shale's launcher
    let hints = HashMap::from([("suppress-sound", Value::from(true)), ("desktop-entry", Value::from("shale"))]);
    call_notify(conn, &note.summary, &note.body, ["default", "Open"].to_vec(), hints, -1)
}

/// The `Notify` call itself: the body is escaped to stay text (SEC-052); `expire_ms` is the service's default for -1 and never for 0.
fn call_notify(conn: &Connection, summary: &str, body: &str, actions: Vec<&str>, hints: HashMap<&str, Value<'_>>, expire_ms: i32) -> zbus::Result<u32> {
    let reply = conn.call_method(Some(SERVICE), PATH, Some(SERVICE), "Notify", &(APP_NAME, 0u32, ICON, summary, escape_markup(body).as_str(), actions, hints, expire_ms))?;
    reply.body().deserialize::<u32>()
}

/// One notification of urgency critical that stays until the person closes it, on the session bus (BUILD-080): the message at the end of
/// the program when the window could not open. It has no action and nobody listens for a click, because the program ends right after.
pub(super) fn post_critical(summary: &str, body: &str) -> Result<(), String> {
    post_critical_with(Connection::session, summary, body)
}

/// [`post_critical`] on the bus that `connect` opens (a test gives one that fails).
fn post_critical_with(connect: impl FnOnce() -> zbus::Result<Connection>, summary: &str, body: &str) -> Result<(), String> {
    let conn = connect().map_err(|e| e.to_string())?;
    // urgency is a byte: 0 low, 1 normal, 2 critical
    let hints = HashMap::from([("urgency", Value::from(2u8)), ("desktop-entry", Value::from("shale"))]);
    call_notify(&conn, summary, body, Vec::new(), hints, 0).map(|_| ()).map_err(|e| e.to_string())
}

/// Watches the signals of the service on a thread of its own, which ends with the connection.
fn listen(conn: &Connection, ids: Ids, clicks: Clicks) -> zbus::Result<()> {
    let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).interface(SERVICE)?.build();
    let signals = MessageIterator::for_match_rule(rule, conn, None)?;
    let spawned = std::thread::Builder::new().name("shale-system-notify-signals".into()).spawn(move || {
        for msg in signals.flatten() {
            let header = msg.header();
            match header.member().map(|m| m.as_str()) {
                Some("ActionInvoked") => {
                    if let Ok((service_id, key)) = msg.body().deserialize::<(u32, String)>() {
                        let ours = ids.lock().unwrap_or_else(|e| e.into_inner()).get(&service_id).copied();
                        if let (Some(id), "default") = (ours, key.as_str()) {
                            clicks.click(id);
                        }
                    }
                }
                Some("NotificationClosed") => {
                    if let Ok((service_id, _reason)) = msg.body().deserialize::<(u32, u32)>() {
                        ids.lock().unwrap_or_else(|e| e.into_inner()).remove(&service_id);
                    }
                }
                _ => {}
            }
        }
    });
    spawned.map(|_| ()).map_err(|e| zbus::Error::Failure(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::{escape_markup, post_critical_with};

    // spec: SEC-052
    #[test]
    fn the_body_of_a_notification_is_text_not_markup() {
        assert_eq!(escape_markup("a <b>x</b> & <a href=\"u\">l</a>"), "a &lt;b&gt;x&lt;/b&gt; &amp; &lt;a href=&quot;u&quot;&gt;l&lt;/a&gt;");
        assert_eq!(escape_markup("plain text"), "plain text");
    }

    // spec: BUILD-080
    #[test]
    fn build_080_a_bus_that_cannot_be_reached_is_an_error_text_not_a_hang() {
        let err = post_critical_with(|| Err(zbus::Error::Failure("no bus here".into())), "Shale", "text").unwrap_err();
        assert!(err.contains("no bus here"), "{err}");
    }
}
