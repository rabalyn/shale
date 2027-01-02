//! What the window keeps of the add-on host (EXT-086 to EXT-088, #992): the add-ons that are installed or shipped, which of
//! them are switched on, and the [`Host`] of each one that was started. It is one sub-state of the window
//! (`ShaleApp::addons_app`), not fields of it.
//!
//! * [`AddonsApp`] (here): the installer, the launchers and the hosts. `start` is the one way an add-on gets started, and
//!   it starts only an add-on that is installed and switched on (EXT-002, EXT-029); the helper then runs in the sandbox
//!   of EXT-031 or is refused with the reason.
//! * [`page`]: the model of Settings → Add-ons: what the page lists, in words (EXT-087, EXT-039).
//! * [`requires`]: the vault's `requires` list and the "needs add-on X" model (EXT-088, EXT-029).
//! * [`settings`]: the settings sections of the installed add-ons, from their manifests (EXT-089, EXT-048).
//! * [`grant`]: the write grant of an add-on in a vault, as the page shows it (EXT-033); [`consent`]: the first-write question that stores it (EXT-020).
//! * [`accounts`] (methods of [`AddonsApp`]), [`scheduler`] and [`device`]: the accounts of the add-ons, the form of one, and the
//!   host's scheduler that runs their syncs on the one computer that syncs the vault (EXT-104, EXT-105, #1020).
//! * [`queue`] and `queue_run`: what waits for an add-on to be free, because an add-on does one run at a time (EXT-412).
//! * [`services`]: the services a started add-on is served (`vault/propose`, `vault/list`, `vault/retire`, `vault/state`, the files of a
//!   proposal through the spool), bound to the open vault; [`target`]: what a run says about the vault and the account.
//! * [`links`]: the links the manifests (and the index) ask the host to draw at its places, read, checked and ordered (EXT-238 to EXT-242).
//! * [`runs`]: a call of an add-on that a job makes on its own thread, with the account's connection and record (EXT-195, the calendars of an add-on).
//! * [`wired`]: what a running add-on reports (its index, notifications, long tasks and caches) reaches the search, the
//!   notification bus, the busy list and the data usage, through registries that grow while the app runs (EXT-091).
//!
//! Nothing here draws (`settings/addons.rs` does) and nothing blocks the UI thread: a host answers from its own threads and
//! calls the waker when its status changes.

mod accounts;
mod chat_link;
mod claims;
pub mod consent;
pub(crate) mod demo;
mod device;
pub mod grant;
mod launchers;
pub mod links;
pub(crate) mod matching;
pub mod page;
mod prepare;
pub mod queue;
mod queue_run;
pub mod requires;
pub mod runs;
pub mod scheduler;
pub mod services;
pub mod target;
mod wired;

pub use accounts::{AddonAccounts, Prune, RunEnv};

pub use wired::{IndexHandle, Post};
pub mod settings;

#[cfg(test)]
mod accounts_tests;
#[cfg(test)]
mod prepare_tests;
#[cfg(test)]
mod queue_tests;
#[cfg(test)]
pub(crate) mod testkit;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod wired_tests;

use super::accounts::form::Form;
use super::host::{Config, Host, Pending, Requester, Status};
use super::launch::Launcher;
use super::net::NetService;
use super::package::cached::Cached;
use super::package::installer::{installer, Installer, Kind, Shipped};
use super::package::plain_id;
use super::package::store::Store;
use super::package::target::{Arch, Target};
use super::services::banner::banner;
use super::services::spool::Spool;
use super::services::ServiceHandler;
use super::supervise::Timing;
use crate::busy::Busy;
use crate::chat::Waker;
use crate::extension::watch::{Guard, Verdict};
use crate::update::kind::Os;
use scheduler::Scheduler;
use serde_json::{json, Value};
use services::Services;
use shale_source_protocol::{feature, methods, Capabilities, Manifest, SinkDecl};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wired::Wired;

/// How often the index of an add-on is written to its data folder while batches arrive.
const SAVE_EVERY: Duration = Duration::from_secs(5);

/// The features the window offers add-on `id` in the `ssp/hello` of its host (EXT-094, EXT-104, EXT-105, EXT-300): the accounts', those of its families, the services' (EXT-101
/// to EXT-103), the chat ones, the forge one, the link source, the shared lists and the texts. The one list: [`AddonsApp::start`] and the tests that play the window's host (`testkit::window_hello`, #1467) both make it here.
pub(crate) fn host_features(id: &str, manifest: Option<&Manifest>, services: &Services) -> Vec<String> {
    let accounts = super::accounts::FEATURES.iter().copied().chain(super::accounts::family_features(manifest).iter().copied());
    accounts
        .chain(services.features())
        .chain(super::chat::services::features(id, manifest))
        .chain(super::forge::features(id))
        .chain(super::link_source::features(manifest))
        .chain(super::lists::features(manifest))
        .chain(super::texts::features(manifest))
        .map(str::to_string)
        .collect()
}

/// Makes the launcher of an add-on's helper: a helper process in the app (EXT-107: the Zammad add-on in process on Windows and macOS), an in-process source in a test.
pub trait Launchers {
    /// A launcher for the helper file `helper` of add-on `id`, which may use what `caps` names (EXT-009).
    fn launcher(&self, id: &str, helper: PathBuf, caps: Capabilities) -> io::Result<Box<dyn Launcher>>;

