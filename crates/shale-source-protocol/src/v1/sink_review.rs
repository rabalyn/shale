//! The review before a push (#1414, #1179, EXT-328 to EXT-331): `sink/review` asks the helper, read-only, what a push of some notes would do to
//! each page, and gives the person the text on the server and the text the push would write, so a window can show them before anything is
//! written. The push then carries what was seen (`overwrite`, EXT-329). Nothing here is XWiki's: any sink may answer a review. Belongs to the
//! protocol feature `sink-review` ([`super::feature::SINK_REVIEW`]) and the manifest's `review = true`.
//!
//! Every text of an answer is the add-on's (`remote_text`): [`SinkReviewed::checked`] bounds and checks it, [`visible`] is how the host draws it (nothing is hidden).

use crate::v1::{SinkOutcome, SinkPush, MAX_RESULT_BYTES};
use crate::validate::{check_id, check_len, check_text, fail, Validate, ValidationError, MAX_ID};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// The most pages (notes) one review asks about and answers for (EXT-328, XWIKI-180).
pub const MAX_REVIEW_PAGES: usize = 200;
/// The most bytes of one text a review carries (raw, before it is written as JSON); a longer text is not sent, the page says `too_large` (EXT-328).
pub const MAX_REVIEW_TEXT: usize = 256 * 1024;
/// The most bytes of one text as JSON (with its quotes and escapes, [`review_text_json_len`]): a text over it is `too_large` too, although its raw size is within
/// [`MAX_REVIEW_TEXT`]. Two of them are [`MAX_REVIEW_ANSWER_TEXT`], so the two texts of one page always fit one answer (EXT-328, EXT-203).
pub const MAX_REVIEW_TEXT_JSON: usize = 320 * 1024;
/// The most bytes of text one answer carries in all, each text counted as JSON (EXT-328, G): pages after that come with their hashes and `text_omitted`. It is twice
/// [`MAX_REVIEW_TEXT_JSON`], so a review of one page alone always carries both its texts; texts and the rest of the answer (at most [`MAX_RESULT_BYTES`], 768 KiB) leave
/// 128 KiB for everything else, which [`SinkReviewed::fitted`] keeps (a line is one JSON message of at most 1 MiB, EXT-201).
pub const MAX_REVIEW_ANSWER_TEXT: usize = 2 * MAX_REVIEW_TEXT_JSON;
/// The most file changes named for one page; a page with more cannot be overwritten in the window (EXT-328, EXT-329).
pub const MAX_REVIEW_FILES: usize = 50;
/// The most pages a push may be told to overwrite (EXT-329).
pub const MAX_OVERWRITE: usize = 200;
/// The most keys of `stale` in a result (EXT-329).
pub const MAX_STALE: usize = 200;
/// The longest one-line text of an answer, in characters (EXT-330).
pub const MAX_REVIEW_LINE: usize = 200;
/// The longest line of a text as it is drawn, in characters (EXT-330, F); the hash covers the whole text.
pub const MAX_REVIEW_DRAWN_LINE: usize = 2000;

open_enum! {
    /// What a push would do to the page of a note (EXT-328).
    ReviewState {
        /// There is no page yet; the push would make it.
        New = "new",
        /// The note changed here since the last push, or the page is behind it; the push would write it.
        Changed = "changed",
        /// The page is what the push would write.
        Same = "same",
        /// The push would refuse the page; `refusal` says why, and it can be overwritten only through the confirmation of EXT-329.
        Refused = "refused",
    }
}

open_enum! {
    /// Why a push refuses a page (EXT-328).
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
    /// What is the matter with a file of a page (EXT-328).
    FileChange {
        /// Somebody replaced a file the sink had sent; a push of the page overwrites it only with the page's tick.
        Replaced = "replaced",
        /// Somebody added a file; a push never deletes it.
        Added = "added",
        /// A file the sink sent is gone from the page.
        Missing = "missing",
        /// A file the push would send for the first time.
        New = "new",
        /// A file of the sink's own whose local content changed since it was sent, the target's copy being the one that was sent: the push would replace it.
        Changed = "changed",
        /// A file the target lists no version for (a hidden page): it cannot be told whether somebody replaced it. A file is overwritten only when it was shown like this.
        Unknown = "unknown",
    }
}

/// The params of `sink/review` (EXT-328): those of `sink/push` without `dry_run` and `mode`. `only` names the notes whose pages are asked about, at
/// most [`MAX_REVIEW_PAGES`]; the plan is the review's own and is **exactly what a push with the current ticks would send** (EXT-331).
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

