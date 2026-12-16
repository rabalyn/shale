//! The sink contribution point (#1146, EXT-132 to EXT-139): the manifest's `[[sinks]]` and the messages of a push. A sink sends a chosen
//! set of the vault's notes and files somewhere else. The host chooses the notes and builds the plan, the helper only asks for the
//! entries it will send (`sink/entries`, `sink/open`) and answers with a result; it never opens a vault file and never gets a
//! credential. Belongs to the protocol feature `sinks` ([`super::feature::SINKS`]).

use crate::validate::{check_id, check_key, check_len, check_text, fail, Validate, ValidationError, MAX_ID, MAX_SMALL_LIST, MAX_TEXT};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::sink_review::{check_overwrite, cut_stale, SinkOverwrite};

/// `sink/check` (host to helper): "Check the connection", one line back (EXT-140).
pub const SINK_CHECK: &str = "sink/check";
/// `sink/push` (host to helper): the run; its answer is the [`SinkResult`] (EXT-137).
pub const SINK_PUSH: &str = "sink/push";
/// `sink/entries` (helper to host): one page of the plan (EXT-134).
pub const SINK_ENTRIES: &str = "sink/entries";
/// `sink/open` (helper to host): copy one entry into the run's input folder (EXT-134).
pub const SINK_OPEN: &str = "sink/open";
/// `sink/describe` (host to helper): the description lines drawn under the sink's settings, answered from the settings alone (EXT-150).
pub const SINK_DESCRIBE: &str = "sink/describe";
/// `sink/review` (host to helper): what a push of some notes would do to each page, read-only; the answer is a [`SinkReviewed`] (EXT-328). Used only when
/// the manifest says `review = true` and both sides list the feature `sink-review`; never a mode of `sink/push`.
pub const SINK_REVIEW: &str = "sink/review";
/// Every method of the sink point.
pub const SINK_METHODS: [&str; 6] = [SINK_CHECK, SINK_PUSH, SINK_ENTRIES, SINK_OPEN, SINK_DESCRIBE, SINK_REVIEW];
/// The most lines a `sink/describe` answer may hold (EXT-150).
pub const MAX_DESCRIBE_LINES: usize = 3;
/// The most characters of one such line (EXT-150).
pub const MAX_DESCRIBE_LINE: usize = 200;

/// The entries of a page of the plan (EXT-134).
pub const PLAN_PAGE: usize = 500;
/// The most entries of a plan; a larger plan is refused (EXT-134).
pub const MAX_PLAN: usize = 20_000;
/// The largest note a sink gets, in bytes; a manifest may lower it (EXT-134).
pub const MAX_NOTE_BYTES: u64 = 4 << 20;
/// The largest file a sink gets, in bytes; a manifest may lower it (EXT-134).
pub const MAX_FILE_BYTES: u64 = 100 << 20;
/// The most bytes one run copies into its input folder (EXT-134).
pub const MAX_COPIED_BYTES: u64 = 4 << 30;
/// The most notes a push of only some notes names (EXT-151).
pub const MAX_ONLY: usize = 1000;
/// The most notes of the `outside` list of a push (EXT-156).
pub const MAX_OUTSIDE: usize = 1000;
/// The most notes of the `held_back` list of a push (EXT-200). Lower than the plan: the list travels in the one line of `sink/push`, see [`MAX_HELD_BYTES`].
pub const MAX_HELD: usize = 5000;
/// The most file keys of the `held_back` list of a push, all notes together (EXT-200).
pub const MAX_HELD_FILES: usize = 5000;
/// The most bytes of the `held_back` list as JSON (EXT-200): `sink/push` is one line of at most `MAX_LINE` (1 MiB, `framing.rs`), and beside this list it holds `outside`
/// (up to 1000 notes), `only` (up to 1000 keys) and the settings, which must still fit.
pub const MAX_HELD_BYTES: usize = 512 * 1024;

/// The most notes of the `left_out` list of a push (EXT-204); the first ones by key, the rest is `left_out_truncated`.
pub const MAX_LEFT_OUT: usize = 1000;
/// The most bytes of the `left_out` list as JSON (EXT-204). The line of `sink/push` is at most `MAX_LINE` = 1 MiB = 1 048 576 bytes (`framing.rs`). `held_back` may take 512 KiB
/// ([`MAX_HELD_BYTES`]) and `left_out` 64 KiB, which leaves 448 KiB for `outside` (up to 1000 notes of a key and 64 hex digits: 200 bytes each with keys of 100 characters, 200 KB),
/// `only` (up to 1000 keys of that size, 100 KB), `overwrite` (up to 200 pages of about 700 bytes, 140 KB) and the settings (a few KB): 440 KB, so the line still fits. Keys much longer
/// than 100 characters in all of them can make it too long; the host then refuses the push with its words (EXT-201) and a list is never cut by it.
pub const MAX_LEFT_OUT_BYTES: usize = 64 * 1024;

