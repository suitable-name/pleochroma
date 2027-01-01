//! The fingerprint stored beside each cached catalogue artefact (previews and tilt
//! curves), naming what it was computed with.

use super::{
    PREVIEW_EXPOSURE, PREVIEW_HEAD_SHADOW_DEG, PREVIEW_LIGHT_PITCH, PREVIEW_LIGHT_YAW,
    PREVIEW_LIGHTING_PRESET, PREVIEW_SURFACE_GLARE, PreviewOptics,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_solid::mesh_cache::fnv1a_64;
use pleochroma_vault::model::{
    frosting::StoredTierFrosting,
    material::material_name_key,
    preview::{PreviewAxis, PreviewMaterialSource, PreviewMaterialState},
};
use std::{collections::BTreeMap, fmt::Write as _, sync::LazyLock};

mod effects;
pub use effects::EffectsKey;

/// Which cached catalogue artefact a [`cache_fingerprint`] describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheKind {
    /// The front/top preview PNGs (`Database::save_preview_images`): `size` x `size`
    /// pixels, `spp` samples per pixel, at most `max_bounces` bounces per path.
    Preview {
        /// Square render dimension in pixels.
        size: u32,
        /// Samples per pixel.
        spp: u32,
        /// Bounce cap of the render.
        max_bounces: u32,
    },
    /// The solid stand-in picture (`super::StandIn`): `size` x `size`
    /// pixels, no samples and no material. Never equal to a traced key, so a design that only
    /// has this picture still counts as missing its preview.
    SolidDraft {
        /// Square render dimension in pixels.
        size: u32,
    },
    /// The tilt-performance curves (`Database::save_tilt_curves`): a fixed sweep with
    /// no image size or sample budget of its own.
    TiltCurves,
    /// Persistent deterministic thumbnails.
    RayPreview {
        /// Square render dimension.
        size: u32,
        /// Fixed anti-aliasing tap count.
        taps: u8,
        /// Whether three dispersion chains are traced.
        fire: bool,
        /// Bounce cap of the render.
        max_bounces: u32,
    },
    /// Temporary deterministic drafts never satisfy a persistent preview request.
    RayDraft {
        /// Square render dimension.
        size: u32,
        /// Fixed anti-aliasing tap count.
        taps: u8,
        /// Whether three dispersion chains are traced.
        fire: bool,
        /// Bounce cap of the render.
        max_bounces: u32,
    },
}

/// What a fingerprint says about the material a design was rendered or swept in: the
/// persisted preview material, the stone size it was sized with and where it came from.
///
/// Built from the persisted `diagram_previews` state (`Self::from_state`) by the staleness
/// scans, and from the resolved design by the writers, so a stored fingerprint and the
/// one a scan builds for the same state are the same string.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FingerprintMaterial<'a> {
    /// The persisted material name; `None` before one has been picked.
    pub name: Option<&'a str>,
    /// The girdle width in millimetres the material is sized with; `0.0` (or anything
    /// that is not a finite positive number) is "not set", the 7 mm calibration.
    pub girdle_mm: f64,
    /// Whether the name and size came from the design's own file rather than from the
    /// refractive-index pick.
    pub from_design_file: bool,
    /// The optics stamp of the library material used for the stone. Built-ins and material
    /// data from the design file itself have no stamp. The file's data is in `design_override`.
    pub optics: Option<&'a str>,
    /// [`frosting_hash`] of the design's stored frosting; `0` for a polished design, which
    /// adds nothing to the text. Not part of the persisted material state: a caller adds it
    /// with [`Self::with_frosting`].
    pub frosting: u64,
    /// The design's own crystal axis. A material's stored default is in its optics stamp.
    pub axis: Option<AxisKey>,
    /// The design's render physics ([`EffectsKey`]): inclusions and play-of-color, the surface
    /// finish and the abraded edge. [`EffectsKey::NONE`] adds nothing to the text. Not part of
    /// the persisted material state: a caller adds it with [`Self::with_effects`].
    pub effects: EffectsKey,

    /// The hash of the material overrides the design's own file states (a body color, a color
    /// variant, a refractive index; `pleochroma_vault::local::material_override_hash_of`), kept in
    /// the library row. `0` for none, which adds nothing to the text. Not part of the persisted
    /// material state: a caller adds it with [`Self::with_design_override`].
    pub design_override: u64,

}

