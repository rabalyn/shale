//! The host's side of the add-ons that declare `[link_source]` (feature `link-source`, #1584, EXT-448, ADR-0085): which accounts have cards
//! ([`AddonsApp::link_sources`]), the feature in the host's hello ([`features`]), the sources of the registry of link sources ([`Searches`],
//! EXT-431, EXT-435) and the requests ([`AddonsApp::ask_link_card`], [`AddonsApp::poll_links`], [`AddonsApp::tick_link_searches`], which also
//! asks for the small pictures of rows and cards, EXT-457, EXT-458). No add-on is
//! named here. Nothing waits: a request goes over the add-on's [`AddonLink`], which starts the helper,
//! and its answer is looked at, with no wait, at the next poll. A request without an answer is given up after [`GIVE_UP_SECS`]. No address is
//! logged.

use super::accounts::{logins, model};
use super::app::target::record_of;
use super::app::AddonsApp;
use super::chat::link::AddonLink;
use super::chat::ChatLink;
use super::host::Pending;
use super::link_demo;
use crate::link_card::{on_server, Key, Source, Why};
use crate::link_picture::{At, Pictures, Refused};
use crate::link_search::{self, Server};
use crate::logins::Login;
use crate::media::remake::Choice;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{
    feature, methods, AccountRecord, InvokeParams, LinkCardAnswer, LinkCardParams, LinkNoCard, LinkPictureAnswer, LinkPictureParams, LinkSearchAnswer, LinkSearchParams, Manifest, LINK_CARD, LINK_FILE_FORBIDDEN, LINK_PICTURE, LINK_SEARCH,
    MAX_LINK_HITS,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The setting of an add-on that holds the person's letter after `[[` (EXT-446).
const PREFIX_SETTING: &str = "link_prefix";
/// The settings of an add-on with a downloadable source for the size and location a download starts with (EXT-449).
const SIZE_SETTING: &str = "picture_size";
const LOCATION_SETTING: &str = "picture_location";

/// After this long (seconds of the caller's clock, both steps together) a request is given up. The host's own limit for one web request
/// of an add-on is curl's `--max-time` (`http_curl::request_hop`, reached from `send` in `extension/net.rs`): 30 s, and 300 s where the
/// answer may be a big one (`http-read`), for each redirect hop. A card is small answers only, so this is four of the shorter ones.
const GIVE_UP_SECS: i64 = 120;

/// The features the host offers an add-on with this manifest: `link-source` and `link-picture` for one that declares a link source.
pub fn features(manifest: Option<&Manifest>) -> Vec<&'static str> {
    match manifest.and_then(|m| m.link_source.as_ref()) {
        Some(_) => vec![feature::LINK_SOURCE, feature::LINK_PICTURE, feature::LINK_MORE],
        None => Vec::new(),
    }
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

    /// The add-ons that are listed in the registry of link sources (EXT-448): installed, switched on, with a `[link_source]` and an account.
    fn link_search_addons(&self, addons: &Map<String, Value>, registry: &[Login], enabled: &[String]) -> Vec<Listed> {
        let mut out = Vec::new();
        for shipped in self.installed().into_iter().filter(|s| enabled.contains(&s.id)) {
            let Some(manifest) = self.manifest(&shipped.id) else { continue };
            let Some(decl) = &manifest.link_source else { continue };
            let accounts: Vec<link_search::Account> = model::read(addons, &shipped.id).into_iter().map(|a| link_search::Account { record: record_of(&logins::resolve(&a, registry), Some(&manifest)), id: a.id, name: a.name }).collect();
            if accounts.is_empty() {
                continue;
            }
            let chosen = addons.get(&shipped.id).and_then(|v| v.get(PREFIX_SETTING)).and_then(Value::as_str).map(str::to_string);
            let declared = manifest.link_assist.clone().unwrap_or_default();
            let setting = |key| addons.get(&shipped.id).and_then(|v| v.get(key)).and_then(Value::as_str);
            let choice = crate::link_file::start_choice(setting(SIZE_SETTING), setting(LOCATION_SETTING));
            let insert = decl.insert.as_ref().map(|i| (i.label.clone(), i.icon.clone()));
            out.push(Listed { id: shipped.id.clone(), name: decl.name.clone(), icon: decl.icon.clone(), declared, chosen, accounts, choice, insert });
        }
        out
    }

    /// Lists the add-ons' link sources as the settings have them now (EXT-448): does something only when the installed set or a setting
    /// changed. `wake` asks for a frame.
    ///
    /// Gives the sources whose letter after `[[` newly is another one's, as (the source's name, the letter).
    pub fn follow_link_searches(&mut self, addons: &Map<String, Value>, registry: &[Login], enabled: &[String], wake: impl Fn() + Clone + Send + Sync + 'static) -> Vec<(String, String)> {
        let generation = self.installed_generation();
        if self.link_searches.seen.as_ref().is_some_and(|s| s.is(generation, addons, registry, enabled)) {
            return Vec::new();
        }
        let listed = self.link_search_addons(addons, registry, enabled);
        self.link_searches.list(listed, wake);
        self.link_searches.seen = Some(Seen { generation, addons: addons.clone(), logins: registry.to_vec(), enabled: enabled.to_vec() });
        self.link_searches.new_clashes()
    }

    /// The frame's work of the searches: the answers are taken in and what is due is sent. `clock` is that of the pause and of what is kept,
    /// `now` (Unix seconds) that of the limit of a request, and `link` gives the link of an add-on.
    pub fn tick_link_searches(&mut self, clock: Instant, now: i64, link: impl Fn(&str) -> Arc<AddonLink>) -> SearchTick {
        let mut tick = SearchTick::default();
        let mut searches = std::mem::take(&mut self.link_searches);
        if !searches.sources.is_empty() {
            self.run_searches(&mut searches, (clock, now), &link, &mut tick);
        }
        self.run_pictures(&mut searches, (clock, now), &link, &mut tick);
        tick.waiting = searches.asker.waiting() || searches.picture_asker.waiting();
        self.link_searches = searches;
        tick
    }

    fn run_searches(&mut self, searches: &mut Searches, (clock, now): (Instant, i64), link: &impl Fn(&str) -> Arc<AddonLink>, tick: &mut SearchTick) {
        for (ask, result) in searches.asker.poll(now, |ask| self.offers(ask), |addon| self.negotiated_has(addon, feature::LINK_MORE)) {
            tick.answered |= searches.answered(ask, result, clock);
        }
        let mut made_up = Vec::new();
        for (addon, server) in &searches.sources {
            let first = server.search().due(clock).into_iter().map(|(account, query)| (account, query, String::new()));
            let further = server.search().due_more();
            for (account, query, after) in first.chain(further) {
                let answer = self.link_demo.as_ref().map(|_| link_demo::search(addon, &query));
                let ask = Ask::Search { addon: addon.clone(), account: account.id, query, after, paged: false };
                match answer {
                    // (a screenshot run: nothing is sent)
                    Some(answer) => made_up.push((ask, answer)),
                    None => {
                        searches.asker.ask(link(addon), ask, &account.record, now);
                        tick.sent = true;
                    }
                }
            }
            tick.wake_in = [tick.wake_in, server.search().wake_in(clock)].into_iter().flatten().min();
        }
        for (ask, answer) in made_up {
            tick.answered |= searches.answered(ask, Ok(answer), clock);
        }
    }

    /// The small pictures (EXT-458): the answers are handed to the store, and those that are wished for are asked, of rows only once the
    /// open list came to rest, and none while a search of the add-on is out. An address outside the account's server is not asked.
    fn run_pictures(&mut self, searches: &mut Searches, (clock, now): (Instant, i64), link: &impl Fn(&str) -> Arc<AddonLink>, tick: &mut SearchTick) {
        for (ask, result) in searches.picture_asker.poll(now, |ask| self.offers(ask), |_| false) {
            if let Ask::Picture(key, number) = ask {
                searches.picture_answered(&key, number, result, now);
            }
        }
        let sources = &searches.sources;
        let due = searches.pictures.take_due(|key, at| {
            sources.iter().any(|(id, server)| {
                let search = server.search();
                *id == key.addon && !search.busy() && (at == At::Card || search.rested(clock))
            })
        });
        for (key, number) in due {
            let Some(record) = searches.record(&key).filter(|r| on_server(&key.url, &r.url)) else {
                searches.picture_answered(&key, number, Err(Why::Failed), now);
                continue;
            };
            match self.link_demo.as_ref().map(|_| link_demo::picture(&key.addon, &key.url)) {
                // (a screenshot run: nothing is sent)
                Some(answer) => searches.picture_answered(&key, number, Ok(answer), now),
                None => {
                    searches.picture_asker.ask(link(&key.addon), Ask::Picture(key, number), &record, now);
                    tick.sent = true;
                }
            }
        }
        let rests = searches.sources.iter().filter_map(|(_, server)| server.search().rest_in(clock));
        tick.wake_in = tick.wake_in.into_iter().chain(rests).min();
    }

    /// Whether the running add-on listed the feature that `ask` needs (EXT-430, EXT-457).
    fn offers(&self, ask: &Ask) -> bool {
        let needed = match ask {
            Ask::Picture(..) => feature::LINK_PICTURE,
            Ask::Card(_) | Ask::Search { .. } => feature::LINK_SOURCE,
        };
        self.negotiated_has(ask.addon(), needed)
    }

    /// The store of the small pictures, for what draws a card.
    pub fn link_pictures(&self) -> Pictures {
        self.link_searches.pictures.clone()
    }

    /// The made-up answer for the card of `key`, checked like a real one; none in every run but a screenshot run of the link sources.
    pub fn made_up_card(&self, key: &Key) -> Option<Result<LinkCardAnswer, Why>> {
        self.link_demo.as_ref().map(|_| checked(link_demo::card(&key.addon, &key.url)))
    }

    /// Asks for the card of `key` at `now` (Unix seconds); `link` is the one of its add-on and `record` the settings of its account.
    pub fn ask_link_card(&mut self, link: Arc<AddonLink>, key: &Key, record: &AccountRecord, now: i64) {
        self.link_asker.ask(link, Ask::Card(key.clone()), record, now);
    }

    /// The answers that arrived, each checked (EXT-432), and the requests given up at `now`. No wait.
    pub fn poll_links(&mut self, now: i64) -> Vec<(Key, Result<LinkCardAnswer, Why>)> {
        let mut asker = std::mem::take(&mut self.link_asker);
        let done = asker.poll(now, |ask| self.offers(ask), |_| false);
        self.link_asker = asker;
        done.into_iter()
            .filter_map(|(ask, result)| match ask {
                Ask::Card(key) => Some((key, result.and_then(checked))),
                Ask::Search { .. } | Ask::Picture(..) => None,
            })
            .collect()
    }
}