/// The first keys of `keys` (in the order given: by key) that [`MAX_LEFT_OUT`] and [`MAX_LEFT_OUT_BYTES`] allow, and whether some were left off (EXT-204). A key is never cut.
pub fn bound_left_out(keys: Vec<String>) -> (Vec<String>, bool) {
    // the brackets, and a comma more than there are keys for each key: the sum is the list as JSON
    let (mut kept, mut bytes) = (Vec::new(), 1usize);
    let total = keys.len();
    for key in keys {
        let cost = json_len(&key).saturating_add(1);
        if kept.len() >= MAX_LEFT_OUT || bytes.saturating_add(cost) > MAX_LEFT_OUT_BYTES {
            break;
        }
        bytes += cost;
        kept.push(key);
    }
    let cut = kept.len() < total;
    (kept, cut)
}

/// The size of a `held_back` list as JSON, the bytes it takes in the line of `sink/push` (measured, not estimated).
pub fn held_json_len(held: &[SinkHeld]) -> usize {
    serde_json::to_vec(held).map_or(usize::MAX, |bytes| bytes.len())
}
/// The longest name or button text of a sink, in characters (EXT-132).
pub const MAX_SINK_LABEL: usize = 80;
/// The most counts of a result (EXT-137).
pub const MAX_COUNTS: usize = 20;
/// The longest label of a count, in characters (EXT-137).
pub const MAX_COUNT_LABEL: usize = 40;
/// The most lines of a result, the line that says what is left out included (EXT-137, EXT-203).
pub const MAX_LINES: usize = 2000;
/// The longest line or summary of a result, in characters (EXT-137).
pub const MAX_LINE: usize = 500;
/// The most bytes of a whole result as JSON (EXT-203): the answer of `sink/push` is one line of at most 1 MiB (`MAX_LINE` of `framing.rs`, not the one above), and
/// this leaves room for its envelope. 2000 lines of 500 four-byte characters are 4 MB, so [`MAX_LINES`] alone does not keep a result in one line.
pub const MAX_RESULT_BYTES: usize = 768 * 1024;

/// The most response headers a sink may name in `response_headers` (EXT-135).
pub const MAX_RESPONSE_HEADERS: usize = 8;

/// The key of the background task of a push of `addon/sink` (EXT-133, EXT-137).
pub fn push_task_key(addon: &str, sink: &str) -> String {
    format!("{addon}/{sink}-push")
}

/// The key of the background task of "Check the connection" (EXT-140).
pub fn check_task_key(addon: &str, sink: &str) -> String {
    format!("{addon}/{sink}-check")
}

open_enum! {
    /// Who chooses the notes of a sink (EXT-132).
    SinkChoose {
        /// The host, with the publishing rules; the add-on never sees a note that is not chosen.
        PublishRules = "publish_rules",
        /// The whole vault, which the host asks the person about once.
        All = "all",
    }
}

open_enum! {
    /// The form a note's copy has for the sink (EXT-132, EXT-149).
    NoteForm {
        /// The note's Markdown as it is in the vault.
        Markdown = "markdown",
        /// The tree of [`super::doc::Doc`] as JSON, parsed by the host with Shale's own Markdown dialect.
        Blocks = "blocks",
    }
}

open_enum! {
    /// What a sink reads of the plan (EXT-132).
    SinkRead {
        Notes = "notes",
        Files = "files",
    }
}

open_enum! {
    /// The kinds of login a sink takes; the host adds it to `http/request` (EXT-135).
    SinkLogin {
        Basic = "basic",
        Bearer = "bearer",
        Cookie = "cookie",
    }
}

impl SinkLogin {
    /// The settings field that holds the secret of this login, in the keyring only: `password` of `basic`, `token` of `bearer` and
    /// `cookie` of `cookie` (EXT-135). The user name of `basic` is the field `user`.
    pub fn secret_field(&self) -> &'static str {
        match self {
            SinkLogin::Basic => "password",
            SinkLogin::Bearer => "token",
            SinkLogin::Cookie | SinkLogin::Other(_) => "cookie",
        }
    }
}

open_enum! {
    /// What a sink leaves in its output folder for the host to take (EXT-138).
    SinkWriteBack {
        State = "state",
        Status = "status",
    }
}

open_enum! {
    /// What a run does (EXT-133): `files` writes what it would send into the output folder and reads no network.
    SinkMode {
        Push = "push",
        Files = "files",
    }
}

open_enum! {
    /// The kind of a plan entry (EXT-134).
    EntryKind {
        Note = "note",
        File = "file",
        /// A picture the host drew for a block of a note (a formula, a drawing, a mermaid diagram).
        Render = "render",
    }
}

open_enum! {
    /// How a push ended (EXT-137); the exit codes of the command are 0, 3, 1 and 4.
    SinkOutcome {
        Done = "done",
        Partly = "partly",
        Failed = "failed",
        /// No stored credential, a refused login or an ended session.
        Auth = "auth",
    }
}

impl SinkOutcome {
    /// The exit code of `shale push` (EXT-133, EXT-137); a name this version does not know is a failure.
    pub fn exit_code(&self) -> i32 {
        match self {
            SinkOutcome::Done => 0,
            SinkOutcome::Partly => 3,
            SinkOutcome::Auth => 4,
            SinkOutcome::Failed | SinkOutcome::Other(_) => 1,
        }
    }
}

open_enum! {
    /// The level of a line of a result (EXT-137).
    LineLevel {
        Info = "info",
        Warn = "warn",
        Error = "error",
    }
}

