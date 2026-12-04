//! The people of the tickets as notes in the Zammad contacts book (ADR-0054 §6, ZAM-060 to ZAM-062, ZAM-056):
//! one note per Zammad user that a ticket names, `type: person`, `source: zammad`, below the book's folder in
//! `<YYYY>/<MM>/` (`addons/Zammad-Kontakte/…` by default, ADDON-009), found again by the user id wherever the
//! person moved it below that folder (ADDON-012). A change in Zammad changes the note, a user that was
//! deactivated stays with `zammad-active: false`, the system user and robots get no note.
//!
//! The sync owns the keys in [`OWNED`]; every other key and the whole text after the front matter (`## My notes`)
//! stay byte for byte. The keys of the matching with the own address book (`own-contact`, `own-contact-match`,
//! `own-contact-possible`, `contacts/matching.rs`, ZAM-063 to ZAM-065) are not owned, so this writer never touches them. Nothing here writes outside the
//! contacts book, so the own address book is never written (ZAM-067), and no note is ever moved or removed
//! (ZAM-036).

use super::client::Error;
use super::note::{flow_list, month_of_created, scalar, MY_NOTES};
use super::sync::index_where;
use crate::addons::layout;
use crate::fsutil;
use crate::markdown;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// The keys of a contact note that the sync writes, in this order.
const OWNED: [&str; 15] = ["type", "source", "zammad-account", "zammad-user-id", "name", "email", "emails", "phone", "mobile", "department", "organization", "org-user-id", "zammad-role", "zammad-vip", "zammad-active"];

/// What the API gives of a user, as far as the token could read it (ZAM-061).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Contact {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) email: String,
    pub(crate) phone: String,
    pub(crate) mobile: String,
    pub(crate) department: String,
    pub(crate) organization: String,
    /// the organisation's user ID: the value of the account's user ID attribute (a custom attribute of the user record,
    /// ZAM-063); empty when none is set or the attribute is not configured
    pub(crate) org_user_id: String,
    /// `admin`, `agent` or `customer`; empty when the roles were not given
    pub(crate) role: String,
    pub(crate) vip: Option<bool>,
    pub(crate) active: Option<bool>,
    /// the creation time of the user record, as Zammad gives it
    pub(crate) created_at: String,
}

impl Contact {
    /// The contact of a user record with the name the tickets show (`name`); None for no contact: the system
    /// user (id 1), a record without an id or a name, and a robot (ZAM-062, `import::people::is_robot`).
    pub(crate) fn from_user(v: &Value, name: &str) -> Option<Contact> {
        let id = v["id"].as_u64().filter(|id| *id > 1)?;
        let text = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        let (email, login) = (text("email"), text("login"));
        let name = clean(name);
        if name.is_empty() || crate::import::people::is_robot(&email) || crate::import::people::is_robot(&login) {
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
            org_user_id: String::new(),
            role,
            vip: v["vip"].as_bool(),
            active: v["active"].as_bool(),
            created_at: text("created_at"),
        })
    }
}

/// The value of the user attribute `attr` of a user record as text: a string, or a number as it is written (`expand=true`
/// gives custom attributes as plain keys of the record, findings section 3); empty for none, `null` or a structure.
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

/// One entry of a front matter: its key and its lines as written.
fn entries(front: &[&str]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for l in front {
        let top = !l.starts_with([' ', '\t', '-', '#']) && l.contains(':');
        match (top, out.last_mut()) {
            (true, _) => out.push((l.split(':').next().unwrap_or("").trim().to_string(), vec![(*l).to_string()])),
            (false, Some(e)) => e.1.push((*l).to_string()),
            (false, None) => {}
        }
    }
    out
}

