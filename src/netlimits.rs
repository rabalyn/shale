//! The limits of one connection and of one run (SEC-072, SEC-078, ADR-0065 section 5.5): the numbers both transports of
//! the connection core share, the broker for confined programs (`broker`) and the host-opened streams of extensions
//! (`connect`). They live here so that neither names the other.

use std::time::Duration;

/// How long a connection to one address may take to be made.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// A connection with no byte moving either way for this long is closed.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(120);

/// How long a peer may take to say what it wants (the SOCKS handshake, the first bytes of a connection).
#[cfg(unix)]
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

/// The bytes one run may move, both ways, over all its connections: 2 GiB.
pub const RUN_BUDGET: u64 = 2 << 30;

/// The most connections (or streams) one sandbox or one extension has open at once.
pub const MAX_CONNECTIONS: usize = 8;

#[cfg(test)]
mod tests {
    use super::*;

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
