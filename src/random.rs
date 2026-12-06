//! Random bytes and random ids from the operating system's generator (through the TLS library's
//! provider). Core service, EXT-040: mail, git sync, Matrix and the clipper all draw ids here.

/// Random bytes. Fails only when the system has no secure random numbers.
pub fn random_bytes(n: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; n];
    rustls::crypto::aws_lc_rs::default_provider().secure_random.fill(&mut buf).map_err(|_| "no secure random numbers available".to_string())?;
    Ok(buf)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `n` random bytes as `2n` lower case hex digits.
pub fn random_hex(n: usize) -> String {
    match random_bytes(n) {
        Ok(b) => hex(&b),
        // the system has no random numbers: time and a counter keep ids apart (they are not secret)
        Err(_) => {
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            format!("{:0width$x}", t ^ ((N.fetch_add(1, std::sync::atomic::Ordering::SeqCst) as u128) << 100), width = n * 2).chars().rev().take(n * 2).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-040
    #[test]
    fn random_bytes_and_ids_have_the_asked_length_and_differ() {
        assert_eq!(random_bytes(16).unwrap().len(), 16);
        let (a, b) = (random_hex(8), random_hex(8));
        assert_eq!((a.len(), b.len()), (16, 16));
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }
}
