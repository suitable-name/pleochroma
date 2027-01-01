//! Concave stones.
//!
//! The fixture is the pin design's planes with one hand-made cylinder groove across the
//! table, so this crate's tests need nothing from cut-core's tool resolver.

use super::*;
use crate::preview::test_pins::{PINNED_PLATFORM, assert_matches};

/// The pin design plus the concave tier the groove below stands for.
pub(super) fn concave_design() -> Design {
    let mut design = pin_design();
    design.concave_tiers.push(ConcaveTier {
        name: "Groove".to_string(),
        angle_deg: 10.0,
        indices: vec![0.0],
        instructions: String::new(),
        tool: ConcaveTool::Cylinder,
        tool_azimuth_deg: 90.0,
        displacement: [0.0, 0.0, 0.0],
        diameter_ratio: 0.25,
        tool_angle_deg: None,
        motion: ToolMotion::Reciprocating,
    });
    design.ensure_concave_tier_ids();
    design
}

/// The pin design's flat planes plus a cylinder along `z` cutting 0.19 into the table
/// (`y = 0.32`), as one placement of concave tier 0.
fn concave_fixture() -> StoneGeometryBuf {
    let planned = build_planned_frame(desktop_job(0, (64, 48), -1));
    StoneGeometryBuf {
        tools: vec![ToolPrimitive::cylinder(
            glam::Vec3::new(0.0, 0.25, 0.0),
            glam::Vec3::Z,
            0.12,
            2.0,
        )],
        placements: vec![(0, 0)],
        ..StoneGeometryBuf::from_halfspaces(&planned.planes)
    }
}

/// A camera above the stone, so the groove floor and walls face it.
fn concave_camera(yaw: f32, pitch: f32) -> CameraPose {
    CameraPose {
        roll: 0.0,
        pan: [0.0, 0.0],
        yaw,
        pitch,
        distance: 2.4,
    }
}

fn reproject(
    pipeline: &mut PreviewPipeline,
    geometry: &StoneGeometryBuf,
    camera: CameraPose,
    size: (u32, u32),
    view_mode: u8,
) -> crate::preview::RenderedFrame {
    pipeline
        .render(RedrawRequest::Reproject {
            geometry: Arc::new(geometry.clone()),
            stone_generation: 0,
            camera,
            size,
            view_mode: mode(view_mode),
            gear: Some(crate::preview::GearWheel::teeth_only(96, 0.0)),
            view_serial: ViewSerial::next(),
            overlay: None,
            echo: false,
        })
        .expect("a reproject always resolves")
}

/// `[solid image, solid pick, diagram image, diagram pick]` hashes of one frame.
fn frame_hashes(pipeline: &PreviewPipeline, frame: &crate::preview::RenderedFrame) -> [u64; 4] {
    let diagram = frame.diagram.as_ref();
    [
        fnv(pipeline.solid_rgba()),
        fnv_u32(frame.pick.pick()),
        diagram.map_or(0, |d| fnv(d.color())),
        diagram.map_or(0, |d| fnv_u32(d.pick())),
    ]
}

/// Golden hashes of [`concave_fixture`] per view in [`CONCAVE_VIEWS`], each `[solid image,
/// solid pick, diagram image, diagram pick]`. Like the planar pins they hold platform
/// math-library bits, so they are those of x86_64 Linux with glibc ([`PINNED_PLATFORM`]).
const CONCAVE_PINS: [[u64; 4]; 3] = [
    [0x6976_3f16_70fa_831d, 0x8228_5238_4839_9854, 0x0, 0x0],
    [
        0x0fef_85e8_61d9_fd25,
        0x0fef_85e8_61d9_fd25,
        0x0e82_9363_e67f_4f04,
        0xc012_c742_06bd_06ac,
    ],
    [
        0x326e_0739_b4ae_7325,
        0x326e_0739_b4ae_7325,
        0x6320_6b94_11d8_b43c,
        0xcab0_7184_1822_60ce,
    ],
];

