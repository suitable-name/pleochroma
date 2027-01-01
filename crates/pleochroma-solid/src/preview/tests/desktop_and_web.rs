//! The desktop's construction path against the web's, and the frames both draw.
//!
//! The promise is: same code, same picture within one pixel at edges. Both apps run the
//! functions of this module, but they build their inputs differently (the desktop plans with
//! `build_planned_frame_themed` and the high-contrast flag, sets the outlines and the caption
//! inset, adopts the noted view mode and coalesces in its gate; the web builds jobs with
//! [`plan_job`] and re-applies the overlays), and `sin`, `cos`, `tan` and `hypot`
//! come from another math library on `wasm32` than on a desktop target. So the frames are
//! pinned on x86_64 Linux with glibc (in [`crate::preview::test_pins`], where the desktop's
//! own test reads the same pins), and the two paths are compared on every target, where they
//! are meant to agree.

use super::*;
use crate::{
    preview::{
        test_pins::{FRAME_PINS, FramePin, PINNED_PLATFORM, assert_frame_pins},
        view::plan_job,
    },
    raster::SolidStyle,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::AlignedMasts;

/// The web app's path: [`PreviewPipeline::replan`] then
/// [`PreviewPipeline::update_overlay`], hashed from the pipeline's own buffers.
fn web_hashes(pin: &FramePin) -> [u64; 6] {
    let mut pipeline = PreviewPipeline::new();
    replan(
        &mut pipeline,
        web_job_for(pin.view_mode, pin.size, pin.enlarged_panel),
    );
    let frame = pipeline
        .update_overlay(pin_overlay())
        .expect("an overlay after a frame always resolves");
    let diagram = frame.diagram.as_ref();
    let [solid, picks] = pin.solid_hashes(pipeline.solid_rgba(), &frame.pick);
    [
        solid,
        picks,
        if frame.has_edges {
            fnv(pipeline.edges_rgba())
        } else {
            0
        },
        diagram.map_or(0, |d| fnv(d.color())),
        diagram.map_or(0, |d| fnv_u32(d.pick())),
        diagram.map_or(0, |d| fnv_u32(d.tooth())),
    ]
}

/// The desktop's path, called directly: its PLAN worker's `build_planned_frame` and its
/// RENDER worker's `render_request` on worker-owned state.
fn desktop_hashes(pin: &FramePin) -> [u64; 6] {
    let mut mesh_cache = MeshCache::default();
    let mut rasterizer = SolidRasterizer::new(1, 1);
    let mut edges_rasterizer = SolidRasterizer::new(1, 1);
    let mut memory = WorkerMemory::default();
    let planned = build_planned_frame(pin.job());
    render_request(
        &mut mesh_cache,
        &mut rasterizer,
        &mut edges_rasterizer,
        &mut memory,
        RedrawRequest::Planned(Box::new(planned)),
    )
    .expect("a planned request always resolves");
    let frame = render_request(
        &mut mesh_cache,
        &mut rasterizer,
        &mut edges_rasterizer,
        &mut memory,
        RedrawRequest::UpdateFacetOverlay(pin_overlay()),
    )
    .expect("an overlay after a frame always resolves");
    let diagram = frame.diagram.as_ref();
    let [solid, picks] = pin.solid_hashes(rasterizer.color(), &frame.pick);
    [
        solid,
        picks,
        if frame.has_edges {
            fnv(edges_rasterizer.color())
        } else {
            0
        },
        diagram.map_or(0, |d| fnv(d.color())),
        diagram.map_or(0, |d| fnv_u32(d.pick())),
        diagram.map_or(0, |d| fnv_u32(d.tooth())),
    ]
}

/// The two construction paths draw the same bytes for the same inputs, and on x86_64 Linux
/// with glibc both are the pinned frames. Fails there on other bits, printing the values of
/// every such frame at once ([`assert_frame_pins`]), so one run gives the whole set to
/// record.
///
/// Fails when a path changes a pixel the other does not (a different overlay, style or
/// order of steps in one app), or when the shared drawing code moves any pixel.
#[test]
fn both_paths_reproduce_the_pins_of_this_target() {
    let computed = FRAME_PINS.each_ref().map(|pin| {
        let desktop = desktop_hashes(pin);
        assert_eq!(
            web_hashes(pin),
            desktop,
            "{}: web and desktop paths differ",
            pin.name
        );
        desktop
    });
    if PINNED_PLATFORM {
        assert_frame_pins("desktop path", &computed);
    }
}

/// `plan_job` puts every input into its field, whatever the basis: the job carries the
/// basis as it is (`Current` the masts of this design, `Chain` the masts with the dirty set,
/// `FullSolve` no masts).
///
/// Fails when a branch drops or swaps a field, for example a `Chain` that forgets its dirty
/// set or turns into `Current` (the planner would then solve nothing) or a `FullSolve` that
/// keeps masts.
#[test]
fn plan_job_puts_each_input_and_basis_into_its_field() {
    let design = Arc::new(pin_design());
    let solved = design.solve().expect("the pin design is pinned");
    let mast_bits = |masts: &[SolvedTier]| -> Vec<u64> {
        masts.iter().map(|tier| tier.mast.to_bits()).collect()
    };
    let expected_masts = mast_bits(&solved);
    let dirty = BTreeSet::from([2, 5]);
    let job = |basis: ReplanBasis| {
        plan_job(ReplanInputs {
            design: Arc::clone(&design),
            generation: 11,
            basis,
            camera: PIN_CAMERA,
            size: (200, 100),
            selected_tier: Some(4),
            custom_materials: &[],
            view_mode: ViewMode::Both,
            tint_preform: false,
            enlarged_panel: Some(crate::diagram2d::PanelKind::Crown),
            cut_steps: Some(2),
        })
    };
    let full = job(ReplanBasis::FullSolve);
    let current = job(ReplanBasis::Current {
        masts: solved.clone(),
    });
    let chain = job(ReplanBasis::Chain {
        last_solved: solved,
        dirty: dirty.clone(),
    });

    assert!(
        matches!(full.basis, ReplanBasis::FullSolve),
        "a full solve carries no masts"
    );
    assert!(
        matches!(&current.basis, ReplanBasis::Current { masts } if mast_bits(masts) == expected_masts),
        "a current basis stays the masts of this design"
    );
    assert!(
        matches!(
            &chain.basis,
            ReplanBasis::Chain { last_solved, dirty: kept }
                if mast_bits(last_solved) == expected_masts && *kept == dirty
        ),
        "a chain keeps the masts and the edit's dirty set"
    );

    for planned in [&full, &current, &chain] {
        assert!(Arc::ptr_eq(&planned.design, &design), "shared, not copied");
        assert_eq!(planned.generation, 11);
        assert_eq!(planned.camera, PIN_CAMERA);
        assert_eq!(planned.size, (200, 100));
        assert_eq!(planned.selected_tier, Some(4));
        assert_eq!(planned.view_mode, ViewMode::Both);
        assert!(!planned.tint_preform);
        assert_eq!(
            planned.enlarged_panel,
            Some(crate::diagram2d::PanelKind::Crown)
        );
        assert_eq!(planned.cut_steps, Some(2));
        assert_eq!(
            planned.n_d.to_bits(),
            design.effective_refractive_index().to_bits()
        );
    }
    assert!(
        full.view_serial < current.view_serial && current.view_serial < chain.view_serial,
        "every job asks for its view now: the serials rise"
    );
}

/// The web job and the desktop job for the same inputs are the same job.
///
/// Fails when `plan_job` fills a field differently from the desktop's
/// `submit_preview_replan_for` (the field that differs is named by the assertion).
#[test]
fn web_plan_job_matches_the_desktop_job_field_by_field() {
    let web = web_job(3, (360, 180), 1);
    let desktop = desktop_job(3, (360, 180), 1);
    assert_eq!(web.basis.masts().is_none(), desktop.basis.masts().is_none());
    assert_eq!(web.camera, desktop.camera);
    assert_eq!(web.size, desktop.size);
    assert_eq!(web.selected_tier, desktop.selected_tier);
    assert_eq!(web.n_d.to_bits(), desktop.n_d.to_bits());
    assert_eq!(web.view_mode, desktop.view_mode);
    assert_eq!(web.generation, desktop.generation);
    assert_eq!(web.tint_preform, desktop.tint_preform);
    assert_eq!(web.enlarged_panel, desktop.enlarged_panel);
    assert_eq!(web.cut_steps, desktop.cut_steps);
    assert_eq!(web.cut_limit(), desktop.cut_limit());
    assert_eq!(web.design.tiers, desktop.design.tiers);
}

/// The two paths plan the same frame for the same inputs, and differ only where they are
/// meant to: the desktop's themed plan restyles the palette and nothing else.
///
/// Fails when the planner reads anything of the entry point (planes, facet tables, masts,
/// flags or the view of the frame differ), or when the theme changes more than the palette.
#[test]
fn both_paths_plan_the_same_frame_and_the_theme_changes_only_the_palette() {
    let web = build_planned_frame(web_job(0, (160, 120), -1));
    let desktop = build_planned_frame(desktop_job(0, (160, 120), -1));
    assert_eq!(web.planes, desktop.planes);
    assert_eq!(web.tools.len(), desktop.tools.len());
    assert_eq!(web.placements, desktop.placements);
    assert_eq!(web.preform_plane_count, desktop.preform_plane_count);
    assert_eq!(web.tables.labels, desktop.tables.labels);
    assert_eq!(web.tables.hover_text, desktop.tables.hover_text);
    assert_eq!(web.tables.numbering(), desktop.tables.numbering());
    assert_eq!(web.style.flagged, desktop.style.flagged);
    assert_eq!(web.style.selected, desktop.style.selected);
    assert_eq!(web.style.preform_facets, desktop.style.preform_facets);
    assert_eq!(web.held_over, desktop.held_over);
    assert_eq!(web.visible_tiers, desktop.visible_tiers);
    assert_eq!(
        web.solved.as_ref().map(Vec::len),
        desktop.solved.as_ref().map(Vec::len)
    );
    assert_eq!(
        (web.camera, web.size, web.view_mode, web.generation),
        (
            desktop.camera,
            desktop.size,
            desktop.view_mode,
            desktop.generation
        )
    );

    let themed = crate::preview::build_planned_frame_themed(desktop_job(0, (160, 120), -1), true);
    assert_eq!(themed.planes, desktop.planes, "the theme moves no plane");
    assert_eq!(themed.style.flagged, desktop.style.flagged);
    assert_eq!(themed.style.selected, desktop.style.selected);
    assert_eq!(
        themed.style.edge_color,
        SolidStyle::high_contrast().edge_color,
        "the desktop's theme is the high-contrast palette"
    );
    assert_ne!(
        themed.style.edge_color, desktop.style.edge_color,
        "the web's plain plan keeps the default palette"
    );
}

/// The diagram draws each facet's canonical tier code plus its index (`C2 96`), or the bare
/// code for a tier of one facet (`T`, `Culet`), never the tier's name. The diagram pins hash
/// these label pixels, so this test pins the text itself, read from the labels the diagram
/// style is built from (`FacetTables::labels` of the frame), not from the facet map.
///
/// Fails when a tier's code or the tooth spelling changes (tooth 0 is the tooth count).
#[test]
fn the_diagram_labels_are_the_canonical_tier_codes() {
    let mut pipeline = PreviewPipeline::new();
    let frame = replan(&mut pipeline, web_job(3, (360, 180), -1));
    assert!(
        frame.diagram.is_some(),
        "the Diagram view draws its diagram"
    );
    let design = pin_design();
    let solved = design.solve().expect("every tier is pinned");
    let masts = AlignedMasts::new(&design, &solved).expect("aligned");
    let map = crate::facet_map::FacetMap::from_design(&design, &masts);
    let labels = &pipeline.memory().tables().labels;
    assert!(Arc::ptr_eq(pipeline.memory().tables(), &frame.tables));
    let first_label = |tier: usize| labels[map.facets_of_tier(tier)[0] as usize].as_str();
    // `pin_design`'s tiers, in order: Table, Star, Crown Main, Upper Girdle, Girdle,
    // Pavilion Main, Lower Girdle, Culet.
    assert_eq!(first_label(0), "T");
    assert_eq!(first_label(1), "C1 6");
    // Tooth 0 is written as the tooth count, as on the index wheel.
    assert_eq!(first_label(2), "C2 96");
    assert_eq!(first_label(3), "C3 95");
    assert_eq!(first_label(4), "G1 96");
    assert_eq!(first_label(5), "P1 96");
    assert_eq!(first_label(6), "P2 95");
    assert_eq!(first_label(7), "Culet");
}
