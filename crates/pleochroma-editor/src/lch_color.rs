//! The pure half of the path-aware L*C*h body-color editor.
//!
//! The editor lives in Design settings > Body Color > "Custom...": it solves a typed Tone /
//! Saturation / Hue for the stone's face-up path ([`face_up_path_mm`], the path the render
//! traces through the stone the design is drawn at), shows the swatches of that color at other
//! sizes and the reachability badge, seeds the sliders from a stored color, and makes the one
//! edit that stores the result.
//!
//! The solve is [`solve_body_color`] (seven-band, optical-density space: the same pick is
//! deeper in a larger stone). The stored form is the band rows
//! (`MaterialSelection::body_color_bands_override`, amplitudes per millimetre) next to the
//! nearest legacy triple (`body_color_override`), so a reader that only knows the triple still
//! shows a close color. The path scale is left to the renderer: with the design's girdle
//! width set (`Design::girdle_diameter_mm`) it scales model units to millimetres itself
//! (`render_setup::apply_material_overrides`).
//!
//! A design's color is stored per axis: one L*C*h row for an isotropic host, "Along the Axis" and
//! "Across the Axis" for a uniaxial one, "α", "β" and "γ" for a biaxial one
//! ([`axis_rows`]). Each row is solved with the same seven-band solver; the rows together are
//! one [`VariantChoice`] ([`custom_choice`]) whose tensor has the host's rank, so a pleochroic
//! stone never becomes isotropic by being recolored.
//!
//! [`ColorSubject`] says which stone a set of rows was solved for, so a front end stores them
//! on no other.
//!
//! No Slint here, so the rules are unit-testable without a window.

use std::sync::atomic::AtomicBool;

mod subject;
pub use subject::{ColorSubject, MATERIAL_CHANGED, OTHER_DESIGN, UNITS_CHANGED, WIDTH_CHANGED};

use crate::material_lookup::usable_girdle_mm;
use pleochroma::{
    cast::{f32_to_i32, f64_to_f32},
    color::body_color::{
        BodyColor, Illuminant, body_color_swatches, body_colors, lab_to_lch, lch_to_lab,
        srgb_to_lab,
    },
    optics::{
        absorption::{
            AbsorptionBand, AbsorptionTensor, BandShape, body_color_bands, clear_ray_band,
            legacy_rgb_bands,
        },
        chromophore::{BodyColorTarget, solve_body_color},
        materials::{
            AbsorptionUnit, GemMaterial,
            variants::{TensorRank, face_up_swatch_path, host_rank},
        },
    },
};
use pleochroma_cut_core::{
    MaterialSelection,
    material::{CUSTOM_VARIANT_KEY, CUSTOM_VARIANT_LABEL, VariantChoice, color::swatch_path_units},
};

#[cfg(not(test))]
use pleochroma_cut_core::material::color::nearest_legacy_rgb;

