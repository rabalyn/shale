//! SEC-105: what Shale's LFS transfer takes from git's configuration.

use super::config::{add_missing, certificates, extra_headers};
use crate::git::tests::Env;
use crate::http_curl::Tls;
use std::path::{Path, PathBuf};

const BASE: &str = "https://lfs.example.org/a/b.git/info/lfs";

struct Setup {
    env: Env,
    vault: PathBuf,
    person: PathBuf,
    system: PathBuf,
    files: PathBuf,
}

fn setup(tag: &str) -> Setup {
    let mut env = Env::new(tag);
    let vault = env.folder("vault");
    env.git(&vault, &["init", "--quiet"]);
    let files = env.folder("certs");
    let (person, system) = (files.join("person-config"), files.join("system-config"));
    env.git.env.push(("GIT_CONFIG_GLOBAL".into(), person.clone().into_os_string()));
    env.git.env.push(("GIT_CONFIG_SYSTEM".into(), system.clone().into_os_string()));
    env.git.env.push(("GIT_CONFIG_NOSYSTEM".into(), "0".into()));
    Setup { env, vault, person, system, files }
}

impl Setup {
    fn file(&self, name: &str) -> PathBuf {
        let path = self.files.join(name);
        std::fs::write(&path, name).unwrap();
        path
    }

    /// Add `key = value` below `[http]` (or `[section]`) to the configuration file `config`.
    fn set(&self, config: &Path, section: &str, key: &str, value: &Path) {
        let value = value.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
        let before = std::fs::read_to_string(config).unwrap_or_default();
        std::fs::write(config, format!("{before}[{section}]\n\t{key} = \"{value}\"\n")).unwrap();
    }

    fn certificates(&self) -> Result<Tls, String> {
        certificates(&self.env.git, &self.vault, BASE)
    }
}

// spec: SEC-105
#[test]
fn sec_105_the_certificates_are_those_of_the_person_and_the_system_never_those_of_the_repository() {
    let s = setup("lfs-certs");
    let folder = s.files.join("authorities");
    std::fs::create_dir_all(&folder).unwrap();
    let (authority, client, key, theirs) = (s.file("ca.pem"), s.file("client.pem"), s.file("client.key"), s.file("repository.pem"));
    for key in ["sslCAInfo", "sslCAPath", "sslCert", "sslKey"] {
        s.env.git(&s.vault, &["config", &format!("http.{key}"), theirs.to_str().unwrap()]);
    }
    assert_eq!(s.certificates().unwrap(), Tls::default());
    s.set(&s.person, "http", "sslCAInfo", &authority);
    s.set(&s.person, "http \"https://lfs.example.org/\"", "sslCert", &client);
    s.set(&s.system, "http", "sslCAInfo", &theirs);
    s.set(&s.system, "http", "sslCAPath", &folder);
    s.set(&s.system, "http", "sslKey", &key);
    assert_eq!(s.certificates().unwrap(), Tls { ca_info: Some(authority), ca_path: Some(folder), cert: Some(client), key: Some(key) });
}

// spec: SEC-105
#[test]
fn sec_105_git_ssl_variables_win_over_the_configuration() {
    let mut s = setup("lfs-cert-vars");
    let folder = s.files.join("authorities");
    std::fs::create_dir_all(&folder).unwrap();
    let (authority, configured) = (s.file("variable.pem"), s.file("configured.pem"));
    s.set(&s.person, "http", "sslCAInfo", &configured);
    s.env.git.env.push(("GIT_SSL_CAINFO".into(), authority.clone().into_os_string()));
    s.env.git.env.push(("GIT_SSL_CAPATH".into(), folder.clone().into_os_string()));
    assert_eq!(s.certificates().unwrap(), Tls { ca_info: Some(authority), ca_path: Some(folder), cert: None, key: None });
}

// spec: SEC-105
#[test]
fn sec_105_a_certificate_file_that_cannot_be_read_is_an_error_in_words() {
    let s = setup("lfs-cert-unreadable");
    s.set(&s.person, "http", "sslCAInfo", &s.files.join("not-there.pem"));
    let error = s.certificates().unwrap_err();
    assert!(error.contains("not-there.pem") && error.contains("http.sslCAInfo") && error.contains("cannot read"), "{error}");
    s.set(&s.person, "http", "sslCAInfo", Path::new("relative.pem"));
    let error = s.certificates().unwrap_err();
    assert!(error.contains("not an absolute path"), "{error}");
}

// spec: SEC-105
#[test]
fn sec_105_extraheader_lines_are_checked_and_connection_headers_left_out() {
    let s = setup("lfs-extra-lines");
    let of = |line: &str| {
        s.env.git(&s.vault, &["config", "http.extraheader", line]);
        extra_headers(&s.env.git, &s.vault, BASE)
    };
    assert_eq!(of("Authorization: basic abc").unwrap(), ["Authorization: basic abc"]);
    assert!(of("Host: elsewhere").unwrap().is_empty());
    assert!(of("").unwrap().is_empty());
    for bad in ["no colon SECRET", "A B: c"] {
        let error = of(bad).unwrap_err();
        assert!(error.contains("http.extraheader") && !error.contains("SECRET"), "{error}");
    }
    let mut headers = vec!["Accept: a".to_string()];
    add_missing(&mut headers, &["accept: b".to_string(), "X: y".to_string()]);
    assert_eq!(headers, ["Accept: a", "X: y"]);
}
