//! What differs between Gitea's and Forgejo's JSON and GitHub's (FRG-160, FRG-164, FRG-165): the shape of a run (Forgejo and Gitea word it differently, and Forgejo 15 and 17
//! differ in the dates), the state of a commit status, the address of a status (a path on the forge), the version a forge reports and what Shale supports of it. Issues, pull
//! requests, comments, commits and repositories read the same as GitHub's and go through `github::map`, so the hostile-text rules of `sanitize` are the same for every kind.

use crate::parse::text;
use crate::sanitize;
use serde_json::Value;
use shale_source_protocol::{ForgeCiState, ForgeJob, ForgeKind, ForgeRepo, ForgeRun, MAX_FORGE_LINE, MAX_FORGE_TITLE};

/// A pull request listed by the issues endpoint keeps what makes it merged or a draft in a `pull_request` object; the pulls endpoint has it at the top. The shared mapping
/// reads the top, so the two meet there.
pub fn hoist_pull_request(v: &mut Value) {
    let Some(pr) = v.get("pull_request").filter(|p| p.is_object()).cloned() else { return };
    for key in ["merged_at", "draft"] {
        let missing = v.get(key).is_none_or(Value::is_null);
        if let (true, Some(x)) = (missing, pr.get(key)) {
            v[key] = x.clone();
        }
    }
}

/// Whether the element of an issue list is a plain issue: Gitea says `"pull_request": null` for those, where GitHub leaves the key out.
pub fn is_plain_issue(v: &Value) -> bool {
    v.get("pull_request").is_none_or(Value::is_null)
}

/// A repository, with the issues (`open_issues_count`) and the pull requests (`open_pr_counter`) it has open: Gitea and Forgejo give both, and a count the answer
/// does not hold is not known.
pub fn repo(account: &str, v: &Value) -> Result<ForgeRepo, String> {
    let mut repo = crate::github::map::repo(account, v)?;
    repo.open_issues = crate::parse::count_opt(v, "open_issues_count");
    repo.open_pulls = crate::parse::count_opt(v, "open_pr_counter");
    Ok(repo)
}

/// The repository an item of the search belongs to: `repository.full_name`.
pub fn repo_of(v: &Value) -> Option<String> {
    let name = text(v.get("repository").unwrap_or(&Value::Null), "full_name");
    crate::account::repo_name_ok(name).then(|| name.to_string())
}

/// A time that is a real one: Forgejo 15 and Gitea answer the zero time (`1970-01-01…`) for a run that did not start, and Forgejo 17 `null`.
fn real_time(raw: &str) -> String {
    let t = sanitize::time(raw);
    if t.starts_with("1970-01-01") {
        String::new()
    } else {
        t
    }
}

/// The state of a run or a commit status. Forgejo words it in one `status` (`waiting`, `running`, `success`, `failure`, `cancelled`, `skipped`, `blocked`), Gitea in a
/// `status` and, once it is `completed`, a `conclusion`.
pub fn ci_of_status(status: &str, conclusion: &str) -> ForgeCiState {
    match status {
        "success" => ForgeCiState::Success,
        "failure" | "error" | "timed_out" => ForgeCiState::Failure,
        "cancelled" => ForgeCiState::Cancelled,
        "skipped" => ForgeCiState::Skipped,
        "waiting" | "queued" | "blocked" | "pending" | "requested" => ForgeCiState::Pending,
        "running" | "in_progress" => ForgeCiState::Running,
        "completed" => match conclusion {
            "success" | "neutral" => ForgeCiState::Success,
            "failure" | "timed_out" | "action_required" => ForgeCiState::Failure,
            "cancelled" => ForgeCiState::Cancelled,
            "skipped" => ForgeCiState::Skipped,
            _ => ForgeCiState::Unknown,
        },
        _ => ForgeCiState::Unknown,
    }
}

/// The branch a run was for: Gitea's `head_branch`, else the branch in the `path` (`ci.yml@refs/heads/main`), else Forgejo's `prettyref` unless that is a pull request
/// (`#155`).
fn run_branch(v: &Value) -> String {
    let head = sanitize::line(text(v, "head_branch"), MAX_FORGE_LINE);
    if !head.is_empty() {
        return head;
    }
    if let Some(branch) = text(v, "path").split_once("@refs/heads/").map(|(_, b)| b) {
        return sanitize::line(branch, MAX_FORGE_LINE);
    }
    let pretty = text(v, "prettyref");
    if pretty.starts_with('#') {
        String::new()
    } else {
        sanitize::line(pretty, MAX_FORGE_LINE)
    }
}

