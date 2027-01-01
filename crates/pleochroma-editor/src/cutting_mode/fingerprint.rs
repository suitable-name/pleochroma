//! The v2 fingerprint of a cutting step: an FNV-1a 64 hash of the cutting values written
//! as fixed tokens, never as display text, stored beside the two derived numbers, the mast and
//! the cutting depth, which are compared with a tolerance.
//!
//! The stored form is `2:<16 hex>:<mast>:<depth>`, with `-` for a value that is not there, the
//! mast with 6 decimals and the depth with 4. A mark matches a step when the hashes are equal
//! and both stored numbers are within half the step the page shows ([`MAST_TOLERANCE`],
//! [`DEPTH_TOLERANCE_MM`]), so a solved mast or cutting depth that moves in its last digits
//! keeps the mark.
//!
//! The meet wording, the notes, the names and the page's labels are left out on purpose: none
//! of them changes a figure at the machine.

use super::{StepIndex, StepSide, tool_mm, tool_ratios};
use pleochroma_cut_core::{
    ConcaveRowInfo, CutSheetRow, Design,
    design::{ConcaveTool, ToolMotion},
};
use std::fmt::Write as _;

/// Half of the 0.0001 the page shows a mast in (`Mast 0.5900`): a mark keeps while the solved
/// mast stays within this of the stored one.
pub(super) const MAST_TOLERANCE: f64 = 5e-5;
/// Half of the 0.01 mm the page shows a cutting depth in (`Depth 2.81 mm`): a mark keeps while
/// the cutting depth stays within this of the stored one.
pub(super) const DEPTH_TOLERANCE_MM: f64 = 5e-3;

/// Reproduce the unversioned v1 hash for migration. It included duplicate sheet indices,
/// a zero for an empty list and a comma after every index. Keep that zero local to the hash.
pub(super) fn signature_v1(design: &Design, side: StepSide, row: &CutSheetRow) -> String {
    let kind = if row.concave.is_some() {
        "concave"
    } else {
        "flat"
    };
    let side = match side {
        StepSide::Crown => "Crown",
        StepSide::Pavilion => "Pavilion",
        StepSide::Girdle => "Girdle",
    };
    let mut tokens = format!("{kind}|{side}|{}|", fixed(row.angle_deg, 4));
    let mut indices = row.indices.clone();
    if indices.is_empty() {
        indices.push(0.0);
    }
    indices.sort_by(f64::total_cmp);
    for value in indices {
        let _ = write!(tokens, "{},", fixed(value, 4));
    }
    let _ = write!(
        tokens,
        "|{}|{}|{}",
        fixed(row.mast, 5),
        option_token(row.depth_mm, 4),
        option_token(row.cheater_offset_deg, 4),
    );
    // V1 used the sheet's tool text and the design's caliper width.
    if let Some(info) = &row.concave {
        for field in info.second_line_fields() {
            let _ = write!(tokens, "|{field}");
        }
        let _ = write!(tokens, "|{}", option_token(design.girdle_diameter_mm, 4));
    }
    format!(
        "{:016x}",
        pleochroma_solid::mesh_cache::fnv1a_64(tokens.bytes())
    )
}

/// The stored fingerprint of a step: `2:<16 hex>:<mast>:<depth>`. The hash covers
/// [`authored_tokens`] and a concave tool's physical scale. The mast (6 decimals, `-` for a
/// concave tier) and cutting depth (4 decimals, `-` when absent) stand beside it for
/// [`signatures_match`].
pub(super) fn signature_v2(
    design: &Design,
    side: StepSide,
    row: &CutSheetRow,
    indices: &[StepIndex],
    axis_width_mm: Option<f64>,
) -> String {
    let mut tokens = authored_tokens(design, side, row, indices);
    if let Some(info) = &row.concave {
        append_tool_scale(&mut tokens, info, axis_width_mm);
    }
    let mast = row.concave.is_none().then_some(row.mast);
    format!(
        "2:{:016x}:{}:{}",
        pleochroma_solid::mesh_cache::fnv1a_64(tokens.bytes()),
        option_token(mast, 6),
        option_token(row.depth_mm, 4),
    )
}

