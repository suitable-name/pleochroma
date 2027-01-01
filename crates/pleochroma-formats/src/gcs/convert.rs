//! [`gcs_to_asc_schedule`]: a parsed `.gcs` design as `.asc` cutting instructions.

use super::{design::GcsDesign, metadata::GcsInfo, tier::GcsTier};
use crate::{
    asc::{
        AscLineEnding, AscParseError, AscSchedule, AscTier, DEFAULT_GEAR_TEETH,
        DEFAULT_REFRACTIVE_INDEX, DEFAULT_SYMMETRY_ORDER, one_line,
    },
    gem::snap_index,
    limits::{MAX_MAGNITUDE, in_range},
    native::design::RiRangeChoice,
};

/// The non-empty one-line forms of `values`, in order.
fn lines<'a>(values: impl IntoIterator<Item = Option<&'a String>>) -> Vec<String> {
    values
        .into_iter()
        .flatten()
        .map(|v| one_line(v.as_str()))
        .filter(|v| !v.is_empty())
        .collect()
}

/// `gear` when [`crate::asc::parse_asc`] accepts it, otherwise [`DEFAULT_GEAR_TEETH`] with
/// a line pushed onto `warnings`.
fn checked_gear(gear: u32, warnings: &mut Vec<String>) -> u32 {
    if (1..=AscParseError::MAX_GEAR_TEETH).contains(&gear) {
        return gear;
    }
    warnings.push(format!(
        "the .gcs file states a gear of {gear} teeth, outside 1..={}; {DEFAULT_GEAR_TEETH} teeth assumed",
        AscParseError::MAX_GEAR_TEETH
    ));
    DEFAULT_GEAR_TEETH
}

/// The `<render>` refractive index when it is above 1, otherwise
/// [`DEFAULT_REFRACTIVE_INDEX`] with a line pushed onto `warnings`.
fn checked_refractive_index(design: &GcsDesign, warnings: &mut Vec<String>) -> f64 {
    match design.render.as_ref().map(|r| r.refractive_index) {
        Some(ri) if in_range(ri) && ri > 1.0 => ri,
        Some(ri) if ri > MAX_MAGNITUDE => {
            warnings.push(format!(
                "the .gcs file states a refractive index of {ri:e}, beyond 1e6; \
                 {DEFAULT_REFRACTIVE_INDEX} assumed"
            ));
            DEFAULT_REFRACTIVE_INDEX
        }
        Some(ri) if ri.is_finite() && ri > 0.0 => {
            warnings.push(format!(
                "the .gcs file states a refractive index of {ri}, not above 1; \
                 {DEFAULT_REFRACTIVE_INDEX} assumed"
            ));
            DEFAULT_REFRACTIVE_INDEX
        }
        _ => {
            warnings.push(format!(
                "the .gcs file states no refractive index; {DEFAULT_REFRACTIVE_INDEX} assumed"
            ));
            DEFAULT_REFRACTIVE_INDEX
        }
    }
}

/// Names the `<info>` attributes that do not reach the converted design: an `ri_min` or
/// `ri_max` beyond the magnitude bound, and those `.asc` has no home for.
fn warn_unused_info(info: &GcsInfo, warnings: &mut Vec<String>) {
    for (name, value) in [("ri_min", &info.ri_min), ("ri_max", &info.ri_max)] {
        let beyond = value
            .as_deref()
            .and_then(|text| text.trim().parse::<f64>().ok())
            .is_some_and(|value| value > MAX_MAGNITUDE);
        if beyond {
            warnings.push(format!(
                "the .gcs <info> {name} is beyond 1e6 and is not used"
            ));
        }
    }
    let dropped: Vec<&str> = [
        ("shape", &info.shape),
        ("size_min", &info.size_min),
        ("size_max", &info.size_max),
    ]
    .into_iter()
    .filter_map(|(name, value)| value.as_ref().map(|_| name))
    .collect();
    if !dropped.is_empty() {
        warnings.push(format!(
            "the .gcs <info> attribute(s) {} are not carried into .asc",
            dropped.join(", ")
        ));
    }
}

/// One `.asc` tier from a `.gcs` tier.
fn convert_tier(tier: &GcsTier, gear: u32) -> AscTier {
    let teeth = f64::from(gear);
    AscTier {
        angle_deg: tier.to_signed_asc_angle(),
        mast: tier.depth,
        name: tier.name.clone(),
        indices: tier
            .facets
            .iter()
            .map(|f| snap_index(f.index(gear), teeth))
            .collect(),
        index_names: Vec::new(),
        notes: one_line(&tier.instructions),
    }
}

/// A positive refractive index within the magnitude bound, read from an `<info>`
/// attribute's text.
fn info_index(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| in_range(*value) && *value > 0.0)
}

/// The refractive-index range the `<info>` element states, as the designer's own statement.
///
/// `ri_min` is the low end and `ri_max` the high end. A file that states only `ri_min` gives a
/// range with no high end; a high end below the low end is dropped. A file with no usable
/// `ri_min` states no range ([`RiRangeChoice::Off`]), whatever its `ri_max` says.
///
/// [`gcs_to_asc_schedule`] has nowhere to put it (an `.asc` schedule has no range), so the
/// importer reads it with this function and stores it in the design's `[meta]` with
/// [`crate::native::design::DesignMetadata::set_ri_range_choice`].
#[must_use]
pub fn gcs_ri_range_choice(design: &GcsDesign) -> RiRangeChoice {
    let Some(info) = design.info.as_ref() else {
        return RiRangeChoice::Off;
    };
    let Some(low) = info.ri_min.as_deref().and_then(info_index) else {
        return RiRangeChoice::Off;
    };
    let high = info
        .ri_max
        .as_deref()
        .and_then(info_index)
        .filter(|high| *high >= low);
    RiRangeChoice::Designer { low, high }
}

