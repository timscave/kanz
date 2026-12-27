//! The tokens that let someone in.

use sha2::{Digest, Sha256};

/// How the token of a device starts, so that it is known for one wherever it turns up.
const OF_A_DEVICE: &str = "kanz_device_";

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Whether a text is 32 bytes as [`hex`] writes them.
fn is_hex(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|one| matches!(one, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn new_token() -> String {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    hex(&bytes)
}

/// For the key of a write that has none.
pub(crate) fn random_text() -> String {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    hex(&bytes)
}

/// A token for another machine of the owner's.
pub fn new_device_token() -> String {
    format!("{OF_A_DEVICE}{}", new_token())
}

/// Whether a text can be the token of a device at all.
pub fn is_device_token(text: &str) -> bool {
    text.strip_prefix(OF_A_DEVICE).is_some_and(is_hex)
}

/// What the file keeps of a connected app's token.
pub fn token_hash(token: &str) -> String {
    hex(&Sha256::digest(token))
}

/// Whether a text can be what [`token_hash`] gives.
pub(crate) fn is_token_hash(text: &str) -> bool {
    is_hex(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_token_of_a_device_has_a_form_of_its_own() {
        let token = new_device_token();
        assert_eq!(token.len(), "kanz_device_".len() + 64);
        assert!(is_device_token(&token));
        assert_ne!(token, new_device_token());
        let digits = &token["kanz_device_".len()..];
        for other in [
            "",
            "kanz_device_",
            digits,
            &new_token(),
            &format!("{token}0"),
            &token[..token.len() - 1],
            &format!(" {token}"),
            &format!("kanz_device_{}", "F".repeat(64)),
            &format!("kanz_device_{}", "é".repeat(32)),
        ] {
            assert!(!is_device_token(other), "{other}");
        }
        assert!(is_token_hash(&token_hash(&token)));
        assert!(!is_token_hash(&token));
    }
}