/// One text of a page: its hash always, its bytes only when it is small enough to show and within the answer's budget (EXT-328).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewText {
    /// SHA-256 of the whole text, 64 lowercase hex digits; empty only when there is no such text (a page that does not exist).
    #[serde(default)]
    pub sha256: String,
    /// The size of the whole text in bytes.
    #[serde(default)]
    pub bytes: u64,
    /// The text, when it is at most [`MAX_REVIEW_TEXT`] bytes and the answer has room; none otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The text is there but too large to carry: no diff is drawn, and the window says so (EXT-328, J).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub too_large: bool,
    /// The text is small enough but the answer's budget of [`MAX_REVIEW_ANSWER_TEXT`] was used up: the hash is there, and a review of this page
    /// alone gives the text (EXT-328, G).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub text_omitted: bool,
}

/// What the page shows of the target now: opaque short texts the add-on gives and the host hands back unchanged, **never repaired** (EXT-330).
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

/// Why a page is refused (EXT-328).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub kind: RefusalKind,
    /// One plain line, worded by the add-on with the version, the author and the date.
    #[serde(default)]
    pub why: String,
}

/// A file of a page that the review names, with what was seen of it (EXT-328, EXT-329).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewFile {
    pub name: String,
    pub change: FileChange,
    /// The version (or hash) of the file on the target as it was shown; empty when it is not there.
    #[serde(default)]
    pub server: String,
    /// The hash of the file as the push would send it; empty when it sends none (a file somebody added, a missing one that is not resent).
    #[serde(default)]
    pub sent_sha256: String,
}

/// The review of one page (EXT-328).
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
    /// There are more than [`MAX_REVIEW_FILES`] file changes: `files` holds the first ones, and the page **cannot be overwritten in the window**.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub files_over: bool,
}

/// The answer of `sink/review` (EXT-328). `outcome` is `done` when the review was made; `auth` and `failed` carry their words in `summary`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkReviewed {
    pub outcome: SinkOutcome,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub pages: Vec<ReviewPage>,
}

/// What [`SinkReviewed::checked`] leaves: the pages that may be drawn, and how many answers were dropped and why (EXT-330).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CheckedReview {
    pub summary: String,
    pub pages: Vec<ReviewPage>,
    /// One plain line per rule that dropped something, for the log (never a text of a page).
    pub dropped: Vec<String>,
}

fn hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// An opaque value (a version, a date) that may be handed back as it is: short, with no control character (EXT-330 E). Such a value is never repaired.
fn opaque_ok(s: &str) -> bool {
    s.chars().count() <= MAX_REVIEW_LINE && !s.chars().any(char::is_control)
}

/// A text as the window draws it (EXT-330 F): **nothing is removed**. A control character, a direction control (U+202A to U+202E, U+2066 to U+2069,
/// U+200E, U+200F), a zero-width character (U+200B to U+200D, U+2060, U+FEFF) and a carriage return become a visible placeholder `⟦U+XXXX⟧`; a line
/// feed and a tab stay; a line longer than `max_line` characters is cut and ends with `… line cut, N more characters`.
pub fn visible(text: &str, max_line: usize) -> Shown {
    let mut cut = false;
    let mut replaced = false;
    let lines: Vec<String> = text
        .split('\n')
        .map(|line| {
            let mut out = String::new();
            let mut n = 0usize;
            let total = line.chars().count();
            for c in line.chars() {
                if n >= max_line {
                    cut = true;
                    out.push_str(&format!("… line cut, {} more characters", total - n));
                    break;
                }
                n += 1;
                let hidden = c != '\t' && (c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200B}'..='\u{200F}' | '\u{2060}' | '\u{FEFF}'));
                if hidden {
                    replaced = true;
                    out.push_str(&format!("⟦U+{:04X}⟧", c as u32));
                } else {
                    out.push(c);
                }
            }
            out
        })
        .collect();
    Shown { text: lines.join("\n"), cut, replaced }
}

/// The result of [`visible`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub text: String,
    /// A line was cut: the window says "shown shortened".
    pub cut: bool,
    /// A hidden character was drawn as a placeholder.
    pub replaced: bool,
}

impl ReviewText {
    /// Whether this text may be drawn: its hash is well formed (or there is no text at all), and a text that is there fits and hashes to it.
    fn plausible(&self, hash: Hasher) -> bool {
        let no_text = self.sha256.is_empty() && self.text.is_none() && !self.too_large && !self.text_omitted && self.bytes == 0;
        let fits = self.text.as_ref().is_none_or(|t| review_text_fits(t) && hash(t.as_bytes()) == self.sha256);
        (no_text || hex64(&self.sha256)) && fits
    }
}