#[cfg(test)]
thread_local! {
    static LEGACY_SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn nearest_legacy_rgb(lab: [f64; 3]) -> [f32; 3] {
    LEGACY_SEARCHES.set(LEGACY_SEARCHES.get() + 1);
    pleochroma_cut_core::material::color::nearest_legacy_rgb(lab)
}

/// The widths (millimetres) of the stones every solved color is shown for, before the open
/// stone's own.
pub const SWATCH_WIDTHS_MM: [f64; 3] = [3.0, 5.0, 10.0];

/// The color a typed (or picked) L*C*h solved to, for one path.
#[derive(Debug, Clone, PartialEq)]
pub struct LchSolve {
    /// The typed target `[L*, C*, h]`.
    pub lch: [f64; 3],
    /// The face-up path (mm) of the stone the color was solved for ([`face_up_path_mm`]).
    pub path_mm: f64,
    /// `Delta E 2000` of the solved color from the target.
    pub delta_e: f64,
    /// Whether the solver reached the target (within its tolerance).
    pub reachable: bool,
    /// The band rows `[centre_nm, width_nm, amplitude_per_mm]` (zero bands dropped; empty
    /// for a colorless solve).
    pub bands: Vec<[f32; 3]>,
    /// sRGB (0..1) of the solved color in a stone of each of [`SWATCH_WIDTHS_MM`], then at the
    /// open stone's own path.
    pub swatches: Vec<[f32; 3]>,
}

impl LchSolve {
    /// The legacy `[R, G, B]` triple nearest the solved color at the stone's own face-up path
    /// (the last swatch of [`Self::swatches`]).
    ///
    /// It is computed when a color is stored ([`recoloured_with_solve`]) or shown, never by the
    /// solve itself.
    #[must_use]
    pub fn legacy_triple(&self) -> [f32; 3] {
        let at_stone = self.swatches.last().copied().unwrap_or([1.0; 3]);
        nearest_legacy_rgb(srgb_to_lab(at_stone.map(f64::from)))
    }
}

/// Solves `lch` for `path_mm`; `None` when `cancel` was set (a newer request superseded it).
#[must_use]
pub fn solve_lch(lch: [f64; 3], path_mm: f64, cancel: &AtomicBool) -> Option<LchSolve> {
    let target = BodyColorTarget { lch, path_mm };
    let solution = solve_body_color(&target, cancel).ok()?;
    let bands = body_color_bands(solution.amplitudes_per_mm)
        .iter()
        .map(|band| [band.center_nm, band.width_nm, band.peak])
        .collect();
    let swatches = swatches_for(&solution.amplitudes_per_mm, path_mm);
    Some(LchSolve {
        lch,
        path_mm,
        delta_e: solution.delta_e,
        reachable: solution.reachable,
        bands,
        swatches,
    })
}

/// The color of `amplitudes` (per mm) in a stone 3, 5 and 10 mm wide, and at `path_mm`.
fn swatches_for(amplitudes: &[f32; 7], path_mm: f64) -> Vec<[f32; 3]> {
    let mut paths: Vec<f64> = SWATCH_WIDTHS_MM
        .iter()
        .map(|&width| face_up_path_mm(Some(width)))
        .collect();
    paths.push(path_mm);
    body_color_swatches(amplitudes, &paths)
}

/// An sRGB swatch (0..1) as the bytes the UI paints.
#[must_use]
pub fn swatch_bytes(rgb: [f32; 3]) -> [u8; 3] {
    rgb.map(channel_byte)
}

/// One sRGB channel (0..1, clamped) as a byte.
fn channel_byte(v: f32) -> u8 {
    let rounded = (v.clamp(0.0, 1.0) * 255.0).round();
    u8::try_from(f32_to_i32(rounded)).unwrap_or_default()
}

/// The captions under the swatches: the fixed widths, then the stone's own.
#[must_use]
pub fn swatch_labels(stone_width_mm: f64) -> Vec<String> {
    let mut labels: Vec<String> = SWATCH_WIDTHS_MM
        .iter()
        .map(|mm| format!("{mm:.0} mm"))
        .collect();
    labels.push(format!("This stone {stone_width_mm:.1} mm"));
    labels
}

/// The badge under the swatches.
#[must_use]
pub fn badge_text(delta_e: f64, reachable: bool) -> String {
    if reachable {
        format!("Reachable (Delta E {delta_e:.1})")
    } else {
        format!(
            "Not fully reachable with the seven-band color model: the closest color is Delta E {delta_e:.1} away. Try less saturation or a lighter tone."
        )
    }
}

/// The face-up optical path (mm) of the stone a design with `girdle_diameter_mm` is drawn at:
/// `face_up_swatch_path(AbsorptionUnit::PerMm, stone_width_mm(girdle_diameter_mm))`.
///
/// It is the path the render traces through a per-millimetre material on that stone
/// (`render_setup::apply_material_overrides`): 9.905 mm for the unset 7 mm stone, 1.415 mm per
/// millimetre of girdle width otherwise. The Custom Color editor solves every row at this path,
/// so the stored per-millimetre bands render as the swatch the editor showed.
#[must_use]
pub fn face_up_path_mm(girdle_diameter_mm: Option<f64>) -> f64 {
    face_up_swatch_path(
        AbsorptionUnit::PerMm,
        f64_to_f32(stone_width_mm(girdle_diameter_mm)),
    )
}

/// The width of the stone (mm) a design with `girdle_diameter_mm` is drawn at.
///
/// It is the girdle when it is usable ([`usable_girdle_mm`]: positive and finite), or the 7 mm
/// default (`PHYSICS_DEFAULT_STONE_WIDTH_MM`) while none is set, which is also the width the
/// render uses for it. This is the width a Custom Color stores as its `reference_path_mm`, and
/// the width [`face_up_path_mm`] takes the solver path from.
#[must_use]
pub fn stone_width_mm(girdle_diameter_mm: Option<f64>) -> f64 {
    usable_girdle_mm(girdle_diameter_mm)
        .unwrap_or_else(|| f64::from(pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM))
}

/// The width of the stone on view (mm), where 0 means that none is set.
///
/// [`stone_width_mm`] of `width_mm`, so a width that is not positive is the default.
#[must_use]
pub fn shown_stone_width_mm(width_mm: f32) -> f64 {
    stone_width_mm((width_mm > 0.0).then(|| f64::from(width_mm)))
}

/// `[L*, C*, h]` the editor opens on for a design's stored color, for a stone
/// `stone_width_mm` wide, clamped into the slider ranges ([`lch_from_srgb`]): the color the
/// stone shows at its own width.
///
/// From the bands when it has them, else from the triple; `None` for a design with the
/// material's own color (the caller then keeps the editor's default).
///
/// The bands are decoded with the real codec (`GemMaterial::with_body_color_bands`) and the
/// color is evaluated at the render's face-up path for that width ([`face_up_path_mm`]), so the
/// seed comes from the stored spectrum itself, whatever its shape (a legacy wavelength-domain
/// row, an off-basis centre, duplicate rows that add up). A legacy triple is evaluated over the
/// render's per-model-unit path at that width ([`swatch_path_units`]: one model unit at 7 mm),
/// so a wider stone opens darker. The solve that follows is a refit and is stored only on an
/// edit.
#[must_use]
pub fn lch_from_material(material: &MaterialSelection, stone_width_mm: f64) -> Option<[f64; 3]> {
    if let Some(rows) = material
        .body_color_bands_override
        .as_deref()
        .filter(|rows| !rows.is_empty())
    {
        let gem = GemMaterial::new_custom("seed", 1.5, 0.0, 0.0, [0.0; 3])
            .with_body_color_bands(rows, 1.0);
        let path_mm = face_up_path_mm(Some(stone_width_mm));
        let srgb = body_colors(&gem.absorption, path_mm, Illuminant::D65)
            .unpolarised
            .srgb
            .map(|byte| f64::from(byte) / 255.0);
        return Some(lch_from_srgb(srgb));
    }
    material.body_color_override.map(|triple| {
        let tensor = AbsorptionTensor::isotropic(legacy_rgb_bands(triple));
        let path_mm = swatch_path_units(f64_to_f32(stone_width_mm));
        let srgb = body_colors(&tensor, path_mm, Illuminant::D65)
            .unpolarised
            .srgb
            .map(|byte| f64::from(byte) / 255.0);
        lch_from_srgb(srgb)
    })
}

/// The slider range of Saturation (C*): the picked color is clamped into it.
pub const MAX_CHROMA: f64 = 130.0;

/// The L*C*h of a picked screen color (sRGB 0..1), clamped into the sliders' ranges.
#[must_use]
pub fn lch_from_srgb(srgb: [f64; 3]) -> [f64; 3] {
    let [l, c, h] = lab_to_lch(srgb_to_lab(srgb));
    [
        l.clamp(0.0, 100.0),
        c.clamp(0.0, MAX_CHROMA),
        h.rem_euclid(360.0),
    ]
}

/// The selection with `solve` stored as the design's body color (bands plus the nearest
/// triple), or `None` when the design already has exactly that (no undo step is added).
///
/// A plain color replaces the stone's pattern (the pattern would otherwise hide it).
#[must_use]
pub fn recoloured_with_solve(
    material: &MaterialSelection,
    solve: &LchSolve,
) -> Option<MaterialSelection> {
    let bands = (!solve.bands.is_empty()).then(|| solve.bands.clone());
    let next = material
        .clone()
        .with_color_pattern(None)
        .with_body_color_bands(Some(solve.legacy_triple()), bands, None);
    (next != *material).then_some(next)
}

/// One color row of the Custom editor: a direction of the crystal the cutter sets a color for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AxisRow {
    /// The row's name in Title Case ("Along the Axis").
    pub label: &'static str,
    /// A short name for a swatch caption ("Along").
    pub short: &'static str,
    /// One plain sentence for the tooltip: which direction this row colors.
    pub hint: &'static str,
}

