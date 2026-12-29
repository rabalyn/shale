//! The files of the forge test stack (`tests/forge-env/`, FRG-220 to FRG-229, #1338): the images are pinned by digest, every port is on 127.0.0.1, the tokens are kept out of the
//! repository and out of every argument, the seeder is deterministic and idempotent, and the live GitHub test is in no suite. No stack is started: the scripts are run with a
//! stand-in compose command, the seeder against a port nobody listens on and with fake forges in Python.
//! Linux only: the stack scripts are POSIX shell and Python for podman.
#![cfg(target_os = "linux")]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use test_dir::TestDir;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The lines of a file that are not comments (a `#` first on the line).
fn code(path: &str) -> Vec<String> {
    read(path).lines().filter(|l| !l.trim_start().starts_with('#')).map(str::to_string).collect()
}

fn text(out: &[u8]) -> String {
    String::from_utf8_lossy(out).to_string()
}

/// `python3 -I seed_forge.py <args>` with `stdin` on its standard input.
fn seeder(args: &[&str], stdin: &str, nap: &str) -> Output {
    let mut child =
        Command::new("python3").arg("-I").arg(root().join("tests/forge-env/seed_forge.py")).args(args).env("SHALE_FORGE_ENV_NAP", nap).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("python3 starts");
    child.stdin.take().expect("a pipe").write_all(stdin.as_bytes()).expect("the standard input");
    child.wait_with_output().expect("the seeder ends")
}

/// `python3 -I -c <script>` in a folder where the seeder is importable (`-I` leaves the script's folder and the environment out of the path).
fn python(script: &str) -> Output {
    let folder = root().join("tests/forge-env");
    Command::new("python3").arg("-I").arg("-c").arg(format!("import sys; sys.path.insert(0, {:?}); sys.dont_write_bytecode = True\n{script}", folder.display().to_string())).output().expect("python3 runs")
}

/// A port nobody listens on: one that was free a moment ago.
fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    listener.local_addr().expect("an address").port()
}

/// The script of the stack, with a stand-in compose command and a lock file of its own, so nothing is started.
fn script(dir: &Path, args: &[&str]) -> Output {
    Command::new("sh").arg(root().join("tests/forge-env/forge-env.sh")).args(args).env("SHALE_FORGE_ENV_COMPOSE", "true").env("SHALE_ENV_LOCK_FILE", dir.join("lock")).env_remove("SHALE_ENV_LOCK_TOKEN").output().expect("sh runs")
}

// spec: FRG-220, FRG-224
#[test]
fn frg_220_every_image_is_pinned_by_the_digest_of_its_index_and_the_versions_are_the_adr_s() {
    let compose = code("tests/forge-env/compose.yaml");
    let images: Vec<&String> = compose.iter().filter(|l| l.trim_start().starts_with("image:")).collect();
    assert_eq!(images.len(), 4, "Forgejo, Forgejo LTS, Gitea and GitLab CE: {images:?}");
    for line in &images {
        let digest = line.rsplit_once("@sha256:").unwrap_or_else(|| panic!("{line} is not pinned by a digest")).1.trim();
        assert!(digest.len() == 64 && digest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')), "{line}: the digest is 64 hex digits");
    }
    let all = images.iter().map(|l| l.as_str()).collect::<Vec<_>>().join("\n");
    for version in ["forgejo:17.0.3-rootless", "forgejo:15.0.13-rootless", "gitea:1.27.3-rootless", "gitlab-ce:19.6.3-ce.0"] {
        assert!(all.contains(version), "the matrix of ADR-0081 names {version}: {all}");
    }
    assert!(compose.iter().any(|l| l.trim_start() == "name: shale-forge-env"), "the project is shale-forge-env");
}

// spec: FRG-220, FRG-224
#[test]
fn frg_224_every_port_is_on_127_0_0_1_and_no_other_stack_or_lab_container_uses_it() {
    let compose = code("tests/forge-env/compose.yaml");
    let mut ports = Vec::new();
    for line in compose.iter().map(|l| l.trim()).filter(|l| l.starts_with("- \"") && l.ends_with('"')) {
        let inner = line.trim_start_matches("- \"").trim_end_matches('"');
        if inner.bytes().all(|b| b.is_ascii_digit() || b == b':' || b == b'.') && inner.contains(':') {
            assert!(inner.starts_with("127.0.0.1:"), "{inner}: a port is published on this computer only");
            ports.push(inner.split(':').nth(1).expect("a host port").parse::<u16>().expect("a number"));
        }
    }
    ports.sort_unstable();
    assert_eq!(ports, [18110, 18111, 18112, 18113], "forgejo, lts, gitea and gitlab");
    assert!(!compose.iter().any(|l| l.contains("0.0.0.0")), "nothing listens on every address");
    // the lab containers of the research and the other stacks keep their ports
    let others = std::fs::read_dir(root().join("tests")).expect("tests/").flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n != "forge-env"));
    for dir in others {
        for file in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "yaml" || x == "yml")) {
            let other = std::fs::read_to_string(&file).unwrap_or_default();
            for port in ports.iter().chain([13015, 13017, 13019, 13027].iter()) {
                assert!(!other.contains(&format!(":{port}")), "{} also uses the port {port}", file.display());
            }
        }
    }
    for line in compose.iter().filter(|l| l.contains("container_name:")) {
        assert!(line.contains("shale-forge-env-"), "{line}: a container of this stack only");
    }
    assert!(!compose.iter().any(|l| l.trim_start().starts_with("name:") && !l.contains("shale-forge-env")), "the project and every volume are named for this stack");
}

