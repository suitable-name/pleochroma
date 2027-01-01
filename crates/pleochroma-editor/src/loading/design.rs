//! Builds a [`Design`] from a bare `.asc` file's own text, with the default preform
//! that bounds it.
//!
//! The desktop's catalogue-record path (a vault record, possibly with a design file
//! attached) stays in the desktop, which calls into this.

use glam::DVec3;
use pleochroma::geometry::{
    cuts::StandardGemCuts, plane::GpuFacetPlane, stone_metrics::measure_solid_with_vertices,
};
use pleochroma_cut_core::{
    Design, PreformSpec,
    native::{AttachmentBlob, DesignMetadata},
};
use pleochroma_formats::asc::{AscParseError, AscSchedule, parse_asc};

/// Sizes the rough around the original facets, with 25% clearance on each side
/// of the origin. A closed stone determines its own proportions.
///
/// For open or unusable geometry, including all-zero placeholders, the largest
/// finite mast sets the scale. Only then is a catalogue `lw_ratio` in `1..=5`
/// used, defaulting to a round section. A missing or invalid gear uses the
/// same 96 sides as a fresh editor session.
#[must_use]
pub fn default_preform_for_schedule(schedule: &AscSchedule, lw_ratio: Option<&str>) -> PreformSpec {
    let mast = schedule
        .tiers
        .iter()
        .map(|tier| tier.mast.abs())
        .filter(|value| value.is_finite())
        .fold(0.0, f64::max);
    let ratio = lw_ratio
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| (1.0..=5.0).contains(v))
        .unwrap_or(1.0);
    // Hand-built schedules can exceed the reader's limits. Leave enough
    // headroom even for the product of half-width and the catalogue ratio.
    let width_limit = (f64::MAX / ratio).next_down();
    let half_width = (2.0 * mast.min(0.5 * width_limit)).max(3.0);
    let depth = (4.0 * mast.min(f64::MAX / 4.0)).max(3.0);
    if !(1..=AscParseError::MAX_GEAR_TEETH).contains(&schedule.gear_teeth.unsigned_abs()) {
        return PreformSpec::cylinder(96, half_width, ratio, depth);
    }
    if mast > 0.0
        && let Some(measured) = measured_preform(schedule)
    {
        return measured;
    }
    PreformSpec::cylinder_for_schedule(schedule, half_width, ratio, depth)
}

fn measured_preform(schedule: &AscSchedule) -> Option<PreformSpec> {
    // The ASC converter emits the same planes as the editor, without adding
    // any rough. Reject inputs it cannot represent before building the solid.
    // Allow room for adding the index offset and converting turns to radians
    // in the converter's f32 arithmetic, even on manually built schedules.
    let index_limit = f64::from(f32::MAX) / (4.0 * std::f64::consts::TAU);
    let valid_index = |value: f64| value.abs() <= index_limit;
    let valid_plane_value = |value: f64| value.abs() <= f64::from(f32::MAX);
    if !valid_index(schedule.gear_index_offset)
        || schedule.tiers.iter().any(|tier| {
            !valid_plane_value(tier.angle_deg)
                || !valid_plane_value(tier.mast)
                || !tier.indices.iter().copied().all(valid_index)
        })
    {
        return None;
    }
    let planes: Vec<_> = StandardGemCuts::from_asc_schedule(schedule)
        .into_iter()
        .map(GpuFacetPlane::to_halfspace_f64)
        .collect();
    if planes.iter().any(|(n, m)| !n.is_finite() || !m.is_finite()) {
        return None;
    }
    let (metrics, vertices) = measure_solid_with_vertices(&planes)?;
    if !metrics.volume.is_finite() || metrics.volume <= 0.0 {
        return None;
    }
    enclosing_cylinder(schedule, &vertices)
}

