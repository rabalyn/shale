//! The servers a Matrix account reaches (SEC-065, SEC-066, #994). matrix-sdk makes its own requests with a `reqwest`
//! client; Shale builds that client, so the core's rules hold for it as they do for `curl`:
//!
//! * a **list of servers**: the one the person typed, the delegation its `.well-known` names, and the account service
//!   (issuer, token, registration and revocation hosts) the homeserver announces for the sign-in; the account-management
//!   address is not on it (only the browser opens it). A host gets on the list only that way, or by the person's answer to
//!   the question below, never from a redirect alone;
//! * a **redirect policy**: at most ten hops, a hop from https to plain http is refused, and a redirect to a host that is
//!   not on the list (or on the list the person built with "Allow redirects", per account) is refused and **asks** the
//!   question of `connector_hosts` (`redirects.rs`); the failed request says what to approve. A 307 or 308 to another host
//!   may carry data, so it goes on only for a request that has no body (a media download, [`bodyless`]) or to the address the
//!   person gave as the new one of the server. `reqwest` itself takes the `Authorization` and cookie headers off a request that
//!   goes to another host, port or scheme, so a followed redirect never carries the access token;
//! * a **resolver**: every name is resolved here and checked: the first address of the typed server sets how internal the
//!   account may reach (the person's own server may be on this computer or in the local network); a later answer, and any
//!   other server, is never more internal than that, so a stranger's server (a delegation, an account service) gets public
//!   addresses only when the typed server is public, and a rebinding of the name to an address inside is refused. The
//!   connection goes to the addresses that were checked.

use super::redirects;
use crate::connector_hosts;
use crate::grant::Grant;
use crate::http_curl::{self, Origin};
use crate::http_redirect::{self, MAX_REDIRECTS};
use crate::netguard;
use crate::sandbox::Target;
use matrix_sdk::reqwest::{self, dns, redirect, Url};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The SDK's default timeout of a request (its own client carries it too), kept for what is sent without one.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The biggest answer of a lookup that is read.
const JSON_CAP: usize = 64 * 1024;

/// How long a lookup of the servers of an account may take.
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);

tokio::task_local! {
    /// Set around a request that has no body (a download): a 307 or 308 on it may go to another host the person allowed.
    static BODYLESS: ();
}

/// Run `request`, a request without a body, so that its redirect policy knows a 307 or 308 carries no data.
pub(super) async fn bodyless<F: std::future::Future>(request: F) -> F::Output {
    BODYLESS.scope((), request).await
}

fn is_bodyless() -> bool {
    BODYLESS.try_with(|()| ()).is_ok()
}

#[derive(Debug)]
struct State {
    /// the server the person typed: its address decides how internal the account may reach
    typed: Origin,
    /// the host and port of every server the account may reach, the typed one first
    servers: Vec<(String, u16)>,
    /// the account service the homeserver announced (or that was kept from an earlier start): replaced as a whole by a fresh answer
    service: Vec<Origin>,
    /// the most internal kind of address a name may resolve to, set by the first answer for the typed server
    ceiling: Option<Target>,
    /// the hosts of the proxy named in the environment: only these are resolved without being on the list
    proxies: Vec<String>,
    /// the connector key of the account (`redirects.rs`): its approved hosts and its question; none for a lookup with no account
    key: Option<String>,
}

/// The servers of one Matrix account, shared by the redirect policy and the resolver of its client.
#[derive(Clone, Debug)]
pub(super) struct Hosts(Arc<Mutex<State>>);

fn literal(host: &str) -> Option<IpAddr> {
    host.trim_start_matches('[').trim_end_matches(']').parse().ok()
}

impl Hosts {
    /// The list of the server that was typed: a server name (`example.org`, `example.org:8448`) or an address. Only
    /// https is accepted, and http for this computer (a pretend server in a test).
    pub(super) fn new(typed: &str) -> Result<Hosts, String> {
        Hosts::with_env(typed, &|name| std::env::var(name).ok())
    }

    fn with_env(typed: &str, env: &dyn Fn(&str) -> Option<String>) -> Result<Hosts, String> {
        let url = if typed.contains("://") { typed.to_string() } else { format!("https://{typed}") };
        let origin = http_curl::check_url(&url).map_err(|e| format!("Matrix: the server address “{typed}” is not allowed: {e}"))?;
        let ceiling = literal(&origin.host).map(netguard::classify).transpose().map_err(|e| format!("Matrix: the server address “{typed}” is not allowed: {e}"))?;
        let proxies = [true, false].into_iter().filter_map(|https| crate::sandbox::curl::proxy_for(env, https, &origin.host)).filter_map(|(host, _)| http_curl::normalize_host(&host).ok()).collect();
        Ok(Hosts(Arc::new(Mutex::new(State { servers: vec![(origin.host.clone(), origin.port)], service: Vec::new(), typed: origin, ceiling, proxies, key: None }))))
    }

