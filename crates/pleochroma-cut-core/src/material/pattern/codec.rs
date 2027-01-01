//! The JSON text a pattern is stored as (the vault's `material_pattern` and
//! `color_pattern_presets` rows, the design file's `[material.custom.pattern]` table).
//!
//! Everything read back is untrusted input (a hand-edited file, a newer build's row), so
//! [`decode_pattern`] refuses a newer version and checks the structure it parsed. Colors may be
//! unsolved in a stored pattern (a draft); geometry is validated when the pattern becomes zones
//! ([`ColorPattern::to_zoned`]).

use super::{
    ColorPattern, MAX_PATTERN_ZONES, PATTERN_BASE_FORMAT_VERSION, PATTERN_FORMAT_VERSION,
    PatternColor, PatternZone, ZoneColor,
};
use pleochroma::optics::materials::variants::MAX_VARIANT_BANDS;
use std::fmt;

/// The longest pattern text a reader accepts, in bytes (a pattern is a few kilobytes; this is
/// only a guard against garbage).
pub const MAX_PATTERN_TEXT_BYTES: usize = 1024 * 1024;

/// Serialized objects can add known defaults. A stored key with no representation in the
/// re-encoded document is newer data an editor must not overwrite.
fn covers_keys(stored: &serde_json::Value, documented: &serde_json::Value) -> bool {
    use serde_json::Value;
    match (stored, documented) {
        (Value::Object(stored), Value::Object(documented)) => stored.iter().all(|(key, value)| {
            documented
                .get(key)
                .is_some_and(|known| covers_keys(value, known))
        }),
        (Value::Array(stored), Value::Array(documented)) => {
            stored.len() == documented.len()
                && stored
                    .iter()
                    .zip(documented)
                    .all(|(value, known)| covers_keys(value, known))
        }
        (Value::Object(_) | Value::Array(_), _) => false,
        _ => true,
    }
}

/// Whether every key of the JSON text `stored` is in `documented`, the same value written again
/// by this build. `false` when either is no JSON.
#[must_use]
pub fn known_keys(stored: &str, documented: &str) -> bool {
    serde_json::from_str(stored)
        .ok()
        .zip(serde_json::from_str(documented).ok())
        .is_some_and(|(stored, documented)| covers_keys(&stored, &documented))
}

/// Why a pattern that parsed cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatternInvalid {
    /// The format version is below [`PATTERN_BASE_FORMAT_VERSION`].
    FormatVersion(u32),
    /// The pattern holds more zones than [`MAX_PATTERN_ZONES`].
    TooManyZones,
    /// The edge softness is not a number of zero or more.
    Softness,
    /// A color holds a value that is not a number.
    NotANumber,
    /// A color holds more than [`MAX_VARIANT_BANDS`] band rows.
    TooManyBandRows,
}

impl fmt::Display for PatternInvalid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FormatVersion(version) => {
                write!(f, "its format version {version} does not exist")
            }
            Self::TooManyZones => write!(
                f,
                "it holds more than {MAX_PATTERN_ZONES} zones besides the base"
            ),
            Self::Softness => f.write_str("its edge softness is not a number of zero or more"),
            Self::NotANumber => f.write_str("a color holds a value that is not a number"),
            Self::TooManyBandRows => {
                write!(f, "a color holds more than {MAX_VARIANT_BANDS} band rows")
            }
        }
    }
}

/// Why a stored pattern text could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatternCodecError {
    /// The text is not the expected JSON.
    Json(String),
    /// The text parsed but describes a pattern that cannot be used.
    Invalid(PatternInvalid),
    /// The pattern was written by a newer build.
    UnsupportedVersion(u32),
    /// The text is longer than [`MAX_PATTERN_TEXT_BYTES`].
    TooLarge(usize),
}

impl fmt::Display for PatternCodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(message) => write!(f, "The stored pattern is not readable: {message}"),
            Self::Invalid(reason) => write!(f, "The stored pattern cannot be used: {reason}."),
            Self::UnsupportedVersion(version) => write!(
                f,
                "The stored pattern was written by a newer version (format {version}). \
                 This version reads formats up to {PATTERN_FORMAT_VERSION}."
            ),
            Self::TooLarge(bytes) => {
                write!(f, "The stored pattern text is too large ({bytes} bytes).")
            }
        }
    }
}

