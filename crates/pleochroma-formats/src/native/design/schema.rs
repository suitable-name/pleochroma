//! The self-contained design file: one text file, extension `.psdd`.
//!
//! `.psdd` stands for Pleochroma Suite Design Document. The file carries a whole faceting
//! design with no paired `.asc` and no machine-local reference.
//!
//! # Format
//!
//! UTF-8 text, TOML syntax, LF line endings. The first two keys are always
//! `format = "pleochroma-design"` and `version = 1`, so a reader can judge a file from its
//! first two lines (see [`super::codec`]). A file of another kind, or one written by a newer
//! major version, is refused with its own typed error before any other key is looked at.
//! Unknown keys (top level, `[preform]`, `[meta]`, `[material]`, `[schedule]`, `[source]`,
//! `[history]`, every `[[tiers]]` and every `[[attachments]]` entry, and the leaf tables
//! `meet_pick`, `surface_facets`, the color variant's bands and the custom material's
//! ray bands) are kept in the matching `unknown` table and written back unchanged, so a
//! build never degrades a file a newer minor revision wrote. A custom material's dispersion
//! and color-recipe tables with a key this build does not know are kept whole under the
//! material's own `unknown`. The `[f64; 3]` and `[f64; 4]` rows (`absorption_bands_per_mm`,
//! `body_color_bands_override`, `planes`, the ray-band rows) are frozen shapes: a new column
//! needs a new key. Output is deterministic: the same document always serialises to the same bytes
//! (struct fields in declaration order, maps in key order, no clock or host data).
//!
//! # Tables
//!
//! - `format`, `version`: header, always first.
//! - `girdle_diameter_mm`: real-world girdle width, when anchored.
//! - `draft`: `true` when the design did not solve at save time (informational).
//! - `[meta]`: descriptive facts that cannot be recomputed ([`DesignMetadata`]).
//! - `[preform]`: rough shape and size ([`PreformTable`]). A plane-set rough makes the
//!   file `version = 4`.
//! - `[material]`: material name, SG/RI overrides, custom snapshot, body color
//!   ([`MaterialTable`]).
//! - `[schedule]`: gear, symmetry, mirror, banner, authored RI, headers and footnotes
//!   ([`ScheduleTable`]).
//! - `[source]`: printed Vol/W^3, L/W, C/W, P/W and H/W of a catalogue row
//!   ([`SourceTable`]).
//! - `[history]`: bounded trail of edit descriptions ([`HistoryTable`]).
//! - `[render_effects]`: stone render effects, only when one is on
//!   ([`RenderEffectsTable`]). Its subtables are written only when set.
//! - `[crystal_axis_plan]`: orientation rule of a planner hand-off, only when handed over
//!   ([`CrystalAxisPlanTable`]).
//! - `[[tiers]]`: every tier in full, in cutting order ([`TierTable`]).
//! - `[[concave_tiers]]`: concave (fantasy-cut) tiers with their tool lines, only when
//!   present ([`ConcaveTierTable`]). The file is then `version = 2` with
//!   `concave_frame = "v1"` (or `"v0"` for a design stored with the first frame).
//! - `[[attachments]]`: files that cannot be recomputed, as base64 with size and SHA-256
//!   ([`AttachmentTable`]).
//!
//! # Tiers
//!
//! Every `[[tiers]]` entry is self-describing: name, meet constraint, detached values,
//! angle, index-wheel positions, imported meet, original notes, free-text note, cheater
//! offset, authoring target, optional angle relation, optional frosting and surface
//! finish, and a stable `tier_id`. Frosting is `frosted = true` for the whole tier or
//! `frosted_facets = [..]` (index-wheel positions of single facets). Surface finish is
//! `surface = "Commercial"` with `surface_rq_nm`, `surface_lap_deg`, `surface_aniso`,
//! `surface_no_sweep`, `ground_alpha` and per-facet `surface_facets`. Both are written
//! only when set, and neither changes the file version.
//!
//! `meet_pick = [{ tier = 4, at = 12.0 }, ..]` names the three facets (by `tier_id` and
//! index-wheel position) of the corner the tier is cut to. A file in which any tier has a
//! `meet_pick` is `version = 5` ([`DESIGN_VERSION_MEET_PICKS`]).
//!
//! Nothing about a tier lives anywhere else in the file, so no value is matched to a tier
//! by its array position: reordering the entries moves each tier's note, offset and target
//! with it. `angle_deg` and `indices` are required; `tier_id` is expected and unique (a
//! missing id is assigned on load, a repeated one among the flat tiers is refused).
//!
//! Adding a variant to any internally tagged enum (`NativeMeetConstraint`,
//! `NativeTierTarget`, `NativePreformShape`) needs a new `DESIGN_VERSION_*` and a
//! `needed_version()` arm, so an older build refuses with `UnsupportedVersion` instead of a
//! parse error.
//!
//! `angle_relation` is canonical relation text such as `"@3 - 2"`: the tier's angle is
//! that expression over other tiers' angle magnitudes, named by `tier_id`. The text
//! is interpreted by `pleochroma-cut-core`; this crate stores it. `angle_deg` still
//! holds the resulting angle. A file in which any tier has an `angle_relation` is
//! `version = 3` ([`DESIGN_VERSION_RELATIONS`]); a file whose `[preform]` shape is a plane
//! set is `version = 4` ([`DESIGN_VERSION_PLANES`]); a file with a `meet_pick` is
//! `version = 5` ([`DESIGN_VERSION_MEET_PICKS`]); a file in which a tier's `target` is a
//! `girdle_thickness_ratio`, a `table_width_ratio` or a `center_point` is `version = 6`
//! ([`DESIGN_VERSION_TARGET_KINDS`]); every other file keeps its version.
//!
//! # Metadata and attachments: what is stored, what is recomputed
//!
//! The rule: everything an importer can RESTORE from the file's other content is NOT
//! stored; everything else about the design IS. Where restorability was doubtful the
//! field is stored. Text fields use the empty string for "not set" and are then not
//! written. Timestamps are ISO-8601 UTC text and the `id` a UUID string, both supplied
//! by the caller: the codec reads no clock and generates no randomness, so the same
//! input is always the same bytes.
//!
//! | Library field | In the file | How an importer restores it when not stored |
//! | --- | --- | --- |
//! | name / title | STORED `meta.title` | |
//! | stable design id | STORED `meta.id` | |
//! | designer | STORED `meta.designer` | |
//! | `designer_info` (display line) | STORED `meta.designer_info` | May differ from the join. |
//! | `source_citation` | STORED `meta.source_citation` | |
//! | `page_url` | STORED `meta.source_url` | |
//! | `design_id` (catalogue's own id text) | STORED `meta.source_design_id` | |
//! | shape label | STORED `meta.shape` | |
//! | `shape_category` | STORED `meta.shape_category` | |
//! | `competition_diagram` | STORED `meta.competition` | |
//! | `pdf_file` / `gem_file` names | STORED `meta.pdf_file`, `meta.gem_file` | |
//! | notes, tags | STORED `meta.notes`, `meta.tags` | |
//! | license, rights | STORED `meta.license`, `meta.copyright` | |
//! | created / modified time | STORED `meta.created_at`, `meta.modified_at` | |
//! | ignored mark | STORED `meta.ignored` | Library curation, not derivable. |
//! | Rough Planner exclusion | STORED `meta.planner_excluded` | |
//! | attached PDF, original `.gem`, original `.asc`, other files | STORED `[[attachments]]` | |
//! | diagram image | STORED `[[attachments]]`, role `diagram_image` | The page may be gone. |
//! | printed Vol/W^3, L/W, C/W, P/W, H/W | STORED `[source]` | |
//! | lw / hw / tw / uw / pw / cw, volume | DERIVED | solved tier geometry |
//! | `facets_count` (`"55+6"`) | DERIVED | counted from the solved tiers |
//! | `index_gear`, `symmetry_order`, mirror | DERIVED | `[schedule]` gear, symmetry and mirror |
//! | `refractive_index` | DERIVED | `[schedule]`/`[material]` |
//! | angle-settings table | DERIVED | rebuilt from the tiers and the gear |
//! | `diagram_entries.url`, row ids | DERIVED | machine-local; the importer assigns its own |
//! | solid hull, solid extents | DERIVED | recomputed from the solved geometry |
//! | previews, tilt curves, preview material | DERIVED | rendered again from the design |
//! | saved Rough Planner results | DERIVED | the planner is run again |
//!
//! `[[attachments]]` entries are `name` (unique, at most 255 bytes, no path
//! separators), `role` (`diagram_image`, `pdf`, `gem`, `asc` or `other`), `mime_type`,
//! optional `url`, `size`, lowercase hex `sha256` and `data` (standard base64 with
//! padding, one line). The summed size is limited to [`super::MAX_ATTACHMENT_BYTES`]; a size
//! or hash that does not match the bytes, a repeated name or an oversize payload makes
//! the whole file refused on read. The writer refuses the same, except that it compares the
//! length of `data` with the declared size instead of decoding every entry again (see
//! [`super::to_string`]). A name is a plain file name: no path separator, control character
//! or one of `: < > " | ? *`, not `.`, `..` or a name ending in a dot or space, not a Windows
//! device name, and unique without regard to case.
//!
//! # What is deliberately absent
//!
//! No hash of an `.asc`, no `.asc` file name and no catalogue entry id: all three
//! are machine-local and the file does not depend on any of them.
//!
//! # Example
//!
//! ```text
//! format = "pleochroma-design"
//! version = 1
//! girdle_diameter_mm = 6.5
//!
//! [meta]
//! id = "0b5f0a8e-5a43-4d52-9c1f-7c8f3a1e2d90"
//! title = "Round brilliant"
//! designer = "Capps, Jerry"
//! source_citation = "Lapidary Journal, May 1994, p95"
//! notes = "Cut in quartz first"
//! created_at = "2026-10-02T09:30:00Z"
//! tags = ["round", "classic"]
//! planner_excluded = true
//!
//! [preform]
//! shape = { kind = "block" }
//! half_width = 1.0
//! length_over_width = 1.0
//! depth = 2.0
//! y_offset = 0.0
//!
//! [material]
//! name = "Diamond"
//! refractive_index_override = 1.62
//!
//! [schedule]
//! gemcad_version = "GemCad 5.0"
//! gear_teeth = 96
//! gear_reference_angle = 0.0
//! symmetry_order = 4
//! mirror = true
//! refractive_index = 1.62
//! headers = ["Round brilliant"]
//! footnotes = []
//!
//! [source]
//! vol_w3 = 0.61
//! lw = 1.0
//!
//! [history]
//! entries = ["Set angle of Girdle"]
//!
//! [[tiers]]
//! name = "Girdle"
//! constraint = { kind = "scale_reference", mast = 1.0 }
//! angle_deg = 90.0
//! indices = [0.0, 24.0, 48.0, 72.0]
//! original_notes = "Set girdle thickness"
//! tier_id = 0
//!
//! [[tiers]]
//! name = "Table"
//! constraint = { kind = "meet_existing" }
//! angle_deg = 0.0
//! indices = []
//! note = "polish last"
//! tier_id = 1
//! target = { kind = "table_width_mm", mm = 4.1 }
//!
//! [[attachments]]
//! name = "round.pdf"
//! role = "pdf"
//! mime_type = "application/pdf"
//! size = 4
//! sha256 = "315d429b7714cedb6ad04ac31240145257692630457f3c88253c5beceac76027"
//! data = "JVBERg=="
//! ```

