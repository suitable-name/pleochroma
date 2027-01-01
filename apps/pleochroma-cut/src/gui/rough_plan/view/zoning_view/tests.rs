//! Tests of the color preparation of a result (the part that needs no window).

use super::*;
use crate::{
    RoughPlannerWindow,
    gui::{
        rough_colour::wizard::test_fixtures::{Planner, cylinder_state, wizard},
        rough_plan::view::scene::box_faces,
    },
};
use glam::DVec3;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_cut_core::rough_plan::{Axis, CutOrder, CutPlan, PlacedStone, fit::StonePose};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::rough_planner::view::design_mesh::{
    DesignFacet, DesignMesh, MeshMiss, solve_design,
};
use pleochroma_vault::db::sqlite::Database;
use std::sync::Mutex;

/// A cube design two model units wide.
struct Wide;

impl MeshSource for Wide {
    fn mesh(&self, _entry_id: i64) -> Result<Arc<DesignMesh>, MeshMiss> {
        Ok(Arc::new(DesignMesh {
            facets: box_faces(DVec3::splat(-1.0), DVec3::splat(1.0))
                .iter()
                .map(|(normal, ring)| DesignFacet::new(*normal, ring.to_vec()))
                .collect(),
        }))
    }
}

fn one_stone() -> RoughLayout {
    let stone = PlacedStone {
        entry_id: 1,
        piece_origin_mm: [0.0; 3],
        piece_size_mm: [4.0; 3],
        stone_size_mm: [3.0; 3],
        table_axis: Axis::Y,
        carat: 1.0,
        volume_mm3: 27.0,
        pose: StonePose {
            center_mm: [2.0; 3],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 3.0,
        },
    };
    RoughLayout {
        cut_order: CutOrder::Xyz,
        stones: vec![stone],
        cut_plan: CutPlan { slabs: Vec::new() },
        total_carat: 1.0,
        total_volume_mm3: 27.0,
        yield_fraction: 0.4,
        exact_fit: false,
    }
}

#[test]
fn the_planner_shows_why_a_brush_click_was_refused() {
    on_ui_thread(|| {
        let planner = RoughPlannerWindow::new().expect("a window");
        let model = planner.global::<RoughPlanModel>();
        model.set_view_hint("before".into());
        assert!(!take_mesh_click(&model, MeshClick::NotUsed));
        assert_eq!(model.get_view_hint().as_str(), "before");
        assert!(take_mesh_click(&model, MeshClick::Used));
        assert_eq!(model.get_view_hint().as_str(), "before");
        assert!(take_mesh_click(&model, MeshClick::Refused("Wait.")));
        assert_eq!(model.get_view_hint().as_str(), "Wait.");
    });
}

#[test]
fn a_refused_drag_tells_the_view_why() {
    on_ui_thread(|| {
        let planner = RoughPlannerWindow::new().expect("a window");
        let model = planner.global::<RoughPlanModel>();
        assert_eq!(zone_link::drag_begin(), Ok(()));
        assert!(begin_wizard_drag(&model));
        assert_eq!(model.get_view_hint().as_str(), "");

        let host = wizard(&Planner::default(), cylinder_state());
        let dragging = || host.state.borrow().drag_origin.is_some();
        host.window.set_softness_text("abc".into());
        assert!(!begin_wizard_drag(&model));
        assert_eq!(
            model.get_view_hint().as_str(),
            "The softness is not a number."
        );
        assert!(!dragging());

        model.set_view_hint("".into());
        host.window.set_softness_text("0.5".into());
        assert!(begin_wizard_drag(&model));
        assert_eq!(model.get_view_hint().as_str(), "");
        assert!(dragging());
    });
}

