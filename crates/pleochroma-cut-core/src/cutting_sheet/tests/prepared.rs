//! Independent checks of a prepared sheet, including the scale used inside depth text.

use super::{
    Design, PreformSpec, ScheduleMeta, SolveMismatch, custom_garnet, round_brilliant_design,
};
use crate::{
    CutSheetRow,
    design::{ConcaveResolveError, ConcaveTierError, tier::scale_tier, timing_support},
    material::{BuiltinMaterials, MaterialLookup},
    yield_metrics::fit_checks_run,
};
use pleochroma::{
    geometry::stone_metrics::{SolidStatus, build_solid_mesh_geom_owned, measure_solid},
    optics::materials::GemMaterial,
};
use std::cell::Cell;

#[test]
fn prepared_stones_match_the_independent_drawings_measures_and_rows() {
    let mut brilliant = round_brilliant_design();
    brilliant.girdle_diameter_mm = Some(8.0);
    brilliant.material.name = Some("Diamond".to_owned());
    for design in [brilliant, Design::concave_fixture()] {
        let solved = design.solve().expect("pinned tiers");
        let schedules = Design::full_schedule_build_count();
        let preforms = PreformSpec::plane_build_count();
        let fits = fit_checks_run();
        let prepared = design
            .prepare_cutting_sheet(&solved, &[], None, &BuiltinMaterials)
            .expect("aligned");
        assert_eq!(Design::full_schedule_build_count() - schedules, 1);
        assert_eq!(PreformSpec::plane_build_count() - preforms, 1);
        assert_eq!(fit_checks_run(), fits);

        // Independent, separate operations that preceded the shared export.
        let (planes, tools, placements) = design.geometry_from_solved(&solved).expect("tools");
        let SolidStatus::Closed(mesh) =
            build_solid_mesh_geom_owned(&planes, &tools, design.preform.plane_count())
        else {
            panic!("reference drawing must close");
        };
        let report = design.yield_report(&solved);
        let reference = design
            .measure_from_solved_geom(&solved)
            .expect("measurement");
        assert!(reference.is_some() && report.carat_weight.is_some());
        assert_eq!(prepared.finished, reference);
        assert_eq!(prepared.proportions, design.stone_proportions(&solved));
        assert_eq!(prepared.level, design.girdle_level(&solved));
        assert_eq!(prepared.mm_per_unit, report.mm_per_unit);
        assert_eq!(prepared.carat_weight, report.carat_weight);
        assert_eq!(
            prepared.sheet,
            design.try_cutting_sheet(&solved).expect("rows")
        );

        timing_support::reset_walk_counts();
        let drawing = design.prepare_drawing(&solved).expect("aligned");
        assert_eq!(timing_support::take_walk_counts().walks, 0);
        for actual in [&drawing, &prepared.drawing] {
            assert_eq!(actual.planes.halfspaces(), planes);
            assert_eq!(actual.placements, placements);
            assert_eq!(actual.mesh.as_ref().expect("drawn").as_ref(), Some(&mesh));
        }
    }
}

#[test]
fn the_concave_sheet_weighs_the_carve_and_keeps_each_tool_in_order() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("pinned tiers");
    let prepared = design
        .prepare_cutting_sheet(&solved, &[], None, &BuiltinMaterials)
        .expect("aligned");
    let expected: Vec<_> = (0..8)
        .map(|p| (0, p))
        .chain((0..4).map(|p| (1, p)))
        .collect();
    assert_eq!(prepared.drawing.placements, expected);
    let flat = measure_solid(&design.planes_from_solved(&solved)).expect("flat solid");
    let finished = prepared.finished.expect("carved stone");
    assert!(finished.volume > 0.0 && finished.volume < flat.volume);
    assert_eq!(finished.width_caliper, flat.width_caliper);
    let scale = 6.5 / flat.width_caliper;
    assert_eq!(prepared.mm_per_unit, Some(scale));
    // Integrate signed tetrahedra from the triangle index buffer independently
    // of the face rings. Each fan puts the center before its corners. Re-anchor
    // on its first corner because snapping can make a polygon slightly nonplanar.
    let mesh = prepared.drawing.mesh.expect("tools").expect("carved");
    let origin = mesh.positions[1];
    let mut volume = 0.0;
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let a = mesh.positions[triangle[0] as usize + 1] - origin;
        let b = mesh.positions[triangle[1] as usize] - origin;
        let c = mesh.positions[triangle[2] as usize] - origin;
        volume += a.dot(b.cross(c)) / 6.0;
    }
    assert!((finished.volume - volume).abs() < 1e-10);
}

struct Garnet(Cell<usize>);

impl MaterialLookup for Garnet {
    fn lookup(&self, name: &str) -> Option<GemMaterial> {
        (name == "My Garnet").then(|| custom_garnet(1.9))
    }