use super::{
    DesignMetadata,
    attachment::AttachmentTable,
    effects_tables::{InclusionEffectsTable, StructureEffectsTable},
};
use crate::native::{
    ConcaveTierTable, HistoryTable, MaterialTable, NativePreformShape, NativeTierTarget,
    PreformTable, SourceTable, TierTable,
};

/// The value of the `format` header key.
pub const DESIGN_FORMAT: &str = "pleochroma-design";

/// Legacy `format` value. Read like [`DESIGN_FORMAT`], never written: a parsed file
/// carries [`DESIGN_FORMAT`].
pub const LEGACY_DESIGN_FORMAT: &str = "indicatrix-design";

/// `true` iff `format` names a design file: [`DESIGN_FORMAT`] or [`LEGACY_DESIGN_FORMAT`].
#[must_use]
pub fn is_design_format(format: &str) -> bool {
    format == DESIGN_FORMAT || format == LEGACY_DESIGN_FORMAT
}

/// This module's own major schema version, the value of the `version` header key.
///
/// A file with a larger `version` is refused outright; a smaller addition (a new
/// optional key) does not bump it, because unknown keys are preserved.
pub const DESIGN_VERSION: u32 = 1;

/// The schema version of a file that carries concave tiers.
///
/// Written only when [`DesignFile::concave_tiers`] is non-empty, so a planar file stays
/// version 1. An older build refuses a version 2 file with `UnsupportedVersion` rather
/// than showing the stone without its concave cuts.
pub const DESIGN_VERSION_CONCAVE: u32 = 2;

