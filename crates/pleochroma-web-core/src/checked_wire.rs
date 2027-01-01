//! Wire types that refuse an invalid value while they are decoded.

/// Implements `Serialize` and `Deserialize` for a struct that derives both with
/// `#[serde(remote = "Self")]`.
///
/// The bytes are those of the derive. Decoding also runs the struct's `check` method and
/// refuses a value that fails it, so an invalid value never reaches the page.
macro_rules! checked_wire {
    ($name:ident) => {
        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                Self::serialize(self, serializer)
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = Self::deserialize(deserializer)?;
                value.check().map_err(serde::de::Error::custom)?;
                Ok(value)
            }
        }
    };
}

/// `Ok` when every number of `values` is finite, else `refusal`.
pub fn finite(values: &[f32], refusal: &'static str) -> Result<(), &'static str> {
    if values.iter().all(|value| value.is_finite()) {
        Ok(())
    } else {
        Err(refusal)
    }
}
