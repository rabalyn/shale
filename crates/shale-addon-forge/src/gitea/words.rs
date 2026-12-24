//! Several words on Gitea (FRG-310): Gitea searches the typed text as one phrase, so the longest word is asked and the others are
//! compared here with what the answer holds of each hit. A hit of the asked word holds it because the server says so.

use serde_json::Value;
use shale_source_protocol::words::{holds_all, longest, words};
use shale_source_protocol::ForgeKind;

/// What a typed text asks of the forge and what the answer is compared with.
pub(super) struct Asked {
    /// The text sent as `q`.
    pub(super) q: String,
    /// The words not sent; none: the forge's answer is the list.
    others: Vec<String>,
}

impl Asked {
    /// Gitea is asked the longest word; Forgejo gets the text as typed. One word, quoted or not, is sent alone.
    pub(super) fn new(kind: ForgeKind, typed: &str) -> Self {
        let text: String = typed.chars().filter(|c| !c.is_control()).collect();
        if kind == ForgeKind::Gitea {
            let mut others = words(&text);
            if let Some(&longest) = longest(&others, 1).first() {
                let q = others.remove(longest);
                return Asked { q, others };
            }
        }
        Asked { q: text.trim().to_string(), others: Vec::new() }
    }

    /// Whether hits are dropped here, so that the forge's count is not the list's.
    pub(super) fn compares(&self) -> bool {
        !self.others.is_empty()
    }

    /// Whether a hit of the repository `repo` holds the other words: in its title, text, labels, repository, number or author. A hit
    /// without a title or a text in the answer cannot be told and is kept.
    pub(super) fn holds(&self, hit: &Value, repo: &str) -> bool {
        if self.others.is_empty() {
            return true;
        }
        let at = |pointer: &str| hit.pointer(pointer).and_then(Value::as_str);
        let (Some(title), Some(body)) = (at("/title"), at("/body")) else { return true };
        let number = hit.get("number").and_then(Value::as_u64).map(|n| format!("#{n}")).unwrap_or_default();
        let mut texts = vec![title, body, repo, number.as_str(), at("/user/login").unwrap_or("")];
        let labels = hit.get("labels").and_then(Value::as_array).into_iter().flatten();
        texts.extend(labels.filter_map(|l| l.get("name").and_then(Value::as_str)));
        holds_all(&self.others, &texts)
    }
}