/// The schema version of a file in which at least one tier carries an
/// `angle_relation` (its angle is driven by an expression over other tiers' angles).
///
/// Written only when a relation exists, like [`DESIGN_VERSION_CONCAVE`]. An older build
/// refuses a version 3 file with `UnsupportedVersion` rather than dropping the relations on
/// save. A version 3 file may also hold concave tiers.
pub const DESIGN_VERSION_RELATIONS: u32 = 3;

/// The schema version of a file whose `[preform]` is a plane set
/// (`shape = { kind = "planes", planes = [...], source = "..." }`), the piece of rough
/// the Rough Planner hands the editor.
///
/// Written only when the preform is a plane set. An older build refuses a version 4 file
/// with `UnsupportedVersion` rather than failing on an unknown shape kind. A version 4
/// file may also hold concave tiers and relations.
pub const DESIGN_VERSION_PLANES: u32 = 4;

/// The schema version of a file in which at least one tier has a non-empty `meet_pick`
/// (the corner the tier is cut to).
///
/// Written only when a pick exists. A pick changes the geometry, so an older build refuses
/// a version 5 file with `UnsupportedVersion` rather than solving the tier by the
/// shallowest rule and showing a different stone. A version 5 file may also hold concave
/// tiers, relations and a plane-set preform.
pub const DESIGN_VERSION_MEET_PICKS: u32 = 5;

