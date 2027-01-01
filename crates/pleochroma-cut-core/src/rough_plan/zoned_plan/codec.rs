//! The text formats of the rough-color side tables: JSON for the zones and the fit report.
//!
//! The vault stores these as opaque text (the zoned and fit columns of the rough-color table,
//! `material_zoning.zoned_json`, `render_job_zoning.zoned_json`). Everything read back is hostile
//! input as far as the tracer is concerned (a hand-edited file, a newer build's row), so
//! [`decode_zoned`] validates what it parsed before returning it.

use crate::rough_plan::colour_fit::solve::{ColourFit, FIT_VERSION};
use pleochroma::optics::zoning::{ZonedAbsorption, ZoningError};
use std::fmt;

/// The format version of the stored zones and fit report. Bump it when either layout changes
/// incompatibly; a reader refuses a row with a newer version instead of guessing.
pub const ZONING_FORMAT_VERSION: u32 = 1;

/// The longest zones or fit text that is written or read, in bytes. A fit report is stored
/// without its residual maps (see the constructor of the rough-color record) and stays far below it; this is only a
/// guard against garbage.
pub(crate) const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;

/// Why a stored text could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    /// The text is not the expected JSON.
    Json(String),
    /// The text parsed but is not usable: a fit report that breaks its own rules, or a report
    /// that does not belong to the zones it is paired with. The string says which rule.
    Invalid(String),
    /// The zones are refused by [`ZonedAbsorption::validate`]; the cause is kept.
    Zoning(ZoningError),
    /// The row was written by a newer build.
    UnsupportedVersion(u32),
    /// The fit report was written by a newer fit (its `version` is above [`FIT_VERSION`]).
    UnsupportedFitVersion(u32),
    /// The text is longer than the largest zones or fit text (16 MiB).
    TooLarge(usize),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(message) => write!(f, "the stored color is not readable: {message}"),
            Self::Invalid(message) => write!(f, "the stored color is invalid: {message}"),
            Self::UnsupportedVersion(version) => write!(
                f,
                "the stored color was written by a newer version (format {version}); \
                 this version reads format {ZONING_FORMAT_VERSION}"
            ),
            Self::Zoning(error) => write!(f, "the stored color zones are invalid: {error}"),
            Self::UnsupportedFitVersion(version) => write!(
                f,
                "the stored color fit was written by a newer version (fit format {version}); \
                 this version reads fit format {FIT_VERSION}"
            ),
            Self::TooLarge(bytes) => {
                write!(f, "the stored color text is too large ({bytes} bytes)")
            }
        }
    }
}

impl std::error::Error for CodecError {}

/// The zones as JSON text, after checking they are valid and per millimetre.
///
/// # Errors
///
/// [`CodecError::Zoning`] if [`ZonedAbsorption::validate`] refuses them, [`CodecError::Json`]
/// if serialisation fails.
pub fn encode_zoned(zoned: &ZonedAbsorption) -> Result<String, CodecError> {
    zoned.validate().map_err(CodecError::Zoning)?;
    serde_json::to_string(zoned).map_err(|e| CodecError::Json(e.to_string()))
}

/// The zones of a stored text, validated.
///
/// # Errors
///
/// [`CodecError::TooLarge`], [`CodecError::Json`] for text that does not parse,
/// [`CodecError::Zoning`] for zones the kernels must not receive.
pub fn decode_zoned(text: &str) -> Result<ZonedAbsorption, CodecError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(CodecError::TooLarge(text.len()));
    }
    let zoned: ZonedAbsorption =
        serde_json::from_str(text).map_err(|e| CodecError::Json(e.to_string()))?;
    zoned.validate().map_err(CodecError::Zoning)?;
    Ok(zoned)
}

/// A fit report as JSON text, without its residual maps
/// (`without_residual_maps` of the fit says why).
///
/// # Errors
///
/// [`CodecError::Json`] if serialisation fails, and [`CodecError::TooLarge`] for a text
/// [`decode_fit`] would refuse: a report that cannot be read back is refused when it is stored.
pub(crate) fn encode_fit(fit: &ColourFit) -> Result<String, CodecError> {
    let text = serde_json::to_string(&fit.without_residual_maps())
        .map_err(|e| CodecError::Json(e.to_string()))?;
    if text.len() > MAX_TEXT_BYTES {
        return Err(CodecError::TooLarge(text.len()));
    }
    Ok(text)
}

