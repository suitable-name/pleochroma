//! Ids, the time and fingerprint conventions, and the one type that carries a secret.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// Seconds since the unix epoch, UTC. The one time representation of this module.
pub type UnixSeconds = u64;

/// Characters of a hex fingerprint in its short form.
pub const FINGERPRINT_SHORT_LEN: usize = 8;

/// The short form of a hex fingerprint: its first [`FINGERPRINT_SHORT_LEN`] characters
/// (the whole string if it is shorter).
#[must_use]
pub fn fingerprint_short(hex: &str) -> String {
    hex.chars().take(FINGERPRINT_SHORT_LEN).collect()
}

/// Identifies one pending pairing code. Not secret: it names the code, it is not the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TokenId(pub u64);

/// Identifies one joined render computer (the coordinator registry's id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WorkerId(pub u32);

/// A job's durable id: 16 bytes, shown and serialized as 32 lowercase hex characters.
///
/// Converts from and to the wire job id (`[u8; 16]`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct JobId(pub [u8; 16]);

impl JobId {
    /// The 32-character lowercase hex form.
    #[must_use]
    pub fn to_hex(&self) -> String {
        crate::hex::encode(&self.0)
    }

    /// Parses the 32-character hex form (surrounding whitespace is ignored; either case).
    #[must_use]
    pub fn from_hex(s: &str) -> Option<Self> {
        crate::hex::decode_array(s.trim()).map(Self)
    }
}

impl fmt::Debug for JobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JobId({})", self.to_hex())
    }
}

impl fmt::Display for JobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl From<[u8; 16]> for JobId {
    fn from(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }
}

impl From<JobId> for [u8; 16] {
    fn from(id: JobId) -> Self {
        id.0
    }
}

impl Serialize for JobId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for JobId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::from_hex(&text)
            .ok_or_else(|| serde::de::Error::custom("a job id is 32 hex characters"))
    }
}

/// A freshly made pairing code, as the Connect dialog needs it.
///
/// `token` and `link` are secrets: the manual [`fmt::Debug`] prints neither.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuedToken {
    /// Names this code for `CoordinatorEvent::TokenClaimed` and cancelling.
    pub id: TokenId,
    /// The one-time code. Secret.
    pub token: String,
    /// The pairing link that carries the code and the coordinator's addresses. Secret.
    pub link: String,
    /// When the code stops working, by the coordinator's clock. A receiver whose clock
    /// differs shows a skewed countdown; the coordinator's own check is the one that counts.
    pub expires_at: UnixSeconds,
}

impl fmt::Debug for IssuedToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IssuedToken")
            .field("id", &self.id)
            .field("token", &"<redacted>")
            .field("link", &"<redacted>")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn issued_token_debug_is_redacted() {
        let issued = IssuedToken {
            id: TokenId(5),
            token: "SECRET-TOKEN-VALUE".to_string(),
            link: "pleochroma://pair?t=SECRET-TOKEN-VALUE".to_string(),
            expires_at: 1_700_000_180,
        };
        let text = format!("{issued:?}");
        assert!(!text.contains("SECRET"));
        assert!(text.contains("<redacted>"));
        assert!(text.contains("TokenId(5)"));
        // serde still carries the secret, because the dialog needs it.
        let json = serde_json::to_string(&issued).unwrap();
        let back: IssuedToken = serde_json::from_str(&json).unwrap();
        assert_eq!(back, issued);
        // The expiry is unix seconds, like every other time of this module.
        assert!(json.contains("\"expires_at\":1700000180"), "{json}");
    }

    #[test]
    fn job_id_hex_round_trip() {
        let id = JobId([0xab; 16]);
        assert_eq!(id.to_hex(), "ab".repeat(16));
        assert_eq!(JobId::from_hex(&id.to_hex()), Some(id));
        assert_eq!(JobId::from_hex("zz"), None);
        assert_eq!(JobId::from_hex(&"g".repeat(32)), None);
        let text = serde_json::to_string(&id).unwrap();
        assert_eq!(text, format!("\"{}\"", "ab".repeat(16)));
        assert_eq!(serde_json::from_str::<JobId>(&text).unwrap(), id);
        assert!(serde_json::from_str::<JobId>("\"abc\"").is_err());
        let raw: [u8; 16] = id.into();
        assert_eq!(JobId::from(raw), id);
    }

    /// `u8::from_str_radix` accepts a leading `+`, so a hand-written decoder let `+a` pass as
    /// a byte; an id must be exactly hex digits.
    #[test]
    fn job_id_from_hex_refuses_a_sign() {
        assert_eq!(JobId::from_hex(&"+a".repeat(16)), None);
        assert_eq!(JobId::from_hex(&"-a".repeat(16)), None);
        assert_eq!(JobId::from_hex(&"\u{e9}".repeat(16)), None);
        assert_eq!(JobId::from_hex(&"AB".repeat(16)), Some(JobId([0xab; 16])));
        assert!(serde_json::from_str::<JobId>(&format!("\"{}\"", "+a".repeat(16))).is_err());
    }

    #[test]
    fn fingerprint_short_is_the_first_characters() {
        assert_eq!(fingerprint_short(&"1234abcd".repeat(8)), "1234abcd");
        assert_eq!(fingerprint_short("ab"), "ab");
    }
}