/// The three standard views: Solid, the three-panel Diagram and a square Diagram
/// (a `Reproject` carries no enlarged-panel choice, so all three panels show).
const CONCAVE_VIEWS: [(u8, (u32, u32)); 3] = [(0, (160, 120)), (3, (360, 180)), (3, (240, 240))];

/// A cache hit draws what a cold build draws, the groove changes both the image and the
/// pick buffer, and on x86_64 Linux with glibc the frames are the pinned ones.
///
/// Fails when the cached mesh differs from a cold one, when the tools stop reaching the image
/// or the ids (each checked on its own: an image that changes while the pick buffer does not
/// would leave the groove unselectable), and on the pinned platform when a frame moved.
#[test]
fn concave_fixture_frames_are_pinned() {
    let stone = concave_fixture();
    let planar = StoneGeometryBuf::planes_only(stone.planes.clone());
    let camera = concave_camera(0.6, 1.0);
    let mut recorded = Vec::new();
    for (view_mode, size) in CONCAVE_VIEWS {
        // Path A: a long-lived pipeline, hit twice so the second frame is served from
        // the mesh cache.
        let mut pipeline = PreviewPipeline::new();
        let _ = reproject(&mut pipeline, &stone, camera, size, view_mode);
        let again = reproject(&mut pipeline, &stone, camera, size, view_mode);
        let hashes = frame_hashes(&pipeline, &again);
        // Path B: the same request on fresh worker state.
        let mut fresh = PreviewPipeline::new();
        let first = reproject(&mut fresh, &stone, camera, size, view_mode);
        assert_eq!(
            frame_hashes(&fresh, &first),
            hashes,
            "view {view_mode}: a cache hit must draw the same bytes as a cold build"
        );
        // The groove changes the image and the pick buffer, each on its own: the solid pair
        // in the solid view, the diagram pair in the Diagram view (which does not draw the
        // solid raster).
        let mut flat = PreviewPipeline::new();
        let flat_frame = reproject(&mut flat, &planar, camera, size, view_mode);
        let flat_hashes = frame_hashes(&flat, &flat_frame);
        let (image, pick) = if view_mode == 3 { (2, 3) } else { (0, 1) };
        assert_ne!(
            flat_hashes[image], hashes[image],
            "view {view_mode}: the groove must change the image"
        );
        assert_ne!(
            flat_hashes[pick], hashes[pick],
            "view {view_mode}: the groove must change the pick buffer"
        );
        // Compare the actual bytes above, including both unused buffers on cache hits.
        // For the historical pins only, sample the blank layers at viewport size.
        let mut pinned_frame = hashes;
        if view_mode == 3 {
            let blank = crate::preview::test_pins::diagram_solid_hashes(
                size,
                pipeline.solid_rgba(),
                &again.pick,
            );
            pinned_frame[..2].copy_from_slice(&blank);
        }
        recorded.push(pinned_frame);
    }
    let recorded: [[u64; 4]; 3] = recorded
        .try_into()
        .expect("one set of hashes per standard view");
    if PINNED_PLATFORM {
        assert_matches("the concave fixture", &CONCAVE_PINS, &recorded);
    }
}

#[test]
fn pick_buffer_ids_on_concave_fixture_resolve_to_tier_and_placement() {
    let design = concave_design();
    let solved = design.solve().expect("every tier is pinned");
    let stone = concave_fixture();
    let tool_id = stone.planes.len();
    let masts = pleochroma_cut_core::AlignedMasts::new(&design, &solved).expect("aligned");
    let map = FacetMap::from_design_with_tools(&design, &masts, &stone.placements);
    assert_eq!(map.facet_count(), tool_id + 1);

    let mut pipeline = PreviewPipeline::new();
    let frame = reproject(
        &mut pipeline,
        &stone,
        concave_camera(0.6, 1.0),
        (160, 120),
        0,
    );
    let mut seen_tool = false;
    let mut seen_flat = false;
    for y in 0..frame.pick.height() {
        for x in 0..frame.pick.width() {
            let Some(id) = frame.pick.facet_at(x, y) else {
                continue;
            };
            match map.kind_of(id as usize) {
                FacetKind::Concave { tier, placement } => {
                    assert_eq!((tier, placement), (0, 0));
                    assert_eq!(id as usize, tool_id);
                    seen_tool = true;
                }
                FacetKind::Flat => {
                    assert!((id as usize) < tool_id);
                    seen_flat = true;
                }
            }
        }
    }
    assert!(seen_tool, "the groove is visible from above");
    assert!(seen_flat);
    // The documented concave format (`facet_hover_text`): the tier's code and name, its angle,
    // the tool code, the block, the tool azimuth and the diameter ratio.
    let code = design.tier_codes().concave[0].code.clone();
    assert_eq!(
        map.hover_text(tool_id, 1.54),
        format!(
            "{code} (Groove)  ·  10.00°  ·  tool CYL  ·  Crown  ·  azimuth 90.00°  ·  \
             diameter 0.250"
        ),
        "a picked tool id reads as its tier code and name, angle, tool, block, azimuth and diameter"
    );
}