/// The lowercase hex SHA-256 of a text: the host passes its own (this crate has no crypto), the check of EXT-330 (3) is made with it.
pub type Hasher<'a> = &'a dyn Fn(&[u8]) -> String;

impl ReviewPage {
    /// The confirmation of an overwrite of this page, made **only from what the add-on showed** (EXT-329, EXT-330 5); none when the page cannot be
    /// ticked: it is not `refused`, a text is too large to show (`too_large`, over [`MAX_REVIEW_TEXT`] bytes or [`MAX_REVIEW_TEXT_JSON`] as JSON: the person would overwrite what they cannot see) or was left out of the answer and not loaded yet (`text_omitted`), its kind or state is one this version does not know, it has more file changes than are named, a page that exists
    /// has no version, date or hash of its text (D), or the text to write has no hash.
    pub fn overwrite(&self) -> Option<SinkOverwrite> {
        let kind = self.refusal.as_ref().map(|r| &r.kind)?;
        let loaded = |t: &ReviewText| !t.text_omitted && !t.too_large;
        if self.state != ReviewState::Refused || self.files_over || !hex64(&self.new_text.sha256) || !loaded(&self.remote_text) || !loaded(&self.new_text) {
            return None;
        }
        let (version, modified, remote_sha256) = match (kind, &self.remote) {
            (RefusalKind::RemoteChanged | RefusalKind::NotOurs, Some(r)) if hex64(&self.remote_text.sha256) && !r.version.is_empty() && !r.modified.is_empty() => (r.version.clone(), r.modified.clone(), self.remote_text.sha256.clone()),
            (RefusalKind::RemoteDeleted, None) if self.remote_text.sha256.is_empty() => (String::new(), String::new(), String::new()),
            _ => return None,
        };
        let files = self.files.iter().map(|f| OverwriteFile { name: f.name.clone(), change: f.change.clone(), server: f.server.clone(), sent_sha256: f.sent_sha256.clone() }).collect();
        Some(SinkOverwrite { key: self.key.clone(), version, modified, remote_sha256, new_sha256: self.new_text.sha256.clone(), files })
    }
}

impl SinkReviewed {
    /// The answer as the host may draw it (EXT-330). `asked` are the keys the review was asked about, `plan_notes` the note entries of its plan and `hash`
    /// the host's SHA-256 as lowercase hex. A page is **dropped** when its key is not asked for, not a note of the plan or comes twice; when a text it
    /// gives does not hash to its hash; when a refused page that exists (`remote_changed`, `not_ours`) has no `remote` or no hash of its text (D); or when
    /// its `version` or `modified` is not a plain value that could be handed back as it is (E: such a value is never repaired). Nothing else is changed:
    /// the texts are drawn by [`visible`], which hides nothing. A page over [`MAX_REVIEW_PAGES`] is not read; a page with more than [`MAX_REVIEW_FILES`]
    /// files keeps the first ones and says `files_over`; texts beyond [`MAX_REVIEW_ANSWER_TEXT`] bytes as JSON in all are set aside (`text_omitted`, G).
    /// A page with a state or refusal kind this version does not know is kept and cannot be ticked ([`ReviewPage::overwrite`]).
    pub fn checked(self, asked: &HashSet<String>, plan_notes: &HashSet<String>, hash: Hasher) -> CheckedReview {
        let mut out = CheckedReview { summary: self.summary, ..CheckedReview::default() };
        let mut seen: HashSet<String> = HashSet::new();
        let (mut not_asked, mut broken, mut opaque, mut budget) = (0usize, 0usize, 0usize, 0usize);
        for mut page in self.pages.into_iter().take(MAX_REVIEW_PAGES) {
            if !asked.contains(&page.key) || !plan_notes.contains(&page.key) || !seen.insert(page.key.clone()) {
                not_asked += 1;
                continue;
            }
            if !page.remote_text.plausible(hash) || !page.new_text.plausible(hash) {
                broken += 1;
                continue;
            }
            if page.remote.as_ref().is_some_and(|r| !opaque_ok(&r.version) || !opaque_ok(&r.modified)) {
                opaque += 1;
                continue;
            }
            let exists = matches!(page.refusal.as_ref().map(|r| &r.kind), Some(RefusalKind::RemoteChanged | RefusalKind::NotOurs));
            if page.state == ReviewState::Refused && exists && (page.remote.is_none() || page.remote_text.sha256.is_empty()) {
                broken += 1;
                continue;
            }
            if page.state != ReviewState::Refused {
                page.refusal = None;
            }
            if page.files.len() > MAX_REVIEW_FILES {
                page.files.truncate(MAX_REVIEW_FILES);
                page.files_over = true;
            }
            for t in [&mut page.remote_text, &mut page.new_text] {
                if let Some(x) = &t.text {
                    let cost = review_text_json_len(x);
                    if budget.saturating_add(cost) > MAX_REVIEW_ANSWER_TEXT {
                        t.text = None;
                        t.text_omitted = true;
                    } else {
                        budget += cost;
                    }
                }
            }
            out.pages.push(page);
        }
        if not_asked > 0 {
            out.dropped.push(format!("{not_asked} page(s) of the review were not asked for, or came twice, and were dropped"));
        }
        if broken > 0 {
            out.dropped.push(format!("{broken} page(s) of the review had a text that does not match its hash, or lacked what an overwrite needs, and were dropped"));
        }
        if opaque > 0 {
            out.dropped.push(format!("{opaque} page(s) of the review had a version or date that could not be handed back as it is, and were dropped"));
        }
        out
    }
}

