//! `link/card` (IMM-007, IMM-010): the address of a picture's page is read back to its id, the asset is read once and its albums once,
//! and what has a value becomes the card. The coordinates are never read.

use crate::account::AccountConfig;
use crate::asset::{asset_of, Asset, Media};
use crate::clean;
use crate::net::{get, Failure, Net};
use serde_json::Value;
use shale_source_protocol::{LinkCard, LinkCardAnswer, LinkField, LinkNoCard, MAX_LINK_FIELD_TEXT, MAX_LINK_LINE};
use std::sync::atomic::Ordering;

/// The most albums named on a card.
const MAX_ALBUMS: usize = 20;

/// The albums of an asset; none when they cannot be read. A key without the permission is not asked again.
fn albums(net: &dyn Net, account: &AccountConfig, id: &str) -> String {
    if account.no_albums.load(Ordering::Relaxed) {
        return String::new();
    }
    match get(net, &account.id, account.base.api(&format!("albums?assetId={id}"))) {
        Ok(answer) => {
            let all = answer.as_array().map(Vec::as_slice).unwrap_or_default();
            let named = all.iter().filter_map(|a| a["albumName"].as_str()).map(|n| clean::line(n, MAX_LINK_LINE));
            let names: Vec<String> = named.filter(|n| !n.is_empty()).take(MAX_ALBUMS).collect();
            clean::line(&names.join(", "), MAX_LINK_FIELD_TEXT)
        }
        Err(failure) => {
            if matches!(failure, Failure::Forbidden(_)) {
                account.no_albums.store(true, Ordering::Relaxed);
            }
            String::new()
        }
    }
}

fn card(account: &AccountConfig, asset: &Asset, albums: String) -> LinkCard {
    let fields = [
        ("name", "File name", asset.name.clone()),
        ("taken", "Taken", asset.taken()),
        ("place", "Place", asset.place()),
        ("camera", "Camera", asset.camera()),
        ("lens", "Lens", asset.lens()),
        ("exposure", "Exposure", asset.exposure()),
        ("size", "Size", asset.pixels()),
        ("bytes", "File size", asset.bytes()),
        ("albums", "Albums", albums),
        ("people", "People", asset.people()),
        ("description", "Description", asset.description()),
    ];
    let filled = fields.into_iter().filter(|(_, _, text)| !text.is_empty());
    LinkCard {
        title: asset.label().0,
        kind: asset.media.word().into(),
        state: String::new(),
        fields: filled.map(|(key, label, text)| LinkField { key: key.into(), label: label.into(), text }).collect(),
        tags: asset.tags(),
        changed: String::new(),
        picture: (asset.media != Media::Other).then(|| account.base.page(&asset.id)),
    }
}

/// The asset `id` as Immich has it now.
pub fn read(net: &dyn Net, account: &AccountConfig, id: &str) -> Result<Asset, Failure> {
    let answer: Value = get(net, &account.id, account.base.api(&format!("assets/{id}")))?;
    let asset = Asset::from_value(&answer).filter(|a| a.id.eq_ignore_ascii_case(id)).ok_or(Failure::NotImmich)?;
    account.remember(id, &asset.file_name());
    Ok(asset)
}

pub fn run(net: &dyn Net, account: &AccountConfig, url: &str) -> Result<LinkCardAnswer, String> {
    let id = asset_of(&account.base, url).ok_or("This address is not a page of a picture of this Immich.")?;
    let reason = match read(net, account, id) {
        Ok(asset) => return Ok(LinkCardAnswer::Card(card(account, &asset, albums(net, account, id)))),
        Err(Failure::Refused) => LinkNoCard::RefusedKey,
        Err(Failure::Forbidden(_)) => LinkNoCard::Forbidden,
        Err(Failure::Gone) => LinkNoCard::Gone,
        Err(Failure::Busy | Failure::Server(_) | Failure::Unreachable | Failure::Certificate) => LinkNoCard::Offline,
        Err(failure @ (Failure::NotImmich | Failure::SmartOff | Failure::TooBig)) => return Err(failure.words()),
    };
    Ok(LinkCardAnswer::Reason(reason))
}

#[cfg(test)]
#[path = "card_tests.rs"]
mod tests;