/// The one row of an isotropic host.
const ISOTROPIC_ROWS: [AxisRow; 1] = [AxisRow {
    label: "Color",
    short: "Color",
    hint: "The one color of this stone. An isotropic material shows the same color in every direction.",
}];

/// The two rows of a uniaxial host: the ordinary and the extraordinary ray.
const UNIAXIAL_ROWS: [AxisRow; 2] = [
    AxisRow {
        label: "Along the Axis",
        short: "Along",
        hint: "The color the stone shows when you look along its crystal axis (the ordinary ray).",
    },
    AxisRow {
        label: "Across the Axis",
        short: "Across",
        hint: "The color the stone shows when you look across its crystal axis (the extraordinary ray).",
    },
];

/// The three rows of a biaxial host: the principal directions α, β and γ.
const BIAXIAL_ROWS: [AxisRow; 3] = [
    AxisRow {
        label: "\u{3b1}",
        short: "\u{3b1}",
        hint: "The color along the \u{3b1} direction of the crystal (the lowest of its three refractive indices).",
    },
    AxisRow {
        label: "\u{3b2}",
        short: "\u{3b2}",
        hint: "The color along the \u{3b2} direction of the crystal (the middle refractive index).",
    },
    AxisRow {
        label: "\u{3b3}",
        short: "\u{3b3}",
        hint: "The color along the \u{3b3} direction of the crystal (the highest of its three refractive indices).",
    },
];