    /// The same list for the account `key` names: the hosts the person allowed for it count, and its questions are posted under it.
    pub(super) fn keyed(self, key: Option<&str>) -> Hosts {
        self.state().key = key.map(str::to_string);
        self
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Put the server at `url` on the list (what the homeserver announced). An address that is not allowed (plain http
    /// for another computer, a user name in it) stays off the list.
    pub(super) fn add_url(&self, url: &str) -> Result<(), String> {
        let o = http_curl::check_url(url)?;
        let mut state = self.state();
        if !state.servers.iter().any(|(h, p)| *h == o.host && *p == o.port) {
            state.servers.push((o.host, o.port));
        }
        Ok(())
    }

    /// Put the servers of these addresses on the list; one that is not allowed is left out.
    pub(super) fn learn<'a>(&self, urls: impl IntoIterator<Item = &'a str>) {
        for url in urls {
            let _ = self.add_url(url);
        }
    }

    fn permits(&self, to: &Origin) -> bool {
        let listed = {
            let state = self.state();
            state.servers.iter().any(|(h, p)| *h == to.host && *p == to.port) || state.service.iter().any(|o| o.host == to.host && o.port == to.port)
        };
        listed || self.allowed(&to.host, Some(to.port))
    }

    /// Whether the person allowed redirects to this host for the account ("Allow redirects", kept in `connector_hosts`, read at each
    /// use so that an answer counts at the next try, with no network) or gave it as the new address of the server.
    fn allowed(&self, host: &str, port: Option<u16>) -> bool {
        let Some(key) = self.state().key.clone() else { return false };
        redirects::moved(&key, host, port) || connector_hosts::approved(&key).iter().filter_map(|e| Grant::entry(e).ok()).any(|(h, p)| h == host && port.is_none_or(|q| q == p))
    }

    /// Whether `to` is the address the person gave as the new one of the server (it may be sent data again).
    fn allowed_as_address(&self, to: &Origin) -> bool {
        self.state().key.as_deref().is_some_and(|key| redirects::moved(key, &to.host, Some(to.port)))
    }

    /// The question about `to`, posted for the account, and its words.
    fn ask(&self, from: &Origin, to: &Origin, with_body: bool) -> String {
        redirects::ask(self.state().key.as_deref(), from, to, with_body).to_string()
    }

    /// The account service as these addresses name it (what the homeserver answered, or what was kept from an earlier start).
    /// An answer with no usable address changes nothing, so a stored list is never dropped for nothing; a fresh one replaces it.
    pub(super) fn set_service<'a>(&self, urls: impl IntoIterator<Item = &'a str>) {
        let mut found: Vec<Origin> = Vec::new();
        for url in urls {
            if let Ok(o) = http_curl::check_url(url) {
                if !found.iter().any(|f| f.host == o.host && f.port == o.port) {
                    found.push(o);
                }
            }
        }
        if !found.is_empty() {
            self.state().service = found;
        }
    }

    /// The addresses of the account service, to keep with the account for the next start.
    pub(super) fn service_urls(&self) -> Vec<String> {
        self.state().service.iter().map(|o| format!("{}://{}", o.scheme, o.label())).collect()
    }

    /// Whether an address of this kind may be reached for `to`: not more internal than the first answer for the typed
    /// server ([`http_redirect::check_class`]); another server than that first one finding no such answer yet is held to
    /// the public internet.
    fn check_class(&self, to: &Origin, now: Target) -> Result<(), String> {
        let mut state = self.state();
        if state.ceiling.is_none() && to.host != state.typed.host {
            state.ceiling = Some(Target::Public);
        }
        http_redirect::check_class(&mut state.ceiling, now, to).map_err(|e| format!("Matrix: {e}"))
    }

