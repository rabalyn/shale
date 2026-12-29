//! The servers a Matrix account reaches (SEC-065, SEC-066, #994, EXT-172, EXT-173). matrix-sdk makes its own requests with a `reqwest`
//! client; this crate builds that client, so the rules hold for it as they hold for the core's `curl`:
//!
//! * a **list of servers**: the one the person typed, the delegation its `.well-known` names, and the account service (issuer, token,
//!   registration and revocation hosts) the homeserver announces for the sign-in; the account-management address is not on it (only the
//!   browser opens it). Each host that gets on the list is first asked of the host program (`net/allow`, [`Grants`], EXT-172): it checks the
//!   address and extends the grant, or refuses, and a refused host stays off;
//! * a **redirect policy**: at most ten hops, a hop from https to plain http is refused, a 307 or 308 of a request that has a body is never sent
//!   on to another host unless the person said the target is the server's new address (a download, [`bodyless`], has no body), and a redirect to a host that is
//!   not on the list **fails at once** and **asks first** ([`Grants::redirect`], EXT-172): the host program turns it into the question "Allow redirects to …?" and
//!   the request is not sent again; the person's answer puts the host on the list (or refuses it), and the next request follows the redirect, or fails with the
//!   reason. Nothing waits, so the Matrix thread is never held up. `reqwest` itself takes the `Authorization` and cookie headers off a request that goes to another host, port or
//!   scheme, so a followed redirect never carries the access token;
//! * a **route** (EXT-173): in the Linux sandbox the helper has no network and no resolver, only a unix socket of the host's connection broker
//!   ([`Route::Broker`]); the client sends every connection to the [`forward`](crate::forward)er of the helper, which reads the server name of the TLS
//!   hello, checks it against the list and asks the broker for exactly that host and port. In process ([`Route::Direct`], Windows and macOS until #1046)
//!   the name is resolved by a [`Resolver`] that the program gives (the core's checked resolver; the default refuses addresses inside the network),
//!   and the connection goes to the addresses it answered.

use matrix_sdk::reqwest::{self, dns, redirect, Url};
use std::collections::HashMap;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The variable the host sets to the connection broker's endpoint, a unix socket: the one thing the Linux sandbox lets the helper connect to
/// (the spike of EXT-160 confirmed this route, 2026-12-13).
pub const BROKER_VARIABLE: &str = "SHALE_BROKER_SOCKET";
/// The variable in which the host names the exchange folder of the files (EXT-481).
pub const EXCHANGE_VARIABLE: &str = "SHALE_EXCHANGE";

/// The most hops of redirects that are followed.
pub const MAX_REDIRECTS: usize = 10;

/// The SDK's default timeout of a request (its own client carries it too), kept for what is sent without one.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The biggest answer of a lookup that is read.
const JSON_CAP: usize = 64 * 1024;

/// How long a lookup of the servers of an account may take.
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);

/// A boxed future that is not tied to a runtime flavour.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

tokio::task_local! {
    /// Set around a request that has no body (a download): a 307 or 308 on it may go to another host the person allowed.
    static BODYLESS: ();
}

/// Run `request`, a request without a body (a download), so that its redirect policy knows a 307 or 308 carries no data.
pub(crate) async fn bodyless<F: Future>(request: F) -> F::Output {
    BODYLESS.scope((), request).await
}

fn is_bodyless() -> bool {
    BODYLESS.try_with(|()| ()).is_ok()
}

/// What the program that runs this crate does for its network (EXT-172): asked before a host goes on the list of an account.
pub trait Grants: Send + Sync {
    /// A request of an account was sent on from `from` (host and port) to `host`, which is not on its list (or a request with a body to another host):
    /// the first call **asks** the person (the window's question "Allow redirects to …") and says [`Redirect::Asked`] at once; the call after the answer says
    /// what it was, and a new question is asked after a refusal. It never waits.
    fn redirect(&self, account: &str, from: (&str, u16), host: &str, port: u16, with_body: bool) -> Redirect;

    /// Let the account reach `host` at `port`: the answer is `Ok` when the grant was extended, or the reason in words.
    fn allow<'a>(&'a self, account: &'a str, host: &'a str, port: u16) -> BoxFuture<'a, Result<(), String>>;
}

