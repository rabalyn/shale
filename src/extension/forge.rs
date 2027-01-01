//! The seam between the window's forge views and the forge add-on (FRG-130, EXT-300 to EXT-304, ADR-0081; the Matrix pattern of ADR-0072): [`ProtocolForgeSource`]
//! is the [`ForgeSource`] of the window, which turns its [`ForgeCommand`]s into the requests of the protocol feature `forge` (`forge/repos`, `forge/list`,
//! `forge/item`, `forge/comments`, `forge/runs`, `forge/run`, `forge/statuses`, `forge/view`) and maps the answers onto the plain types of `src/forge/`. **Neither ever waits**: a command
//! becomes a request whose answer is looked at, with no wait, at the next `poll`; a helper that is not running yet is started by the link and the request waits
//! in its queue; one that stopped makes the requests in flight failures with words. The notification `forge/changed` waits in [`push_changed`] until the next
//! `poll`, which hands it to the views as [`ForgeUpdate::Changed`] (they ask again for what they show, EXT-304).
//!
//! The host offers the feature to the add-on `forge` ([`features`]); the helper itself is `crates/shale-addon-forge`.

use super::chat::link::{link_for, AddonLink};
use super::chat::ChatLink;
use super::host::{Pending, Status};
use super::services::clicks::{Clicks, Ticket};
use crate::forge::{self, ActOutcome, Ci, Comment, Detail, Done, Failed, ForgeCommand, ForgeSource, ForgeUpdate, Item, ItemKey, ItemKind, ItemState, Label, LabelJoin, ListKey, Lookup, Reaction, Repo, StateFilter, Waker, ADDON, PER_PAGE};
use crate::i18n::{tr, tr_args};
use serde::de::DeserializeOwned;
use serde_json::Value;
use shale_source_protocol::framing::{RpcError, MESSAGE_TOO_LONG};
use shale_source_protocol::validate::Validate;
use shale_source_protocol::{
    feature, ForgeActAnswer, ForgeActLookupAnswer, ForgeActLookupParams, ForgeActParams, ForgeActResult, ForgeAction, ForgeChanged, ForgeCiState, ForgeCommentsAnswer, ForgeCommentsParams, ForgeItem, ForgeItemAnswer, ForgeItemKind,
    ForgeItemParams, ForgeItemState, ForgeJobLogAnswer, ForgeJobLogParams, ForgeLabelJoin, ForgeListAnswer, ForgeListFilter, ForgeListParams, ForgeOpenState, ForgeReaction, ForgeReposAnswer, ForgeReposParams, ForgeRun, ForgeRunAnswer,
    ForgeRunParams, ForgeRunsAnswer, ForgeRunsParams, ForgeStateFilter, ForgeStatusesAnswer, ForgeStatusesParams, ForgeTarget, ForgeViewParams, FORGE_ACT, FORGE_ACT_LOOKUP, FORGE_COMMENTS, FORGE_ITEM, FORGE_JOB_LOG, FORGE_LIST,
    FORGE_REPOS, FORGE_RUN, FORGE_RUNS, FORGE_STATUSES, FORGE_VIEW,
};
use shale_source_protocol::{methods, AccountRecord, InvokeParams, ANSWER_TOO_BIG};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

/// The most `forge/changed` notifications that wait for the window; more are dropped (the views ask again anyway).
const MAX_CHANGED: usize = 1000;

/// What the source needs of its add-on: requests, how it is doing, and the accounts the window made. The real one is the add-on's link (the one of the Matrix
/// add-on, over the same host machinery); a test has its own.
pub trait ForgeLink: Send + Sync {
    /// Sends a request; the add-on is started first when it is not running. The answer is in the [`Pending`].
    fn request(&self, method: &str, params: Value) -> Pending;
    fn status(&self) -> Status;
    /// How many times the add-on was started: a new number means it knows nothing of the accounts any more.
    fn generation(&self) -> u64;
    /// An account the window made: the host takes the add-on's messages about it (EXT-005), and the add-on is started while there is one.
    fn allow_account(&self, id: &str);
}

impl ForgeLink for AddonLink {
    fn request(&self, method: &str, params: Value) -> Pending {
        ChatLink::request(self, method, params)
    }

    fn status(&self) -> Status {
        ChatLink::status(self)
    }

    fn generation(&self) -> u64 {
        ChatLink::generation(self)
    }

    fn allow_account(&self, id: &str) {
        ChatLink::allow_account(self, id)
    }
}

/// The records (EXT-104: the settings, never a secret) of the forge accounts, by account id: the window sets them every frame from the settings
/// ([`set_records`]) and the source tells the helper when they differ from what it told (FRG-114).
pub type Records = Arc<Mutex<BTreeMap<String, AccountRecord>>>;

fn records_cell() -> &'static Records {
    static RECORDS: OnceLock<Records> = OnceLock::new();
    RECORDS.get_or_init(Default::default)
}

/// Sets the records of the accounts the settings have now.
pub fn set_records(records: BTreeMap<String, AccountRecord>) {
    *lock(records_cell()) = records;
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The features the host offers add-on `id`: the forge add-on gets `forge` (counted when it lists it too and both speak protocol 1.3, EXT-300) and `http-tail`, the end
/// of a big answer without a spool (EXT-418); no other add-on is offered it.
pub fn features(id: &str) -> Vec<&'static str> {
    if id == ADDON {
        vec![feature::FORGE, feature::HTTP_TAIL]
    } else {
        Vec::new()
    }
}

fn clicks_cell() -> &'static Arc<Clicks> {
    static CLICKS: OnceLock<Arc<Clicks>> = OnceLock::new();
    CLICKS.get_or_init(Default::default)
}

