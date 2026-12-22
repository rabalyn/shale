//! Rules for the CI and release workflows (FORGE-025, FORGE-026): what keeps a job that runs project
//! or dependency code away from the credentials, caches and folders of the jobs that publish. The
//! workflows of `.github/workflows` and `.forgejo/workflows` are read as YAML and every rule is
//! checked; `scripts/land.sh` runs this with the other tests. The rules are also run against small
//! workflows that break them, so a rule that stops working is noticed.

use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::Path;

fn get<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    v.get(key)
}

fn jobs(wf: &Value) -> Vec<(String, &Value)> {
    get(wf, "jobs").and_then(Value::as_mapping).map(|m| m.iter().map(|(k, v)| (k.as_str().unwrap_or("").to_string(), v)).collect()).unwrap_or_default()
}

fn steps(job: &Value) -> Vec<&Value> {
    get(job, "steps").and_then(Value::as_sequence).map(|s| s.iter().collect()).unwrap_or_default()
}

fn uses(step: &Value) -> &str {
    get(step, "uses").and_then(Value::as_str).unwrap_or("")
}

fn run(step: &Value) -> &str {
    get(step, "run").and_then(Value::as_str).unwrap_or("")
}

/// `forgejo` workflows run in containers on the owner's runner, the others on GitHub.
/// Returns what is wrong, one line each; `name` is the file name.
fn lint(name: &str, text: &str, forgejo: bool) -> Vec<String> {
    let wf: Value = serde_yaml::from_str(text).unwrap_or_else(|e| panic!("{name} is not YAML: {e}"));
    let mut bad = Vec::new();
    let mut volume_users: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
    for (job_name, job) in jobs(&wf) {
        let at = format!("{name}: job {job_name}");
        let text_of_job = serde_yaml::to_string(job).unwrap();
        for step in steps(job) {
            let u = uses(step);
            // every action is pinned to a commit
            if !u.is_empty() && !u.starts_with("./") {
                let pinned = u.split_once('@').is_some_and(|(_, r)| r.len() == 40 && r.chars().all(|c| c.is_ascii_hexdigit()));
                if !pinned {
                    bad.push(format!("{at}: `{u}` is not pinned to a commit"));
                }
            }
            // a checkout leaves no credential in the work folder, where later steps could read it
            if u.starts_with("actions/checkout@") && get(step, "with").and_then(|w| get(w, "persist-credentials")) != Some(&Value::Bool(false)) {
                bad.push(format!("{at}: a checkout without `persist-credentials: false`"));
            }
            // the release workflow restores no cache: what an earlier run saved must not be built into a release
            if name == "build.yml" && (u.starts_with("Swatinem/rust-cache@") || u.starts_with("actions/cache")) {
                bad.push(format!("{at}: the release workflow restores a cache"));
            }
            // tools are built from a fixed version and their locked dependencies
            for l in run(step).lines().filter(|l| l.contains("cargo install ")) {
                if !l.contains("--locked") || !l.contains("--version ") {
                    bad.push(format!("{at}: `{}` needs --version and --locked", l.trim()));
                }
            }
        }
        let writes = get(job, "permissions").and_then(|p| get(p, "contents")).and_then(Value::as_str) == Some("write");
        let uses_secret = text_of_job.contains("secrets.");
        let runs_cargo = steps(job).iter().any(|s| run(s).lines().any(|l| l.split_whitespace().next() == Some("cargo") || l.contains(" cargo ") || l.contains("$(cargo ")));
        // a job that may write the release (or holds a secret) runs no code of the dependency tree
        if (writes || uses_secret) && runs_cargo {
            bad.push(format!("{at}: runs cargo and holds a write permission or a secret"));
        }
        if writes && steps(job).iter().any(|s| uses(s).starts_with("actions/checkout@") && job_name.contains("upload")) {
            bad.push(format!("{at}: an upload job that checks out the project"));
        }
        if forgejo {
            let image = job.get("container").and_then(|c| get(c, "image")).and_then(Value::as_str).unwrap_or("");
            if !image.is_empty() && !image.contains("@sha256:") {
                bad.push(format!("{at}: the image `{image}` is not pinned by digest"));
            }
            let vols: Vec<&str> = job.get("container").and_then(|c| get(c, "volumes")).and_then(Value::as_sequence).map(|s| s.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            if uses_secret && !vols.is_empty() {
                bad.push(format!("{at}: holds a secret and mounts volumes"));
            }
            for v in vols {
                let host = v.split(':').next().unwrap_or("").to_string();
                volume_users.entry(host).or_default().push((job_name.clone(), v.ends_with(":ro")));
            }
        }
    }
    // a folder of the host that two jobs mount is read-only in all of them (else one job could change what the other runs)
    for (host, users) in volume_users {
        let mut names: Vec<&String> = users.iter().map(|(j, _)| j).collect();
        names.dedup();
        if names.len() > 1 && users.iter().any(|(_, ro)| !ro) {
            bad.push(format!("{name}: {host} is writable and shared by {names:?}"));
        }
    }
    bad
}

fn workflows(dir: &str) -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
    let mut out: Vec<(String, String)> =
        std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "yml")).map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&p).unwrap())).collect();
    out.sort();
    assert!(!out.is_empty(), "no workflows in {dir}");
    out
}

