//! Reconstructs facet planes from scraped `angle_settings` rows
//! ([`FacetSpec`]), which carry only angle and index text -- no real depth --
//! so proportions have to be fabricated from realistic gemological defaults.

use glam::Vec3;
use tracing::warn;

use super::{FacetSpec, StandardGemCuts};
use crate::geometry::{brep::GemPolyhedron, plane::GpuFacetPlane};

/// The largest `N` accepted from an `"N girdle facets"` index text, a bound well above
/// any cutting gear's tooth count (the corpus maximum is 96).
const MAX_GIRDLE_FACETS: u32 = 400;

/// Why an angle-table reconstruction could not use the supplied geometry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DatabaseAnglesError {
    /// Invalid tooth count for the table.
    Gear(super::GearAngleError),
    /// Malformed or out-of-range explicit girdle count.
    InvalidGirdleCount {
        /// Zero-based row in the angle table.
        row: usize,
    },
    /// A listed position could not be parsed.
    InvalidIndex {
        /// Zero-based row in the angle table.
        row: usize,
    },
    /// The listed tooth position cannot be represented meaningfully.
    Index {
        /// Zero-based row in the angle table.
        row: usize,
        /// Why the tooth position could not be resolved.
        source: super::GearAngleError,
    },
    /// The row has no finite facet angle.
    InvalidAngle {
        /// Zero-based row in the angle table.
        row: usize,
    },
}

impl std::fmt::Display for DatabaseAnglesError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Gear(source) => write!(f, "{source}"),
            Self::InvalidGirdleCount { row } => write!(
                f,
                "facet row {} requires 1–{MAX_GIRDLE_FACETS} girdle facets",
                row + 1,
            ),
            Self::InvalidIndex { row } => {
                write!(f, "facet row {} has a malformed gear index", row + 1)
            }
            Self::Index { row, source } => write!(f, "facet row {}: {source}", row + 1),
            Self::InvalidAngle { row } => write!(f, "facet row {} has an invalid angle", row + 1),
        }
    }
}

impl std::error::Error for DatabaseAnglesError {}

enum Orientation {
    Omitted,
    GirdleCount(u32),
    Teeth(Vec<f64>),
}