/// The smaller limits a sink asks for (EXT-132, EXT-134); each is capped by the host's.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkLimits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_bytes: Option<u64>,
}

impl SinkLimits {
    /// The largest note and file of a plan for this sink: the sink's own limit, never above the host's.
    pub fn effective(&self) -> (u64, u64) {
        (self.note_bytes.map_or(MAX_NOTE_BYTES, |n| n.min(MAX_NOTE_BYTES)), self.file_bytes.map_or(MAX_FILE_BYTES, |n| n.min(MAX_FILE_BYTES)))
    }
}

/// One `[[sinks]]` entry of the manifest (EXT-132).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SinkDecl {
    /// Part of the key `<addon-id>/<id>`.
    pub id: String,
    /// The title of the section on Settings, plain text.
    pub name: String,
    /// The text of the button, the palette entry and the menu entry.
    pub push_label: String,
    /// A JSON schema of the vault settings of the sink, kept below `sinks.<addon-id>.<id>` (EXT-089). A property marked `"secret": true`
    /// goes to the keyring; one marked `"net_origin": true` is the origin the sink may talk to (EXT-135).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_schema: Option<Value>,
    #[serde(default = "default_choose")]
    pub choose: SinkChoose,
    /// The name of the note's own choosing property (XWIKI-001); none by default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note_property: Option<String>,
    #[serde(default)]
    pub reads: Vec<SinkRead>,
    #[serde(default)]
    pub limits: SinkLimits,
    #[serde(default)]
    pub credentials: Vec<SinkLogin>,
    #[serde(default)]
    pub writes_back: Vec<SinkWriteBack>,
    /// The form of a note entry's copy: Markdown (the default) or the document tree (EXT-149).
    #[serde(default = "default_form")]
    pub note_form: NoteForm,
    /// The front-matter keys the sink reads as page options; the host hands them typed and checked in the tree's `properties` (EXT-149).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub page_keys: Vec<String>,
    /// The alias of `shale publish <alias>` and `shale export <alias> <out>` (EXT-133).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli_alias: Option<String>,
    /// The response headers of the target's own that the host hands the helper besides the usual ones (EXT-135): at most 8, names that start with `X` (a
    /// token or a user the target names in a header), never `Set-Cookie`. The host passes only these.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub response_headers: Vec<String>,
    /// The sink gives the host description lines to draw under its settings: the host asks `sink/describe` (EXT-150). An older host ignores it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub describe: bool,
    /// The sink answers `sink/review` (EXT-328): the host asks it for a review before a push and draws the window of XWIKI-179. An older host ignores it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review: bool,
    /// Where the sink's home folders are in its settings (EXT-152): a plain key (`"home"`) or the key of a field of the rows of a list
    /// (`"homes[].home"`). The host's plan and the marks of the file list then hold the notes of the union of those folders; none or an empty
    /// folder is the whole vault. Absent: the host reads the plain key `home` for the marks and does not narrow the plan (an older host ignores it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_keys: Option<String>,
}

fn default_form() -> NoteForm {
    NoteForm::Markdown
}

fn default_choose() -> SinkChoose {
    SinkChoose::PublishRules
}

impl SinkDecl {
    /// The key of the sink: `<addon-id>/<id>` (EXT-043).
    pub fn key(&self, addon: &str) -> String {
        format!("{addon}/{}", self.id)
    }

    /// `home_keys` as (the list's property, the field of its rows), or (none, the plain key) (EXT-152).
    pub fn home_key_parts(&self) -> Option<(Option<&str>, &str)> {
        let keys = self.home_keys.as_deref()?;
        Some(match keys.split_once("[].") {
            Some((list, field)) => (Some(list), field),
            None => (None, keys),
        })
    }

    /// The names of the settings properties marked `"secret": true`.
    pub fn secret_fields(&self) -> Vec<String> {
        self.properties_marked("secret")
    }

    /// The name of the settings property marked `"net_origin": true`.
    pub fn net_origin_field(&self) -> Option<String> {
        self.properties_marked("net_origin").into_iter().next()
    }

    fn properties_marked(&self, mark: &str) -> Vec<String> {
        let Some(props) = self.settings_schema.as_ref().and_then(|s| s.get("properties")).and_then(Value::as_object) else { return Vec::new() };
        let mut names: Vec<String> = props.iter().filter(|(_, p)| p.get(mark).and_then(Value::as_bool) == Some(true)).map(|(n, _)| n.clone()).collect();
        names.sort();
        names
    }
}

fn plain_id(field: &str, id: &str) -> Result<(), ValidationError> {
    check_id(field, id)?;
    if id.len() > 64 || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_') || id.starts_with(['-', '_']) {
        return Err(fail(field, format!("{id:?} may only have a-z, 0-9, - and _")));
    }
    Ok(())
}

fn label(field: &str, text: &str) -> Result<(), ValidationError> {
    if text.trim().is_empty() || text.chars().count() > MAX_SINK_LABEL || text.chars().any(char::is_control) {
        return Err(fail(field, format!("is empty, has a control character or is longer than {MAX_SINK_LABEL} characters")));
    }
    Ok(())
}

