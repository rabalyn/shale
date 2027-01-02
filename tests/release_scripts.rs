//! The shell tests of the landing and tag scripts run with `cargo test`, so `scripts/land.sh`
//! checks them before every landing (FORGE-011, FORGE-013, FORGE-014, FORGE-016, ADR-0018): Forgejo's CI runs
//! only for tags now. Linux only: the scripts use GNU `sed -i` and `flock`.
#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::Command;

fn run(script: &str) {
    run_with(script, None);
}

/// Runs `script`; `prev_published` is what `SHALE_PREV_PUBLISHED` is set to (not set when `None`):
/// a release that runs `cargo test` must not make its last published release reach these scripts (#406).
fn run_with(script: &str, prev_published: Option<&str>) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut cmd = Command::new("bash");
    cmd.arg(root.join(script)).current_dir(root).env_remove("GIT_DIR").env_remove("GIT_WORK_TREE").env_remove("LAND_CHECK_CMD").env_remove("SHALE_PREV_PUBLISHED");
    if let Some(tag) = prev_published {
        cmd.env("SHALE_PREV_PUBLISHED", tag);
    }
    let out = cmd.output().expect("bash runs");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{script} failed:\n{text}");
    assert!(!text.contains("not ok"), "{script}:\n{text}");
}

// spec: FORGE-011, DEV-098, DEV-128, DEV-025, FORGE-015, DEV-045, DEV-046, DEV-047, FORGE-024, FORGE-031, FORGE-032, DEV-245
#[test]
fn forge_011_test_land_script_passes() {
    run("scripts/test-land.sh");
}

// spec: FORGE-011, FORGE-034, FORGE-042 (#1908, #1911): the release tests of `shale` in parts, and every built program ran
#[test]
fn forge_011_test_release_test_parts_script_passes() {
    run("scripts/test-release-test-parts.sh");
}

// spec: DEV-043
#[test]
fn dev_043_test_check_property_rules_script_passes() {
    run(".forgejo/scripts/test-check-property-rules.sh");
}

// spec: DEV-060
#[test]
fn dev_060_test_check_added_patterns_script_passes() {
    run(".forgejo/scripts/test-check-added-patterns.sh");
}

// spec: DEV-063
#[test]
fn dev_063_test_check_loc_featuresets_script_passes() {
    run(".forgejo/scripts/test-check-loc-featuresets.sh");
}

// spec: DEV-098
#[test]
fn dev_098_test_diff_coverage_script_passes() {
    run("scripts/test-diff-coverage.sh");
}

// spec: FORGE-016
#[test]
fn forge_016_test_dev_metrics_script_passes() {
    run("scripts/test-dev-metrics.sh");
}

// spec: DEV-127
#[test]
fn dev_127_test_perf_window_script_passes() {
    run("scripts/test-perf-window.sh");
}

// spec: DEV-201, DEV-202, DEV-203, DEV-204, DEV-205, DEV-206, DEV-207
#[test]
fn dev_201_test_perf_memory_script_passes() {
    run("scripts/test-perf-memory.sh");
}

// spec: DEV-190, DEV-191, DEV-192, DEV-193, DEV-194, DEV-195, DEV-196, DEV-197, DEV-198, DEV-199, DEV-200, DEV-214
#[test]
fn dev_190_test_perf_memory_seed_script_passes() {
    run("scripts/test-perf-memory-seed.sh");
}

// spec: FORGE-013, FORGE-014, BUILD-034, BUILD-037, FORGE-020, FORGE-036, DEV-045, BUILD-045, FORGE-038
#[test]
fn forge_013_forge_014_test_release_script_passes() {
    run("scripts/test-release.sh");
}

// spec: UPD-025, FORGE-027
#[test]
fn upd_022_test_sign_release_script_passes() {
    run("scripts/test-sign-release.sh");
}