/// The clicks of Follow that are on their way, for the services of add-on `id`: only the forge add-on's notes come from a click (FRG-203, EXT-324).
pub fn clicks_for(id: &str) -> Option<Arc<Clicks>> {
    (id == ADDON).then(|| Arc::clone(clicks_cell()))
}

/// Where the `forge/changed` notifications wait for the source of the window.
pub type Inbox = Arc<Mutex<Vec<ForgeChanged>>>;

fn changed_inbox() -> &'static Inbox {
    static INBOX: OnceLock<Inbox> = OnceLock::new();
    INBOX.get_or_init(Default::default)
}

/// A `forge/changed` notification of the add-on that passed the checks: it waits for the source of the window (EXT-304). `wired` fills it from what the host drained.
pub fn push_changed(c: ForgeChanged) {
    put(changed_inbox(), c);
}

fn put(inbox: &Inbox, c: ForgeChanged) {
    let mut inbox = lock(inbox);
    if inbox.len() < MAX_CHANGED {
        inbox.push(c);
    }
}

/// The source of the window for the forge add-on. The helper is started by the window when an account or a request needs it and the add-on is installed and on.
pub fn start(wake: Waker) -> Box<dyn ForgeSource> {
    let link = link_for(ADDON);
    link.set_waker(wake);
    Box::new(ProtocolForgeSource::new(link, Arc::clone(changed_inbox()), Arc::clone(records_cell())).with_clicks(Arc::clone(clicks_cell())))
}

/// The accounts the window shows are told to the link: the add-on is started for them and the host takes its messages about them.
pub fn allow_accounts(ids: &[String]) {
    let link = link_for(ADDON);
    for id in ids {
        ForgeLink::allow_account(&*link, id);
    }
}

/// What a request in flight is for.
enum What {
    Branches(String, String, u32),
    Repos(String, u32),
    Favourites(String, Vec<String>),
    List(ListKey),
    Item(ItemKey),
    /// A page of the comments of an item.
    Comments(ItemKey, u32),
    /// A further page of the jobs of a run (FRG-237).
    Jobs(ItemKey, u32),
    /// A further page of the checks of a commit (FRG-237).
    MoreChecks {
        account: String,
        repo: String,
        sha: String,
        page: u32,
    },
    Runs {
        account: String,
        repo: String,
    },
    /// The checks of a commit (FRG-236).
    Checks {
        account: String,
        repo: String,
        sha: String,
    },
    /// The end of the log of one job (FRG-234): asked for by a click. Nothing of the answer is kept here after it was handed to the window.
    JobLog {
        key: ItemKey,
        job: String,
    },
    /// A write (FRG-183): press number `send`. `generation` is the start of the helper it was sent to when that was running, none when the request waited for the helper to start.
    Act {
        send: u64,
        generation: Option<u64>,
    },
    /// The look for a write that was not answered.
    Lookup {
        send: u64,
    },
    /// The note of an item (FRG-203): a click, or an update of a note that is there.
    Follow {
        key: ItemKey,
        update: bool,
        /// The click and its vault, while the request is on its way (EXT-324); none for an update.
        ticket: Option<Ticket>,
    },
    /// The keys on screen: the answer is of no use.
    Quiet,
}

impl What {
    /// What a read asks for, as a text: two requests for the same thing have the same one. None for what has no order to keep (a write, a quiet request).
    fn ident(&self) -> Option<String> {
        match self {
            What::Branches(a, r, page) => Some(format!("branches|{a}|{r}|{page}")),
            What::Repos(a, page) => Some(format!("repos|{a}|{page}")),
            What::Favourites(a, names) => Some(format!("favourites|{a}|{}", names.join(","))),
            What::List(k) => Some(format!("list|{k:?}")),
            What::Item(k) => Some(format!("item|{k:?}")),
            What::Comments(k, page) => Some(format!("comments|{k:?}|{page}")),
            What::Jobs(k, page) => Some(format!("jobs|{k:?}|{page}")),
            What::MoreChecks { account, repo, sha, page } => Some(format!("more_checks|{account}|{repo}|{sha}|{page}")),
            What::Runs { account, repo } => Some(format!("runs|{account}|{repo}")),
            What::Checks { account, repo, sha } => Some(format!("checks|{account}|{repo}|{sha}")),
            What::JobLog { key, job } => Some(format!("job_log|{key:?}|{job}")),
            What::Act { .. } | What::Lookup { .. } | What::Follow { .. } | What::Quiet => None,
        }
    }
}

/// The most things the source remembers the order of; more and it forgets (a view asks again for what it shows).
const MAX_ORDER: usize = 4000;

struct Flight {
    pending: Pending,
    what: What,
    /// The number of the request: a later one has a higher number.
    seq: u64,
}

/// The source of the forge accounts, over a [`ForgeLink`].
pub struct ProtocolForgeSource {
    link: Arc<dyn ForgeLink>,
    flights: Vec<Flight>,
    out: Vec<ForgeUpdate>,
    /// Whether the last status the views were told was "running".
    told: Option<bool>,
    inbox: Inbox,
    records: Records,
    /// The records the helper was told, by account, and the start of the helper they were told to.
    sent_records: HashMap<String, AccountRecord>,
    generation: u64,
    /// The number of the last request made, the newest request made and the newest answer used, for each thing a read asks for: the flights end in any order, and an answer
    /// that is older than one already used, or than the newest request, is dropped (so an older list cannot cover a newer one, and a new comment does not vanish from view).
    seq: u64,
    newest: HashMap<String, u64>,
    used: HashMap<String, u64>,
    /// The clicks of Follow on their way, which the services of the add-on look at when a note is proposed (EXT-324).
    clicks: Arc<Clicks>,
}

