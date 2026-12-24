//! The `[[d ` search with several words (DMS-067, DMS-068). The title words go to the server as they are typed; it wants all of
//! them in the title and knows no quotes, so quoted words are sent as words and compared with the title here. A word that is the
//! name of a correspondent, document type or tag is also searched as that filter with the other words, because the row shows it.

use super::client::{Error, Hit, Page};
use shale_source_protocol::words::{matches, pieces};
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

/// The most searches side by side: the title search and those with a filter.
const MAX_SEARCHES: usize = 4;
/// The most requests of one page of the list: a page whose documents all fail the comparison goes on to the server's next one up
/// to here, and then offers more.
pub(crate) const MAX_REQUESTS: usize = 8;

/// The names a word may be.
#[derive(Default)]
pub(crate) struct Named {
    pub(crate) correspondents: BTreeMap<u64, String>,
    pub(crate) types: BTreeMap<u64, String>,
    pub(crate) tags: BTreeMap<u64, String>,
}

/// One search of the server: the filter parameters, the title words (none: the filter alone) and the quoted words that the
/// title of a hit must hold as they are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Search {
    pub(crate) filter: String,
    pub(crate) words: String,
    together: Vec<String>,
}

/// A piece that is a name: which one, of which kind (correspondent, type, tag) and its id.
#[derive(Clone, Copy)]
struct Is {
    piece: usize,
    kind: usize,
    id: u64,
}

const TAG: usize = 2;
const PARAMETERS: [&str; 3] = ["correspondent__id", "document_type__id", "tags__id__all"];

/// Whether the names are needed: one word, or one quoted piece, is searched in the titles only.
pub(crate) fn wants_names(query: &str) -> bool {
    pieces(query).len() >= 2
}

/// The searches of `query`: the title search first, then the one with every name as a filter, then one for each name.
pub(crate) fn plan(query: &str, named: Option<&Named>) -> Vec<Search> {
    let all = pieces(query);
    // (without quotes the text goes out as it was typed)
    let title = if all.iter().any(|(_, quoted)| *quoted) { search_of(&all, &[]) } else { Search { filter: String::new(), words: query.to_string(), together: Vec::new() } };
    let mut searches = vec![title];
    let Some(named) = named.filter(|_| all.len() >= 2) else { return searches };
    let kinds = [&named.correspondents, &named.types, &named.tags];
    let found: Vec<Is> = all
        .iter()
        .enumerate()
        .flat_map(|(piece, (word, _))| {
            // (the same name ignoring case and accents, as the server compares titles: each holds the other)
            let same = move |name: &str| matches(word, name) && matches(name, word);
            kinds.iter().enumerate().filter_map(move |(kind, names)| names.iter().find(|(_, name)| same(name)).map(|(id, _)| Is { piece, kind, id: *id }))
        })
        .collect();
    // one filter per word, and one correspondent and one type at most (a document has no more)
    let mut together: Vec<Is> = Vec::new();
    for is in &found {
        if !together.iter().any(|t| t.piece == is.piece || (is.kind != TAG && t.kind == is.kind)) {
            together.push(*is);
        }
    }
    if together.len() >= 2 {
        searches.push(search_of(&all, &together));
    }
    searches.extend(found.iter().map(|is| search_of(&all, std::slice::from_ref(is))));
    searches.truncate(MAX_SEARCHES);
    searches
}

/// The search with the pieces of `filtered` as filters and the other pieces as title words.
fn search_of(all: &[(String, bool)], filtered: &[Is]) -> Search {
    let rest: Vec<&(String, bool)> = all.iter().enumerate().filter(|(i, _)| !filtered.iter().any(|is| is.piece == *i)).map(|(_, p)| p).collect();
    let mut filter = String::new();
    for (kind, parameter) in PARAMETERS.iter().enumerate() {
        let ids: Vec<String> = filtered.iter().filter(|is| is.kind == kind).map(|is| is.id.to_string()).collect();
        if !ids.is_empty() {
            filter.push_str(&format!("&{parameter}={}", ids.join(",")));
        }
    }
    let words = rest.iter().map(|(word, _)| word.as_str()).collect::<Vec<_>>().join(" ");
    let together = rest.iter().filter(|(word, quoted)| *quoted && word.contains(' ')).map(|(word, _)| word.clone()).collect();
    Search { filter, words, together }
}

impl Search {
    fn holds(&self, title: &str) -> bool {
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        self.together.iter().all(|phrase| matches(phrase, &title))
    }
}

/// Where the pages of the last query stand: the page of the list that comes next, the server page it begins at, the searches of
/// the query's first page and which of them have no more.
#[derive(Default)]
pub(crate) struct Place {
    query: String,
    page: u32,
    server_page: u32,
    searches: Vec<Search>,
    ended: Vec<bool>,
}

/// Page `page` of the list: one server page of every search that has more, and the following ones while nothing is shown, up to
/// [`MAX_REQUESTS`]. A page that the place knows goes on with its searches; another one makes them with `plan` and begins at the
/// server page of the same number. A request that fails fails the page and leaves the place as it was.
pub(crate) fn run(plan: impl FnOnce() -> Vec<Search>, place: &Mutex<Place>, query: &str, page: u32, mut ask: impl FnMut(&Search, u32) -> Result<Page<Hit>, Error>) -> Result<Page<Hit>, Error> {
    let known = {
        let place = place.lock().unwrap_or_else(|e| e.into_inner());
        (place.query == query && place.page == page).then(|| (place.server_page, place.searches.clone(), place.ended.clone()))
    };
    let (mut server_page, searches, mut ended) = known.unwrap_or_else(|| {
        let searches = plan();
        let ended = vec![false; searches.len()];
        (page, searches, ended)
    });
    let (mut items, mut listed, mut asked) = (Vec::new(), HashSet::new(), 0);
    loop {
        let open: Vec<usize> = (0..searches.len()).filter(|i| !ended[*i]).collect();
        if open.is_empty() || (asked > 0 && (!items.is_empty() || asked + open.len() > MAX_REQUESTS)) {
            break;
        }
        for i in open {
            let found = ask(&searches[i], server_page)?;
            asked += 1;
            ended[i] = !found.more;
            items.extend(found.items.into_iter().filter(|hit| searches[i].holds(&hit.title) && listed.insert(hit.id)));
        }
        server_page = server_page.saturating_add(1);
    }
    let more = ended.iter().any(|ended| !ended);
    *place.lock().unwrap_or_else(|e| e.into_inner()) = Place { query: query.to_string(), page: page.saturating_add(1), server_page, searches, ended };
    Ok(Page { items, more })
}

#[cfg(all(test, unix))]
#[path = "search_tests.rs"]
mod tests;
