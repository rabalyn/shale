//! The review before a push (#1414, #1179, EXT-320 to EXT-323): `sink/review` asks the helper, read-only, what a push of some notes would do to
//! each page, and gives the person the text on the server and the text the push would write, so a window can show them before anything is
//! written. The push then carries what was seen (`overwrite`, EXT-321). Nothing here is XWiki's: any sink may answer a review. Belongs to the
//! protocol feature `sink-review` ([`super::feature::SINK_REVIEW`]) and the manifest's `review = true`.
//!
//! Every text of an answer is the add-on's (`remote_text`): [`SinkReviewed::checked`] is what the host runs on it before it draws anything.

use crate::v1::{SinkOutcome, SinkPush};
use crate::validate::{check_id, check_len, check_text, fail, Validate, ValidationError, MAX_ID};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// The most pages (notes) one review asks about and answers for (EXT-320, XWIKI-180).
pub const MAX_REVIEW_PAGES: usize = 200;
/// The most bytes of one text a review carries; a longer text is not sent, the page says `too_large` (EXT-320).
pub const MAX_REVIEW_TEXT: usize = 256 * 1024;
/// The most files named for one page (EXT-320).
pub const MAX_REVIEW_FILES: usize = 50;
/// The most pages a push may be told to overwrite (EXT-321).
pub const MAX_OVERWRITE: usize = 200;
/// The most keys of `stale` in a result (EXT-321).
pub const MAX_STALE: usize = 200;
/// The longest one-line text of an answer, in characters (EXT-322).
pub const MAX_REVIEW_LINE: usize = 200;
/// The longest line of a text as it is drawn, in characters (EXT-322); the hash covers the whole text.
pub const MAX_REVIEW_DRAWN_LINE: usize = 2000;

open_enum! {
    /// What a push would do to the page of a note (EXT-320).
    ReviewState {
        /// There is no page yet; the push would make it.
        New = "new",
        /// The note changed here since the last push, or the page is behind it; the push would write it.
        Changed = "changed",
        /// The page is what the push would write.
        Same = "same",
        /// The push would refuse the page; `refusal` says why, and it can be overwritten only through the confirmation of EXT-321.
        Refused = "refused",
    }
}

open_enum! {
    /// Why a push refuses a page (EXT-320).
    RefusalKind {
        /// It was changed on the target since the last push.
        RemoteChanged = "remote_changed",
        /// It is there and this sink did not make it.
        NotOurs = "not_ours",
        /// It was deleted on the target after the sink made it.
        RemoteDeleted = "remote_deleted",
    }
}

open_enum! {
    /// What is the matter with a file of a page (EXT-320).
    FileChange {
        /// Somebody replaced a file the sink had sent; a push of the page overwrites it only with the page's tick.
        Replaced = "replaced",
        /// Somebody added a file; a push never deletes it.
        Added = "added",
        /// A file the sink sent is gone from the page.
        Missing = "missing",
        /// A file the push would send for the first time.
        New = "new",
    }
}

/// The params of `sink/review` (EXT-320): those of `sink/push` without `dry_run` and `mode`. `only` names the notes whose pages are asked about, at
/// most [`MAX_REVIEW_PAGES`]; the plan is the review's own (EXT-323).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SinkReview {
    pub run: String,
    pub sink: String,
    #[serde(default)]
    pub vault_name: String,
    /// The sink's settings; a `secret` field is `{"stored": true}`, never the value (EXT-094).
    #[serde(default)]
    pub settings: Value,
    pub input: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub total: u64,
    pub only: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside: Vec<crate::v1::SinkOutside>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside_truncated: bool,
}

impl SinkReview {
    /// The review of the same run as `push` (no `dry_run`, no `mode`), for the notes `only`.
    pub fn of(push: &SinkPush, only: Vec<String>) -> SinkReview {
        SinkReview {
            run: push.run.clone(),
            sink: push.sink.clone(),
            vault_name: push.vault_name.clone(),
            settings: push.settings.clone(),
            input: push.input.clone(),
            state: push.state.clone(),
            output: push.output.clone(),
            total: push.total,
            only,
            outside: push.outside.clone(),
            outside_truncated: push.outside_truncated,
        }
    }
}

