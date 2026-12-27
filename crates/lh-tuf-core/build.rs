fn main() {
    println!("cargo:rerun-if-env-changed=OVERFIELD_ED25519_PUBKEY_HEX");

    const FORBIDDEN_TEST_VECTOR: &str =
        "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a";

    if let Ok(raw) = std::env::var("OVERFIELD_ED25519_PUBKEY_HEX") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            assert!(
                trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()),
                "OVERFIELD_ED25519_PUBKEY_HEX must be a valid 64-character hex string (32 bytes)"
            );
            assert!(
                !trimmed.eq_ignore_ascii_case(FORBIDDEN_TEST_VECTOR),
                "OVERFIELD_ED25519_PUBKEY_HEX must not be the forbidden RFC 8032 test-vector public key"
            );
        }
    }
}
