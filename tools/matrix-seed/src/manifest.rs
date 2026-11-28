//! The machine-readable record of what was seeded (room ids, event ids; no secrets).

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EventEntry {
    pub event_id: String,
    pub sender: String,
    /// `text`, `html`, `reply`, `edit`, `redaction`, `reaction`, `thread-root`, `thread-reply`,
    /// `image`, `pdf`, `file`
    pub kind: String,
    /// the plain body (for a file: its file name)
    pub body: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct RoomEntry {
    pub room_id: String,
    pub name: Option<String>,
    pub topic: Option<String>,
    pub encrypted: bool,
    pub members: Vec<String>,
    /// key -> event, in the order written (see `order`)
    pub events: BTreeMap<String, EventEntry>,
    pub order: Vec<String>,
    /// free-form facts for tests (`backup_only`, `sender_device`, ...)
    pub notes: BTreeMap<String, String>,
}

impl RoomEntry {
    pub fn record(&mut self, key: &str, sender: &str, kind: &str, body: Option<&str>, event_id: &str) {
        self.events.insert(key.to_string(), EventEntry { event_id: event_id.to_string(), sender: sender.to_string(), kind: kind.to_string(), body: body.map(str::to_string) });
        self.order.push(key.to_string());
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UserEntry {
    pub user_id: String,
    pub device_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub version: u32,
    pub homeserver: String,
    pub server_name: String,
    pub seeded_at_unix: u64,
    pub users: BTreeMap<String, UserEntry>,
    pub rooms: BTreeMap<String, RoomEntry>,
    /// what was not possible (e.g. timestamps)
    pub notes: Vec<String>,
}

impl Manifest {
    pub fn write(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json + "\n").with_context(|| format!("cannot write {}", path.display()))
    }

    pub fn read(path: &Path) -> Result<Manifest> {
        let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
        Ok(serde_json::from_str(&text)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Manifest {
        let mut room = RoomEntry { room_id: "!a:x".into(), name: Some("Seed: Group".into()), ..Default::default() };
        room.record("plain", "alice", "text", Some("hello"), "$1");
        room.record("html", "bob", "html", None, "$2");
        Manifest {
            version: 1,
            homeserver: "https://x".into(),
            server_name: "x".into(),
            seeded_at_unix: 1,
            users: BTreeMap::from([("alice".into(), UserEntry { user_id: "@alice:x".into(), device_id: "D".into() })]),
            rooms: BTreeMap::from([("group".into(), room)]),
            notes: vec!["no timestamps".into()],
        }
    }

    #[test]
    fn manifest_round_trips_through_a_file() {
        let dir = std::env::temp_dir().join(format!("matrix-seed-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("m.json");
        let manifest = sample();
        manifest.write(&path).unwrap();
        assert_eq!(Manifest::read(&path).unwrap(), manifest);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn events_keep_their_order() {
        let manifest = sample();
        assert_eq!(manifest.rooms["group"].order, ["plain", "html"]);
        assert_eq!(manifest.rooms["group"].events["html"].sender, "bob");
    }

    #[test]
    fn the_manifest_carries_no_token_or_key_field() {
        let json = serde_json::to_string(&sample()).unwrap().to_lowercase();
        assert!(!json.contains("token") && !json.contains("recovery") && !json.contains("secret"));
    }
}
