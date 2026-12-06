//! Download of a public media file for the picture cache, the social feeds and the clipper: https
//! only, no login is sent, only servers on the public internet. Core service, EXT-040.

use crate::http_curl::{self, check_url};

/// The biggest media file Shale downloads.
pub const MAX_MEDIA_BYTES: u64 = 64_000_000;

/// Download a media file (no login is sent). At most `MAX_MEDIA_BYTES`. Returns the bytes and
/// the content type, if the server named one.
pub fn download(url: &str) -> Result<(Vec<u8>, Option<String>), String> {
    download_up_to(url, MAX_MEDIA_BYTES)
}

/// Like `download`, with a smaller or larger limit (tests use a small one).
pub fn download_up_to(url: &str, limit: u64) -> Result<(Vec<u8>, Option<String>), String> {
    check_url(url)?;
    // the address comes from a post or a note: only servers on the public internet (SEC-050)
    let r = http_curl::request_bytes_public("GET", url, &[], limit)?;
    if !(200..300).contains(&r.status) {
        return Err(format!("the server answered with status {}", r.status));
    }
    if r.body.is_empty() {
        return Err("the file is empty".into());
    }
    Ok((r.body, r.content_type))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-040, SEC-050
    #[test]
    fn a_download_from_this_computer_or_its_network_is_refused_before_anything_is_asked() {
        crate::netguard::ENFORCE.with(|e| e.set(true));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://127.0.0.1:{}/x.png", listener.local_addr().unwrap().port());
        let e = download(&url).unwrap_err();
        assert!(e.contains("not on the internet"), "{e}");
        assert!(listener.accept().is_err(), "nothing connected to the server on this computer");
        assert!(download("https://[::1]/x.png").unwrap_err().contains("not on the internet"));
        assert!(download("https://192.168.1.5/x.png").unwrap_err().contains("not on the internet"));
        crate::netguard::ENFORCE.with(|e| e.set(false));
    }
}