/// The v2 width token holds the multiplier of the tool ratios. Older marks used the
/// caliper width here. A missing scale writes `-`, including when a carve fails.
///
/// Widths or ratios that share the same tokens can still give different settings to
/// the nearest hundredth of a millimetre. Keep the legacy hash whenever those tokens
/// reproduce the settings, otherwise record the numeric settings as well.
fn append_tool_scale(tokens: &mut String, info: &ConcaveRowInfo, axis_width_mm: Option<f64>) {
    let width = option_token(axis_width_mm, 4);
    let _ = write!(tokens, "|{width}");
    if let Some(mm) = axis_width_mm
        && let Ok(rounded_width) = width.parse::<f64>()
    {
        let ratios = tool_ratios(info);
        let rounded_ratios = ratios.map(|ratio| ratio_token(ratio).parse().unwrap_or(ratio));
        let settings = tool_mm(ratios, mm);
        if settings != tool_mm(rounded_ratios, rounded_width) {
            let _ = write!(tokens, "|{}", settings.join(","));
        }
    }
}

/// The authored values of a step as fixed tokens: the kind of row (`v2|f` flat, `v2|c`
/// concave), the side (`C`, `P`, `G`), the gear's signed tooth count, the angle, the sorted
/// index positions, the cheater offset and, for a concave row, the raw tool fields: its shape,
/// motion, azimuth, displacement x, y, z, diameter ratio and tool angle. Each decimal has
/// 6 places, or `-` when absent. No token comes from a label or a display string.
pub(super) fn authored_tokens(
    design: &Design,
    side: StepSide,
    row: &CutSheetRow,
    indices: &[StepIndex],
) -> String {
    let kind = if row.concave.is_some() {
        "v2|c"
    } else {
        "v2|f"
    };
    let mut sorted: Vec<f64> = indices.iter().map(|index| index.value).collect();
    sorted.sort_by(f64::total_cmp);
    let values: Vec<String> = sorted.into_iter().map(|value| fixed(value, 6)).collect();
    let mut tokens = format!(
        "{kind}|{}|g{}|{}|{}|{}",
        side_token(side),
        design.meta.gear_teeth,
        fixed(row.angle_deg, 6),
        values.join(","),
        option_token(row.cheater_offset_deg, 6),
    );
    if let Some(info) = &row.concave {
        let _ = write!(tokens, "|{}", concave_tokens(info));
    }
    tokens
}

/// Whether a stored fingerprint matches the step's current one: both parse as v2, the hashes
/// are equal, and the mast and the cutting depth each agree within their tolerance (both
/// absent counts as agreement; one absent and one present does not). Any other stored text
/// matches nothing.
#[must_use]
pub fn signatures_match(stored: &str, current: &str) -> bool {
    let (
        Some((stored_hash, stored_mast, stored_depth)),
        Some((current_hash, current_mast, current_depth)),
    ) = (parse(stored), parse(current))
    else {
        return false;
    };
    stored_hash == current_hash
        && within(stored_mast, current_mast, MAST_TOLERANCE)
        && within(stored_depth, current_depth, DEPTH_TOLERANCE_MM)
}

/// The side as its one-letter token: `C` crown, `P` pavilion, `G` girdle.
const fn side_token(side: StepSide) -> &'static str {
    match side {
        StepSide::Crown => "C",
        StepSide::Pavilion => "P",
        StepSide::Girdle => "G",
    }
}

/// The tool shape as a short fixed token.
const fn tool_token(tool: ConcaveTool) -> &'static str {
    match tool {
        ConcaveTool::Cylinder => "cyl",
        ConcaveTool::Cone => "cone",
        ConcaveTool::Circle => "cir",
        ConcaveTool::Disc => "disc",
        ConcaveTool::Sphere => "sph",
    }
}