/// The worst case of a summary of an answer as JSON: [`MAX_REVIEW_LINE`] characters that are control characters, six bytes each.
const SUMMARY_ROOM: usize = MAX_REVIEW_LINE * 6;

fn cut_chars(s: &mut String, most: usize) {
    if let Some((at, _)) = s.char_indices().nth(most) {
        s.truncate(at);
    }
}

impl SinkReviewed {
    /// The answer as the add-on sends it (EXT-328, EXT-203): the whole of it is at most [`MAX_RESULT_BYTES`] bytes as JSON, so it is one line. Pure, and doing it again
    /// changes nothing. First the one-line texts (the summary, `reference`, `why`, `author`) are cut at [`MAX_REVIEW_LINE`] characters. If the answer is still too big,
    /// from the last page to the second the texts are set aside (`text_omitted`, the hash stays); then, from the last page to the first, `files` are dropped and `files_over`
    /// is set (such a page cannot be overwritten, the safe side); then the texts of the first page; and only then pages are left off the end, which the `summary` says with their number. `sha256`, `version` and
    /// `modified` are never changed, and each page is measured once for each step (no page is serialised again and again).
    pub fn fitted(mut self) -> SinkReviewed {
        cut_chars(&mut self.summary, MAX_REVIEW_LINE);
        for page in &mut self.pages {
            cut_chars(&mut page.reference, MAX_REVIEW_LINE);
            if let Some(r) = &mut page.refusal {
                cut_chars(&mut r.why, MAX_REVIEW_LINE);
            }
            if let Some(r) = &mut page.remote {
                cut_chars(&mut r.author, MAX_REVIEW_LINE);
            }
        }
        let bare = SinkReviewed { outcome: self.outcome.clone(), summary: String::new(), pages: Vec::new() };
        let envelope = json_len(&bare).saturating_add(SUMMARY_ROOM);
        let mut sizes: Vec<usize> = self.pages.iter().map(|p| json_len(p).saturating_add(1)).collect();
        let mut total = sizes.iter().fold(envelope, |sum, n| sum.saturating_add(*n));
        // the texts of the first page last: a review of one page alone then keeps its texts, and its files go first
        for (step, first) in [(Cut::Texts, 1), (Cut::Files, 0), (Cut::Texts, 0)] {
            for (page, size) in self.pages.iter_mut().zip(sizes.iter_mut()).skip(first).rev() {
                if total <= MAX_RESULT_BYTES {
                    break;
                }
                if step.cut(page) {
                    let now = json_len(page).saturating_add(1);
                    total = total.saturating_sub(*size).saturating_add(now);
                    *size = now;
                }
            }
        }
        let before = self.pages.len();
        while total > MAX_RESULT_BYTES {
            let Some(size) = sizes.pop() else { break };
            self.pages.pop();
            total = total.saturating_sub(size);
        }
        let left = before - self.pages.len();
        if left > 0 {
            let note = format!("{left} of {before} pages are left out: the answer would not fit in one line.");
            self.summary = if self.summary.is_empty() { note } else { format!("{note} {}", self.summary) };
            cut_chars(&mut self.summary, MAX_REVIEW_LINE);
        }
        self
    }
}

/// What [`SinkReviewed::fitted`] takes out of a page, in the order it tries.
#[derive(Clone, Copy)]
enum Cut {
    Texts,
    Files,
}