/// What the program says to a redirect that left the account's list (EXT-172).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Redirect {
    /// The person said yes: the host goes on the list.
    Allowed,
    /// The person said the host is **the new address of the server**: it goes on the list, and a request with a body may be sent on to it too.
    AllowedAsAddress,
    /// The person said no (or the host could not allow it): the reason in words.
    Refused(String),
    /// The question is asked and not answered yet.
    Asked,
}

/// A [`Grants`] that says yes to everything: for a program that limits the hosts another way (the in-process host, the tests).
pub struct GrantAll;

impl Grants for GrantAll {
    fn redirect(&self, _account: &str, _from: (&str, u16), _host: &str, _port: u16, _with_body: bool) -> Redirect {
        Redirect::Allowed
    }

    fn allow<'a>(&'a self, _account: &'a str, _host: &'a str, _port: u16) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

/// Resolves the name of a server of the list for [`Route::Direct`] and says which addresses a connection may use (SEC-065, SEC-066).
/// `typed` is the host of the server the person typed: what it resolved to decides how internal the account may reach.
pub trait Resolver: Send + Sync {
    fn resolve<'a>(&'a self, typed: &'a str, host: &'a str) -> BoxFuture<'a, Result<Vec<SocketAddr>, String>>;
}

/// The resolver of a program that gives none: the system's answer, refused when an address is inside the network (this computer, a
/// private or link-local range), unless `local` (the pretend servers of the tests).
pub struct SystemResolver {
    pub local: bool,
}

/// Whether an address is inside the network: loopback, private, link-local, unspecified, multicast or documentation ranges.
pub fn is_internal(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified() || v4.is_multicast() || v4.is_broadcast() || v4.octets()[0] == 0 || (v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1])),
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80 || v6.to_ipv4_mapped().is_some_and(|v4| is_internal(IpAddr::V4(v4)))
        }
    }
}

impl Resolver for SystemResolver {
    fn resolve<'a>(&'a self, _typed: &'a str, host: &'a str) -> BoxFuture<'a, Result<Vec<SocketAddr>, String>> {
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((host, 0)).await.map_err(|e| format!("the server's name {host} could not be found — check the address and your network ({e})"))?.collect();
            if found.is_empty() {
                return Err(format!("the server's name {host} could not be found — check the address and your network"));
            }
            if !self.local && found.iter().any(|a| is_internal(a.ip())) {
                return Err(format!("Matrix: {host} names an address inside your network, and Shale does not connect there"));
            }
            Ok(found)
        })
    }
}

/// How the client reaches the servers (EXT-173).
#[derive(Clone)]
pub enum Route {
    /// Every connection goes through the forwarder, which asks the connection broker at this unix socket (the helper in the Linux sandbox).
    Broker(PathBuf),
    /// The client resolves and connects itself (in process).
    Direct,
}

/// The network of an account's clients: the route, what asks the host for a grant and what resolves for the direct route.
#[derive(Clone)]
pub struct Network {
    pub route: Route,
    pub grants: Arc<dyn Grants>,
    pub resolver: Arc<dyn Resolver>,
    /// The account this network is for (the host's id of it, empty for a lookup that has none): what [`Grants`] is told.
    pub account: String,
    /// The ports of the hosts that are on a list, for the forwarder: one forwarder serves every client of the process.
    ports: Arc<Mutex<HashMap<String, u16>>>,
    /// The socket of the forwarder, made at the first client that needs it.
    #[cfg(unix)]
    forwarder: Arc<Mutex<Option<PathBuf>>>,
    /// The folder the forwarder's socket is made in.
    #[cfg(unix)]
    folder: PathBuf,
}

impl Network {
    /// A network whose forwarder's socket is made in `folder` (the helper's `out` of the exchange folder).
    pub fn new(route: Route, grants: Arc<dyn Grants>, resolver: Arc<dyn Resolver>, folder: PathBuf) -> Network {
        #[cfg(not(unix))]
        let _ = folder;
        Network {
            route,
            grants,
            resolver,
            account: String::new(),
            ports: Arc::default(),
            #[cfg(unix)]
            forwarder: Arc::default(),
            #[cfg(unix)]
            folder,
        }
    }