/// A crystal axis as a fingerprint names it: the Crystal Axis tilt and azimuth and, for a
/// biaxial stone, the Second Axis turn, all in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisKey {
    /// Tilt from the table normal in degrees, `0..=90`.
    pub tilt: f32,
    /// Azimuth around the table normal in degrees, `0..360`.
    pub azimuth: f32,
    /// Second Axis turn in degrees, `0..180`, when the material stores one.
    pub second: Option<f32>,
}

impl AxisKey {

    /// The key of the axis a design's own file sets (`diagram_preview_axes`).
    #[must_use]
    pub const fn from_preview(axis: PreviewAxis) -> Self {
        Self {
            tilt: axis.tilt_deg,
            azimuth: axis.azimuth_deg,
            second: axis.second_deg,
        }
    }
}

impl<'a> FingerprintMaterial<'a> {
    /// A refractive-index pick: `name` (`None` before one has been picked), no size, not
    /// from the design file.
    #[cfg(test)]
    #[must_use]
    pub const fn picked(name: Option<&'a str>) -> Self {
        Self {
            name,
            girdle_mm: 0.0,
            from_design_file: false,
            frosting: 0,
            axis: None,
            effects: EffectsKey::NONE,
            design_override: 0,
            optics: None,
        }
    }

    /// The material of a persisted `diagram_previews` row, as read by
    /// `Database::get_preview_material_state` or handed to a scan. Polished: add the design's
    /// frosting with [`Self::with_frosting`].
    #[must_use]
    pub fn from_state(state: &'a PreviewMaterialState) -> Self {
        Self {
            name: state.name.as_deref(),
            girdle_mm: state.girdle_mm.unwrap_or(0.0),
            from_design_file: state.source == PreviewMaterialSource::DesignFile,
            frosting: 0,
            axis: None,
            effects: EffectsKey::NONE,
            design_override: 0,
            optics: None,
        }
    }


    /// `self` for a design whose own file states material overrides that hash to `hash` (`0`
    /// for none), so an edited body color never matches a picture cached with the old one.
    #[must_use]
    pub const fn with_design_override(mut self, hash: u64) -> Self {
        self.design_override = hash;
        self
    }


    /// `self` for a design with render physics `effects` ([`EffectsKey`]), so a design with
    /// silk, play-of-color, a surface finish or abraded edges never matches a picture cached
    /// without them.
    #[must_use]
    pub const fn with_effects(mut self, effects: EffectsKey) -> Self {
        self.effects = effects;
        self
    }

    /// Sets the fingerprint's crystal axis from the design's own axis.
    #[must_use]
    pub const fn with_axis(mut self, axis: Option<AxisKey>) -> Self {
        self.axis = axis;
        self
    }


    /// `self` for a design whose stored frosting hashes to `frosting` ([`frosting_hash`];
    /// `0` for none), so a frosted design never matches an unfrosted cached picture.
    #[must_use]
    pub const fn with_frosting(mut self, frosting: u64) -> Self {
        self.frosting = frosting;
        self
    }

    /// Uses the optics stamp captured with the material the stone was drawn with.
    #[must_use]
    pub const fn with_optics(mut self, stamp: Option<&'a str>) -> Self {
        self.optics = stamp;
        self
    }

