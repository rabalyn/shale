//! `link/search` (IMM-003, IMM-004): Immich's search by file name and by description, and its smart search when the account has it on,
//! at most eight hits each, all at once; the names that begin with the text first, then those that hold it, the description hits and
//! the content hits, no picture twice. One search that fails does not hide the others; a refused key ends all.

use crate::account::AccountConfig;
use crate::asset::{Asset, Media};
use crate::clean;
use crate::net::{at_once, search, Failure, Net};
use serde_json::{json, Value};
use shale_source_protocol::{LinkHit, LinkSearchAnswer, MAX_LINK_HITS, MAX_LINK_LINE};
use std::collections::HashSet;
use std::sync::atomic::Ordering;

/// The most hits asked of one search.
const PER_SEARCH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    Name,
    Description,
    Content,
}

impl By {
    fn path(self) -> &'static str {
        match self {
            By::Name | By::Description => "search/metadata",
            By::Content => "search/smart",
        }
    }

    fn question(self, query: &str) -> Value {
        match self {
            By::Name => json!({"originalFileName": query, "size": PER_SEARCH, "withExif": true, "order": "desc"}),
            By::Description => json!({"description": query, "size": PER_SEARCH, "withExif": true, "order": "desc"}),
            By::Content => json!({"query": query, "size": PER_SEARCH, "withExif": true}),
        }
    }
}

fn found(net: &dyn Net, account: &AccountConfig, by: By, query: &str) -> Result<Vec<Asset>, Failure> {
    let url = account.base.api(by.path());
    let answer = search(net, &account.id, url, &by.question(query)).map_err(Failure::off_asset)?;
    let items = answer["assets"]["items"].as_array().ok_or(Failure::NotImmich)?;
    let assets = items.iter().take(PER_SEARCH).filter_map(Asset::from_value);
    Ok(assets.filter(|a| a.media != Media::Other && !a.trashed).collect())
}

/// A row: the title is the label of the link; the file name is in the detail when the label is the description (IMM-004).
fn hit(account: &AccountConfig, asset: &Asset) -> LinkHit {
    let (title, described) = asset.label();
    let name = if described { asset.name.clone() } else { String::new() };
    let parts: Vec<String> = [name, asset.day(), asset.city()].into_iter().filter(|p| !p.is_empty()).collect();
    LinkHit { title, detail: clean::line(&parts.join(" · "), MAX_LINK_LINE), kind: asset.media.word().into(), url: account.base.page(&asset.id), file: asset.media == Media::Picture, picture: asset.media != Media::Other }
}

/// 0 for a name that begins with the text, 1 for another name hit, 2 for a description hit, 3 for a content hit.
fn rank(by: By, asset: &Asset, query: &str) -> u8 {
    match by {
        By::Name if asset.name.to_lowercase().starts_with(query) => 0,
        By::Name => 1,
        By::Description => 2,
        By::Content => 3,
    }
}

pub fn run(net: &dyn Net, account: &AccountConfig, query: &str, limit: usize) -> Result<LinkSearchAnswer, String> {
    let query = query.trim();
    // (an empty text would list the whole library)
    if query.is_empty() {
        return Ok(LinkSearchAnswer::default());
    }
    let mut jobs = vec![By::Name, By::Description];
    if account.search_content && !account.smart_off.load(Ordering::Relaxed) {
        jobs.push(By::Content);
    }
    let answers = at_once(&jobs, |by| found(net, account, *by, query));
    let lower = query.to_lowercase();
    let (mut assets, mut failures, mut answered) = (Vec::new(), Vec::new(), false);
    for (by, answer) in jobs.iter().zip(answers) {
        match answer {
            Ok(found) => {
                answered = true;
                for asset in found {
                    assets.push((rank(*by, &asset, &lower), asset));
                }
            }
            Err(Failure::Refused) => return Err(Failure::Refused.words()),
            Err(Failure::SmartOff) => account.smart_off.store(true, Ordering::Relaxed),
            Err(failure) => failures.push(failure),
        }
    }
    if let Some(failure) = failures.first().filter(|_| !answered) {
        return Err(failure.words());
    }
    // (stable: within one rank Immich's order stays)
    assets.sort_by_key(|(rank, _)| *rank);
    let mut seen = HashSet::new();
    assets.retain(|(_, asset)| seen.insert(asset.id.clone()));
    assets.truncate(limit.min(MAX_LINK_HITS));
    let hits = assets.iter().map(|(_, asset)| {
        account.remember(&asset.id, &asset.file_name());
        hit(account, asset)
    });
    Ok(LinkSearchAnswer { hits: hits.collect() })
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
