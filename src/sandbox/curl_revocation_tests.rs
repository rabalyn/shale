//! What curl of Windows does about a withdrawn certificate with the arguments that Shale gives it (SEC-107): a throw-away certificate authority
//! with a revocation list, and a server of this computer for each case. curl runs unconfined here, since only then can Windows fetch the list.

use super::REVOCATION;
use rcgen::{BasicConstraints, CertificateParams, CrlDistributionPoint, IsCa, Issuer, KeyIdMethod, KeyPair, KeyUsagePurpose, SerialNumber};
use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Authority = Issuer<'static, KeyPair>;

/// Answer every connection to a free port with `serve`; the port.
fn listen(serve: impl Fn(TcpStream) + Send + 'static) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || listener.incoming().flatten().for_each(&serve));
    port
}

fn answer(mut to: impl Read + Write, body: &[u8]) {
    // (a client that refuses the certificate goes away in the handshake)
    let mut request = [0; 4096];
    if to.read(&mut request).is_ok_and(|n| n > 0) {
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        let _ = to.write_all(head.as_bytes()).and_then(|()| to.write_all(body)).and_then(|()| to.flush());
    }
}

/// A server with a certificate of `ca` of the number `serial`, whose revocation list is at `list`; the port.
fn server(ca: &Authority, serial: u64, list: String) -> u16 {
    let mut params = CertificateParams::new(vec!["localhost".to_string()]).unwrap();
    params.serial_number = Some(SerialNumber::from(serial));
    params.use_authority_key_identifier_extension = true;
    params.crl_distribution_points = vec![CrlDistributionPoint { uris: vec![list] }];
    let key = KeyPair::generate().unwrap();
    let cert = params.signed_by(&key, ca).unwrap();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![cert.der().clone()], key).unwrap();
    let config = Arc::new(config);
    listen(move |stream| answer(rustls::StreamOwned::new(rustls::ServerConnection::new(config.clone()).unwrap(), stream), b"hello"))
}

/// A new authority with the name `name`, and the file `to` with its certificate.
fn authority(to: &Path, name: &str) -> (Authority, PathBuf) {
    let mut params = CertificateParams::new(Vec::new()).unwrap();
    params.distinguished_name.push(rcgen::DnType::CommonName, format!("Shale test {name} {}", std::process::id()));
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let key = KeyPair::generate().unwrap();
    std::fs::write(to, params.self_signed(&key).unwrap().pem()).unwrap();
    (Issuer::new(params, key), to.to_path_buf())
}

// spec: SEC-107
#[test]
fn sec_107_a_certificate_known_as_withdrawn_is_refused_and_one_whose_list_cannot_be_reached_is_not() {
    let dir = test_dir::TestDir::new("curl-revocation");
    let (ca, ca_file) = authority(&dir.join("ca.pem"), "with a list");
    // (one of its own: Windows remembers what it found out about the certificates of an authority)
    let (silent_ca, silent_ca_file) = authority(&dir.join("silent.pem"), "without a list");

    const WITHDRAWN: u64 = 7;
    let list = rcgen::CertificateRevocationListParams {
        this_update: rcgen::date_time_ymd(2020, 1, 1),
        next_update: rcgen::date_time_ymd(2099, 1, 1),
        crl_number: SerialNumber::from(1u64),
        issuing_distribution_point: None,
        revoked_certs: vec![rcgen::RevokedCertParams { serial_number: SerialNumber::from(WITHDRAWN), revocation_time: rcgen::date_time_ymd(2020, 1, 1), reason_code: None, invalidity_date: None }],
        key_identifier_method: KeyIdMethod::Sha256,
    };
    let list = list.signed_by(&ca).unwrap().der().to_vec();
    let lists = listen(move |stream| answer(stream, &list));
    let nowhere = crate::http_curl::tests::closed_port();
    // (Windows keeps a list by its address: a name of its own for every run)
    let name = format!("{}-{lists}.crl", std::process::id());
    let there = format!("http://127.0.0.1:{lists}/{name}");
    let gone = format!("http://127.0.0.1:{}/{name}", nowhere.port);

    let curl = |port: u16, ca_file: &Path, more: &[&str]| {
        let mut c = crate::program::unconfined("curl", crate::program::Why::TestOnly);
        let out = c.args(["-q", "-sS", "--noproxy", "*", "--max-time", "100", "--cacert"]).arg(ca_file).args(more).arg(format!("https://localhost:{port}/")).output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned() + &*String::from_utf8_lossy(&out.stderr))
    };
    let good = server(&ca, 1, there.clone());
    assert_eq!(curl(good, &ca_file, REVOCATION), (Some(0), "hello".to_string()));
    let withdrawn = server(&ca, WITHDRAWN, there);
    let (code, text) = curl(withdrawn, &ca_file, REVOCATION);
    // break: `--insecure` or `--ssl-no-revoke` in `REVOCATION`
    assert_eq!(code, Some(60), "known as withdrawn: {text}");
    let unknown = server(&silent_ca, 1, gone);
    let (code, text) = curl(unknown, &silent_ca_file, &[]);
    assert_eq!(code, Some(60), "without the argument Windows refuses what it cannot find out: {text}");
    // break: `REVOCATION` empty
    assert_eq!(curl(unknown, &silent_ca_file, REVOCATION), (Some(0), "hello".to_string()), "as on Linux and macOS");
}