impl Validate for SinkDecl {
    fn validate(&self) -> Result<(), ValidationError> {
        plain_id("sink.id", &self.id)?;
        label("sink.name", &self.name)?;
        label("sink.push_label", &self.push_label)?;
        if let SinkChoose::Other(c) = &self.choose {
            return Err(fail("sink.choose", format!("{c:?} is not a way of choosing that this version knows")));
        }
        if let Some(p) = &self.note_property {
            check_key("sink.note_property", p)?;
        }
        if let Some(a) = &self.cli_alias {
            plain_id("sink.cli_alias", a)?;
        }
        check_len("sink.reads", self.reads.len(), MAX_SMALL_LIST)?;
        if let Some(SinkRead::Other(r)) = self.reads.iter().find(|r| matches!(r, SinkRead::Other(_))) {
            return Err(fail("sink.reads", format!("{r:?} is not something a sink reads")));
        }
        if let Some(SinkLogin::Other(r)) = self.credentials.iter().find(|r| matches!(r, SinkLogin::Other(_))) {
            return Err(fail("sink.credentials", format!("{r:?} is not a kind of login")));
        }
        if let Some(SinkWriteBack::Other(r)) = self.writes_back.iter().find(|r| matches!(r, SinkWriteBack::Other(_))) {
            return Err(fail("sink.writes_back", format!("{r:?} is not something a sink writes back")));
        }
        if let NoteForm::Other(f) = &self.note_form {
            return Err(fail("sink.note_form", format!("{f:?} is not a form of a note that this version knows")));
        }
        check_len("sink.response_headers", self.response_headers.len(), MAX_RESPONSE_HEADERS)?;
        for h in &self.response_headers {
            if h.len() > 64 || !h.starts_with(['x', 'X']) || !h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                return Err(fail("sink.response_headers", format!("{h:?} is not the name of a header of the target's own: it starts with X and has letters, digits and - only")));
            }
        }
        check_len("sink.page_keys", self.page_keys.len(), 32)?;
        self.page_keys.iter().try_for_each(|k| check_key("sink.page_keys", k))?;
        if self.limits.note_bytes == Some(0) || self.limits.file_bytes == Some(0) {
            return Err(fail("sink.limits", "a limit of 0 bytes leaves nothing to send"));
        }
        self.check_schema()?;
        self.check_home_keys()
    }
}

impl SinkDecl {
    /// `home_keys` names a text of the settings, or a text field of the rows of a list there (EXT-152).
    fn check_home_keys(&self) -> Result<(), ValidationError> {
        let Some((list, field)) = self.home_key_parts() else { return Ok(()) };
        let what = "sink.home_keys";
        let prop = |schema: &Value, name: &str| -> Option<Value> { schema.get("properties").and_then(|p| p.get(name)).cloned() };
        let is_text = |p: &Option<Value>| p.as_ref().and_then(|p| p.get("type")).and_then(Value::as_str) == Some("string");
        let Some(schema) = &self.settings_schema else { return Err(fail(what, "needs the settings_schema it points into")) };
        match list {
            None => {
                check_key(what, field)?;
                if !is_text(&prop(schema, field)) {
                    return Err(fail(what, format!("{field:?} is not a text property of the settings")));
                }
            }
            Some(list) => {
                check_key(what, list)?;
                check_key(what, field)?;
                let listed = prop(schema, list).filter(|p| p.get("type").and_then(Value::as_str) == Some("array"));
                let item = listed.as_ref().and_then(|p| p.get("items")).and_then(|i| prop(i, field));
                if !is_text(&item) {
                    return Err(fail(what, format!("{list}[].{field} is not a text field of the rows of a list property of the settings")));
                }
            }
        }
        Ok(())
    }
}

impl SinkDecl {
    /// The schema is an object with `properties`; a `secret` or `net_origin` property is a string (EXT-132, EXT-135), there is at most one
    /// `net_origin`, and a sink with logins has a secret field for them.
    fn check_schema(&self) -> Result<(), ValidationError> {
        let Some(schema) = &self.settings_schema else {
            if self.credentials.is_empty() {
                return Ok(());
            }
            return Err(fail("sink.settings_schema", "is needed for the logins of the sink"));
        };
        let props = schema.get("properties").and_then(Value::as_object).ok_or_else(|| fail("sink.settings_schema", "has no properties"))?;
        check_len("sink.settings_schema", props.len(), MAX_SMALL_LIST)?;
        for (name, p) in props {
            check_key("sink.settings_schema.properties", name)?;
            for mark in ["secret", "net_origin"] {
                match p.get(mark) {
                    None | Some(Value::Bool(false)) => {}
                    Some(Value::Bool(true)) if p.get("type").and_then(Value::as_str) == Some("string") => {}
                    Some(Value::Bool(true)) => return Err(fail(&format!("sink.settings_schema.{name}"), format!("is marked {mark} but is not a string"))),
                    Some(_) => return Err(fail(&format!("sink.settings_schema.{name}"), format!("{mark} is not true or false"))),
                }
            }
            if p.get("secret").and_then(Value::as_bool) == Some(true) && p.get("default").is_some_and(|d| d.as_str() != Some("")) {
                return Err(fail(&format!("sink.settings_schema.{name}"), "a secret field has no default"));
            }
            if name == "cookie" {
                check_cookie_texts(p)?;
            }
        }
        if self.properties_marked("net_origin").len() > 1 {
            return Err(fail("sink.settings_schema", "has more than one net_origin field"));
        }
        let secrets = self.secret_fields();
        for login in &self.credentials {
            if !secrets.iter().any(|f| f == login.secret_field()) {
                return Err(fail("sink.settings_schema", format!("needs a secret field named {} for the {} login of the sink", login.secret_field(), login.as_str())));
            }
        }
        Ok(())
    }
}