    /// The launcher of one run of a sink (EXT-136): the helper may also read the paths of `read` (the run's input folder, the state file)
    /// and read and write the paths of `write` (its output folder). A launcher that confines nothing (an in-process add-on) ignores them.
    fn sink_launcher(&self, id: &str, helper: PathBuf, caps: Capabilities, _read: Vec<PathBuf>, _write: Vec<PathBuf>) -> io::Result<Box<dyn Launcher>> {
        self.launcher(id, helper, caps)
    }

    /// The launcher of a helper that reads the files of a format (the diagram add-ons): [`Launchers::sink_launcher`], and a helper process has a limit on the memory it maps.
    fn format_launcher(&self, id: &str, helper: PathBuf, caps: Capabilities, read: Vec<PathBuf>, write: Vec<PathBuf>) -> io::Result<Box<dyn Launcher>> {
        self.sink_launcher(id, helper, caps, read, write)
    }

    /// A launcher for one run of an importer's helper (EXT-146): like [`Launchers::launcher`], and the helper may also read the
    /// folder `input`, read-only, and write in the run's own folder `output` (EXT-480). The default is for launchers that confine
    /// nothing themselves (an in-process source, a test).
    fn importer(&self, id: &str, helper: PathBuf, caps: Capabilities, _input: &Path, _output: &Path) -> io::Result<Box<dyn Launcher>> {
        self.launcher(id, helper, caps)
    }
}

/// What [`AddonsApp`] is made of; the tests pass their own.
pub struct Env {
    pub installer: Box<dyn Installer>,
    pub launchers: Box<dyn Launchers>,
    /// Whether `x-` features are admitted: a development build only (EXT-007).
    pub allow_experimental: bool,
    pub timing: Timing,
    /// The data folder (`userdirs::data_dir()`): each add-on's folder, and its index file in it, are below it (EXT-022, EXT-021).
    pub data_root: PathBuf,
    /// How often an index that changed is written.
    pub index_save_every: Duration,
}

/// The folder that holds the helpers `shale-source-<id>` that ship with the app (EXT-083, EXT-106): the folder of the
/// executable (on macOS `Shale.app/Contents/MacOS`); in a development build whose executable is a test binary, in
/// `target/<profile>`, where cargo puts the helpers: the folder above `deps` (the old layout of cargo's build folder), or the
/// folder above `build` for a binary in `build/<package>/<hash>/out` (the new layout).
pub fn shipped_dir(exe: &Path, development: bool) -> PathBuf {
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    if !development {
        return dir;
    }
    let named = |p: Option<&Path>, name: &str| p.and_then(Path::file_name).is_some_and(|n| n == name);
    if named(Some(&dir), "deps") {
        if let Some(up) = dir.parent() {
            return up.to_path_buf();
        }
    }
    // `<profile>/build/<package>/<hash>/out`
    if named(Some(&dir), "out") {
        let build = dir.ancestors().nth(3);
        if named(build, "build") {
            if let Some(profile) = build.and_then(Path::parent) {
                return profile.to_path_buf();
            }
        }
    }
    dir
}

/// The installer of this system over `data_root` (`userdirs::data_dir()`): what is installed and what ships next to the executable
/// (EXT-086). The importers of the app (`importers`) read their add-ons from it too.
pub fn system_installer(data_root: &Path) -> Box<dyn Installer + Send> {
    let os = Os::current();
    // a processor there are no packages for lists the helpers next to the executable like any other (the name of a
    // helper depends on the system only), and downloads nothing
    let target = Target::current().unwrap_or(Target { os, arch: Arch::X86_64 });
    let exe = std::env::current_exe().unwrap_or_default();
    // pattern-ok: a development build looks for the helpers in the cargo target folder; a release build does not (EXT-086)
    let shipped = shipped_dir(&exe, cfg!(debug_assertions));
    installer(Kind::choose(os, flatpak()), Store::new(data_root.to_path_buf()), target, env!("CARGO_PKG_VERSION"), shipped)
}

/// The real launchers of this system over `data_root` (`userdirs::data_dir()`).
pub fn system_launchers(data_root: &Path) -> Box<dyn Launchers + Send> {
    launchers::system(data_root.to_path_buf())
}

/// Whether this copy runs as a Flatpak, whose add-ons are Flatpak extensions (EXT-037).
fn flatpak() -> bool {
    cfg!(target_os = "linux") && Path::new("/.flatpak-info").exists()
}

/// What the add-on answered to the check of the Start button (a ping, which starts it first when it is not running).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Check {
    Waiting,
    Answered,
    Failed(String),
}

impl Check {
    pub fn text(&self) -> String {
        match self {
            Check::Waiting => "waiting for an answer".to_string(),
            Check::Answered => "started and answered".to_string(),
            Check::Failed(why) => format!("did not answer: {why}"),
        }
    }
}

/// Ends a host without making the UI thread wait for it: stopping a helper can take as long as the host's grace time (a helper that does
/// not end when its input closes is killed after it), and the window never waits for that.
fn release(host: Host) {
    if std::thread::Builder::new().name("extension-stop".into()).spawn(move || drop(host)).is_err() {
        tracing::warn!("could not start the thread that stops an add-on");
    }
}

