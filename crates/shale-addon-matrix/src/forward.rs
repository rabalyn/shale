//! The forwarder between matrix-sdk's reqwest client and the connection broker (EXT-173, EXT-160, ADR-0065, ADR-0072 decision 2).
//!
//! The sandbox of the helper has no network and one unix socket, the broker's endpoint, which speaks SOCKS5. reqwest 0.13 cannot speak
//! SOCKS5 over a unix socket (its SOCKS proxy is TCP, `connect.rs` `connect_socks`), but `ClientBuilder::unix_socket` sends **every**
//! connection to one unix socket and still runs TLS over it for an `https` address (`connect.rs` `connect_local_transport`), with the
//! real host name in the TLS hello. This forwarder listens on that socket: it reads the first TLS record, takes the server name from it,
//! asks the broker for a connection to that name and the port the account's list gives for it, sends the buffered record on and copies
//! the bytes both ways. The TLS stays between reqwest and the server (the certificate is checked in the helper); the broker looks at
//! the same hello and refuses a name that is not the host it was asked for.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

/// The name of the forwarder's socket in the exchange folder's `out` (a short name: a unix socket's path is limited to about 100 bytes).
pub const FORWARD_SOCKET: &str = "f.sock";

/// What the forwarder asks for the port of a host of the account's list: `None` for a host that is not on it.
pub type PortOf = Arc<dyn Fn(&str) -> Option<u16> + Send + Sync>;

/// The most bytes of the first record the forwarder waits for (the broker reads at most 16 KiB too).
const MAX_FIRST: usize = 16 * 1024;

/// A cursor over bytes that never panics.
struct Cur<'a>(&'a [u8]);

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.0.len() < n {
            return None;
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Some(head)
    }

    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }
}

/// The server name of the ClientHello at the start of `buf`: `Ok(None)` while the record is not complete yet, an error when the bytes
/// are not a ClientHello with a server name.
pub fn sni_of(buf: &[u8]) -> Result<Option<String>, String> {
    let Some(&first) = buf.first() else { return Ok(None) };
    if first != 0x16 {
        return Err("the connection does not start with a TLS handshake".to_string());
    }
    if buf.len() < 5 {
        return Ok(None);
    }
    let len = usize::from(u16::from_be_bytes([buf[3], buf[4]]));
    if buf.len() < 5 + len {
        return Ok(None);
    }
    match hello_name(&buf[5..5 + len]) {
        Some(Some(name)) => Ok(Some(name)),
        Some(None) => Err("the TLS hello names no server".to_string()),
        None => Err("the TLS hello cannot be read".to_string()),
    }
}

/// `None`: not a readable ClientHello; `Some(None)`: no server name in it.
fn hello_name(handshake: &[u8]) -> Option<Option<String>> {
    let mut c = Cur(handshake);
    if c.u8()? != 1 {
        return None;
    }
    c.take(3)?; // length
    c.take(2)?; // version
    c.take(32)?; // random
    let n = usize::from(c.u8()?);
    c.take(n)?; // session id
    let n = usize::from(c.u16()?);
    c.take(n)?; // cipher suites
    let n = usize::from(c.u8()?);
    c.take(n)?; // compression
    let n = usize::from(c.u16()?);
    let mut extensions = Cur(c.take(n)?);
    while !extensions.0.is_empty() {
        let kind = extensions.u16()?;
        let n = usize::from(extensions.u16()?);
        let data = extensions.take(n)?;
        if kind == 0 {
            let mut list = Cur(data);
            list.u16()?;
            if list.u8()? != 0 {
                return None;
            }
            let n = usize::from(list.u16()?);
            let name = String::from_utf8(list.take(n)?.to_vec()).ok()?;
            return Some(Some(name.to_ascii_lowercase()));
        }
    }
    Some(None)
}

/// SOCKS5 `CONNECT` to `host` and `port` (a name, no authentication) on `stream`, which is connected to the broker's endpoint: `Ok`
/// when the broker made the connection, else its reason in words.
pub async fn socks_connect<S: AsyncRead + AsyncWrite + Unpin>(stream: &mut S, host: &str, port: u16) -> Result<(), String> {
    let say = |e: io::Error| format!("the broker could not be spoken to: {e}");
    let len = u8::try_from(host.len()).map_err(|_| format!("the server name {host:?} is too long"))?;
    stream.write_all(&[5, 1, 0]).await.map_err(say)?;
    let mut chosen = [0u8; 2];
    stream.read_exact(&mut chosen).await.map_err(say)?;
    if chosen != [5, 0] {
        return Err("the broker did not accept the greeting".to_string());
    }
    let mut ask = vec![5, 1, 0, 3, len];
    ask.extend_from_slice(host.as_bytes());
    ask.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&ask).await.map_err(say)?;
    let mut answer = [0u8; 10];
    stream.read_exact(&mut answer).await.map_err(say)?;
    match (answer[0], answer[1]) {
        (5, 0) => Ok(()),
        (5, 2) => Err(format!("the broker refused {host}:{port}: not allowed for this program")),
        (5, code) => Err(format!("the broker did not make the connection to {host}:{port} (code {code})")),
        _ => Err("the broker's answer was not SOCKS5".to_string()),
    }
}

/// One connection of reqwest: find the server name, get the connection from the broker, copy.
async fn handle(mut client: UnixStream, broker: &Path, ports: &PortOf) -> Result<(), String> {
    let mut first = Vec::new();
    let host = loop {
        if let Some(name) = sni_of(&first)? {
            break name;
        }
        if first.len() >= MAX_FIRST {
            return Err("the first record is longer than 16 KiB".to_string());
        }
        let mut chunk = [0u8; 4096];
        let n = client.read(&mut chunk).await.map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("the client closed the connection before its hello".to_string());
        }
        first.extend_from_slice(&chunk[..n]);
    };
    let port = ports(&host).ok_or_else(|| format!("{host} is not one of the account's hosts"))?;
    let mut upstream = UnixStream::connect(broker).await.map_err(|e| format!("the broker's endpoint: {e}"))?;
    socks_connect(&mut upstream, &host, port).await?;
    upstream.write_all(&first).await.map_err(|e| e.to_string())?;
    tokio::io::copy_bidirectional(&mut client, &mut upstream).await.map(|_| ()).map_err(|e| e.to_string())
}

/// Listens on `socket` (a stale file of an earlier run is removed) and serves every connection with [`handle`]; `ports` says the port of each
/// host of the account's lists, asked at every connection so that a host that gets on a list later (EXT-172) is served. The listener ends the
/// process's use of the socket when the runtime stops. Returns once the socket is bound; it must be called inside a tokio runtime.
pub fn start(socket: &Path, broker: PathBuf, ports: PortOf) -> Result<(), String> {
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket).map_err(|e| format!("the forwarder's socket {}: {e}", socket.display()))?;
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let (broker, ports) = (broker.clone(), ports.clone());
            tokio::spawn(async move {
                // a refused or failed connection is the client's error (reqwest reports it); nothing is logged here
                let _ = handle(client, &broker, &ports).await;
            });
        }
    });
    Ok(())
}

#[cfg(test)]
#[path = "forward_tests.rs"]
mod tests;