/// The schema version of a file in which at least one tier carries a `target` of kind
/// `girdle_thickness_ratio`, `table_width_ratio` or `center_point`.
///
/// Written only when such a target exists. An older build refuses a version 6 file with
/// `UnsupportedVersion` rather than failing on an unknown target kind or dropping the target
/// and showing a different stone. A version 6 file may also hold concave tiers, relations, a
/// plane-set preform and meet picks.
pub const DESIGN_VERSION_TARGET_KINDS: u32 = 6;

/// The first concave-tier frame convention; this build reads it and writes it back for a
/// design that was stored with it.
///
/// It fixes where X, Y, Z are measured from and what θ is relative to. Stored next to the
/// tiers because the numbers mean nothing without it; a reader that meets a string other
/// than [`CONCAVE_FRAME_V0`] and [`CONCAVE_FRAME_V1`] refuses the file.
/// `pleochroma-cut-core`'s `concave_frame` module owns the convention itself and asserts
/// it equals this string.
pub const CONCAVE_FRAME_V0: &str = "v0";

/// The concave-tier frame convention a new design gets.
///
/// The contact point's tie-break is taken in the placement's own frame, so a symmetric
/// concave tier gets symmetric tools. `pleochroma-cut-core`'s `concave_frame` module owns the convention itself and asserts
/// it equals this string.
pub const CONCAVE_FRAME_V1: &str = "v1";

/// Upper bound on the number of tiers a file may hold (flat and concave together).
pub const MAX_DESIGN_TIERS: usize = 10_000;

fn default_format() -> String {
    DESIGN_FORMAT.to_string()
}