impl std::error::Error for PatternCodecError {}

fn color_is_sane(color: &ZoneColor) -> bool {
    color.lch.iter().all(|v| v.is_finite())
        && color
            .bands
            .iter()
            .all(|row| row.iter().all(|v| v.is_finite()))
}

/// Whether the picked colors of `zone` hold at most [`MAX_VARIANT_BANDS`] band rows each (the
/// limit of a variant color; the GPU declines a zone with more).
fn color_rows_fit(zone: &PatternZone) -> bool {
    zone.color
        .zone_colors()
        .into_iter()
        .all(|color| color.bands.len() <= MAX_VARIANT_BANDS)
}

/// Checks what serde cannot: the zone count, the softness and the finiteness of every color.
fn check_structure(pattern: &ColorPattern) -> Result<(), PatternCodecError> {
    if pattern.zones.len() > MAX_PATTERN_ZONES {
        return Err(PatternCodecError::Invalid(PatternInvalid::TooManyZones));
    }
    if !(pattern.softness.is_finite() && pattern.softness >= 0.0) {
        return Err(PatternCodecError::Invalid(PatternInvalid::Softness));
    }
    let sane = std::iter::once(&pattern.base)
        .chain(&pattern.zones)
        .all(|zone| match &zone.color {
            PatternColor::Variant { absorption, .. } => absorption.is_usable(),
            color => color.zone_colors().into_iter().all(color_is_sane),
        });
    if !sane {
        return Err(PatternCodecError::Invalid(PatternInvalid::NotANumber));
    }
    if !std::iter::once(&pattern.base)
        .chain(&pattern.zones)
        .all(color_rows_fit)
    {
        return Err(PatternCodecError::Invalid(PatternInvalid::TooManyBandRows));
    }
    Ok(())
}

/// The pattern as JSON text, with [`ColorPattern::format_version`] as its version.
///
/// # Errors
///
/// [`PatternCodecError::Invalid`] for a pattern [`decode_pattern`] would refuse,
/// [`PatternCodecError::Json`] if serialisation fails.
pub fn encode_pattern(pattern: &ColorPattern) -> Result<String, PatternCodecError> {
    check_structure(pattern)?;
    // A pattern is written with the lowest version that holds it, never below its own: only a
    // pattern with a variant or a three-color zone is a version 2 file, so older readers still
    // accept every other pattern.
    let version = pattern.format_version();
    let text = if version == pattern.version {
        serde_json::to_string(pattern)
    } else {
        serde_json::to_string(&ColorPattern {
            version,
            ..pattern.clone()
        })
    };
    text.map_err(|error| PatternCodecError::Json(error.to_string()))
}

/// The pattern of a stored text.
///
/// # Errors
///
/// [`PatternCodecError::TooLarge`], [`PatternCodecError::Json`] for text that does not parse,
/// [`PatternCodecError::UnsupportedVersion`] for a newer version and
/// [`PatternCodecError::Invalid`] for version 0 or a pattern that fails the structure check.
pub fn decode_pattern(text: &str) -> Result<ColorPattern, PatternCodecError> {
    if text.len() > MAX_PATTERN_TEXT_BYTES {
        return Err(PatternCodecError::TooLarge(text.len()));
    }
    let json_error = |error: serde_json::Error| PatternCodecError::Json(error.to_string());
    let value: serde_json::Value = serde_json::from_str(text).map_err(json_error)?;
    // A newer build may have changed the layout, so the version is read before the rest.
    if let Some(version) = value.get("version").and_then(serde_json::Value::as_u64)
        && version > u64::from(PATTERN_FORMAT_VERSION)
    {
        return Err(PatternCodecError::UnsupportedVersion(
            u32::try_from(version).unwrap_or(u32::MAX),
        ));
    }
    let pattern: ColorPattern = serde_json::from_value(value).map_err(json_error)?;
    if pattern.version < PATTERN_BASE_FORMAT_VERSION {
        return Err(PatternCodecError::Invalid(PatternInvalid::FormatVersion(
            pattern.version,
        )));
    }
    check_structure(&pattern)?;
    Ok(pattern)
}