fn kind_out(kind: ItemKind) -> ForgeItemKind {
    match kind {
        ItemKind::Issue => ForgeItemKind::Issue,
        ItemKind::Pull => ForgeItemKind::Pull,
        ItemKind::Commit => ForgeItemKind::Commit,
        ItemKind::Run => ForgeItemKind::Run,
    }
}

fn filter_out(f: &forge::Filter) -> ForgeListFilter {
    ForgeListFilter {
        state: match f.state {
            StateFilter::Open => ForgeStateFilter::Open,
            StateFilter::Closed => ForgeStateFilter::Closed,
            StateFilter::All => ForgeStateFilter::All,
        },
        branch: f.branch.clone(),
        mine: f.mine,
        assigned: f.assigned,
        review_requested: f.review,
        labels: f.labels.clone(),
        label_join: match f.label_join {
            LabelJoin::Or => ForgeLabelJoin::Or,
            LabelJoin::And => ForgeLabelJoin::And,
        },
        query: f.query.clone(),
    }
}

fn ci_in(ci: ForgeCiState) -> Ci {
    match ci {
        ForgeCiState::Success => Ci::Passed,
        ForgeCiState::Failure => Ci::Failed,
        ForgeCiState::Pending => Ci::Pending,
        ForgeCiState::Running => Ci::Running,
        ForgeCiState::Cancelled => Ci::Cancelled,
        ForgeCiState::Skipped => Ci::Skipped,
        ForgeCiState::None => Ci::None,
        ForgeCiState::Unknown => Ci::Unknown,
    }
}

fn colour_in(hex: &str) -> Option<[u8; 3]> {
    let byte = |i: usize| hex.get(i..i + 2).and_then(|h| u8::from_str_radix(h, 16).ok());
    (hex.len() == 6).then(|| Some([byte(0)?, byte(2)?, byte(4)?])).flatten()
}

pub(super) fn item_in(i: &ForgeItem) -> Item {
    let state = match i.state {
        ForgeItemState::Open if i.draft => ItemState::Draft,
        ForgeItemState::Open => ItemState::Open,
        ForgeItemState::Closed => ItemState::Closed,
        ForgeItemState::Merged => ItemState::Merged,
        ForgeItemState::Draft => ItemState::Draft,
        ForgeItemState::Unknown => ItemState::Unknown,
    };
    Item {
        id: i.id.clone(),
        title: i.title.clone(),
        state,
        labels: i.labels.iter().map(|l| Label { name: l.name.clone(), colour: colour_in(&l.colour) }).collect(),
        author: i.author.as_ref().map(|u| u.login.clone()).unwrap_or_default(),
        assignees: i.assignees.iter().map(|u| u.login.clone()).collect(),
        updated: forge::parse_time(&i.updated).unwrap_or(0),
        comments: i.comment_count,
        ci: ci_in(i.ci),
        url: i.url.clone(),
        head: i.head.clone().unwrap_or_default(),
        sha: i.head_sha.clone().unwrap_or_default(),
        duration_s: None,
    }
}

/// A run as a row of a list: its name, the branch it ran on, what started it (in the column of the author), its state and when it started.
fn run_item(r: &ForgeRun) -> Item {
    Item {
        id: r.id.clone(),
        title: r.name.clone(),
        state: ItemState::Unknown,
        labels: Vec::new(),
        author: r.event.clone(),
        assignees: Vec::new(),
        updated: forge::parse_time(&r.started).unwrap_or(0),
        comments: 0,
        ci: ci_in(r.status),
        url: r.url.clone(),
        head: r.branch.clone(),
        sha: r.sha.clone(),
        duration_s: r.duration_s,
    }
}

/// The detail of a run: the run as a row, its start, and its jobs as the checks (FRG-231). The jobs' names are one-line text the window cleans again when it takes them in.
fn check_in(s: &shale_source_protocol::ForgeCommitStatus) -> forge::Check {
    forge::Check { name: s.context.clone(), ci: ci_in(s.ci), url: s.url.clone(), job: String::new() }
}

fn run_detail_in(r: &ForgeRun) -> Detail {
    let checks = r.jobs.iter().map(|j| forge::Check { name: j.name.clone(), ci: ci_in(j.ci), url: j.url.clone(), job: j.id.clone() }).collect();
    Detail { item: run_item(r), body: String::new(), body_truncated: false, created: forge::parse_time(&r.started).unwrap_or(0), milestone: String::new(), message: String::new(), files: None, checks, reactions: Vec::new() }
}

fn comment_in(c: &shale_source_protocol::ForgeComment) -> Comment {
    Comment {
        id: c.id.clone(),
        author: c.author.as_ref().map(|u| u.login.clone()).unwrap_or_default(),
        body: c.body_markdown.clone(),
        body_truncated: c.body_truncated,
        created: forge::parse_time(&c.created).unwrap_or(0),
        reactions: reactions_in(&c.reactions),
    }
}

fn reactions_in(list: &[ForgeReaction]) -> Vec<Reaction> {
    list.iter().map(|r| Reaction { content: r.content.clone(), count: r.count, mine: r.mine }).collect()
}

