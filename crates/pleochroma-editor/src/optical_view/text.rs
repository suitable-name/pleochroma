//! The texts of Optical Diagnostics: the summary line, the hover read-out, the facet names,
//! the limitations and the refusals.

use std::fmt::Write as _;

use pleochroma::{
    cast::f32_to_u32,
    color::metrics::{OpticalImage, scintillation_index_at},
    geometry::meet_solver::SolvedTier,
    optics::{
        materials::GemMaterial,
        raytracer::{LightingModel, LightingPreset},
    },
};
use pleochroma_cut_core::{AlignedMasts, Design};
use pleochroma_solid::facet_map::FacetMap;

/// The reason shown while the stone is posed on the tray.
pub const STONE_POSE_REASON: &str = "Not with a Stone Pose";

/// The visible-area shares of `map`, plus its scintillation when the layer is on and the map
/// computed it.
///
/// A map without a computed pixel has no scintillation figure, and the line names none.
#[must_use]
pub fn summary_text(map: &OpticalImage, with_scintillation: bool) -> String {
    let f = map.total.fractions();
    // A no-break space joins each name to its value, so a narrow panel breaks the line between
    // the shares and never leaves a value alone on the next line.
    let mut text = format!(
        "Visible-Area Shares: W\u{a0}{:.1}% · E\u{a0}{:.1}% · B\u{a0}{:.1}% · Unknown\u{a0}{:.1}%",
        f[0] * 100.0,
        f[1] * 100.0,
        f[2] * 100.0,
        f[3] * 100.0
    );
    if map.energy_computed {
        let _ = write!(
            text,
            " · Brilliance\u{a0}Energy\u{a0}{:.1}% · Glare\u{a0}Energy\u{a0}{:.1}%",
            map.total.brilliance_energy() * 100.0,
            map.total.glare_energy() * 100.0
        );
    } else {
        text.push_str(" · Energies\u{a0}Not\u{a0}Available");
    }
    if with_scintillation && let Some(scintillation) = map.scintillation_pct() {
        let _ = write!(
            text,
            " · Visible-Area Scintillation (Map) {scintillation:.0}%"
        );
    }
    text
}

/// The name of facet `id` as the hover read-out shows it.
///
/// `labels` are the tier labels the scene registered, if it registered any; `None` means no
/// scene is known, so the facet is numbered only. A facet without a registered name reads
/// `Facet N (Tier Label Unavailable)`, and an id at or beyond the `planes` plane count is a
/// concave tool surface and reads `Concave Tool Surface N (Tier Label Unavailable)`.
#[must_use]
pub fn facet_labels(labels: Option<&[String]>, planes: usize, id: usize) -> String {
    let Some(labels) = labels else {
        return format!("Facet {}", id + 1);
    };
    // A preform plane is registered with an empty name: it reads like an unnamed one.
    labels
        .get(id)
        .filter(|label| !label.is_empty())
        .cloned()
        .unwrap_or_else(|| {
            if id >= planes {
                format!(
                    "Concave Tool Surface {} (Tier Label Unavailable)",
                    id - planes + 1
                )
            } else {
                format!("Facet {} (Tier Label Unavailable)", id + 1)
            }
        })
}

/// The on-facet name of every plane of `design` as solved with `masts`, by plane id.
///
/// These are the `labels` of [`hover_text`], whose `planes` is their count. A concave tool
/// surface has no entry and reads by its ordinal. `None` when the masts do not fit the design.
#[must_use]
pub fn design_facet_labels(design: &Design, masts: &[SolvedTier]) -> Option<Vec<String>> {
    let aligned = AlignedMasts::try_new(design, masts).ok()?;
    let map = FacetMap::from_design(design, &aligned);
    let planes = design.planes_from_aligned(&aligned).len();
    Some((0..planes).map(|id| map.facet_label(id)).collect())
}

fn entry_label(labels: Option<&[String]>, planes: usize, id: Option<usize>) -> String {
    id.map_or_else(
        || "No Center-Ray Hit".to_string(),
        |id| facet_labels(labels, planes, id),
    )
}

fn exit_label(labels: Option<&[String]>, planes: usize, id: Option<usize>) -> String {
    id.map_or_else(
        || "No Exit".to_string(),
        |id| facet_labels(labels, planes, id),
    )
}

/// Index of the map pixel under the normalized position `(u, v)`; `None` outside the map.
///
/// The position is inside `[0, 1)` here, so the scaled coordinate is non-negative; the saturating
/// conversion (`pleochroma::cast`) and the clamp keep it below the extent whatever rounding does.
#[must_use]
pub(crate) fn pixel_under(map: &OpticalImage, u: f32, v: f32) -> Option<usize> {
    if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) || map.width == 0 || map.height == 0 {
        return None;
    }
    let x = f32_to_u32(u * map.width as f32).min(map.width - 1);
    let y = f32_to_u32(v * map.height as f32).min(map.height - 1);
    Some(y as usize * map.width as usize + x as usize)
}