/// Converts a parsed `.gcs` design into `.asc` cutting instructions.
///
/// One [`AscTier`] per `<tier>`, in file order: `angle_deg` from
/// [`GcsTier::to_signed_asc_angle`] (girdle `-90`, culet `-0`), `mast` = `depth`
/// (still in Gem Cut Studio's normalised frame: `max(|x|,|y|) = 1`, z-range centred;
/// masts are a common scale away from a `GemCAD` export of the same design),
/// `indices` from [`super::GcsFacet::index`] rounded like `.gem` indices, `name`,
/// and `notes` = the instructions on one line.
///
/// `gear_teeth` = the index gear (never negative), `gear_index_offset` = 0,
/// `symmetry_order`/`mirror` from the `<index>` UI state (symmetry as is, mirror
/// `true` when the mirror offset is non-zero; both are UI state, see
/// [`super::GcsIndex`]: the `y` line is a best guess from that state and may not match the
/// design's printed symmetry or mirror), `refractive_index` from `<render>`, `headers` =
/// title, author, date, header2, header3 and `footnotes` = footer1..4 (non-empty, on one
/// line each). A missing refractive index, a hidden tier and a guide tier are
/// noted in `warnings`. The `<info>` attributes `shape`, `size_min` and `size_max` have no
/// `.asc` home and are dropped with one warning (the `ri_*` pair goes through
/// [`gcs_ri_range_choice`]); the writer folds the `<info>` text back the other way, see
/// `info_line` in the writer. A negative `depth` is stored as its magnitude, with a
/// warning, since every `.asc` reader takes the magnitude.
///
/// The schedule parses back through [`crate::asc::parse_asc`] once written, as long as the
/// design has a tier: a gear of zero teeth or beyond [`AscParseError::MAX_GEAR_TEETH`]
/// becomes 96 (the tier indices are computed with it), a symmetry order of zero or beyond
/// [`AscParseError::MAX_GEAR_TEETH`] becomes 1, a refractive index that is missing or not
/// above 1 becomes 1.54, and a tier angle, mast or index that is not finite becomes 0
/// (an index: tooth 0, written as the gear's tooth count). Each substitution is named in
/// `warnings`. A design without tiers converts to a schedule without tiers, which
/// `parse_asc` rejects; a warning says so.
#[must_use]
pub fn gcs_to_asc_schedule(design: &GcsDesign) -> AscSchedule {
    let mut warnings = design.warnings.clone();
    let gear = checked_gear(design.index.gear, &mut warnings);
    let symmetry_order = if (1..=AscParseError::MAX_GEAR_TEETH).contains(&design.index.symmetry) {
        design.index.symmetry
    } else {
        warnings.push(format!(
            "the .gcs file states a symmetry order of {}, outside 1..={}; {DEFAULT_SYMMETRY_ORDER} assumed",
            design.index.symmetry,
            AscParseError::MAX_GEAR_TEETH
        ));
        DEFAULT_SYMMETRY_ORDER
    };
    let refractive_index = checked_refractive_index(design, &mut warnings);
    for (k, tier) in design.tiers.iter().enumerate() {
        if !tier.visible {
            warnings.push(format!(
                "tier #{k} ({}) is hidden in the .gcs file",
                tier.name
            ));
        }
        if tier.guide {
            warnings.push(format!(
                "tier #{k} ({}) is a guide tier in the .gcs file",
                tier.name
            ));
        }
    }
    let (headers, footnotes) = design.info.as_ref().map_or_else(Default::default, |info| {
        (
            lines([
                info.title.as_ref(),
                info.author.as_ref(),
                info.date.as_ref(),
                info.header2.as_ref(),
                info.header3.as_ref(),
            ]),
            lines([
                info.footer1.as_ref(),
                info.footer2.as_ref(),
                info.footer3.as_ref(),
                info.footer4.as_ref(),
            ]),
        )
    });
    let mut tiers: Vec<AscTier> = design.tiers.iter().map(|t| convert_tier(t, gear)).collect();
    for (k, tier) in tiers.iter_mut().enumerate() {
        for field in tier.replace_non_finite(f64::from(gear)) {
            warnings.push(format!(
                "tier #{k} ({}): the {field} is not finite or beyond 1e6; 0 assumed",
                tier.name
            ));
        }
        if tier.mast < 0.0 {
            warnings.push(format!(
                "tier #{k} ({}): negative depth {} in the .gcs file; .asc stores its magnitude",
                tier.name, tier.mast
            ));
            tier.mast = -tier.mast;
        }
    }
    if let Some(info) = design.info.as_ref() {
        warn_unused_info(info, &mut warnings);
    }
    if tiers.is_empty() {
        warnings.push(
            "the .gcs file has no tiers, so the design cannot be read back"
                .to_string(),
        );
    }
    AscSchedule {
        gemcad_version: "5.0".to_string(),
        gear_teeth: i32::try_from(gear).unwrap_or(i32::MAX),
        gear_index_offset: 0.0,
        symmetry_order,
        mirror: design.index.mirror != 0,
        refractive_index,
        headers,
        footnotes,
        tiers,
        warnings,
        line_ending: AscLineEnding::default(),
    }
}
