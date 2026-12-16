//! The limits of one connection and of one run (SEC-072, SEC-078, ADR-0065 section 5.5): the numbers both transports of
//! the connection core share, the broker for confined programs (`broker`) and the host-opened streams of extensions
//! (`connect`). They live here so that neither names the other.

use std::time::Duration;

/// How long a connection may take to be made, over all the addresses of the server together (SEC-099).
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How long curl waits for the broker to connect on its behalf (`--connect-timeout`): a little longer than the broker's own
/// [`CONNECT_TIMEOUT`], so that the broker's answer (refused, timed out) reaches curl before curl gives up itself (SEC-099).
pub const CURL_CONNECT_TIMEOUT: Duration = Duration::from_secs(CONNECT_TIMEOUT.as_secs() + 5);

/// A connection with no byte moving either way for this long is closed.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(120);

/// How long a peer may take to say what it wants (the SOCKS handshake, the first bytes of a connection).
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// The bytes one run may move, both ways, over all its connections: 2 GiB.
pub const RUN_BUDGET: u64 = 2 << 30;

/// The most connections (or streams) one sandbox or one extension has open at once.
pub const MAX_CONNECTIONS: usize = 8;

#[cfg(test)]
mod tests {
    use super::*;

    // spec: SEC-099
    #[test]
    fn sec_099_curl_waits_longer_than_the_broker() {
        assert!(CURL_CONNECT_TIMEOUT > CONNECT_TIMEOUT);
    }

    // spec: SEC-072
    #[test]
    fn sec_072_the_limits_are_the_numbers_of_the_adr() {
        assert_eq!(CONNECT_TIMEOUT, Duration::from_secs(10));
        assert_eq!(IDLE_TIMEOUT, Duration::from_secs(120));
        #[cfg(unix)]
        assert_eq!(HANDSHAKE_TIMEOUT, Duration::from_secs(5));
        assert_eq!(RUN_BUDGET, 2 * 1024 * 1024 * 1024);
        assert_eq!(MAX_CONNECTIONS, 8);
    }
}