impl Cut {
    /// Takes it out of `page`; false when there was nothing to take.
    fn cut(self, page: &mut ReviewPage) -> bool {
        match self {
            Cut::Texts => {
                let mut any = false;
                for t in [&mut page.remote_text, &mut page.new_text] {
                    if t.text.take().is_some() {
                        t.text_omitted = true;
                        any = true;
                    }
                }
                any
            }
            Cut::Files => {
                let any = !page.files.is_empty();
                page.files.clear();
                page.files_over |= any;
                any
            }
        }
    }
}

/// A file of a confirmed overwrite, as it was shown (EXT-329, C): compared again just before the save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverwriteFile {
    pub name: String,
    pub change: FileChange,
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub sent_sha256: String,
}

/// What the person saw of one refused page and confirmed to overwrite (EXT-329). The values are the ones the add-on gave in the review, never typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkOverwrite {
    /// The plan key of the note.
    pub key: String,
    /// The `version` the review showed; empty only for a page that was deleted on the target.
    pub version: String,
    /// The `modified` the review showed; empty only for a page that was deleted on the target.
    pub modified: String,
    /// The hash of the text on the server that was shown; empty **only** for a page that does not exist (the add-on then makes it new and nothing else).
    #[serde(default)]
    pub remote_sha256: String,
    /// The hash of the text the push would write that was shown.
    pub new_sha256: String,
    /// The file changes that were shown, at most [`MAX_REVIEW_FILES`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<OverwriteFile>,
}

/// Checks the `overwrite` of a push (EXT-329): at most [`MAX_OVERWRITE`], each key once, each a key of `only` when the push has one, well-formed hashes, a
/// version and date unless the page does not exist, at most [`MAX_REVIEW_FILES`] files each.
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
        if o.remote_sha256.is_empty() != (o.version.is_empty() && o.modified.is_empty()) || (o.version.is_empty() != o.modified.is_empty()) {
            return Err(format!("overwrite: {} has a text hash without a version and date, or the other way round", o.key));
        }
        if o.files.len() > MAX_REVIEW_FILES || o.files.iter().any(|f| !f.sent_sha256.is_empty() && !hex64(&f.sent_sha256)) {
            return Err(format!("overwrite: the files of {} are too many or have a hash that is not 64 lowercase hex digits", o.key));
        }
    }
    Ok(())
}

/// The most bytes of the `stale` keys of a result as JSON (EXT-329, EXT-203): 200 keys of 500 four-byte characters would be 400 KB of the 768 KiB a result may have.
pub const MAX_STALE_BYTES: usize = 128 * 1024;

/// The keys of a result's `stale` list as the host shows them (EXT-329): control characters made plain, a key that is empty or longer than [`MAX_LINE`] characters
/// dropped (a cut key names nothing), at most [`MAX_STALE`] keys and [`MAX_STALE_BYTES`] bytes of JSON in all. A key that does not fit is left out whole, and the next
/// one that fits is kept. Doing it again changes nothing.
pub fn cut_stale(stale: Vec<String>) -> Vec<String> {
    // the brackets and a comma less than there are keys: with each key and its comma the sum is the JSON of the list
    let (mut kept, mut bytes) = (Vec::new(), 1usize);
    for key in stale {
        let flat: String = key.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        let flat = flat.trim();
        let cost = json_len(&flat).saturating_add(1);
        if flat.is_empty() || flat.chars().count() > crate::v1::MAX_LINE || bytes.saturating_add(cost) > MAX_STALE_BYTES {
            continue;
        }
        bytes += cost;
        kept.push(flat.to_string());
        if kept.len() >= MAX_STALE {
            break;
        }
    }
    kept
}

/// The bytes of a value as JSON (measured, not estimated).
fn json_len<T: Serialize + ?Sized>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len())
}

/// The bytes of a text of a review as JSON, with its quotes and escapes (`"` and a backslash are two bytes, a control character two or six): what it takes in the one line of
/// the answer (EXT-328).
pub fn review_text_json_len(text: &str) -> usize {
    json_len(text)
}

/// Whether a text of a review is carried: at most [`MAX_REVIEW_TEXT`] bytes raw **and** at most [`MAX_REVIEW_TEXT_JSON`] bytes as JSON (EXT-328). The add-on makes a text
/// `too_large` when this is false, its tick in the window is refused for the same reason, and the host drops a page that carries a text this refuses.
pub fn review_text_fits(text: &str) -> bool {
    text.len() <= MAX_REVIEW_TEXT && review_text_json_len(text) <= MAX_REVIEW_TEXT_JSON
}

#[cfg(test)]
#[path = "sink_review_tests.rs"]
mod tests;