// spec: FORGE-026: a workflow that build.yml calls runs in the release too: it restores a cache only when its
// caller says so, and build.yml says no
#[test]
fn forge_026_a_workflow_called_by_the_release_restores_no_cache() {
    let all = workflows(".github/workflows");
    let text = |n: &str| all.iter().find(|(f, _)| f == n).unwrap_or_else(|| panic!("no {n}")).1.clone();
    let build: Value = serde_yaml::from_str(&text("build.yml")).unwrap();
    let mut called = 0;
    for (name, job) in jobs(&build) {
        let Some(file) = get(job, "uses").and_then(Value::as_str) else { continue };
        called += 1;
        let file = file.strip_prefix("./.github/workflows/").unwrap_or_else(|| panic!("{name}: a local workflow"));
        assert_eq!(get(job, "with").and_then(|w| get(w, "cache")).and_then(Value::as_bool), Some(false), "{name}: build.yml asks for no cache");
        assert!(get(job, "secrets").is_none(), "{name}: no secrets are passed on");
        let wf: Value = serde_yaml::from_str(&text(file)).unwrap();
        for (inner, job) in jobs(&wf) {
            for step in steps(job).into_iter().filter(|s| uses(s).starts_with("Swatinem/rust-cache@") || uses(s).starts_with("actions/cache")) {
                assert_eq!(get(step, "if").and_then(Value::as_str), Some("${{ inputs.cache }}"), "{file}: {inner} restores a cache without being asked");
            }
        }
    }
    assert!(called > 0, "build.yml runs the tests through tests.yml");
}