fn enclosing_cylinder(schedule: &AscSchedule, vertices: &[DVec3]) -> Option<PreformSpec> {
    const MARGIN: f64 = 1.25;

    let mut low = *vertices.first()?;
    let mut high = low;
    for &point in vertices {
        if !point.is_finite() {
            return None;
        }
        low = low.min(point);
        high = high.max(point);
    }
    let span = high - low;
    if !span.is_finite() || span.min_element() <= 0.0 {
        return None;
    }

    // Width runs along X, length along Z. The cylinder stays centered at
    // the origin even when the stone's bounding box is off center.
    let ratio = span.z / span.x;
    let radius = vertices
        .iter()
        .map(|v| v.x.hypot(v.z / ratio))
        .fold(0.0, f64::max);
    let depth = 2.0 * MARGIN * high.y.abs().max(low.y.abs());
    let mut rough = PreformSpec::cylinder_for_schedule(schedule, MARGIN * radius, ratio, depth);
    if !rough.sizes_usable() || !(rough.half_width * ratio).is_finite() {
        return None;
    }

    // A polygon's walls can sit inside the ideal ellipse. At fixed aspect
    // ratio each side offset scales linearly with half-width. Use the actual
    // walls to preserve the same clearance even on a coarse gear.
    let mut scale = 1.0_f64;
    for (normal, offset) in rough.planes() {
        if normal.y == 0.0 {
            let support = vertices.iter().map(|&v| normal.dot(v)).fold(0.0, f64::max);
            scale = scale.max(MARGIN * support / offset);
        }
    }
    rough.half_width *= scale;
    if !rough.sizes_usable() || !(rough.half_width * ratio).is_finite() {
        return None;
    }
    let enclosed = rough.planes().iter().all(|&(normal, offset)| {
        offset.is_finite() && vertices.iter().all(|&v| normal.dot(v) < offset)
    });
    enclosed.then_some(rough)
}

/// A resolved design plus where its schedule came from.
pub struct LoadedDesign {
    /// The design.
    pub design: Design,
    /// The reader's displayable notes in source order, empty for a clean import.
    pub warnings: Vec<String>,
    /// `true` iff no real `.asc` was found and `design`'s schedule came from an
    /// angle-table placeholder reconstruction (every mast `0.0`).
    pub used_placeholder: bool,
    /// The real `.asc`'s own bare file name, `None` on the placeholder path.
    pub asc_filename: Option<String>,
    /// The real `.asc`'s exact original text, `None` on the placeholder path; fed to
    /// `pleochroma_cut_core::catalogue_asc` so a save can leave the `.asc`
    /// half byte-for-byte untouched.
    pub original_asc_text: Option<String>,
    /// The `[meta]` table of a design file the design came from; all fields
    /// unset when the source carried none (a bare `.asc` never does).
    pub metadata: DesignMetadata,
    /// The attachments of a design file the design came from, bytes decoded and
    /// verified, in file order; empty for a bare `.asc`.
    pub attachments: Vec<AttachmentBlob>,
}