/// The note of a contact: new, or the update of one that exists (ZAM-061, ZAM-062). The keys the sync does not own
/// and the text after the front matter are carried over byte for byte; the addresses a note has stay in `emails`.
pub(crate) fn render(c: &Contact, account: &str, existing: Option<&str>) -> String {
    let (kept, body): (Vec<(String, Vec<String>)>, String) = match existing.map(|t| (t, markdown::front_matter_lines(t))) {
        Some((text, n)) if n >= 2 => {
            let all: Vec<&str> = text.split('\n').collect();
            let kept = entries(&all[1..n - 1]).into_iter().filter(|(k, _)| !OWNED.contains(&k.as_str())).collect();
            (kept, all[n.min(all.len())..].join("\n"))
        }
        _ => (Vec::new(), format!("\n# {}\n\n{MY_NOTES}\n", c.name)),
    };
    let mut emails: Vec<String> = Vec::new();
    for e in std::iter::once(c.email.clone()).chain(existing.map(|t| markdown::front_matter_values(t).into_iter().find(|(k, _)| k == "emails").map(|(_, v)| v).unwrap_or_default()).unwrap_or_default()) {
        let e = e.trim().to_string();
        if e.contains('@') && !emails.iter().any(|o| o.eq_ignore_ascii_case(&e)) {
            emails.push(e);
        }
    }
    let flag = |b: Option<bool>| b.map(|b| b.to_string()).unwrap_or_default();
    let lines: Vec<(&str, String)> = vec![
        ("type", "person".into()),
        ("source", "zammad".into()),
        ("zammad-account", scalar(account)),
        ("zammad-user-id", c.id.to_string()),
        ("name", scalar(&c.name)),
        ("email", if c.email.is_empty() { String::new() } else { scalar(&c.email) }),
        ("emails", if emails.is_empty() { String::new() } else { flow_list(&emails) }),
        ("phone", if c.phone.is_empty() { String::new() } else { scalar(&c.phone) }),
        ("mobile", if c.mobile.is_empty() { String::new() } else { scalar(&c.mobile) }),
        ("department", if c.department.is_empty() { String::new() } else { scalar(&c.department) }),
        ("organization", if c.organization.is_empty() { String::new() } else { scalar(&c.organization) }),
        ("org-user-id", if c.org_user_id.is_empty() { String::new() } else { scalar(&c.org_user_id) }),
        ("zammad-role", c.role.clone()),
        ("zammad-vip", flag(c.vip)),
        ("zammad-active", flag(c.active)),
    ];
    let mut out = String::from("---\n");
    // a key without a value is left out (ZAM-061)
    for (k, v) in lines.iter().filter(|(_, v)| !v.is_empty()) {
        out.push_str(&format!("{k}: {v}\n"));
    }
    for (_, ls) in &kept {
        out.extend(ls.iter().map(|l| format!("{l}\n")));
    }
    out.push_str("---\n");
    out.push_str(&body);
    out
}

/// The contacts book of one account in one vault: the notes it has, the ones it writes in a run, and the links to
/// them that the ticket notes use (ZAM-056).
pub(crate) struct Book {
    root: PathBuf,
    /// the folder of the book, vault-relative with `/`
    folder: String,
    account: String,
    /// the notes by Zammad user id: found by their front matter below the folder, so a note the person moved
    /// there is still the note (ADDON-012)
    notes: HashMap<u64, PathBuf>,
    /// the lower-case name of a person to the link to their note
    links: HashMap<String, String>,
    /// names that two notes of a run have: they are never linked, a link to the wrong person is worse than text
    clash: HashSet<String>,
    /// the attribute of a user that holds the organisation's user ID (ZAM-063); empty: none
    user_id_field: String,
}

impl Book {
    /// The book in `folder` (vault-relative, below the addons folder and checked by the caller) of the vault at `root`.
    pub(crate) fn open(root: &Path, folder: &str, account: &str) -> Book {
        let notes = index_where(&root.join(folder), |get| {
            if get("type").as_deref() != Some("person") || get("source").as_deref() != Some("zammad") || get("zammad-account").as_deref() != Some(account) {
                return None;
            }
            get("zammad-user-id").and_then(|v| v.parse().ok())
        });
        Book { root: root.to_path_buf(), folder: folder.to_string(), account: account.to_string(), notes, links: HashMap::new(), clash: HashSet::new(), user_id_field: String::new() }
    }

    /// The book reads the organisation's user ID from this attribute of a user into `org-user-id` (ZAM-063).
    pub(crate) fn with_user_id_field(mut self, attr: &str) -> Book {
        self.user_id_field = attr.trim().to_string();
        self
    }

