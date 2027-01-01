use super::{DEFAULT_PATH_MM, GIRDLE_PATH_FACTOR, PATH_RANGE_MM, PhysicsView};
use crate::gui::optics::element_names::item_label;
use pleochroma::{
    color::body_color::{BodyColor, BodyColors},
    optics::chromophore::{
        ChromophoreCatalogue, ColorRecipe, GlowStrength, ProgressSnapshot, ResolveError,
        ResolvedBands, UV365_NM, UV395_NM, UvGlow, fluorescence_report, resolve,
    },
};
use std::fmt::Write as _;

/// A 0..=1 channel as a byte (clamped, rounded).
fn unit_to_byte(c: f32) -> u8 {
    pleochroma::cast::f32_to_u8((c.clamp(0.0, 1.0) * 255.0).round())
}

/// The readout of the material's own light and the two analytic UV glow swatches, from the
/// recipe's emitters
/// (`fluorescence_report`) at its reference path: nothing is traced.
pub(super) fn fill_glow(
    view: &mut PhysicsView,
    catalogue: &ChromophoreCatalogue,
    recipe: &ColorRecipe,
) {
    let report = fluorescence_report(catalogue, recipe);
    let path = recipe.reference_path_mm;
    let (glow365, glow395) = (report.glow(UV365_NM, path), report.glow(UV395_NM, path));
    let swatch = |glow: &UvGlow| GlowSwatch {
        srgb: glow.srgb.map(unit_to_byte),
        level: (glow.photon_yield / GLOW_LEVEL_FULL).clamp(0.0, 1.0),
        text: glow_caption(glow),
    };
    // The readout names the stronger of the two lamps.
    let best = if glow395.photon_yield > glow365.photon_yield {
        &glow395
    } else {
        &glow365
    };
    view.fluorescence_text = match (best.strength(), best.color_name()) {
        (GlowStrength::None, _) | (_, None) => "Fluorescence: none".to_string(),
        (GlowStrength::Weak, Some(c)) => format!("Fluorescence: weak {c}"),
        (GlowStrength::Strong, Some(c)) => format!("Fluorescence: strong {c}"),
    };
    view.quench_text = report
        .dominant_quencher()
        .map_or_default(|by| format!("quenched by {by}"));
    view.glow = (!report.fluorescence.is_empty()).then(|| [swatch(&glow365), swatch(&glow395)]);
}

/// Photon yield (emitted per lamp photon) shown as a full brightness bar.
const GLOW_LEVEL_FULL: f32 = 0.5;

/// "relative brightness 42 %" caption of a glow swatch.
fn glow_caption(glow: &UvGlow) -> String {
    format!(
        "{:.0} %",
        (glow.photon_yield / GLOW_LEVEL_FULL).clamp(0.0, 1.0) * 100.0
    )
}

pub(super) fn path_hint(stone_width_mm: f32) -> String {
    if stone_width_mm > 0.0 {
        let (low, high) = PATH_RANGE_MM;
        let wanted = stone_width_mm * GIRDLE_PATH_FACTOR;
        let limit = if wanted > high {
            format!(", limited to {high} mm")
        } else if wanted < low {
            format!(", limited to {low} mm")
        } else {
            String::new()
        };
        format!(
            "equivalent path (default {GIRDLE_PATH_FACTOR} \u{d7} girdle width \
             {stone_width_mm:.1} mm{limit})"
        )
    } else {
        format!("equivalent path (no design size: default {DEFAULT_PATH_MM} mm)")
    }
}

/// The tooltip of the path slider: the two ends of [`PATH_RANGE_MM`].
#[must_use]
pub fn path_range_hint() -> String {
    let (low, high) = PATH_RANGE_MM;
    format!("From {low} to {high} millimeters.")
}