// spec: FORGE-025, FORGE-026
#[test]
fn forge_024_the_workflows_keep_code_and_credentials_apart() {
    let mut bad = Vec::new();
    for (name, text) in workflows(".github/workflows") {
        bad.extend(lint(&name, &text, false));
    }
    for (name, text) in workflows(".forgejo/workflows") {
        bad.extend(lint(&name, &text, true));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

// spec: FORGE-025: the reporting job holds only the issues token and runs no cargo
#[test]
fn forge_024_the_audit_report_has_its_own_token_and_job() {
    let sec = &workflows(".forgejo/workflows").into_iter().find(|(n, _)| n == "security.yml").unwrap().1;
    let wf: Value = serde_yaml::from_str(sec).unwrap();
    let all = jobs(&wf);
    let find = |n: &str| all.iter().find(|(j, _)| j == n).unwrap_or_else(|| panic!("no job {n}")).1;
    let audit = serde_yaml::to_string(find("audit")).unwrap();
    let report = serde_yaml::to_string(find("report")).unwrap();
    assert!(!audit.contains("secrets."), "the job that runs cargo audit holds no secret");
    assert!(report.contains("secrets.ADVISORY_ISSUES_TOKEN") && !report.contains("MIRROR_DEPLOY_KEY") && !report.contains("cargo"), "{report}");
    assert!(!sec.contains("secrets.MIRROR_DEPLOY_KEY"), "the push token is not used by the security workflow");
}

// spec: FORGE-026: the benchmark job reads and the upload job writes
#[test]
fn forge_025_the_benchmarks_are_built_with_read_access_and_uploaded_by_another_job() {
    let build = &workflows(".github/workflows").into_iter().find(|(n, _)| n == "build.yml").unwrap().1;
    let wf: Value = serde_yaml::from_str(build).unwrap();
    let all = jobs(&wf);
    let perm = |n: &str| all.iter().find(|(j, _)| j == n).and_then(|(_, j)| get(j, "permissions")).and_then(|p| get(p, "contents")).and_then(Value::as_str).map(str::to_string);
    assert_eq!(perm("bench").as_deref(), Some("read"));
    assert_eq!(perm("bench-upload").as_deref(), Some("write"));
    let upload = all.iter().find(|(j, _)| j == "bench-upload").unwrap().1;
    assert!(!steps(upload).iter().any(|s| uses(s).starts_with("actions/checkout@")), "the upload job checks out nothing");
    let bench = all.iter().find(|(j, _)| j == "bench").unwrap().1;
    assert!(!steps(bench).iter().any(|s| run(s).contains("gh release upload")), "the bench job does not write the release");
}

const PIN: &str = "0123456789abcdef0123456789abcdef01234567";
const DIGEST: &str = "@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94";

// spec: FORGE-025, FORGE-026: each rule notices what it is for
#[test]
fn forge_024_every_rule_notices_its_own_breach() {
    let good_forgejo = format!(
        "jobs:\n  a:\n    container:\n      image: rust:1{DIGEST}\n      volumes:\n        - /h/a-reg:/r\n    steps:\n      - run: cargo install t --version 1 --locked\n  b:\n    container:\n      image: rust:1{DIGEST}\n      volumes:\n        - /h/b-reg:/r\n    steps:\n      - run: echo hi\n"
    );
    assert_eq!(lint("ci.yml", &good_forgejo, true), Vec::<String>::new());
    let shared = good_forgejo.replace("/h/b-reg", "/h/a-reg");
    assert!(lint("ci.yml", &shared, true).iter().any(|l| l.contains("writable and shared")));
    let one_writer = shared.replacen("/h/a-reg:/r\n", "/h/a-reg:/r:ro\n", 1);
    assert!(lint("ci.yml", &one_writer, true).iter().any(|l| l.contains("writable and shared")), "one writer is enough");
    let all_ro = shared.replace("/h/a-reg:/r\n", "/h/a-reg:/r:ro\n");
    assert_eq!(lint("ci.yml", &all_ro, true), Vec::<String>::new(), "read-only everywhere is fine");
    assert!(lint("ci.yml", &good_forgejo.replace(DIGEST, ""), true).iter().any(|l| l.contains("not pinned by digest")));
    assert!(lint("ci.yml", &good_forgejo.replace(" --locked", ""), true).iter().any(|l| l.contains("--version and --locked")));
    assert!(lint("ci.yml", &good_forgejo.replace("--version 1 ", ""), true).iter().any(|l| l.contains("--version and --locked")));
    let secret_with_volume = good_forgejo.replace("- run: echo hi", "- run: echo hi\n        env:\n          T: ${{ secrets.X }}");
    assert!(lint("ci.yml", &secret_with_volume, true).iter().any(|l| l.contains("secret and mounts volumes")));
    let secret_with_cargo = "jobs:\n  r:\n    steps:\n      - run: cargo build\n        env:\n          T: ${{ secrets.X }}\n";
    assert!(lint("s.yml", secret_with_cargo, true).iter().any(|l| l.contains("runs cargo")));

    let gh = format!("jobs:\n  j:\n    permissions:\n      contents: read\n    steps:\n      - uses: actions/checkout@{PIN}\n        with:\n          persist-credentials: false\n");
    assert_eq!(lint("build.yml", &gh, false), Vec::<String>::new());
    assert!(lint("build.yml", &gh.replace("persist-credentials: false", "fetch-depth: 1"), false).iter().any(|l| l.contains("persist-credentials")));
    assert!(lint("build.yml", &gh.replace(PIN, "v4"), false).iter().any(|l| l.contains("not pinned to a commit")));
    let cached = format!("{gh}      - uses: Swatinem/rust-cache@{PIN}\n");
    assert!(lint("build.yml", &cached, false).iter().any(|l| l.contains("restores a cache")));
    assert_eq!(lint("main-check.yml", &cached, false), Vec::<String>::new(), "the check workflow may keep a cache");
    let writer = gh.replace("contents: read", "contents: write").replace("steps:", "steps:\n      - run: cargo build --locked");
    assert!(lint("build.yml", &writer, false).iter().any(|l| l.contains("runs cargo")));
}

/// Runs `scripts/check-vendor.sh` for the folder `root` (which holds `vendor/`).
#[cfg(unix)]
fn check_vendor(args: &[&str], root: &Path) -> (bool, String) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/check-vendor.sh");
    let out = std::process::Command::new("sh").arg(script).args(args).arg(root).output().expect("sh runs");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

// spec: FORGE-029, BUILD-060, BUILD-061, BUILD-062, BUILD-063, BUILD-065
#[cfg(unix)]
#[test]
fn forge_028_vendor_matches_its_checksums() {
    let (ok, text) = check_vendor(&[], Path::new(env!("CARGO_MANIFEST_DIR")));
    assert!(ok, "{text}");
}

// spec: FORGE-029
#[cfg(unix)]
#[test]
fn forge_028_a_changed_added_or_removed_vendor_file_is_noticed() {
    let dir = test_dir::TestDir::new("vendor-check");
    let root: &Path = &dir;
    std::fs::create_dir_all(root.join("vendor/a-1.0.0/src")).unwrap();
    std::fs::write(root.join("vendor/a-1.0.0/Cargo.toml"), "one").unwrap();
    std::fs::write(root.join("vendor/a-1.0.0/src/lib.rs"), "two").unwrap();
    assert!(!check_vendor(&[], root).0, "no CHECKSUMS file yet");
    let (ok, text) = check_vendor(&["--update"], root);
    assert!(ok, "{text}");
    assert!(check_vendor(&[], root).0);
    std::fs::write(root.join("vendor/a-1.0.0/src/lib.rs"), "changed").unwrap();
    assert!(!check_vendor(&[], root).0, "a changed file");
    check_vendor(&["--update"], root);
    std::fs::write(root.join("vendor/a-1.0.0/src/extra.rs"), "new").unwrap();
    let (ok, text) = check_vendor(&[], root);
    assert!(!ok && text.contains("extra.rs"), "an added file: {text}");
    std::fs::remove_file(root.join("vendor/a-1.0.0/src/extra.rs")).unwrap();
    std::fs::remove_file(root.join("vendor/a-1.0.0/Cargo.toml")).unwrap();
    assert!(!check_vendor(&[], root).0, "a removed file");
}

// spec: FORGE-030
#[test]
fn forge_029_no_script_in_the_root_bypasses_the_release_gate() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for gone in ["make-release.sh", "publish-to-github.sh"] {
        assert!(!root.join(gone).exists(), "{gone} in the root pushes around the gate: use scripts/make-tag.sh and scripts/make-release.sh");
    }
}

fn codeql_workflow() -> Value {
    serde_yaml::from_str(&workflows(".github/workflows").into_iter().find(|(n, _)| n == "codeql.yml").expect("codeql.yml").1).unwrap()
}

// spec: BUILD-058: the shipped languages (actions, javascript-typescript, rust), the categories of the default setup, no tests (the Rust extractor reads no `cfg(test)`),
// least permissions, and no artifact, so findings stay private
#[test]
fn build_058_codeql_scans_the_shipped_languages_without_tests_and_keeps_findings_private() {
    let wf = codeql_workflow();
    // YAML 1.1 would read the key `on` as a boolean; serde_yaml keeps the string, but accept both
    let on = get(&wf, "on").or_else(|| wf.as_mapping().and_then(|m| m.iter().find(|(k, _)| k.as_bool() == Some(true)).map(|(_, v)| v))).expect("the triggers");
    assert_eq!(get(on, "push").and_then(|p| get(p, "branches")).and_then(Value::as_sequence).map(|b| b.iter().filter_map(Value::as_str).collect::<Vec<_>>()), Some(vec!["main"]), "a push of main only");
    assert!(get(on, "schedule").is_some() && get(on, "workflow_dispatch").is_some(), "weekly and by hand");
    assert!(get(on, "pull_request").is_none(), "no pull request starts it");
    assert_eq!(get(&wf, "permissions").and_then(Value::as_mapping).map(|m| m.len()), Some(0), "nothing at the top");
    let all = jobs(&wf);
    assert_eq!(all.len(), 1);
    let job = all[0].1;
    let perms = get(job, "permissions").and_then(Value::as_mapping).expect("job permissions");
    let mut got: Vec<(&str, &str)> = perms.iter().map(|(k, v)| (k.as_str().unwrap(), v.as_str().unwrap())).collect();
    got.sort();
    assert_eq!(got, vec![("contents", "read"), ("security-events", "write")]);
    let langs: Vec<&str> = get(job, "strategy").and_then(|s| get(s, "matrix")).and_then(|m| get(m, "language")).and_then(Value::as_sequence).unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(langs, ["actions", "javascript-typescript", "python", "rust"]);
    assert_eq!(get(job, "env").and_then(|e| get(e, "CODEQL_EXTRACTOR_RUST_OPTION_CARGO_CFG_OVERRIDES")).and_then(Value::as_str), Some("-test"));
    let step = |prefix: &str| steps(job).into_iter().find(|s| uses(s).starts_with(prefix)).unwrap_or_else(|| panic!("no step {prefix}"));
    let init = get(step("github/codeql-action/init@"), "with").unwrap();
    assert_eq!(get(init, "build-mode").and_then(Value::as_str), Some("none"));
    assert_eq!(get(init, "config-file").and_then(Value::as_str), Some("./.github/codeql/codeql-config.yml"));
    assert!(get(init, "queries").is_none(), "the default suite, no query is added or dropped here");
    let analyze = get(step("github/codeql-action/analyze@"), "with").unwrap();
    assert_eq!(get(analyze, "category").and_then(Value::as_str), Some("/language:${{ matrix.language }}"), "the category of the default setup");
    assert_eq!(get(analyze, "upload-database"), Some(&Value::Bool(false)));
    let text = serde_yaml::to_string(job).unwrap();
    assert!(!text.contains("upload-artifact") && !text.contains("debug-artifacts") && !text.contains("secrets."), "{text}");
    assert!(steps(job).iter().all(|s| !run(s).contains("sarif") && !run(s).contains("gh ")), "no step prints or posts findings");
}

// spec: BUILD-058, #1125, #1104: the matrix has `python` exactly when a shipped Python file exists (scripts/perf-window/) and `ruby` exactly
// when a shipped Ruby file exists (outside the folders the configuration leaves out); CodeQL fails a language without a file to read
#[test]
fn build_058_the_matrix_has_python_and_ruby_exactly_when_a_shipped_file_of_them_exists() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = std::process::Command::new("git").arg("-C").arg(root).args(["ls-files", "-z"]).output().expect("git ls-files");
    assert!(out.status.success(), "git ls-files failed");
    let left_out: Vec<std::path::PathBuf> = ["vendor", "extension/vendor", "tools/matrix-seed", "tests"].iter().map(|p| p.split('/').collect()).collect();
    let listing = String::from_utf8_lossy(&out.stdout).into_owned();
    let shipped = |ext: &str| -> Vec<String> {
        listing
            .split('\0')
            .filter(|f| !f.is_empty())
            .map(Path::new)
            .filter(|p| p.extension().is_some_and(|e| e == ext))
            .filter(|p| !left_out.iter().any(|d| p.starts_with(d)))
            .filter(|p| root.join(p).exists())
            .map(|p| p.display().to_string())
            .collect()
    };
    let wf = codeql_workflow();
    let job = jobs(&wf)[0].1;
    let langs: Vec<&str> = get(job, "strategy").and_then(|s| get(s, "matrix")).and_then(|m| get(m, "language")).and_then(Value::as_sequence).unwrap().iter().filter_map(Value::as_str).collect();
    for (lang, ext) in [("python", "py"), ("ruby", "rb")] {
        let files = shipped(ext);
        assert_eq!(
            langs.contains(&lang),
            !files.is_empty(),
            "the matrix of .github/workflows/codeql.yml must have `{lang}` exactly when a shipped .{ext} file exists outside the folders CodeQL leaves out (BUILD-058, #1125); files: {files:?}"
        );
    }
}

