//! The people of the tickets as contact notes (ADR-0054 §6, ZAM-056, ZAM-061 to ZAM-063, EXT-111 to EXT-114): one note per Zammad
//! user that a ticket names, a proposal for the family `contact`, `type: person`, `source: zammad`. The add-on only **proposes**
//! them: the host finds the note by the identity keys `zammad-account` and `zammad-user-id` wherever the person moved it below the
//! book's folder, files a new one in `<YYYY>/<MM>/` of the proposal's `month`, merges the owned keys into it (`emails` with the
//! addresses the note already has) and keeps the person's other keys and text. This module never sees a note.
//!
//! The owned keys are [`OWNED`]; the keys of the matching with the own address book (`own-contact`, `own-contact-match`,
//! `own-contact-possible`) are named nowhere in this crate, so no run of the add-on touches them or an own note (ZAM-067). The system
//! user (id 1), a user with no name and a robot get no note (ZAM-062).

use crate::client::Error;
use crate::clock::{parse_iso_utc, Zone};
use crate::host::{request, Host};
use crate::names::portable_name;
use serde_json::Value;
use shale_source_protocol::people::is_robot;
use shale_source_protocol::{methods, KeyValue, LayoutKey, LayoutProposal, NoteLink, VaultPropose, VaultProposed};
use std::collections::HashMap;

/// The name of the family of the contact notes (EXT-111), as the manifest declares it.
pub const FAMILY: &str = "contact";

/// The keys of a contact note that the sync writes, in this order (the owned keys of the family in `manifest.toml`).
pub const OWNED: [&str; 15] = ["type", "source", "zammad-account", "zammad-user-id", "name", "email", "emails", "phone", "mobile", "department", "organization", "org-user-id", "zammad-role", "zammad-vip", "zammad-active"];

/// The longest a file name hint of a contact is, in bytes.
const NAME_BYTES: usize = 120;

/// What the API gives of a user, as far as the token could read it (ZAM-061).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    pub id: u64,
    pub name: String,
    pub email: String,
    pub phone: String,
    pub mobile: String,
    pub department: String,
    pub organization: String,
    /// the organisation's user ID: the value of the account's user ID attribute (a custom attribute of the user record, ZAM-063);
    /// empty when none is set or the attribute is not configured
    pub org_user_id: String,
    /// `admin`, `agent` or `customer`; empty when the roles were not given
    pub role: String,
    pub vip: Option<bool>,
    pub active: Option<bool>,
    /// the creation time of the user record, as Zammad gives it
    pub created_at: String,
}

impl Contact {
    /// The contact of a user record with the name the tickets show; None for no contact: the system user (id 1), a record without
    /// an id or a name, and a robot (ZAM-062, `shale_source_protocol::people::is_robot`). A field the token cannot read is not in
    /// the record, so it stays empty and is left out of the note (ZAM-061). `id_attribute` names the attribute that holds the
    /// organisation's user ID (empty: none).
    pub fn from_user(v: &Value, name: &str, id_attribute: &str) -> Option<Contact> {
        let id = v["id"].as_u64().filter(|id| *id > 1)?;
        let text = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        let (email, login) = (text("email"), text("login"));
        let name = clean(name);
        if name.is_empty() || is_robot(&email) || is_robot(&login) {
            return None;
        }
        // (`expand=true` gives the organisation's name, and the roles as names)
        let organization = match &v["organization"] {
            Value::String(s) => s.trim().to_string(),
            other => other["name"].as_str().unwrap_or("").trim().to_string(),
        };
        let roles: Vec<String> = v["roles"].as_array().map(|a| a.iter().filter_map(|r| r.as_str().or_else(|| r["name"].as_str()).map(str::to_lowercase)).collect()).unwrap_or_default();
        let role = ["admin", "agent", "customer"].into_iter().find(|r| roles.iter().any(|x| x == r)).unwrap_or("").to_string();
        Some(Contact {
            id,
            name,
            email,
            phone: text("phone"),
            mobile: text("mobile"),
            department: text("department"),
            organization,
            org_user_id: attribute(v, id_attribute),
            role,
            vip: v["vip"].as_bool(),
            active: v["active"].as_bool(),
            created_at: text("created_at"),
        })
    }
}