/// Builds a [`LoadedDesign`] from a real `.asc` file's own text, always along the
/// "real schedule" outcome (`used_placeholder: false`).
///
/// # Errors
///
/// The parse failure's own message when `text` does not parse as `.asc` cutting
/// instructions at all.
pub fn design_from_asc_text(
    file_name: &str,
    text: &str,
    lw_ratio: Option<&str>,
) -> Result<LoadedDesign, String> {
    let schedule = parse_asc(text).map_err(|e| e.to_string())?;
    let preform = default_preform_for_schedule(&schedule, lw_ratio);
    Ok(LoadedDesign {
        design: Design::from_asc_schedule(preform, &schedule),
        warnings: schedule.warnings,
        used_placeholder: false,
        asc_filename: Some(file_name.to_string()),
        original_asc_text: Some(text.to_string()),
        metadata: DesignMetadata::default(),
        attachments: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::EditorSession;
    use pleochroma::geometry::stone_metrics::{SolidStatus, build_solid_mesh};
    use pleochroma_cut_core::History;
    use pleochroma_formats::asc::to_asc_string;
    use pleochroma_vault::test_designs::{self, TestDesign};

    const WARNED: &str = "GemCad 5.0\ng 96 0.0\ng 96 0.0\ny 4 y\nI 1.54\na -41.0 -0.65 92 n 1 84\n";

    #[test]
    fn the_readers_warnings_reach_the_loaded_design() {
        let parsed = parse_asc(WARNED).unwrap();
        let loaded = design_from_asc_text("original.asc", WARNED, None).unwrap();
        assert_eq!(loaded.warnings, parsed.warnings);
        // Keep the line numbers and isolate each diagnostic in turn, so we
        // pin the full display text and its order even if the wording changes.
        let gear = parse_asc(&WARNED.replace("-0.65", "0.65")).unwrap();
        let mast = parse_asc(&WARNED.replacen("g 96 0.0", "", 1)).unwrap();
        assert_eq!(gear.warnings.len(), 1);
        assert_eq!(mast.warnings.len(), 1);
        let gear_text = gear.warnings[0].to_lowercase();
        let mast_text = mast.warnings[0].to_lowercase();
        assert!(
            ["duplicate", "repeat", "last", "overrid", "second"]
                .into_iter()
                .any(|word| gear_text.contains(word)),
            "{gear_text}"
        );
        assert!(
            mast_text.contains("negative") && mast_text.contains("mast"),
            "{mast_text}"
        );
        assert_eq!(
            loaded.warnings,
            [gear.warnings[0].as_str(), mast.warnings[0].as_str()]
        );
        assert_eq!(loaded.asc_filename.as_deref(), Some("original.asc"));
        assert_eq!(loaded.original_asc_text.as_deref(), Some(WARNED));
        assert!(!loaded.used_placeholder);
        assert!(loaded.metadata.is_empty());
        assert_eq!(loaded.attachments, [] as [AttachmentBlob; 0]);
    }

    #[test]
    fn opening_a_warned_schedule_starts_clean_without_history() {
        let source = WARNED.replace('\n', "\r\n");
        let loaded = design_from_asc_text("edited.asc", &source, None).unwrap();
        let session = EditorSession::with_history(loaded.design, History::new());
        assert!(!session.is_dirty());
        assert!(!session.history().can_undo());
        assert!(!session.history().can_redo());
        assert_eq!(loaded.original_asc_text.as_deref(), Some(source.as_str()));
        assert_eq!(loaded.warnings, parse_asc(&source).unwrap().warnings);
        assert_eq!(session.design.meta.gear_teeth, 96);
        assert_eq!(session.design.tiers[0].indices, [92.0, 84.0]);
        assert_eq!(session.design.solve().unwrap()[0].mast, 0.65);
        assert!(session.created_by_user().is_dirty());
    }

    #[test]
    fn design_from_asc_text_parses_a_real_schedule() {
        let text = "GemCad 5.0\ng 96 0.0\ny 4 y\nI 1.54\na -41.000000 0.64991234 92 n 1 84\n";
        let loaded = design_from_asc_text("design.asc", text, None).unwrap();
        assert!(!loaded.used_placeholder);
        assert_eq!(loaded.asc_filename.as_deref(), Some("design.asc"));
        assert_eq!(loaded.original_asc_text.as_deref(), Some(text));
        assert_eq!(loaded.design.tiers.len(), 1);
        assert!(loaded.metadata.is_empty());
        assert_eq!(loaded.attachments.len(), 0);
        assert_eq!(loaded.warnings, [] as [String; 0]);
    }

    #[test]
    fn design_from_asc_text_rejects_unparseable_text() {
        let text = "not a real .asc schedule";
        let error = parse_asc(text).unwrap_err();
        assert_eq!(
            design_from_asc_text("bad.asc", text, None).err(),
            Some(error.to_string())
        );
    }

    // The four side distances give X in [-0.5, 1.5], Z in [-1, 7].
    // The table is at 0.5 and the culet is much farther from the origin.
    const BOX: &str = "GemCad 5.0\ng 4 0\ny 1 n\nI 1.54\n\
                       a 90 1.5 4\na 90 0.5 2\na 90 7 1\na 90 1 3\n\
                       a 0 0.5 4\na -0 -1.75 4\n";

    fn check_rough(schedule: &AscSchedule, rough: &PreformSpec) -> DVec3 {
        // Independent of the import converter and sizing algorithm. The
        // design emits its rough first. Remove it before finding any vertex.
        let reference = Design::from_asc_schedule(PreformSpec::block(1.0, 1.0, 1.0), schedule);
        let planes = reference.planes().unwrap();
        let facets = &planes[reference.preform.plane_count()..];
        let SolidStatus::Closed(mesh) = build_solid_mesh(facets) else {
            panic!("the authored facets must close on their own");
        };
        assert!(rough.sizes_usable());
        let walls = rough.planes();
        assert!(walls.len() >= 5);
        assert!(
            walls.iter().all(|(normal, offset)| {
                normal.is_finite() && offset.is_finite() && *offset > 0.0
            })
        );
        assert_ne!(mesh.positions, [] as [DVec3; 0]);
        let mut fill = 0.0_f64;
        let mut low = mesh.positions[0];
        let mut high = low;
        for &v in &mesh.positions {
            low = low.min(v);
            high = high.max(v);
            let elliptical = v.x.hypot(v.z / rough.length_over_width);
            fill = fill.max(elliptical / rough.half_width);
            for &(normal, offset) in &walls {
                let distance = normal.dot(v);
                assert!(distance < offset, "{v:?} outside {normal:?} at {offset}");
                let fraction = distance / offset;
                assert!(fraction <= 0.8 + 1e-9, "{v:?} at {fraction} of {normal:?}");
                if normal.y == 0.0 {
                    fill = fill.max(fraction);
                }
            }
        }
        // Exactly the clearance requested, even if a polygon wall determines
        // the size instead of the ideal ellipse.
        assert!((fill - 0.8).abs() < 1e-9, "horizontal fill {fill}");
        high - low
    }

    fn width(design: &Design) -> f64 {
        assert!(design.is_closed());
        let width = design.measure().unwrap().unwrap().width_axis;
        assert!(width.is_finite() && width > 0.0);
        width
    }

    #[test]
    fn asymmetric_stones_fit_every_wall_and_both_caps_at_each_scale() {
        for (offset, x, z) in [(0, 2.0, 8.0), (1, 8.0, 2.0)] {
            let mut schedule = parse_asc(BOX).unwrap();
            schedule.gear_index_offset = f64::from(offset);
            for scale in [1.0, 4.0, 1024.0] {
                let mut scaled = schedule.clone();
                for tier in &mut scaled.tiers {
                    tier.mast *= scale;
                }
                let text = to_asc_string(&scaled).unwrap();
                let loaded = design_from_asc_text("box.asc", &text, Some("2")).unwrap();
                let rough = &loaded.design.preform;
                let span = check_rough(&scaled, rough) / scale;
                // The quarter turns in the emitted normals use f32 trigonometry.
                assert!((span.x - x).abs() < 1e-5);
                assert!((span.z - z).abs() < 1e-5);
                assert!((rough.length_over_width - z / x).abs() < 1e-5);
                assert!((rough.depth / scale - 4.375).abs() < 1e-9);
                assert!((width(&loaded.design) / scale - 2.0).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn a_schedule_four_times_larger_is_not_clipped_by_its_rough() {
        let Some(text) = test_designs::asc(TestDesign::RoundTrichecker12) else {
            return;
        };
        let original = design_from_asc_text("original.asc", &text, None).unwrap();
        let mut schedule = parse_asc(&text).unwrap();
        let span = check_rough(&schedule, &original.design.preform);
        for tier in &mut schedule.tiers {
            tier.mast *= 4.0;
        }
        let scaled_text = to_asc_string(&schedule).unwrap();
        let scaled = design_from_asc_text("scaled.asc", &scaled_text, None).unwrap();
        let emitted = parse_asc(&scaled_text).unwrap();
        let emitted_span = check_rough(&emitted, &scaled.design.preform);
        let emitted_width = emitted_span.x.min(emitted_span.z);
        assert!((width(&scaled.design) - emitted_width).abs() <= 1e-9 * emitted_width);
        let target = 4.0 * width(&original.design);
        // Keep a full-precision oracle independent of ASC serialization.
        let exact =
            Design::from_asc_schedule(default_preform_for_schedule(&schedule, None), &schedule);
        let exact_span = check_rough(&schedule, &exact.preform);
        assert!((exact_span - 4.0 * span).abs().max_element() <= 1e-9 * target);
        assert!((width(&exact) - target).abs() <= 1e-9 * target);
        assert!((width(&scaled.design) - target).abs() <= 1e-9 * target);
    }

    #[test]
    fn the_placeholder_schedule_keeps_the_generous_fallback() {
        let mut schedule = parse_asc(BOX).unwrap();
        for tier in &mut schedule.tiers {
            tier.mast = 0.0;
        }
        for ratio in ["9", "0.999", "5.01", "-1", "NaN", "inf", "unknown"] {
            let rough = default_preform_for_schedule(&schedule, Some(ratio));
            assert_eq!(rough.half_width, 3.0);
            assert_eq!(rough.depth, 3.0);
            assert_eq!(rough.length_over_width, 1.0);
        }
    }

    #[test]
    fn missing_caps_and_invalid_gears_use_the_largest_finite_mast() {
        let mut open = parse_asc(BOX).unwrap();
        open.tiers.truncate(4);
        open.tiers[2].mast = 80_000.0;
        for (hint, ratio) in [("1", 1.0), (" 2.5 ", 2.5), ("5", 5.0)] {
            let rough = default_preform_for_schedule(&open, Some(hint));
            assert_eq!(rough.half_width, 160_000.0);
            assert_eq!(rough.depth, 320_000.0);
            assert_eq!(rough.length_over_width, ratio);
        }
        let mut closed = parse_asc(BOX).unwrap();
        for gear in [0, i32::MIN, i32::MAX] {
            closed.gear_teeth = gear;
            let rough = default_preform_for_schedule(&closed, None);
            assert_eq!(rough.half_width, 14.0);
            assert_eq!(rough.depth, 28.0);
            assert_eq!(rough.length_over_width, 1.0);
        }
    }

    #[test]
    fn a_flat_schedule_and_unrepresentable_angles_cannot_supply_a_measurement() {
        let mut schedule = parse_asc(BOX).unwrap();
        schedule.tiers[4].mast = 0.0;
        schedule.tiers[5].mast = 0.0;
        let flat = default_preform_for_schedule(&schedule, Some("2"));
        assert_eq!(
            (flat.half_width, flat.depth, flat.length_over_width),
            (14.0, 28.0, 2.0)
        );

        let mut schedule = parse_asc(BOX).unwrap();
        schedule.tiers[1].angle_deg = f64::MAX;
        let rough = default_preform_for_schedule(&schedule, Some("3"));
        assert_eq!(rough.length_over_width, 3.0);
        assert!(rough.sizes_usable());
    }

    #[test]
    fn unusable_geometry_keeps_fallback_dimensions_finite() {
        let mut schedule = parse_asc(BOX).unwrap();
        schedule.tiers[0].mast = f64::NAN;
        schedule.tiers[1].mast = f64::INFINITY;
        schedule.tiers[2].mast = -10.0;
        let rough = default_preform_for_schedule(&schedule, Some("5"));
        assert_eq!(rough.half_width, 20.0);
        assert_eq!(rough.depth, 40.0);
        schedule.tiers[0].mast = f64::MAX;
        let rough = default_preform_for_schedule(&schedule, Some("5"));
        assert!(rough.sizes_usable());
        assert!((rough.half_width * rough.length_over_width).is_finite());
        assert!(rough.half_width >= 20.0 && rough.depth >= 40.0);
    }
}