/// How the tool moves as a short fixed token.
const fn motion_token(motion: ToolMotion) -> &'static str {
    match motion {
        ToolMotion::Reciprocating => "rec",
        ToolMotion::Plunge => "plunge",
    }
}

/// The fixed precision of a width-relative tool setting in a v2 fingerprint.
fn ratio_token(ratio: f64) -> String {
    fixed(ratio, 6)
}

/// The raw fields of a concave row as tokens: tool, motion, azimuth, displacement x, y, z,
/// diameter ratio and tool angle.
fn concave_tokens(info: &ConcaveRowInfo) -> String {
    let [x, y, z] = info.displacement;
    format!(
        "{}|{}|{}|{},{},{}|{}|{}",
        tool_token(info.tool),
        motion_token(info.motion),
        fixed(info.tool_azimuth_deg, 6),
        ratio_token(x),
        ratio_token(y),
        ratio_token(z),
        ratio_token(info.diameter_ratio),
        option_token(info.tool_angle_deg, 6),
    )
}

/// The hash and the optional mast and cutting depth of a v2 fingerprint, or `None` for any
/// other text.
fn parse(signature: &str) -> Option<(u64, Option<f64>, Option<f64>)> {
    let mut parts = signature.split(':');
    if parts.next()? != "2" {
        return None;
    }
    let hash = parts.next()?;
    if hash.len() != 16 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let hash = u64::from_str_radix(hash, 16).ok()?;
    let mast = number(parts.next()?)?.option();
    let depth = number(parts.next()?)?.option();
    if parts.next().is_some() {
        return None;
    }
    Some((hash, mast, depth))
}

/// One stored number of a fingerprint: `-` stands for a value that is not there.
enum Stored {
    /// The `-` of a value that is not there.
    Absent,
    /// A finite number.
    Value(f64),
}

impl Stored {
    /// The number, or `None` when it is absent.
    const fn option(self) -> Option<f64> {
        match self {
            Self::Absent => None,
            Self::Value(value) => Some(value),
        }
    }
}

/// One stored number token: `-` is absent, anything else must parse to a finite number.
fn number(token: &str) -> Option<Stored> {
    if token == "-" {
        return Some(Stored::Absent);
    }
    let value = token.parse::<f64>().ok()?;
    value.is_finite().then_some(Stored::Value(value))
}

/// Whether two optional numbers agree: both absent, or both present and at most `tolerance`
/// apart.
fn within(stored: Option<f64>, current: Option<f64>, tolerance: f64) -> bool {
    match (stored, current) {
        (None, None) => true,
        (Some(stored), Some(current)) => (stored - current).abs() <= tolerance,
        _ => false,
    }
}

/// `value` with `precision` decimals, or `-` when it is not there.
fn option_token(value: Option<f64>, precision: usize) -> String {
    value.map_or_else(|| "-".to_owned(), |number| fixed(number, precision))
}

/// `value` with `precision` decimals and no negative zero, so a mast that comes out as `-0.0`
/// on one run and `0.0` on the next fingerprints the same.
pub(super) fn fixed(value: f64, precision: usize) -> String {
    let text = format!("{value:.precision$}");
    match text.strip_prefix('-') {
        Some(rest) if rest.bytes().all(|b| b == b'0' || b == b'.') => rest.to_owned(),
        _ => text,
    }
}

/// `value` with `precision` decimals in signed form: `+` before a positive value, `-` before
/// a negative one as [`fixed`] writes it, and no sign before a value that rounds to zero, so
/// a signed figure that rounds to zero prints `0.00`, never `+0.00` or `-0.00`.
pub(super) fn fixed_signed(value: f64, precision: usize) -> String {
    let text = fixed(value, precision);
    let unsigned_zero = text.bytes().all(|byte| byte == b'0' || byte == b'.');
    if text.starts_with('-') || unsigned_zero {
        text
    } else {
        format!("+{text}")
    }
}
