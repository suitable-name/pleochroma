//! Serde for [`Design`] values that cross a wire or are stored as JSON: the native design
//! file text (`design_to_string` / `design_from_str`) is the one form.
//!
//! A derived type holds a design as
//! `#[serde(with = "crate::native::design_serde")] pub design: Design`.

use serde::{Deserialize, Deserializer, Serializer, de::Error as _, ser::Error as _};

use super::{DesignExtras, design_from_str, design_to_string};
use crate::design::Design;

/// Serializes `design` as its self-contained native design file text.
///
/// # Errors
///
/// The design-file writer's error text.
pub fn serialize<S: Serializer>(design: &Design, serializer: S) -> Result<S::Ok, S::Error> {
    let text = design_to_string(design, None, &DesignExtras::default())
        .map_err(|error| S::Error::custom(error.to_string()))?;
    serializer.serialize_str(&text)
}

/// Reads a design from its native design file text.
///
/// # Errors
///
/// The loader's error text.
pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Design, D::Error> {
    let text = String::deserialize(deserializer)?;
    design_from_str(&text)
        .map(|loaded| loaded.design)
        .map_err(|error| D::Error::custom(error.to_string()))
}