/// The two texts that the `cookie` property may carry for the host's "Update cookie" dialog (EXT-140, #1174): `bare_name` is the name of a cookie (the
/// characters of an RFC 6265 token, at most 64), `paste_help` is plain text of at most 300 characters with no control character and no markup.
fn check_cookie_texts(p: &Value) -> Result<(), ValidationError> {
    let token = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
    if let Some(v) = p.get("bare_name") {
        if !v.as_str().is_some_and(|n| !n.is_empty() && n.len() <= 64 && n.chars().all(token)) {
            return Err(fail("sink.settings_schema.cookie.bare_name", "is not the name of a cookie: letters, digits and !#$%&'*+-.^_`|~, at most 64 characters"));
        }
    }
    if let Some(v) = p.get("paste_help") {
        if !v.as_str().is_some_and(|t| !t.trim().is_empty() && t.chars().count() <= 300 && !t.chars().any(|c| c.is_control() || c == '<' || c == '>')) {
            return Err(fail("sink.settings_schema.cookie.paste_help", "is not plain text of at most 300 characters without control characters, < or >"));
        }
    }
    Ok(())
}

/// Checks the `[[sinks]]` of a manifest: each valid, ids unique, a `cli_alias` unique (EXT-132).
pub fn check_sinks(sinks: &[SinkDecl]) -> Result<(), ValidationError> {
    check_len("manifest.sinks", sinks.len(), MAX_SMALL_LIST)?;
    for (i, s) in sinks.iter().enumerate() {
        s.validate()?;
        if sinks[..i].iter().any(|o| o.id == s.id) {
            return Err(fail("sink.id", format!("{:?} is declared twice", s.id)));
        }
        if s.cli_alias.is_some() && sinks[..i].iter().any(|o| o.cli_alias == s.cli_alias) {
            return Err(fail("sink.cli_alias", "is used by another sink"));
        }
    }
    Ok(())
}

/// The params of `sink/check` (EXT-140): the sink's settings, every secret as `{"stored": true}`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SinkCheck {
    pub sink: String,
    /// The name of the vault's folder, for a default the sink may use (EXT-134).
    #[serde(default)]
    pub vault_name: String,
    #[serde(default)]
    pub settings: Value,
}

/// The answer of `sink/check`: one line the host shows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkChecked {
    #[serde(default)]
    pub ok: bool,
    #[serde(default)]
    pub text: String,
}

/// The first note the publishing rules choose within the sink's home folder: its plan key and its title (EXT-150).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DescribeSample {
    pub key: String,
    pub title: String,
}

/// The params of `sink/describe` (EXT-150): the settings as typed now (every secret only as `{"stored": bool}`, EXT-094) and the sample note.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SinkDescribe {
    pub sink: String,
    /// The name of the vault's folder, for a default the sink may use (EXT-134).
    #[serde(default)]
    pub vault_name: String,
    #[serde(default)]
    pub settings: Value,
    /// The first chosen note within the sink's `home`, or none.
    #[serde(default)]
    pub sample: Option<DescribeSample>,
}

/// The answer of `sink/describe`: plain lines for the host to draw. Every text is the add-on's (`remote_text`): [`SinkDescribed::cleaned`] makes it safe.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkDescribed {
    #[serde(default)]
    pub lines: Vec<String>,
}

impl SinkDescribed {
    /// The lines as the host draws them (EXT-150): control characters and the markup characters `<` and `>` dropped, each line cut at 200
    /// characters, a line left empty dropped, at most 3 lines.
    pub fn cleaned(self) -> Vec<String> {
        self.lines.iter().map(|l| l.chars().filter(|c| !c.is_control() && !matches!(c, '<' | '>')).take(MAX_DESCRIBE_LINE).collect::<String>().trim().to_string()).filter(|l| !l.is_empty()).take(MAX_DESCRIBE_LINES).collect()
    }
}