    /// The notes the book has, in the order of their Zammad user ids (the matching reads them, ZAM-065).
    pub(crate) fn paths(&self) -> Vec<PathBuf> {
        self.ids().into_iter().filter_map(|id| self.notes.get(&id).cloned()).collect()
    }

    /// The book has a note of this account.
    pub(crate) fn any(&self) -> bool {
        !self.notes.is_empty()
    }

    /// Whether the book has a note of this Zammad user.
    pub(crate) fn has(&self, id: u64) -> bool {
        self.notes.contains_key(&id)
    }

    /// The Zammad user ids of the notes the book has, in order.
    pub(crate) fn ids(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.notes.keys().copied().collect();
        ids.sort_unstable();
        ids
    }

    /// The links of the people written or looked at in this run, by lower-case name.
    pub(crate) fn links(&self) -> &HashMap<String, String> {
        &self.links
    }

    /// Write the note of the user `v` (named `name` in the tickets): a new one, or the update of its note where it
    /// is (ZAM-061, ZAM-062). A user with no contact (the system user, a robot) gets none. `written` counts the
    /// notes that were made or changed.
    pub(crate) fn write(&mut self, v: &Value, name: &str, written: &mut u32) -> Result<(), Error> {
        let Some(mut c) = Contact::from_user(v, name) else { return Ok(()) };
        c.org_user_id = attribute(v, &self.user_id_field);
        let existing = self.notes.get(&c.id).cloned();
        let old = match &existing {
            Some(p) => Some(fsutil::read_to_string(p).map_err(|e| Error::Setup(format!("could not read {}: {e}", p.display())))?),
            None => None,
        };
        let text = render(&c, &self.account, old.as_deref());
        let path = existing.unwrap_or_else(|| self.new_path(&c));
        if old.as_deref() != Some(text.as_str()) {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| Error::Setup(format!("could not make {}: {e}", dir.display())))?;
            }
            fsutil::write_atomic(&path, text.as_bytes()).map_err(|e| Error::Setup(format!("could not write {}: {e}", path.display())))?;
            *written += 1;
        }
        self.link(&c.name, &path);
        self.notes.insert(c.id, path);
        Ok(())
    }

    /// Remember the link to the note of the person called `name`; a name that two people have is not linked.
    fn link(&mut self, name: &str, path: &Path) {
        let key = name.to_lowercase();
        let rel = path.strip_prefix(&self.root).unwrap_or(path).with_extension("");
        let link = format!("[[{}|{name}]]", crate::vault::rel_to_string(&rel));
        if self.clash.contains(&key) {
            return;
        }
        match self.links.get(&key) {
            Some(old) if *old != link => {
                self.links.remove(&key);
                self.clash.insert(key);
            }
            _ => {
                self.links.insert(key, link);
            }
        }
    }

    /// The path of the note of a user that has none: `<book>/<YYYY>/<MM>/<name>.md` of the month the user was
    /// created in, in this computer's zone (ADDON-010); a record without a creation time has no date of its own, so it
    /// goes to the month it is first written in (`kept_month`). A number is added when the name is taken (ADDON-013),
    /// and on Windows the name is shortened when the path would pass 260 characters (ADDON-026).
    fn new_path(&self, c: &Contact) -> PathBuf {
        let month = month_of_created(&c.created_at).unwrap_or_else(|| layout::kept_month(None, crate::time::now()));
        let dir = Path::new(&self.folder);
        let notes = self.root.join(layout::notes_dir(dir, None, month).unwrap_or_else(|_| dir.to_path_buf()));
        let stem = fsutil::portable_name(&c.name, fsutil::MADE_NAME_MAX.saturating_sub(3));
        let name = if stem.trim().is_empty() { format!("zammad user {}.md", c.id) } else { layout::fit_name(layout::platform_limit(), &notes, &self.root.join(layout::data_dir(dir, month)), 0, "", &stem, ".md") };
        notes.join(layout::free_name(&notes, &name, false))
    }
}

#[cfg(test)]
#[path = "people_tests.rs"]
mod tests;