/// An add-on as the registry of link sources lists it.
struct Listed {
    id: String,
    name: String,
    icon: String,
    declared: String,
    chosen: Option<String>,
    accounts: Vec<link_search::Account>,
    choice: Choice,
    /// `[link_source.insert]`: the label and icon under which it is offered as something to insert (EXT-445)
    insert: Option<(String, String)>,
}

/// What the sources were listed for.
struct Seen {
    generation: u64,
    addons: Map<String, Value>,
    logins: Vec<Login>,
    enabled: Vec<String>,
}

impl Seen {
    fn is(&self, generation: u64, addons: &Map<String, Value>, logins: &[Login], enabled: &[String]) -> bool {
        self.generation == generation && self.addons == *addons && self.logins == logins && self.enabled == enabled
    }
}

/// What a frame has to do after [`AddonsApp::tick_link_searches`].
#[derive(Default)]
pub struct SearchTick {
    /// An answer changed what a list shows.
    pub answered: bool,
    /// A request was sent.
    pub sent: bool,
    /// An answer is waited for.
    pub waiting: bool,
    /// When the pause after the last key ends.
    pub wake_in: Option<Duration>,
}

/// The add-ons' entries of the registry of link sources, with their searches. What they keep is in memory and goes with them.
#[derive(Default)]
pub struct Searches {
    sources: Vec<(String, Arc<Server>)>,
    asker: Asker,
    seen: Option<Seen>,
    /// The add-ons whose clash was said.
    told: Vec<String>,
    /// The small pictures of rows and cards, the requests for them and how the window is woken when one is decoded.
    pictures: Pictures,
    picture_asker: Asker,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Searches {
    /// Registers `listed` and takes back what is no longer among them. An add-on whose accounts are as before keeps what it has read; any
    /// other starts empty.
    fn list(&mut self, listed: Vec<Listed>, wake: impl Fn() + Clone + Send + Sync + 'static) {
        self.wake = Some(Arc::new(wake.clone()));
        for (id, _) in self.sources.iter().filter(|(id, _)| !listed.iter().any(|l| l.id == *id)) {
            crate::link_prefix::unregister(id);
            self.asker.forget_addon(id);
            self.picture_asker.forget_addon(id);
            self.pictures.forget_addon(id);
        }
        let mut sources = Vec::new();
        for new in listed {
            let kept = self.sources.iter().find(|(id, s)| *id == new.id && s.search().accounts() == new.accounts.as_slice());
            let server = match kept {
                Some((_, server)) => server.clone(),
                None => {
                    self.asker.forget_addon(&new.id);
                    self.picture_asker.forget_addon(&new.id);
                    self.pictures.forget_addon(&new.id);
                    Arc::new(Server::new(&new.name, new.accounts, Box::new(wake.clone())).with_pictures(&new.id, self.pictures.clone()))
                }
            };
            server.set_start_choice(new.choice);
            let shown = crate::link_prefix::Shown { name: &new.name, icon: &new.icon };
            crate::link_prefix::register(&new.id, shown, &new.declared, new.chosen.as_deref(), server.clone());
            crate::link_prefix::offer_insert(&new.id, new.insert.as_ref().map(|(label, icon)| crate::link_prefix::Shown { name: label, icon }));
            sources.push((new.id, server));
        }
        self.sources = sources;
    }

    /// The listed sources whose letter is another one's and was not said yet, as (name, letter); each is said once for as long as it is so.
    fn new_clashes(&mut self) -> Vec<(String, String)> {
        let entries = crate::link_prefix::entries();
        let clashing: Vec<(String, String)> = crate::link_prefix::clashes().into_iter().filter(|(owner, prefix)| !prefix.is_empty() && self.sources.iter().any(|(id, _)| id == owner)).collect();
        let new = clashing.iter().filter(|(owner, _)| !self.told.contains(owner));
        let said = new.filter_map(|(owner, prefix)| Some((entries.iter().find(|e| e.owner == *owner)?.name.clone(), prefix.clone()))).collect();
        self.told = clashing.into_iter().map(|(owner, _)| owner).collect();
        said
    }

    /// Takes every entry back: the vault is another one.
    pub fn clear(&mut self) {
        self.list(Vec::new(), || {});
        // (a card that still holds the store finds it empty)
        self.pictures.clear();
        *self = Searches::default();
    }

    /// Drops the pictures of an account that changed or is gone, and their requests.
    pub fn forget_pictures(&mut self, addon: &str, account: &str) {
        self.picture_asker.forget(addon, account);
        self.pictures.forget_account(addon, account);
    }

    /// The settings of the account of `key`, when its add-on is listed.
    fn record(&self, key: &Key) -> Option<AccountRecord> {
        let (_, server) = self.sources.iter().find(|(id, _)| *id == key.addon)?;
        let search = server.search();
        let record = search.accounts().iter().find(|a| a.id == key.account).map(|a| a.record.clone());
        record
    }

    /// Hands the answer of a picture to the store, checked (EXT-457): the bytes, or why there are none.
    fn picture_answered(&self, key: &Key, number: u64, result: Result<Value, Why>, now: i64) {
        let bytes = match result {
            Err(Why::Reason(LinkNoCard::Forbidden)) => Err(Refused::Forbidden),
            result => result.and_then(checked::<LinkPictureAnswer>).ok().and_then(|a| strict_base64(&a.data_base64)).ok_or(Refused::Failed),
        };
        let wake = self.wake.clone();
        self.pictures.answered(key, number, bytes, now, move || {
            if let Some(wake) = wake {
                wake();
            }
        });
    }

    /// Hands an answer to its source; true when there is one for it.
    fn answered(&mut self, ask: Ask, result: Result<Value, Why>, clock: Instant) -> bool {
        let Ask::Search { addon, account, query, after, paged } = ask else { return false };
        let Some((_, server)) = self.sources.iter().find(|(id, _)| *id == addon) else { return false };
        // (checked as a whole: an answer over its limits is a failure, EXT-431)
        let answer = result.and_then(checked::<LinkSearchAnswer>).ok();
        if paged {
            server.search().page_answered(&account, &query, &after, answer.as_ref(), clock);
        } else {
            server.search().answered(&account, &query, answer.as_ref().map(|a| a.hits.as_slice()), clock);
        }
        true
    }
}

/// How far a request is.
enum Step {
    /// The helper was told the account's settings; it is up and its features are known when this is answered.
    Told(Pending),
    Asked(Pending),
}

/// What is asked of an add-on.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Card(Key),
    Search {
        addon: String,
        account: String,
        query: String,
        /// the cursor of the page; empty for the first one
        after: String,
        /// set when the request is sent: the add-on gives pages (`link-more`)
        paged: bool,
    },
    /// A small picture, under the number of the store's request.
    Picture(Key, u64),
}