// spec: UPD-025: the owner signs by hand on his own computer; no script of the landing, the
// release or CI runs the signing, and none names the key
#[test]
fn upd_022_nothing_but_the_owner_runs_the_signing_script_and_no_workflow_names_the_key() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![root.join("scripts/land.sh"), root.join("scripts/make-release.sh"), root.join("scripts/make-tag.sh"), root.join("scripts/release-lib.sh")];
    for dir in [".github/workflows", ".forgejo/workflows"] {
        for e in std::fs::read_dir(root.join(dir)).unwrap() {
            files.push(e.unwrap().path());
        }
    }
    assert!(files.len() > 6, "the workflows were found");
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        for word in ["sign-release", "shale_github_signing", "SHALE_SIGNING_KEY"] {
            assert!(!text.contains(word), "{} names {word}", f.display());
        }
    }
}

// spec: BUILD-013, FORGE-014: scripts/test-release.sh unsets the variable itself, so a release that
// runs land.sh and its cargo test (which has it set in the environment) does not fail (#406)
#[test]
fn build_013_forge_014_release_scripts_ignore_inherited_prev_published() {
    run_with("scripts/test-release.sh", Some("v9.9.9"));
    run_with(".github/test-check-release.sh", Some("v9.9.9"));
}

// spec: BUILD-009, BUILD-021
#[test]
fn build_009_test_security_result_script_passes() {
    run(".forgejo/scripts/test-security-result.sh");
}

// spec: BUILD-013
#[test]
fn build_013_test_check_release_script_passes() {
    run(".github/test-check-release.sh");
}

// spec: DEV-025, DEV-034
#[test]
fn dev_025_test_tex_env_script_passes() {
    run("scripts/test-tex-env.sh");
}

// spec: BUILD-035
#[test]
fn build_035_test_bench_wanted_script_passes() {
    run("scripts/test-bench-wanted.sh");
}

// spec: DEV-095
#[test]
fn dev_095_test_stack_up_script_passes() {
    run("scripts/test-stack-up.sh");
}

// spec: FORGE-031
#[test]
fn forge_031_test_test_lock_script_passes() {
    run("scripts/test-test-lock.sh");
}

// spec: FORGE-032
#[test]
fn forge_032_test_test_times_script_passes() {
    run("scripts/test-test-times.sh");
}

// spec: DEV-011, DEV-034
#[test]
fn dev_011_test_env_tests_script_passes() {
    run("scripts/test-env-tests.sh");
}

// spec: BUILD-078
#[test]
fn build_078_test_check_linked_libs_script_passes() {
    run("scripts/test-check-linked-libs.sh");
}

// spec: BUILD-025: BSD install (macOS) has no `-D` (create the leading folders), so the installer
// makes them with `mkdir -p` (#439)
#[test]
fn build_025_install_script_uses_no_gnu_only_install_d() {
    let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/install.sh")).unwrap();
    for l in text.lines().filter(|l| !l.trim_start().starts_with('#')) {
        let words: Vec<&str> = l.split_whitespace().collect();
        let gnu = words.windows(2).any(|w| w[0] == "install" && w[1].starts_with('-') && !w[1].starts_with("--") && w[1].contains('D')) || l.contains("install --directory") || l.contains("install --create-leading");
        assert!(!gnu, "GNU-only `install -D` in scripts/install.sh: {l}");
    }
}

fn ci_job(name: &str) -> String {
    let ci = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(".forgejo/workflows/ci.yml")).unwrap();
    let start = ci.find(&format!("\n  {name}:\n")).unwrap_or_else(|| panic!("no job {name}")) + 1;
    let rest = &ci[start + 1..];
    let end = rest
        .lines()
        .scan(0, |off, l| {
            let at = *off;
            *off += l.len() + 1;
            Some((at, l))
        })
        .skip(1)
        .find(|(_, l)| l.starts_with("  ") && !l.starts_with("   ") && !l.starts_with("  #") && l.trim_end().ends_with(':'))
        .map(|(at, _)| at)
        .unwrap_or(rest.len());
    ci[start..start + 1 + end].to_string()
}