/// A planned frame of a design with concave tiers carries a concave-owner table parallel
/// to `facet_tier`: `Some(concave index)` for exactly the tool facets, `None` for flat ids,
/// while `facet_tier` itself still names no tier for a tool facet.
#[test]
fn planned_frame_carries_the_concave_owner_of_every_tool_facet() {
    let design = Design::concave_fixture();
    let n_d = design.effective_refractive_index();
    let job = PlanJob {
        design: Arc::new(design.clone()),
        basis: crate::preview::view::ReplanBasis::FullSolve,
        camera: PIN_CAMERA,
        size: (64, 48),
        selected_tier: None,
        n_d,
        view_mode: ViewMode::Diagram,
        view_serial: ViewSerial::next(),
        generation: 1,
        tint_preform: true,
        enlarged_panel: None,
        cut_steps: None,
    };
    let mut pipeline = PreviewPipeline::new();
    let frame = pipeline
        .replan(job)
        .expect("a planned request always resolves");
    let solved = design.solve().expect("the fixture solves");
    let masts = pleochroma_cut_core::AlignedMasts::new(&design, &solved).expect("aligned");
    let map = FacetMap::from_design_with_tools(&design, &masts, &frame.stone.placements);
    assert_eq!(frame.tables.facet_concave_tier.len(), map.facet_count());
    assert_eq!(frame.tables.facet_tier.len(), map.facet_count());
    let mut tool_facets = 0;
    for id in 0..map.facet_count() {
        match map.kind_of(id) {
            FacetKind::Concave { tier, .. } => {
                tool_facets += 1;
                assert_eq!(
                    frame.tables.facet_concave_tier[id],
                    Some(tier),
                    "facet {id}"
                );
                assert_eq!(
                    frame.tables.facet_tier[id], None,
                    "facet {id} has no flat tier"
                );
            }
            FacetKind::Flat => {
                assert_eq!(frame.tables.facet_concave_tier[id], None, "facet {id}");
                assert_eq!(frame.tables.facet_tier[id], map.tier_of(id), "facet {id}");
            }
        }
    }
    assert!(tool_facets > 0, "the fixture's tools are placed");
    assert!(
        frame.diagram.is_some(),
        "a Diagram-mode frame has its diagram"
    );
}

/// The widest background run that still reads as a crack between two facets.
const HAIRLINE_MAX: usize = 2;

/// The runs of background pixels of at most [`HAIRLINE_MAX`] pixels that have stone on both
/// sides in `line` (`true` is a pixel of the stone).
fn hairline_gaps(line: impl Iterator<Item = bool>) -> usize {
    let (mut gaps, mut seen_stone, mut run) = (0, false, 0_usize);
    for stone in line {
        if stone {
            if seen_stone && (1..=HAIRLINE_MAX).contains(&run) {
                gaps += 1;
            }
            seen_stone = true;
            run = 0;
        } else {
            run += 1;
        }
    }
    gaps
}

