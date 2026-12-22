//! The host's side of the add-ons that declare `[link_source]` (feature `link-source`, #1584, EXT-448, ADR-0085): which accounts have cards
//! ([`AddonsApp::link_sources`]), the feature in the host's hello ([`features`]) and the requests ([`AddonsApp::ask_link_card`],
//! [`AddonsApp::poll_links`]). No add-on is named here. Nothing waits: a request goes over the add-on's [`AddonLink`], which starts the helper,
//! and its answer is looked at, with no wait, at the next poll. No address is logged.

use super::accounts::model;
use super::app::target::record_of;
use super::app::AddonsApp;
use super::chat::link::AddonLink;
use super::chat::ChatLink;
use super::host::Pending;
use crate::link_card::{Key, Source, Why};
use serde_json::{Map, Value};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, AccountRecord, InvokeParams, LinkCardAnswer, LinkCardParams, Manifest, LINK_CARD};
use std::sync::Arc;
use std::time::Duration;

/// The features the host offers an add-on with this manifest: `link-source` for one that declares a link source.
pub fn features(manifest: Option<&Manifest>) -> Vec<&'static str> {
    manifest.and_then(|m| m.link_source.as_ref()).map(|_| feature::LINK_SOURCE).into_iter().collect()
}

impl AddonsApp {
    /// The accounts of the installed add-ons that declare a link source, switched on or not (EXT-437). From memory: no add-on is
    /// asked or started.
    pub fn link_sources(&self, addons: &Map<String, Value>, enabled: &[String]) -> Vec<Source> {
        let mut out = Vec::new();
        for shipped in self.installed() {
            let Some(manifest) = self.manifest(&shipped.id) else { continue };
            let Some(decl) = &manifest.link_source else { continue };
            let on = enabled.contains(&shipped.id);
            for account in model::read(addons, &shipped.id) {
                let record = record_of(&account, Some(&manifest));
                out.push(Source { addon: shipped.id.clone(), name: decl.name.clone(), account: account.id, record, card_paths: decl.card_paths.clone(), on });
            }
        }
        out
    }

    /// Asks for the card of `key`; `link` is the one of its add-on and `record` the settings of its account.
    pub fn ask_link_card(&mut self, link: Arc<AddonLink>, key: &Key, record: &AccountRecord) {
        self.link_asker.card(link, key, record);
    }

    /// The answers that arrived, each checked (EXT-432). No wait.
    pub fn poll_links(&mut self) -> Vec<(Key, Result<LinkCardAnswer, Why>)> {
        let mut asker = std::mem::take(&mut self.link_asker);
        let done = asker.poll(|addon| self.negotiated_has(addon, feature::LINK_SOURCE));
        self.link_asker = asker;
        done
    }
}

/// How far a request is.
enum Step {
    /// The helper was told the account's settings; it is up and its features are known when this is answered.
    Told(Pending),
    Card(Pending),
}

/// A request that is on its way.
struct Flight {
    key: Key,
    link: Arc<AddonLink>,
    step: Step,
}

/// The requests of the link sources that are on their way.
#[derive(Default)]
pub struct Asker {
    flights: Vec<Flight>,
}

impl Asker {
    /// First tells the helper the settings of the account: an `invoke` with the action `account` and the record, as for the forge
    /// (FRG-114). This also starts the helper. `link/card` goes out when it is answered.
    fn card(&mut self, link: Arc<AddonLink>, key: &Key, record: &AccountRecord) {
        let params = InvokeParams { account: key.account.clone(), action: "account".into(), items: Vec::new(), params: Value::Null, record: Some(record.clone()) };
        // (strings and settings: it cannot fail; a null would be refused by the helper)
        let params = serde_json::to_value(params).unwrap_or(Value::Null);
        let step = Step::Told(ChatLink::request(link.as_ref(), methods::INVOKE, params));
        self.flights.push(Flight { key: key.clone(), link, step });
    }

    /// Whether an answer is waited for.
    pub fn waiting(&self) -> bool {
        !self.flights.is_empty()
    }

    /// Takes each request a step further and returns the ones that ended. `offers` says whether a running add-on listed
    /// `link-source`: one that did not is never sent `link/card` (EXT-430).
    fn poll(&mut self, offers: impl Fn(&str) -> bool) -> Vec<(Key, Result<LinkCardAnswer, Why>)> {
        let mut done = Vec::new();
        let mut left = Vec::new();
        for mut flight in std::mem::take(&mut self.flights) {
            // (a helper that does not know the action says so: nothing is lost)
            if matches!(&flight.step, Step::Told(p) if p.wait(Duration::ZERO).is_some()) {
                if !offers(&flight.key.addon) {
                    done.push((flight.key, Err(Why::Failed)));
                    continue;
                }
                flight.step = Step::Card(send_card(&flight.link, &flight.key));
            }
            let answer = match &flight.step {
                Step::Card(p) => p.wait(Duration::ZERO),
                Step::Told(_) => None,
            };
            match answer {
                Some(result) => done.push((flight.key, checked(result.ok()))),
                None => left.push(flight),
            }
        }
        self.flights = left;
        done
    }

    /// The account is gone or changed: an answer for it is not waited for any more.
    pub fn forget(&mut self, addon: &str, account: &str) {
        self.flights.retain(|f| f.key.addon != addon || f.key.account != account);
    }
}

fn send_card(link: &AddonLink, key: &Key) -> Pending {
    let params = serde_json::to_value(LinkCardParams { account: key.account.clone(), url: key.url.clone() }).unwrap_or(Value::Null);
    ChatLink::request(link, LINK_CARD, params)
}

/// The answer of `link/card`: none came (the request failed), or one that is checked as a whole.
fn checked(value: Option<Value>) -> Result<LinkCardAnswer, Why> {
    let value = value.ok_or(Why::Failed)?;
    let answer: LinkCardAnswer = serde_json::from_value(value).map_err(|_| Why::Refused)?;
    answer.validate().map_err(|_| Why::Refused)?;
    Ok(answer)
}
