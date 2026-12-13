use super::*;
use test_dir::TestDir;

/// A TLS record with a ClientHello that names `host` (or none).
fn hello(host: Option<&str>) -> Vec<u8> {
    let mut extensions = Vec::new();
    // an extension before the name, so the walk has to skip one
    extensions.extend_from_slice(&[0x00, 0x2b, 0x00, 0x03, 0x02, 0x03, 0x04]);
    if let Some(host) = host {
        let name = host.as_bytes();
        let mut list = vec![0u8];
        list.extend_from_slice(&u16::try_from(name.len()).unwrap().to_be_bytes());
        list.extend_from_slice(name);
        let mut data = u16::try_from(list.len()).unwrap().to_be_bytes().to_vec();
        data.extend_from_slice(&list);
        extensions.extend_from_slice(&[0x00, 0x00]);
        extensions.extend_from_slice(&u16::try_from(data.len()).unwrap().to_be_bytes());
        extensions.extend_from_slice(&data);
    }
    let mut body = vec![0x03, 0x03];
    body.extend_from_slice(&[7u8; 32]);
    body.push(0); // session id
    body.extend_from_slice(&[0x00, 0x02, 0x13, 0x01]); // one cipher suite
    body.extend_from_slice(&[0x01, 0x00]); // compression
    body.extend_from_slice(&u16::try_from(extensions.len()).unwrap().to_be_bytes());
    body.extend_from_slice(&extensions);
    let mut handshake = vec![0x01];
    handshake.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes()[1..]);
    handshake.extend_from_slice(&body);
    let mut record = vec![0x16, 0x03, 0x01];
    record.extend_from_slice(&u16::try_from(handshake.len()).unwrap().to_be_bytes());
    record.extend_from_slice(&handshake);
    record
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime")
}

// spec: EXT-173
#[test]
fn ext_173_the_server_name_is_read_from_a_client_hello_and_a_short_record_waits() {
    let record = hello(Some("Matrix.Example.org"));
    assert_eq!(sni_of(&record), Ok(Some("matrix.example.org".to_string())));
    // every shorter prefix is "not yet", never a wrong name and never a panic
    for n in 0..record.len() {
        assert_eq!(sni_of(&record[..n]), Ok(None), "{n} bytes");
    }
    assert!(sni_of(&hello(None)).unwrap_err().contains("names no server"));
    assert!(sni_of(b"GET / HTTP/1.1\r\n").unwrap_err().contains("TLS"));
}

// spec: EXT-173
#[test]
fn ext_173_socks_connect_says_yes_or_the_brokers_refusal() {
    let rt = runtime();
    rt.block_on(async {
        for (code, expect) in [(0u8, Ok(())), (2, Err("not allowed"))] {
            let (mut ours, mut broker) = UnixStream::pair().unwrap();
            let server = tokio::spawn(async move {
                let mut greeting = [0u8; 3];
                broker.read_exact(&mut greeting).await.unwrap();
                assert_eq!(greeting, [5, 1, 0]);
                broker.write_all(&[5, 0]).await.unwrap();
                let mut head = [0u8; 5];
                broker.read_exact(&mut head).await.unwrap();
                assert_eq!(&head[..4], &[5, 1, 0, 3]);
                let mut rest = vec![0u8; usize::from(head[4]) + 2];
                broker.read_exact(&mut rest).await.unwrap();
                assert_eq!(&rest[..rest.len() - 2], b"hs.example");
                assert_eq!(&rest[rest.len() - 2..], &8448u16.to_be_bytes());
                broker.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
            });
            let got = socks_connect(&mut ours, "hs.example", 8448).await;
            server.await.unwrap();
            match expect {
                Ok(()) => assert_eq!(got, Ok(())),
                Err(words) => assert!(got.unwrap_err().contains(words)),
            }
        }
    });
}

// spec: EXT-173
#[test]
fn ext_173_the_forwarder_asks_the_broker_for_the_name_in_the_hello_and_refuses_a_name_off_the_list() {
    let dir = TestDir::new("matrix-forward");
    let (broker_socket, forward_socket) = (dir.path().join("b.sock"), dir.path().join("f.sock"));
    let rt = runtime();
    rt.block_on(async {
        // a broker that takes one SOCKS5 request, says yes and hands over what follows
        let listener = UnixListener::bind(&broker_socket).unwrap();
        let (seen_tx, seen_rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut greeting = [0u8; 3];
            s.read_exact(&mut greeting).await.unwrap();
            s.write_all(&[5, 0]).await.unwrap();
            let mut head = [0u8; 5];
            s.read_exact(&mut head).await.unwrap();
            let mut rest = vec![0u8; usize::from(head[4]) + 2];
            s.read_exact(&mut rest).await.unwrap();
            s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
            let record = hello(Some("hs.example"));
            let mut got = vec![0u8; record.len()];
            s.read_exact(&mut got).await.unwrap();
            let _ = seen_tx.send((String::from_utf8(rest[..rest.len() - 2].to_vec()).unwrap(), u16::from_be_bytes([rest[rest.len() - 2], rest[rest.len() - 1]]), got == record));
            s.write_all(b"pong").await.unwrap();
        });
        start(&forward_socket, broker_socket.clone(), Arc::new(|host: &str| (host == "hs.example").then_some(8448u16))).unwrap();
        // the account's host: the broker is asked for it with the account's port, the hello arrives unchanged, the answer comes back
        let mut c = UnixStream::connect(&forward_socket).await.unwrap();
        c.write_all(&hello(Some("hs.example"))).await.unwrap();
        let mut pong = [0u8; 4];
        c.read_exact(&mut pong).await.unwrap();
        assert_eq!(&pong, b"pong");
        assert_eq!(seen_rx.await.unwrap(), ("hs.example".to_string(), 8448, true));
        // a name that is not on the list never reaches the broker: the connection just ends
        let mut other = UnixStream::connect(&forward_socket).await.unwrap();
        other.write_all(&hello(Some("evil.example"))).await.unwrap();
        let mut rest = Vec::new();
        other.read_to_end(&mut rest).await.unwrap();
        assert!(rest.is_empty());
    });
}