/// A stored fit report, with the meaning its fields have in this build
/// (`upgraded` of the fit). It holds residual maps only when an older build stored them.
///
/// # Errors
///
/// [`CodecError::TooLarge`], [`CodecError::Json`], and [`CodecError::Invalid`] for a report
/// that parses but breaks the validation of the fit or has a residual map whose arrays do not
/// match its grid.
pub(crate) fn decode_fit(text: &str) -> Result<ColourFit, CodecError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(CodecError::TooLarge(text.len()));
    }
    let fit: ColourFit = serde_json::from_str(text).map_err(|e| CodecError::Json(e.to_string()))?;
    let fit = fit.upgraded();
    // A report of a newer fit may follow other rules; the fit accessor of the record refuses it by its
    // version.
    if fit.version <= FIT_VERSION {
        fit.validate().map_err(CodecError::Invalid)?;
        check_residual_maps(&fit)?;
    }
    Ok(fit)
}

/// Refuses a residual map whose arrays do not match its grid; an older build stored the maps.
fn check_residual_maps(fit: &ColourFit) -> Result<(), CodecError> {
    for map in &fit.residuals {
        let cells = map.width.checked_mul(map.height);
        if cells != Some(map.whitened.len()) || cells != Some(map.valid.len()) {
            return Err(CodecError::Invalid(format!(
                "the residual map of view {} does not match its {} x {} grid",
                map.view, map.width, map.height
            )));
        }
    }
    Ok(())
}

/// The rough color of one saved plan, as the application holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct RoughColour {
    /// The zones in the rough frame (mm).
    pub zoned: ZonedAbsorption,
    /// The fit report text (read through [`Self::fit`]); kept as text so a row round-trips byte
    /// for byte.
    pub fit_json: String,
    /// The format version of both texts.
    pub version: u32,
    /// Unix seconds when the color was stored.
    pub created: i64,
}

impl RoughColour {
    /// A rough color for storing: `zoned` is validated and `fit` serialised without its
    /// residual maps.
    ///
    /// # Errors
    ///
    /// [`CodecError::Zoning`] if [`ZonedAbsorption::validate`] refuses the zones,
    /// [`CodecError::Json`] if serialisation fails, and [`CodecError::TooLarge`] for a fit report
    /// that would be too large to read back.
    pub fn new(zoned: ZonedAbsorption, fit: &ColourFit, created: i64) -> Result<Self, CodecError> {
        zoned.validate().map_err(CodecError::Zoning)?;
        Ok(Self {
            zoned,
            fit_json: encode_fit(fit)?,
            version: ZONING_FORMAT_VERSION,
            created,
        })
    }

    /// The fit report.
    ///
    /// # Errors
    ///
    /// [`CodecError::Json`] for a stored text that does not parse,
    /// [`CodecError::UnsupportedFitVersion`] when the report was written by a newer fit, and
    /// [`CodecError::Invalid`] for a report that breaks the validation of the fit, has a residual
    /// map whose arrays do not match its grid, or whose zone count differs from that of
    /// [`Self::zoned`].
    pub fn fit(&self) -> Result<ColourFit, CodecError> {
        let fit = decode_fit(&self.fit_json)?;
        if fit.version > FIT_VERSION {
            return Err(CodecError::UnsupportedFitVersion(fit.version));
        }
        let zones = 1 + self.zoned.zones.len();
        if fit.n_zones != zones {
            return Err(CodecError::Invalid(format!(
                "the fit report has {} zones but the stored zoning has {zones}",
                fit.n_zones
            )));
        }
        Ok(fit)
    }
}

/// Refuses a row written by a newer build.
///
/// # Errors
///
/// [`CodecError::UnsupportedVersion`] when `version` is above [`ZONING_FORMAT_VERSION`].
pub const fn check_version(version: u32) -> Result<(), CodecError> {
    if version > ZONING_FORMAT_VERSION {
        Err(CodecError::UnsupportedVersion(version))
    } else {
        Ok(())
    }
}