/// The params of `sink/push` (EXT-134). The plan is not in it: the helper reads it with `sink/entries`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SinkPush {
    pub run: String,
    /// The id of the sink; it is also the `account` the helper names in `http/request`, for the address and the login of the sink's
    /// settings (EXT-135).
    pub sink: String,
    /// The name of the vault's folder (EXT-134): a sink that wants a default name for its target may use it; it holds no path.
    #[serde(default)]
    pub vault_name: String,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default = "default_mode")]
    pub mode: SinkMode,
    /// The sink's settings; a `secret` field is `{"stored": true}`, never the value (EXT-094).
    #[serde(default)]
    pub settings: Value,
    /// The run's input folder, read-only (empty at the start); entries are copied into it by `sink/open`.
    pub input: String,
    /// The state file of the earlier runs (EXT-138), read-only; empty when there is none.
    #[serde(default)]
    pub state: String,
    /// The run's output folder, writable: the helper leaves `state.json` and `status.json` here (EXT-138).
    #[serde(default)]
    pub output: String,
    /// How many entries the plan has.
    #[serde(default)]
    pub total: u64,
    /// A push of only some notes (EXT-151): the keys of the **note** entries of the plan to write. Absent, it is the full push. The plan is the
    /// whole one all the same, so links and includes resolve as in a full push.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only: Option<Vec<String>>,
    /// The notes that carry the sink's `note_property` but lie outside every home folder (EXT-156): the key and the hash of each, never the
    /// content, and they are not in the plan, so `sink/open` never serves them. Only for a sink with `home_keys`; at most [`MAX_OUTSIDE`], the first
    /// ones by key. An older helper ignores the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside: Vec<SinkOutside>,
    /// There were more notes outside the homes than `outside` holds (EXT-156).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside_truncated: bool,
    /// The pages the person confirmed to overwrite, as they were shown in a review (EXT-329, XWIKI-183): only these refused pages may be written, and only when the
    /// page is still exactly what was shown. Absent: nothing is overwritten. An older helper ignores the field and refuses as always; the host sends it only when
    /// both sides list `sink-review`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overwrite: Vec<SinkOverwrite>,
    /// The files a note of the plan still shows but that the host holds back because a private note that is not sent links them too (EXT-200, ADDON-044):
    /// per note its key and the keys of those files. They are no entries of the plan, so `sink/open` never serves them; a helper that took a file for gone
    /// from the page because the page no longer names it must not delete it from the target when it is listed here. Only notes of the plan; at most
    /// [`MAX_HELD`] notes, [`MAX_HELD_FILES`] keys and [`MAX_HELD_BYTES`] bytes of JSON (the host refuses a push that would need more, so a list is never cut). An older helper ignores the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held_back: Vec<SinkHeld>,
    /// The notes that exist and are chosen, or carry the sink's note property outside the home folders, but that the host does **not send in this run** (EXT-204, #1470): the gate
    /// refuses them (a marker of a version without its partner, a comment that never closes), or they are over the size limit. They are no entries of the plan, so a helper
    /// that finds a page of its state whose note is not in the plan must not call that note **gone** when its key is here: the page stays as it was. Keys only, in the order of the
    /// keys, at most [`MAX_LEFT_OUT`] and [`MAX_LEFT_OUT_BYTES`] bytes of JSON (arithmetic at [`MAX_LEFT_OUT_BYTES`]); more are `left_out_truncated`. An older helper ignores the field.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
    /// There were more such notes than `left_out` holds: a page whose note is not in the plan and not in the list may be gone or may be left out (EXT-204).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left_out_truncated: bool,
}

/// The files of one note of the plan that the host holds back (EXT-200): the note's key and the keys of the files, in the order of the keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkHeld {
    pub note: String,
    pub files: Vec<String>,
}

/// A note outside every home folder that carries the sink's note property (EXT-156): its key and the hash the plan would give it (of the file, or
/// of its tree for `note_form = "blocks"`), so a helper can tell a note that moved out of the home from one that is gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkOutside {
    pub key: String,
    pub sha256: String,
}

/// Checks the keys of an `only` (EXT-151): at most [`MAX_ONLY`] of them and none twice; whether each is a note entry of the plan is the host's to
/// check against the plan.
pub fn check_only(only: &[String]) -> Result<(), String> {
    if only.len() > MAX_ONLY {
        return Err(format!("only: {} notes are more than the {MAX_ONLY} one push takes", only.len()));
    }
    let mut seen = std::collections::HashSet::new();
    match only.iter().find(|k| !seen.insert(k.as_str())) {
        Some(twice) => Err(format!("only: {twice} is named twice")),
        None => Ok(()),
    }
}

fn default_mode() -> SinkMode {
    SinkMode::Push
}

/// One entry of the plan (EXT-134). `key` is the vault-relative path with `/`; a `render` entry has the key of the note it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkEntry {
    pub key: String,
    pub kind: EntryKind,
    pub size: u64,
    pub sha256: String,
    #[serde(default)]
    pub title: String,
    /// A `render` entry: the index of the block in the note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<u32>,
    /// A `render` entry: the hash of the block's source text, so the helper can tell that the picture still fits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sha256: Option<String>,
    /// A `render` entry: `svg` or `png`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

fn hex64(field: &str, s: &str) -> Result<(), ValidationError> {
    if s.len() != 64 || !s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        return Err(fail(field, "is not 64 lowercase hex digits"));
    }
    Ok(())
}

/// A key of the plan: a vault-relative path with `/` (EXT-134).
fn check_plan_key(field: &str, key: &str) -> Result<(), ValidationError> {
    check_text(field, key, MAX_TEXT)?;
    if key.is_empty() || key.starts_with('/') || key.contains(['\\', '\0']) || key.split('/').any(|s| s.is_empty() || s == "..") {
        return Err(fail(field, "is not a vault-relative path with /"));
    }
    Ok(())
}