// spec: DEV-011 (ADR-0026, #455): a tag, check or release, uses the cached TeX image; only the weekly
// scheduled run rebuilds it without the cache
#[test]
fn dev_011_only_the_weekly_run_refreshes_the_tex_image() {
    let env_tests = ci_job("env-tests");
    let line = env_tests.lines().find(|l| l.trim_start().starts_with("SHALE_ENV_TESTS_TEX_REFRESH:")).expect("the refresh variable is set");
    assert!(line.contains("github.event_name == 'schedule'"), "the weekly run refreshes");
    assert!(!line.contains("refs/tags") && !line.contains("ref_name"), "no tag refreshes: {line}");
    // a release tag still runs the real install and the template import (ADR-0021)
    let install = env_tests.lines().find(|l| l.trim_start().starts_with("SHALE_ENV_TESTS_TEX_INSTALL:")).unwrap();
    assert!(install.contains("!contains(github.ref_name, '-')"), "the install stays for release tags");
}

// spec: DEV-010 (#1121), DEV-128 (#979): cargo-llvm-cov leaves out `*_tests.rs` itself, but not the files in a `*_tests/` folder; the
// options of the measurement are in scripts/coverage-check.sh, which the CI job and the local check both run, so they cannot drift apart
#[test]
fn dev_010_test_code_in_test_folders_is_not_counted() {
    let cov = ci_job("coverage");
    assert!(cov.lines().any(|l| l.trim() == "run: bash scripts/coverage-check.sh"), "the coverage job runs the shared script, not its own cargo llvm-cov options:\n{cov}");
    assert!(!cov.lines().any(|l| l.trim_start().starts_with("cargo llvm-cov ") && !l.contains("--version")), "no options of its own in the job");
    let script = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/coverage-check.sh")).unwrap();
    assert!(script.contains("IGNORE_REGEX='_tests/'"), "the regex of #1121");
    // the lcov file and the table of the report, which `run` and `report` share: both with the regex
    let calls: Vec<&str> = script.lines().map(str::trim).filter(|l| l.starts_with("cargo llvm-cov ") && l.contains("--ignore-filename-regex")).collect();
    assert_eq!(calls.len(), 2, "the lcov file and the table of the report: {calls:?}");
    for call in calls {
        assert!(call.ends_with("--ignore-filename-regex \"$IGNORE_REGEX\""), "{call}");
    }
}

// spec: SHAPE-004 (#1912): the list of the released shape ids is only added to
#[test]
fn shape_004_test_released_shape_ids_script_passes() {
    run("scripts/test-released-shape-ids.sh");
}

// spec: FORGE-042 (ADR-0094): the proof of a full check in the tag, and what may differ from the tested commit
#[test]
fn forge_042_test_tested_here_script_passes() {
    run("scripts/test-tested-here.sh");
}

// spec: BUILD-085
#[test]
fn build_085_test_peak_memory_script_passes() {
    run("scripts/test-peak-memory.sh");
}

// spec: DEV-128 (#979): the checks of the coverage script (record, fingerprint, tool, ratchet) with a stand-in cargo
#[test]
fn dev_128_test_coverage_check_script_passes() {
    run("scripts/test-coverage-check.sh");
}

// spec: FORGE-002, DEV-010, DEV-128 (ADR-0094): a tag runs only the light jobs; the heavy ones are started by hand, the coverage of a tag is
// measured on the owner's computer (scripts/tested-here.sh reads that record)
#[test]
fn forge_002_the_heavy_jobs_run_by_hand_only() {
    let ci = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(".forgejo/workflows/ci.yml")).unwrap();
    assert!(!ci.lines().any(|l| l.trim() == "schedule:"), "no weekly run: it would build `shale`");
    for job in ["build", "coverage", "env-tests"] {
        let cond = ci_job(job).lines().find(|l| l.starts_with("    if:")).unwrap_or_else(|| panic!("{job} has no condition")).to_string();
        assert!(cond.contains("github.event_name == 'workflow_dispatch'") && !cond.contains("||"), "{job}: {cond}");
    }
}