struct Running {
    host: Host,
    /// The banner of a crash loop was shown (once per crash loop, not at every frame).
    announced: bool,
    /// The ping of the last check that waits for its answer.
    ping: Option<Pending>,
    check: Option<Check>,
    /// The connection service of this add-on (EXT-062): the accounts' connections are made from it.
    net: Arc<NetService>,
    /// The accounts the add-on was told last: the list as the settings file held it (none: not told yet).
    registered: Option<Option<Value>>,
    /// The logins registry as the add-on's accounts were made from it last (EXT-194): a login that was edited makes a new registration.
    registered_logins: Vec<crate::logins::Login>,
    /// The services of this add-on, bound to the open vault (EXT-057, EXT-101 to EXT-103).
    services: Arc<Services>,
    /// The watcher of its folder, for an add-on with `[storage]` (EXT-493).
    guard: Option<Guard>,
}

/// The add-ons of the window.
pub struct AddonsApp {
    env: Env,
    hosts: BTreeMap<String, Running>,
    /// The add-ons that are installed and switched on, with what their reports have registered (EXT-091).
    wired: BTreeMap<String, Wired>,
    /// The window's busy list, for the long tasks of the add-ons (EXT-015).
    busy: Busy,
    /// The add-ons that saved tabs of the open vault asked for and that are not here (EXT-088).
    pub missing_views: BTreeSet<String>,
    /// The settings sections of the installed add-ons (EXT-089).
    pub settings: settings::Settings,
    /// The requests to the link sources that are on their way (EXT-448).
    pub link_asker: super::link_source::Asker,
    /// The add-ons' entries of the registry of link sources and their searches (EXT-435, EXT-448).
    pub link_searches: super::link_source::Searches,
    /// A screenshot run that shows the link sources (DEV-007): searches and cards are answered from a made-up table instead of being sent.
    pub link_demo: Option<super::link_demo::LinkDemo>,
    /// The shape sets that the add-ons ship, and the vault's own, read in the background (SHAPE-026).
    pub shapes: crate::shapes::Shelf,
    /// The form of the account that is added or edited on Settings → Add-ons (EXT-104).
    form: Option<Form>,
    /// The logins registry (EXT-194) as the window last told it: the accounts that name a login are told its address and name, and their connections
    /// are made from its user name and the keyring's password.
    logins: Vec<crate::logins::Login>,
    /// What the runner of one-off calls is told: the add-ons that are installed and on, their accounts and the logins (EXT-195).
    runs: Arc<std::sync::Mutex<runs::Table>>,
    /// The form of the login that is added or edited on Settings → Add-ons (EXT-194).
    login_form: Option<super::accounts::login_form::LoginForm>,
    /// The syncs of the accounts (EXT-105).
    scheduler: Scheduler,
    /// The syncs and retentions that wait for their add-on to be free, one at a time per add-on (EXT-412).
    queue: queue::Waiting,
    /// The retentions that are on now, from the setting of the frame the request of the line leaves in (EXT-412): what a retention that waited does when its turn comes.
    retentions: queue::Retentions,
    /// The matching of the contacts of the address-book families with the own address books (EXT-115).
    matching: crate::contacts::service::Matching,
    /// The computers that sync the add-ons of the open vault, with the vault's folder (EXT-105).
    devices: Option<(PathBuf, device::Devices)>,
    /// The open vault and its addons folder setting, which the services of every started add-on are bound to.
    vault: Option<(PathBuf, String)>,
    /// The window's lock on the vault's files (SYNC-013), which the writes of the add-ons' notes hold; set once by [`AddonsApp::set_tree`].
    tree: crate::git::TreeLock,
    /// The source folders are being moved, or were moved by a newer Shale (ADDON-028): no sync starts, no note is written.
    paused: bool,
    /// The horizon of the fetch of each add-on in months (ZAM-049), which the data usage settings name.
    horizons: BTreeMap<String, u32>,
    /// The add-ons whose first-write question the person answered with Not now: not asked again in this run (EXT-020).
    consent_declined: BTreeSet<String>,
    /// The add-ons that were told of a removed account and have not answered: add-on, account, answer.
    removals: Vec<(String, String, Pending)>,
    /// The add-ons whose start waits for a thread (EXT-489).
    preparing: BTreeMap<String, prepare::Preparing>,
    /// The failed start of an add-on that the person was told, not to be told again until they ask.
    told: BTreeMap<String, String>,
    /// The failed starts the chat link has not taken yet.
    failed: BTreeMap<String, String>,
    /// Holds the thread of a start until the test lets it go.
    #[cfg(test)]
    pub(crate) gate: Option<Arc<std::sync::Mutex<std::sync::mpsc::Receiver<()>>>>,
    /// The add-ons the person stopped with Stop in Settings → Add-ons: nothing starts them on its own (the chat helper of an add-on with accounts, the scheduled syncs and cleanups) until the person starts them again
    /// ([`AddonsApp::allow_start`]) or Shale restarts (EXT-283).
    stopped_by_person: BTreeSet<String>,
    /// The add-ons the watcher of their folder stopped, with why: they stay off until the person starts them (EXT-493).
    halted: BTreeMap<String, String>,
    /// The folders the installed add-ons and the core sources write into, as the settings name them now (EXT-120).
    claims: claims::Claims,
    /// The entries of the busy list for the notes an add-on's writer is writing, by add-on (EXT-118).
    writing: BTreeMap<String, crate::busy::Task>,
    /// Notes were written and nothing covered waits any more: the window scans the vault in the background (EXT-118).
    batch_done: bool,
    /// Something the grants cover waits to be written or taken (EXT-118).
    pending: bool,
    /// The pushes and checks of the sinks and what the page of Settings → Add-ons → Publishing keeps of them (EXT-133, EXT-140).
    pub sinks: super::sink::state::SinksState,
    /// The checks of the engines of the installed add-ons, which their pages draw (EXT-221).
    pub engine_checks: super::engine::state::Checks,
    /// The installer's list and manifests, kept (EXT-155): the installer in `env` is this one.
    cached: Rc<Cached>,
    /// Every sink of every installed add-on, with its add-on's name, built from `cached` when its generation changed (EXT-155).
    sink_cache: RefCell<Option<(u64, Rc<Vec<SinkEntry>>)>>,
    /// The names the add-ons write themselves with, by id, for one state of the installed set (EXT-232).
    written_names: RefCell<(u64, BTreeMap<String, Rc<str>>)>,
    /// The add-ons of the signed index that are not installed (EXT-027, EXT-230); empty until the index is downloaded (#1028).
    offered: Vec<Offered>,
}