/// A key of the `held_back` list: only what a helper needs to compare it with a name, so it is not stricter than the host's plan, which does not check an entry's key
/// either. A file whose name has a backslash (allowed on Linux) is a plan entry as an ordinary file, and the push must not fail because it is held back (EXT-200).
fn check_held_key(field: &str, key: &str) -> Result<(), ValidationError> {
    check_text(field, key, MAX_TEXT)?;
    if key.is_empty() || key.contains('\0') {
        return Err(fail(field, "is empty or has a NUL"));
    }
    Ok(())
}

impl Validate for SinkEntry {
    fn validate(&self) -> Result<(), ValidationError> {
        check_plan_key("entry.key", &self.key)?;
        if let EntryKind::Other(k) = &self.kind {
            return Err(fail("entry.kind", format!("{k:?} is not a kind of entry")));
        }
        hex64("entry.sha256", &self.sha256)?;
        check_text("entry.title", &self.title, MAX_TEXT)?;
        let render = self.kind == EntryKind::Render;
        let has = [self.block.is_some(), self.source_sha256.is_some(), self.format.is_some()];
        if has.iter().any(|h| *h != render) {
            return Err(fail("entry.block", "a render entry needs block, source_sha256 and format, and no other entry has them"));
        }
        if let Some(s) = &self.source_sha256 {
            hex64("entry.source_sha256", s)?;
        }
        if let Some(f) = &self.format {
            if f != "svg" && f != "png" {
                return Err(fail("entry.format", "is not svg or png"));
            }
        }
        Ok(())
    }
}

/// The params of `sink/entries`: the page that starts at `offset` (EXT-134).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkEntriesParams {
    pub run: String,
    #[serde(default)]
    pub offset: u64,
}

/// One page of the plan: at most [`PLAN_PAGE`] entries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkEntriesPage {
    pub entries: Vec<SinkEntry>,
    #[serde(default)]
    pub total: u64,
}

/// The params of `sink/open`: copy the entry `key` (a `render` entry: its `block`) into the input folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkOpen {
    pub run: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<u32>,
}

/// The answer of `sink/open`: where the copy is, below the input folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkOpened {
    pub spool_path: String,
}

/// One count of a result (EXT-137).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkCount {
    pub label: String,
    pub n: u64,
}

/// One line of a result (EXT-137): a page that was refused or failed with its reason, a warning, a page that stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkLine {
    pub level: LineLevel,
    /// The key of the entry the line is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    pub text: String,
    /// Shown as text and opened only on a click, and only https.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

/// The answer of `sink/push` (EXT-137). Every text is the add-on's (`remote_text`): [`SinkResult::cleaned`] makes it safe to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkResult {
    pub outcome: SinkOutcome,
    #[serde(default)]
    pub counts: Vec<SinkCount>,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub lines: Vec<SinkLine>,
    /// The keys of the notes whose confirmed overwrite was **not** written because the page is no longer what was shown (EXT-329): the host shows them again.
    /// An older host ignores it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stale: Vec<String>,
}

fn plain(text: &str, max: usize) -> String {
    let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.chars().take(max).collect::<String>().trim().to_string()
}

impl SinkResult {
    /// The result as the host shows it (EXT-137): the lists and texts cut at their limits, control characters made plain, an unknown
    /// level a warning, and a `url` that is not https (or `http://` of this computer) dropped. Too many lines, or too many bytes of them, are not cut in list
    /// order: the errors are kept before the warnings before the rest, and a first line says how many are left out (EXT-203). Cleaning a cleaned result changes nothing.
    pub fn cleaned(mut self) -> SinkResult {
        self.counts.truncate(MAX_COUNTS);
        for c in &mut self.counts {
            c.label = plain(&c.label, MAX_COUNT_LABEL);
        }
        self.summary = plain(&self.summary, MAX_LINE);
        self.stale = cut_stale(std::mem::take(&mut self.stale));
        for l in &mut self.lines {
            l.text = plain(&l.text, MAX_LINE);
            l.entry = l.entry.take().map(|e| plain(&e, MAX_LINE)).filter(|e| !e.is_empty());
            l.url = l.url.take().filter(|u| shown_url(u));
            if let LineLevel::Other(_) = l.level {
                l.level = LineLevel::Warn;
            }
        }
        self.fit_lines();
        self
    }

    /// EXT-203: the lines within [`MAX_LINES`] lines and, with the rest of the result, [`MAX_RESULT_BYTES`] bytes of JSON (each line measured once, a comma
    /// counted for each, so the sum is at most one byte over). What fits stays as it is. Otherwise the first lines of the errors, then of the warnings, then of
    /// the rest are kept, up to the first one that does not fit, in their old order, and a line first in the list says how many are left out.
    fn fit_lines(&mut self) {
        let costs: Vec<usize> = self.lines.iter().map(|l| json_len(l).saturating_add(1)).collect();
        let bare = SinkResult { outcome: self.outcome.clone(), counts: self.counts.clone(), summary: self.summary.clone(), lines: Vec::new(), stale: self.stale.clone() };
        let room = MAX_RESULT_BYTES.saturating_sub(json_len(&bare));
        if self.lines.len() <= MAX_LINES && costs.iter().fold(0usize, |sum, c| sum.saturating_add(*c)) <= room {
            return;
        }
        let worst = Left { errors: usize::MAX, warnings: usize::MAX, others: usize::MAX };
        let (mut bytes, mut kept) = (json_len(&worst.line()).saturating_add(1), 0usize);
        let mut keep = vec![false; self.lines.len()];
        let mut order: Vec<usize> = (0..self.lines.len()).collect();
        order.sort_by_key(|i| Left::rank(&self.lines[*i].level));
        for i in order {
            if kept + 1 >= MAX_LINES || bytes.saturating_add(costs[i]) > room {
                break;
            }
            (keep[i], kept, bytes) = (true, kept + 1, bytes + costs[i]);
        }
        let mut left = Left::default();
        let mut lines = Vec::with_capacity(kept + 1);
        lines.push(left.line());
        for (line, keep) in std::mem::take(&mut self.lines).into_iter().zip(keep) {
            if keep {
                lines.push(line);
            } else {
                left.add(&line.level);
            }
        }
        lines[0] = left.line();
        self.lines = lines;
    }
}