impl Ask {
    fn addon(&self) -> &str {
        match self {
            Ask::Card(key) | Ask::Picture(key, _) => &key.addon,
            Ask::Search { addon, .. } => addon,
        }
    }

    fn account(&self) -> &str {
        match self {
            Ask::Card(key) | Ask::Picture(key, _) => &key.account,
            Ask::Search { account, .. } => account,
        }
    }

    /// Notes of a search whether its add-on gives pages; false for a further page of one that does not.
    fn page(&mut self, pages: impl Fn(&str) -> bool) -> bool {
        let Ask::Search { addon, after, paged, .. } = self else { return true };
        *paged = pages(addon);
        *paged || after.is_empty()
    }

    /// The request that follows the account's settings. (Strings and a number: it cannot fail to be written; a null would be refused.)
    fn send(&self, link: &AddonLink) -> Pending {
        let (method, params) = match self {
            Ask::Card(key) => (LINK_CARD, serde_json::to_value(LinkCardParams { account: key.account.clone(), url: key.url.clone() })),
            Ask::Search { account, query, after, paged, .. } => {
                let limit = if *paged { MAX_LINK_HITS } else { crate::link_prefix::MAX_ROWS };
                let cursor = paged.then(|| after.clone());
                (LINK_SEARCH, serde_json::to_value(LinkSearchParams { account: account.clone(), query: query.clone(), limit: limit as u32, cursor }))
            }
            Ask::Picture(key, _) => (LINK_PICTURE, serde_json::to_value(LinkPictureParams { account: key.account.clone(), url: key.url.clone() })),
        };
        ChatLink::request(link, method, params.unwrap_or(Value::Null))
    }
}

