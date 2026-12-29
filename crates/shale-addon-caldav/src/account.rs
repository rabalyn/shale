//! The account as the host sends it (EXT-104, EXT-194): its record holds the `url` of the login (the server), the id and name of the
//! login in the field `login`, and the optional `address` of the calendars. It holds no password: the host adds the login to every
//! request for this account's server (EXT-094).

use serde_json::Value;
use shale_source_protocol::AccountRecord;

/// What the add-on reads of an account's record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The address the discovery starts at: the optional `address` field, else the server of the login.
    pub entered: String,
}

impl Settings {
    /// The settings of a record, or what is wrong with it, in words.
    pub fn of(record: Option<&AccountRecord>) -> Result<Settings, String> {
        let record = record.ok_or("the request carries no `record` of the account")?;
        let text = |key: &str| record.values.get(key).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string();
        let address = text("address");
        let url = record.url.trim().to_string();
        let entered = if address.is_empty() { url } else { address };
        if entered.is_empty() {
            return Err("enter the server address: choose a login for this account".into());
        }
        Ok(Settings { entered })
    }
}
