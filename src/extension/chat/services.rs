//! What the host serves a chat add-on beyond the generic services (EXT-171, EXT-172, EXT-170): which of the chat features it offers to which add-on
//! ([`features`]), and the two requests only a chat add-on sends: `account/session` (a new or renewed session to keep in the keyring, feature
//! `session-secret`) and `net/allow` (a host that appeared while the account is open, feature `net-allow`). Both are answered at once and need no vault,
//! so [`Services`](crate::extension::app::services::Services) hands them to [`ChatServices`] before it asks for a vault.

use super::hosts::{hosts_for, Ask, Decision, RunHosts};
use super::session;
use crate::extension::services::device_state::DeviceStore;
use crate::extension::services::ServiceHandler;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use shale_source_protocol::framing::{Id, Message, Request, RpcError, INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{feature, methods, AccountSession, ChatAck, Family, Manifest, NetAllow, NetAllowAnswer, NetAllowReason, ACCOUNT_SESSION, NET_ALLOW, NET_ALLOW_REFUSED};
#[cfg(test)]
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::mpsc::{sync_channel, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock};

/// The add-ons that are handed their own session (`session-secret`, EXT-171): the one named exception to "an add-on never gets a token". The host
/// keeps the tokens of such an add-on and hands them back to it, and to no other.
pub const SESSION_ADDONS: [&str; 1] = ["matrix"];

/// The chat features the host offers add-on `id` with this manifest: an add-on whose families name the chat events gets the timelines, sending, trust, media
/// and run-time hosts; the session secret goes to the add-ons of [`SESSION_ADDONS`] only. They count when the add-on lists them too and both speak
/// protocol 1.2 (EXT-162).
pub fn features(id: &str, manifest: Option<&Manifest>) -> Vec<&'static str> {
    if !manifest.is_some_and(|m| m.families.contains(&Family::ChatEvent)) {
        return Vec::new();
    }
    let mut features = vec![feature::CHAT_TIMELINE, feature::CHAT_SEND, feature::CHAT_TRUST, feature::CHAT_MEDIA, feature::NET_ALLOW, feature::CHAT_STORED, feature::CHAT_HELD];
    if SESSION_ADDONS.contains(&id) {
        features.push(feature::SESSION_SECRET);
    }
    features
}

/// How many sessions may wait for the keyring; an add-on that sends more is told so.
const WAITING: usize = 64;

/// The chat services of one add-on.
pub struct ChatServices {
    /// The thread that writes the sessions into the keyring, one after the other in the order they came (made at the first session).
    keeper: Mutex<Option<SyncSender<Keep>>>,
    /// The add-on's documents, where this stands for all of the host's services (a command without the window, EXT-485).
    state: OnceLock<DeviceStore>,
    addon: String,
    hosts: Arc<RunHosts>,
    /// The device ids the server gave, by account, as `account/session` told them; the window puts them into the account's record.
    #[cfg(test)]
    devices: Devices,
}

#[cfg(test)]
type Devices = Arc<Mutex<HashMap<String, String>>>;

/// One session to keep and where the answer goes.
struct Keep {
    id: Id,
    session: AccountSession,
    out: Sender<Message>,
    /// held while the session is on its way: the end of Shale waits for it
    _open: session::OpenJob,
}

fn refused(what: &str, feature: &str) -> RpcError {
    RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {what} without the {feature} feature"))
}

/// The params as a `T` that passed its checks. What the add-on sent is not echoed: the text of a parse error may hold a value, and a session holds secrets.
fn parse<T: DeserializeOwned + Validate>(params: &Value, what: &str) -> Result<T, RpcError> {
    let value: T = serde_json::from_value(params.clone()).map_err(|_| RpcError::new(INVALID_PARAMS, format!("the params are not {what}")))?;
    value.validate().map_err(|e| RpcError::new(INVALID_PARAMS, e.to_string()))?;
    Ok(value)
}

fn account_of(account: &str, accounts: &HashSet<String>) -> Result<(), RpcError> {
    if accounts.contains(account) {
        Ok(())
    } else {
        Err(RpcError::new(INVALID_PARAMS, "account: is an account this extension never reported"))
    }
}