    /// The addresses a connection to the name `host` may use, out of those the system's resolver gave: the name must be
    /// a server of the list (or the proxy of the environment), there must be an address, and the most internal of them
    /// must pass [`Hosts::check_class`].
    pub(super) fn admit(&self, host: &str, ips: &[IpAddr]) -> Result<Vec<SocketAddr>, String> {
        let name = http_curl::normalize_host(host).unwrap_or_else(|_| host.to_string());
        let (listed, proxy, typed) = {
            let state = self.state();
            (state.servers.iter().any(|(h, _)| *h == name) || state.service.iter().any(|o| o.host == name), state.proxies.contains(&name), state.typed.clone())
        };
        if !listed && !proxy && !self.allowed(&name, None) {
            return Err(self.ask(&typed, &Origin { scheme: "https".into(), host: name, port: 443 }, false));
        }
        if ips.is_empty() {
            return Err(format!("the server's name {name} could not be found — check the address and your network"));
        }
        if !proxy {
            self.check_class(&Origin { scheme: "https".into(), host: name, port: 443 }, netguard::most_internal(ips)?)?;
        }
        Ok(ips.iter().map(|ip| SocketAddr::new(*ip, 0)).collect())
    }

    /// Whether a redirect (`status`, from the last of `previous`, to `next`) may be followed; the reason in words if not.
    pub(super) fn judge_redirect(&self, status: u16, previous: &[Url], next: &Url) -> Result<(), String> {
        let Some(last) = previous.last() else { return Ok(()) };
        if previous.len() > MAX_REDIRECTS {
            return Err("Matrix: the server sent the request on too many times (a redirect loop) — check the address".to_string());
        }
        let from = Origin::parse(last.as_str())?;
        let to = http_curl::check_url(next.as_str()).map_err(|e| format!("Matrix was sent on to an address that is not allowed: {e}"))?;
        if from.scheme == "https" && to.scheme == "http" {
            return Err(format!("Matrix was sent on from {} to {} over plain http; Shale does not follow that", from.label(), to.label()));
        }
        if !http_redirect::same_host(&from, &to) {
            // a 307 or 308 sends the request again as it is, body included, unless the caller says it has none
            let with_body = matches!(status, 307 | 308) && !is_bodyless();
            let new_address = self.allowed_as_address(&to);
            if (with_body && !new_address) || !self.permits(&to) {
                return Err(self.ask(&from, &to, with_body));
            }
        }
        match literal(&to.host) {
            Some(ip) => self.check_class(&to, netguard::classify(ip)?),
            None => Ok(()),
        }
    }

    /// The redirect policy of the client: [`Hosts::judge_redirect`] decides each hop.
    pub(super) fn policy(&self) -> redirect::Policy {
        let hosts = self.clone();
        redirect::Policy::custom(move |attempt| match hosts.judge_redirect(attempt.status().as_u16(), attempt.previous(), attempt.url()) {
            Ok(()) => attempt.follow(),
            Err(why) => attempt.error(why),
        })
    }

    /// The `reqwest` client for matrix-sdk: what the SDK builds for itself (its user agent, TLS 1.2 or newer, the system's
    /// certificates and proxy), with this list's redirect policy and resolver.
    pub(super) fn client(&self) -> Result<reqwest::Client, String> {
        reqwest::Client::builder()
            .user_agent("matrix-rust-sdk")
            .tls_version_min(reqwest::tls::Version::TLS_1_2)
            .timeout(REQUEST_TIMEOUT)
            .redirect(self.policy())
            .dns_resolver(Guard(self.clone()))
            .build()
            .map_err(|e| format!("Matrix: the connection could not be set up: {e}"))
    }
}

/// The resolver of the client: the system's answer, checked by [`Hosts::admit`].
struct Guard(Hosts);

impl dns::Resolve for Guard {
    fn resolve(&self, name: dns::Name) -> dns::Resolving {
        let hosts = self.0.clone();
        let host = name.as_str().to_string();
        Box::pin(async move { resolve_checked(hosts, host).await.map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() }) })
    }
}

async fn resolve_checked(hosts: Hosts, host: String) -> Result<dns::Addrs, String> {
    let asked = host.clone();
    let ips = tokio::task::spawn_blocking(move || netguard::system_resolve(&asked, 0)).await.map_err(|e| e.to_string())?;
    let addrs = hosts.admit(&host, &ips)?;
    Ok(Box::new(addrs.into_iter()))
}

/// The list of an account and the client that goes with it, for the lookups that put servers on the list.
pub(super) struct Guarded {
    hosts: Hosts,
    client: reqwest::Client,
}

