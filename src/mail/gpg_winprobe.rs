//! TEMPORARY probe (not committed).
use super::*;

#[test]
fn winprobe_what_a_person_has() {
    let home = test_dir::TestDir::new("winprobe");
    let g = Gnupg { home: Some(home.to_path_buf()), ..Gnupg::system() };
    let never = AtomicBool::new(false);
    let mut out = String::from("\n===== PROBE\n");
    for s in [CryptoStandard::OpenPgp, CryptoStandard::Smime] {
        out.push_str(&format!("version {s:?}: {:?}\n", g.version(s)));
    }
    out.push_str(&format!("dirs(): {:?}\n", g.dirs()));
    out.push_str(&format!("agent_cache::read: {:?}\n", crate::mail::agent_cache::read(&g, &never)));
    out.push_str(&format!("real_home: {:?}\n", g.real_home(&never)));
    out.push_str(&format!("list_keys openpgp: {:?}\n", g.list_keys(CryptoStandard::OpenPgp, false, None, &never)));
    out.push_str(&format!("list_keys smime: {:?}\n", g.list_keys(CryptoStandard::Smime, false, None, &never)));
    out.push_str(&format!("verify garbage openpgp: {:?}\n", g.verify_detached(CryptoStandard::OpenPgp, b"junk", b"data", &never)));
    out.push_str(&format!("verify garbage smime: {:?}\n", g.verify_detached(CryptoStandard::Smime, b"junk", b"data", &never)));
    eprintln!("{out}===== END PROBE");
}