/// An add-on of the index that is not installed: its id, the name the index gives it and the links the index asks for (EXT-242, already checked).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub id: String,
    pub name: String,
    pub links: Vec<shale_source_protocol::LinkDecl>,
}

/// One sink of an installed add-on: the id of the add-on, the name of the add-on as its manifest gives it, and the declaration.
type SinkEntry = (String, Option<String>, SinkDecl);

impl AddonsApp {
    pub fn new(env: Env) -> AddonsApp {
        let cached = Cached::new(env.installer);
        let env = Env { installer: Box::new(Rc::clone(&cached)), ..env };
        let settings = settings::Settings::load(env.installer.as_ref());
        AddonsApp {
            env,
            hosts: BTreeMap::new(),
            wired: BTreeMap::new(),
            busy: Busy::default(),
            missing_views: BTreeSet::new(),
            settings,
            link_asker: Default::default(),
            link_searches: Default::default(),
            link_demo: None,
            shapes: Default::default(),
            form: None,
            logins: Vec::new(),
            runs: Arc::default(),
            login_form: None,
            scheduler: Scheduler::default(),
            queue: queue::Waiting::default(),
            retentions: queue::Retentions::new(),
            matching: crate::contacts::service::Matching::default(),
            devices: None,
            vault: None,
            tree: crate::git::TreeLock::unbound(),
            paused: false,
            horizons: BTreeMap::new(),
            consent_declined: BTreeSet::new(),
            removals: Vec::new(),
            preparing: BTreeMap::new(),
            told: BTreeMap::new(),
            failed: BTreeMap::new(),
            #[cfg(test)]
            gate: None,
            stopped_by_person: BTreeSet::new(),
            halted: BTreeMap::new(),
            claims: claims::Claims::default(),
            writing: BTreeMap::new(),
            batch_done: false,
            pending: false,
            sinks: Default::default(),
            engine_checks: Default::default(),
            cached,
            sink_cache: RefCell::new(None),
            written_names: RefCell::default(),
            offered: Vec::new(),
        }
    }

    /// The runner of one-off calls of the add-ons (EXT-195): it is `Send` and `Sync`, and what it knows (which add-ons are installed and on, their accounts, the
    /// logins) is kept up to date by [`AddonsApp::tick`] and [`AddonsApp::sync_accounts`].
    pub fn runner(&self) -> runs::Runner {
        let root = self.env.data_root.clone();
        let launch_root = root.clone();
        let launch: runs::Launch = Arc::new(move |id, helper, caps| launchers::system(launch_root.clone()).launcher(id, helper, caps));
        runs::Runner::new(Arc::clone(&self.runs), launch, root)
    }

    /// Tells the runner which add-ons are installed (when the installer's list changed) and which are on.
    fn refresh_runs(&mut self, enabled: &[String]) {
        let generation = self.cached.generation();
        let mut table = self.runs.lock().unwrap_or_else(|e| e.into_inner());
        table.set_installed(generation, || self.installed().into_iter().filter_map(|s| Some((s.id.clone(), (self.env.installer.helper(&s.id)?, self.env.installer.manifest(&s.id)?)))).collect());
        table.set_enabled(enabled);
    }

    /// The add-ons of the index that are not installed, for their pages in Settings (EXT-230).
    pub fn offered(&self) -> Vec<Offered> {
        self.offered.clone()
    }

    /// Lists an add-on of the index that is not installed. Built for tests only until the download of the index (#1028, EXT-027).
    #[cfg(test)]
    pub fn offer(&mut self, id: &str, name: &str) {
        self.offer_with_links(id, name, Vec::new());
    }

    /// Like [`AddonsApp::offer`], with the links the index asks for (EXT-242). Built for tests only until the download of the index (#1028).
    #[cfg(test)]
    pub fn offer_with_links(&mut self, id: &str, name: &str, links: Vec<shale_source_protocol::LinkDecl>) {
        self.offered.push(Offered { id: id.to_string(), name: name.to_string(), links });
    }

    /// The window's busy list: the long tasks that add-ons report are listed in it. Set before the first [`AddonsApp::pump`].
    pub fn set_busy(&mut self, busy: Busy) {
        self.busy = busy;
    }