fn parse_orientation(
    text: &str,
    row: usize,
    teeth: u32,
    strict: bool,
) -> Result<Orientation, DatabaseAnglesError> {
    let text = text.trim();
    if text.is_empty()
        || text == "-"
        || text.eq_ignore_ascii_case("table")
        || text.eq_ignore_ascii_case("culet")
    {
        return Ok(Orientation::Omitted);
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("girdle") {
        let mut words = lower.split_whitespace();
        let count = words.next().and_then(|word| word.parse::<u32>().ok());
        if let Some(count) = count.filter(|n| (1..=MAX_GIRDLE_FACETS).contains(n))
            && words.next() == Some("girdle")
            && matches!(words.next(), Some("facet" | "facets"))
            && words.next().is_none()
        {
            return Ok(Orientation::GirdleCount(count));
        }
        return Err(DatabaseAnglesError::InvalidGirdleCount { row });
    }

    let mut indices = Vec::new();
    for token in text.split(|c: char| c.is_whitespace() || c == ',' || c == ';') {
        if token.is_empty() {
            continue;
        }
        let result = append_indices(token, row, teeth, &mut indices, strict);
        if let Err(error) = result {
            if strict {
                return Err(error);
            }
            warn!("from_database_angles: {error}");
        }
    }
    if indices.is_empty() {
        return Err(DatabaseAnglesError::InvalidIndex { row });
    }
    Ok(Orientation::Teeth(indices))
}

fn append_indices(
    mut token: &str,
    row: usize,
    teeth: u32,
    indices: &mut Vec<f64>,
    strict: bool,
) -> Result<(), DatabaseAnglesError> {
    loop {
        // Retain a leading sign and the sign of a scientific-notation
        // exponent. Other hyphens separate compact legacy index lists.
        let separator = token
            .as_bytes()
            .iter()
            .enumerate()
            .skip(1)
            .find(|&(i, &byte)| byte == b'-' && !matches!(token.as_bytes()[i - 1], b'e' | b'E'))
            .map(|(i, _)| i);
        let part = separator.map_or(token, |i| &token[..i]);
        let result = part
            .parse::<f64>()
            .map_err(|_| DatabaseAnglesError::InvalidIndex { row })
            .and_then(|tooth| {
                super::gear::reduce_index(tooth, teeth)
                    .map_err(|source| DatabaseAnglesError::Index { row, source })
            });
        match result {
            Ok(tooth) => indices.push(tooth),
            Err(error) if strict => return Err(error),
            Err(error) => warn!("from_database_angles: {error}"),
        }
        let Some(separator) = separator else {
            return Ok(());
        };
        token = &token[separator + 1..];
    }
}

impl StandardGemCuts {
    /// Classifies whether a `FacetSpec` row belongs to the crown (true) or pavilion (false)
    /// side of the stone, using only the markers present in the scraped facetdiagrams.org rows.
    ///
    /// The first marker that applies decides, in this order:
    ///
    /// 1. the index text `"table"` (crown) or `"culet"` (pavilion);
    /// 2. the facet label `"table"` (crown) or `"culet"` (pavilion);
    /// 3. the facet label `P<digits>` (pavilion), `C` or `C<digits>` (crown);
    /// 4. the facet label `T` at an angle under 0.5 degrees (crown);
    /// 5. a negative angle (pavilion);
    /// 6. notes containing `"crown"` (crown);
    /// 7. the positional guess `tier_idx > total / 2` (crown).
    fn classify_is_crown(item: &FacetSpec, angle_deg: f32, tier_idx: usize, total: usize) -> bool {
        let index_val = item.index.trim();
        if index_val.eq_ignore_ascii_case("table") {
            return true;
        }
        if index_val.eq_ignore_ascii_case("culet") {
            return false;
        }

        let facet = item.facet.trim();
        if facet.eq_ignore_ascii_case("table") {
            return true;
        }
        if facet.eq_ignore_ascii_case("culet") {
            return false;
        }
        let mut chars = facet.chars();
        if let Some(first) = chars.next() {
            let rest = chars.as_str();
            let rest_is_all_digits = !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
            match first.to_ascii_lowercase() {
                'p' if rest_is_all_digits => return false,
                'c' if rest_is_all_digits || rest.is_empty() => return true,
                _ => {}
            }
        }
        if facet.eq_ignore_ascii_case("t") && angle_deg.abs() < 0.5 {
            return true;
        }

        // GemCad's pavilion convention writes the pavilion angle with a minus sign.
        if angle_deg < 0.0 {
            return false;
        }

        if item.notes.to_lowercase().contains("crown") {
            return true;
        }

        // Last resort: no explicit marker available, guess from position in the list.
        tier_idx > total / 2
    }

    /// Parses the leading numeric angle prefix out of a scraped angle string.
    fn parse_angle_deg(s: &str) -> Option<f32> {
        let trimmed = s.trim();
        let bytes = trimmed.as_bytes();
        let mut end = 0;

        if end < bytes.len() && (bytes[end] == b'+' || bytes[end] == b'-') {
            end += 1;
        }

        let mut saw_digit = false;
        let mut saw_dot = false;
        while end < bytes.len() {
            match bytes[end] {
                b'0'..=b'9' => {
                    saw_digit = true;
                    end += 1;
                }
                b'.' if !saw_dot => {
                    saw_dot = true;
                    end += 1;
                }
                _ => break,
            }
        }

        if !saw_digit {
            return None;
        }

        if matches!(bytes.get(end), Some(b'e' | b'E'))
            && matches!(bytes.get(end + 1), Some(b'+' | b'-' | b'0'..=b'9'))
        {
            end += 1;
            if matches!(bytes.get(end), Some(b'+' | b'-')) {
                end += 1;
            }
            let start = end;
            while bytes.get(end).is_some_and(u8::is_ascii_digit) {
                end += 1;
            }
            if start == end {
                return None;
            }
        }
        trimmed[..end].parse::<f32>().ok().filter(|v| v.is_finite())
    }

    /// The plane offset [`Self::from_database_angles`] gives a tier of `angle_deg` degrees
    /// (`theta` is the clamped angle in radians).
    ///
    /// Table, culet and girdle-plane entries are flat; other facets taper from the girdle.
    fn database_tier_offset(angle_deg: f32, theta: f32, is_crown: bool) -> f32 {
        if angle_deg >= 88.0 {
            -1.0
        } else if is_crown {
            if angle_deg < 5.0 {
                -0.32 // Crown Table flat
            } else {
                // Plane through the girdle point (r=1, y=0.03), pulled in by
                // 0.04 * (1 - sin(theta)): a fabricated proportion with no source data.
                -0.04f32.mul_add(
                    -(1.0 - theta.sin()),
                    0.03f32.mul_add(theta.cos(), 1.0 * theta.sin()),
                )
            }
        } else if angle_deg < 5.0 {
            -0.88 // Pavilion Culet
        } else {
            // Taper from girdle (r=1.0, y=-0.02) to culet
            -0.02f32.mul_add(theta.cos(), 1.0 * theta.sin())
        }
    }

    /// Reconstructs parsed angle rows, skipping unusable explicit orientations.
    /// A zero legacy gear value selects the conventional 96-tooth gear.
    #[must_use]
    pub fn from_database_angles(angles: &[FacetSpec], gear_teeth: u32) -> Vec<GpuFacetPlane> {
        let teeth = if gear_teeth == 0 { 96 } else { gear_teeth };
        Self::database_planes(angles, teeth, false).unwrap_or_else(|error| {
            warn!("from_database_angles: {error}");
            Vec::new()
        })
    }

    /// Reconstructs angle rows with checked count, index and gear parsing.
    ///
    /// # Errors
    ///
    /// Invalid gear data, malformed indices, and unparseable angles are reported
    /// with the originating row. A blank orientation uses its conventional default.
    pub fn try_from_database_angles(
        angles: &[FacetSpec],
        gear_teeth: u32,
    ) -> Result<Vec<GpuFacetPlane>, DatabaseAnglesError> {
        Self::database_planes(angles, gear_teeth, true)
    }

    fn database_planes(
        angles: &[FacetSpec],
        teeth: u32,
        strict: bool,
    ) -> Result<Vec<GpuFacetPlane>, DatabaseAnglesError> {
        super::gear::validate_gear(teeth).map_err(DatabaseAnglesError::Gear)?;
        if angles.is_empty() {
            return Ok(Self::standard_round_brilliant());
        }
        let mut planes = Vec::new();
        let mut unparseable_angles = 0;
        let mut bad_orientation = false;
        for (row, item) in angles.iter().enumerate() {
            let orientation = match parse_orientation(&item.index, row, teeth, strict) {
                Ok(orientation) => orientation,
                Err(error) if strict => return Err(error),
                Err(error) => {
                    bad_orientation = true;
                    warn!("from_database_angles: {error}");
                    continue;
                }
            };
            let Some(angle_deg) = Self::parse_angle_deg(&item.angle) else {
                let error = DatabaseAnglesError::InvalidAngle { row };
                if strict {
                    return Err(error);
                }
                unparseable_angles += 1;
                warn!("from_database_angles: {error}");
                continue;
            };
            let crown = Self::classify_is_crown(item, angle_deg, row, angles.len());
            Self::add_database_tier(&mut planes, orientation, teeth, angle_deg.abs(), crown, row)?;
        }
        if !strict && !bad_orientation && unparseable_angles > angles.len() / 10 {
            warn!(
                "from_database_angles: too many unparseable angles; using the standard round brilliant"
            );
            return Ok(Self::standard_round_brilliant());
        }
        Ok(planes)
    }

    fn add_database_tier(
        planes: &mut Vec<GpuFacetPlane>,
        orientation: Orientation,
        teeth: u32,
        angle: f32,
        crown: bool,
        row: usize,
    ) -> Result<(), DatabaseAnglesError> {
        let theta = angle.min(90.0).to_radians();
        if !theta.is_finite() {
            return Err(DatabaseAnglesError::InvalidAngle { row });
        }
        let (sin, cos) = (theta.sin(), theta.cos());
        let y = if crown { cos } else { -cos };
        let offset = Self::database_tier_offset(angle, theta, crown);
        let gear = teeth as f32;
        let checked_plane = |normal| {
            GpuFacetPlane::try_new(normal, offset)
                .map_err(|_| DatabaseAnglesError::InvalidAngle { row })
        };
        let plane_at = |tooth: f64| {
            let narrowed = crate::cast::f64_to_f32(tooth);
            let phi = if narrowed < 8_388_608.0 {
                Self::index_to_azimuth(narrowed, gear, 0.0)
            } else {
                Self::try_index_to_azimuth(tooth, teeth, 0.0)
                    .map_err(|source| DatabaseAnglesError::Index { row, source })?
            };
            checked_plane(Vec3::new(sin * phi.cos(), y, sin * phi.sin()))
        };
        match orientation {
            Orientation::Omitted => planes.push(checked_plane(Vec3::new(0.0, y, sin))?),
            Orientation::GirdleCount(count) => {
                let fraction = f64::from(teeth) / f64::from(count);
                for i in 0..count {
                    planes.push(plane_at(f64::from(i) * fraction)?);
                }
            }
            Orientation::Teeth(indices) => {
                for tooth in indices {
                    planes.push(plane_at(tooth)?);
                }
            }
        }
        Ok(())
    }

    /// Reconstructs a validated boundary-representation solid from a cutting
    /// schedule's angle rows.
    ///
    /// This builds on [`Self::from_database_angles`] by using
    /// [`GemPolyhedron::from_planes`] as a plausibility gate on its output: a schedule
    /// whose planes don't actually bound a finite solid (or bound one only by leaving
    /// some of the schedule's own planes untouched -- an over-constrained, internally
    /// inconsistent schedule) renders silently wrong under the implicit half-space
    /// intersection alone, with no signal that anything is amiss. Here, either failure
    /// mode falls back to the same known-good `standard_round_brilliant()` cut that
    /// `from_database_angles` itself falls back to on badly unparseable input, and logs
    /// why.
    ///
    /// # Panics
    ///
    /// Panics only if `standard_round_brilliant()` itself ever failed to reconstruct
    /// into a valid polyhedron, which would indicate that reference cut regressed.
    #[must_use]
    pub fn reconstruct_validated_brep(angles: &[FacetSpec], gear_teeth: u32) -> GemPolyhedron {
        let planes = Self::from_database_angles(angles, gear_teeth);
        let plane_count = planes.len();

        match GemPolyhedron::from_planes(planes) {
            Ok(hull) => {
                let untouched = hull.untouched_planes();
                if untouched.is_empty() {
                    return hull;
                }
                warn!(
                    "reconstruct_validated_brep: {} of {plane_count} reconstructed planes contribute no facet \
                     (over-constrained or redundant cutting instructions, plane indices {untouched:?}); falling back to \
                     standard_round_brilliant()",
                    untouched.len()
                );
            }
            Err(e) => {
                warn!(
                    "reconstruct_validated_brep: B-Rep reconstruction failed ({e}); falling back to \
                     standard_round_brilliant()"
                );
            }
        }

        GemPolyhedron::from_planes(Self::standard_round_brilliant()).expect(
            "standard_round_brilliant() must always reconstruct into a valid, finite polyhedron",
        )
    }
}