impl Validate for SinkReview {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("review.run", &self.run)?;
        check_id("review.sink", &self.sink)?;
        check_text("review.input", &self.input, MAX_ID * 4)?;
        check_len("review.only", self.only.len(), MAX_REVIEW_PAGES)?;
        crate::v1::check_only(&self.only).map_err(|why| fail("review.only", why))
    }
}

/// One text of a page: its hash always, its bytes only when it is small enough to show (EXT-320).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewText {
    /// SHA-256 of the whole text, 64 lowercase hex digits.
    #[serde(default)]
    pub sha256: String,
    /// The size of the whole text in bytes.
    #[serde(default)]
    pub bytes: u64,
    /// The text, when it is at most [`MAX_REVIEW_TEXT`] bytes; none otherwise, or when there is no such text (a page that does not exist yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The text is there but too large to carry: no diff is drawn, and the window says so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub too_large: bool,
}

/// What the page shows of the target now: opaque short texts the add-on gives and the host hands back unchanged (EXT-321).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRemote {
    /// The version of the page, as the target names it.
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    /// The date of that version, as the target gives it; the guard of the save is built from it.
    #[serde(default)]
    pub modified: String,
}

/// Why a page is refused (EXT-320).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub kind: RefusalKind,
    /// One plain line, worded by the add-on with the version, the author and the date.
    #[serde(default)]
    pub why: String,
}

/// A file of a page that the review names (EXT-320).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewFile {
    pub name: String,
    pub change: FileChange,
}

/// The review of one page (EXT-320).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewPage {
    /// The plan key of the note.
    pub key: String,
    /// The target's own name for the page, plain text.
    #[serde(default)]
    pub reference: String,
    pub state: ReviewState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<Refusal>,
    /// What the target has now; none for a page that does not exist (new, or deleted there).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<ReviewRemote>,
    /// The text on the target now.
    #[serde(default)]
    pub remote_text: ReviewText,
    /// The text the push would write.
    #[serde(default)]
    pub new_text: ReviewText,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ReviewFile>,
}

/// The answer of `sink/review` (EXT-320). `outcome` is `done` when the review was made; `auth` and `failed` carry their words in `summary`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkReviewed {
    pub outcome: SinkOutcome,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub pages: Vec<ReviewPage>,
}

/// What [`SinkReviewed::checked`] leaves: the pages that may be drawn, and how many answers were dropped and why (EXT-322).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CheckedReview {
    pub summary: String,
    pub pages: Vec<ReviewPage>,
    /// One plain line per rule that dropped something, for the log (never a text of a page).
    pub dropped: Vec<String>,
}

fn one_line(text: &str) -> String {
    let flat: String = text.chars().filter(|c| !matches!(c, '<' | '>')).map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.chars().take(MAX_REVIEW_LINE).collect::<String>().trim().to_string()
}

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// A text as it is drawn: a carriage return and every control character but a line feed and a tab dropped, a line cut at [`MAX_REVIEW_DRAWN_LINE`].
fn drawn(text: &str) -> String {
    let clean: String = text.chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect();
    clean.split('\n').map(|l| l.chars().take(MAX_REVIEW_DRAWN_LINE).collect::<String>()).collect::<Vec<_>>().join("\n")
}

/// The lowercase hex SHA-256 of a text: the host passes its own (this crate has no crypto), the check of EXT-322 (3) is made with it.
pub type Hasher<'a> = &'a dyn Fn(&[u8]) -> String;

impl ReviewText {
    /// Whether this text may be drawn: its hash is well formed (or there is no text at all), and a text that is there fits and hashes to it.
    fn plausible(&self, hash: Hasher) -> bool {
        let no_text = self.sha256.is_empty() && self.text.is_none() && !self.too_large && self.bytes == 0;
        let fits = self.text.as_ref().is_none_or(|t| t.len() <= MAX_REVIEW_TEXT && hash(t.as_bytes()) == self.sha256);
        (no_text || hex64(&self.sha256)) && fits
    }
}