const fn default_version() -> u32 {
    DESIGN_VERSION
}

/// The `[schedule]` table: the index-wheel and header fields a `.asc` schedule
/// carries besides its tiers.
///
/// Without these a tier's `indices` cannot be interpreted (the gear tooth count
/// decides what an index position means), which is why the file stores them itself
/// instead of relying on a paired `.asc`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ScheduleTable {
    /// The `GemCAD` version banner of the originating schedule (empty when none).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gemcad_version: String,
    /// Tooth count of the index gear; negative for a gear counted the other way.
    pub gear_teeth: i32,
    /// Offset of the index wheel, in teeth: see
    /// [`crate::asc::AscSchedule::gear_index_offset`]. The file key keeps its original
    /// spelling, `gear_reference_angle`.
    #[serde(rename = "gear_reference_angle")]
    pub gear_index_offset: f64,
    /// Rotational symmetry order.
    pub symmetry_order: u32,
    /// Whether the schedule carries mirror symmetry.
    pub mirror: bool,
    /// The AUTHORED (legacy schedule) refractive index, as last set or imported;
    /// distinct from the effective index the material resolves to.
    pub refractive_index: f64,
    /// Free-text header lines of the schedule.
    #[serde(default)]
    pub headers: Vec<String>,
    /// Free-text footnote lines of the schedule.
    #[serde(default)]
    pub footnotes: Vec<String>,
    /// Keys a newer build wrote that this build does not claim; written back as read.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

/// The optional `[render_effects]` table: the per-design stone effects of the render
/// (inclusion haze, crystal-axis orientation, frosted girdle, edge rounding).
///
/// Written only when at least one effect is on (`DesignFile::render_effects` is `None`
/// otherwise). A file without the table reads as "all effects off". Every key has a serde
/// default, so a table from an older or newer revision still loads.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RenderEffectsTable {
    /// Inclusion / subsurface scattering `sigma_s` per model unit; `0.0` is off.
    #[serde(default)]
    pub inclusion_sigma_s: f64,
    /// Whether the crystal-axis orientation override is on.
    #[serde(default)]
    pub c_axis_override_enabled: bool,
    /// Tilt of the override axis from the table normal, degrees (`0..=90`).
    #[serde(default)]
    pub c_axis_tilt_deg: f64,
    /// Azimuth of the override axis around the table normal, degrees (`0..=360`).
    #[serde(default)]
    pub c_axis_azimuth_deg: f64,
    /// Turn of the Second Axis about the crystal axis, degrees (`0..=180`); written only
    /// when set, so a file without it reads as "not set".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c_axis_second_azimuth_deg: Option<f64>,
    /// Bruted (frosted) girdle finish.
    #[serde(default)]
    pub girdle_frosted: bool,
    /// Facet-edge rounding radius in model units (`0.0..=0.03`); `0.0` is off.
    #[serde(default)]
    pub edge_rounding_radius: f64,
    /// Width of the abraded band along every facet edge, in model units; `0.0` is off and not
    /// written.
    #[serde(default, skip_serializing_if = "crate::native::schema::is_default")]
    pub edge_abrasion_width: f64,
    /// GGX roughness of the abraded band; not written while `0.0`.
    #[serde(default, skip_serializing_if = "crate::native::schema::is_default")]
    pub edge_abrasion_alpha: f64,
    /// The polish roughness (nm Rq) the facet next to the band is dulled to at the band's rim;
    /// `0.0` is off and not written.
    #[serde(default, skip_serializing_if = "crate::native::schema::is_default")]
    pub edge_abrasion_halo_rq_nm: f64,
    /// The inclusion choice (`[render_effects.inclusions]`); absent (and not written) when off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inclusions: Option<InclusionEffectsTable>,
    /// The play-of-color choice (`[render_effects.structure]`); absent (and not written) when
    /// off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure: Option<StructureEffectsTable>,
    /// Keys a newer build wrote that this build does not claim; written back as read.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