/// The write the window made, as the protocol's action.
fn action_out(act: &forge::Act) -> ForgeAction {
    use forge::Act;
    match act {
        Act::Comment { repo, kind, number, body } => ForgeAction::Comment { repo: repo.clone(), kind: kind_out(*kind), number: *number, body: body.clone() },
        Act::React { repo, kind, number, comment, content, remove } => {
            let (kind, number) = (kind_out(*kind), *number);
            let target = match comment {
                Some(id) => ForgeTarget::Comment { kind, number, id: id.clone() },
                None => ForgeTarget::Item { kind, number },
            };
            ForgeAction::React { repo: repo.clone(), target, content: content.clone(), remove: *remove }
        }
        Act::CreateIssue { repo, title, body, labels } => ForgeAction::CreateIssue { repo: repo.clone(), title: title.clone(), body: body.clone(), labels: labels.clone() },
        Act::CreatePull { repo, head, base, title, body, draft } => ForgeAction::CreatePull { repo: repo.clone(), head: head.clone(), base: base.clone(), title: title.clone(), body: body.clone(), draft: *draft },
        Act::SetState { repo, kind, number, open } => ForgeAction::SetState { repo: repo.clone(), kind: kind_out(*kind), number: *number, state: if *open { ForgeOpenState::Open } else { ForgeOpenState::Closed } },
        Act::SetLabels { repo, kind, number, labels } => ForgeAction::SetLabels { repo: repo.clone(), kind: kind_out(*kind), number: *number, labels: labels.clone() },
    }
}

/// What a write that was done gave back, as plain types; none for a result that is not one (a refusal, a result this side does not know).
fn done_in(result: ForgeActResult) -> Option<Done> {
    match result {
        ForgeActResult::Item { item } => Some(Done::Item(item_in(&item))),
        ForgeActResult::Comment { comment } => Some(Done::Comment(comment_in(&comment))),
        ForgeActResult::Reactions { reactions } => Some(Done::Reactions(reactions_in(&reactions))),
        ForgeActResult::Refused { .. } | ForgeActResult::Unsure { .. } | ForgeActResult::Unknown => None,
    }
}

/// The outcome of the helper's answer to a write (FRG-183): only a typed `Refused` is a refusal, and not after the helper was started again; a result this side does not
/// know is not known.
fn outcome_in(result: ForgeActResult, restarted: bool) -> ActOutcome {
    match result {
        ForgeActResult::Refused { message } if !restarted => ActOutcome::Refused(message),
        ForgeActResult::Refused { message } | ForgeActResult::Unsure { message } => ActOutcome::Unsure(message),
        ForgeActResult::Unknown => ActOutcome::Unsure(unreadable()),
        done => done_in(done).map_or_else(|| ActOutcome::Unsure(unreadable()), ActOutcome::Done),
    }
}

fn repo_in(r: &shale_source_protocol::ForgeRepo) -> Repo {
    Repo { full_name: r.full_name.clone(), description: r.description.clone(), open_issues: r.open_issues, open_pulls: r.open_pulls }
}

fn detail_in(a: &ForgeItemAnswer) -> Detail {
    let d = &a.detail;
    Detail {
        item: item_in(&d.item),
        body: d.body_markdown.clone(),
        body_truncated: d.body_truncated,
        created: forge::parse_time(&d.created).unwrap_or(0),
        milestone: d.milestone.clone().unwrap_or_default(),
        message: d.commit.as_ref().map(|c| c.message.clone()).unwrap_or_default(),
        files: d.commit.as_ref().and_then(|c| c.files_changed),
        checks: Vec::new(),
        reactions: reactions_in(&d.reactions),
    }
}

/// The answer as `T` that passed its checks; none when it is not one (what the add-on sent is not echoed).
pub(super) fn answer_of<T: DeserializeOwned + Validate>(value: Value) -> Option<T> {
    let parsed: T = serde_json::from_value(value).ok()?;
    parsed.validate().ok()?;
    Some(parsed)
}

fn unreadable() -> String {
    "The forge add-on sent an answer that Shale cannot read.".into()
}

impl ProtocolForgeSource {
    pub fn new(link: Arc<dyn ForgeLink>, inbox: Inbox, records: Records) -> ProtocolForgeSource {
        ProtocolForgeSource { link, flights: Vec::new(), out: Vec::new(), told: None, inbox, records, sent_records: HashMap::new(), generation: 0, seq: 0, newest: HashMap::new(), used: HashMap::new(), clicks: Arc::default() }
    }

    /// The source with the clicks that the services of the add-on look at.
    pub fn with_clicks(mut self, clicks: Arc<Clicks>) -> ProtocolForgeSource {
        self.clicks = clicks;
        self
    }

    /// Tells the helper the settings of `account` when it does not have these (the first time, after a change, after it started again): an `invoke` with the action
    /// `account` and the record, which goes out before the request that needs it (FRG-114).
    fn tell(&mut self, account: &str) {
        let Some(record) = lock(&self.records).get(account).cloned() else { return };
        if self.sent_records.get(account) == Some(&record) {
            return;
        }
        let p = InvokeParams { account: account.to_string(), action: "account".into(), items: Vec::new(), params: Value::Null, record: Some(record.clone()) };
        self.sent_records.insert(account.to_string(), record);
        self.send(methods::INVOKE, &p, What::Quiet);
    }

    /// The helper is told every account's settings when it started (a new start is a new generation) and whenever they changed, and that an account is gone.
    fn sync_records(&mut self) {
        let generation = self.link.generation();
        if generation != self.generation {
            self.generation = generation;
            self.sent_records.clear();
        }
        let ids: Vec<String> = lock(&self.records).keys().cloned().collect();
        for id in &ids {
            self.tell(id);
        }
        let gone: Vec<String> = self.sent_records.keys().filter(|k| !ids.contains(k)).cloned().collect();
        for id in gone {
            self.sent_records.remove(&id);
            let p = InvokeParams { account: id, action: methods::ACCOUNT_REMOVED.into(), items: Vec::new(), params: Value::Null, record: None };
            self.send(methods::INVOKE, &p, What::Quiet);
        }
    }