// spec: BUILD-058: what is left out is vendored code and tests, and the entries that name one file name a file that exists
#[test]
fn build_058_the_codeql_configuration_leaves_out_vendored_code_and_tests_only() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cfg: Value = serde_yaml::from_str(&std::fs::read_to_string(root.join(".github/codeql/codeql-config.yml")).unwrap()).unwrap();
    assert!(get(&cfg, "queries").is_none() && get(&cfg, "query-filters").is_none() && get(&cfg, "disable-default-queries").is_none(), "no query is switched off");
    assert!(get(&cfg, "paths").is_none(), "paths-ignore only: a new folder is scanned from the start");
    let ignored: Vec<&str> = get(&cfg, "paths-ignore").and_then(Value::as_sequence).unwrap().iter().filter_map(Value::as_str).collect();
    for must in ["vendor/**", "extension/vendor/**", "tools/matrix-seed/**", "tests/**", "**/*_tests.rs", "**/tests.rs"] {
        assert!(ignored.contains(&must), "{must} is left out");
    }
    for p in &ignored {
        // shipped code is never left out: the shipped trees are not named as a whole, and a single file must still exist
        for shipped in ["src/**", "crates/**", "assets/**", "extension/**", "scripts/**", ".github/**"] {
            assert_ne!(*p, shipped, "{p} would leave out shipped code");
        }
        if !p.contains('*') {
            assert!(root.join(p).exists(), "{p} is left out but does not exist: remove the entry");
        }
    }
}

