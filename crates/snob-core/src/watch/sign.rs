use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::secret::Secret;

pub const HEADER: &str = "X-Snob-Signature";

pub fn sign(body: &str, key: &Secret) -> String {
    sign_bytes(body.as_bytes(), key.expose().as_bytes())
}

pub fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let differing = a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y));
    std::hint::black_box(differing) == 0
}

fn sign_bytes(body: &[u8], key: &[u8]) -> String {
    let mut mac = <Hmac<Sha256>>::new_from_slice(key).expect("HMAC accepts a key of any length");
    mac.update(body);

    let digest = mac.finalize().into_bytes();
    let mut hex = String::with_capacity(7 + digest.len() * 2);
    hex.push_str("sha256=");
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_matches_the_published_test_vector() {
        assert_eq!(
            sign_bytes(b"Hi There", &[0x0b; 20]),
            "sha256=b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }

    #[test]
    fn it_handles_a_key_longer_than_the_block() {
        assert_eq!(
            sign_bytes(
                b"Test Using Larger Than Block-Size Key - Hash Key First",
                &[0xaa; 131]
            ),
            "sha256=60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn the_public_signature_is_the_one_the_vectors_check() {
        let key = "a shared secret";
        assert_eq!(
            sign("a body", &Secret::from(key.to_string())),
            sign_bytes(b"a body", key.as_bytes())
        );
    }

    #[test]
    fn a_body_that_differs_by_one_byte_signs_differently() {
        let key = Secret::from("shared".to_string());
        assert_ne!(sign(r#"{"a":1}"#, &key), sign(r#"{"a":2}"#, &key));
    }

    #[test]
    fn a_different_key_signs_differently() {
        let body = r#"{"a":1}"#;
        assert_ne!(
            sign(body, &Secret::from("one".to_string())),
            sign(body, &Secret::from("two".to_string()))
        );
    }

    #[test]
    fn the_value_is_a_prefixed_hex_digest() {
        let value = sign("anything", &Secret::from("k".to_string()));
        let hex = value
            .strip_prefix("sha256=")
            .expect("the prefix is part of it");
        assert_eq!(hex.len(), 64, "SHA-256 is 32 bytes");
        assert!(
            hex.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_uppercase())
        );
    }

    #[test]
    fn secrets_are_compared_whole() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
        assert!(!same(b"abc", b"ab"));
        assert!(!same(b"", b"a"));
    }
}