impl ChatServices {
    pub fn new(addon: &str) -> Arc<ChatServices> {
        Arc::new(ChatServices {
            addon: addon.to_string(),
            hosts: hosts_for(addon),
            keeper: Mutex::new(None),
            state: OnceLock::new(),
            #[cfg(test)]
            devices: Devices::default(),
        })
    }

    /// Serves `device/state` too: for a host that has no [`Services`](crate::extension::app::services::Services) in front of this.
    pub fn keep_state(&self, store: DeviceStore) {
        // (set once, right after the construction)
        let _ = self.state.set(store);
    }

    /// Whether `method` is one of the requests this handles; any other goes to the generic services.
    pub fn handles(method: &str) -> bool {
        matches!(method, ACCOUNT_SESSION | NET_ALLOW)
    }

    /// The hosts the add-on asked for at run time (EXT-172).
    /// Built for tests only until the broker's endpoint is made for an add-on's helper (EXT-173).
    #[cfg(test)]
    pub fn hosts(&self) -> &RunHosts {
        &self.hosts
    }

    /// The device id the server gave `account`, as the last `account/session` said.
    /// Built for tests only until the window keeps the account records of an add-on (EXT-170, L4).
    #[cfg(test)]
    pub fn device(&self, account: &str) -> Option<String> {
        self.devices.lock().unwrap_or_else(|e| e.into_inner()).get(account).cloned()
    }

    /// The session of an `account/session` that may be kept: the feature is there, the params are a session and the account is one of this add-on.
    fn checked(request: &Request, accounts: &HashSet<String>, features: &[String]) -> Result<AccountSession, RpcError> {
        if !features.iter().any(|f| f == feature::SESSION_SECRET) {
            return Err(refused(ACCOUNT_SESSION, feature::SESSION_SECRET));
        }
        let session: AccountSession = parse(&request.params, "an account session")?;
        account_of(&session.account, accounts)?;
        Ok(session)
    }

    /// What writes a session into the keyring and says what became of it.
    fn keeping(&self) -> impl Fn(&AccountSession) -> Result<Value, RpcError> + Send + 'static {
        let addon = self.addon.clone();
        #[cfg(test)]
        let devices = Arc::clone(&self.devices);
        move |session| {
            session::keep(&addon, session).map_err(|e| {
                // (the account and the reason, never a value)
                tracing::warn!(extension = %addon, "the sign-in of {} could not be kept: {e}", session.account);
                RpcError::new(INTERNAL_ERROR, e)
            })?;
            #[cfg(test)]
            if let Some(device) = &session.device_id {
                devices.lock().unwrap_or_else(|e| e.into_inner()).insert(session.account.clone(), device.clone());
            }
            Ok(ack())
        }
    }

    /// Hands a session to the thread of the keyring, which is started with the first one.
    fn keep_later(&self, job: Keep) {
        let mut keeper = self.keeper.lock().unwrap_or_else(|e| e.into_inner());
        if keeper.is_none() {
            let (jobs, waiting) = sync_channel::<Keep>(WAITING);
            let keep = self.keeping();
            let started = std::thread::Builder::new().name("chat-keyring".into()).spawn(move || {
                for job in waiting {
                    let mut outcome = Err(RpcError::new(INTERNAL_ERROR, "the sign-in was not kept because of an error in Shale"));
                    // (a panic is reported and the thread goes on with the next session, CRASH-012)
                    let _ = crate::jobs::catch_job(crate::job_failure::Job::ChatAccounts, || outcome = keep(&job.session));
                    let _ = job.out.send(match outcome {
                        Ok(value) => Message::ok(job.id, value),
                        Err(e) => Message::err(job.id, e),
                    });
                }
            });
            if started.is_ok() {
                *keeper = Some(jobs);
            }
        }
        // (also without a thread the add-on gets its answer: it waits for one)
        let (id, out) = match keeper.as_ref() {
            Some(jobs) => match jobs.try_send(job) {
                Ok(()) => return,
                Err(TrySendError::Full(job) | TrySendError::Disconnected(job)) => (job.id, job.out),
            },
            None => (job.id, job.out),
        };
        let _ = out.send(Message::err(id, RpcError::new(INTERNAL_ERROR, "the system keyring does not take the sign-in at the moment")));
    }

    fn allow(&self, request: &Request, accounts: &HashSet<String>, features: &[String]) -> Result<Value, RpcError> {
        if !features.iter().any(|f| f == feature::NET_ALLOW) {
            return Err(refused(NET_ALLOW, feature::NET_ALLOW));
        }
        let ask: NetAllow = parse(&request.params, "a host to allow")?;
        account_of(&ask.account, accounts)?;
        let key = crate::extension::accounts::credential::redirect_key(&self.addon, &ask.account);
        let connector = format!("{} ({})", crate::extension::app::page::name_of(&self.addon), ask.account);
        let wanted = Ask { account: ask.account.clone(), host: ask.host.clone(), port: ask.port, redirect: ask.reason == NetAllowReason::Redirect, from: ask.from.clone(), with_body: ask.with_body };
        match self.hosts.decide(&wanted, &crate::connector_hosts::approved(&key), &connector).map_err(|why| RpcError::new(NET_ALLOW_REFUSED, why))? {
            // the person approved it before: a plain yes, and for a redirect of a request with a body the one answer the window offers for it, "the new address of my server"
            Decision::Allowed if wanted.redirect && wanted.with_body => serde_json::to_value(NetAllowAnswer { as_address: true }).map_err(|e| RpcError::new(INTERNAL_ERROR, e.to_string())),
            Decision::Allowed => Ok(json!({})),
            // the person is asked the question of redirects (SEC-066); the answer extends the list of the account, and the add-on asks again when it needs the host
            Decision::NeedsApproval(error) => {
                crate::connector_hosts::post(Some(&key), &error);
                Err(RpcError::new(NET_ALLOW_REFUSED, format!("{error}")))
            }
        }
    }
}