    /// The state of this system: the installer of its kind over `data_root` (`userdirs::data_dir()`) and the folder of the
    /// executable (EXT-086).
    pub fn real(data_root: PathBuf) -> AddonsApp {
        let installer = system_installer(&data_root);
        // pattern-ok: experimental add-ons are offered by a development build only (EXT-086)
        AddonsApp::new(Env { installer, launchers: launchers::system(data_root.clone()), allow_experimental: cfg!(debug_assertions), timing: Timing::default(), data_root, index_save_every: SAVE_EVERY })
    }

    /// The data folder (`userdirs::data_dir()`) the add-ons' folders are below; the input folder of an engine's compile is made in it (EXT-223).
    pub fn data_root(&self) -> &Path {
        &self.env.data_root
    }

    /// How add-ons come to this system (EXT-036, EXT-037).
    pub fn kind(&self) -> Kind {
        self.env.installer.kind()
    }

    /// The add-ons that are installed or ship with the app, by id.
    pub fn installed(&self) -> Vec<Shipped> {
        self.env.installer.installed()
    }

    /// What a run of sink `sink` of add-on `addon` needs (EXT-133): the declaration in its manifest, its helper and what the manifest allows it.
    pub fn sink_target(&self, addon: &str, sink: &str) -> Result<(SinkDecl, PathBuf, Capabilities), String> {
        let name = page::name_of(addon);
        if !self.is_installed(addon) {
            return Err(format!("{name} is not installed"));
        }
        let manifest = self.env.installer.manifest(addon).ok_or_else(|| format!("{name} has no manifest"))?;
        let decl = manifest.sinks.iter().find(|s| s.id == sink).cloned().ok_or_else(|| format!("{name} has no sink {sink}"))?;
        let helper = self.env.installer.helper(addon).ok_or_else(|| format!("{name} has no program to start"))?;
        Ok((decl, helper, manifest.capabilities))
    }

    /// The launcher of one run of a sink: the helper in the sandbox of EXT-031 that may also read `read` and write `write` (EXT-136).
    pub fn sink_launcher(&self, addon: &str, helper: PathBuf, caps: Capabilities, read: Vec<PathBuf>, write: Vec<PathBuf>) -> io::Result<Box<dyn Launcher>> {
        self.env.launchers.sink_launcher(addon, helper, caps, read, write)
    }

    /// The sinks of the installed add-ons that are switched on, with the id of their add-on, in the order of the ids: what Settings → Add-ons → Publishing,
    /// the palette and the menu list (EXT-133, EXT-140).
    pub fn sink_list(&self, enabled: &[String]) -> Vec<(String, SinkDecl)> {
        self.sink_entries().iter().filter(|(addon, _, _)| enabled.contains(addon)).map(|(addon, _, decl)| (addon.clone(), decl.clone())).collect()
    }

    /// The sinks of add-on `addon`, switched on or not, in the order of its manifest: what its page in Settings draws (EXT-232).
    pub fn sink_decls(&self, addon: &str) -> Vec<SinkDecl> {
        self.sink_entries().iter().filter(|(id, _, _)| id == addon).map(|(_, _, decl)| decl.clone()).collect()
    }

    /// A number that changes whenever the installed set was dropped from what is kept (EXT-155): what is made from the manifests (the note types
    /// of the add-ons, LINK-067) is made again when it does, and a read of the manifests happens only then.
    pub fn installed_generation(&self) -> u64 {
        self.cached.generation()
    }

    /// What is installed changed (an install, a removal or an update went through the installer): what is kept is read again at the next ask (EXT-155).
    #[cfg(test)]
    pub(crate) fn installer_changed(&self) {
        self.cached.invalidate();
    }

    /// The name add-on `id` writes itself with in titles and buttons (EXT-232, `addon_settings::written_name`), kept until the
    /// installed set changes: a frame clones no manifest (EXT-155).
    pub(crate) fn written_name(&self, id: &str) -> Rc<str> {
        let generation = self.cached.generation();
        let mut kept = self.written_names.borrow_mut();
        if kept.0 != generation {
            *kept = (generation, BTreeMap::new());
        }
        if let Some(name) = kept.1.get(id) {
            return Rc::clone(name);
        }
        let name: Rc<str> = crate::addon_settings::written_name(self.manifest(id).and_then(|m| m.name).as_deref(), id).into();
        kept.1.insert(id.to_string(), Rc::clone(&name));
        name
    }

    /// The name of add-on `addon` as its manifest gives it, from what is kept (EXT-155).
    pub fn manifest_name(&self, addon: &str) -> Option<String> {
        self.sink_entries().iter().find(|(id, _, _)| id == addon).and_then(|(_, name, _)| name.clone())
    }

    /// Every sink of every installed add-on in the order of the ids, built again only when the installed set was dropped from the cache (EXT-155):
    /// a frame reads no file.
    fn sink_entries(&self) -> Rc<Vec<SinkEntry>> {
        let generation = self.cached.generation();
        let mut kept = self.sink_cache.borrow_mut();
        if let Some((_, entries)) = kept.as_ref().filter(|(made, _)| *made == generation) {
            return Rc::clone(entries);
        }
        let mut out = Vec::new();
        for shipped in self.installed() {
            if let Some(manifest) = self.env.installer.manifest(&shipped.id) {
                out.extend(manifest.sinks.into_iter().map(|s| (shipped.id.clone(), manifest.name.clone(), s)));
            }
        }
        let entries = Rc::new(out);
        *kept = Some((generation, Rc::clone(&entries)));
        entries
    }