    fn specific_gravity(&self, name: &str) -> Option<f64> {
        self.0.set(self.0.get() + 1);
        (name == "My Garnet").then_some(3.125)
    }
}

#[test]
fn the_sheet_scales_row_depth_and_catalogue_weight_from_the_same_block() {
    // Cutting the culet at -0.5 leaves a 2 by 2 by 1.5 block. At 8 mm across
    // the scale is 4, the depth is 2 mm and 384 mm³ at SG 3.125 weighs 6 ct.
    let mut design = Design::new(
        PreformSpec::block(1.0, 1.0, 2.0),
        ScheduleMeta::default(),
        vec![scale_tier("Culet", -0.0, &[], 0.5)],
    );
    design.girdle_diameter_mm = Some(8.0);
    design.material.name = Some("My Garnet".to_owned());
    let solved = design.solve().expect("single pinned tier");
    let custom = [custom_garnet(1.9)];
    let catalogue = Garnet(Cell::new(0));
    let prepared = design
        .prepare_cutting_sheet(&solved, &custom, None, &catalogue)
        .expect("aligned");
    assert_eq!(catalogue.0.get(), 1);
    assert_eq!(prepared.mm_per_unit, Some(4.0));
    assert_eq!(prepared.sheet.rows.len(), 1);
    let row = &prepared.sheet.rows[0];
    assert_eq!(row.depth_mm, Some(2.0));
    assert_eq!(row.meet_instruction, "Set stone size.");
    assert!((prepared.finished.expect("block").volume - 6.0).abs() < 1e-12);
    assert!((prepared.carat_weight.expect("catalogue weight") - 6.0).abs() < 1e-12);
    let text = prepared.sheet.to_text();
    assert!(text.contains("Refractive index: 1.900"));
    assert!(text.contains("Carat weight (estimate): 6.000 ct"));
    let report = design.yield_report_with(&solved, &catalogue);
    assert_eq!(prepared.carat_weight, report.carat_weight);
    assert_eq!(prepared.mm_per_unit, report.mm_per_unit);

    design.material.specific_gravity_override = Some(1.5625);
    let overridden = design
        .prepare_cutting_sheet(&solved, &custom, None, &catalogue)
        .expect("aligned");
    assert!((overridden.carat_weight.expect("override") - 3.0).abs() < 1e-12);
    assert_eq!(catalogue.0.get(), 2, "only sheet and report looked up SG");
    assert_eq!(overridden.sheet.rows, prepared.sheet.rows);
}

#[test]
fn a_numeric_depth_instruction_uses_the_rotated_brilliants_caliper_width() {
    // The girdle sets the size. P1 is the first pavilion tier, pinned at
    // 0.67 and cut before there are any targets. Turning the stone separates
    // its bounding-box and caliper widths.
    let mut design = round_brilliant_design();
    design.meta.gear_index_offset = 1.5;
    design.girdle_diameter_mm = Some(8.0);
    let solved = design.solve().expect("pinned tiers");
    let reference = measure_solid(&design.planes_from_solved(&solved)).expect("brilliant");
    assert_ne!(reference.width_axis, reference.width_caliper);
    let depth = 0.67 * (8.0 / reference.width_caliper);
    let prepared = design
        .prepare_cutting_sheet(&solved, &[], None, &BuiltinMaterials)
        .expect("aligned");
    let row = &prepared.sheet.rows[1];
    assert_eq!(row.code, "P1");
    assert_eq!(row.depth_mm, Some(depth));
    assert_eq!(row.meet_instruction, format!("Cut to depth {depth:.2} mm."));
}

#[test]
fn invalid_tools_preserve_rows_and_reason_without_flat_figures() {
    let mut design = Design::concave_fixture();
    design.tiers[0].name = "Groove".into();
    let solved = design.solve().expect("flat tiers solve");
    let prepared = design
        .prepare_cutting_sheet(&solved, &[], None, &BuiltinMaterials)
        .expect("aligned");
    assert_eq!(
        prepared.drawing.mesh,
        Err(ConcaveResolveError::Invalid {
            tier: 0,
            error: ConcaveTierError::NameClash {
                name: "Groove".to_owned()
            }
        })
    );
    assert_eq!(prepared.drawing.placements, [] as [(usize, usize); 0]);
    assert_eq!(prepared.sheet.rows.len(), 7);
    assert!(prepared.sheet.rows.iter().all(|row| row.depth_mm.is_none()));
    assert!(!prepared.sheet.to_text().contains("Carat weight"));
    assert!(prepared.finished.is_none());
    assert!(prepared.level.is_none());
    assert!(prepared.proportions.is_none());
    assert!(prepared.mm_per_unit.is_none());
    assert!(prepared.carat_weight.is_none());
    // The standalone yield readout deliberately retains its editing fallback.
    assert!(design.yield_report(&solved).carat_weight.is_some());
}