    fn send<P: serde::Serialize>(&mut self, method: &str, params: &P, what: What) {
        match serde_json::to_value(params) {
            Ok(v) => {
                let pending = self.link.request(method, v);
                self.seq += 1;
                if let Some(id) = what.ident() {
                    if self.newest.len() >= MAX_ORDER {
                        self.newest.clear();
                        self.used.clear();
                    }
                    self.newest.insert(id, self.seq);
                }
                self.flights.push(Flight { pending, what, seq: self.seq });
            }
            Err(_) => self.fail(what, "The request could not be made.".into(), false),
        }
    }

    /// `too_big`: the forge did answer, with more than the add-on takes (FRG-280); only a read is said so.
    fn fail(&mut self, what: What, why: String, too_big: bool) {
        let failed = match what {
            What::Branches(account, repo, page) => Failed::Branches { account, repo, page },
            What::Repos(account, page) => Failed::Repos { account, page },
            What::Favourites(account, names) => Failed::Favourites { account, names },
            What::List(k) => Failed::List(k),
            What::Item(k) => Failed::Item(k),
            What::Comments(k, _) => Failed::Comments(k),
            What::Jobs(k, _) => Failed::Jobs(k),
            What::MoreChecks { account, repo, sha, .. } => Failed::MoreChecks { account, repo, sha },
            What::Runs { account, repo } => Failed::Runs { account, repo },
            What::Checks { account, repo, sha } => Failed::Checks { account, repo, sha },
            What::JobLog { key, job } => Failed::JobLog { key, job },
            // a write that cannot be made is not known to be unsent (FRG-183): it is never "refused" here
            What::Act { send, .. } => {
                self.out.push(ForgeUpdate::Acted { send, outcome: ActOutcome::Unsure(why) });
                return;
            }
            What::Lookup { send } => {
                self.out.push(ForgeUpdate::Looked { send, found: Lookup::Failed(why) });
                return;
            }
            // nothing was written to the forge, and a note is made only by the host's merge after the helper's proposal: the words say it did not work
            What::Follow { key, update, .. } => {
                self.out.push(ForgeUpdate::Followed { key, update, result: Err(why) });
                return;
            }
            What::Quiet => return,
        };
        self.out.push(if too_big { ForgeUpdate::TooBig(failed) } else { ForgeUpdate::Failed { what: failed, why } });
    }

    /// Does what the window asked: one request, or an answer from what the source holds.
    fn handle(&mut self, cmd: ForgeCommand) {
        let account = match &cmd {
            ForgeCommand::Branches { account, .. }
            | ForgeCommand::Repos { account, .. }
            | ForgeCommand::Favourites { account, .. }
            | ForgeCommand::Runs { account, .. }
            | ForgeCommand::Checks { account, .. }
            | ForgeCommand::MoreChecks { account, .. } => Some(account.clone()),
            ForgeCommand::List(k) => Some(k.r.account.clone()),
            ForgeCommand::Item(k) | ForgeCommand::Comments { key: k, .. } | ForgeCommand::Jobs { key: k, .. } | ForgeCommand::JobLog { key: k, .. } => Some(k.r.account.clone()),
            ForgeCommand::Act { account, .. } | ForgeCommand::ActLookup { account, .. } => Some(account.clone()),
            ForgeCommand::Follow { key, .. } => Some(key.r.account.clone()),
            ForgeCommand::View { .. } => None,
        };
        if let Some(a) = account {
            self.tell(&a);
        }
        match cmd {
            ForgeCommand::Branches { account, repo, page } => {
                self.send(shale_source_protocol::FORGE_BRANCHES, &shale_source_protocol::ForgeBranchesParams { account: account.clone(), repo: repo.clone(), page }, What::Branches(account, repo, page))
            }
            ForgeCommand::Repos { account, page } => self.send(FORGE_REPOS, &ForgeReposParams { account: account.clone(), page, names: Vec::new() }, What::Repos(account, page)),
            ForgeCommand::Favourites { account, names } => self.send(FORGE_REPOS, &ForgeReposParams { account: account.clone(), page: 1, names: names.clone() }, What::Favourites(account, names)),
            ForgeCommand::List(key) if key.r.kind == ItemKind::Run => {
                // (the filter box of a list of runs names a branch: Enter asks for the runs of it, FRG-231)
                let branch = Some(key.filter.query.trim().to_string()).filter(|b| !b.is_empty());
                let p = ForgeRunsParams { account: key.r.account.clone(), repo: key.r.repo.clone(), branch, page: key.page };
                self.send(FORGE_RUNS, &p, What::List(key));
            }
            ForgeCommand::List(key) => {
                let p = ForgeListParams { account: key.r.account.clone(), repo: key.r.repo.clone(), kind: kind_out(key.r.kind), filter: filter_out(&key.filter), page: key.page, per_page: PER_PAGE };
                self.send(FORGE_LIST, &p, What::List(key));
            }
            ForgeCommand::Item(key) if key.r.kind == ItemKind::Run => {
                let p = ForgeRunParams { account: key.r.account.clone(), repo: key.r.repo.clone(), id: key.id.clone(), page: 0 };
                self.send(FORGE_RUN, &p, What::Item(key));
            }
            ForgeCommand::Item(key) => {
                let p = ForgeItemParams { account: key.r.account.clone(), repo: key.r.repo.clone(), kind: kind_out(key.r.kind), id: key.id.clone() };
                self.send(FORGE_ITEM, &p, What::Item(key));
            }
            ForgeCommand::Comments { key, page } => {
                let p = ForgeCommentsParams { account: key.r.account.clone(), repo: key.r.repo.clone(), kind: kind_out(key.r.kind), id: key.id.clone(), page };
                self.send(FORGE_COMMENTS, &p, What::Comments(key, page));
            }
            ForgeCommand::Jobs { key, page } => {
                let p = ForgeRunParams { account: key.r.account.clone(), repo: key.r.repo.clone(), id: key.id.clone(), page };
                self.send(FORGE_RUN, &p, What::Jobs(key, page));
            }
            ForgeCommand::MoreChecks { account, repo, sha, page } => {
                let p = ForgeStatusesParams { account: account.clone(), repo: repo.clone(), sha: sha.clone(), page };
                self.send(FORGE_STATUSES, &p, What::MoreChecks { account, repo, sha, page });
            }
            ForgeCommand::Runs { account, repo } => {
                let p = ForgeRunsParams { account: account.clone(), repo: repo.clone(), branch: None, page: 1 };
                self.send(FORGE_RUNS, &p, What::Runs { account, repo });
            }
            ForgeCommand::Checks { account, repo, sha } => {
                let p = ForgeStatusesParams { account: account.clone(), repo: repo.clone(), sha: sha.clone(), page: 0 };
                self.send(FORGE_STATUSES, &p, What::Checks { account, repo, sha });
            }
            ForgeCommand::JobLog { key, job } => {
                let p = ForgeJobLogParams { account: key.r.account.clone(), repo: key.r.repo.clone(), job: job.clone() };
                match p.validate() {
                    Ok(()) => self.send(FORGE_JOB_LOG, &p, What::JobLog { key, job }),
                    Err(_) => self.fail(What::JobLog { key, job }, "The request could not be made.".into(), false),
                }
            }
            ForgeCommand::View { visible } => self.send(FORGE_VIEW, &ForgeViewParams { visible }, What::Quiet),
            ForgeCommand::Act { send, account, act } => self.act(send, account, &act),
            ForgeCommand::ActLookup { send, account, act, since } => self.lookup(send, account, &act, since),
            ForgeCommand::Follow { key, update, vault } => self.follow(key, update, vault.as_deref()),
        }
    }

