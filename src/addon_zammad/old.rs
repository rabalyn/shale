//! Today's sync of `src/zammad/`, run against its own pretend server with the same data, so the notes of the add-on can be compared
//! with the ones it writes byte for byte (the owner's requirement of #1020). Both exist until the app switches to the add-on and
//! deletes `src/zammad/`; the comparison then goes with it.

use super::kit::{files_below, notes, Seed, ACCOUNT, FOLDER, TOKEN};
use crate::busy::Cancel;
use crate::secret::Secret;
use crate::vault_state::VaultSettings;
use crate::zammad::account::ZammadAccount;
use crate::zammad::client::Client;
use crate::zammad::fake_server::{FakeZammad, State};
use crate::zammad::query::Query;
use crate::zammad::sync::{run, Run, RunResult};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;
use test_dir::TestDir;

impl Seed for State {
    fn ticket(&mut self, id: u64, title: &str, state: &str, updated_at: &str, tags: &[&str]) {
        self.add_ticket(id, title, state, updated_at, tags);
    }
    fn article(&mut self, ticket: u64, article: Value) {
        self.add_article(ticket, article);
    }
    fn user(&mut self, id: u64, user: Value) {
        self.users.insert(id, user);
    }
    fn patch(&mut self, id: u64, f: &mut dyn FnMut(&mut Value)) {
        f(self.tickets.iter_mut().find(|t| t["id"] == id).expect("a ticket of that id"));
    }
}

/// Today's sync of the account `Work` into a vault of its own.
pub(crate) struct Old {
    fake: FakeZammad,
    client: Client,
    pub(crate) account: ZammadAccount,
    settings: VaultSettings,
    dir: TestDir,
}

impl Old {
    pub(crate) fn new(tag: &str) -> Old {
        let fake = FakeZammad::start();
        let client = Client::new(&fake.address(), Secret::new(TOKEN)).unwrap().with_pause(|_| {});
        let account = ZammadAccount { name: ACCOUNT.into(), url: fake.address(), queries: vec![Query { name: "all".into(), text: "*".into(), paused: false }], ..ZammadAccount::default() };
        let dir = TestDir::new(&format!("addon-zammad-old-{tag}"));
        std::fs::create_dir_all(dir.join("vault")).unwrap();
        Old { fake, client, account, settings: VaultSettings::default(), dir }
    }

    /// Runs `f` on the server's data.
    pub(crate) fn server(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.fake.state.lock().unwrap());
    }

    fn root(&self) -> PathBuf {
        self.dir.join("vault")
    }

    /// A run the person said yes to.
    pub(crate) fn run(&self) -> RunResult {
        let (root, state) = (self.root(), self.dir.join("state.json"));
        run(&Run { account: &self.account, client: &self.client, root: &root, settings: &self.settings, state_path: &state, confirmed: true, cancel: &Cancel::default(), horizon: None }, |_, _| {})
    }

    /// The notes it wrote, by vault path.
    pub(crate) fn notes(&self) -> BTreeMap<String, String> {
        notes(&self.root(), &self.root().join("addons").join(FOLDER))
    }

    /// Every file it wrote below the folder of the notes.
    pub(crate) fn files(&self) -> Vec<String> {
        files_below(&self.root(), &self.root().join("addons").join(FOLDER))
    }

    /// The address of its pretend server, which is in the `zammad-url` of its notes.
    pub(crate) fn base(&self) -> String {
        self.account.url.clone()
    }

    /// Replaces a note of its vault by `text`, as the person does in an editor.
    pub(crate) fn write(&self, rel: &str, text: &str) {
        std::fs::write(self.root().join(rel), text).unwrap();
    }

    /// The bytes of a file of its vault.
    pub(crate) fn read(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.root().join(rel)).unwrap()
    }
}