/// A request that is on its way.
struct Flight {
    ask: Ask,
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
    /// (FRG-114). This also starts the helper. The request of `ask` goes out when it is answered.
    fn ask(&mut self, link: Arc<AddonLink>, ask: Ask, record: &AccountRecord, now: i64) {
        let params = InvokeParams { account: ask.account().to_string(), action: "account".into(), items: Vec::new(), params: Value::Null, record: Some(record.clone()) };
        // (strings and settings: it cannot fail; a null would be refused by the helper)
        let params = serde_json::to_value(params).unwrap_or(Value::Null);
        let step = Step::Told(ChatLink::request(link.as_ref(), methods::INVOKE, params));
        self.flights.push(Flight { ask, link, step, began: now });
    }

    /// Whether an answer is waited for.
    pub fn waiting(&self) -> bool {
        !self.flights.is_empty()
    }

    /// Takes each request a step further and returns the ones that ended, each with the answer as it came. `offers` says whether a running
    /// add-on listed the feature a request needs: one that did not is never sent it (EXT-430, EXT-457). One that began [`GIVE_UP_SECS`]
    /// before `now` ends as failed and its answer, should it still come, is dropped. Of a picture, that the key may not is kept apart. `pages` says whether
    /// the add-on of that id listed `link-more`: a search is then sent with a cursor; a further page is not sent to one that did not.
    fn poll(&mut self, now: i64, offers: impl Fn(&Ask) -> bool, pages: impl Fn(&str) -> bool) -> Vec<(Ask, Result<Value, Why>)> {
        let mut done = Vec::new();
        let mut left = Vec::new();
        for mut flight in std::mem::take(&mut self.flights) {
            if now - flight.began >= GIVE_UP_SECS {
                done.push((flight.ask, Err(Why::Failed)));
                continue;
            }
            // (a helper that does not know the action says so: nothing is lost)
            if matches!(&flight.step, Step::Told(p) if p.wait(Duration::ZERO).is_some()) {
                if !offers(&flight.ask) || !flight.ask.page(&pages) {
                    done.push((flight.ask, Err(Why::Failed)));
                    continue;
                }
                flight.step = Step::Asked(flight.ask.send(&flight.link));
            }
            let answer = match &flight.step {
                Step::Asked(p) => p.wait(Duration::ZERO),
                Step::Told(_) => None,
            };
            match answer {
                Some(result) => {
                    let result = result.map_err(|e| match &flight.ask {
                        Ask::Picture(..) if e.code == LINK_FILE_FORBIDDEN => Why::Reason(LinkNoCard::Forbidden),
                        _ => Why::Failed,
                    });
                    done.push((flight.ask, result));
                }
                None => left.push(flight),
            }
        }
        self.flights = left;
        done
    }

