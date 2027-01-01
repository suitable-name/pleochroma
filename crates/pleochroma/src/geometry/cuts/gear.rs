//! Checked gear-domain arithmetic, shared by plane builders and the meet solver.

/// The largest supported gear. Its tooth count can be represented exactly by
/// the f32 plane builders, which also accept fractional tooth positions.
pub const MAX_GEAR_TEETH: u32 = 1 << 24;

/// Why a gear position cannot produce a facet azimuth.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GearAngleError {
    /// Tooth count is outside the supported positive domain.
    ToothCount {
        /// Supplied tooth count.
        teeth: u32,
    },
    /// A position or an offset is NaN or infinite.
    NonFiniteIndex,
    /// The position is too large to retain sub-tooth resolution.
    IndexPrecision,
    /// The facet angle used with the azimuth is not representable.
    NonFiniteAngle,
}

impl std::fmt::Display for GearAngleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ToothCount { teeth } => write!(
                f,
                "index gear has {teeth} teeth; expected 1–{MAX_GEAR_TEETH}"
            ),
            Self::NonFiniteIndex => f.write_str("gear index or offset is not finite"),
            Self::IndexPrecision => {
                f.write_str("gear index or offset exceeds the resolvable range")
            }
            Self::NonFiniteAngle => f.write_str("facet angle cannot be represented"),
        }
    }
}

impl std::error::Error for GearAngleError {}

pub(in crate::geometry) fn validate_gear(teeth: u32) -> Result<(), GearAngleError> {
    if (1..=MAX_GEAR_TEETH).contains(&teeth) {
        Ok(())
    } else {
        Err(GearAngleError::ToothCount { teeth })
    }
}

/// At magnitude 2^52 a binary64 unit in the last place is one whole tooth;
/// require finer spacing so a fractional position has a resolvable meaning.
pub(in crate::geometry) fn validate_index(index: f64) -> Result<(), GearAngleError> {
    if !index.is_finite() {
        Err(GearAngleError::NonFiniteIndex)
    } else if index.abs() >= 4_503_599_627_370_496.0 {
        Err(GearAngleError::IndexPrecision)
    } else {
        Ok(())
    }
}

pub(in crate::geometry) fn reduce_index(index: f64, teeth: u32) -> Result<f64, GearAngleError> {
    validate_gear(teeth)?;
    validate_index(index)?;
    let gear = f64::from(teeth);
    let periodic = index.rem_euclid(gear);
    Ok(if periodic == gear { 0.0 } else { periodic })
}

pub(in crate::geometry) fn azimuth(index: f64, teeth: u32) -> Result<f64, GearAngleError> {
    let periodic = reduce_index(index, teeth)?;
    // Preserve the established arithmetic for schedules already within the
    // normal gear. In particular their conventional whole turn equals TAU.
    let tooth = if (0.0..=f64::from(teeth)).contains(&index) {
        index
    } else {
        periodic
    };
    Ok(std::f64::consts::TAU * tooth / f64::from(teeth))
}
