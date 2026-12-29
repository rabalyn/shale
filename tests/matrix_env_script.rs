//! The Matrix test stack `tests/matrix-env/` (DEV-177, #1349): a Synapse in podman for the guide videos and the UI tests in the fence. No container is
//! started here: the tests read the compose file, the configuration and the scripts, run the script with a stand-in for the compose command, and run
//! the pretend sign-in provider and the pretend browser against stand-ins on 127.0.0.1 (`tests/matrix_env_script/stand_ins.py`, python3 and curl are
//! needed: a computer without them skips that test with a printed note). The running stack is the first start's (tests/matrix-env/README.md).
//! Linux only: the stack scripts are POSIX shell for podman.
#![cfg(target_os = "linux")]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use test_dir::TestDir;

const DIGEST: &str = "docker.io/matrixdotorg/synapse:v1.167.0@sha256:f71842bcef5d2b5e233944500f60ac1e11220425dccb125f8e1212ec25e3138a";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn stack(file: &str) -> String {
    std::fs::read_to_string(root().join("tests/matrix-env").join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
}

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").output().is_ok()
}

fn script(args: &[&str], env: &[(&str, &Path)], extra: &[(&str, &str)]) -> Output {
    let mut c = Command::new("sh");
    c.arg(root().join("tests/matrix-env/matrix-env.sh")).args(args).env_remove("SHALE_ENV_LOCK_TOKEN");
    for name in ["SHALE_MATRIX_ENV_PROJECT", "SHALE_MATRIX_ENV_PORT", "SHALE_MATRIX_ENV_OIDC_PORT", "SHALE_MATRIX_ENV_DIR", "SHALE_MATRIX_ENV_COMPOSE"] {
        c.env_remove(name);
    }
    for (k, v) in env {
        c.env(k, v);
    }
    for (k, v) in extra {
        c.env(k, v);
    }
    c.output().expect("sh runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).to_string()
}

/// A stand-in for the compose command that logs its words and the variables the script gives it.
fn fake_compose(dir: &Path) -> PathBuf {
    let path = dir.join("fake-compose");
    std::fs::write(&path, "#!/bin/sh\necho \"ARGS $*\" >> \"$FAKE_LOG\"\necho \"ENV project=$SHALE_MATRIX_ENV_PROJECT port=$SHALE_MATRIX_ENV_PORT oidc=$SHALE_MATRIX_ENV_OIDC_PORT dir=$SHALE_MATRIX_ENV_DIR\" >> \"$FAKE_LOG\"\n").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

// spec: DEV-177
#[test]
fn dev_177_the_image_is_pinned_by_tag_and_digest_and_every_port_is_published_on_loopback_only() {
    let compose = stack("compose.yaml");
    let images: Vec<&str> = compose.lines().filter_map(|l| l.trim().strip_prefix("image: ")).collect();
    assert_eq!(images, [DIGEST, DIGEST], "both services use the pinned image and no other image is needed");
    let ports: Vec<&str> = compose.lines().filter(|l| l.trim_start().starts_with("- \"") && l.contains(':')).map(str::trim).collect();
    assert_eq!(ports.len(), 2, "{ports:?}");
    assert!(ports.iter().all(|p| p.starts_with("- \"127.0.0.1:")), "published on 127.0.0.1 only: {ports:?}");
    assert!(!compose.contains("container_name"), "no fixed container name: a second copy of the stack shares nothing (project names only)");
    assert!(!compose.contains("0.0.0.0:") && !compose.contains("network_mode: host") && !compose.contains("privileged"), "{compose}");
    assert!(compose.contains("network_mode: \"service:synapse\""), "the provider is in Synapse's network namespace");
}

// spec: DEV-177
#[test]
fn dev_177_the_configuration_reaches_no_outside_server_and_lifts_the_rate_limits() {
    let config = stack("synapse/homeserver.yaml");
    let line = |l: &str| config.lines().any(|x| x == l);
    assert!(line("federation_domain_whitelist: []") && line("trusted_key_servers: []") && line("report_stats: false"), "no federation, no key servers, no statistics");
    assert!(line("url_preview_enabled: false") && line("enable_registration: false") && line("allow_guest_access: false"), "no URL previews, closed registration");
    assert!(line("server_name: \"shale.test\""), "{config}");
    for forbidden in ["identity_server", "account_threepid_delegates", "email:", "turn_uris", "enable_metrics: true", "federation]", "names: [federation"] {
        assert!(!config.contains(forbidden), "{forbidden} must not be in the configuration");
    }
    assert_eq!(config.matches("names: [client]").count(), 2, "both listeners serve the client API and nothing else");
    for key in ["rc_message", "rc_login", "rc_registration", "rc_joins", "rc_invites", "rc_room_creation"] {
        assert!(config.contains(&format!("{key}:")), "{key} is lifted for the test users");
    }
    assert!(config.contains("burst_count: 10000"));
    // the sign-in: one provider of the stack, a plain OAuth 2.0 one (no openid scope, so no signed token is needed), and the loopback answer of Shale is a client
    assert!(config.contains("authorization_endpoint: \"http://matrix.shale.test:18480/authorize\"") && config.contains("user_profile_method: userinfo_endpoint"));
    assert!(config.contains("client_whitelist:\n    - \"http://127.0.0.1:\""), "Synapse skips its confirmation page for the loopback answer");
    assert!(!config.contains("openid"), "the pretend provider signs no id token");
    // the secrets are files of the git-ignored folder, none is in the configuration
    for key in ["registration_shared_secret_path", "macaroon_secret_key_path", "form_secret_path", "client_secret_path"] {
        assert!(config.contains(&format!("{key}: /secrets/")), "{key}");
    }
    assert!(!config.contains("registration_shared_secret:") && !config.contains("client_secret:"));
}

// spec: DEV-177
#[test]
fn dev_177_the_certificate_names_the_stack_and_the_ca_and_key_are_never_committed() {
    let setup = stack("setup-certs.sh");
    assert!(setup.contains("subjectAltName=DNS:matrix.shale.test,DNS:shale.test,DNS:localhost,IP:127.0.0.1"), "{setup}");
    let ignore = std::fs::read_to_string(root().join(".gitignore")).unwrap();
    for folder in ["/tests/matrix-env/certs/", "/tests/matrix-env/.work/"] {
        assert!(ignore.lines().any(|l| l == folder), "{folder} is git-ignored: the CA, its key and the secrets are never committed");
    }
    if !have("openssl") {
        eprintln!("skipping the made certificate: openssl is not installed here");
        return;
    }
    let dir = TestDir::new("matrix-env-certs");
    let made = Command::new("sh").arg(root().join("tests/matrix-env/setup-certs.sh")).env("SHALE_MATRIX_ENV_DIR", &*dir).output().unwrap();
    assert!(made.status.success(), "{}", text(&made.stderr));
    let certs = dir.join("certs");
    let names = Command::new("openssl").args(["x509", "-noout", "-ext", "subjectAltName", "-in"]).arg(certs.join("tls.crt")).output().unwrap();
    let names = text(&names.stdout);
    for name in ["DNS:matrix.shale.test", "DNS:shale.test", "DNS:localhost", "IP Address:127.0.0.1"] {
        assert!(names.contains(name), "{name} in {names}");
    }
    let verified = Command::new("openssl").args(["verify", "-CAfile"]).arg(certs.join("ca.crt")).arg(certs.join("tls.crt")).output().unwrap();
    assert!(verified.status.success(), "{}", text(&verified.stdout));
    assert_eq!(std::fs::read(certs.join("ca-bundle.crt")).unwrap(), std::fs::read(certs.join("ca.crt")).unwrap(), "the bundle is the CA alone");
    // a second run changes nothing
    let before = std::fs::read(certs.join("tls.crt")).unwrap();
    assert!(Command::new("sh").arg(root().join("tests/matrix-env/setup-certs.sh")).env("SHALE_MATRIX_ENV_DIR", &*dir).status().unwrap().success());
    assert_eq!(before, std::fs::read(certs.join("tls.crt")).unwrap());
}

// spec: DEV-177
#[test]
fn dev_177_the_script_refuses_unknown_verbs_and_takes_the_machine_wide_lock_for_what_changes_a_stack() {
    let dir = TestDir::new("matrix-env-verbs");
    let fake = fake_compose(&dir);
    let log = dir.join("log");
    let lock = dir.join("lock");
    let env = [("SHALE_MATRIX_ENV_COMPOSE", fake.as_path()), ("FAKE_LOG", log.as_path()), ("SHALE_ENV_LOCK_FILE", lock.as_path()), ("SHALE_MATRIX_ENV_DIR", &*dir)];
    for verb in [&["frobnicate"][..], &[][..], &["up-and-away"][..]] {
        let out = script(verb, &env, &[]);
        assert_eq!(out.status.code(), Some(2), "{verb:?}: {}", text(&out.stderr));
        assert!(text(&out.stderr).contains("usage:"), "{}", text(&out.stderr));
    }
    assert!(!log.exists(), "an unknown verb starts nothing");
    let source = stack("matrix-env.sh");
    assert!(source.contains("up | down | reset) . ../env-lock.sh; . ../env-up.sh; shale_env_lock"), "up, down and reset take the lock (DEV-034)");
    if have("flock") {
        assert!(!lock.exists());
        let out = script(&["down"], &env, &[]);
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(!std::fs::read_to_string(&lock).unwrap().trim().is_empty(), "the lock file holds the token of the run that took it");
    }
}

// spec: DEV-177
#[test]
fn dev_177_a_second_copy_has_its_own_project_port_and_folder_and_reset_touches_only_a_folder_it_made() {
    let dir = TestDir::new("matrix-env-copy");
    let fake = fake_compose(&dir);
    let log = dir.join("log");
    let lock = dir.join("lock");
    let data = dir.join("second");
    std::fs::create_dir_all(data.join(".work/seed-state")).unwrap();
    let env = [("SHALE_MATRIX_ENV_COMPOSE", fake.as_path()), ("FAKE_LOG", log.as_path()), ("SHALE_ENV_LOCK_FILE", lock.as_path()), ("SHALE_MATRIX_ENV_DIR", data.as_path())];
    let copy = [("SHALE_MATRIX_ENV_PROJECT", "shale-matrix-two"), ("SHALE_MATRIX_ENV_PORT", "19000")];
    // a folder that was not made by the script is refused, and nothing is stopped
    let refused = script(&["reset"], &env, &copy);
    assert_eq!(refused.status.code(), Some(1), "{}", text(&refused.stderr));
    assert!(text(&refused.stderr).contains("not touching it") && data.join(".work/seed-state").exists() && !log.exists());
    // the folder of the copy, made by the script (the marker), is reset: its project only, its seeding sessions go
    std::fs::write(data.join(".work/.shale-matrix-env"), "shale-matrix-two\n").unwrap();
    let done = script(&["reset"], &env, &copy);
    assert!(done.status.success(), "{}", text(&done.stderr));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("-p shale-matrix-two -f ") && calls.contains("down -v"), "{calls}");
    assert!(calls.contains(&format!("project=shale-matrix-two port=19000 oidc=19032 dir={}", data.display())), "the copy's own port, its provider port and folder: {calls}");
    assert!(!calls.contains("-p shale-matrix-env ") && !calls.contains("project=shale-matrix-env") && !calls.contains("18448"), "nothing of the first copy: {calls}");
    assert!(!data.join(".work/seed-state").exists());
    // the defaults are the first copy's
    std::fs::remove_file(&log).unwrap();
    let first = script(&["down"], &[("SHALE_MATRIX_ENV_COMPOSE", fake.as_path()), ("FAKE_LOG", log.as_path()), ("SHALE_ENV_LOCK_FILE", lock.as_path())], &[]);
    assert!(first.status.success(), "{}", text(&first.stderr));
    let calls = std::fs::read_to_string(&log).unwrap();
    assert!(calls.contains("-p shale-matrix-env ") && calls.contains("port=18448 oidc=18480"), "{calls}");
    // a bad value is refused before anything starts
    std::fs::remove_file(&log).unwrap();
    for bad in [
        [("SHALE_MATRIX_ENV_PROJECT", "Bad Name")],
        [("SHALE_MATRIX_ENV_PROJECT", "shale-matrix-Two")],
        [("SHALE_MATRIX_ENV_PROJECT", "somebodys-project")],
        [("SHALE_MATRIX_ENV_PROJECT", "shale-matrix-")],
        [("SHALE_MATRIX_ENV_PORT", "80x")],
        [("SHALE_MATRIX_ENV_DIR", "relative/folder")],
    ] {
        let out = script(&["status"], &env[..2], &bad);
        assert_eq!(out.status.code(), Some(2), "{bad:?}: {}", text(&out.stderr));
    }
    assert!(!log.exists());
}

// spec: DEV-177
#[test]
fn dev_177_the_token_verb_takes_only_a_seeded_user_and_no_other_word() {
    let dir = TestDir::new("matrix-env-token");
    let env = [("SHALE_MATRIX_ENV_COMPOSE", Path::new("true")), ("SHALE_MATRIX_ENV_DIR", &*dir)];
    for args in [&["token"][..], &["token", "anna", "extra"][..], &["token", "../x"][..], &["token", "Anna"][..], &["token", "nobody"][..], &["token", "anna"][..]] {
        let out = script(args, &env, &[]);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {}", text(&out.stderr));
    }
    assert!(stack("matrix-env.sh").contains("--data-binary @-"), "the password goes in on standard input, not on a command line");
}

// spec: DEV-177
#[test]
fn dev_177_the_pretend_provider_and_browser_sign_a_user_in_and_refuse_every_foreign_address() {
    if !have("python3") || !have("curl") {
        eprintln!("skipping: python3 and curl are needed for the stand-ins of the sign-in");
        return;
    }
    let out = Command::new("python3").arg("-I").env("PYTHONDONTWRITEBYTECODE", "1").arg(root().join("tests/matrix_env_script/stand_ins.py")).arg(root()).output().unwrap();
    assert!(out.status.success() && text(&out.stdout).contains("stand-ins ok"), "{}\n{}", text(&out.stdout), text(&out.stderr));
}

// spec: DEV-177
#[test]
fn dev_177_the_seeding_scripts_are_python_the_users_are_invented_and_no_fixture_names_a_real_host() {
    if have("python3") {
        for file in ["seed/seed.py", "seed/provider.py"] {
            let out = Command::new("python3").arg("-I").arg("-c").arg("import ast, sys; ast.parse(open(sys.argv[1], encoding='utf-8').read())").arg(root().join("tests/matrix-env").join(file)).output().unwrap();
            assert!(out.status.success(), "{file}: {}", text(&out.stderr));
        }
    }
    let users = stack("seed/users.json");
    for name in ["Anna Vogt", "Tom Berger", "Grace Lindqvist"] {
        assert!(users.contains(name), "{name}");
    }
    let mut files = Vec::new();
    collect(&root().join("tests/matrix-env"), &mut files);
    collect(&root().join("tests/matrix_env_script"), &mut files);
    assert!(files.len() >= 10, "{files:?}");
    for file in files {
        let body = std::fs::read_to_string(&file).unwrap();
        for word in ["rabalyn", "gaia", "home.", "matrix.org", "@gmail", "example.com", "example.org"] {
            assert!(!body.contains(word), "{} names {word}", file.display());
        }
        for part in body.split("://").skip(1) {
            let host: String = part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect();
            let ok = host.ends_with(".test") || host.ends_with(".example") || host.ends_with(".invalid") || ["localhost", "127.0.0.1", "0.0.0.0", ""].contains(&host.as_str());
            assert!(ok, "{} names the host {host:?}: only *.test and *.example are allowed", file.display());
        }
    }
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        if path.is_dir() {
            if name != "certs" && name != ".work" {
                collect(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}