/// The bytes of a value as JSON (measured, not estimated).
fn json_len<T: Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len())
}

/// How many lines of each level a result leaves out (EXT-203).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Left {
    errors: usize,
    warnings: usize,
    others: usize,
}

impl Left {
    /// The order lines are kept in: errors, warnings, the rest.
    fn rank(level: &LineLevel) -> u8 {
        match level {
            LineLevel::Error => 0,
            LineLevel::Warn | LineLevel::Other(_) => 1,
            LineLevel::Info => 2,
        }
    }

    fn add(&mut self, level: &LineLevel) {
        match Self::rank(level) {
            0 => self.errors += 1,
            1 => self.warnings += 1,
            _ => self.others += 1,
        }
    }

    /// The line that says what is missing: an error when errors are, else a warning.
    fn line(self) -> SinkLine {
        let part = |n: usize, one: &str, many: &str| (n > 0).then(|| format!("{n} {}", if n == 1 { one } else { many }));
        let parts: Vec<String> = [part(self.errors, "error", "errors"), part(self.warnings, "warning", "warnings"), part(self.others, "other", "others")].into_iter().flatten().collect();
        let n = self.errors.saturating_add(self.warnings).saturating_add(self.others);
        let (lines, are) = if n == 1 { ("line", "is") } else { ("lines", "are") };
        let level = if self.errors > 0 { LineLevel::Error } else { LineLevel::Warn };
        SinkLine { level, entry: None, text: format!("{n} more {lines} {are} not shown: {}", parts.join(", ")), url: None }
    }
}

/// Whether a `url` of a result may be shown (EXT-137): https, or `http://` of this computer, without a user name or password.
pub fn shown_url(url: &str) -> bool {
    if url.len() > 2048 || url.chars().any(|c| c.is_control() || c == ' ') {
        return false;
    }
    let local = ["http://localhost", "http://127.0.0.1", "http://[::1]"].iter().find_map(|p| url.strip_prefix(p).filter(|r| r.is_empty() || r.starts_with([':', '/', '?', '#'])));
    let Some(rest) = url.strip_prefix("https://").or(local) else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    !authority.contains('@')
}

impl Validate for SinkPush {
    fn validate(&self) -> Result<(), ValidationError> {
        check_id("push.run", &self.run)?;
        check_id("push.sink", &self.sink)?;
        check_text("push.input", &self.input, MAX_ID * 4)?;
        if self.total > MAX_PLAN as u64 {
            return Err(fail("push.total", format!("is more than {MAX_PLAN}")));
        }
        if let Some(only) = &self.only {
            check_only(only).map_err(|why| fail("push.only", why))?;
        }
        check_overwrite(&self.overwrite, self.only.as_deref()).map_err(|why| fail("push.overwrite", why))?;
        check_len("outside", self.outside.len(), MAX_OUTSIDE)?;
        check_len("held_back", self.held_back.len(), MAX_HELD)?;
        check_len("held_back.files", self.held_back.iter().map(|h| h.files.len()).sum(), MAX_HELD_FILES)?;
        let bytes = held_json_len(&self.held_back);
        if bytes > MAX_HELD_BYTES {
            return Err(fail("held_back", format!("takes {bytes} bytes as JSON, more than the {MAX_HELD_BYTES} that one line of a push has room for")));
        }
        for held in &self.held_back {
            check_held_key("held_back.note", &held.note)?;
            held.files.iter().try_for_each(|f| check_held_key("held_back.files", f))?;
        }
        check_len("left_out", self.left_out.len(), MAX_LEFT_OUT)?;
        let bytes = json_len(&self.left_out);
        if bytes > MAX_LEFT_OUT_BYTES {
            return Err(fail("left_out", format!("takes {bytes} bytes as JSON, more than the {MAX_LEFT_OUT_BYTES} that one line of a push has room for")));
        }
        self.left_out.iter().try_for_each(|k| check_held_key("left_out", k))?;
        Ok(())
    }
}

impl Validate for SinkEntriesPage {
    fn validate(&self) -> Result<(), ValidationError> {
        check_len("entries", self.entries.len(), PLAN_PAGE)?;
        self.entries.iter().try_for_each(Validate::validate)
    }
}

#[cfg(test)]
#[path = "sink_tests.rs"]
mod tests;
