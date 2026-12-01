//! Which tickets are synced (ZAM-013 to ZAM-015): named queries in Zammad's search syntax, the
//! incremental form of a query, and the preview before a query is saved. There is no query
//! "everything the token sees": without a query nothing is synced.

use super::client::{Client, Error};

/// A named query of an account.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Query {
    pub name: String,
    /// the text in the syntax of Zammad's search box (`tags:vpn AND state.name:closed`)
    pub text: String,
    /// A paused query adds no new tickets (ZAM-017).
    pub paused: bool,
}

/// What an account without a usable query says (ZAM-013).
pub(crate) const NO_QUERIES: &str = "This Zammad account has no query, so nothing is synced. Add a query (for example tags:vpn) in the account's settings.";

/// The queries that add tickets now: not paused, with a text. An account with none syncs nothing and says so.
pub(crate) fn runnable(queries: &[Query]) -> Result<Vec<&Query>, &'static str> {
    let run: Vec<&Query> = queries.iter().filter(|q| !q.paused && !q.text.trim().is_empty()).collect();
    if run.is_empty() {
        Err(NO_QUERIES)
    } else {
        Ok(run)
    }
}

/// The query as the incremental sync asks it: only what changed since `since` (UTC seconds). Measured
/// on Zammad 7.2: `updated_at:>=` with a time breaks the search, the range form with a `Z` time works.
pub(crate) fn since(text: &str, since: i64) -> String {
    format!("({}) AND updated_at:[{} TO *]", text.trim(), super::client::iso_utc(since))
}

/// Example queries for the settings (ZAM-014): (name, text). `login` is the person's login from `users/me`.
pub(crate) fn examples(login: &str) -> Vec<(&'static str, String)> {
    let login = login.replace('"', "");
    vec![
        ("By tag", "tags:vpn".to_string()),
        ("By group", "group.name:\"2nd Level\"".to_string()),
        ("By state", "state.name:closed".to_string()),
        ("By title", "title:*VPN*".to_string()),
        ("My tickets", format!("owner.login:\"{login}\"")),
        ("A time range", "created_at:[2026-01-01 TO 2026-06-30]".to_string()),
        ("A text in articles", "article.body:\"password\"".to_string()),
    ]
}

/// What the settings show before a query is saved (ZAM-015).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Preview {
    pub(crate) total: u64,
    /// the titles of the first five tickets
    pub(crate) titles: Vec<String>,
}

/// The count and the first five titles of a query. A refused query comes back as the error with Zammad's own answer in it.
pub(crate) fn preview(client: &Client, text: &str) -> Result<Preview, Error> {
    let total = client.count(text)?;
    let titles = client.search_first(text, 5)?.into_iter().map(|t| t.title).collect();
    Ok(Preview { total, titles })
}

/// A ticket and the names of the queries that found it.
#[derive(Debug, PartialEq)]
pub(crate) struct Hit {
    pub(crate) ticket: super::client::Ticket,
    pub(crate) queries: Vec<String>,
}

/// What several queries found as one list: a ticket found by more than one is one hit that names
/// them all (ZAM-016), in the order of the first query that found it.
pub(crate) fn merge_hits(found: Vec<(&str, Vec<super::client::Ticket>)>) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    let mut at: std::collections::HashMap<u64, usize> = std::collections::HashMap::new();
    for (name, tickets) in found {
        for t in tickets {
            match at.get(&t.id) {
                Some(&i) => {
                    if !hits[i].queries.iter().any(|q| q == name) {
                        hits[i].queries.push(name.to_string());
                    }
                }
                None => {
                    at.insert(t.id, hits.len());
                    hits.push(Hit { ticket: t, queries: vec![name.to_string()] });
                }
            }
        }
    }
    hits
}

#[cfg(test)]
#[path = "query_tests.rs"]
mod tests;