impl RenderEffectsTable {
    /// Whether every effect is off (the table is then not written at all).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.inclusion_sigma_s == 0.0
            && !self.c_axis_override_enabled
            && self.c_axis_tilt_deg == 0.0
            && self.c_axis_azimuth_deg == 0.0
            && self.c_axis_second_azimuth_deg.is_none()
            && !self.girdle_frosted
            && self.edge_rounding_radius == 0.0
            && self.edge_abrasion_width == 0.0
            && self.edge_abrasion_alpha == 0.0
            && self.edge_abrasion_halo_rq_nm == 0.0
            && self.inclusions.is_none()
            && self.structure.is_none()
            && self.unknown.is_empty()
    }
}

/// The optional `[crystal_axis_plan]` table: the orientation rule a stone was planned under
/// (written by the Rough Planner hand-off) and the reason for an override, for the cutting
/// sheet.
///
/// Written only when the hand-off had something to record. The words (`rule`, `strength`,
/// `source`, `preset`) are stable lower-case keys that `pleochroma-cut-core` reads and
/// writes; this crate stores them. Every key has a serde default.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CrystalAxisPlanTable {
    /// `none`, `table_across`, `in_table_plane`, `custom_angle` or `face_up`.
    #[serde(default)]
    pub rule: String,
    /// The tilt of a `custom_angle` rule, degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt_deg: Option<f64>,
    /// The azimuth of a `custom_angle` rule, degrees, when it names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub azimuth_deg: Option<f64>,
    /// The color-named preset of a `face_up` rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// The angle within which the stone counts as following the rule, degrees.
    #[serde(default)]
    pub tolerance_deg: f64,
    /// `preferred` or `required`.
    #[serde(default)]
    pub strength: String,
    /// Percent of the score per degree beyond the tolerance of a `preferred` rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_per_deg: Option<f64>,
    /// Where the rule came from: `plan`, `design` or `material_default`.
    #[serde(default)]
    pub source: String,
    /// Why the cutter overrode the rule; empty (and not written) when no reason was given.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Keys a newer build wrote that this build does not claim; written back as read.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