/// Re-resolves `recipe` with `catalogue` and stores the budgeted bands: amounts are clamped
/// to the host's range first, `data_version` is the catalogue's. On an error the recipe is
/// untouched.
///
/// # Errors
///
/// The recipe does not resolve: an unknown host, or end members that sum above 1.
pub fn refresh(
    recipe: &mut ColorRecipe,
    catalogue: &ChromophoreCatalogue,
) -> Result<(), ResolveError> {
    let mut resolved = recipe.clone();
    resolved.clamp_amounts(catalogue)?;
    let (tensor, _) = resolve(&resolved, catalogue)?;
    resolved.data_version = catalogue.data_version;
    resolved.resolved_bands = ResolvedBands::from_tensor(&tensor);
    *recipe = resolved;
    Ok(())
}

/// One swatch row: unpolarised, o-ray, e-ray and (biaxial) beta-ray sRGB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeSwatches {
    /// Unpolarised color.
    pub unpol: [u8; 3],
    /// Ordinary ray.
    pub o: [u8; 3],
    /// Extraordinary ray.
    pub e: [u8; 3],
    /// Beta ray of a biaxial host.
    pub beta: Option<[u8; 3]>,
}

pub(super) fn mode_swatches(c: &BodyColors) -> ModeSwatches {
    let rgb = |b: &BodyColor| b.srgb;
    ModeSwatches {
        unpol: rgb(&c.unpolarised),
        o: rgb(&c.o_ray),
        e: rgb(&c.e_ray),
        beta: c.beta_ray.as_ref().map(rgb),
    }
}

/// One glow swatch of a lamp: the emitted color, its relative brightness and a caption.
#[derive(Debug, Clone, PartialEq)]
pub struct GlowSwatch {
    /// Display color (the glow's color, darker for a dim glow).
    pub srgb: [u8; 3],
    /// Relative brightness `0..=1` (photon yield against a bright glow).
    pub level: f32,
    /// "42 %" caption.
    pub text: String,
}

/// Whether two recipes hold the same items in the same amounts, under the same treatments and
/// growth chemistry and at the same strength. The path and the stored bands are not compared.
pub(super) fn same_items(a: &ColorRecipe, b: &ColorRecipe) -> bool {
    a.host == b.host
        && a.entries == b.entries
        && a.treatments == b.treatments
        && a.fermi == b.fermi
        && a.strength == b.strength
}

/// What a recipe holds, for a list of recipes: its items with a plus between them
/// ("Cr (Chromium) + Fe (Iron)"), and "Pure host" for one without any.
pub(super) fn recipe_label(catalogue: &ChromophoreCatalogue, recipe: &ColorRecipe) -> String {
    let items: Vec<String> = recipe
        .entries
        .iter()
        .filter(|e| e.amount > 0.0)
        .map(|e| {
            catalogue
                .end_member(&e.id)
                .map_or_else(|| item_label(&e.id), |m| m.name.clone())
        })
        .collect();
    if items.is_empty() {
        "Pure host".to_string()
    } else {
        items.join(" + ")
    }
}

/// The progress line of a running solve, opened by `lead`.
///
/// It names the search the solve is in, how far the stage of that search is, and the closest
/// color found so far, with a middle dot between the parts ("Solving... round 2, 3 elements:
/// 37 %, closest dE 12.4"). Once the user has asked for the closest recipe so far (`stop_asked`)
/// the line says only that.
#[must_use]
pub fn progress_line(lead: &str, seen: &ProgressSnapshot, stop_asked: bool) -> String {
    if stop_asked {
        return "Stopping... the closest recipe so far follows.".to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    if seen.with_co_dopant {
        parts.push("with a co-dopant".to_string());
    } else if seen.search > 1 {
        parts.push(format!("round {}", seen.search));
    }
    if seen.stage_items > 0 {
        let unit = if seen.stage_items == 1 {
            "element"
        } else {
            "elements"
        };
        let mut stage = format!("{} {unit}", seen.stage_items);
        if let Some(percent) =
            (100 * seen.stage_done.min(seen.stage_total)).checked_div(seen.stage_total)
        {
            let _ = write!(stage, ": {percent} %");
        }
        parts.push(stage);
    }
    if let Some(closest) = seen.closest_delta_e {
        parts.push(format!("closest \u{394}E {closest:.1}"));
    }
    if parts.is_empty() {
        lead.to_string()
    } else {
        format!("{lead} {}", parts.join(" \u{b7} "))
    }
}