    /// The material part of a fingerprint: `material=<name>` (`none` before one is
    /// picked), then `;size=<girdle, two decimals>` only when a size is set and
    /// `;source=design` only when the design's file decided it, so a design with neither
    /// adds nothing.
    fn fingerprint_part(&self) -> String {
        let mut part = format!("material={}", self.name.unwrap_or("none"));
        if self.girdle_mm.is_finite() && self.girdle_mm > 0.0 {
            let _ = write!(part, ";size={:.2}", self.girdle_mm);
        }
        if self.from_design_file {
            part.push_str(";source=design");
        }
        if let Some(stamp) = self.optics {
            let _ = write!(part, ";optics={stamp}");
        }
        if self.frosting != 0 {
            let _ = write!(part, ";frosting={:016x}", self.frosting);
        }

        if self.design_override != 0 {
            let _ = write!(part, ";override={:016x}", self.design_override);
        }
        if let Some(axis) = self.axis {
            let _ = write!(part, ";caxis={:.2}/{:.2}", axis.tilt, axis.azimuth);
            if let Some(second) = axis.second {
                let _ = write!(part, "/{second:.2}");
            }
        }

        self.effects.append_to(&mut part);
        part
    }
}


/// A hash of a design's stored frosting (`Database::diagram_frosting`): the tiers and facet slots
/// it states.
///
/// `0` for no frosting; any frosting hashes to a non-zero value. The rows are hashed as given; the
/// vault stores them normalised (one row per tier, ascending), so the writer and the staleness
/// scan, which both read them from the vault, agree.
#[must_use]
pub fn frosting_hash(rows: &[StoredTierFrosting]) -> u64 {
    if rows.is_empty() {
        return 0;
    }
    let mut text = String::new();
    for row in rows {
        let _ = write!(text, "{}:{:?};", row.tier, row.facets);
    }
    fnv1a_64(text.bytes()).max(1)
}

/// The fingerprint stored beside a cached catalogue artefact: a stable string naming
/// everything that decides what the artefact looks like.
///
/// It is stored in `diagram_previews.params_fingerprint` and
/// `diagram_tilt_curves.params_fingerprint`, which `Database::entry_ids_missing_previews` and
/// `entry_ids_missing_tilt_curves` compare to tell a current artefact from one made by
/// another renderer or with other settings.
///
/// It names the tracer's [`pleochroma::BUILD_ID`] (the solid stand-in alone does not), the
/// `kind`'s own parameters (size, samples or taps, and the bounce cap of a traced picture), for a
/// Ray-Traced picture also the version of its engine (`WHITTED_VERSION`), for a picture the
/// lighting (the label of its preset and the light pose) and the material the design was rendered
/// in. A tilt fingerprint names no
/// lighting: the curves are rated under the tilt standard, so no light can change them. Both
/// batches use this one function, so they cannot drift in which parameters they track. It is
/// pure and stable across runs, which a stored comparison needs.
///
/// `material` is the design's persisted preview material ([`FingerprintMaterial`]): its name
/// and, only when the design's own file decided them, the stone size and the source. A design
/// the refractive index decided adds nothing. A design whose file names a material or a girdle
/// width gets `;size=<mm>` and/or `;source=design` after the name, so `size=` is always the
/// stone size, never the image size of a preview.
///
/// A preview fingerprint also names the scene settings besides the lighting preset and the
/// light pose (`PreviewScene`). Every traced fingerprint (path-traced, Ray-Traced and tilt)
/// names the optics of the material: for a built-in material a hash of its band data
/// ([`material_bands_hash`]), for a material of the library its optics stamp
/// ([`FingerprintMaterial::optics`]), which moves with every edit of its optical data. For a
/// frosted design it names a hash of the frosting ([`FingerprintMaterial::frosting`]). Changed
/// scene settings, changed built-in color data, an edited library material or changed frosting
/// therefore make stored previews and curves stale without a version bump. The tilt
/// fingerprint does not name the preview scene; the solid stand-in names no material.
#[must_use]
pub fn cache_fingerprint(kind: CacheKind, material: FingerprintMaterial<'_>) -> String {
    cache_fingerprint_with(PreviewOptics::current(), kind, material)
}

/// The key a design is marked with when this build cannot draw its geometry; another build
/// writes another text, so the design is offered to it again.
#[must_use]
pub fn unusable_geometry_text() -> String {
    format!("unusable-geometry;tracer={}", pleochroma::BUILD_ID)
}