// spec: FORGE-002 (#855): a manual run names the env suites to try on the runner; it then runs only env-tests
#[test]
fn forge_002_a_manual_run_can_choose_its_env_suites() {
    let ci = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(".forgejo/workflows/ci.yml")).unwrap();
    assert!(ci.contains("  workflow_dispatch:\n    inputs:\n      env_suites:\n"), "workflow_dispatch has no input env_suites");
    let cond = |job: &str| ci_job(job).lines().find(|l| l.trim_start().starts_with("if:")).unwrap_or_else(|| panic!("{job} has no condition")).to_string();
    for job in ["build", "unused-deps", "checks", "coverage"] {
        let c = cond(job);
        assert!(c.contains("github.event.inputs.env_suites == ''"), "{job} must skip a manual run that names env suites: {c}");
    }
    let env = cond("env-tests");
    assert!(env.trim() == "if: github.event_name == 'workflow_dispatch'", "env-tests runs by hand, with env_suites or without: {env}");
    let job = ci_job("env-tests");
    assert!(job.contains("ENV_SUITES_INPUT: ${{ github.event.inputs.env_suites }}"), "the input goes through env:, not into the script");
    assert!(job.contains("if [ -n \"$ENV_SUITES_INPUT\" ]; then"), "an empty input must not be exported (it would run no suite)");
    assert!(job.contains("exit 2"), "an invalid input is refused with exit 2");
    // #855: the Matrix fallback is not asked for by a manual run with suites; such a run without an engine fails
    let fallback = job.split("- name: ").find(|s| s.starts_with("Matrix tests against the homelab stack")).expect("matrix fallback step");
    let fallback_if = fallback.lines().find(|l| l.trim_start().starts_with("if:")).unwrap();
    assert!(fallback_if.contains("github.event_name != 'workflow_dispatch' || github.event.inputs.env_suites == ''"), "the matrix fallback must skip a dispatch with env_suites: {fallback_if}");
    let fail = job.split("- name: ").find(|s| s.starts_with("Fail a manual run whose suites found no container engine")).expect("no-engine failure step");
    assert!(fail.contains("github.event.inputs.env_suites != ''") && fail.contains("none was found here") && fail.contains("exit 1"), "a no-engine dispatch with suites must fail: {fail}");
    assert!(job.contains("netavark aardvark-dns iptables"), "netavark needs iptables to start a container's network");
}

// spec: FORGE-023 (#149): git's arguments show in the process list, so the tokens of the Forgejo jobs
// (the job token of every checkout, the GitHub token of `mirror`) go in git's environment configuration
#[test]
fn forge_023_no_workflow_puts_a_token_on_gits_command_line() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(".forgejo/workflows");
    let mut headers = 0;
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for l in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
            let name = path.file_name().unwrap().to_string_lossy();
            assert!(!l.contains("-c \"http") && !l.contains("-c http") && !l.contains("-c 'http") && !l.contains("--config"), "{name}: a git option with an http setting: {l}");
            if l.contains("extraHeader") {
                headers += 1;
                assert!(l.contains("GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=http."), "{name}: the header is not set through git's environment: {l}");
            }
            if l.contains("GIT_CONFIG_VALUE_0=") {
                assert!(l.ends_with("git \"$@\"") && !l.contains("echo"), "{name}: the value is set for one git command only: {l}");
            }
        }
        assert!(!text.contains("set -x") && !text.contains("set -o xtrace"), "{path:?} traces commands, which would print a token");
    }
    // five checkouts and the fetch of the tags in ci.yml, the mirror's two functions, security.yml
    assert!(headers >= 8, "fewer header settings than expected: {headers}");
}

// spec: BUILD-040 (#342): a podman-compose that cannot be installed is retried and then fails the step
#[test]
fn build_040_a_failed_podman_compose_install_is_retried_and_fails_the_step() {
    let env_tests = ci_job("env-tests");
    let step = env_tests.split("      - name: ").find(|s| s.starts_with("Container engine (Podman)")).expect("the Podman step");
    assert!(!step.contains("|| echo \"Could not install podman-compose"), "the failed install is only a note");
    assert!(step.contains("for attempt in 1 2 3; do") && step.contains("pip install -q --break-system-packages podman-compose==1.2.0"), "the install is tried three times");
    assert!(step.contains("sleep "), "a pause between the tries");
    let error = step.find("::error::podman-compose 1.2.0 could not be installed").expect("a clear reason");
    assert!(step[error..].contains("exit 1"), "the step fails after the reason");
    assert!(step.contains("command -v podman"), "where Podman is not there the job still skips (DEV-011)");
}