    /// The installer of this system: what is installed and what ships with the app (the importers of the add-ons are read from it, EXT-144).
    pub fn installer(&self) -> &dyn Installer {
        self.env.installer.as_ref()
    }

    pub fn is_installed(&self, id: &str) -> bool {
        plain_id(id) && self.env.installer.helper(id).is_some()
    }

    pub fn ships(&self, id: &str) -> bool {
        self.env.installer.ships(id)
    }

    /// The capabilities of a downloaded add-on's manifest; none while there is no manifest (a shipped helper).
    pub fn capabilities(&self, id: &str) -> Option<Capabilities> {
        self.env.installer.manifest(id).map(|m| m.granted())
    }

    /// Where a started add-on is; none while it was never started or was stopped.
    pub fn status(&self, id: &str) -> Option<Status> {
        self.hosts.get(id).map(|r| r.host.status())
    }

    /// Starts add-on `id`, or says why not (EXT-002, EXT-086): it must be installed and switched on (`enabled` is the
    /// settings' list), so nothing starts by itself and nothing runs that the person switched off. The helper is started by
    /// the host, lazily, through the sandbox; a system that cannot confine it makes the status `Refused` with the reason.
    /// An add-on that is started already is asked to start again, which does nothing while it runs.
    pub fn start(&mut self, id: &str, enabled: &[String], waker: &Waker) -> Result<(), String> {
        let name = page::name_of(id);
        if !self.is_installed(id) {
            return Err(format!("{name} is not installed"));
        }
        if !enabled.iter().any(|e| e == id) {
            return Err(format!("{name} is switched off: turn it on in Settings → Add-ons"));
        }
        if let Some(running) = self.hosts.get(id) {
            running.host.ensure_started();
            return Ok(());
        }
        // without its English texts an add-on is not started (LANG-019)
        if let Some(why) = crate::extension::texts::unusable(id) {
            return Err(format!("{name} is not started: {why}"));
        }
        // a layout that collides with another installed add-on's would take its notes for its own (EXT-095)
        if let Some(why) = self.layout_collision(id) {
            return Err(format!("{name} is not started: {why}"));
        }
        self.start_new(id, waker)
    }

    /// Makes the host of add-on `id` and starts it: the part of [`AddonsApp::start`] that waits for nothing.
    fn launch(&mut self, id: &str, waker: &Waker, spool: Arc<Spool>) -> Result<(), String> {
        let name = page::name_of(id);
        let helper = self.env.installer.helper(id).ok_or_else(|| format!("{name} has no program to start"))?;
        let caps = self.capabilities(id).unwrap_or_default();
        let guard = self.watch_folder(id, &name, waker)?;
        let launcher = self.env.launchers.launcher(id, helper, caps).map_err(|e| format!("{name} could not be started: {e}"))?;
        let mut config = Config::new(id, waker.clone());
        config.allow_experimental = self.env.allow_experimental;
        config.timing = self.env.timing.clone().allowing_storage(self.capabilities(id).is_some_and(|c| c.storage));
        // the host serves the accounts' features (EXT-094, EXT-104, EXT-105) and the services (EXT-101 to EXT-103), and answers
        // `http/request` for its accounts (EXT-062)
        let net = Arc::new(NetService::new());
        let manifest = self.env.installer.manifest(id);
        let services = Services::new(id, manifest.as_ref(), Arc::clone(&net), spool);
        services.set_tree(self.tree.clone());
        services.set_device_state(&self.env.data_root, manifest.as_ref());
        services.set_paused(self.paused);
        // the notes of the forge add-on come only from a click of Follow: never into another vault than the one of the click (EXT-324)
        if let Some(clicks) = super::forge::clicks_for(id) {
            services.set_clicks(clicks);
        }
        if let Some((root, addons_folder)) = &self.vault {
            services.bind(Some(root), addons_folder);
        }
        // a chat add-on gets the chat features (EXT-162), and the session secret when it is the add-on that is handed its own (EXT-171)
        let is_chat = !super::chat::services::features(id, manifest.as_ref()).is_empty();
        if is_chat {
            services.set_chat(super::chat::services::ChatServices::new(id));
        }
        config.features = host_features(id, manifest.as_ref(), &services);
        config.net = Some(Arc::clone(&net));
        config.services = Some(Arc::clone(&services) as Arc<dyn ServiceHandler>);
        let host = Host::new(config, launcher).map_err(|e| format!("{name} could not be started: {e}"))?;
        // the sync of a chat account is a connection that lives as long as the account is open: the helper is not stopped for being idle (EXT-002)
        if is_chat {
            host.set_long_lived(true);
        }
        host.ensure_started();
        self.hosts.insert(id.to_string(), Running { host, announced: false, ping: None, check: None, net, registered: None, registered_logins: Vec::new(), services, guard });
        Ok(())
    }

    /// The folder where the host's blobs of add-on `id` are (EXT-101).
    pub fn spool_dir(&self, id: &str) -> std::path::PathBuf {
        super::launch::host_dir(&self.env.data_root, id).join("spool")
    }

    /// Asks a started add-on to answer a ping (the Start button of the page): it is started first when it is not running, and
    /// the answer, or why there is none, comes to [`AddonsApp::check_of`] by a later `tick` (nothing waits).
    pub fn check(&mut self, id: &str) {
        if let Some(wish) = self.preparing.get_mut(id).and_then(|p| p.wish.as_mut()) {
            wish.ping = true;
        }
        if let Some(r) = self.hosts.get_mut(id) {
            r.ping = Some(r.host.request(methods::PING, json!({})));
            r.check = Some(Check::Waiting);
        }
    }