/// The gap counter finds a crack of one or two pixels between stone and nothing else: not
/// the background before or after the stone, not a wider notch.
#[test]
fn the_hairline_counter_finds_thin_cracks_inside_the_stone_only() {
    let line = |text: &str| hairline_gaps(text.chars().map(|c| c == '#'));
    assert_eq!(line("..##.##.."), 1, "a one-pixel crack");
    assert_eq!(line("..##..##.."), 1, "a two-pixel crack");
    assert_eq!(line("..##...##.."), 0, "three pixels are a notch");
    assert_eq!(line("##...."), 0, "the background after the stone");
    assert_eq!(line("...##"), 0, "the background before the stone");
    assert_eq!(line("#.#.#"), 2);
}

/// No row or column of a concave frame holds a crack of one or two background pixels between
/// stone pixels, seen from several poses.
///
/// Fails when facets stop sharing their edge pixels (a seam of background pixels between
/// two facets, along a row, a column or a diagonal, however long), which the former check of
/// isolated holes could not see.
#[test]
fn concave_raster_has_no_hairline_gaps() {
    let stone = concave_fixture();
    let mut pipeline = PreviewPipeline::new();
    for camera in [
        concave_camera(0.6, 1.0),
        concave_camera(2.2, 0.7),
        concave_camera(4.0, 1.3),
        PIN_CAMERA,
    ] {
        let frame = reproject(&mut pipeline, &stone, camera, (200, 150), 0);
        let (w, h) = (frame.pick.width() as usize, frame.pick.height() as usize);
        let at = |x: usize, y: usize| frame.pick.pick()[y * w + x] != 0;
        let in_rows: usize = (0..h)
            .map(|y| hairline_gaps((0..w).map(|x| at(x, y))))
            .sum();
        let in_columns: usize = (0..w)
            .map(|x| hairline_gaps((0..h).map(|y| at(x, y))))
            .sum();
        assert_eq!(
            (in_rows, in_columns),
            (0, 0),
            "cracks in the rows and columns of the pick buffer at {camera:?}"
        );
    }
}

/// A `Reproject` whose tools differ is another stone: the remembered style loses what
/// belonged to the old one (the tint, the highlight, the facet tables, the generation) and
/// keeps the palette, and the stone held is the new one, tools included.
///
/// Fails when a tools-only change is read as the same stone (the old selection tint and
/// the old names would then be drawn on the grooved stone).
#[test]
fn a_reproject_with_different_tools_resets_the_remembered_style() {
    let stone = concave_fixture();
    let planar = StoneGeometryBuf::planes_only(stone.planes.clone());
    let camera = concave_camera(0.6, 1.0);
    let mut pipeline = PreviewPipeline::new();
    // Planned with a theme that is NOT the default palette, so a lost palette shows.
    let themed = crate::preview::build_planned_frame_themed(desktop_job(0, (64, 48), -1), true);
    pipeline.render_planned(themed).expect("rendered");
    pipeline
        .update_overlay(FacetOverlay {
            hovered: Some(1),
            ..FacetOverlay::default()
        })
        .expect("an overlay after a frame resolves");
    let palette = pipeline.memory().style().edge_color;
    assert_ne!(
        palette,
        crate::raster::SolidStyle::default().edge_color,
        "the premise: the themed palette is not the default one"
    );
    assert!(pipeline.memory().style().selected.iter().any(|&on| on));
    assert!(pipeline.memory().tables().facet_count() > 0);
    assert_eq!(
        pipeline.memory().generation(),
        3,
        "the premise: a plan was drawn"
    );

    let _ = reproject(&mut pipeline, &stone, camera, (64, 48), 0);
    assert_eq!(pipeline.memory().geometry().map(|s| &**s), Some(&stone));
    let style = pipeline.memory().style();
    assert!(style.selected.is_empty(), "the old tier tint is gone");
    assert_eq!(style.hovered, None, "the old highlight is gone");
    assert_eq!(style.edge_color, palette, "the palette stays");
    assert_eq!(pipeline.memory().tables().facet_count(), 0);
    assert_eq!(pipeline.memory().generation(), 0);

    let _ = reproject(&mut pipeline, &planar, camera, (64, 48), 0);
    assert!(
        pipeline
            .memory()
            .geometry()
            .is_some_and(|s| s.tools.is_empty()),
        "a planar stone forgets the earlier tools"
    );
    assert_eq!(pipeline.memory().geometry().map(|s| &**s), Some(&planar));
}