    /// For the tests and a program with its own limits: the direct route, every grant given, the system's resolver for this computer too.
    pub fn open(folder: PathBuf) -> Network {
        Network::new(Route::Direct, Arc::new(GrantAll), Arc::new(SystemResolver { local: true }), folder)
    }

    /// The same network for the account `account` (its grants are asked for that account).
    pub fn with_account(&self, account: &str) -> Network {
        Network { account: account.to_string(), ..self.clone() }
    }

    fn ports(&self) -> MutexGuard<'_, HashMap<String, u16>> {
        self.ports.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The socket of the forwarder, started when it is first needed (a runtime is running then).
    #[cfg(unix)]
    fn forwarder_socket(&self, broker: &std::path::Path) -> Result<PathBuf, String> {
        let mut slot = self.forwarder.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(socket) = slot.as_ref() {
            return Ok(socket.clone());
        }
        let socket = self.folder.join(crate::forward::FORWARD_SOCKET);
        let ports = self.ports.clone();
        crate::forward::start(&socket, broker.to_path_buf(), Arc::new(move |host| ports.lock().unwrap_or_else(|e| e.into_inner()).get(host).copied()))?;
        *slot = Some(socket.clone());
        Ok(socket)
    }
}

/// A server's scheme, host and port: what an address names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub scheme: String,
    pub host: String,
    pub port: u16,
}