impl SinkReviewed {
    /// The answer as the host may draw it (EXT-322). `asked` are the keys the review was asked about, `plan_notes` the note entries of its plan and `hash` the host's SHA-256 as lowercase hex; a
    /// page is dropped when its key is not asked for and a note of the plan or comes twice, when a text it gives does not hash to its hash, and a page over
    /// [`MAX_REVIEW_PAGES`] is not read. Texts are made plain: a one-line text is cut and has no control character, `<` or `>`; a text to draw
    /// keeps only its line feeds and tabs, its lines cut; a text over [`MAX_REVIEW_TEXT`] is no text and is `too_large`; the files are cut at
    /// [`MAX_REVIEW_FILES`]; only a `refused` page keeps a `refusal`.
    pub fn checked(self, asked: &HashSet<String>, plan_notes: &HashSet<String>, hash: Hasher) -> CheckedReview {
        let mut out = CheckedReview { summary: one_line(&self.summary), ..CheckedReview::default() };
        let mut seen: HashSet<String> = HashSet::new();
        let mut not_asked = 0usize;
        let mut broken = 0usize;
        for mut page in self.pages.into_iter().take(MAX_REVIEW_PAGES) {
            if !asked.contains(&page.key) || !plan_notes.contains(&page.key) || !seen.insert(page.key.clone()) {
                not_asked += 1;
                continue;
            }
            if !page.remote_text.plausible(hash) || !page.new_text.plausible(hash) || matches!(page.state, ReviewState::Other(_)) {
                broken += 1;
                continue;
            }
            page.reference = one_line(&page.reference);
            page.refusal = page.refusal.filter(|_| page.state == ReviewState::Refused).map(|r| Refusal { why: one_line(&r.why), ..r });
            if page.state == ReviewState::Refused && page.refusal.is_none() {
                page.refusal = Some(Refusal { kind: RefusalKind::Other(String::new()), why: String::new() });
            }
            page.remote = page.remote.map(|r| ReviewRemote { version: one_line(&r.version), author: one_line(&r.author), modified: one_line(&r.modified) });
            for t in [&mut page.remote_text, &mut page.new_text] {
                t.text = t.text.take().map(|x| drawn(&x));
            }
            page.files.truncate(MAX_REVIEW_FILES);
            for f in &mut page.files {
                f.name = one_line(&f.name);
            }
            out.pages.push(page);
        }
        if not_asked > 0 {
            out.dropped.push(format!("{not_asked} page(s) of the review were not asked for, or came twice, and were dropped"));
        }
        if broken > 0 {
            out.dropped.push(format!("{broken} page(s) of the review had a text that does not match its hash, or a state this version does not know, and were dropped"));
        }
        out
    }
}

/// What the person saw of one refused page and confirmed to overwrite (EXT-321). The values are the ones the add-on gave in the review, never typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkOverwrite {
    /// The plan key of the note.
    pub key: String,
    /// The `version` the review showed.
    pub version: String,
    /// The `modified` the review showed.
    pub modified: String,
    /// The hash of the text on the server that was shown; empty for a page that was deleted there.
    #[serde(default)]
    pub remote_sha256: String,
    /// The hash of the text the push would write that was shown.
    pub new_sha256: String,
}

/// Checks the `overwrite` of a push (EXT-321): at most [`MAX_OVERWRITE`], each key once, each a key of `only` when the push has one.
pub fn check_overwrite(overwrite: &[SinkOverwrite], only: Option<&[String]>) -> Result<(), String> {
    if overwrite.len() > MAX_OVERWRITE {
        return Err(format!("overwrite: {} pages are more than the {MAX_OVERWRITE} one push takes", overwrite.len()));
    }
    let mut seen = HashSet::new();
    for o in overwrite {
        if !seen.insert(o.key.as_str()) {
            return Err(format!("overwrite: {} is named twice", o.key));
        }
        if only.is_some_and(|only| !only.contains(&o.key)) {
            return Err(format!("overwrite: {} is not one of the notes of this push", o.key));
        }
        if !hex64(&o.new_sha256) || !(o.remote_sha256.is_empty() || hex64(&o.remote_sha256)) {
            return Err(format!("overwrite: the hashes of {} are not 64 lowercase hex digits", o.key));
        }
    }
    Ok(())
}

/// The keys of a result's `stale` list, cut at [`MAX_STALE`] (EXT-321).
pub fn cut_stale(mut stale: Vec<String>) -> Vec<String> {
    stale.truncate(MAX_STALE);
    stale
}

#[cfg(test)]
#[path = "sink_review_tests.rs"]
mod tests;
