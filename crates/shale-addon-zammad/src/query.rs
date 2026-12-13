//! Which tickets are synced (ZAM-013 to ZAM-015): named queries in Zammad's search syntax, the
//! incremental form of a query, and the preview before a query is saved. There is no query
//! "everything the token sees": without a query nothing is synced.

use crate::client::{Client, Error, Ticket};
use crate::clock::iso_utc;
use serde::{Deserialize, Serialize};
use shale_addon_sdk::host::Host;

/// A named query of an account: a record of the `queries` list of the account form (EXT-104).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Query {
    pub name: String,
    /// the text in the syntax of Zammad's search box (`tags:vpn AND state.name:closed`)
    pub text: String,
    /// A paused query adds no new tickets (ZAM-017).
    pub paused: bool,
}

/// What an account without a usable query says (ZAM-013).
pub const NO_QUERIES: &str = "This Zammad account has no query, so nothing is synced. Add a query (for example tags:vpn) in the account's settings.";

/// The queries that add tickets now: not paused, with a text. An account with none syncs nothing and says so.
pub fn runnable(queries: &[Query]) -> Result<Vec<&Query>, &'static str> {
    let run: Vec<&Query> = queries.iter().filter(|q| !q.paused && !q.text.trim().is_empty()).collect();
    if run.is_empty() {
        Err(NO_QUERIES)
    } else {
        Ok(run)
    }
}

/// The query as the incremental sync asks it: only what changed since `since` (UTC seconds). Measured
/// on Zammad 7.2: `updated_at:>=` with a time breaks the search, the range form with a `Z` time works.
pub fn since(text: &str, since: i64) -> String {
    format!("({}) AND updated_at:[{} TO *]", text.trim(), iso_utc(since))
}

/// The text of a query as a run asks it when no ticket last updated before `cutoff` is wanted (the age limit and the fetch window,
/// ZAM-124, ZAM-049): the range form of [`since`]; without a cutoff the text as it was typed. The seed, the count before it and the
/// preview all ask this text, so what is counted is what is fetched.
pub fn limited(text: &str, cutoff: Option<i64>) -> String {
    cutoff.map_or_else(|| text.to_string(), |c| since(text, c))
}

/// Example queries for the account form (ZAM-014): (name, text). `login` is the person's login from `users/me`.
pub fn examples(login: &str) -> Vec<(&'static str, String)> {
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

/// What the account form shows before a query is saved (ZAM-015).
#[derive(Debug, PartialEq, Eq)]
pub struct Preview {
    pub total: u64,
    /// the titles of the first five tickets
    pub titles: Vec<String>,
}

impl Preview {
    /// The result in a sentence, as the account form shows it under the row of the query.
    pub fn summary(&self) -> String {
        match (self.total, self.titles.is_empty()) {
            (0, _) => "No ticket matches.".to_string(),
            (n, true) => format!("{n} {} match{}.", if n == 1 { "ticket" } else { "tickets" }, if n == 1 { "es" } else { "" }),
            (n, false) => format!("{n} {} match{}. First: {}.", if n == 1 { "ticket" } else { "tickets" }, if n == 1 { "es" } else { "" }, self.titles.join("; ")),
        }
    }
}

/// The count and the first five titles of a query. A refused query comes back as the error with Zammad's own answer in it.
pub fn preview(client: &Client, host: &mut dyn Host, text: &str) -> Result<Preview, Error> {
    let total = client.count(host, text)?;
    let titles = client.search_first(host, text, 5)?.into_iter().map(|t| t.title).collect();
    Ok(Preview { total, titles })
}

/// A ticket and the names of the queries that found it.
#[derive(Debug, PartialEq)]
pub struct Hit {
    pub ticket: Ticket,
    pub queries: Vec<String>,
}

/// What several queries found as one list: a ticket found by more than one is one hit that names
/// them all (ZAM-016), in the order of the first query that found it.
pub fn merge_hits(found: Vec<(&str, Vec<Ticket>)>) -> Vec<Hit> {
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