/// Marks a design that could not be traced, recording the inputs to that decision.
#[must_use]
pub fn untraceable_text(name: Option<&str>, optics: Option<&str>, index: Option<f64>) -> String {
    let tracer = pleochroma::BUILD_ID;
    let name = name.unwrap_or("none");
    let optics = optics.unwrap_or("none");
    let index = index.map_or_else(|| "none".to_owned(), |value| value.to_string());
    format!("untraceable;tracer={tracer};material={name};optics={optics};index={index}")
}

/// [`cache_fingerprint`] for the `optics` a job rendered with: a batch stores its pictures under
/// the key of the very optics it drew them with (`PreviewJob::optics`), not under whatever the
/// Preview Backdrop is when the save happens.
#[must_use]
pub fn cache_fingerprint_with(
    optics: PreviewOptics,
    kind: CacheKind,
    material: FingerprintMaterial<'_>,
) -> String {
    let bands = if material.optics.is_none() {
        material.name.and_then(built_in_bands_hash)
    } else {
        None
    };
    fingerprint_with(kind, material, PreviewScene::of(optics), bands)
}


/// The preview scene settings a preview fingerprint names besides the lighting preset and the
/// light pose: `PREVIEW_EXPOSURE`, `PREVIEW_HEAD_SHADOW_DEG`, the thumbnail tray (its name and
/// model version) and `PREVIEW_SURFACE_GLARE`. A struct, not inline constants, so a test can
/// change one and see the fingerprint move.
#[derive(Debug, Clone, Copy, PartialEq)]
struct PreviewScene {
    /// Exposure the preview is rendered with.
    exposure: f32,
    /// Radius of the observer head shadow in degrees.
    head_shadow_deg: f32,
    /// Name of the backdrop choice (its albedo, not a radiance: the radiance follows the
    /// preview rig and pose, which the fingerprint names on their own).
    backdrop: &'static str,
    /// Version of the tray model (`TRAY_MODEL_VERSION`): a change of how the backdrop is lit
    /// makes stored previews stale.
    tray_model: u32,
    /// Surface glare the preview is rendered with.
    surface_glare: f32,
    /// How the camera frames the stone ([`PREVIEW_FRAMING`]).
    framing: &'static str,
}

/// How a catalogue preview frames its stone: `fit`, the camera distance fitted to each
/// design's size (`solid::preview_distance`). Named so that a differently framed picture never
/// matches.
const PREVIEW_FRAMING: &str = "fit";

impl PreviewScene {
    /// The scene every catalogue preview is rendered in (the tray is the user's
    /// Preview Backdrop).
    #[cfg(test)]
    fn current() -> Self {
        Self::of(PreviewOptics::current())
    }

    /// The scene of the given resolved `optics`.
    const fn of(optics: PreviewOptics) -> Self {
        Self {
            exposure: PREVIEW_EXPOSURE,
            head_shadow_deg: PREVIEW_HEAD_SHADOW_DEG,
            backdrop: super::backdrop_name(optics.backdrop()),
            tray_model: pleochroma::optics::raytracer::TRAY_MODEL_VERSION,
            surface_glare: PREVIEW_SURFACE_GLARE,
            framing: PREVIEW_FRAMING,
        }
    }
}

/// A hash of everything that decides the color a material absorbs: its band data (every
/// ray set, band shapes included), its unit and its color zones. The name, the
/// refractive index and the stone-size scale are NOT part of it (the size is in the
/// fingerprint already), so it moves exactly when the color data does.
///
/// Hashes the `Debug` text of the data: every `f32` prints its shortest round-trip form,
/// so the text is deterministic and covers every field, including ones added later.
/// The hash is the shared FNV-1a, stable across runs, platforms and releases of the standard
/// library, which a stored comparison needs.
#[must_use]
fn material_bands_hash(material: &GemMaterial) -> u64 {
    let text = format!(
        "{:?}|{:?}|{:?}",
        material.absorption, material.absorption_unit, material.zoning
    );
    fnv1a_64(text.bytes())
}