#[test]
fn a_bare_preform_can_be_drawn_but_has_no_finished_sheet_figures() {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.54);
    design.girdle_diameter_mm = Some(8.0);
    design.material.name = Some("Diamond".to_owned());
    let prepared = design
        .prepare_cutting_sheet(&[], &[], None, &BuiltinMaterials)
        .expect("empty design");
    assert!(matches!(prepared.drawing.mesh, Ok(Some(_))));
    assert_eq!(prepared.sheet.rows, [] as [CutSheetRow; 0]);
    assert!(prepared.finished.is_none());
    assert!(prepared.proportions.is_none());
    assert!(prepared.level.is_none());
    assert!(prepared.mm_per_unit.is_none());
    assert!(prepared.carat_weight.is_none());
}

#[test]
fn a_tool_only_design_has_carved_size_without_preform_table_proportions() {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 16, 4, 1.54);
    design.girdle_diameter_mm = Some(8.0);
    let mut ball = Design::concave_fixture().concave_tiers[1].clone();
    ball.indices.truncate(1);
    ball.displacement = [0.0; 3];
    design.concave_tiers.push(ball);
    design.ensure_concave_tier_ids();
    let prepared = design
        .prepare_cutting_sheet(&[], &[], None, &BuiltinMaterials)
        .expect("no flat masts needed");
    assert!(matches!(prepared.drawing.mesh, Ok(Some(_))));
    assert_eq!(prepared.sheet.rows.len(), 1);
    let carved = prepared.finished.expect("carved block");
    assert!(carved.volume > 0.0 && carved.volume < 8.0);
    assert_eq!(prepared.mm_per_unit, Some(4.0));
    assert!(prepared.proportions.is_none());
    assert!(prepared.level.is_none());
}

#[test]
fn the_drawing_assigns_a_table_on_the_top_wall_to_its_cut() {
    let design = Design::new(
        PreformSpec::block(1.0, 1.0, 2.0),
        ScheduleMeta::default(),
        vec![scale_tier("Table", 0.0, &[], 1.0)],
    );
    let solved = design.solve().expect("table at the top of the block");
    let prepared = design
        .prepare_cutting_sheet(&solved, &[], None, &BuiltinMaterials)
        .expect("aligned");
    let mesh = prepared.drawing.mesh.expect("planar").expect("closed");
    // The block's top is plane 4. The coincident table follows the six walls.
    assert!(mesh.facet_id.contains(&6));
    assert!(!mesh.facet_id.contains(&4));
    let cut = prepared.drawing.planes.as_slice()[6].cut().expect("table");
    assert_eq!(cut.tier, 0);
}

#[test]
fn a_tool_that_removes_the_entire_stone_has_no_drawable_or_measured_fallback() {
    let mut design = Design::concave_fixture();
    // A ball of radius five times the stone width centered at a support vertex
    // encloses this compact stone. Resolution succeeds but leaves no material.
    let mut ball = design.concave_tiers[1].clone();
    ball.indices.truncate(1);
    ball.diameter_ratio = 10.0;
    ball.displacement = [0.0; 3];
    design.concave_tiers = vec![ball];
    design.concave_tier_ids.truncate(1);
    let solved = design.solve().expect("pinned tiers");
    let prepared = design
        .prepare_cutting_sheet(&solved, &[], None, &BuiltinMaterials)
        .expect("aligned");
    assert_eq!(prepared.drawing.mesh, Ok(None));
    assert_eq!(prepared.drawing.placements, [(0, 0)]);
    assert_eq!(prepared.sheet.rows.len(), 6);
    assert!(prepared.sheet.rows.iter().all(|row| row.depth_mm.is_none()));
    assert!(prepared.finished.is_none());
    assert!(prepared.level.is_none());
    assert!(prepared.proportions.is_none());
    assert!(prepared.mm_per_unit.is_none());
    assert!(prepared.carat_weight.is_none());
}

#[test]
fn preparation_refuses_a_mismatched_solve_before_building_any_planes() {
    let design = round_brilliant_design();
    let expected = SolveMismatch {
        expected_tiers: 8,
        got_tiers: 0,
    };
    let preforms = PreformSpec::plane_build_count();
    assert_eq!(design.prepare_drawing(&[]).unwrap_err(), expected);
    assert_eq!(
        design
            .prepare_cutting_sheet(&[], &[], None, &BuiltinMaterials)
            .unwrap_err(),
        expected
    );
    assert_eq!(PreformSpec::plane_build_count(), preforms);
}
