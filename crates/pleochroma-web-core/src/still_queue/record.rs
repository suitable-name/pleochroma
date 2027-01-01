//! The stored records of the still queue: the small [`StillMeta`] of a job, rewritten on every
//! change, and its large [`StillScene`], written once and again only by an accepted edit.
//!
//! Both are JSON with their own version. A record with a newer version, or one that does not
//! parse, is [`Unread`]: the queue keeps it untouched and never runs it.

use pleochroma::{
    geometry::tool::ToolPrimitive,
    renderer::{engine::EngineSpec, optical_overlay::OpticalPresentation},
};
use pleochroma_editor::optical_view::legend::check_legend_fits;
use pleochroma_render_jobs::state::JobState;
use serde::{Deserialize, Serialize};

use crate::{
    display::{MAX_DENOISE_PIXELS, MAX_EXPORT_COLOR_SPACE_INDEX, MAX_EXPORT_EDGE},
    render::clamp_export_spp,
    scene::{EffectsSpec, GeometrySceneSpec, SceneSpec},
    storage_keys::sha256_hex,
};

/// The format version written into every record.
pub const STILL_RECORD_VERSION: u32 = 1;
/// The store of the [`StillMeta`] records, keyed by job id.
pub const STORE_STILL_JOBS: &str = "still_jobs";
/// The store of the [`StillScene`] records, keyed by job id.
pub const STORE_STILL_SCENES: &str = "still_scenes";
/// The store of the HDR maps' file bytes, keyed by their SHA-256.
pub const STORE_STILL_MAPS: &str = "still_maps";
/// The store of the one number [`NEXT_ID_KEY`] names.
pub const STORE_STILL_IDS: &str = "still_ids";
/// The key in [`STORE_STILL_IDS`] of the id the next job gets.
pub const NEXT_ID_KEY: &str = "next";

/// Whether a finished job's picture reached the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Delivery {
    /// There is nothing to hand over.
    #[default]
    None,
    /// The job is done and the hand-over to the browser is not confirmed.
    Pending,
    /// The browser took the file.
    Sent,
}

/// Why a stored record is not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    /// A newer version of the app wrote it.
    Newer,
    /// It is not a record; the sentence says what was wrong.
    Damaged(String),
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Newer => f.write_str("Saved by a newer version"),
            Self::Damaged(reason) => write!(f, "This job could not be read: {reason}"),
        }
    }
}

/// The version of a record, read before the rest of it.
#[derive(Deserialize)]
struct Versioned {
    version: u32,
}

/// Refuses a record whose version is newer than this build writes.
fn check_version(text: &str) -> Result<(), Unread> {
    let versioned: Versioned =
        serde_json::from_str(text).map_err(|error| Unread::Damaged(error.to_string()))?;
    if versioned.version > STILL_RECORD_VERSION {
        return Err(Unread::Newer);
    }
    Ok(())
}

/// The small record of one job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StillMeta {
    /// [`STILL_RECORD_VERSION`] at write time.
    pub version: u32,
    /// The job id; never used again.
    pub id: i64,
    /// Plus one on every write.
    pub revision: u32,
    /// The stored word of the [`JobState`].
    pub state: String,
    /// The place in the list; lower comes first.
    pub position: u32,
    /// The number of the current or last run. A result of another run is refused.
    pub attempt: u32,
    /// The one-line name, unique in the list.
    pub label: String,
    /// The detail line.
    pub summary: String,
    /// The download's file name, unique in the list.
    pub file_name: String,
    /// Picture width.
    pub width: u32,
    /// Picture height.
    pub height: u32,
    /// Samples per pixel.
    pub samples: u32,
    /// Whether the job is Ray-Traced.
    pub ray: bool,
    /// Plus one on every accepted edit of the scene record.
    pub scene_revision: u32,
    /// The SHA-256 of the HDR map the scene names.
    pub map_sha256: Option<String>,
    /// The failure sentence, or the note of a paused job.
    pub error_text: Option<String>,
    /// Whether a finished picture reached the person.
    pub delivery: Delivery,
    /// When the job was added, milliseconds since the Unix epoch.
    pub created_ms: i64,
}