/// The read-out text for the pixel at `(u, v)`, or an empty string outside the map.
///
/// `labels` are the tier labels the scene the map was traced for registered (`None`: no
/// scene, so facets are numbered only) and `planes` its plane count; see [`facet_labels`].
#[must_use]
pub fn hover_text(
    map: &OpticalImage,
    labels: Option<&[String]>,
    planes: usize,
    u: f32,
    v: f32,
) -> String {
    let Some((index, pixel)) =
        pixel_under(map, u, v).and_then(|i| map.pixels.get(i).map(|p| (i, p)))
    else {
        return String::new();
    };
    let f = pixel.fractions();
    let surfaces = if pixel.mixed_facets {
        " (Mixed Subpixel Surfaces)"
    } else {
        " (Center Ray)"
    };
    let fire = if map.fire_computed {
        format!(
            "{:.5} Deg; {} Qualifying / {} Rejected Samples",
            pixel.fire_deg(),
            pixel.fire_qualified,
            pixel.fire_rejected
        )
    } else {
        "Not Computed".to_string()
    };
    let energy = if map.energy_computed {
        format!(
            "Brilliance {:.1}% · Glare {:.1}%",
            pixel.brilliance_energy() * 100.0,
            pixel.glare_energy() * 100.0
        )
    } else {
        "Not Available".to_string()
    };
    let mut text = format!(
        "W {:.1}% · E {:.1}% · B {:.1}% · Unknown {:.1}% | {}{} | Exit {} · {} Reflections · {} | Energy {energy} | Fire {}",
        f[0] * 100.0,
        f[1] * 100.0,
        f[2] * 100.0,
        f[3] * 100.0,
        entry_label(labels, planes, pixel.centre.entry_facet),
        surfaces,
        exit_label(labels, planes, pixel.centre.exit_facet),
        pixel.centre.bounces,
        pixel.centre.reason,
        fire
    );
    if map.scint_computed {
        text.push_str(&scintillation_read_out(map, index));
    }
    text
}

/// The scintillation part of the read-out: the pixel's 0-100 index, the one the overlay draws.
fn scintillation_read_out(map: &OpticalImage, index: usize) -> String {
    scintillation_index_at(map, index).map_or_else(
        || " | Scint Not Computed".to_string(),
        |value| format!(" | Scint {value:.0}"),
    )
}

/// The limitations line shown with the overlay: one notice per thing the analytical pass
/// leaves out.
///
/// `has_hdr` is whether an HDR map lights the scene (it replaces the lighting preset);
/// `fluorescence` is whether the material's emitters are active. A scattering stone without
/// active emitters says "Scattering is not included."; one with them keeps the longer
/// sentence naming both scattering and the glow under the stone's own emission.
#[must_use]
pub fn optical_limitations(
    material: &GemMaterial,
    has_hdr: bool,
    lighting: LightingPreset,
    fluorescence: bool,
) -> String {
    let mut notices = vec![
        super::export::BRANCH_STOP_SENTENCES,
        "Not spectral pixel attribution.",
    ];
    if !material.absorption.o_ray.is_empty()
        || !material.absorption.e_ray.is_empty()
        || material.zoning.is_some()
    {
        notices.push("Body absorption and color zoning are not included.");
    }
    if material.scattering_sigma_s > 0.0 || fluorescence {
        notices.push(if fluorescence {
            "Scattering and glow under its own emission are not included."
        } else {
            "Scattering is not included."
        });
    }
    if material.edge_rounding_radius > 0.0 {
        notices.push("Sharp interfaces; rounding is not included.");
    }
    if has_hdr || lighting.model() == LightingModel::Studio {
        notices.push("The analytical observer shadow uses the standard cone for Studio/HDR.");
    }
    notices.push("Surface glare is not part of these internal light-path classes.");
    notices.join(" ")
}

/// Why the diagnostic pass cannot run for a scene, or `None` when it can.
///
/// `material_unresolved` is the reason the material is unresolved, if it is; `has_planes` is
/// whether the stone has solved planes; `stone_posed` whether the stone is posed on the tray;
/// `has_hdr` whether an HDR map lights the scene; `lighting` the lighting preset.
#[must_use]
pub fn optical_refusal(
    material_unresolved: Option<&str>,
    has_planes: bool,
    stone_posed: bool,
    has_hdr: bool,
    lighting: LightingPreset,
) -> Option<String> {
    if let Some(reason) = material_unresolved {
        return Some(reason.to_owned());
    }
    if !has_planes {
        return Some("No solved geometry".to_string());
    }
    // The analytic map is pixel-aligned to the traced picture and describes the stone as
    // designed, so it is off while the stone is posed, on either tab.
    if stone_posed {
        return Some(STONE_POSE_REASON.to_string());
    }
    if !has_hdr && lighting == LightingPreset::Aset {
        return Some(
            "ASET already uses diagnostic colors; select another lighting preset".to_string(),
        );
    }
    None
}