    /// What the last check of add-on `id` found, none before one was made.
    pub fn check_of(&self, id: &str) -> Option<Check> {
        if self.preparing.get(id).and_then(|p| p.wish.as_ref()).is_some_and(|w| w.ping) {
            return Some(Check::Waiting);
        }
        self.hosts.get(id).and_then(|r| r.check.clone())
    }

    /// Stops add-on `id` (dropping its host ends the helper) and forgets it; the next `start` begins again.
    pub fn stop(&mut self, id: &str) {
        self.drop_wish(id);
        if let Some(r) = self.hosts.remove(id) {
            release(r.host);
        }
    }

    /// The person stops add-on `id` (the Stop button): like [`AddonsApp::stop`], and nothing starts it on its own again until [`AddonsApp::allow_start`] (EXT-283).
    pub fn stop_by_person(&mut self, id: &str) {
        self.stopped_by_person.insert(id.to_string());
        self.stop(id);
    }

    /// The person starts add-on `id` again (the Start button, or switching it on): what [`AddonsApp::stop_by_person`] marked is lifted (EXT-283).
    pub fn allow_start(&mut self, id: &str) {
        self.stopped_by_person.remove(id);
        self.halted.remove(id);
        self.told.remove(id);
    }

    /// Whether add-on `id` is held: the person stopped it (EXT-283) or its folder did (EXT-493), and nothing started it since.
    pub fn is_stopped_by_person(&self, id: &str) -> bool {
        self.stopped_by_person.contains(id) || self.halted.contains_key(id)
    }

    /// Why add-on `id` is held, in words for the person.
    pub(super) fn why_stopped(&self, id: &str) -> String {
        self.halted.get(id).cloned().unwrap_or_else(|| format!("{} was stopped in Settings → Add-ons", page::name_of(id)))
    }

    /// What a chat that wants add-on `id` is told while it is held: the watcher's reason (EXT-493), or where to start it (EXT-283).
    pub(super) fn why_held(&self, id: &str) -> String {
        self.halted.get(id).cloned().unwrap_or_else(|| format!("{}: start it there", self.why_stopped(id)))
    }

    /// Looks at the folder of add-on `id` and watches it from now on, when its manifest has `[storage]` (EXT-493). An
    /// error is why it must not be started; it is then held.
    fn watch_folder(&mut self, id: &str, name: &str, waker: &Waker) -> Result<Option<Guard>, String> {
        let Some(storage) = self.env.installer.manifest(id).and_then(|m| m.storage) else { return Ok(None) };
        let dir = super::launch::work_dir(&self.env.data_root, id);
        // the launcher makes it too; it has to be there to be watched from the first file on
        if let Err(e) = std::fs::create_dir_all(&dir) {
            tracing::warn!(extension = id, "its folder could not be made: {e}");
        }
        Guard::start(dir, name, storage, waker.clone()).map(Some).inspect_err(|why| {
            self.halted.insert(id.to_string(), why.clone());
        })
    }

    /// What the watchers found: the person is told, and an add-on that must not go on is stopped in order (EXT-491).
    fn heed_watchers(&mut self, notices: &mut Vec<String>) {
        let found: Vec<(String, Verdict)> = self.hosts.iter().flat_map(|(id, r)| r.guard.iter().flat_map(Guard::take).map(move |v| (id.clone(), v))).collect();
        for (id, verdict) in found {
            match verdict {
                Verdict::Tell(words) => notices.push(words),
                Verdict::Stop(why) => {
                    self.halted.insert(id.clone(), why.clone());
                    self.stop(&id);
                    notices.push(why);
                }
            }
        }
    }

    /// The person retries an add-on that was switched off after crashes.
    pub fn retry(&self, id: &str) {
        if let Some(r) = self.hosts.get(id) {
            r.host.retry();
        }
    }

    /// Every frame, on the UI thread, without waiting (EXT-091): wires the add-ons that are installed and switched on (their
    /// index is loaded and searched, even before the helper starts) and takes back what the others registered; what each
    /// running add-on reported goes to the index, the busy list and the data usage, and the notifications it asked for are
    /// returned for the bus of the window.
    pub fn pump(&mut self, enabled: &[String]) -> Vec<Post> {
        let gone: Vec<String> = self.wired.keys().filter(|id| !enabled.contains(id) || !self.is_installed(id)).cloned().collect();
        for id in gone {
            if let Some(w) = self.wired.remove(&id) {
                w.detach();
            }
        }
        for id in enabled {
            if self.wired.contains_key(id) || !self.is_installed(id) {
                continue;
            }
            let manifest = self.env.installer.manifest(id);
            let prefix = manifest.as_ref().and_then(|m| m.search_prefix.as_deref()).and_then(|p| p.chars().next());
            super::launch::retire_old_places(&self.env.data_root, id);
            let index_path = super::launch::host_dir(&self.env.data_root, id).join("index.json");
            self.wired.insert(id.clone(), Wired::attach(id, index_path, prefix, self.busy.clone(), manifest.as_ref()));
        }
        let now = Instant::now();
        let mut posts = Vec::new();
        for (id, w) in &mut self.wired {
            posts.extend(w.process(self.hosts.get(id).map(|r| &r.host), now, self.env.index_save_every));
        }
        posts
    }