// spec: BUILD-076: the env-tests job of the Forgejo CI builds with two jobs and without line tables for the workspace crates (#1087)
#[test]
fn build_076_the_env_tests_job_limits_the_memory_of_its_build() {
    let (_, text) = workflows(".forgejo/workflows").into_iter().find(|(n, _)| n == "ci.yml").expect("ci.yml");
    let wf: Value = serde_yaml::from_str(&text).unwrap();
    let job = jobs(&wf).into_iter().find(|(n, _)| n == "env-tests").expect("job env-tests").1;
    let env = get(job, "env").expect("env of env-tests");
    let jobs_setting = get(env, "CARGO_BUILD_JOBS").and_then(Value::as_str).expect("CARGO_BUILD_JOBS");
    assert!(jobs_setting.parse::<u32>().is_ok_and(|n| (1..=2).contains(&n)), "at most two compile jobs, got {jobs_setting}");
    assert_eq!(get(env, "CARGO_PROFILE_DEV_DEBUG").and_then(Value::as_str), Some("0"));
}

// spec: CHAT-560: ci.yml has no volume for the Matrix CI tenant's folder: a bind mount of a missing host folder keeps the job from starting, and
// the runner's own configuration mounts it; env-tests.sh finds the tenant by the path /etc/shale-test/ci (#1103)
#[test]
fn chat_560_the_env_tests_job_mounts_no_matrix_tenant_folder_the_script_finds_it_by_path() {
    let (_, text) = workflows(".forgejo/workflows").into_iter().find(|(n, _)| n == "ci.yml").expect("ci.yml");
    let wf: Value = serde_yaml::from_str(&text).unwrap();
    let job = jobs(&wf).into_iter().find(|(n, _)| n == "env-tests").expect("job env-tests").1;
    let volumes: Vec<&str> = get(get(job, "container").expect("container"), "volumes").and_then(Value::as_sequence).expect("volumes").iter().filter_map(Value::as_str).collect();
    assert!(!volumes.iter().any(|v| v.contains("/etc/shale-test") || v.contains("matrix")), "a new host folder in `volumes` must exist before the job starts: {volumes:?}");
    let script = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(".forgejo/scripts/env-tests.sh")).unwrap();
    for path in ["$etc_dir/ci/matrix-env.env", "$etc_dir/ci/state", "$etc_dir/ci/seed"] {
        assert!(script.contains(path), "env-tests.sh does not look at {path}");
    }
}