/// The colors are worked out at the scale the scene draws a changed design at (the
/// recorded 3 mm over the design's 2 units: 1.5 mm per unit), not at the scale the plan had; an
/// unchanged design keeps its own scale, and the scene's rescale of the result changes nothing
/// more.
#[test]
fn a_changed_design_is_coloured_at_the_scale_it_is_drawn_at() {
    let layout = one_stone();
    let statuses = |status| BTreeMap::from([(1, status)]);
    let changed = coloured_layout(&layout, &statuses(DesignStatus::Changed), &Wide);
    assert!((changed.stones[0].pose.mm_per_unit - 1.5).abs() < 1e-12);
    let drawn = rescaled_pose(&changed.stones[0], 2.0).0;
    assert_eq!(
        drawn, changed.stones[0].pose,
        "the scene's rescale is a no-op after it"
    );
    let matched = coloured_layout(
        &layout,
        &statuses(DesignStatus::MatchedByTitle {
            resolved_entry_id: 9,
        }),
        &Wide,
    );
    assert!((matched.stones[0].pose.mm_per_unit - 1.5).abs() < 1e-12);
    let same = coloured_layout(&layout, &statuses(DesignStatus::Unchanged), &Wide);
    assert_eq!(*same, layout);
}

/// A design source whose meshes are all gone.
struct Lost;

impl MeshSource for Lost {
    fn mesh(&self, _entry_id: i64) -> Result<Arc<DesignMesh>, MeshMiss> {
        Err(MeshMiss::Gone)
    }
}

#[test]
fn an_unchanged_design_is_colored_without_a_copy_of_the_layout() {
    let layout = one_stone();
    let statuses = |status| BTreeMap::from([(1, status)]);
    for unchanged in [
        statuses(DesignStatus::Unchanged),
        BTreeMap::new(),
        statuses(DesignStatus::Deleted),
    ] {
        let same = coloured_layout(&layout, &unchanged, &Wide);
        assert!(matches!(same, Cow::Borrowed(_)), "{unchanged:?}");
        assert_eq!(*same, layout);
    }
    for rescaled in [
        DesignStatus::Changed,
        DesignStatus::MatchedByTitle {
            resolved_entry_id: 9,
        },
    ] {
        let scaled = coloured_layout(&layout, &statuses(rescaled), &Wide);
        assert!(matches!(scaled, Cow::Owned(_)));
        assert!((scaled.stones[0].pose.mm_per_unit - 1.5).abs() < 1e-12);
    }
    let kept = coloured_layout(&layout, &statuses(DesignStatus::Changed), &Lost);
    assert!((kept.stones[0].pose.mm_per_unit - 3.0).abs() < 1e-12);
}

#[test]
fn a_result_without_a_color_job_has_no_stone_colors() {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    let meshes = MeshLibrary::new(Arc::new(Mutex::new(db)));
    let half = DVec3::new(1.0, 1.5, 3.0);
    let planes = [
        (DVec3::X, half.x),
        (DVec3::NEG_X, half.x),
        (DVec3::Y, half.y),
        (DVec3::NEG_Y, half.y),
        (DVec3::Z, half.z),
        (DVec3::NEG_Z, half.z),
    ];
    let (mesh, solved) = solve_design(&planes, &[]).expect("a box closes");
    meshes.preload(1, mesh, solved, 1);
    let pale = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![
        AbsorptionBand::new(480.0, 40.0, 0.05),
    ])));
    let job = ColourJob {
        inputs: Arc::new(PreviewInputs {
            plan_id: 1,
            rough_zoned: pale,
        }),
        designs: BTreeMap::new(),
    };

    assert_eq!(
        stone_colours_of(&one_stone(), None, &meshes),
        [] as [Option<[u8; 3]>; 0]
    );
    let colored = stone_colours_of(&one_stone(), Some(&job), &meshes);
    assert!(matches!(colored.as_slice(), [Some(_)]), "{colored:?}");
    let mut unknown = one_stone();
    unknown.stones[0].entry_id = 2;
    assert_eq!(stone_colours_of(&unknown, Some(&job), &meshes), [None]);
}