fn ack() -> Value {
    serde_json::to_value(ChatAck {}).unwrap_or(Value::Null)
}

impl ServiceHandler for ChatServices {
    /// `account/session` is written on the keyring's own thread: an unlock prompt may hold it for a minute (EXT-171).
    fn take_over(&self, request: Request, accounts: &HashSet<String>, features: &[String], out: &Sender<Message>) -> Option<Request> {
        if request.method != ACCOUNT_SESSION {
            return Some(request);
        }
        match Self::checked(&request, accounts, features) {
            Ok(session) => self.keep_later(Keep { id: request.id, session, out: out.clone(), _open: session::OpenJob::new() }),
            Err(e) => {
                tracing::warn!("refused {ACCOUNT_SESSION}: {}", e.message);
                let _ = out.send(Message::err(request.id, e));
            }
        }
        None
    }

    fn handle(&self, request: &Request, accounts: &HashSet<String>, features: &[String]) -> Result<Value, RpcError> {
        match request.method.as_str() {
            ACCOUNT_SESSION => self.keeping()(&Self::checked(request, accounts, features)?),
            NET_ALLOW => self.allow(request, accounts, features),
            methods::DEVICE_STATE => match self.state.get() {
                Some(store) if features.iter().any(|f| f == feature::DEVICE_STATE) => store.handle(&request.params),
                _ => Err(refused(methods::DEVICE_STATE, feature::DEVICE_STATE)),
            },
            other => Err(RpcError::new(METHOD_NOT_FOUND, format!("the host does not offer {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(families: &str) -> Manifest {
        toml::from_str(&format!("id = \"chat\"\nversion = \"1\"\nfamilies = [{families}]\n[protocol]\nmin = \"1.0\"\nmax = \"1.2\"\n")).expect("a manifest")
    }

    fn request(method: &str, params: Value) -> Request {
        Request { id: Id::Number(1), method: method.to_string(), params }
    }

    fn accounts() -> HashSet<String> {
        HashSet::from(["m1".to_string()])
    }

    fn features_of(names: &[&str]) -> Vec<String> {
        names.iter().map(|f| (*f).to_string()).collect()
    }

    fn session_params(account: &str) -> Value {
        json!({"account": account, "device_id": "DEV9", "session": {"access_token": "ACCESS-SECRET", "refresh_token": "REFRESH-SECRET", "store_key": "STORE-SECRET"}})
    }

    // spec: EXT-171, EXT-170
    #[test]
    fn ext_171_the_session_secret_is_offered_to_the_add_on_of_that_name_only() {
        let chat = manifest("\"chat_event\"");
        let all = [feature::CHAT_TIMELINE, feature::CHAT_SEND, feature::CHAT_TRUST, feature::CHAT_MEDIA, feature::NET_ALLOW, feature::CHAT_STORED, feature::CHAT_HELD];
        assert_eq!(features("matrix", Some(&chat)), [all.as_slice(), &[feature::SESSION_SECRET]].concat());
        assert_eq!(features("irc", Some(&chat)), all, "another chat add-on gets the chat features and no session");
        assert!(features("zammad", Some(&manifest("\"ticket\""))).is_empty(), "an add-on that is no chat gets none");
        assert!(features("matrix", None).is_empty(), "no manifest, no chat");
    }

    // spec: EXT-171
    #[test]
    fn ext_171_a_session_the_add_on_reports_is_kept_in_the_keyring_and_its_device_is_noted() {
        let s = ChatServices::new("matrix");
        let yes = features_of(&[feature::SESSION_SECRET]);
        assert_eq!(s.handle(&request(ACCOUNT_SESSION, session_params("m1-sess")), &HashSet::from(["m1-sess".to_string()]), &yes).unwrap(), json!({}));
        let kept = session::read("matrix", "m1-sess").unwrap().unwrap();
        assert_eq!(kept.access_token.expose(), "ACCESS-SECRET");
        assert_eq!(s.device("m1-sess").as_deref(), Some("DEV9"));
        session::clear("matrix", "m1-sess");
    }

    // spec: EXT-171
    #[test]
    fn ext_171_a_session_of_an_add_on_that_did_not_negotiate_the_feature_or_of_an_account_it_never_reported_is_refused() {
        let s = ChatServices::new("matrix");
        let e = s.handle(&request(ACCOUNT_SESSION, session_params("m1")), &accounts(), &features_of(&[])).unwrap_err();
        assert_eq!(e.code, METHOD_NOT_FOUND);
        let e = s.handle(&request(ACCOUNT_SESSION, session_params("other")), &accounts(), &features_of(&[feature::SESSION_SECRET])).unwrap_err();
        assert_eq!(e.code, INVALID_PARAMS);
        assert!(session::read("matrix", "m1").unwrap().is_none() && session::read("matrix", "other").unwrap().is_none(), "nothing was kept");
        // what the add-on sent is not echoed back: a wrong shape names no value
        let e = s.handle(&request(ACCOUNT_SESSION, json!({"account": "m1", "session": {"access_token": 12345, "store_key": "STORE-SECRET"}})), &accounts(), &features_of(&[feature::SESSION_SECRET])).unwrap_err();
        assert!(!e.message.contains("12345") && !e.message.contains("STORE-SECRET"), "{}", e.message);
    }

    // spec: EXT-172
    #[test]
    fn ext_172_net_allow_puts_a_checked_host_on_the_list_of_the_account_and_refuses_the_rest_with_its_own_code() {
        let s = ChatServices::new("matrix-allow-test");
        let yes = features_of(&[feature::NET_ALLOW]);
        let ask = |account: &str, host: &str, extra: Value| {
            let mut params = json!({"account": account, "host": host, "port": 443});
            params.as_object_mut().expect("an object").extend(extra.as_object().cloned().unwrap_or_default());
            s.handle(&request(NET_ALLOW, params), &accounts(), &yes)
        };
        assert_eq!(ask("m1", "auth.example.org", json!({})).unwrap(), json!({}));
        assert_eq!(s.hosts().entries("m1"), [("auth.example.org".to_string(), 443)]);
        assert_eq!(ask("m1", "media.elsewhere.net", json!({"reason": "grant"})).unwrap(), json!({}), "a grant goes on the list");
        let e = ask("m1", "192.168.1.5", json!({})).unwrap_err();
        assert_eq!(e.code, NET_ALLOW_REFUSED, "{}", e.message);
        assert!(e.message.contains("inside a network"));
        assert_eq!(ask("other", "x.example.org", json!({})).unwrap_err().code, INVALID_PARAMS, "an account the host never saw");
        assert_eq!(s.hosts().entries("m1").len(), 2);
        // a redirect to a host that is not on the list is the question of redirects, and the request is refused until the person answered
        let e = ask("m1", "cdn.elsewhere.net", json!({"reason": "redirect", "from": "auth.example.org:443"})).unwrap_err();
        assert_eq!(e.code, NET_ALLOW_REFUSED, "{}", e.message);
        assert!(e.message.contains("approve"), "{}", e.message);
        let asked = crate::connector_hosts::pending().expect("the window asks the person");
        assert_eq!((asked.to.host.as_str(), asked.from.host.as_str(), asked.key.as_str()), ("cdn.elsewhere.net", "auth.example.org", "addon/matrix-allow-test/m1"));
        assert_eq!(s.hosts().entries("m1").len(), 2, "nothing was added");
        let none = s.handle(&request(NET_ALLOW, json!({"account": "m1", "host": "y.example.org", "port": 443})), &accounts(), &features_of(&[])).unwrap_err();
        assert_eq!(none.code, METHOD_NOT_FOUND);
        assert!(ChatServices::handles(ACCOUNT_SESSION) && ChatServices::handles(NET_ALLOW) && !ChatServices::handles("vault/propose"));
    }

    // spec: EXT-171
    #[test]
    fn ext_171_a_slow_keyring_holds_up_neither_the_one_who_reads_the_add_on_nor_its_other_requests() {
        let (services, accounts, account) = (ChatServices::new("matrix"), HashSet::from(["slow-keyring".to_string()]), "slow-keyring");
        let features = vec![shale_source_protocol::feature::SESSION_SECRET.to_string(), shale_source_protocol::feature::NET_ALLOW.to_string()];
        let answer = crate::secrets::FAULTS.gate(account);
        let (out, answers) = std::sync::mpsc::channel();
        let session = json!({"account": account, "device_id": "DEV", "session": {"access_token": "A", "store_key": "K"}});
        assert!(services.take_over(request(ACCOUNT_SESSION, session), &accounts, &features, &out).is_none(), "taken");
        // the call is back while the keyring still waits: no answer yet, and the next request of the add-on is served
        assert!(answers.try_recv().is_err());
        let other = services.take_over(request(NET_ALLOW, json!({})), &accounts, &features, &out);
        assert!(other.is_some(), "any other request goes its usual way");
        services.handle(&request(NET_ALLOW, json!({"account": account, "host": "chat.example.org", "port": 443})), &accounts, &features).unwrap();
        assert!(answers.try_recv().is_err());
        answer.send(()).unwrap();
        let Ok(Message::Response(response)) = answers.recv() else { panic!("an answer") };
        assert!(response.outcome.is_ok(), "{response:?}");
        session::clear("matrix", account);
    }

    // spec: EXT-171
    #[test]
    fn ext_171_the_end_of_shale_waits_for_a_renewed_session_that_is_still_being_written() {
        let (services, account) = (ChatServices::new("matrix"), "end-under-way");
        let (accounts, features) = (HashSet::from([account.to_string()]), vec![shale_source_protocol::feature::SESSION_SECRET.to_string()]);
        let session = |access: &str, device: Option<&str>| json!({"account": account, "device_id": device, "session": {"access_token": access, "store_key": "K"}});
        services.handle(&request(ACCOUNT_SESSION, session("A1", Some("DEV"))), &accounts, &features).unwrap();
        let gate = crate::secrets::FAULTS.gate(account);
        let (out, _answers) = std::sync::mpsc::channel();
        assert!(services.take_over(request(ACCOUNT_SESSION, session("A2", None)), &accounts, &features, &out).is_none());
        let end = std::thread::spawn(move || {
            session::last_try(std::time::Duration::from_secs(20));
            crate::secrets::addon_secret("matrix", account, session::TOKENS).map(|t| t.expose().to_string())
        });
        // (the gate opens only once the end is seen waiting; an end that does not wait ends with the old tokens)
        while !session::end_waits() && !end.is_finished() {
            std::thread::yield_now();
        }
        let _ = gate.send(());
        assert!(end.join().unwrap().is_some_and(|t| t.contains("A2")), "the renewal was in the keyring when the end was done");
        session::clear("matrix", account);
    }
}