/// A client builder of matrix-sdk with the client of [`Hosts::client`], for the server the person typed (`discover`: a name
/// or address whose `.well-known` is looked up) or the address found at sign-in. The delegation that `.well-known` names goes
/// on the list before the SDK asks for it (the SDK looks the file up itself and then talks to the address in it) when it is the
/// typed server itself or the person allowed it; with an account's `key` another server asks the person first and the call fails
/// with the words that say what to approve. The `key` is the account's connector key (`redirects.rs`); none for a lookup with no account.
pub(super) async fn guarded(typed: &str, discover: bool, known: &[String], key: Option<&str>) -> Result<(matrix_sdk::ClientBuilder, Guarded), String> {
    let hosts = Hosts::new(typed)?.keyed(key);
    hosts.set_service(known.iter().map(String::as_str));
    let client = hosts.client()?;
    let guarded = Guarded { hosts, client };
    if discover {
        guarded.learn_delegation(typed).await?;
    }
    Ok((matrix_sdk::Client::builder().http_client(guarded.client.clone()), guarded))
}

impl Guarded {
    /// The `.well-known` of the typed server names the address of the homeserver (`m.homeserver`); it goes on the list.
    /// Nothing happens when there is no file or it names no address. A server other than the typed one (for an account) is asked
    /// about once, with the typed server and the delegated one named: "Allow" in the question lets the next sign-in use it
    /// (the question is answered in the window, not inside the sign-in, which fails with the words that say so).
    async fn learn_delegation(&self, typed_text: &str) -> Result<(), String> {
        let typed = self.hosts.state().typed.clone();
        let url = format!("{}://{}/.well-known/matrix/client", typed.scheme, typed.label());
        let value = get_json(&self.client, url).await;
        let Some(base) = value.as_ref().and_then(|v| v.pointer("/m.homeserver/base_url")).and_then(|v| v.as_str()) else { return Ok(()) };
        let Ok(named) = http_curl::check_url(base) else { return Ok(()) };
        let key = self.hosts.state().key.clone();
        let login = redirects::login_key(typed_text);
        let allowed = key.is_none()
            || http_redirect::same_host(&typed, &named)
            || connector_hosts::approved(&login).iter().filter_map(|e| Grant::entry(e).ok()).any(|(h, p)| h == named.host && p == named.port)
            || self.hosts.allowed(&named.host, Some(named.port));
        if allowed {
            self.hosts.learn([base]);
            return Ok(());
        }
        redirects::ask(Some(&login), &typed, &named, false);
        Err(format!("{} says its Matrix server is {}, another server. Shale asks whether to sign in there: allow it, then sign in again.", typed.label(), named.label()))
    }

    /// The addresses of the account service now on the list, for the record of the account.
    pub(super) fn service_urls(&self) -> Vec<String> {
        self.hosts.service_urls()
    }

    /// The account service (OAuth 2.0) that the homeserver announces: its issuer, the endpoints the client calls (token,
    /// registration, revocation, device) go on the list. The homeserver's own answer is
    /// trusted for these names, and the resolver still holds them to the kind of address of the typed server. One try with
    /// a short limit and no retry, so that a start without the network is not held up (the sign-in and the renewal of a
    /// saved session need these servers, and are refused with the reason if the lookup failed). Done at every start of a
    /// client, so that the renewal of a saved session reaches the account service too.
    pub(super) async fn learn_account_service(&self, homeserver: &Url) {
        for path in ["_matrix/client/v1/auth_metadata", "_matrix/client/unstable/org.matrix.msc2965/auth_metadata"] {
            let mut url = homeserver.clone();
            match url.path_segments_mut() {
                Ok(mut segments) => {
                    segments.pop_if_empty().extend(path.split('/'));
                }
                Err(()) => return,
            }
            let Some(metadata) = get_json(&self.client, url.to_string()).await else { continue };
            // the account-management address is not here: only the browser opens it, Shale never calls it
            let keys = ["issuer", "token_endpoint", "registration_endpoint", "revocation_endpoint", "device_authorization_endpoint"];
            self.hosts.set_service(keys.iter().filter_map(|k| metadata.get(*k).and_then(|v| v.as_str())));
            return;
        }
    }
}

/// A small JSON answer to a GET that is tried once, within a short time; `None` for anything else.
async fn get_json(client: &reqwest::Client, url: String) -> Option<serde_json::Value> {
    let mut response = client.get(url).timeout(LOOKUP_TIMEOUT).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        body.extend_from_slice(&chunk);
        if body.len() > JSON_CAP {
            return None;
        }
    }
    serde_json::from_slice(&body).ok()
}

/// An error of the client with its causes, so that the reason (which server Matrix was not allowed to reach) is in the text.
pub(super) fn explain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut text = e.to_string();
    let mut source = e.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
#[path = "net_tests.rs"]
mod tests;