/// The rows the Custom editor shows for a host of `rank`: one, two or three. The order is the
/// tensor's own (`o_ray`, then `beta_ray` when there is one, then `e_ray`).
#[must_use]
pub const fn axis_rows(rank: TensorRank) -> &'static [AxisRow] {
    match rank {
        TensorRank::Isotropic => &ISOTROPIC_ROWS,
        TensorRank::Uniaxial => &UNIAXIAL_ROWS,
        TensorRank::Biaxial => &BIAXIAL_ROWS,
    }
}

/// `rows` fitted to a stone of `rank`.
///
/// `rows` holds one `[L*, C*, h]` per direction, in the order of [`axis_rows`]. The result is
/// the rows unchanged when the number fits; the first row again for a new middle one; without
/// the middle one; the mean in L*a*b* for one direction; one color on every direction. It is
/// empty for no rows.
#[must_use]
pub fn lch_for_rank(rows: &[[f64; 3]], rank: TensorRank) -> Vec<[f64; 3]> {
    match (rows, axis_rows(rank).len()) {
        ([], _) => Vec::new(),
        (rows, count) if rows.len() == count => rows.to_vec(),
        (rows, 1) => vec![mean_lch(rows)],
        ([first, second], 3) => vec![*first, *first, *second],
        ([first, _, last], 2) => vec![*first, *last],
        ([first, ..], count) => vec![*first; count],
    }
}

