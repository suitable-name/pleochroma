//! The pure parts of an Optical Diagnostics export: the refusal, the companion text and the
//! composition of an analyzed tile onto a finish picture.

use pleochroma::{
    color::{
        ColorSpace,
        metrics::{OPTICAL_MODEL_VERSION, OpticalImage, OpticalImageError},
    },
    optics::raytracer::LightingPreset,
    renderer::optical_overlay::{OpticalPresentation, composite_optical, optical_rgba},
};

/// The legend line of the scintillation layer (white-violet diamond pattern).
const SCINTILLATION_LEGEND: &str = "Scintillation (white-violet diamonds): how much each spot changes over a rock of +/-3 degrees in two directions, fixed scale 0-100.\n";

/// Where a light path of the analytical pass stops, as the legend and the note beside the
/// overlay say it.
pub(super) const BRANCH_STOP_SENTENCES: &str = "Branches below one thousandth stop. Limits or \
     an unsolved crossing can stop a path earlier. Light left untraced is Unresolved.";

/// The companion line of a picture whose Brilliance layer has no energies to draw.
const NO_ENERGY_LINE: &str =
    "The Brilliance layer is not drawn: its energies are not available for this picture.\n";

/// What the export refusal reads of the scene.
#[derive(Clone, Copy, Debug)]
pub struct ExportScene {
    /// The presentation the export opted into; `None` for a clean render.
    pub optical_diagnostics: Option<OpticalPresentation>,
    /// The lighting preset the export lights with.
    pub lighting_preset: LightingPreset,
    /// Whether an HDR map replaces the lighting preset.
    pub has_hdr: bool,
    /// Whether the stone has solved planes.
    pub has_planes: bool,
    /// Whether the stone is posed on the tray.
    pub stone_posed: bool,
}

/// What a diagnostic export's companion text reads of the scene.
#[derive(Clone, Copy, Debug)]
pub struct CompanionScene<'a> {
    /// The presentation the export opted into; `None` writes no companion text.
    pub optical_diagnostics: Option<OpticalPresentation>,
    /// The traced material's name, as the companion text prints it.
    pub material_name: &'a str,
    /// The lighting preset the export lights with.
    pub lighting_preset: LightingPreset,
    /// Whether an HDR map replaces the lighting preset.
    pub has_hdr: bool,
    /// Head-shadow radius in degrees.
    pub head_shadow_deg: f32,
    /// Camera distance from the stone.
    pub distance: f32,
    /// Whether any facet (or the girdle) is frosted.
    pub frosted: bool,
    /// Whether the maps drawn on the picture hold their energies
    /// (`OpticalImage::energy_computed`).
    pub energy_computed: bool,
}

/// Why the diagnostics cannot be drawn on a picture of `scene`, or `None` when they can (or
/// when it does not ask for them).
///
/// Every export, render job and video that carries the diagnostics asks this before any beauty
/// render is queued, and the export pass asks again before it traces.
#[must_use]
pub fn refusal(scene: &ExportScene) -> Option<&'static str> {
    let style = scene.optical_diagnostics?;
    if !scene.has_hdr && scene.lighting_preset == LightingPreset::Aset {
        Some("Optical Diagnostics cannot be combined with ASET")
    } else if !scene.has_planes {
        Some("Optical Diagnostics need a stone with facets")
    } else if scene.stone_posed {
        Some("Optical Diagnostics cannot be combined with a Stone Pose")
    } else if !style.map_mode && !style.scintillation && !style.layers.iter().any(|on| *on) {
        Some("Select an Optical Diagnostics layer or the Diagnostic Map before exporting")
    } else {
        None
    }
}

/// One plain sentence for a failed diagnostic image.
#[must_use]
pub const fn error_text(error: OpticalImageError) -> &'static str {
    match error {
        OpticalImageError::EmptyGeometry => "the stone has no geometry to analyze",
        OpticalImageError::InvalidInput => "the scene is not valid for the analysis",
        OpticalImageError::ResourceLimit => "the picture is too large for the analysis",
        OpticalImageError::Cancelled => "cancelled",
    }
}

