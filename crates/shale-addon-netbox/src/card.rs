//! `link/card` (NBX-007, NBX-008): the address of a page of NetBox is read back to a type and a number, the object is read once, and its
//! fields that have a value become the card. Comments and custom fields are not asked for.

use crate::account::{AccountConfig, Base};
use crate::clean;
use crate::kinds::{named, Field, Kind, KINDS};
use crate::net::{get, token_refused, Failure, Net};
use serde_json::Value;
use shale_source_protocol::{LinkCard, LinkCardAnswer, LinkField, LinkNoCard, MAX_LINK_FIELDS, MAX_LINK_FIELD_TEXT, MAX_LINK_LINE, MAX_LINK_TAGS};

/// The number of an object as an address writes it: digits, not beginning with 0.
fn number(text: &str) -> Option<u64> {
    let plain = !text.is_empty() && text.len() <= 18 && !text.starts_with('0') && text.bytes().all(|b| b.is_ascii_digit());
    plain.then(|| text.parse().ok()).flatten()
}

/// The type and number of the object whose page `url` is, on the NetBox at `base`: exactly `<base>/<app>/<type>/<id>/`.
pub fn object_of(base: &Base, url: &str) -> Option<(&'static Kind, u64)> {
    let rest = base.below(url)?.strip_prefix('/')?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let (path, id) = rest.rsplit_once('/')?;
    Some((KINDS.iter().find(|k| k.path == path)?, number(id)?))
}

fn field(object: &Value, f: &Field) -> Option<LinkField> {
    let raw = (f.read)(object);
    let text = if f.long { clean::block(&raw, MAX_LINK_FIELD_TEXT) } else { clean::line(&raw, MAX_LINK_FIELD_TEXT) };
    (!text.is_empty()).then(|| LinkField { key: f.key.into(), label: f.label.into(), text })
}

fn card(kind: &Kind, object: &Value, id: u64) -> LinkCard {
    let tags = object["tags"].as_array().map(Vec::as_slice).unwrap_or_default();
    LinkCard {
        title: kind.title(object, id),
        kind: kind.label.into(),
        state: clean::line(&named(&object["status"]), MAX_LINK_LINE),
        fields: kind.fields.iter().filter_map(|f| field(object, f)).take(MAX_LINK_FIELDS).collect(),
        tags: tags.iter().map(|t| clean::line(&named(t), MAX_LINK_LINE)).filter(|t| !t.is_empty()).take(MAX_LINK_TAGS).collect(),
        changed: clean::time(object["last_updated"].as_str().unwrap_or_default()),
        picture: None,
    }
}

pub fn run(net: &dyn Net, account: &AccountConfig, url: &str) -> Result<LinkCardAnswer, String> {
    let (kind, id) = object_of(&account.base, url).ok_or("This address is not a page of an object of this NetBox.")?;
    let asked = account.base.api(&format!("{}/{id}/?fields={}", kind.path, kind.card_fields));
    let reason = match get(net, &account.id, asked) {
        Ok(object) if object["id"].as_u64() == Some(id) => return Ok(LinkCardAnswer::Card(card(kind, &object, id))),
        Ok(_) | Err(Failure::NotNetbox) => return Err(Failure::NotNetbox.words(kind.plural)),
        Err(Failure::Refused) => LinkNoCard::RefusedKey,
        Err(Failure::Forbidden) if token_refused(net, &account.id, account.base.api("status/")) => LinkNoCard::RefusedKey,
        Err(Failure::Forbidden) => LinkNoCard::Forbidden,
        Err(Failure::Missing) => LinkNoCard::Gone,
        Err(Failure::Busy | Failure::Server(_) | Failure::Unreachable | Failure::Certificate) => LinkNoCard::Offline,
    };
    Ok(LinkCardAnswer::Reason(reason))
}

#[cfg(test)]
#[path = "card_tests.rs"]
mod tests;