/// The mean of `rows` in L*a*b*.
fn mean_lch(rows: &[[f64; 3]]) -> [f64; 3] {
    let mut sum = [0.0_f64; 3];
    for row in rows {
        for (total, value) in sum.iter_mut().zip(lch_to_lab(*row)) {
            *total += value;
        }
    }
    let count = f64::from(u32::try_from(rows.len()).unwrap_or(u32::MAX));
    lab_to_lch(sum.map(|total| total / count))
}

/// The `[L*, C*, h]` of a body color (its gamut-mapped sRGB bytes), inside the sliders' ranges.
#[must_use]
pub fn lch_of_body_color(color: &BodyColor) -> [f64; 3] {
    lch_from_srgb(color.srgb.map(|byte| f64::from(byte) / 255.0))
}

/// A coarse name for a color: "Blue", "Yellow Green", "Colorless". Used in tooltips and the
/// row captions, so a cutter reads the direction colors of a pleochroic stone without a chart.
///
/// A chroma under 6 is "Colorless" (L* above 90), "Black" (L* below 25) or "Gray". Otherwise the
/// hue (degrees, wrapping at 360) picks the band: under 20 "Pink", 20 to 50 "Red", 50 to 75
/// "Orange", 75 to 105 "Yellow", 105 to 130 "Yellow Green", 130 to 170 "Green", 170 to 210
/// "Teal", 210 to 310 "Blue" (sRGB blue and royal blue included), 310 to 325 "Violet", the rest
/// "Pink". A non-finite value has no family: `None`.
#[must_use]
pub fn color_family(lch: [f64; 3]) -> Option<&'static str> {
    let [lightness, chroma, hue] = lch;
    if !lightness.is_finite() || !chroma.is_finite() || !hue.is_finite() {
        return None;
    }
    if chroma < 6.0 {
        return Some(if lightness > 90.0 {
            "Colorless"
        } else if lightness < 25.0 {
            "Black"
        } else {
            "Gray"
        });
    }
    Some(match hue.rem_euclid(360.0) {
        h if h < 20.0 => "Pink",
        h if h < 50.0 => "Red",
        h if h < 75.0 => "Orange",
        h if h < 105.0 => "Yellow",
        h if h < 130.0 => "Yellow Green",
        h if h < 170.0 => "Green",
        h if h < 210.0 => "Teal",
        h if h < 310.0 => "Blue",
        h if h < 325.0 => "Violet",
        _ => "Pink",
    })
}

/// The optical path (in the unit of `unit`'s amplitudes) the editor reads a tensor at: the
/// render's face-up path for a stone `stone_width_mm` wide ([`face_up_swatch_path`]).
///
/// A `ModelUnit` tensor (every built-in host and its Material Default) is read at about one model
/// unit, so it is not read at five to ten times the optical density the render gives it; a
/// `PerMm` one (a stored Custom Color) at the render's own face-up path, which is the path its
/// rows were solved at ([`face_up_path_mm`]), so it seeds exactly what it solved.
fn seed_path(unit: AbsorptionUnit, stone_width_mm: f64) -> f64 {
    face_up_swatch_path(unit, f64_to_f32(stone_width_mm))
}