impl StillMeta {
    /// The job's state.
    #[must_use]
    pub fn job_state(&self) -> JobState {
        // `decode` refuses a word this version does not know.
        JobState::parse(&self.state).unwrap_or(JobState::Failed)
    }

    /// The record's JSON text.
    ///
    /// # Errors
    ///
    /// The serializer's message.
    pub fn encode(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|error| format!("The job could not be saved: {error}"))
    }

    /// The record `text` holds.
    ///
    /// # Errors
    ///
    /// [`Unread`] for a newer version, text that does not parse, or an unknown state word.
    pub fn decode(text: &str) -> Result<Self, Unread> {
        check_version(text)?;
        let meta: Self =
            serde_json::from_str(text).map_err(|error| Unread::Damaged(error.to_string()))?;
        if JobState::parse(&meta.state).is_none() {
            return Err(Unread::Damaged(format!("unknown state '{}'", meta.state)));
        }
        Ok(meta)
    }
}

/// The HDR map a scene is lit by. The page's run-time number of a map is not stored: the map
/// with this SHA-256 gets the page's current number when the job runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StillMap {
    /// SHA-256 of the file's bytes, 64 lowercase hexadecimal digits.
    pub sha256: String,
    /// The file's name.
    pub name: String,
}

/// What lights a still's scene, for its companion text. Stored as the bool `has_hdr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum StillLight {
    /// The lighting preset.
    Preset,
    /// An HDR map, which replaces the preset.
    HdrMap,
}

impl From<bool> for StillLight {
    fn from(has_hdr: bool) -> Self {
        if has_hdr { Self::HdrMap } else { Self::Preset }
    }
}

impl From<StillLight> for bool {
    fn from(light: StillLight) -> Self {
        light == StillLight::HdrMap
    }
}

/// The surfaces of a still's stone, for its companion text. Stored as the bool `frosted`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "bool", into = "bool")]
pub enum StillSurfaces {
    /// Every facet and the girdle are polished.
    Polished,
    /// A facet or the girdle is frosted.
    Frosted,
}

impl From<bool> for StillSurfaces {
    fn from(frosted: bool) -> Self {
        if frosted {
            Self::Frosted
        } else {
            Self::Polished
        }
    }
}

impl From<StillSurfaces> for bool {
    fn from(surfaces: StillSurfaces) -> Self {
        surfaces == StillSurfaces::Frosted
    }
}

/// What the Optical Diagnostics pass of a still and its companion text read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StillOptical {
    /// `OpticalPresentation::layers`.
    pub layers: [bool; 4],
    /// `OpticalPresentation::opacity`.
    pub opacity: f32,
    /// `OpticalPresentation::map_mode`.
    pub map_mode: bool,
    /// `OpticalPresentation::high_contrast`.
    pub high_contrast: bool,
    /// `OpticalPresentation::scintillation`.
    pub scintillation: bool,
    /// The traced material's name.
    pub material_name: String,
    /// `LightingPreset::index`.
    pub lighting_preset: i32,
    /// The lighting preset or an HDR map.
    #[serde(rename = "has_hdr")]
    pub light: StillLight,
    /// Head-shadow radius in degrees.
    pub head_shadow_deg: f32,
    /// Camera distance.
    pub distance: f32,
    /// All polished, or partly frosted.
    #[serde(rename = "frosted")]
    pub surfaces: StillSurfaces,
    /// `[yaw, pitch]` in radians.
    pub pose: [f32; 2],
}

impl StillOptical {
    /// The presentation the pass draws.
    #[must_use]
    pub const fn presentation(&self) -> OpticalPresentation {
        OpticalPresentation {
            layers: self.layers,
            opacity: self.opacity,
            map_mode: self.map_mode,
            high_contrast: self.high_contrast,
            scintillation: self.scintillation,
        }
    }
}

/// The frozen inputs of one still picture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StillScene {
    /// [`STILL_RECORD_VERSION`] at write time.
    pub version: u32,
    /// The design's title, for the automatic label.
    pub design_title: String,
    /// The resolved scene at the picture's size. `hdr_id` is not stored.
    pub spec: SceneSpec,
    /// The cutting tools of a concave stone.
    pub tools: Vec<ToolPrimitive>,
    /// The engine.
    pub engine: EngineSpec,
    /// The design's render physics.
    pub effects: EffectsSpec,
    /// Target samples per pixel.
    pub samples: u32,
    /// The export dialog's color space index.
    pub color_space: i32,
    /// Denoise before tone mapping.
    pub denoise: bool,
    /// The Optical Diagnostics inputs, when chosen.
    pub optical: Option<StillOptical>,
    /// The HDR map, when one lights the scene.
    pub map: Option<StillMap>,
}