/// [`material_bands_hash`] of the built-in material called `name` (case-insensitive, an
/// exact name, not `GemMaterial::by_name`'s containment fallback), `None` for a name that
/// is not a built-in (a custom material).
///
/// Looked up by name because the staleness scans rebuild the fingerprint from the
/// persisted row, which holds only the name: the hash is of the built-in's data as this
/// build knows it, which is what moves when a release changes the table. A design file's
/// body-color override and an edited custom material are not seen here.
fn built_in_bands_hash(name: &str) -> Option<u64> {
    static TABLE: LazyLock<BTreeMap<String, u64>> = LazyLock::new(|| {
        GemMaterial::built_in()
            .iter()
            .map(|material| {
                (
                    material_name_key(&material.name),
                    material_bands_hash(material),
                )
            })
            .collect()
    });
    TABLE.get(&material_name_key(name)).copied()
}

/// [`cache_fingerprint`] with the scene settings and the built-in band hash given, so a
/// test can vary them.
fn fingerprint_with(
    kind: CacheKind,
    material: FingerprintMaterial<'_>,
    scene: PreviewScene,
    bands: Option<u64>,
) -> String {
    let tracer = pleochroma::BUILD_ID;
    let has_effects = material.effects != EffectsKey::NONE;
    let material = material.fingerprint_part();
    let light = format!("{PREVIEW_LIGHT_YAW}/{PREVIEW_LIGHT_PITCH}");
    match kind {
        CacheKind::Preview {
            size,
            spp,
            max_bounces,
        } => {
            let PreviewScene {
                exposure,
                head_shadow_deg,
                backdrop,
                tray_model,
                surface_glare,
                framing,
            } = scene;
            let bands = bands.map_or_else(String::new, |hash| format!("bands={hash:016x};"));
            format!(
                "preview;tracer={tracer};size={size};spp={spp};bounces={max_bounces};\
                 lighting={};light={light};exposure={exposure};shadow={head_shadow_deg};\
                 backdrop={backdrop};tray={tray_model};glare={surface_glare};framing={framing};{bands}{material}",
                PREVIEW_LIGHTING_PRESET.label()
            )
        }
        CacheKind::RayPreview {
            size,
            taps,
            fire,
            max_bounces,
        }
        | CacheKind::RayDraft {
            size,
            taps,
            fire,
            max_bounces,
        } => {
            let prefix = if matches!(kind, CacheKind::RayPreview { .. }) {
                "ray-preview"
            } else {
                "ray-draft"
            };
            let version = pleochroma::renderer::whitted::WHITTED_VERSION;
            let PreviewScene {
                exposure,
                head_shadow_deg,
                backdrop,
                tray_model,
                surface_glare,
                framing,
            } = scene;
            let bands = bands.map_or_else(String::new, |hash| format!("bands={hash:016x};"));
            // A Ray-Traced picture of a design with effects draws its ground facets; one cached
            // without them must not match.
            let ground = if has_effects { "ground-facets;" } else { "" };
            format!(
                "{prefix};v={version};tracer={tracer};size={size};taps={taps};fire={fire};bounces={max_bounces};lighting={};light={light};exposure={exposure};shadow={head_shadow_deg};backdrop={backdrop};tray={tray_model};glare={surface_glare};framing={framing};{ground}{bands}{material}",
                PREVIEW_LIGHTING_PRESET.label()
            )
        }
        CacheKind::SolidDraft { size } => {
            format!("solid-draft;size={size};framing={PREVIEW_FRAMING}")
        }
        CacheKind::TiltCurves => {
            let bands = bands.map_or_else(String::new, |hash| format!("bands={hash:016x};"));
            format!(
                "tilt;model={};tracer={tracer};{bands}{material}",
                pleochroma::color::metrics::FIGURE_MODEL_VERSION
            )
        }
    }
}

#[cfg(test)]
mod tests;