    /// The account is gone or changed: an answer for it is not waited for any more.
    pub fn forget(&mut self, addon: &str, account: &str) {
        self.flights.retain(|f| f.ask.addon() != addon || f.ask.account() != account);
    }

    fn forget_addon(&mut self, addon: &str) {
        self.flights.retain(|f| f.ask.addon() != addon);
    }
}

/// The bytes of standard base64 with its padding; none for anything else.
fn strict_base64(text: &str) -> Option<Vec<u8>> {
    let data = text.trim_end_matches('=');
    let whole = text.len().is_multiple_of(4) && text.len() - data.len() <= 2;
    let alphabet = data.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/');
    (whole && alphabet).then(|| crate::encoding::base64_decode(text.as_bytes()))
}

/// An answer, checked as a whole.
fn checked<T: DeserializeOwned + Validate>(value: Value) -> Result<T, Why> {
    let answer: T = serde_json::from_value(value).map_err(|_| Why::Refused)?;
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
        asker.ask(link.clone(), Ask::Card(key.clone()), &record, 1000);
        assert!(asker.poll(1000, |_| true, |_| false).is_empty());
        // the first step is answered and the card never is: the time of both counts together
        link.refuse("the first step is answered");
        assert!(asker.poll(1000 + GIVE_UP_SECS - 1, |_| true, |_| false).is_empty());
        assert!(asker.waiting());
        let done = asker.poll(1000 + GIVE_UP_SECS, |_| true, |_| false);
        assert_eq!(done, vec![(Ask::Card(key.clone()), Err(Why::Failed))]);
        assert!(!asker.waiting(), "nothing is waited for afterwards");
        link.refuse("late");
        assert!(asker.poll(1000 + GIVE_UP_SECS, |_| true, |_| false).is_empty(), "a late answer is dropped");
        for (_, answer) in done {
            cards.answered(&key, answer.and_then(checked), 1000 + GIVE_UP_SECS);
        }
        assert!(cards.open(&key, 1001 + GIVE_UP_SECS), "asked again");
    }

    // spec: EXT-439
    #[test]
    fn ext_439_a_first_step_without_an_answer_ends_too() {
        let link = Arc::new(AddonLink::new("mute"));
        let key = Key { addon: "mute".into(), account: "a1".into(), url: "https://box.example.org/d/1/".into() };
        let mut asker = Asker::default();
        asker.ask(link, Ask::Card(key.clone()), &AccountRecord::default(), 50);
        assert_eq!(asker.poll(50 + GIVE_UP_SECS, |_| true, |_| false), vec![(Ask::Card(key), Err(Why::Failed))]);
        assert!(!asker.waiting());
    }

    // spec: EXT-431
    #[test]
    fn ext_431_an_answer_over_the_limits_is_refused_whole() {
        let hit = serde_json::json!({"title": "A", "url": "https://box.example.org/1/"});
        let fits = serde_json::json!({"hits": vec![hit.clone(); 20]});
        assert_eq!(checked::<LinkSearchAnswer>(fits).map(|a| a.hits.len()), Ok(20));
        let over = serde_json::json!({"hits": vec![hit; 21]});
        assert_eq!(checked::<LinkSearchAnswer>(over), Err(Why::Refused));
    }

    fn listed(id: &str, chosen: Option<&str>) -> Listed {
        let account = link_search::Account { id: "a1".into(), name: "Work".into(), record: AccountRecord::default() };
        Listed { id: id.into(), name: "Fixture".into(), icon: "server".into(), declared: "zqa".into(), chosen: chosen.map(str::to_string), accounts: vec![account], choice: Default::default(), insert: None }
    }

    // spec: DEV-007, EXT-430
    #[test]
    fn dev_007_the_demo_answers_a_search_and_a_card_and_sends_nothing() {
        let mut f = crate::extension::app::testkit::plain("link-demo-tick");
        let [netbox, _] = &link_demo::ACCOUNTS;
        let record = AccountRecord { url: netbox.server.into(), ..Default::default() };
        let account = link_search::Account { id: netbox.name.into(), name: netbox.name.into(), record };
        let key = Key { addon: netbox.addon.into(), account: netbox.name.into(), url: format!("{}/dcim/devices/12/", netbox.server) };
        for demo in [false, true] {
            let server = Arc::new(Server::new("NetBox", vec![account.clone()], Box::new(|| {})));
            let start = Instant::now();
            server.search().typed("core", start);
            f.app.link_demo = demo.then_some(link_demo::LinkDemo);
            f.app.link_searches = Searches { sources: vec![(netbox.addon.to_string(), server.clone())], ..Default::default() };
            let links = std::cell::Cell::new(0);
            let tick = f.app.tick_link_searches(start + link_search::PAUSE, 0, |addon| {
                links.set(links.get() + 1);
                Arc::new(AddonLink::new(addon))
            });
            assert_eq!(links.get(), usize::from(!demo), "links asked for, demo {demo}");
            assert_eq!((tick.sent, tick.waiting, tick.answered), (!demo, !demo, demo));
            assert_eq!(server.search().rows().len(), if demo { 5 } else { 0 });
            assert_eq!(f.app.made_up_card(&key).is_some(), demo);
        }
        assert!(matches!(f.app.made_up_card(&key), Some(Ok(LinkCardAnswer::Card(_)))));
    }

    // spec: EXT-458
    #[test]
    fn ext_458_no_picture_is_asked_before_the_list_came_to_rest_and_never_more_than_two_are_out() {
        use crate::link_prefix::Source as _;
        let mut f = crate::extension::app::testkit::plain("link-picture-tick");
        let record = AccountRecord { url: "https://box.example.org".into(), ..Default::default() };
        let account = link_search::Account { id: "a1".into(), name: "Work".into(), record };
        let pictures = Pictures::default();
        let server = Arc::new(Server::new("Fixture", vec![account], Box::new(|| {})).with_pictures("ext458-tick", pictures.clone()));
        f.app.link_searches = Searches { sources: vec![("ext458-tick".to_string(), server.clone())], pictures, ..Default::default() };
        let links = std::cell::Cell::new(0);
        let link = |addon: &str| {
            links.set(links.get() + 1);
            Arc::new(AddonLink::new(addon))
        };
        let hits: Vec<shale_source_protocol::LinkHit> = (1..=5).map(|n| serde_json::from_value(serde_json::json!({"title": "A", "url": format!("https://box.example.org/{n}/"), "picture": true})).expect("a hit")).collect();
        let start = Instant::now();
        server.search().typed("rack", start);
        assert_eq!(server.search().due(start + link_search::PAUSE).len(), 1);
        let answered = start + link_search::PAUSE * 2;
        server.search().answered("a1", "rack", Some(&hits), answered);
        let ctx = eframe::egui::Context::default();
        let rows = server.search().rows();
        let draw = || rows.iter().for_each(|row| drop(server.picture(&ctx, row)));
        draw();
        let tick = f.app.tick_link_searches(answered + link_search::REST / 2, 0, link);
        assert_eq!((links.get(), tick.sent, tick.wake_in), (0, false, Some(link_search::REST / 2)));
        for _ in 0..3 {
            draw();
            f.app.tick_link_searches(answered + link_search::REST, 0, link);
        }
        assert_eq!(links.get(), 2);
    }

    // spec: EXT-448
    #[test]
    fn ext_448_a_changed_letter_opens_and_the_old_one_does_not_and_a_gone_add_on_is_taken_back() {
        let mut searches = Searches::default();
        searches.list(vec![listed("ext448-letter", None)], || {});
        let server = searches.sources[0].1.clone();
        assert!(crate::link_prefix::context("zqa x").is_some());
        searches.list(vec![listed("ext448-letter", Some("zqb"))], || {});
        assert!(crate::link_prefix::context("zqa x").is_none());
        assert_eq!(crate::link_prefix::context("zqb x").map(|f| f.owner), Some("ext448-letter".to_string()));
        assert!(Arc::ptr_eq(&server, &searches.sources[0].1), "the same accounts keep what was read");
        searches.clear();
        assert!(crate::link_prefix::context("zqb x").is_none());
    }
}
