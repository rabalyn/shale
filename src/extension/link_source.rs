//! The host's side of the add-ons that declare `[link_source]` (feature `link-source`, #1584, EXT-448, ADR-0085): which accounts have cards
//! ([`AddonsApp::link_sources`]), the feature in the host's hello ([`features`]) and the requests ([`AddonsApp::ask_link_card`],
//! [`AddonsApp::poll_links`]). No add-on is named here. Nothing waits: a request goes over the add-on's [`AddonLink`], which starts the helper,
//! and its answer is looked at, with no wait, at the next poll. A request without an answer is given up after [`GIVE_UP_SECS`]. No address is
//! logged.

use super::accounts::{logins, model};
use super::app::target::record_of;
use super::app::AddonsApp;
use super::chat::link::AddonLink;
use super::chat::ChatLink;
use super::host::Pending;
use crate::link_card::{Key, Source, Why};
use crate::logins::Login;
use serde_json::{Map, Value};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, AccountRecord, InvokeParams, LinkCardAnswer, LinkCardParams, Manifest, LINK_CARD};
use std::sync::Arc;
use std::time::Duration;

/// After this long (seconds of the caller's clock, both steps together) a request is given up. The host's own limit for one web request
/// of an add-on is curl's `--max-time` (`http_curl::request_hop`, reached from `send` in `extension/net.rs`): 30 s, and 300 s where the
/// answer may be a big one (`http-read`), for each redirect hop. A card is small answers only, so this is four of the shorter ones.
const GIVE_UP_SECS: i64 = 120;

/// The features the host offers an add-on with this manifest: `link-source` for one that declares a link source.
pub fn features(manifest: Option<&Manifest>) -> Vec<&'static str> {
    manifest.and_then(|m| m.link_source.as_ref()).map(|_| feature::LINK_SOURCE).into_iter().collect()
}

impl AddonsApp {
    /// The accounts of the installed add-ons that declare a link source, switched on or not (EXT-437). An account that names a login
    /// of `registry` has that login's address (EXT-194). From memory: no add-on is asked or started.
    pub fn link_sources(&self, addons: &Map<String, Value>, registry: &[Login], enabled: &[String]) -> Vec<Source> {
        let mut out = Vec::new();
        for shipped in self.installed() {
            let Some(manifest) = self.manifest(&shipped.id) else { continue };
            let Some(decl) = &manifest.link_source else { continue };
            let on = enabled.contains(&shipped.id);
            for account in model::read(addons, &shipped.id) {
                let record = record_of(&logins::resolve(&account, registry), Some(&manifest));
                out.push(Source { addon: shipped.id.clone(), name: decl.name.clone(), account: account.id, record, card_paths: decl.card_paths.clone(), on });
            }
        }
        out
    }

    /// Asks for the card of `key` at `now` (Unix seconds); `link` is the one of its add-on and `record` the settings of its account.
    pub fn ask_link_card(&mut self, link: Arc<AddonLink>, key: &Key, record: &AccountRecord, now: i64) {
        self.link_asker.card(link, key, record, now);
    }

    /// The answers that arrived, each checked (EXT-432), and the requests given up at `now`. No wait.
    pub fn poll_links(&mut self, now: i64) -> Vec<(Key, Result<LinkCardAnswer, Why>)> {
        let mut asker = std::mem::take(&mut self.link_asker);
        let done = asker.poll(now, |addon| self.negotiated_has(addon, feature::LINK_SOURCE));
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
    /// When the first step began.
    began: i64,
}

/// The requests of the link sources that are on their way.
#[derive(Default)]
pub struct Asker {
    flights: Vec<Flight>,
}

impl Asker {
    /// First tells the helper the settings of the account: an `invoke` with the action `account` and the record, as for the forge
    /// (FRG-114). This also starts the helper. `link/card` goes out when it is answered.
    fn card(&mut self, link: Arc<AddonLink>, key: &Key, record: &AccountRecord, now: i64) {
        let params = InvokeParams { account: key.account.clone(), action: "account".into(), items: Vec::new(), params: Value::Null, record: Some(record.clone()) };
        // (strings and settings: it cannot fail; a null would be refused by the helper)
        let params = serde_json::to_value(params).unwrap_or(Value::Null);
        let step = Step::Told(ChatLink::request(link.as_ref(), methods::INVOKE, params));
        self.flights.push(Flight { key: key.clone(), link, step, began: now });
    }

    /// Whether an answer is waited for.
    pub fn waiting(&self) -> bool {
        !self.flights.is_empty()
    }

    /// Takes each request a step further and returns the ones that ended. `offers` says whether a running add-on listed
    /// `link-source`: one that did not is never sent `link/card` (EXT-430). One that began [`GIVE_UP_SECS`] before `now` ends as failed
    /// and its answer, should it still come, is dropped.
    fn poll(&mut self, now: i64, offers: impl Fn(&str) -> bool) -> Vec<(Key, Result<LinkCardAnswer, Why>)> {
        let mut done = Vec::new();
        let mut left = Vec::new();
        for mut flight in std::mem::take(&mut self.flights) {
            if now - flight.began >= GIVE_UP_SECS {
                done.push((flight.key, Err(Why::Failed)));
                continue;
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link_card::Cards;

    // spec: EXT-439
    #[test]
    fn ext_439_a_request_without_an_answer_ends_as_failed_and_the_next_opening_asks_again() {
        // no helper: what is sent waits, and `refuse` answers what waits by then
        let link = Arc::new(AddonLink::new("silent"));
        let record = AccountRecord { url: "https://box.example.org".into(), ..Default::default() };
        let source = Source { addon: "silent".into(), name: "Silent".into(), account: "a1".into(), record: record.clone(), card_paths: vec!["/d/{id}/".into()], on: true };
        let mut cards = Cards::default();
        cards.set_sources(vec![source]);
        let key = cards.key_for("https://box.example.org/d/1/").expect("the address has a card");
        let mut asker = Asker::default();
        assert!(cards.open(&key, 1000));
        asker.card(link.clone(), &key, &record, 1000);
        assert!(asker.poll(1000, |_| true).is_empty());
        // the first step is answered and the card never is: the time of both counts together
        link.refuse("the first step is answered");
        assert!(asker.poll(1000 + GIVE_UP_SECS - 1, |_| true).is_empty());
        assert!(asker.waiting());
        let done = asker.poll(1000 + GIVE_UP_SECS, |_| true);
        assert_eq!(done, vec![(key.clone(), Err(Why::Failed))]);
        assert!(!asker.waiting(), "nothing is waited for afterwards");
        link.refuse("late");
        assert!(asker.poll(1000 + GIVE_UP_SECS, |_| true).is_empty(), "a late answer is dropped");
        for (key, answer) in done {
            cards.answered(&key, answer, 1000 + GIVE_UP_SECS);
        }
        assert!(cards.open(&key, 1001 + GIVE_UP_SECS), "asked again");
    }

    // spec: EXT-439
    #[test]
    fn ext_439_a_first_step_without_an_answer_ends_too() {
        let link = Arc::new(AddonLink::new("mute"));
        let key = Key { addon: "mute".into(), account: "a1".into(), url: "https://box.example.org/d/1/".into() };
        let mut asker = Asker::default();
        asker.card(link, &key, &AccountRecord::default(), 50);
        assert_eq!(asker.poll(50 + GIVE_UP_SECS, |_| true), vec![(key, Err(Why::Failed))]);
        assert!(!asker.waiting());
    }
}