    /// The note of an item: the helper's `invoke` action `follow` reads the item and proposes the note (FRG-203); the host's layout merge writes it. The params name the
    /// item and say whether this is an update, which never makes a note. A click is remembered with its `vault` before the request leaves, until it ends: the note is taken only there
    /// (EXT-324).
    fn follow(&mut self, key: ItemKey, update: bool, vault: Option<&Path>) {
        let ticket = vault.filter(|_| !update).map(|root| self.clicks.begin(&key.r.account, &key.r.repo, &key.id, root));
        let params = InvokeParams { account: key.r.account.clone(), action: "follow".to_string(), items: vec![], params: serde_json::json!({"repo": key.r.repo, "kind": kind_out(key.r.kind), "id": key.id, "update": update}), record: None };
        self.send(methods::INVOKE, &params, What::Follow { key, update, ticket });
    }

    /// The answer of the helper to a Follow: the name the note carries, or why it was not made. That another vault was open by then is the host's to say, whatever the helper answered.
    fn follow_done(&mut self, key: ItemKey, update: bool, ticket: Option<Ticket>, result: Result<Value, RpcError>) {
        let elsewhere = ticket.is_some_and(|t| t.turned_away());
        let result = match result {
            _ if elsewhere => Err(tr("forge-follow-other-vault")),
            Err(e) => Err(failure(&e)),
            Ok(value) => match value.get("forge_id").and_then(Value::as_str) {
                Some(id) => Ok(id.to_string()),
                None => Err(unreadable()),
            },
        };
        self.out.push(ForgeUpdate::Followed { key, update, result });
    }

    /// A write (FRG-180, FRG-184): checked once more here (the account is known and may write, the write is well formed), then sent once. Whatever happens after it left is
    /// `Unsure`; only the typed refusal of the helper, or a refusal here before anything was sent, is a refusal. It is never sent again (FRG-183).
    fn act(&mut self, send: u64, account: String, act: &forge::Act) {
        self.sync_records();
        let params = match self.gate(&account, act) {
            Ok(p) => p,
            Err(why) => {
                self.out.push(ForgeUpdate::Acted { send, outcome: ActOutcome::Refused(why) });
                return;
            }
        };
        let generation = matches!(self.link.status(), Status::Running).then(|| self.link.generation());
        self.send(FORGE_ACT, &params, What::Act { send, generation });
    }

    /// The host's own check of a write, before it is sent (FRG-007, FRG-184): the account has settings here with the write permission on, and the write is well formed.
    fn gate(&self, account: &str, act: &forge::Act) -> Result<ForgeActParams, String> {
        let record = lock(&self.records).get(account).cloned().ok_or_else(|| tr("forge-gate-unknown"))?;
        if record.values.get("write").and_then(Value::as_bool) != Some(true) {
            return Err(tr("forge-gate-off"));
        }
        let params = ForgeActParams { account: account.to_string(), action: action_out(act) };
        params.validate().map_err(|e| tr_args("forge-gate-invalid", &[("why", e.to_string().as_str())]))?;
        Ok(params)
    }

    /// The look on the forge for a write that was not answered (EXT-327): reads only, no write permission needed.
    fn lookup(&mut self, send: u64, account: String, act: &forge::Act, since: i64) {
        self.sync_records();
        let params = ForgeActLookupParams { account, action: action_out(act), since: forge::rfc3339(since) };
        match params.validate() {
            Ok(()) => self.send(FORGE_ACT_LOOKUP, &params, What::Lookup { send }),
            Err(e) => self.out.push(ForgeUpdate::Looked { send, found: Lookup::Failed(tr_args("forge-gate-invalid", &[("why", e.to_string().as_str())])) }),
        }
    }