/// The one legend file of a tilt video, written beside its frames: the same text as a still's
/// companion file, with the pose line saying the pose varies, then `sweep`.
///
/// `None` when the scene asks for no diagnostics. The text describes the frames; it does not
/// identify them: two stones of the same material and settings have the same legend.
#[must_use]
pub fn sweep_legend(
    scene: &CompanionScene<'_>,
    width: u32,
    height: u32,
    sweep: &str,
) -> Option<String> {
    let style = scene.optical_diagnostics?;
    Some(format!(
        "{}{sweep}\n",
        companion_text(scene, None, width, height, style)
    ))
}

/// The companion text file of a diagnostic export.
///
/// `pose` is `None` for a video's legend, which covers every frame.
#[must_use]
pub fn companion_text(
    scene: &CompanionScene<'_>,
    pose: Option<[f32; 2]>,
    width: u32,
    height: u32,
    style: OpticalPresentation,
) -> String {
    let pose_line = pose.map_or_else(
        || format!("Pose varies per frame; distance {:.5}.", scene.distance),
        |pose| {
            format!(
                "Pose yaw {:.7}, pitch {:.7} radians; distance {:.5}.",
                pose[0], pose[1], scene.distance
            )
        },
    );
    // Present only when the layer is on; the text of the others has no such line.
    let scintillation_line = if style.scintillation {
        SCINTILLATION_LEGEND
    } else {
        ""
    };
    let energy_line = if style.layers[2] && !scene.energy_computed {
        NO_ENERGY_LINE
    } else {
        ""
    };
    // A frosted stone is traced as drawn, so its legend says so instead of listing frosting as
    // unreproduced. A polished stone's legend lists frosting as not reproduced.
    let (unreproduced_frosting, frosted_note) = if scene.frosted {
        (
            "",
            " Frosted facets and the frosted girdle are traced as drawn; Ground surface grades are not.",
        )
    } else {
        (", frosting", "")
    };
    format!(
        "Optical diagnostics model {OPTICAL_MODEL_VERSION}\nAnalytical light paths; Fire = dispersion potential, color spread of 420 to 620 nm on a fixed scale from 0.38 to 1.22 degrees.\nSampling: {width} x {height}, 4 deterministic samples/pixel; finished geometry.\n{pose_line}\nMaterial: {}\nLighting: {}{}; head-shadow {:.3} degrees.\nLayers [windowing, extinction, brilliance, Fire]: {:?}; opacity {}; map mode {}; high contrast {}.\nLegend: cyan / windowing (light that leaves through the pavilion; the render shows the backdrop there); magenta X extinction; green dots returned; gold stipple dispersion potential.\nThe classes are shares of the samples; the shade of the Brilliance layer is energy; Fire is independent. Unknown observations are retained.\nGeometric estimate: body absorption, color zoning, scattering{unreproduced_frosting} and edge rounding are not reproduced.{frosted_note}\n{BRANCH_STOP_SENTENCES}\n{scintillation_line}{energy_line}",
        scene.material_name,
        scene.lighting_preset.label(),
        if scene.has_hdr {
            " (HDR replaces preset)"
        } else {
            ""
        },
        scene.head_shadow_deg,
        style.layers,
        style.opacity,
        style.map_mode,
        style.high_contrast
    )
}

/// Draws one analyzed tile onto its rows of the picture.
pub fn compose_tile_rows(
    rows: &mut [u8],
    map: &OpticalImage,
    style: OpticalPresentation,
    color_space: ColorSpace,
) {
    let mut overlay = optical_rgba(map, style);
    if color_space != ColorSpace::Srgb {
        to_display_space(&mut overlay, color_space);
    }
    let len = overlay.len().min(rows.len());
    composite_optical(&mut rows[..len], &overlay[..len]);
}

/// Re-encodes an sRGB overlay palette into `color_space`. Fully transparent pixels carry no
/// color and are left alone.
pub fn to_display_space(overlay: &mut [u8], color_space: ColorSpace) {
    pleochroma::color::reencode_rgba8(overlay, ColorSpace::Srgb, color_space);
}