impl Origin {
    /// The origin of an address; `http` is taken for this computer only when `local_http` (a pretend server in a test).
    pub fn check(url: &str, local_http: bool) -> Result<Origin, String> {
        let parsed = Url::parse(url).map_err(|_| format!("{url:?} is not an address"))?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err("the address has a user name in it".to_string());
        }
        let host = parsed.host_str().ok_or_else(|| "the address names no server".to_string())?.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
        match parsed.scheme() {
            "https" => {}
            "http" if local_http && (host == "127.0.0.1" || host == "::1" || host == "localhost") => {}
            "http" => return Err("plain http is not allowed for another computer; Shale needs https".to_string()),
            other => return Err(format!("{other} is not an address of a server")),
        }
        let port = parsed.port_or_known_default().ok_or_else(|| "the address names no port".to_string())?;
        Ok(Origin { scheme: parsed.scheme().to_string(), host, port })
    }

    /// The host, and `:port` when it is not the scheme's own.
    pub fn label(&self) -> String {
        let default = if self.scheme == "https" { 443 } else { 80 };
        let host = if self.host.contains(':') { format!("[{}]", self.host) } else { self.host.clone() };
        if self.port == default {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

/// Whether the address `url` is one a server of Matrix may have: https, or http for this computer when `local_http` (SEC-052).
pub fn check_url(url: &str, local_http: bool) -> Result<Origin, String> {
    Origin::check(url, local_http)
}

#[derive(Debug)]
struct State {
    /// the server the person typed: its address decides how internal the account may reach
    typed: Origin,
    /// the host and port of every server the account may reach, the typed one first
    servers: Vec<(String, u16)>,
    /// the account service the homeserver announced (or that was kept from an earlier start): replaced as a whole by a fresh answer
    service: Vec<Origin>,
    /// the hosts the host program refused, with its reason: they stay off the list
    refused: Vec<(String, String)>,
    /// the hosts the person gave as the new address of the server: a request with a body may be sent on to them
    moved: Vec<(String, u16)>,
    local_http: bool,
}

/// The servers of one Matrix account, shared by the redirect policy and the resolver of its client.
#[derive(Clone)]
pub struct Hosts {
    state: Arc<Mutex<State>>,
    net: Network,
}

impl Hosts {
    /// The list of the server that was typed: a server name (`example.org`, `example.org:8448`) or an address. Only https is accepted, and http for
    /// this computer when `local_http` (a pretend server in a test).
    pub fn new(typed: &str, net: &Network, local_http: bool) -> Result<Hosts, String> {
        let url = if typed.contains("://") { typed.to_string() } else { format!("https://{typed}") };
        let origin = Origin::check(&url, local_http).map_err(|e| format!("Matrix: the server address “{typed}” is not allowed: {e}"))?;
        net.ports().insert(origin.host.clone(), origin.port);
        let state = State { servers: vec![(origin.host.clone(), origin.port)], service: Vec::new(), typed: origin, refused: Vec::new(), moved: Vec::new(), local_http };
        Ok(Hosts { state: Arc::new(Mutex::new(state)), net: net.clone() })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Ask the host program to let the account reach the typed server (done once, before the first request).
    pub async fn grant_typed(&self) -> Result<(), String> {
        let (host, port) = self.state().servers[0].clone();
        self.net.grants.allow(&self.net.account, &host, port).await.map_err(|why| format!("Matrix: the server {host} was refused: {why}"))
    }

    /// Ask the host program to let the account reach `o`; a refusal is remembered with its reason, a yes tells the forwarder the port.
    async fn grant(&self, o: &Origin) -> Result<(), String> {
        match self.net.grants.allow(&self.net.account, &o.host, o.port).await {
            Ok(()) => {
                self.net.ports().insert(o.host.clone(), o.port);
                Ok(())
            }
            Err(why) => {
                self.state().refused.push((o.label(), why.clone()));
                Err(format!("Matrix: {} was refused: {why}", o.label()))
            }
        }
    }

    /// Put the server at `url` on the list (what the homeserver announced) after the host program allowed it. An address that is not allowed
    /// (plain http for another computer, a user name in it) or that the host refused stays off the list, and the error says why.
    pub async fn add_url(&self, url: &str) -> Result<(), String> {
        let local = self.state().local_http;
        let o = Origin::check(url, local)?;
        if self.state().servers.iter().any(|(h, p)| *h == o.host && *p == o.port) {
            return Ok(());
        }
        self.grant(&o).await?;
        let mut state = self.state();
        if !state.servers.iter().any(|(h, p)| *h == o.host && *p == o.port) {
            state.servers.push((o.host, o.port));
        }
        Ok(())
    }

    /// Put the servers of these addresses on the list; one that is not allowed or refused is left out.
    pub async fn learn(&self, urls: impl IntoIterator<Item = &str>) {
        for url in urls {
            let _ = self.add_url(url).await;
        }
    }

    fn permits(&self, to: &Origin) -> bool {
        let state = self.state();
        state.servers.iter().any(|(h, p)| *h == to.host && *p == to.port) || state.service.iter().any(|o| o.host == to.host && o.port == to.port)
    }

    /// The account service as these addresses name it (what the homeserver answered, or what was kept from an earlier start), each asked of
    /// the host program first. An answer with no usable address changes nothing, so a stored list is never dropped for nothing; a fresh one
    /// replaces it as a whole, and a host that was refused is left out of it.
    pub async fn set_service(&self, urls: impl IntoIterator<Item = &str>) {
        let local = self.state().local_http;
        let mut found: Vec<Origin> = Vec::new();
        for url in urls {
            let Ok(o) = Origin::check(url, local) else { continue };
            if found.iter().any(|f| f.host == o.host && f.port == o.port) {
                continue;
            }
            let on_the_list = self.state().servers.iter().any(|(h, p)| *h == o.host && *p == o.port);
            if on_the_list || self.grant(&o).await.is_ok() {
                found.push(o);
            }
        }
        if !found.is_empty() {
            self.state().service = found;
        }
    }

    /// The addresses of the account service, to keep with the account for the next start.
    pub fn service_urls(&self) -> Vec<String> {
        self.state().service.iter().map(|o| format!("{}://{}", o.scheme, o.label())).collect()
    }

    /// Whether `to` is the address the person gave as the new one of the server (it may be sent data again).
    fn moved_to(&self, to: &Origin) -> bool {
        self.state().moved.iter().any(|(h, p)| *h == to.host && *p == to.port)
    }

    /// A redirect that needs the person: the program is asked (EXT-172) and the request fails at once. An answer that is there already puts the host on the list
    /// (and in the list of new addresses) and lets this request go on; a request with a body goes on only to a new address.
    fn ask_redirect(&self, from: &Origin, to: &Origin, with_body: bool) -> Result<(), String> {
        match self.net.grants.redirect(&self.net.account, (&from.host, from.port), &to.host, to.port, with_body) {
            answer @ (Redirect::Allowed | Redirect::AllowedAsAddress) => {
                self.net.ports().insert(to.host.clone(), to.port);
                let mut state = self.state();
                if !state.servers.iter().any(|(h, p)| *h == to.host && *p == to.port) {
                    state.servers.push((to.host.clone(), to.port));
                }
                if answer == Redirect::AllowedAsAddress && !state.moved.iter().any(|(h, p)| *h == to.host && *p == to.port) {
                    state.moved.push((to.host.clone(), to.port));
                }
                drop(state);
                // a request with a body goes on only to the new address of the server
                if with_body && answer != Redirect::AllowedAsAddress {
                    return Err(self.carries_data(to));
                }
                Ok(())
            }
            Redirect::Refused(why) => {
                self.state().refused.push((to.label(), why));
                Err(self.not_listed(to))
            }
            Redirect::Asked => Err(if with_body { self.carries_data(to) } else { format!("Matrix was sent on to {}, which is not one of this account's servers. Shale asks first: allow it, then try again.", to.label()) }),
        }
    }

    /// The words for a request with a body that was sent on to another host.
    fn carries_data(&self, to: &Origin) -> String {
        format!("Matrix was sent on to {} by a redirect that carries data. Shale asks first: only the new address of your server gets it; answer, then try again.", to.label())
    }

    /// Why a host is not on the list, in words: the host program's reason when it refused it.
    fn not_listed(&self, to: &Origin) -> String {
        let state = self.state();
        match state.refused.iter().rev().find(|(label, _)| *label == to.label()) {
            Some((_, why)) => format!("Matrix was sent on to {}, which the connection was not allowed to reach: {why}", to.label()),
            None => format!("Matrix was sent on to {}, which is not one of this account's servers; Shale does not follow that", to.label()),
        }
    }

    /// Whether a redirect (`status`, from the last of `previous`, to `next`) may be followed; the reason in words if not. A host that is not on the list
    /// is asked of the program, which may block until the person answers.
    pub fn judge_redirect(&self, status: u16, previous: &[Url], next: &Url) -> Result<(), String> {
        let Some(last) = previous.last() else { return Ok(()) };
        if previous.len() > MAX_REDIRECTS {
            return Err("Matrix: the server sent the request on too many times (a redirect loop) — check the address".to_string());
        }
        let local = self.state().local_http;
        let from = Origin::check(last.as_str(), true).map_err(|e| format!("Matrix: {e}"))?;
        let to = Origin::check(next.as_str(), local).map_err(|e| format!("Matrix was sent on to an address that is not allowed: {e}"))?;
        if from.scheme == "https" && to.scheme == "http" {
            return Err(format!("Matrix was sent on from {} to {} over plain http; Shale does not follow that", from.label(), to.label()));
        }
        if from.host != to.host || from.port != to.port {
            // a 307 or 308 sends the request again as it is, body included: that goes to another host only if the person said it is the server's new address
            let with_body = matches!(status, 307 | 308) && !is_bodyless();
            if (with_body && !self.moved_to(&to)) || !self.permits(&to) {
                self.ask_redirect(&from, &to, with_body)?;
            }
        }
        Ok(())
    }

    /// The redirect policy of the client: [`Hosts::judge_redirect`] decides each hop.
    pub fn policy(&self) -> redirect::Policy {
        let hosts = self.clone();
        redirect::Policy::custom(move |attempt| match hosts.judge_redirect(attempt.status().as_u16(), attempt.previous(), attempt.url()) {
            Ok(()) => attempt.follow(),
            Err(why) => attempt.error(why),
        })
    }

    /// The `reqwest` client for matrix-sdk: what the SDK builds for itself (its user agent, TLS 1.2 or newer, the system's certificates), with this
    /// list's redirect policy and the route of EXT-173.
    pub fn client(&self) -> Result<reqwest::Client, String> {
        let builder = reqwest::Client::builder().user_agent("matrix-rust-sdk").tls_version_min(reqwest::tls::Version::TLS_1_2).timeout(REQUEST_TIMEOUT).redirect(self.policy());
        let builder = match &self.net.route {
            #[cfg(unix)]
            Route::Broker(broker) => builder.unix_socket(self.net.forwarder_socket(broker)?),
            #[cfg(not(unix))]
            Route::Broker(_) => return Err("Windows runs Matrix in process: there is no broker for the helper".to_string()),
            Route::Direct => builder.dns_resolver(Guard(self.clone())),
        };
        builder.build().map_err(|e| format!("Matrix: the connection could not be set up: {e}"))
    }
}

/// The resolver of the direct route: only the servers of the list are resolved, by the program's [`Resolver`].
struct Guard(Hosts);

impl dns::Resolve for Guard {
    fn resolve(&self, name: dns::Name) -> dns::Resolving {
        let hosts = self.0.clone();
        let host = name.as_str().to_ascii_lowercase();
        Box::pin(async move { resolve_listed(hosts, host).await.map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e.into() }) })
    }
}

async fn resolve_listed(hosts: Hosts, host: String) -> Result<dns::Addrs, String> {
    let (listed, typed) = {
        let state = hosts.state();
        (state.servers.iter().any(|(h, _)| *h == host) || state.service.iter().any(|o| o.host == host), state.typed.host.clone())
    };
    if !listed {
        return Err(format!("Matrix: {host} is not one of this account's servers"));
    }
    let addrs = hosts.net.resolver.resolve(&typed, &host).await?;
    Ok(Box::new(addrs.into_iter()))
}

/// The list of an account and the client that goes with it, for the lookups that put servers on the list.
pub struct Guarded {
    hosts: Hosts,
    client: reqwest::Client,
}

/// A client builder of matrix-sdk with the client of [`Hosts::client`], for the server the person typed (`discover`: a name or address whose
/// `.well-known` is looked up) or the address found at sign-in. The delegation that `.well-known` names goes on the list before the SDK asks for
/// it (the SDK looks the file up itself and then talks to the address in it): the host program is asked first (EXT-172) and a refusal fails
/// the call with its words.
pub async fn guarded(net: &Network, typed: &str, discover: bool, known: &[String], local_http: bool) -> Result<(matrix_sdk::ClientBuilder, Guarded), String> {
    let hosts = Hosts::new(typed, net, local_http)?;
    hosts.grant_typed().await?;
    hosts.set_service(known.iter().map(String::as_str)).await;
    let client = hosts.client()?;
    let guarded = Guarded { hosts, client };
    if discover {
        guarded.learn_delegation().await?;
    }
    Ok((matrix_sdk::Client::builder().http_client(guarded.client.clone()), guarded))
}

impl Guarded {
    /// The `.well-known` of the typed server names the address of the homeserver (`m.homeserver`); it goes on the list. Nothing happens when there
    /// is no file or it names no address.
    async fn learn_delegation(&self) -> Result<(), String> {
        let typed = self.hosts.state().typed.clone();
        let url = format!("{}://{}/.well-known/matrix/client", typed.scheme, typed.label());
        let value = get_json(&self.client, url).await;
        let Some(base) = value.as_ref().and_then(|v| v.pointer("/m.homeserver/base_url")).and_then(|v| v.as_str()) else { return Ok(()) };
        let local = self.hosts.state().local_http;
        if Origin::check(base, local).is_err() {
            return Ok(());
        }
        self.hosts.add_url(base).await
    }

    /// The addresses of the account service now on the list, for the record of the account.
    pub fn service_urls(&self) -> Vec<String> {
        self.hosts.service_urls()
    }

    /// The account service (OAuth 2.0) that the homeserver announces: its issuer, the endpoints the client calls (token, registration,
    /// revocation, device) go on the list. The homeserver's own answer is trusted for these names, and the host program checks each one (EXT-172).
    /// One try with a short limit and no retry, so that a start without the network is not held up (the sign-in and the renewal of a saved
    /// session need these servers, and are refused with the reason if the lookup failed). Done at every start of a client.
    pub async fn learn_account_service(&self, homeserver: &Url) {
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
            let urls: Vec<&str> = keys.iter().filter_map(|k| metadata.get(*k).and_then(|v| v.as_str())).collect();
            self.hosts.set_service(urls).await;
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
pub fn explain(e: &(dyn std::error::Error + 'static)) -> String {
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
