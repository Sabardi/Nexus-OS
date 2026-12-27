//! Two-step sign-in with time-based codes (RFC 6238) and recovery codes.

use hmac::{Hmac, Mac};
use sha1::Sha1;

use crate::secrets::random_bytes;

const STEP_SECONDS: i64 = 30;
const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn base32(bytes: &[u8]) -> String {
    let mut text = String::new();
    let (mut buffer, mut bits) = (0_u32, 0);
    for byte in bytes {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            text.push(char::from(ALPHABET[(buffer >> bits) as usize & 31]));
        }
    }
    if bits > 0 {
        text.push(char::from(ALPHABET[(buffer << (5 - bits)) as usize & 31]));
    }
    text
}

fn from_base32(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let (mut buffer, mut bits) = (0_u32, 0);
    for c in text.bytes() {
        buffer = (buffer << 5) | u32::try_from(ALPHABET.iter().position(|a| *a == c)?).ok()?;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits) as u8);
        }
    }
    Some(bytes)
}

/// A new shared secret, in the form that authenticator apps accept.
pub fn new_secret() -> String {
    base32(&random_bytes::<20>())
}

/// Address that authenticator apps read from a QR code.
pub fn enrollment_url(username: &str, secret: &str) -> String {
    format!("otpauth://totp/NEXUS%20OS:{username}?secret={secret}&issuer=NEXUS%20OS")
}

fn code_at(key: &[u8], step: i64) -> Option<String> {
    let mut mac = Hmac::<Sha1>::new_from_slice(key).ok()?;
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let offset = usize::from(hash[19] & 15);
    let number = u32::from_be_bytes([hash[offset] & 0x7f, hash[offset + 1], hash[offset + 2], hash[offset + 3]]);
    Some(format!("{:06}", number % 1_000_000))
}

/// The code an authenticator app shows at `unix_time`.
pub fn code(secret: &str, unix_time: i64) -> Option<String> {
    code_at(&from_base32(secret)?, unix_time / STEP_SECONDS)
}

/// The time step a code belongs to. Allows clocks to differ by one step.
pub fn matching_step(secret: &str, code: &str, unix_time: i64) -> Option<i64> {
    let key = from_base32(secret)?;
    let now = unix_time / STEP_SECONDS;
    (now - 1..=now + 1).find(|step| code_at(&key, *step).is_some_and(|expected| expected == code))
}

pub fn new_recovery_codes() -> Vec<String> {
    (0..8)
        .map(|_| {
            let text = base32(&random_bytes::<10>());
            format!("{}-{}-{}-{}", &text[..4], &text[4..8], &text[8..12], &text[12..])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_published_test_vectors() {
        let secret = base32(b"12345678901234567890");
        for (time, expected) in
            [(59, "287082"), (1_111_111_109, "081804"), (1_234_567_890, "005924"), (20_000_000_000, "353130")]
        {
            assert_eq!(code(&secret, time).unwrap(), expected);
        }
        assert_eq!(from_base32(&secret).unwrap(), b"12345678901234567890");
    }

    #[test]
    fn accepts_neighbouring_steps_only() {
        let secret = new_secret();
        let code = code(&secret, 900).unwrap();
        assert_eq!(matching_step(&secret, &code, 930), Some(30));
        assert_eq!(matching_step(&secret, &code, 870), Some(30));
        assert_ne!(matching_step(&secret, &code, 1200), Some(30));
        assert_eq!(new_recovery_codes().len(), 8);
    }
}