// spec: FRG-224
#[test]
fn frg_224_the_scripts_assume_neither_root_nor_a_cpu() {
    for file in ["tests/forge-env/forge-env.sh", "tests/forge-env/seed_forge.py", "tests/forge-env/compose.yaml", "tests/forge-env/gitlab-tokens.rb"] {
        let lines = code(file).join("\n");
        for word in ["sudo", "uname", "x86_64", "amd64", "arm64", "aarch64"] {
            assert!(!lines.contains(word), "{file} mentions {word} outside a comment: it must not depend on the machine");
        }
    }
}

// spec: FRG-225
#[test]
fn frg_225_the_tokens_are_kept_in_a_private_ignored_file_and_never_an_argument() {
    assert!(read(".gitignore").lines().any(|l| l.trim() == "/tests/forge-env/.work/"), "the folder of tokens.env is ignored by git");
    let sh = code("tests/forge-env/forge-env.sh").join("\n");
    assert!(sh.contains("umask 077") && sh.contains("chmod 600"), "tokens.env is private to its owner");
    assert!(sh.contains("--random-password") && !sh.contains("--password"), "the administrator has no password anybody knows, and none is an argument");
    assert!(sh.contains("python3 -I \"$HERE/seed_forge.py\""), "the seeder runs isolated");
    // the writer goes to the seeder through a pipe and to nothing else
    let uses: Vec<&str> = sh.lines().filter(|l| l.contains("token_value")).collect();
    assert!(uses.iter().all(|l| l.contains("printf '%s\\n' \"$(token_value") || l.contains("sed -n")), "token_value is only read into a pipe: {uses:?}");
    let py = code("tests/forge-env/seed_forge.py").join("\n");
    assert!(py.contains("sys.stdin.readline()") && !py.contains("os.environ[") && !py.contains("sys.argv[4]"), "the seeder reads the token on its standard input");
    assert!(!py.contains("print(self.token") && !py.contains("{token}") && !py.contains("% token"), "the seeder never prints the token");
    // a seeder that cannot reach a forge says so in words, and not with the token
    let out = seeder(&["seed", "forgejo", &format!("http://127.0.0.1:{}", closed_port())], "never-print-this-token-0123\n", "0");
    let said = text(&out.stdout) + &text(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{said}");
    assert!(said.contains("seed_forge.py:") && !said.contains("never-print-this-token-0123"), "{said}");
    // the commands of the script: a word it does not know, a forge it does not know, the place of the tokens
    let dir = TestDir::new("forge-env-files");
    let unknown = script(&dir, &["frobnicate"]);
    assert_eq!(unknown.status.code(), Some(2), "{}", text(&unknown.stderr));
    let bogus = script(&dir, &["up", "forgejo", "bogus"]);
    assert!(bogus.status.code() == Some(2) && text(&bogus.stderr).contains("unknown forge 'bogus'"), "{}", text(&bogus.stderr));
    let tokens = script(&dir, &["tokens"]);
    assert!(text(&tokens.stdout).trim_end().ends_with("tests/forge-env/.work/tokens.env"), "{}", text(&tokens.stdout));
}

// spec: FRG-226
#[test]
fn frg_226_the_seeder_makes_the_same_numbers_on_every_python_and_the_data_the_row_names() {
    let out = python(
        r#"
import json, seed_forge as s
r = s.Rng(1062)
first = [r.below(1000) for _ in range(6)]
sentence = s.para(s.Rng(1062), 5)
print(json.dumps({'first': first, 'sentence': sentence, 'hostile': sorted(s.HOSTILE), 'huge': len(s.HOSTILE[6][1]), 'labels': len(s.LABELS)}))
"#,
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let got: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON");
    assert_eq!(got["first"], serde_json::json!([124, 812, 954, 187, 425, 976]), "a number generator of its own, the same everywhere");
    assert_eq!(got["sentence"], "Comment tree link sync sandbox.");
    assert_eq!((got["hostile"].clone(), got["huge"].clone(), got["labels"].clone()), (serde_json::json!([3, 4, 5, 6]), serde_json::json!(60120), serde_json::json!(8)), "the 4 hostile issues, one of 60 KB, and 8 labels");
}

// spec: FRG-226
#[test]
fn frg_226_a_seeded_forge_is_left_alone_and_a_half_made_one_is_refused() {
    let out = python(
        r#"
import seed_forge as s

class Fake:
    def __init__(self, description, exists):
        self.api = type('A', (), {'base': 'fake'})()
        self.d, self.e, self.calls = description, exists, []

    def description(self, owner, name):
        return self.d

    def repo_exists(self, owner, name):
        return self.e

    def __getattr__(self, name):
        def call(*a, **k):
            self.calls.append(name)
        return call

done = Fake(s.SEEDED, True)
s.seed(done)
print('seeded', done.calls)
half = Fake(None, True)
try:
    s.seed(half)
except RuntimeError as e:
    print('half', 'reset' in str(e), half.calls)
"#,
    );
    assert!(out.status.success(), "{}", text(&out.stderr));
    let said = text(&out.stdout);
    assert!(said.contains("seeded []") && said.contains("half True []"), "nothing was written by either: {said}");
}

// spec: FRG-226
#[test]
fn frg_226_the_seeder_refuses_what_it_cannot_do_with_words_and_the_status_2() {
    let none = seeder(&[], "", "0");
    assert_eq!(none.status.code(), Some(2), "{}", text(&none.stderr));
    let kind = seeder(&["seed", "bitbucket", "http://127.0.0.1:1"], "x\n", "0");
    assert_eq!(kind.status.code(), Some(2), "{}", text(&kind.stderr));
    // the seed writes hundreds of things: an address that is not this computer's is refused before the token is read
    for elsewhere in ["https://forge.example", "http://forge.example:80", "http://127.0.0.1.forge.example:80", "http://127.0.0.1:80@forge.example:80", "http://127.0.0.1"] {
        let out = seeder(&["seed", "forgejo", elsewhere], "", "0");
        assert!(out.status.code() == Some(2) && text(&out.stderr).contains("nothing was sent"), "{elsewhere}: {}", text(&out.stderr));
    }
    let empty = seeder(&["seed", "forgejo", "http://127.0.0.1:1"], "", "0");
    assert!(empty.status.code() == Some(2) && text(&empty.stderr).contains("standard input"), "{}", text(&empty.stderr));
    let short = seeder(&["branch", "forgejo", "http://127.0.0.1:1", "shale/write-lab"], "x\n", "0");
    assert_eq!(short.status.code(), Some(2), "a branch needs the repository and the name: {}", text(&short.stderr));
}

// spec: FRG-223
#[test]
fn frg_223_the_live_test_is_ignored_and_named_by_no_suite_no_landing_and_no_workflow() {
    let live = read("crates/shale-addon-forge/tests/github_live.rs");
    let at = live.find("fn frg_223_github_live_smoke").expect("the live test");
    assert!(live[..at].rsplit("#[test]").next().is_some_and(|attrs| attrs.contains("#[ignore")), "the live test is #[ignore]");
    assert!(live.contains("SHALE_FORGE_LIVE_TOKEN_FILE") && live.contains("not run:"), "it needs the variable and says so when it is missing");
    assert!(live.contains("rabalyn/shale-forge-api-lab"), "its one target");
    // the filters of the suites are `forge_env` and `forge_gitlab_env`: the live test's name matches neither
    let name = &live[at + 3..live[at..].find('(').map_or(live.len(), |i| at + i)];
    assert!(!name.contains("forge_env") && !name.contains("forge_gitlab_env"), "{name}: a suite's filter would pick it");
    let mut places = vec![".forgejo/scripts/env-tests.sh".to_string(), ".forgejo/scripts/addon-envs.map".to_string(), ".forgejo/workflows/ci.yml".to_string(), "scripts/land.sh".to_string()];
    for dir in [".forgejo/workflows", ".github/workflows", ".forgejo/scripts"] {
        for entry in std::fs::read_dir(root().join(dir)).into_iter().flatten().flatten() {
            let rel = format!("{dir}/{}", entry.file_name().to_string_lossy());
            if entry.path().is_file() && !places.contains(&rel) {
                places.push(rel);
            }
        }
    }
    // (the list of the ignored tests that no suite runs has to name it, DEV-173: as one that a person runs)
    let elsewhere = ".forgejo/scripts/env-tests-elsewhere.txt";
    let listed = read(elsewhere);
    assert!(listed.lines().any(|l| l.starts_with("crates/shale-addon-forge/tests/github_live.rs::frg_223_github_live_smoke") && l.contains("| by hand")), "the live test is listed as run by hand");
    places.retain(|p| p != elsewhere);
    for place in places {
        let body = std::fs::read_to_string(root().join(&place)).unwrap_or_default();
        assert!(!body.contains("github_live") && !body.contains("SHALE_FORGE_LIVE_TOKEN_FILE"), "{place} runs or names the live GitHub test");
    }
}
