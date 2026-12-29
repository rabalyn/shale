//! What the crate's tests share (DEV-130): an engine on a manual executor and a manual clock, answered by the pretend GitHub, and the params of the common requests.

use crate::account::AccountConfig;
use crate::cache::Limits;
use crate::clock::ManualClock;
use crate::engine::{Config, Engine};
use crate::exec::Exec;
use crate::fake_net::FakeNet;
use crate::fake_server::REPO;
use crate::fake_write::{Flavour, WriteFake};
use crate::net::Net;
use serde_json::json;
use shale_source_protocol::{AccountRecord, ForgeItemKind, ForgeItemParams, ForgeListFilter, ForgeListParams};
use std::sync::Arc;

/// The id the host names the test account by.
pub const ACCOUNT: &str = "gh";
/// The time the manual clock starts at.
pub const START_MS: u64 = 1_800_000_000_000;

/// The record the host sends: the settings and `{"stored": true}` where the token is (EXT-094).
pub fn record(url: &str, kind: &str) -> AccountRecord {
    serde_json::from_value(json!({"name": "Work", "url": url, "folder": "", "kind": kind, "write": false, "token": {"stored": true}})).expect("a record")
}

pub fn config(id: &str) -> AccountConfig {
    AccountConfig::from_record(id, &record("https://github.com", "github")).expect("a GitHub account")
}

/// An engine with a manual executor and a manual clock, one GitHub account `gh`, and the pretend GitHub behind it.
pub struct Rig {
    pub engine: Arc<Engine>,
    pub fake: Arc<FakeNet>,
    pub net: Arc<dyn Net>,
    pub clock: ManualClock,
}

pub fn rig() -> Rig {
    rig_with(Limits::default())
}

pub fn rig_with(limits: Limits) -> Rig {
    let clock = ManualClock::new(START_MS);
    let engine = Engine::new(Config { clock: Arc::new(clock.clone()), exec: Exec::manual(), limits });
    engine.set_account(config(ACCOUNT));
    let fake = FakeNet::new();
    let net: Arc<dyn Net> = fake.clone();
    Rig { engine, fake, net, clock }
}

pub fn list_params(kind: ForgeItemKind, page: u32) -> ForgeListParams {
    ForgeListParams { account: ACCOUNT.into(), repo: REPO.into(), kind, filter: ForgeListFilter::default(), page, per_page: 30 }
}

pub fn item_params(kind: ForgeItemKind, id: &str) -> ForgeItemParams {
    ForgeItemParams { account: ACCOUNT.into(), repo: REPO.into(), kind, id: id.into() }
}

/// The target the GitHub backend asks for a page of the open issues of the fixtures' repository with no filter.
pub fn issues_target(page: u32) -> String {
    format!("/repos/{REPO}/issues?state=open&per_page=30&page={page}&sort=updated&direction=desc")
}

/// An engine with one account that talks to a pretend forge that takes writes (`fake_write`): the kind of forge, whether the account may write, the pretend forge itself.
pub struct WriteRig {
    pub engine: Arc<Engine>,
    pub fake: Arc<WriteFake>,
    pub net: Arc<dyn Net>,
    pub clock: ManualClock,
}

pub fn write_rig(flavour: Flavour, may_write: bool) -> WriteRig {
    let clock = ManualClock::new(START_MS);
    let engine = Engine::new(Config { clock: Arc::new(clock.clone()), exec: Exec::manual(), limits: Limits::default() });
    let (url, kind) = flavour.site();
    let mut account = AccountConfig::from_record(ACCOUNT, &record(url, kind)).expect("an account");
    account.write = may_write;
    engine.set_account(account);
    let fake = WriteFake::new(flavour);
    let net: Arc<dyn Net> = fake.clone();
    WriteRig { engine, fake, net, clock }
}
