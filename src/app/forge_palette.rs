//! The palette commands of the forge views (FRG-138, source `forge`): "Forge: open issue…", "Forge: open repo…" and "Forge: refresh". They are listed once the window has a
//! forge account, and each is a flow of the palette (PAL-010 to PAL-015): it asks what it needs in the box and opens or asks for nothing before the last answer.

use super::ShaleApp;
use crate::forge::{ForgeRef, ItemKind};
use crate::palette::{Command, Flow, Step, When};
use std::sync::Arc;

/// The name of the source of the forge commands.
pub(crate) const SOURCE: &str = "forge";

/// The most repositories the commands offer in a list.
const MOST_REPOS: usize = 400;

fn commands() -> Vec<Command> {
    let command = |key: &str, label: String| Command::of_source(SOURCE, key, &label, "Forge", When::Always);
    vec![command("open_issue", crate::i18n::tr("forge-cmd-open-issue")), command("open_repo", crate::i18n::tr("forge-cmd-open-repo")), command("refresh", crate::i18n::tr("forge-cmd-refresh"))]
}

/// A number the person typed for an issue: digits, with a `#` before them if they like. Not the number 0, no more than 12 digits.
fn issue_number(text: &str) -> Option<String> {
    let digits = text.trim().trim_start_matches('#');
    (!digits.is_empty() && digits.len() <= 12 && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.trim_start_matches('0').to_string()).filter(|n| !n.is_empty())
}

impl ShaleApp {
    /// Puts the forge commands into the palette when there is an account, and takes them out when there is none; registers their handler (called when the box opens).
    /// The repositories of the accounts are asked for now (once, and nothing waits), so that "open repo" can list them when it is chosen.
    pub(crate) fn register_forge_palette(&mut self) {
        let accounts: Vec<String> = self.forge.accounts.iter().map(|a| a.entry.id.clone()).collect();
        accounts.iter().for_each(|id| self.forge.want_repos(id));
        self.forge.offered.clear();
        let listed = if accounts.is_empty() { Vec::new() } else { commands() };
        self.palette.set_source(SOURCE, listed);
        self.register_palette_handler(SOURCE, Arc::new(|app, flow| app.run_forge_command(flow)));
    }

    fn run_forge_command(&mut self, flow: &Flow) {
        match flow.key.as_str() {
            "open_issue" => self.forge_palette_open_issue(flow),
            "open_repo" => self.forge_palette_open_repo(flow),
            "refresh" => self.forge_palette_refresh(),
            _ => {}
        }
    }

    /// The repositories a command offers as `(account id, repository, the words of the line)`: the followed ones of every account, then (with `all`) the others the
    /// account's list holds. The words name the account when there are several.
    fn forge_choices(&self, all: bool) -> Vec<(String, String, String)> {
        let several = self.forge.accounts.len() > 1;
        let mut out = Vec::new();
        for a in &self.forge.accounts {
            let mut names = a.followed();
            if all {
                let others: Vec<String> = a.repos.iter().map(|r| r.full_name.clone()).filter(|n| !names.contains(n)).collect();
                names.extend(others);
            }
            for name in names {
                let words = if several { format!("{name} ({})", a.entry.name) } else { name.clone() };
                out.push((a.entry.id.clone(), name, words));
            }
        }
        out.truncate(MOST_REPOS);
        out
    }

    /// The repositories the running command offers: made when the flow asks its first question and kept until it ends, so the index of the answer names what was shown.
    fn forge_offer(&mut self, flow: &Flow, all: bool) -> Vec<(String, String, String)> {
        if flow.choice(0).is_none() {
            self.forge.offered = self.forge_choices(all);
        }
        self.forge.offered.clone()
    }

    fn forge_pick_step(&self, choices: &[(String, String, String)]) -> Step {
        Step::Choice { label: crate::i18n::tr("forge-cmd-pick-repo"), options: choices.iter().map(|c| c.2.clone()).collect(), header: String::new(), footer: String::new() }
    }

    /// "Forge: open issue…": the repository from a list of the followed ones, then the number; the issue opens in its list with its detail.
    fn forge_palette_open_issue(&mut self, flow: &Flow) {
        let choices = self.forge_offer(flow, false);
        let Some(index) = flow.choice(0) else {
            if choices.is_empty() {
                self.toast(crate::i18n::tr("forge-cmd-no-repos"));
            } else {
                let step = self.forge_pick_step(&choices);
                self.palette.ask(step);
            }
            return;
        };
        let Some((account, repo, _)) = choices.get(index) else { return };
        let Some(text) = flow.text(1) else {
            self.palette.ask(Step::Text { label: crate::i18n::tr("forge-cmd-issue-number"), default: String::new(), links: false });
            return;
        };
        let Some(number) = issue_number(text) else {
            self.toast(crate::i18n::tr("forge-cmd-bad-number"));
            return;
        };
        let r = ForgeRef::new(account, repo, ItemKind::Issue);
        self.forge.offered.clear();
        self.forge.ui_of(&r).sel = Some(number);
        self.open_forge(r, false);
    }

    /// "Forge: open repo…": the repository from the followed ones and the others the accounts list; its issues open.
    fn forge_palette_open_repo(&mut self, flow: &Flow) {
        let choices = self.forge_offer(flow, true);
        let Some(index) = flow.choice(0) else {
            if choices.is_empty() {
                self.toast(crate::i18n::tr("forge-cmd-no-repos"));
            } else {
                let step = self.forge_pick_step(&choices);
                self.palette.ask(step);
            }
            return;
        };
        self.forge.offered.clear();
        if let Some((account, repo, _)) = choices.get(index) {
            self.open_forge(ForgeRef::new(account, repo, ItemKind::Issue), false);
        }
    }

    /// "Forge: refresh": the list the active tab shows is asked for again, and the item that is open in it.
    fn forge_palette_refresh(&mut self) {
        let Some(r) = self.tabbar.tabs.get(self.tabbar.active).and_then(|t| t.view.forge_list()).cloned() else {
            self.toast(crate::i18n::tr("forge-cmd-no-list"));
            return;
        };
        let ui = self.forge.ui_of(&r).clone();
        let page = ui.page();
        self.forge.refresh_list(&crate::forge::ListKey { r: r.clone(), filter: ui.filter, page });
        if let Some(id) = ui.sel {
            self.forge.refresh_item(&crate::forge::ItemKey { r, id });
        }
    }
}