/// `[L*, C*, h]` of each direction of `tensor`, one entry per row of `rank` ([`axis_rows`]).
///
/// The directions are the ordinary ray, the `beta_ray` (a biaxial host only; a tensor without one
/// gives its ordinary ray, the `alpha == beta` case) and the extraordinary ray. Every direction
/// is read at [`seed_path`] for a stone `stone_width_mm` wide.
#[must_use]
pub fn axis_lch_from_tensor(
    tensor: &AbsorptionTensor,
    unit: AbsorptionUnit,
    rank: TensorRank,
    stone_width_mm: f64,
) -> Vec<[f64; 3]> {
    let path_mm = seed_path(unit, stone_width_mm);
    let colors = body_colors(tensor, path_mm, Illuminant::D65);
    match rank {
        TensorRank::Isotropic => vec![lch_of_body_color(&colors.o_ray)],
        TensorRank::Uniaxial => vec![
            lch_of_body_color(&colors.o_ray),
            lch_of_body_color(&colors.e_ray),
        ],
        TensorRank::Biaxial => vec![
            lch_of_body_color(&colors.o_ray),
            lch_of_body_color(colors.beta_ray.as_ref().unwrap_or(&colors.o_ray)),
            lch_of_body_color(&colors.e_ray),
        ],
    }
}

/// The rows the Custom editor opens on for a design's stone: one `[L*, C*, h]` per row of the
/// host's rank.
///
/// * A color variant (a picked variant or an earlier Custom color): the color of each of its
///   directions, read in the variant's own unit ([`axis_lch_from_tensor`]).
/// * A legacy single color (one of the nine presets, or a plain triple): that one color on
///   every row, which is what "Convert" starts from.
/// * Otherwise the host's own tensor, direction by direction in the host's own unit, so a small
///   hue change keeps the host's pleochroism and the editor never opens black.
///
/// `stone_width_mm` is the width the render draws the stone at; every row is read at the
/// face-up path of a stone that wide ([`seed_path`]).
#[must_use]
pub fn seed_axis_lch(
    material: &MaterialSelection,
    host: &GemMaterial,
    stone_width_mm: f64,
) -> Vec<[f64; 3]> {
    let rank = host_rank(host);
    if let Some(choice) = &material.color_variant_override {
        return axis_lch_from_tensor(&choice.absorption, choice.unit, rank, stone_width_mm);
    }
    if let Some(lch) = lch_from_material(material, stone_width_mm) {
        return vec![lch; axis_rows(rank).len()];
    }
    axis_lch_from_tensor(&host.absorption, host.absorption_unit, rank, stone_width_mm)
}

/// Solves every row of the Custom editor: `lch[i]` for row `i`, at `path_mm`.
///
/// A row whose target and path equal an earlier solve in `previous` (same index) is not solved
/// again, so moving one slider re-solves one row. `None` when `cancel` was set (a newer request
/// superseded this one).
#[must_use]
pub fn solve_axes(
    lch: &[[f64; 3]],
    previous: &[Option<LchSolve>],
    path_mm: f64,
    cancel: &AtomicBool,
) -> Option<Vec<LchSolve>> {
    lch.iter()
        .enumerate()
        .map(|(row, target)| {
            let kept = previous.get(row).and_then(Option::as_ref).filter(|solve| {
                solve.lch == *target && solve.path_mm.to_bits() == path_mm.to_bits()
            });
            kept.map_or_else(
                || solve_lch(*target, path_mm, cancel),
                |solve| Some(solve.clone()),
            )
        })
        .collect()
}

/// The bands of a solve as absorption bands: the solver's rows are energy-domain Gaussians
/// (`[centre_nm, sigma_cm1, amplitude_per_mm]`).
fn bands_of(solve: &LchSolve) -> Vec<AbsorptionBand> {
    solve
        .bands
        .iter()
        .map(|row| AbsorptionBand {
            center_nm: row[0],
            width_nm: row[1],
            peak: row[2],
            shape: BandShape::GaussianEnergy,
        })
        .collect()
}

