//! Several words on Gitea (FRG-310) and Forgejo (FRG-311). Gitea searches the typed text as one phrase, so the longest word is asked
//! and the others are compared here. A Forgejo with the search index `db` counts only the last word, one with the default index all of
//! them: the text goes out with the longest word last, and only when a hit lacks a word one more request (the probe) asks which of the
//! two it is, for [`Readings`] to keep.

use crate::backend::Cx;
use crate::client::lock;
use serde_json::Value;
use shale_source_protocol::words::{holds_all, longest, pieces, words};
use shale_source_protocol::ForgeKind;
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::sync::{Arc, Mutex};

/// What an account's server was found to do with several words: its address, and whether only the last one counts.
type Reading = Arc<Mutex<Option<(String, bool)>>>;

/// The answers of the probes (FRG-311), one for each account, held in the client.
#[derive(Default)]
pub(crate) struct Readings(Mutex<HashMap<String, Reading>>);

impl Readings {
    /// Whether the server of `account` at `api` counts only the last word. `probe` is asked only when nothing is kept and a hit lacks a
    /// word; whoever comes while it runs waits for its answer. A probe without an answer keeps nothing: `None`, it cannot be told.
    fn last_word_only(&self, account: &str, api: &str, lacking: bool, probe: impl FnOnce() -> Option<bool>) -> Option<bool> {
        let slot = Arc::clone(lock(&self.0).entry(account.to_string()).or_default());
        let mut kept = lock(&slot);
        match kept.as_ref() {
            Some((at, answer)) if at == api => return Some(*answer),
            _ if !lacking => return Some(false),
            _ => {}
        }
        let answer = probe()?;
        *kept = Some((api.to_string(), answer));
        Some(answer)
    }

    /// The account changed, went away or is checked: the next search finds out again.
    pub(crate) fn forget(&self, account: &str) {
        lock(&self.0).remove(account);
    }
}

/// A word no forge holds: 24 letters, too far from any word for the typing errors a search forgives.
fn nonsense() -> String {
    let random = RandomState::new();
    (0..24u8).map(|i| char::from(b'a' + (random.hash_one(i) % 26) as u8)).collect()
}

/// The pieces of `text` for Forgejo: the quoted ones keep their marks and the longest single word goes last (without one, the longest
/// phrase). Returns the text to send and its last piece.
fn longest_last(text: &str) -> (String, String) {
    let mut all = pieces(text);
    let any_word = all.iter().any(|(_, quoted)| !quoted);
    // (of equal lengths the one typed last, so the order stays where it can)
    let at = (0..all.len()).filter(|&i| !(any_word && all[i].1)).max_by_key(|&i| all[i].0.chars().count()).unwrap_or(0);
    let moved = all.remove(at);
    all.push(moved);
    let sent: Vec<String> = all.into_iter().map(|(word, quoted)| if quoted { format!("\"{word}\"") } else { word }).collect();
    (sent.join(" "), sent.last().cloned().unwrap_or_default())
}

/// What a typed text asks of the forge and what the answer is compared with.
pub(super) struct Asked {
    /// The text sent as `q`.
    pub(super) q: String,
    /// The words compared with each hit; none: the forge's answer is the list.
    compared: Vec<String>,
    /// Forgejo, several words: the last piece of `q`, which the probe asks again.
    last: Option<String>,
}

impl Asked {
    /// Gitea is asked the longest word, Forgejo all of them with the longest last. One word is sent as before.
    pub(super) fn new(kind: ForgeKind, typed: &str) -> Self {
        let text: String = typed.chars().filter(|c| !c.is_control()).collect();
        let mut all = words(&text);
        if kind == ForgeKind::Gitea {
            if let Some(&longest) = longest(&all, 1).first() {
                let q = all.remove(longest);
                return Asked { q, compared: all, last: None };
            }
        }
        if kind == ForgeKind::Forgejo && all.len() > 1 {
            let (q, last) = longest_last(&text);
            return Asked { q, compared: all, last: Some(last) };
        }
        Asked { q: text.trim().to_string(), compared: Vec::new(), last: None }
    }

    /// Whether the hits of `list` that lack a word are to be dropped, so that the forge's count is not the list's. `probe` is the
    /// request of the list with another text: it says whether there is any hit. `None`: it could not be told, every hit stays, and the
    /// answer is not to be kept as checked.
    pub(super) fn drops(&self, cx: &Cx, list: &[Value], repo: Option<&str>, probe: impl FnOnce(&str) -> Option<bool>) -> Option<bool> {
        let Some(last) = &self.last else { return Some(!self.compared.is_empty()) };
        let lacking = list.iter().any(|hit| {
            let repo = super::map::repo_of(hit).or_else(|| repo.map(str::to_string)).unwrap_or_default();
            !self.holds(hit, &repo)
        });
        cx.client.readings.last_word_only(&cx.account.id, &cx.account.api, lacking, || probe(&format!("{} {last}", nonsense())))
    }

    /// Whether a hit of the repository `repo` holds the words: in its title, text, labels, repository, number or author. A hit without
    /// a title or a text in the answer cannot be told and is kept.
    pub(super) fn holds(&self, hit: &Value, repo: &str) -> bool {
        if self.compared.is_empty() {
            return true;
        }
        let at = |pointer: &str| hit.pointer(pointer).and_then(Value::as_str);
        let (Some(title), Some(body)) = (at("/title"), at("/body")) else { return true };
        let number = hit.get("number").and_then(Value::as_u64).map(|n| format!("#{n}")).unwrap_or_default();
        let mut texts = vec![title, body, repo, number.as_str(), at("/user/login").unwrap_or("")];
        let labels = hit.get("labels").and_then(Value::as_array).into_iter().flatten();
        texts.extend(labels.filter_map(|l| l.get("name").and_then(Value::as_str)));
        holds_all(&self.compared, &texts)
    }
}
