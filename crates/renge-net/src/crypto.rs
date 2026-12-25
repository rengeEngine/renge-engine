//! The two pieces of cryptography the network code needs itself; TLS and QUIC
//! have their own (`ring`, through rustls and quinn).

use ring::rand::SecureRandom;

/// The SHA-256 digest of `data` (certificate pinning).
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let digest = ring::digest::digest(&ring::digest::SHA256, data);
    digest.as_ref().try_into().expect("SHA-256 is 32 bytes")
}

/// Fills `buf` with random bytes from the system.
pub fn random_bytes(buf: &mut [u8]) -> Result<(), ring::error::Unspecified> {
    ring::rand::SystemRandom::new().fill(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_of_abc_is_the_published_one() {
        let hex: String = sha256(b"abc").iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(hex, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn random_bytes_fill_the_buffer() {
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        random_bytes(&mut a).unwrap();
        random_bytes(&mut b).unwrap();
        assert_ne!(a, b);
        assert_ne!(a, [0u8; 32]);
    }
}