/// The whole self-contained design document -- see the module documentation.
///
/// The struct is `#[non_exhaustive]` and [`Self::version`] is not a public field:
/// code outside this crate builds a document with [`DesignFile::new`] (which derives the
/// version from the content) and can neither write a literal that sets a stale version nor
/// assign one. [`DesignFile::version`] reads it; [`DesignFile::raise_version_to_needed`]
/// brings it up after the content changed.
///
/// ```
/// fn read(file: &pleochroma_formats::native::design::DesignFile) -> u32 {
///     file.version()
/// }
/// ```
///
/// ```compile_fail
/// fn stale(file: &mut pleochroma_formats::native::design::DesignFile) {
///     file.version = 0;
/// }
/// ```
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct DesignFile {
    /// The format name; always [`DESIGN_FORMAT`] for a file this build writes.
    #[serde(default = "default_format")]
    pub format: String,
    /// The major schema version: [`DESIGN_VERSION`], [`DESIGN_VERSION_CONCAVE`] for a
    /// file with concave tiers (see [`DesignFile::with_concave_tiers`]),
    /// [`DESIGN_VERSION_RELATIONS`] for a file in which a tier has an `angle_relation`,
    /// [`DESIGN_VERSION_PLANES`] for a file whose preform is a plane set, or
    /// [`DESIGN_VERSION_MEET_PICKS`] for a file in which a tier has a `meet_pick`, or
    /// [`DESIGN_VERSION_TARGET_KINDS`] for a file in which a tier's target is a share of the
    /// width or a center point (see [`DesignFile::needed_version`]). The writer refuses a value below
    /// [`DesignFile::needed_version`], so a field changed after construction needs this
    /// updated too ([`DesignFile::raise_version_to_needed`]). Read it with
    /// [`DesignFile::version`].
    #[serde(default = "default_version")]
    pub(crate) version: u32,
    /// Real-world girdle width in millimetres, when the design is anchored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub girdle_diameter_mm: Option<f64>,
    /// `true` when the design did not solve when the file was saved. Informational:
    /// every tier carries its full geometry either way.
    #[serde(default, skip_serializing_if = "crate::native::schema::is_default")]
    pub draft: bool,
    /// The frame convention the concave tiers are expressed in: [`CONCAVE_FRAME_V0`] or
    /// [`CONCAVE_FRAME_V1`] when [`Self::concave_tiers`] is non-empty, empty otherwise. Declared
    /// ahead of every table: a TOML scalar written after a table header would
    /// belong to that table. The reader tolerates a frame without concave tiers; the writer
    /// refuses one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub concave_frame: String,
    /// Descriptive metadata; nothing is written when it is empty.
    #[serde(default, skip_serializing_if = "DesignMetadata::is_empty")]
    pub meta: DesignMetadata,
    /// Rough shape and size.
    pub preform: PreformTable,
    /// Material selection.
    pub material: MaterialTable,
    /// Gear, symmetry, mirror, banner, authored RI, headers and footnotes.
    pub schedule: ScheduleTable,
    /// Printed proportions of the catalogue row the design came from, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<SourceTable>,
    /// Bounded trail of edit descriptions, oldest first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<HistoryTable>,
    /// Per-design stone render effects; absent (and not written) when all are off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub render_effects: Option<RenderEffectsTable>,
    /// The orientation rule the stone was planned under; absent (and not written) for a
    /// design that was not handed over by the Rough Planner.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crystal_axis_plan: Option<CrystalAxisPlanTable>,
    /// Every tier in full, in cutting order.
    #[serde(default)]
    pub tiers: Vec<TierTable>,
    /// Concave (fantasy-cut) tiers in cutting order within their groups; empty (and
    /// not written) for a planar design. Non-empty makes the file version 2.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub concave_tiers: Vec<ConcaveTierTable>,
    /// Files kept byte for byte (see the module documentation), in the order given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentTable>,
    /// Top-level keys a newer build wrote that this build does not claim.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

impl DesignFile {
    /// Builds a fresh document: header at the current version, not a draft, no source,
    /// no history, no unknown keys.
    #[must_use]
    pub fn new(
        preform: PreformTable,
        material: MaterialTable,
        schedule: ScheduleTable,
        girdle_diameter_mm: Option<f64>,
        tiers: Vec<TierTable>,
    ) -> Self {
        let mut file = Self {
            format: DESIGN_FORMAT.to_string(),
            version: DESIGN_VERSION,
            girdle_diameter_mm,
            draft: false,
            meta: DesignMetadata::default(),
            preform,
            material,
            schedule,
            source: None,
            history: None,
            render_effects: None,
            crystal_axis_plan: None,
            tiers,
            concave_tiers: Vec::new(),
            concave_frame: String::new(),
            attachments: Vec::new(),
            unknown: toml::Table::new(),
        };
        file.version = file.needed_version();
        file
    }

    /// The lowest version that can hold this document: [`DESIGN_VERSION_TARGET_KINDS`] when
    /// any tier's target is a share of the width or a center point, else
    /// [`DESIGN_VERSION_MEET_PICKS`] when any tier has a `meet_pick`, else
    /// [`DESIGN_VERSION_PLANES`] when
    /// the preform is a plane set, else [`DESIGN_VERSION_RELATIONS`] when any tier has
    /// an `angle_relation`, else [`DESIGN_VERSION_CONCAVE`] when there are concave
    /// tiers, else [`DESIGN_VERSION`]. A planar document without relations and with a
    /// block or cylinder preform is therefore always version 1.
    #[must_use]
    pub fn needed_version(&self) -> u32 {
        if self.tiers.iter().any(|tier| {
            matches!(
                tier.target,
                Some(
                    NativeTierTarget::GirdleThicknessRatio { .. }
                        | NativeTierTarget::TableWidthRatio { .. }
                        | NativeTierTarget::CenterPoint
                )
            )
        }) {
            DESIGN_VERSION_TARGET_KINDS
        } else if self.tiers.iter().any(|tier| !tier.meet_pick.is_empty()) {
            DESIGN_VERSION_MEET_PICKS
        } else if matches!(self.preform.shape, NativePreformShape::Planes { .. }) {
            DESIGN_VERSION_PLANES
        } else if self.tiers.iter().any(|tier| tier.angle_relation.is_some()) {
            DESIGN_VERSION_RELATIONS
        } else if self.concave_tiers.is_empty() {
            DESIGN_VERSION
        } else {
            DESIGN_VERSION_CONCAVE
        }
    }

    /// The major schema version of this document (see the field documentation above).
    #[must_use]
    pub const fn version(&self) -> u32 {
        self.version
    }

    /// Raises the version to [`Self::needed_version`] when the content outgrew it; a
    /// version that is already higher (read from a file) is kept. Call it after changing
    /// tiers, the preform or concave tiers through their public fields.
    pub fn raise_version_to_needed(&mut self) {
        self.version = self.version.max(self.needed_version());
    }

    /// Sets [`Self::meta`].
    #[must_use]
    pub fn with_meta(mut self, meta: DesignMetadata) -> Self {
        self.meta = meta;
        self
    }

    /// Sets [`Self::attachments`] from `blobs`, encoded in order (limits are checked
    /// when the file is written, see [`super::to_string`]).
    #[must_use]
    pub fn with_attachments(mut self, blobs: &[super::AttachmentBlob]) -> Self {
        self.attachments = super::attachment_tables(blobs);
        self
    }

    /// Attaches [`Self::source`]; `None` when the table has nothing to write.
    #[must_use]
    pub fn with_source(mut self, source: SourceTable) -> Self {
        self.source = (!source.is_empty()).then_some(source);
        self
    }

    /// Attaches [`Self::history`]; `None` when the table has nothing to write.
    #[must_use]
    pub fn with_history(mut self, history: HistoryTable) -> Self {
        self.history = (!history.is_empty()).then_some(history);
        self
    }

    /// Attaches [`Self::render_effects`]; `None` when every effect is off.
    #[must_use]
    pub fn with_render_effects(mut self, effects: RenderEffectsTable) -> Self {
        self.render_effects = (!effects.is_empty()).then_some(effects);
        self
    }

    /// Sets [`Self::crystal_axis_plan`] (`None` writes no table).
    #[must_use]
    pub fn with_crystal_axis_plan(mut self, plan: Option<CrystalAxisPlanTable>) -> Self {
        self.crystal_axis_plan = plan;
        self
    }

    /// Sets [`Self::concave_tiers`] and keeps the two fields that depend on them
    /// consistent: a non-empty list makes the file [`DESIGN_VERSION_CONCAVE`] with
    /// [`CONCAVE_FRAME_V1`]; an empty one restores the planar header (version
    /// [`DESIGN_VERSION`], no frame), so a planar design can never be written as
    /// version 2. A document whose tiers carry relations stays
    /// [`DESIGN_VERSION_RELATIONS`] either way (see [`Self::needed_version`]).
    /// A design stored with another frame goes through [`Self::with_concave_tiers_in`].
    #[must_use]
    pub fn with_concave_tiers(self, concave_tiers: Vec<ConcaveTierTable>) -> Self {
        self.with_concave_tiers_in(CONCAVE_FRAME_V1, concave_tiers)
    }

    /// [`Self::with_concave_tiers`] with the frame string of the design the tiers belong
    /// to ([`CONCAVE_FRAME_V0`] or [`CONCAVE_FRAME_V1`]). The frame is written only next
    /// to a non-empty list; the writer refuses any other string.
    #[must_use]
    pub fn with_concave_tiers_in(
        mut self,
        frame: &str,
        concave_tiers: Vec<ConcaveTierTable>,
    ) -> Self {
        self.concave_frame = if concave_tiers.is_empty() {
            String::new()
        } else {
            frame.to_string()
        };
        self.concave_tiers = concave_tiers;
        self.version = self.needed_version();
        self
    }

    /// Sets [`Self::draft`].
    #[must_use]
    pub const fn with_draft(mut self, draft: bool) -> Self {
        self.draft = draft;
        self
    }
}