/// The tensor of the Custom editor's rows: `solves[i]` is row `i` of `rank` ([`axis_rows`]).
///
/// The tensor has the rank of the host: isotropic for [`TensorRank::Isotropic`], `uniaxial` for
/// two rows, `biaxial` for three. `None` when the number of solves does not match the rank. A
/// colorless row beside a colored one is stored explicitly as clear: the one zero-absorption
/// row `CLEAR_RAY_ROW`, so no band set is empty while another is not (`VariantProblem::Empty`)
/// and the clear ray absorbs exactly nothing. A stored faint stand-in band for the clear ray
/// loads as the ordinary band it holds.
#[must_use]
pub fn tensor_from_solves(rank: TensorRank, solves: &[LchSolve]) -> Option<AbsorptionTensor> {
    if solves.len() != axis_rows(rank).len() {
        return None;
    }
    let mut sets: Vec<Vec<AbsorptionBand>> = solves.iter().map(bands_of).collect();
    if sets.iter().any(|set| !set.is_empty()) {
        for set in &mut sets {
            if set.is_empty() {
                set.push(clear_ray_band());
            }
        }
    }
    let mut sets = sets.into_iter();
    match (rank, sets.next(), sets.next(), sets.next()) {
        (TensorRank::Isotropic, Some(one), None, None) => Some(AbsorptionTensor::isotropic(one)),
        (TensorRank::Uniaxial, Some(o), Some(e), None) => Some(AbsorptionTensor::uniaxial(o, e)),
        (TensorRank::Biaxial, Some(alpha), Some(beta), Some(gamma)) => {
            Some(AbsorptionTensor::biaxial(alpha, beta, gamma))
        }
        _ => None,
    }
}

/// The Custom editor's rows as the [`VariantChoice`] a design stores.
///
/// Key [`CUSTOM_VARIANT_KEY`], label [`CUSTOM_VARIANT_LABEL`], the tensor of
/// [`tensor_from_solves`] (so a pleochroic host gets a pleochroic tensor), per millimetre.
/// `stone_width_mm` is the width of the stone the colors were solved for; it is stored as the
/// choice's `reference_path_mm`, which means a stone width for every variant. The bands are per
/// millimetre, so the choice renders at the colors the solves showed at [`face_up_path_mm`] of
/// that width. `None` when `solves` does not match `rank`.
#[must_use]
pub fn custom_choice(
    rank: TensorRank,
    solves: &[LchSolve],
    stone_width_mm: f64,
) -> Option<VariantChoice> {
    let absorption = tensor_from_solves(rank, solves)?;
    Some(VariantChoice {
        key: CUSTOM_VARIANT_KEY.to_owned(),
        label: CUSTOM_VARIANT_LABEL.to_owned(),
        absorption,
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: f64_to_f32(stone_width_mm),
    })
}

/// The face-up color of `tensor` at `path_mm`, then the color of each direction (ordinary ray,
/// `beta_ray` if any, extraordinary ray), as sRGB `0..=1`: the swatches of the per-axis editor.
#[must_use]
pub fn direction_swatches(tensor: &AbsorptionTensor, path_mm: f64) -> Vec<[f32; 3]> {
    let colors = body_colors(tensor, path_mm, Illuminant::D65);
    let rgb = |color: &BodyColor| color.srgb.map(|byte| f32::from(byte) / 255.0);
    let mut swatches = vec![rgb(&colors.unpolarised), rgb(&colors.o_ray)];
    if let Some(beta) = &colors.beta_ray {
        swatches.push(rgb(beta));
    }
    swatches.push(rgb(&colors.e_ray));
    swatches
}

/// The selection with `choice` stored as the design's color, or `None` when the design already
/// has exactly that (no undo step is added).
///
/// A plain color replaces the stone's pattern (the pattern would otherwise hide it); the legacy
/// colors are dropped with it (see [`MaterialSelection::with_color_variant`]).
#[must_use]
pub fn recoloured_with_choice(
    material: &MaterialSelection,
    choice: VariantChoice,
) -> Option<MaterialSelection> {
    let next = material
        .clone()
        .with_color_pattern(None)
        .with_color_variant(Some(choice));
    (next != *material).then_some(next)
}

#[cfg(test)]
mod tests;