/// One CI run: Forgejo's `title`, `commit_sha`, `started` and `created`, or Gitea's `display_title`, `head_sha` and `started_at`; the jobs are not in a list of runs.
pub fn run(v: &Value) -> Result<ForgeRun, String> {
    let id = v.get("id").and_then(Value::as_u64).map(|n| n.to_string()).ok_or_else(|| "a run without an id".to_string())?;
    let title = ["title", "display_title", "workflow_id", "path"].iter().map(|k| text(v, k)).find(|t| !t.is_empty()).unwrap_or("");
    let event = ["event", "trigger_event"].iter().map(|k| text(v, k)).find(|t| !t.is_empty()).unwrap_or("");
    let started = ["started", "started_at", "created"].iter().map(|k| real_time(text(v, k))).find(|t| !t.is_empty()).unwrap_or_default();
    let ended = ["stopped", "completed_at"].iter().map(|k| real_time(text(v, k))).find(|t| !t.is_empty()).unwrap_or_default();
    let status = ci_of_status(text(v, "status"), text(v, "conclusion"));
    let sha = ["commit_sha", "head_sha"].iter().map(|k| sanitize::sha(text(v, k))).find(|t| !t.is_empty()).unwrap_or_default();
    Ok(ForgeRun {
        id,
        name: sanitize::line(title, MAX_FORGE_TITLE),
        branch: run_branch(v),
        event: sanitize::line(event, MAX_FORGE_LINE),
        status,
        duration_s: crate::github::map::ran_for(status, &started, &ended),
        started,
        jobs: vec![],
        url: sanitize::url(text(v, "html_url")),
        sha,
    })
}

/// One job of a run: Gitea words it as GitHub does (`status` and, once completed, `conclusion`), Forgejo 17 in one `status`; its page is `html_url`, a path on the forge or a whole
/// address ([`status_url`]).
pub fn job(origin: &str, v: &Value) -> Option<ForgeJob> {
    let name = sanitize::line(text(v, "name"), MAX_FORGE_TITLE);
    (!name.is_empty()).then(|| ForgeJob { id: crate::parse::job_id(v, "id"), name, ci: ci_of_status(text(v, "status"), text(v, "conclusion")), url: status_url(origin, text(v, "html_url")) })
}

/// The jobs of a run from the answer of the jobs address: Gitea 1.27 holds them in `jobs`, Forgejo 17 answers an array. Only the latest attempt of a job counts.
pub fn jobs(origin: &str, answer: &Value) -> Vec<ForgeJob> {
    let list: &[Value] = match answer {
        Value::Array(a) => a,
        other => other.get("jobs").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]),
    };
    let attempt = |v: &Value| v.get("run_attempt").or_else(|| v.get("attempt")).and_then(Value::as_u64).unwrap_or(1);
    crate::github::map::latest_attempts(list, |v| sanitize::line(text(v, "name"), MAX_FORGE_TITLE), attempt, |v| job(origin, v))
}

/// The address of a status: Gitea and Forgejo name the job's page by its path on the forge (`/owner/repo/actions/runs/1/jobs/0`), which is made whole with the forge's
/// address; anything else goes through the check of `sanitize::url`.
pub fn status_url(origin: &str, target: &str) -> String {
    if target.starts_with('/') && !target.starts_with("//") {
        sanitize::url(&format!("{origin}{target}"))
    } else {
        sanitize::url(target)
    }
}

/// The kind of forge a version string says, and its numbers (`17.0.3+gitea-1.22.0` is Forgejo 17.0.3; `1.27.3` is Gitea 1.27.3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub kind: ForgeKind,
    /// The forge's own version without the build part, for words (`17.0.3`).
    pub number: String,
    pub major: u32,
    pub minor: u32,
}

/// The version a forge reports at `/api/v1/version`, or none when the text is no version of Gitea or Forgejo. A Forgejo version carries the Gitea it follows after `+gitea-`
/// (every Forgejo since 7), or says `forgejo`; a Gitea version is plain.
pub fn parse_version(raw: &str) -> Option<Version> {
    let raw = sanitize::line(raw, 80);
    let number = raw.split(['+', '-', ' ']).next().unwrap_or("");
    let mut parts = number.split('.').map(|p| p.parse::<u32>());
    let (major, minor) = (parts.next()?.ok()?, parts.next()?.ok()?);
    if parts.any(|p| p.is_err()) {
        return None;
    }
    let forgejo = raw.contains("+gitea-") || raw.to_ascii_lowercase().contains("forgejo");
    Some(Version { kind: if forgejo { ForgeKind::Forgejo } else { ForgeKind::Gitea }, number: number.to_string(), major, minor })
}

impl Version {
    /// The name for the person: Forgejo or Gitea.
    pub fn family(&self) -> &'static str {
        if self.kind == ForgeKind::Forgejo {
            "Forgejo"
        } else {
            "Gitea"
        }
    }

    /// Whether the version is in the supported matrix (FRG-020): Forgejo 17 (current) and 15 (LTS), Gitea 1.27.
    pub fn supported(&self) -> bool {
        match self.kind {
            ForgeKind::Forgejo => matches!(self.major, 15 | 17),
            _ => (self.major, self.minor) == (1, 27),
        }
    }

    /// The warning for a version outside the matrix, in words (FRG-021): it is read as far as its API allows.
    pub fn warning(&self) -> Option<String> {
        if self.supported() {
            return None;
        }
        let tested = if self.kind == ForgeKind::Forgejo { "Forgejo 17 and the long-term release 15" } else { "Gitea 1.27" };
        Some(format!("Shale is tested with {tested}, not with {} {}: it reads what this version offers and hides a view the version does not have.", self.family(), self.number))
    }
}