impl StillScene {
    /// The record's JSON text, without the run-time `hdr_id`.
    ///
    /// # Errors
    ///
    /// When the record would not read back bit for bit: a number in it is not finite.
    pub fn encode(&self) -> Result<String, String> {
        let failed = |error: String| format!("The scene could not be saved: {error}");
        let mut stored = self.clone();
        stored.spec.hdr_id = None;
        let text = serde_json::to_string(&stored).map_err(|error| failed(error.to_string()))?;
        let back =
            Self::decode(&text).map_err(|_| failed("a number in it is not finite.".to_string()))?;
        // postcard writes every float by its bits, so equal bytes are equal records.
        let bytes =
            |scene: &Self| postcard::to_allocvec(scene).map_err(|error| failed(error.to_string()));
        if bytes(&back)? != bytes(&stored)? {
            return Err(failed("a number in it is not finite.".to_string()));
        }
        Ok(text)
    }

    /// The record `text` holds.
    ///
    /// # Errors
    ///
    /// [`Unread`] for a newer version or text that does not parse.
    pub fn decode(text: &str) -> Result<Self, Unread> {
        check_version(text)?;
        let mut scene: Self =
            serde_json::from_str(text).map_err(|error| Unread::Damaged(error.to_string()))?;
        scene.spec.hdr_id = None;
        Ok(scene)
    }

    /// Whether the job can run: the scene itself, and the map it names being `map`, the bytes
    /// stored under its SHA-256.
    ///
    /// # Errors
    ///
    /// The first problem, as a sentence.
    pub fn validate(&self, map: Option<&[u8]>) -> Result<(), String> {
        self.validate_scene()?;
        match (&self.map, map) {
            (None, _) => Ok(()),
            (Some(_), None) => Err("The HDR map of this job is missing.".to_string()),
            (Some(named), Some(bytes)) if sha256_hex(bytes) == named.sha256 => Ok(()),
            (Some(named), Some(_)) => Err(format!(
                "The stored HDR map is not the '{}' this job was added with.",
                named.name
            )),
        }
    }

    /// Everything of [`Self::validate`] but the map's bytes: size, samples, color space,
    /// denoise, the diagnostics legend's room, planes, material, camera, tools and effects.
    ///
    /// # Errors
    ///
    /// The first problem, as a sentence.
    pub fn validate_scene(&self) -> Result<(), String> {
        let (width, height) = (self.spec.width, self.spec.height);
        let edges = 1..=MAX_EXPORT_EDGE;
        if !edges.contains(&width) || !edges.contains(&height) {
            return Err(format!(
                "The picture size {width} x {height} is outside 1 to {MAX_EXPORT_EDGE} pixels."
            ));
        }
        let allowed = self.engine.target_samples(clamp_export_spp(self.samples));
        if self.samples != allowed {
            return Err(format!(
                "{} samples per pixel is not a setting this picture can use.",
                self.samples
            ));
        }
        if !(0..=MAX_EXPORT_COLOR_SPACE_INDEX).contains(&self.color_space) {
            return Err("The color space of this job does not exist.".to_string());
        }
        if self.denoise && !self.engine.denoises() {
            return Err("A Ray-Traced picture is not denoised.".to_string());
        }
        if self.denoise && u64::from(width) * u64::from(height) > MAX_DENOISE_PIXELS {
            return Err(
                "Denoise is available up to 2048 x 2048 pixels: choose a smaller size.".to_string(),
            );
        }
        if let Some(optical) = &self.optical {
            check_legend_fits([width, height], optical.presentation())?;
        }
        let geometry = GeometrySceneSpec {
            scene: SceneSpec {
                hdr_id: None,
                ..self.spec.clone()
            },
            tools: self.tools.clone(),
        };
        geometry.build(None)?;
        self.effects.validate(self.spec.planes.len())
    }
}
