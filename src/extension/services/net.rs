//! The files of a layout proposal through the add-on's own connection (EXT-101): [`NetFetch`] runs the `http/request` of a
//! file entry for its account, with `to_blob`, into the add-on's spool, and hands the bytes to the writer of the note once the
//! size cap and the hash were checked. The blob is dropped by the spool when it was taken.

use crate::addons::layout_note::files::Fetch;
use crate::extension::net::NetService;
use crate::extension::services::spool::Spool;
use shale_source_protocol::validate::Validate;
use shale_source_protocol::HttpRequest;
use std::sync::Arc;

/// Runs file requests through `net` into `spool`.
pub struct NetFetch {
    pub net: Arc<NetService>,
    pub spool: Arc<Spool>,
}

impl Fetch for NetFetch {
    fn fetch(&self, request: &HttpRequest, max_bytes: u64) -> Result<Option<Vec<u8>>, String> {
        request.validate().map_err(|e| e.to_string())?;
        let (status, blob) = self.net.http_blob(request, max_bytes).map_err(|e| e.message)?;
        let bytes = self.spool.take(&blob, max_bytes).map_err(|e| e.to_string())?;
        match status {
            200..=299 => Ok(Some(bytes)),
            // (a file the token may not read or that is gone is one answer: not readable, ZAM-008)
            403 | 404 => Ok(None),
            other => Err(format!("the server answered {other} for a file")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connect::{ConnectAccount, Credentials, Grant};
    use crate::extension::net::NetAccount;
    use crate::http_curl::tests::{has_curl, mock_http};
    use serde_json::json;
    use shale_source_protocol::framing::{Id, Message, Request};
    use std::sync::mpsc::channel;

    fn setup(tag: &str, base: &str, spool_cap: u64) -> (NetFetch, Arc<NetService>, Arc<Spool>, test_dir::TestDir) {
        let dir = test_dir::TestDir::new(&format!("ext-netfetch-{tag}"));
        let net = Arc::new(NetService::new());
        net.add_account("work", NetAccount { connect: ConnectAccount { grant: Grant::new().own_url(base).unwrap(), credentials: Credentials::None }, streams: None });
        let spool = Arc::new(Spool::new(&dir.join("spool")).unwrap());
        net.set_spool(Arc::clone(&spool), spool_cap);
        (NetFetch { net: Arc::clone(&net), spool: Arc::clone(&spool) }, net, spool, dir)
    }

    fn request(url: &str) -> HttpRequest {
        HttpRequest { account: "work".into(), method: "GET".into(), url: url.into(), headers: vec![], body: None, follow: true, to_blob: true, from_input: None, from_output: None, tail_bytes: None }
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_file_comes_through_the_account_into_the_spool_and_the_blob_is_dropped_when_it_was_taken() {
        if !has_curl() {
            return;
        }
        let (base, _server) = mock_http(4, |_, path, _, _| match path {
            "/ok" => (200, "FILEBYTES".into()),
            "/gone" => (404, "no".into()),
            "/denied" => (403, "no".into()),
            _ => (500, "boom".into()),
        });
        let (fetch, _net, spool, _dir) = setup("fetch", &base, 1 << 20);
        assert_eq!(fetch.fetch(&request(&format!("{base}/ok")), 100).unwrap().as_deref(), Some(&b"FILEBYTES"[..]));
        assert_eq!(spool.size(), 0, "dropped once taken");
        assert_eq!(fetch.fetch(&request(&format!("{base}/gone")), 100).unwrap(), None, "a file the source does not give");
        assert_eq!(fetch.fetch(&request(&format!("{base}/denied")), 100).unwrap(), None);
        assert!(fetch.fetch(&request(&format!("{base}/boom")), 100).unwrap_err().contains("500"));
        assert_eq!(spool.size(), 0);
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_body_over_the_cap_is_refused_and_a_request_without_a_spool_or_a_blob_flag_is_not_a_file() {
        if !has_curl() {
            return;
        }
        let (base, _server) = mock_http(2, |_, _, _, _| (200, "x".repeat(100)));
        let (fetch, net, spool, _dir) = setup("cap", &base, 1 << 20);
        let err = fetch.fetch(&request(&format!("{base}/big")), 10).unwrap_err();
        assert!(err.contains("bigger") || err.contains("more than"), "{err}");
        assert_eq!(spool.size(), 0);
        // a net service that has no spool refuses `to_blob`
        let bare = NetService::new();
        bare.add_account("work", NetAccount { connect: ConnectAccount { grant: Grant::new().own_url(&base).unwrap(), credentials: Credentials::None }, streams: None });
        assert!(bare.http_blob(&request(&format!("{base}/x")), 10).unwrap_err().message.contains("spool"));
        // `http/request` with `to_blob` answers with the blob handle and no body in the message
        let (tx, rx) = channel();
        net.handle(&Request { id: Id::Number(1), method: shale_source_protocol::methods::HTTP_REQUEST.into(), params: json!(request(&format!("{base}/y"))) }, &tx);
        let Message::Response(r) = rx.recv().unwrap() else { panic!("an answer") };
        let answer = r.outcome.unwrap();
        assert_eq!(answer["status"], 200);
        assert_eq!(answer["blob"]["size"], 100);
        assert!(answer.get("body_base64").is_none_or(|b| b.as_str() == Some("")), "{answer}");
        let blob: shale_source_protocol::BlobHandle = serde_json::from_value(answer["blob"].clone()).unwrap();
        assert_eq!(spool.take(&blob, 1000).unwrap().len(), 100);
    }

    // spec: EXT-101
    #[test]
    fn ext_101_a_body_shorter_than_its_content_length_is_an_error_and_leaves_no_blob() {
        use std::io::{Read, Write};
        if !has_curl() {
            return;
        }
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = crate::test_net::accept(&listener).unwrap();
            let _ = stream.read(&mut [0u8; 4096]);
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nabc").unwrap();
        });
        let (fetch, _net, spool, _dir) = setup("short", &base, 1 << 20);
        let err = fetch.fetch(&request(&format!("{base}/file")), 1000).unwrap_err();
        assert!(err.contains("cut short"), "{err}");
        assert_eq!(spool.size(), 0);
        server.join().unwrap();
    }
}