    /// The add-ons that are wired now (installed and switched on, whether or not their helper runs).
    pub fn wired_ids(&self) -> Vec<String> {
        self.wired.keys().cloned().collect()
    }

    /// The index of a wired add-on, which the views draw from (EXT-017); none for an add-on that is not wired.
    pub fn index(&self, id: &str) -> Option<&'static IndexHandle> {
        self.wired.get(id).map(Wired::index)
    }

    /// The actions the manifest of a wired add-on declares (EXT-013).
    pub fn actions_of(&self, id: &str) -> &[shale_source_protocol::Action] {
        self.wired.get(id).map_or(&[], Wired::actions)
    }

    /// The note families of a wired add-on whose manifest has a `note_layout`, and the names of its item families (EXT-119).
    pub fn note_families(&self, id: &str) -> Option<(&crate::addons::layout_note::Families, &[String])> {
        self.wired.get(id).and_then(Wired::notes)
    }

    /// Does the add-on offer a compose form (capability `compose` and an action `compose`, EXT-013).
    pub fn composes(&self, id: &str) -> bool {
        self.wired.get(id).is_some_and(Wired::composes)
    }

    /// The keys of the views an add-on has registered, and its panel (EXT-090).
    pub fn drawn(&self, id: &str) -> (Vec<crate::registry::Key>, Option<crate::registry::Key>) {
        self.wired.get(id).map_or((Vec::new(), None), |w| (w.registered().views().to_vec(), w.registered().panel().cloned()))
    }

    /// A handle that sends requests to a started add-on from another thread.
    pub fn requester(&self, id: &str) -> Option<Requester> {
        self.hosts.get(id).map(|r| r.host.requester())
    }

    /// Sends a request to a started add-on; the answer is in the [`Pending`] (the UI polls it without waiting).
    pub fn request(&self, id: &str, method: &str, params: Value) -> Option<Pending> {
        self.hosts.get(id).map(|r| r.host.request(method, params))
    }

    /// Did the add-on agree to have its secrets kept by Shale (`credential-stored`, EXT-094)? Only a running add-on has agreed.
    pub fn keeps_secrets(&self, id: &str) -> bool {
        self.hosts.get(id).and_then(|r| r.host.negotiated()).is_some_and(|n| n.has(feature::CREDENTIAL_STORED))
    }

    /// Did the running add-on `id` agree with this host on `feature` (both listed it)? Only a started add-on that has answered its `hello` has.
    #[cfg(test)]
    pub fn agreed(&self, id: &str, feature: &str) -> bool {
        self.hosts.get(id).and_then(|r| r.host.negotiated()).is_some_and(|n| n.has(feature))
    }

    /// Did the add-on agree to be handed its own session (`session-secret`, EXT-168, EXT-171)? Only a running chat add-on that is listed for it has: it is what lets a
    /// sign-in step hand it the code of a redirect, once.
    pub fn hands_session(&self, id: &str) -> bool {
        self.hosts.get(id).and_then(|r| r.host.negotiated()).is_some_and(|n| n.has(feature::SESSION_SECRET))
    }

    /// The data usage is opened: the running add-ons are asked for their caches again.
    pub fn refresh_usage(&mut self) {
        for w in self.wired.values_mut() {
            w.refresh_usage();
        }
    }

    /// Every frame, on the UI thread, without waiting: stops what is no longer switched on (`enabled`), and returns the
    /// words for each add-on that has just fallen into a crash loop, once per crash loop (EXT-002).
    pub fn tick(&mut self, enabled: &[String]) -> Vec<String> {
        if self.cached.follow_texts(enabled) {
            self.settings = settings::Settings::load(self.env.installer.as_ref());
        }
        self.refresh_runs(enabled);
        let off: Vec<String> = self.hosts.keys().chain(self.preparing.keys()).filter(|id| !enabled.contains(id)).cloned().collect();
        for id in off {
            self.stop(&id);
        }
        // a host that a chat add-on asked for at run time is a new grant, which its broker has only when the helper starts: the helper that runs is stopped at a
        // safe point (no long task of its own and no flow of the host open, such as a sign-in) and starts again with the whole list (EXT-172, EXT-173)
        let stale: Vec<String> = self.hosts.iter().filter(|(id, r)| r.host.status() == Status::Running && super::chat::hosts::restart_due(id) && self.wired.get(*id).is_none_or(Wired::idle)).map(|(id, _)| id.clone()).collect();
        for id in stale {
            self.stop(&id);
        }
        let mut notices = self.removal_notices();
        notices.extend(self.finish_preparing(enabled));
        self.heed_watchers(&mut notices);
        for (id, running) in &mut self.hosts {
            // the answer of a check, if it is there (a wait of no time: the UI thread never waits)
            if let Some(answer) = running.ping.as_ref().and_then(|p| p.wait(Duration::ZERO)) {
                running.ping = None;
                running.check = Some(match answer {
                    Ok(_) => Check::Answered,
                    Err(e) => Check::Failed(e.message),
                });
            }
            let status = running.host.status();
            if status == Status::CrashLoop {
                if !running.announced {
                    running.announced = true;
                    notices.extend(banner(&page::name_of(id), &status).map(|b| b.text));
                }
            } else {
                running.announced = false;
            }
        }
        notices
    }
}
