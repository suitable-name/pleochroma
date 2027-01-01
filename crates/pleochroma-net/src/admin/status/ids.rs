//! Ids, the time and fingerprint conventions, and the one type that carries a secret.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use zeroize::Zeroize;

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
/// `token` and `link` are secrets: the manual [`fmt::Debug`] prints neither, and both are
/// wiped from memory when the value is dropped.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuedToken {
    /// Names this code for `CoordinatorEvent::TokenClaimed` and cancelling.
    pub id: TokenId,
    /// The one-time code. Secret.
    pub token: String,
    /// The pairing link that carries the code and the coordinator's addresses. Secret.
    pub link: String,
    /// The name the coordinator stored with the code (the name the new device gets), as it
    /// cleaned it. A dialog shows this and never works the default name out a second time.
    pub name: String,
    /// How many seconds the code still works, counted when the reply was written. A
    /// duration, not a point in time: the receiver counts it down on its own clock, so a
    /// clock that differs from the coordinator's shows no skewed countdown. The coordinator's
    /// own check is the one that counts.
    pub expires_in_secs: u64,
}

impl fmt::Debug for IssuedToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IssuedToken")
            .field("id", &self.id)
            .field("token", &"<redacted>")
            .field("link", &"<redacted>")
            .field("name", &self.name)
            .field("expires_in_secs", &self.expires_in_secs)
            .finish()
    }
}

impl Drop for IssuedToken {
    fn drop(&mut self) {
        #[cfg(test)]
        let before = (self.token.clone(), self.link.clone());
        self.token.zeroize();
        self.link.zeroize();
        #[cfg(test)]
        wipe_seam::record(before, (self.token.clone(), self.link.clone()));
    }
}

/// Test seam: what each dropped [`IssuedToken`] held before and after its drop wiped it. A
/// dropped value cannot be looked at again, so the drop itself reports here.
#[cfg(test)]
mod wipe_seam {
    use std::cell::RefCell;

    /// The token and the link of one value.
    pub(super) type Secrets = (String, String);

    thread_local! {
        static DROPS: RefCell<Vec<(Secrets, Secrets)>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn record(before: Secrets, after: Secrets) {
        DROPS.with(|drops| drops.borrow_mut().push((before, after)));
    }

    /// Every drop seen on this thread since the last call, oldest first.
    pub(super) fn take() -> Vec<(Secrets, Secrets)> {
        DROPS.with(|drops| std::mem::take(&mut *drops.borrow_mut()))
    }
}

impl IssuedToken {
    /// Takes the code and the link out of the value (leaving empty strings behind, so
    /// [`Drop`] has nothing left to wipe). The caller owns the secrets from here on and
    /// must wipe them itself.
    #[must_use]
    pub fn take_secrets(&mut self) -> (String, String) {
        (
            std::mem::take(&mut self.token),
            std::mem::take(&mut self.link),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Debug` redacts the code and the link while serde still carries them, and the
    /// lifetime is a count of seconds, not a point in time of the coordinator's clock.
    #[test]
    fn issued_token_debug_is_redacted() {
        let issued = IssuedToken {
            id: TokenId(5),
            token: "SECRET-TOKEN-VALUE".to_string(),
            link: "pleochroma://pair?t=SECRET-TOKEN-VALUE".to_string(),
            name: "Attic PC".to_string(),
            expires_in_secs: 180,
        };
        let text = format!("{issued:?}");
        assert!(!text.contains("SECRET"));
        assert!(text.contains("<redacted>"));
        assert!(text.contains("TokenId(5)"));
        assert!(text.contains("Attic PC"));
        // serde still carries the secret, because the dialog needs it.
        let json = serde_json::to_string(&issued).unwrap();
        let back: IssuedToken = serde_json::from_str(&json).unwrap();
        assert_eq!(back, issued);
        // The lifetime is a count of seconds, not a point in time of the coordinator's clock.
        assert!(json.contains("\"expires_in_secs\":180"), "{json}");
        assert!(json.contains("\"name\":\"Attic PC\""), "{json}");
        let bytes = postcard::to_allocvec(&issued).unwrap();
        assert_eq!(postcard::from_bytes::<IssuedToken>(&bytes).unwrap(), issued);
    }

    /// The secrets leave the value only through `take_secrets`, which leaves nothing for the
    /// drop to wipe; the drop itself wipes what is still there.
    #[test]
    fn issued_token_secrets_are_taken_and_wiped_on_drop() {
        let mut issued = IssuedToken {
            id: TokenId(1),
            token: "SECRET-A".to_string(),
            link: "pleochroma://pair?t=SECRET-A".to_string(),
            name: "x".to_string(),
            expires_in_secs: 1,
        };
        let (token, link) = issued.take_secrets();
        assert_eq!(token, "SECRET-A");
        assert_eq!(link, "pleochroma://pair?t=SECRET-A");
        assert!(issued.token.is_empty() && issued.link.is_empty());

        drop(issued);
        let _ = wipe_seam::take();
    }

    /// Dropping the value wipes the secrets it still holds (the drop itself reports through
    /// the test seam what it held and what was left), and a value whose secrets were taken
    /// leaves nothing for the drop to wipe.
    #[test]
    fn dropping_an_issued_token_wipes_its_secrets() {
        let _ = wipe_seam::take();
        let copy = IssuedToken {
            id: TokenId(2),
            token: "SECRET-B".to_string(),
            link: "pleochroma://pair?t=SECRET-B".to_string(),
            name: "y".to_string(),
            expires_in_secs: 1,
        };
        drop(copy);
        let drops = wipe_seam::take();
        assert_eq!(drops.len(), 1);
        let (before, after) = &drops[0];
        assert_eq!(before.0, "SECRET-B");
        assert_eq!(before.1, "pleochroma://pair?t=SECRET-B");
        assert!(after.0.is_empty() && after.1.is_empty(), "left {after:?}");

        let mut issued = IssuedToken {
            id: TokenId(3),
            token: "SECRET-C".to_string(),
            link: "l".to_string(),
            name: "z".to_string(),
            expires_in_secs: 1,
        };
        let (token, _link) = issued.take_secrets();
        drop(issued);
        assert_eq!(token, "SECRET-C");
        let drops = wipe_seam::take();
        assert_eq!(drops.len(), 1);
        assert!(drops[0].0.0.is_empty() && drops[0].0.1.is_empty());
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
