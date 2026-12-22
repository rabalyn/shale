//! Digests every part of Shale shares: SHA-256 (as bytes or as lower case hex), SHA-1 (only to find a broken transfer) and FNV-1a (a
//! short stable file name for an address). Core service, EXT-040: no source module owns them.

/// The SHA-256 of bytes.
pub fn sha256(data: &[u8]) -> Vec<u8> {
    aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, data).as_ref().to_vec()
}

/// The SHA-256 of bytes as lower case hex.
pub fn sha256_hex(data: &[u8]) -> String {
    aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA256, data).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-1 of bytes as lower case hex, to compare with what a server says about a file (EXT-452). It only finds transfer errors: it is
/// no security check, SHA-1 is broken for that.
pub fn transfer_sha1_hex(data: &[u8]) -> String {
    aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA1_FOR_LEGACY_USE_ONLY, data).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// FNV-1a, 64 bit: a short stable file name for an address.
pub fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: EXT-040
    #[test]
    fn the_digests_are_the_standard_ones() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256_hex(b"abc"), abc);
        assert_eq!(sha256(b"abc").iter().map(|b| format!("{b:02x}")).collect::<String>(), abc);
        assert_eq!(transfer_sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(fnv("https://a.test/x.jpg"), fnv("https://a.test/x.jpg"));
        assert_ne!(fnv("https://a.test/x.jpg"), fnv("https://a.test/y.jpg"));
        assert_eq!(fnv(""), 0xcbf2_9ce4_8422_2325, "the FNV-1a offset basis");
    }
}