/// The value of the user attribute `attr` of a user record as text: a string, or a number as it is written (`expand=true` gives custom
/// attributes as plain keys of the record, findings section 3); empty for none, `null` or a structure.
fn attribute(v: &Value, attr: &str) -> String {
    if attr.is_empty() {
        return String::new();
    }
    match &v[attr] {
        Value::String(s) => clean(s),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// A name on one line, without the characters a link or a file name cannot hold.
fn clean(name: &str) -> String {
    name.chars().map(|c| if c.is_control() || matches!(c, '[' | ']' | '|') { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name of a person from the user record, as far as the token could read it: first and last name, else `name`, else the login.
pub fn person_name(v: &Value) -> Option<String> {
    let text = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
    let name = [text("firstname"), text("lastname")].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
    [name, text("name"), text("login")].into_iter().find(|n| !n.is_empty())
}

fn key(name: &str, value: KeyValue) -> LayoutKey {
    LayoutKey { key: name.into(), value }
}

/// A text key; an empty text is a key the host leaves out of the note (ZAM-061).
fn text(name: &str, value: &str) -> LayoutKey {
    key(name, KeyValue::Text(value.to_string()))
}

/// The month a new contact note is filed in, `YYYY-MM`: the month of the user's `created_at` in this computer's zone, or, when Zammad
/// gives none, the month of the first write, which is `now` (EXT-111). The host files only a new note, so one it finds by its identity
/// stays where it is (ZAM-061).
pub fn month(created_at: &str, zone: &Zone, now: i64) -> String {
    zone.month(parse_iso_utc(created_at).unwrap_or(now))
}

/// The proposal for the note of a contact (EXT-112, family `contact`): the owned keys in the order of [`OWNED`] (a key without a value
/// is sent empty, which the host leaves out), `emails` as a leading union key (the current address first, the host adds those the note
/// had), the `# ` title and the name hint from the name (`zammad user <id>` when it has none), no hash and no sections.
pub fn proposal(c: &Contact, account: &str, zone: &Zone, now: i64) -> LayoutProposal {
    let flag = |name: &str, b: Option<bool>| b.map_or_else(|| text(name, ""), |b| key(name, KeyValue::Bool(b)));
    let emails: Vec<String> = Some(c.email.clone()).filter(|e| e.contains('@')).into_iter().collect();
    let keys = vec![
        text("type", "person"),
        text("source", "zammad"),
        text("zammad-account", account),
        key("zammad-user-id", KeyValue::Number(c.id.into())),
        text("name", &c.name),
        text("email", &c.email),
        key("emails", KeyValue::List(emails)),
        text("phone", &c.phone),
        text("mobile", &c.mobile),
        text("department", &c.department),
        text("organization", &c.organization),
        text("org-user-id", &c.org_user_id),
        text("zammad-role", &c.role),
        flag("zammad-vip", c.vip),
        flag("zammad-active", c.active),
    ];
    let stem = portable_name(&c.name, NAME_BYTES);
    let name = if stem.trim().is_empty() { format!("zammad user {}", c.id) } else { stem };
    LayoutProposal { keys, title: c.name.clone(), name, month: month(&c.created_at, zone, now), ..LayoutProposal::default() }
}

/// The contacts of a run: the notes it proposes (before the tickets that name the people, so the host finds the link target in the same
/// batch, EXT-112, EXT-113), and which people can be linked to.
pub struct Contacts<'a> {
    account: String,
    user_id_field: String,
    zone: &'a Zone,
    now: i64,
    /// the people with a contact proposed in this run, by user id: the name they are linked with
    pub links: ContactLinks,
    /// the contacts proposed in this run
    pub written: u32,
}

impl<'a> Contacts<'a> {
    pub fn new(account: &str, user_id_field: &str, zone: &'a Zone, now: i64) -> Contacts<'a> {
        Contacts { account: account.to_string(), user_id_field: user_id_field.to_string(), zone, now, links: ContactLinks::default(), written: 0 }
    }

    /// Propose the note of the user record `v` (named `name` in the tickets), and from now on the person can be linked to; false for a
    /// user that gets no contact: the system user, a robot, a record with no name. The proposal goes to the host before any ticket that
    /// names the person is proposed (the caller reads the people first, EXT-112).
    pub fn write(&mut self, host: &mut dyn Host, v: &Value, name: &str) -> Result<bool, Error> {
        let Some(c) = Contact::from_user(v, name, &self.user_id_field) else { return Ok(false) };
        let params = VaultPropose {
            account: self.account.clone(),
            id: c.id.to_string(),
            title: String::new(),
            text: String::new(),
            tags: vec![],
            time: None,
            folder: None,
            layout: Some(proposal(&c, &self.account, self.zone, self.now)),
            family: Some(FAMILY.into()),
        };
        let _: VaultProposed = request(host, methods::VAULT_PROPOSE, &params).map_err(|e| Error::Setup(format!("the host did not take the contact: {}", e.message)))?;
        self.links.add(c.id, &c.name);
        self.written += 1;
        Ok(true)
    }
}

/// The people a ticket can link to: the users with a contact note, by user id, and by lower-case name where one name is one person.
#[derive(Clone, Debug, Default)]
pub struct ContactLinks {
    names: HashMap<u64, String>,
    by_name: HashMap<String, Vec<u64>>,
}

impl ContactLinks {
    pub fn add(&mut self, id: u64, name: &str) {
        if self.names.insert(id, name.to_string()).is_none() {
            self.by_name.entry(name.to_lowercase()).or_default().push(id);
        }
    }

    /// Whether the user has a contact note.
    pub fn has(&self, id: u64) -> bool {
        self.names.contains_key(&id)
    }

    /// The user a name is, when exactly one contact has it: an author of an article that Zammad gives no user for is found by the
    /// name in the header (ZAM-056); a name that two people have is text.
    pub fn named(&self, name: &str) -> Option<u64> {
        match self.by_name.get(&name.trim().to_lowercase()).map(Vec::as_slice) {
            Some([one]) => Some(*one),
            _ => None,
        }
    }

    /// The reference of the user `id` for the key of a ticket (EXT-113): the identity keys of the family `contact` and the name of the
    /// contact as the label, which the host turns into a link to the note when exactly one note has those keys. A user with no contact
    /// is `label` only, which stays text.
    pub fn link(&self, account: &str, id: Option<u64>, label: &str) -> NoteLink {
        match id.and_then(|id| self.names.get(&id).map(|name| (id, name))) {
            Some((id, name)) => NoteLink { label: name.clone(), family: Some(FAMILY.into()), keys: vec![text("zammad-account", account), key("zammad-user-id", KeyValue::Number(id.into()))] },
            None => NoteLink { label: label.to_string(), family: None, keys: vec![] },
        }
    }
}

#[cfg(test)]
#[path = "people_tests.rs"]
mod tests;