    /// Tells the views when the helper cannot run (a crash loop, a refusal); a stopped one starts with the next request.
    fn watch(&mut self) {
        let running = !matches!(self.link.status(), Status::CrashLoop | Status::Refused(_));
        if self.told != Some(running) {
            self.told = Some(running);
            self.out.push(ForgeUpdate::Running(running));
        }
    }

    fn settle(&mut self) {
        for flight in std::mem::take(&mut self.flights) {
            match flight.pending.wait(Duration::ZERO) {
                Some(result) => self.finish(flight.what, flight.seq, result),
                None => self.flights.push(flight),
            }
        }
    }

    /// What became of a request. The flights end in any order: a read whose answer (or failure) is older than one already used, or than the newest request for the same
    /// thing, is dropped. A write is never dropped: its answer, a failure and an answer that cannot be read all reach the views.
    fn finish(&mut self, what: What, seq: u64, result: Result<Value, RpcError>) {
        match what {
            What::Act { send, generation } => self.act_done(send, generation, result),
            What::Lookup { send } => self.lookup_done(send, result),
            What::Follow { key, update, ticket } => self.follow_done(key, update, ticket, result),
            what => {
                if let Some(id) = what.ident() {
                    if self.used.get(&id).is_some_and(|u| seq < *u) || self.newest.get(&id).is_some_and(|n| seq < *n) {
                        return;
                    }
                    self.used.insert(id, seq);
                }
                match result {
                    Ok(value) => self.answer(what, value),
                    Err(e) => self.fail(what, failure(&e), e.code == ANSWER_TOO_BIG),
                }
            }
        }
    }

    /// The outcome of a write: done, refused, or not known (FRG-183). A request that was too long to send is refused; any other error of the request, a helper that ended and an answer that cannot be read are not known.
    fn act_done(&mut self, send: u64, generation: Option<u64>, result: Result<Value, RpcError>) {
        let outcome = match result {
            // (the host's own code for a message it did not send: it never comes over the wire, so the write certainly did not leave, EXT-201)
            Err(e) if e.code == MESSAGE_TOO_LONG => ActOutcome::Refused(failure(&e)),
            Err(e) => ActOutcome::Unsure(failure(&e)),
            Ok(value) => match answer_of::<ForgeActAnswer>(value) {
                None => ActOutcome::Unsure(unreadable()),
                Some(a) => {
                    // (the helper was started again since the write was sent: nothing but a done write is trusted)
                    let restarted = generation.is_some_and(|g| g != self.link.generation());
                    outcome_in(a.result, restarted)
                }
            },
        };
        self.out.push(ForgeUpdate::Acted { send, outcome });
    }

    fn lookup_done(&mut self, send: u64, result: Result<Value, RpcError>) {
        let found = match result {
            Err(e) => Lookup::Failed(failure(&e)),
            Ok(value) => match answer_of::<ForgeActLookupAnswer>(value) {
                None => Lookup::Failed(unreadable()),
                Some(a) => match a.found.map(done_in) {
                    None => Lookup::NotFound,
                    Some(Some(done)) => Lookup::Found(done),
                    Some(None) => Lookup::Failed(unreadable()),
                },
            },
        };
        self.out.push(ForgeUpdate::Looked { send, found });
    }

    fn answer(&mut self, what: What, value: Value) {
        let update = match &what {
            What::Branches(account, repo, page) => {
                answer_of::<shale_source_protocol::ForgeBranchesAnswer>(value).map(|a| ForgeUpdate::Branches { account: account.clone(), repo: repo.clone(), page: *page, branches: a.branches, next_page: a.next_page })
            }
            What::Repos(account, page) => answer_of::<ForgeReposAnswer>(value).map(|a| ForgeUpdate::Repos { account: account.clone(), page: *page, repos: a.repos.iter().map(repo_in).collect(), next_page: a.next_page }),
            What::Favourites(account, names) => answer_of::<ForgeReposAnswer>(value).map(|a| ForgeUpdate::Favourites {
                account: account.clone(),
                names: names.clone(),
                repos: a.repos.iter().map(repo_in).collect(),
                missing: a.missing.into_iter().map(|m| (m.name, m.why)).collect(),
            }),
            What::List(key) if key.r.kind == ItemKind::Run => answer_of::<ForgeRunsAnswer>(value).map(|a| self.runs_list(key, a)),
            What::List(key) => answer_of::<ForgeListAnswer>(value).map(|a| ForgeUpdate::List {
                key: key.clone(),
                items: a.items.iter().map(item_in).collect(),
                next_page: a.next_page,
                total: a.total,
                approximate: a.approximate,
                stale: a.stale,
                fetched: forge::parse_time(&a.fetched_at).unwrap_or(0),
            }),
            What::Item(key) if key.r.kind == ItemKind::Run => answer_of::<ForgeRunAnswer>(value).map(|a| ForgeUpdate::Item {
                key: key.clone(),
                detail: Box::new(run_detail_in(&a.run)),
                comments: Vec::new(),
                next_page: a.next_page,
                stale: a.stale,
                fetched: forge::parse_time(&a.fetched_at).unwrap_or(0),
            }),
            What::Item(key) => answer_of::<ForgeItemAnswer>(value).map(|a| ForgeUpdate::Item {
                key: key.clone(),
                detail: Box::new(detail_in(&a)),
                comments: a.comments.iter().map(comment_in).collect(),
                next_page: a.comments_next_page,
                stale: a.stale,
                fetched: forge::parse_time(&a.fetched_at).unwrap_or(0),
            }),
            What::Comments(key, _) => answer_of::<ForgeCommentsAnswer>(value).map(|a| ForgeUpdate::Comments { key: key.clone(), comments: a.comments.iter().map(comment_in).collect(), next_page: a.next_page }),
            What::Runs { account, repo } => answer_of::<ForgeRunsAnswer>(value).map(|a| ForgeUpdate::Runs { account: account.clone(), repo: repo.clone(), items: a.runs.iter().map(run_item).collect() }),
            What::Checks { account, repo, sha } => answer_of::<ForgeStatusesAnswer>(value).map(|a| ForgeUpdate::Checks {
                account: account.clone(),
                repo: repo.clone(),
                sha: sha.clone(),
                state: ci_in(a.state),
                checks: a.statuses.iter().map(check_in).collect(),
                next_page: a.next_page,
            }),
            What::Jobs(key, page) => answer_of::<ForgeRunAnswer>(value).map(|a| ForgeUpdate::Jobs { key: key.clone(), page: *page, checks: run_detail_in(&a.run).checks, next_page: a.next_page }),
            What::MoreChecks { account, repo, sha, page } => answer_of::<ForgeStatusesAnswer>(value).map(|a| ForgeUpdate::MoreChecks {
                account: account.clone(),
                repo: repo.clone(),
                sha: sha.clone(),
                page: *page,
                checks: a.statuses.iter().map(check_in).collect(),
                next_page: a.next_page,
            }),
            What::JobLog { key, job } => answer_of::<ForgeJobLogAnswer>(value).map(|a| ForgeUpdate::JobLog { key: key.clone(), job: job.clone(), log: forge::JobLog { lines: a.lines, cut: a.cut, bytes: a.bytes } }),
            What::Act { .. } | What::Lookup { .. } | What::Follow { .. } | What::Quiet => return,
        };
        match update {
            Some(u) => self.out.push(u),
            None => self.fail(what, unreadable(), false),
        }
    }

