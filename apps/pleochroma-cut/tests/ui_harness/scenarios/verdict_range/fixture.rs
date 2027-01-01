//! A compact fourfold cut for scenarios that really trace the entire RI grid.

use crate::{
    scenarios::{editor::show_edit_tab, hdr_lighting::open_design},
    support::{Ctx, fixtures::FixtureDesign},
};
use pleochroma::{
    geometry::{
        GpuFacetPlane,
        meet_solver::MeetConstraint,
        stone_metrics::{SolidStatus, build_solid_mesh},
    },
    optics::materials::GemMaterial,
};
use pleochroma_cut::{
    EditorModel, MainWindow, RiChartModel, RiFieldModel, RiRangeModel, harness_support,
};
use pleochroma_cut_core::{
    AlignedMasts, ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{DesignExtras, design_to_string},
};
use pleochroma_editor::solved_stone::SolvedStone;
use pleochroma_formats::asc::to_asc_string;
use slint::ComponentHandle;
use std::fs;

const INDEX: f64 = 1.76;
const CARDINALS: &[f64] = &[0.0, 1.0, 2.0, 3.0];
const CUT_PLANES: usize = 13;

fn tier(name: &str, angle_deg: f64, mast: f64, indices: &[f64]) -> ConstraintTier {
    ConstraintTier {
        name: name.to_owned(),
        angle_deg,
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// A pavilion and crown cut in four directions, with a square girdle and a flat table.
/// The cut planes alone bound it. Changing the pavilion changes internal incidence while
/// the other three tiers still close the stone.
fn square(title: &str, pavilion: f64) -> Design {
    Design::new(
        PreformSpec::block(1.5, 1.0, 2.5),
        ScheduleMeta {
            gear_teeth: 4,
            symmetry_order: 4,
            mirror: true,
            refractive_index: INDEX,
            headers: vec![title.to_owned()],
            ..ScheduleMeta::standard_round_brilliant()
        },
        vec![
            tier("Pavilion Main", -pavilion, 0.65, CARDINALS),
            tier("Girdle", 90.0, 1.0, CARDINALS),
            // Leave a girdle band even with the steepest pavilion used by these scenarios.
            tier("Crown", 35.0, 0.70, CARDINALS),
            tier("Table", 0.0, 0.35, &[0.0]),
        ],
    )
}

/// Verifies the geometry and index used by the real solve/trace paths.
pub(in crate::scenarios) fn checked_stone(design: &Design) -> Result<SolvedStone, String> {
    let n = design.effective_refractive_index_with(&[]);
    if design.tiers.len() != 4 || design.meta.gear_teeth_abs() != 4
        || !n.is_finite() || (n - INDEX).abs() >= 1e-6
    {
        return Err(format!(
            "expected four tiers on a four-position gear at RI {INDEX}, saw {} tiers on gear {} at RI {n}",
            design.tiers.len(), design.meta.gear_teeth_abs(),
        ));
    }
    checked_geometry(design)
}

/// Validates the live library design against the original ASC and its expected built-in material.
pub(in crate::scenarios) fn checked_library_stone(
    live: &Design,
    source: &FixtureDesign,
) -> Result<(SolvedStone, f64), String> {
    let asc = pleochroma_editor::loading::design_from_asc_text(
        source.file_name, &source.asc, None,
    )?.design;
    let declared = asc.meta.refractive_index;
    if declared.to_bits() != INDEX.to_bits() || live.meta.refractive_index.to_bits() != declared.to_bits() {
        return Err(format!("expected declared RI {INDEX}, ASC {declared}, live {}", live.meta.refractive_index));
    }

    // The local-library import names Sapphire for this ASC. At the sodium D line the
    // built-in is within the recorded-index preservation tolerance, so it has no override.
    let sapphire = GemMaterial::sapphire();
    let expected = f64::from(sapphire.dispersion.evaluate(589.3));
    let effective = live.effective_refractive_index_with(&[]);
    if live.material.name.as_deref() != Some("Sapphire")
        || live.material.refractive_index_override.is_some()
        || effective.to_bits() != expected.to_bits()
    {
        return Err(format!(
            "expected Sapphire at RI {expected} with no override, saw {:?} at RI {effective}",
            live.material,
        ));
    }
    let source_stone = checked_stone(&asc)?;
    let live_stone = checked_geometry(live)?;
    if live.meta.gear_teeth != asc.meta.gear_teeth
        || live_stone.planes() != source_stone.planes()
        || live_stone.gpu_planes() != source_stone.gpu_planes()
    {
        return Err("the opened row's finished planes differ from its source ASC".to_owned());
    }
    Ok((source_stone, expected))
}

fn checked_geometry(design: &Design) -> Result<SolvedStone, String> {
    let solved = design.solve_aligned().map_err(|why| why.to_string())?;
    let stone = SolvedStone::new(design, solved.as_slice()).ok_or("the finished stone is absent")?;
    check_arrangement(design, &solved, &stone)?;
    Ok(stone)
}

fn check_arrangement(
    design: &Design,
    solved: &AlignedMasts<'_>,
    stone: &SolvedStone,
) -> Result<(), String> {
    let arrangement = design.planes_with_provenance(solved);
    let rough_count = arrangement.preform_count();
    let (rough, cuts) = arrangement.as_slice().split_at(rough_count);
    let expected_rough = design.preform.planes_offset(design.preform_y_offset);
    if rough.len() != expected_rough.len() || !rough.iter().zip(&expected_rough)
        .all(|(plane, &expected)| plane.cut().is_none() && plane.halfspace() == expected)
    {
        return Err("the arrangement did not keep its stock prefix".to_owned());
    }
    let mut tier_slots = [0_u8; 4];
    for plane in cuts {
        let cut = plane.cut().ok_or("the cut suffix contains a stock plane")?;
        let slots = tier_slots.get_mut(cut.tier).ok_or("a cut has no authored tier")?;
        let slot = (0_u8..4).find(|slot| {
            cut.index_on_gear.is_some_and(|index| {
                (index.rem_euclid(4.0) - f64::from(*slot)).abs() < 1e-6
            })
        });
        let bit = match (cut.tier, cut.index_on_gear, slot) {
            (3, None, _) => 1,
            (0..=2, Some(_), Some(slot)) => 1 << slot,
            _ => return Err(format!("unexpected facet provenance {cut:?}")),
        };
        if *slots & bit != 0 {
            return Err(format!("duplicate facet provenance {cut:?}"));
        }
        *slots |= bit;
    }
    if cuts.len() != CUT_PLANES || tier_slots != [15, 15, 15, 1] {
        return Err(format!("expected 13 authored facets after {rough_count} stock planes, saw {tier_slots:?}"));
    }
    let planes = arrangement.halfspaces();
    let gpu_planes = GpuFacetPlane::try_from_halfspaces_f64(&planes).map_err(|why| why.to_string())?;
    if !stone.tools().is_empty() || stone.planes() != planes.as_slice()
        || stone.gpu_planes() != gpu_planes.as_slice()
    {
        return Err("the finished trace geometry differs from the checked arrangement".to_owned());
    }
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes[rough_count..]) else {
        return Err("the authored cut planes do not close a positive-volume solid".to_owned());
    };
    if mesh.rings.len() != CUT_PLANES
        || !(0..CUT_PLANES).all(|cut| mesh.rings.iter().any(|(face, _)| *face == cut))
    {
        return Err(format!("the solid does not expose all {CUT_PLANES} authored faces"));
    }
    if expected_rough.iter().any(|&(normal, offset)| {
        mesh.positions.iter().any(|&point| normal.dot(point) >= offset)
    }) {
        return Err("the stock would clip or touch the authored solid".to_owned());
    }
    Ok(())
}

pub(super) fn open_square(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    let design = square("RI Range Square", 43.0);
    let path = ctx.scratch_file("ri-range-square.psdd");
    let written = checked_stone(&design)
        .and_then(|_| design_to_string(&design, None, &DesignExtras::default())
            .map_err(|why| why.to_string()))
        .and_then(|text| fs::write(&path, text).map_err(|why| why.to_string()));
    if !ctx.expect(written.is_ok(), "ri-fixture", format!("{written:?}")) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    if !open_design(ctx, &ui, &path) {
        return None;
    }
    let live = harness_support::editor_design()
        .ok_or_else(|| "the editor has no design".to_owned())
        .and_then(|opened| {
            let authored_tiers = opened.tiers.iter().zip(&design.tiers).all(|(live, authored)| {
                live.name == authored.name && live.angle_deg.to_bits() == authored.angle_deg.to_bits()
                    && live.indices == authored.indices && live.constraint == authored.constraint
            });
            if !authored_tiers {
                return Err("the opened file did not keep its authored tiers".to_owned());
            }
            checked_stone(&opened).map(|_| ())
        });
    ctx.expect(live.is_ok(), "ri-fixture-open", format!("{live:?}")).then_some(ui)
}

/// Three distinct local rows for the reference page; each can be solved from its own ASC.
pub(in crate::scenarios) fn library_squares() -> Result<Vec<FixtureDesign>, String> {
    [
        ("RI Square A", "ri-square-a.asc", 41.0),
        ("RI Square B", "ri-square-b.asc", 43.0),
        ("RI Square C", "ri-square-c.asc", 44.0),
    ]
    .into_iter()
    .map(|(title, file_name, angle)| {
        let design = square(title, angle);
        checked_stone(&design)?;
        let schedule = design.to_asc_schedule().map_err(|why| why.to_string())?;
        let asc = to_asc_string(&schedule).map_err(|why| why.to_string())?;
        Ok(FixtureDesign { title, file_name, asc })
    })
    .collect()
}

pub(in crate::scenarios) fn stages(ui: &MainWindow) -> String {
    let editor = ui.global::<EditorModel>();
    let range = ui.global::<RiRangeModel>();
    let field = ui.global::<RiFieldModel>();
    let chart = ui.global::<RiChartModel>();
    format!(
        "revision {:?}, solve {:?} (running {}, {:?}); RI chip {} {:?}, source {}, preview {:?}; \
         export waiting {}, picker answers {}; chart computing {}, ready {}, {:?}",
        harness_support::design_revision(),
        editor.get_solve_state(), editor.get_solve_running(), editor.get_status_text(),
        range.get_chip_state(), range.get_chip_text(), field.get_source_index(), field.get_preview(),
        field.get_export_waiting(), harness_support::pending_picker_answers(),
        chart.get_computing(), chart.get_ready(), chart.get_message(),
    )
}