    fn runs_list(&mut self, key: &ListKey, a: ForgeRunsAnswer) -> ForgeUpdate {
        let items: Vec<Item> = a.runs.iter().map(run_item).collect();
        let total = Some(items.len() as u64);
        ForgeUpdate::List { key: key.clone(), items, next_page: a.next_page, total, approximate: false, stale: a.stale, fetched: forge::parse_time(&a.fetched_at).unwrap_or(0) }
    }
}

/// Why a request failed, in words that name no secret: the add-on's own words (it wrote them for the person), or that it stopped.
fn failure(e: &RpcError) -> String {
    if e.message.is_empty() {
        "The forge add-on could not answer.".into()
    } else {
        e.message.clone()
    }
}

impl ForgeSource for ProtocolForgeSource {
    fn command(&mut self, cmd: ForgeCommand) {
        self.handle(cmd);
    }

    fn poll(&mut self) -> Vec<ForgeUpdate> {
        self.watch();
        self.sync_records();
        self.settle();
        for c in std::mem::take(&mut *lock(&self.inbox)) {
            self.out.push(ForgeUpdate::Changed { account: c.account, keys: c.keys });
        }
        std::mem::take(&mut self.out)
    }
}

/// What the tests of the seam use: a link that records the requests and answers them as the test says.
#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use shale_source_protocol::framing::RpcError;
    use std::sync::mpsc::Sender;

    type Reply = Sender<Result<Value, RpcError>>;

    /// A link of a test: every request is logged; it is answered at once when the test gave an answer for its method, else it stays open.
    #[derive(Default)]
    pub struct RecordingLink {
        pub requests: Mutex<Vec<(String, Value)>>,
        answers: Mutex<HashMap<String, Value>>,
        errors: Mutex<HashMap<String, String>>,
        open: Mutex<Vec<Reply>>,
        pub status: Mutex<Option<Status>>,
        pub accounts: Mutex<Vec<String>>,
        pub generation: Mutex<u64>,
    }

    impl RecordingLink {
        pub fn answer(&self, method: &str, value: Value) {
            lock(&self.answers).insert(method.into(), value);
        }

        pub fn fail_with(&self, method: &str, message: &str) {
            lock(&self.errors).insert(method.into(), message.into());
        }

        /// Answers request number `n` (in the order they were made) now: a reply that came late.
        pub fn complete(&self, n: usize, result: Result<Value, RpcError>) {
            let _ = lock(&self.open)[n].send(result);
        }

        /// The helper ended: every request that waits is answered with an error (the senders are dropped, as the host does).
        pub fn hang_up(&self) {
            lock(&self.open).clear();
        }

        pub fn sent(&self, method: &str) -> Vec<Value> {
            lock(&self.requests).iter().filter(|(m, _)| m == method).map(|(_, p)| p.clone()).collect()
        }
    }

    impl ForgeLink for RecordingLink {
        fn request(&self, method: &str, params: Value) -> Pending {
            lock(&self.requests).push((method.to_string(), params));
            let (reply, pending) = Pending::channel();
            if let Some(message) = lock(&self.errors).get(method) {
                let _ = reply.send(Err(RpcError::new(shale_source_protocol::framing::INTERNAL_ERROR, message.clone())));
            } else if let Some(v) = lock(&self.answers).get(method) {
                let _ = reply.send(Ok(v.clone()));
            }
            lock(&self.open).push(reply);
            pending
        }

        fn status(&self) -> Status {
            lock(&self.status).clone().unwrap_or(Status::Running)
        }

        fn generation(&self) -> u64 {
            *lock(&self.generation)
        }

        fn allow_account(&self, id: &str) {
            lock(&self.accounts).push(id.to_string());
        }
    }
}

#[cfg(test)]
#[path = "forge_tests.rs"]
mod tests;
