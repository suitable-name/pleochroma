//! Byte-identity pins for the solid renderer and the 2D diagram.
//!
//! Every test hashes (FNV-1a, as `mesh_cache::hash_planes` does) the RGBA, depth and pick
//! buffers that `raster::SolidRasterizer` and `diagram2d::render_diagram` produce for a fixed
//! design, camera pose, size and style, plus the build output of
//! `facet_map::FacetMap::from_design`, read back through its public accessors (this crate
//! cannot reach its `pub(crate)` fields). Only public API is used, so the pins hold whichever
//! crate the modules live in.
//!
//! Three fixed designs:
//! - **CrackOtto-Step** (`pleochroma-cut-core`'s 103-tier probe fixture): the full
//!   pipeline (`Design::solve` -> `planes_from_solved` -> `build_solid_mesh` ->
//!   `MeshCache`/`SolidRasterizer` -> `diagram2d` -> `FacetMap::from_design`).
//! - **RBC-445** (`StandardGemCuts::standard_round_brilliant`): raw planes, no
//!   `Design`, exercised through the rasterizer and the diagram renderer (which
//!   only needs a `SolidMesh`, not a `Design`).
//! - **Box**: a minimal 6-plane cube, the cheapest possible closed solid, exercised
//!   through the rasterizer only.

use glam::Vec3;
use pleochroma::{
    geometry::{
        cuts::StandardGemCuts,
        stone_metrics::{SolidStatus, build_solid_mesh},
    },
    optics::raytracer::Camera,
};
use pleochroma_cut::gui::solid_preview::{
    diagram2d::{self, DiagramConfig, DiagramStyle, PanelKind},
    facet_map::FacetMap,
    mesh_cache::MeshCache,
    raster::{SolidRasterizer, SolidStyle},
};
use pleochroma_cut_core::{Design, PreformSpec};
use pleochroma_solid::preview::test_pins::{PINNED_PLATFORM, report_linux_pin_reached};

/// FNV-1a over raw bytes, the same `mesh_cache::fnv1a_64` that `hash_planes` uses. Bit
/// patterns are hashed, not `std::hash::Hash`, so the pins are as deterministic as the cache key.
fn fnv1a(bytes: &[u8]) -> u64 {
    pleochroma_cut::gui::solid_preview::mesh_cache::fnv1a_64(bytes.iter().copied())
}

/// Folds ordered sub-hashes into a single frame or pipeline pin.
fn combine(hashes: &[u64]) -> u64 {
    let bytes: Vec<u8> = hashes.iter().flat_map(|h| h.to_le_bytes()).collect();
    fnv1a(&bytes)
}

fn hash_f32_slice(values: &[f32]) -> u64 {
    let bytes: Vec<u8> = values
        .iter()
        .flat_map(|v| v.to_bits().to_le_bytes())
        .collect();
    fnv1a(&bytes)
}

fn hash_u32_slice(values: &[u32]) -> u64 {
    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
    fnv1a(&bytes)
}

/// The hashes of a raster frame's components: color (which holds the drawn text), depth and
/// pick (the facet identities).
fn raster_parts(color: &[u8], depth: &[f32], pick: &[u32]) -> [u64; 3] {
    [fnv1a(color), hash_f32_slice(depth), hash_u32_slice(pick)]
}

/// A [`SolidRasterizer`] frame's RGBA + depth + pick buffers, combined into one hash.
fn hash_rasterizer(fixture: &str, frame: &str, r: &SolidRasterizer) -> u64 {
    let [rgba, depth, pick] = raster_parts(r.color(), r.depth(), r.pick());
    let combined = combine(&[rgba, depth, pick]);
    println!(
        "PIN {fixture} {frame}: aggregate={combined:#018x}, RGBA={rgba:#018x}, \
         depth={depth:#018x}, pick={pick:#018x}"
    );
    combined
}

/// The per-pixel readback of a [`diagram2d::DiagramFrame`]: pick, panel and tooth, 0 where
/// there is none. `pick_at`, `panel_at` and `tooth_at` are the only way an external crate reads
/// those buffers (see the module doc).
fn diagram_readback(frame: &diagram2d::DiagramFrame) -> [Vec<u32>; 3] {
    let (width, height) = (frame.width(), frame.height());
    let mut pick = Vec::with_capacity((width * height) as usize);
    let mut panel = Vec::with_capacity((width * height) as usize);
    let mut tooth = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            pick.push(frame.pick_at(x, y).map_or(0, |v| v + 1));
            panel.push(match frame.panel_at(x, y) {
                None => 0u32,
                Some(PanelKind::Crown) => 1,
                Some(PanelKind::Pavilion) => 2,
                Some(PanelKind::Profile) => 3,
            });
            tooth.push(frame.tooth_at(x, y).map_or(0, |v| v + 1));
        }
    }
    [pick, panel, tooth]
}

/// The hashes of a diagram frame's components: color, pick, panel and tooth.
fn diagram_parts(color: &[u8], [pick, panel, tooth]: &[Vec<u32>; 3]) -> [u64; 4] {
    [
        fnv1a(color),
        hash_u32_slice(pick),
        hash_u32_slice(panel),
        hash_u32_slice(tooth),
    ]
}

/// A [`diagram2d::DiagramFrame`]'s color and readback, combined into one hash.
fn hash_diagram_frame(fixture: &str, panel_name: &str, frame: &diagram2d::DiagramFrame) -> u64 {
    let [rgba, pick, panel, tooth] = diagram_parts(frame.color(), &diagram_readback(frame));
    let combined = combine(&[rgba, pick, panel, tooth]);
    println!(
        "PIN {fixture} {panel_name}: aggregate={combined:#018x}, RGBA={rgba:#018x}, \
         pick={pick:#018x}, panel={panel:#018x}, tooth={tooth:#018x}"
    );
    combined
}

fn closed_mesh(planes: &[(Vec3, f32)]) -> pleochroma::geometry::stone_metrics::SolidMesh {
    let widened: Vec<(glam::DVec3, f64)> = planes
        .iter()
        .map(|&(n, m)| {
            (
                glam::DVec3::new(f64::from(n.x), f64::from(n.y), f64::from(n.z)),
                f64::from(m),
            )
        })
        .collect();
    match build_solid_mesh(&widened) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("fixture must close: {other:?}"),
    }
}

fn rbc_planes() -> Vec<(Vec3, f32)> {
    StandardGemCuts::standard_round_brilliant()
        .into_iter()
        .map(|plane| (Vec3::from(plane.normal), -plane.d))
        .collect()
}

fn box_planes() -> Vec<(Vec3, f32)> {
    vec![
        (Vec3::X, 1.0),
        (Vec3::NEG_X, 1.0),
        (Vec3::Y, 0.6),
        (Vec3::NEG_Y, 0.6),
        (Vec3::Z, 1.0),
        (Vec3::NEG_Z, 1.0),
    ]
}

/// `pleochroma-cut-core`'s "CrackOtto-Step" fixture (PC 05.115, 103 tiers), built as a real
/// [`Design`]. The first tier of each crown, pavilion and girdle block without a scale
/// reference is given one, so the design solves. The design comes from the library
/// (`pleochroma_vault::test_designs`); `None` when the library or the design is missing.
fn crackotto_step_design() -> Option<Design> {
    let text = pleochroma_vault::test_designs::asc(
        pleochroma_vault::test_designs::TestDesign::CrackOttoStep,
    )?;
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("fixture must parse");
    Some(Design::from_asc_schedule_with_meets(
        PreformSpec::block(2.0, 1.0, 2.0),
        &schedule,
    ))
}

fn pin_camera() -> Camera {
    Camera::new(0.6, 0.35, 3.0, 42.0).expect("a fixed pose is a valid camera")
}

/// The FNV-1a hash of a facet map: its facet and preform-plane counts, then per facet its tier
/// (`u64::MAX` for none), its index on the gear and its label.
fn hash_facet_map(facet_map: &FacetMap) -> u64 {
    let mut bytes: Vec<u8> = Vec::new();
    bytes.extend_from_slice(&(facet_map.facet_count() as u64).to_le_bytes());
    bytes.extend_from_slice(&(facet_map.preform_plane_count() as u64).to_le_bytes());
    for facet_id in 0..facet_map.facet_count() {
        bytes.extend_from_slice(
            &facet_map
                .tier_of(facet_id)
                .map_or(u64::MAX, |t| t as u64)
                .to_le_bytes(),
        );
        bytes.extend_from_slice(
            &facet_map
                .index_on_gear(facet_id)
                .map_or(u64::MAX, f64::to_bits)
                .to_le_bytes(),
        );
        bytes.extend_from_slice(facet_map.facet_label(facet_id).as_bytes());
    }
    fnv1a(&bytes)
}

const PIN_WIDTH: u32 = 200;
const PIN_HEIGHT: u32 = 150;

// Recorded on x86_64 Linux with glibc and compared there only (`PINNED_PLATFORM`,
// `scripts/run_pins.sh`): the frames hold bits of the platform's math library. Everything else
// these tests check runs on every platform. A failed pin prints the computed values.
const BOX_RASTER: u64 = 0x6929_2567_ba59_fc80;
const RBC_RASTER: u64 = 0xa3df_4387_6e42_95d0;
const RBC_DIAGRAM: u64 = 0x16e1_27a6_fb11_c574;
const CRACKOTTO: [u64; 5] = [
    0x10b4_5583_3680_22e3,
    0x10b4_5583_3680_22e3,
    0x6245_f197_a29e_242f,
    0x594b_965c_df7d_f9c4,
    0x30ee_f8ae_069c_43b4,
];

const CRACKOTTO_FRAMES: [&str; 5] = [
    "ordinary raster",
    "prepared raster",
    "three-panel diagram",
    "pavilion diagram",
    "facet map",
];

fn frame_pin_problems(expected: &[(&str, u64)], actual: &[(&str, u64)]) -> Vec<String> {
    let mut problems = Vec::new();
    for &(frame, pinned) in expected {
        let mut found = actual.iter().filter(|(name, _)| *name == frame);
        match (found.next(), found.next()) {
            (None, _) => problems.push(format!("{frame}: missing frame")),
            (Some(_), Some(_)) => problems.push(format!("{frame}: duplicate frame")),
            (Some(&(_, observed)), None) if observed != pinned => {
                problems.push(format!("{frame}: pinned {pinned:#018x}, observed {observed:#018x}"));
            }
            (Some(_), None) => {}
        }
    }
    for &(frame, _) in actual {
        if !expected.iter().any(|&(name, _)| name == frame) {
            problems.push(format!("{frame}: unexpected frame"));
        }
    }
    problems
}

fn assert_linux_frames(fixture: &str, expected: &[(&str, u64)], actual: &[(&str, u64)]) {
    let problems = frame_pin_problems(expected, actual);
    for &(name, digest) in expected {
        println!("PIN {fixture} {name}: x86_64-unknown-linux-gnu reference={digest:#018x}");
    }
    assert!(problems.is_empty(), "{fixture}: {}", problems.join("; "));
}

/// Exercise the same frame checks on a complete real capture and isolated faults in that capture.
fn assert_frame_observation_controls(actual: &[(&str, u64)]) {
    assert_eq!(frame_pin_problems(actual, actual), [] as [String; 0]);
    let pavilion = actual
        .iter()
        .position(|&(name, _)| name == "pavilion diagram")
        .expect("the full CrackOtto capture has a pavilion diagram");
    let frame = actual[pavilion];

    let mut changed = actual.to_vec();
    changed[pavilion].1 ^= 1;
    assert_eq!(
        frame_pin_problems(actual, &changed),
        [format!("{}: pinned {:#018x}, observed {:#018x}", frame.0, frame.1, changed[pavilion].1)]
    );
    changed[pavilion] = frame;

    changed.push(frame);
    assert_eq!(frame_pin_problems(actual, &changed), ["pavilion diagram: duplicate frame"]);

    changed[actual.len()].0 = "extra diagram";
    assert_eq!(frame_pin_problems(actual, &changed), ["extra diagram: unexpected frame"]);

    changed.truncate(actual.len());
    changed.remove(pavilion);
    assert_eq!(frame_pin_problems(actual, &changed), ["pavilion diagram: missing frame"]);
}

/// Check the actual buffers independently of their hashes. Depth comparison preserves signed
/// zero and the background sentinel.
fn assert_raster_parity(fixture: &str, plain: &SolidRasterizer, prepared: &SolidRasterizer) {
    let (a, b) = (plain.color(), prepared.color());
    assert_eq!(a.len(), b.len(), "{fixture}: RGBA byte count");
    if let Some(byte) = a.iter().zip(b).position(|(a, b)| a != b) {
        let channel = ["red", "green", "blue", "alpha"][byte % 4];
        panic!(
            "{fixture}: RGBA pixel {} {channel}: ordinary {}, prepared {}",
            byte / 4, a[byte], b[byte]
        );
    }

    let (a, b) = (plain.pick(), prepared.pick());
    assert_eq!(a.len(), b.len(), "{fixture}: pick count");
    if let Some(pixel) = a.iter().zip(b).position(|(a, b)| a != b) {
        panic!("{fixture}: pick pixel {pixel}: ordinary {}, prepared {}", a[pixel], b[pixel]);
    }

    assert_eq!(plain.depth().len(), prepared.depth().len(), "{fixture}: depth count");
    for (pixel, (a, b)) in plain.depth().iter().zip(prepared.depth()).enumerate() {
        assert_eq!(
            a.to_bits(),
            b.to_bits(),
            "{fixture}: depth pixel {pixel}: ordinary {:#010x}, prepared {:#010x}",
            a.to_bits(),
            b.to_bits()
        );
    }
}

/// A changed glyph moves the color component alone and a depth error the depth component alone,
/// so a moved frame pin can be traced to its component. Fails when two components share a hash or
/// one is left out.
#[test]
fn a_changed_glyph_and_a_depth_error_each_move_only_their_component() {
    let mesh = closed_mesh(&box_planes());
    let camera = Camera::new(0.4, 0.3, 8.0, 40.0).expect("a fixed pose is a valid camera");
    // The orientation marker labels its tick with the tooth count: "0" or "96".
    let render = |gear_teeth| {
        let style = SolidStyle {
            gear_teeth,
            ..SolidStyle::default()
        };
        let mut frame = SolidRasterizer::try_new(PIN_WIDTH, PIN_HEIGHT).expect("a pin frame size");
        frame
            .try_render(&mesh, &camera, &style)
            .expect("the pin mesh numbers its facets");
        frame
    };
    let plain = render(0);
    let relabelled = render(96);
    let [color, depth, pick] = raster_parts(plain.color(), plain.depth(), plain.pick());
    let [new_color, new_depth, new_pick] =
        raster_parts(relabelled.color(), relabelled.depth(), relabelled.pick());
    assert_ne!(color, new_color, "the changed tick label");
    assert_eq!((depth, pick), (new_depth, new_pick));

    let mut nudged = plain.depth().to_vec();
    nudged[0] = f32::from_bits(nudged[0].to_bits() ^ 1);
    let [same_color, moved_depth, same_pick] = raster_parts(plain.color(), &nudged, plain.pick());
    assert_ne!(depth, moved_depth, "one depth bit");
    assert_eq!((color, pick), (same_color, same_pick));
}

/// Exchanges the first value of `values` with the first one that differs from it.
fn swap_two_ids(values: &mut [u32]) {
    let other = values
        .iter()
        .position(|&id| id != values[0])
        .expect("two different ids");
    values.swap(0, other);
}

/// Two exchanged ids keep every count, so only their place can show them. Fails when a buffer is
/// left out of the components or hashed without its order.
#[test]
fn swapped_ids_move_only_the_component_they_are_in() {
    let mesh = closed_mesh(&rbc_planes());
    let mut raster = SolidRasterizer::try_new(PIN_WIDTH, PIN_HEIGHT).expect("a pin frame size");
    raster
        .try_render(&mesh, &pin_camera(), &SolidStyle::default())
        .expect("the pin mesh numbers its facets");
    let plain = raster_parts(raster.color(), raster.depth(), raster.pick());
    let mut pick = raster.pick().to_vec();
    swap_two_ids(&mut pick);
    let swapped = raster_parts(raster.color(), raster.depth(), &pick);
    assert_eq!([0, 1, 2].map(|at| plain[at] != swapped[at]), [false, false, true]);

    let config = DiagramConfig {
        width: PIN_WIDTH,
        height: PIN_HEIGHT,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 8,
        mirror: false,
    };
    let frame = diagram2d::try_render_diagram(&mesh, &config, &DiagramStyle::default())
        .expect("the pin frame is drawn");
    let readback = diagram_readback(&frame);
    let plain = diagram_parts(frame.color(), &readback);
    for buffer in 0..readback.len() {
        let mut changed = readback.clone();
        swap_two_ids(&mut changed[buffer]);
        let swapped = diagram_parts(frame.color(), &changed);
        // The color comes first among the parts, so buffer `n` is part `n + 1`.
        assert_eq!(
            [0, 1, 2, 3].map(|at| plain[at] != swapped[at]),
            [0, 1, 2, 3].map(|at| at == buffer + 1),
            "buffer {buffer}"
        );
    }
}

#[test]
fn solid_identity_pin_crackotto_step_full_pipeline() {
    const FIXTURE: &str = "CrackOtto-Step (103 tiers)";
    // The library helper has already reported the skip.
    let Some(design) = crackotto_step_design() else { return };
    assert_eq!(
        design.tiers.len(),
        103,
        "fixture must have its real tier count"
    );
    let solved = design.solve().expect("fixture must solve");
    let planes_f64 = design.planes_from_solved(&solved);
    let planes: Vec<(Vec3, f32)> = planes_f64
        .into_iter()
        .map(|(n, m)| (n.as_vec3(), pleochroma::cast::f64_to_f32(m)))
        .collect();

    let mut cache = MeshCache::default();
    let prepared = cache.get_or_build(&planes).expect("must close");
    let style = SolidStyle::default();

    let mut plain = SolidRasterizer::try_new(PIN_WIDTH, PIN_HEIGHT).expect("a pin frame size");
    plain
        .try_render(&prepared.mesh, &pin_camera(), &style)
        .expect("the pin mesh numbers its facets");
    let plain_hash = hash_rasterizer(FIXTURE, "ordinary raster", &plain);

    let mut fast = SolidRasterizer::try_new(PIN_WIDTH, PIN_HEIGHT).expect("a pin frame size");
    fast.render_prepared(prepared, &pin_camera(), &style);
    assert_raster_parity(FIXTURE, &plain, &fast);
    let prepared_hash = hash_rasterizer(FIXTURE, "prepared raster", &fast);

    let diagram_config = DiagramConfig {
        width: PIN_WIDTH,
        height: PIN_HEIGHT,
        gear_teeth: design.meta.gear_teeth_abs(),
        gear_index_offset: design.meta.gear_index_offset,
        symmetry_order: design.meta.symmetry_order,
        mirror: design.meta.mirror,
    };
    let diagram_style = DiagramStyle::default();
    let three_panel =
        diagram2d::try_render_diagram(&prepared.mesh, &diagram_config, &diagram_style)
            .expect("the pin frame is drawn");
    let three_panel_hash = hash_diagram_frame(FIXTURE, "three-panel diagram", &three_panel);
    let single_panel = diagram2d::try_render_diagram_single_panel(
        &prepared.mesh,
        &diagram_config,
        &diagram_style,
        PanelKind::Pavilion,
    )
    .expect("the pin frame is drawn");
    let single_panel_hash = hash_diagram_frame(FIXTURE, "pavilion diagram", &single_panel);

    let masts = pleochroma_cut_core::AlignedMasts::new(&design, &solved).expect("aligned");
    let facet_map = FacetMap::from_design(&design, &masts);
    let facet_map_hash = hash_facet_map(&facet_map);

    println!("PIN {FIXTURE} facet map: aggregate={facet_map_hash:#018x}");
    let observed = [
        plain_hash,
        prepared_hash,
        three_panel_hash,
        single_panel_hash,
        facet_map_hash,
    ];
    let actual = std::array::from_fn::<_, 5, _>(|i| (CRACKOTTO_FRAMES[i], observed[i]));
    let expected = std::array::from_fn::<_, 5, _>(|i| (CRACKOTTO_FRAMES[i], CRACKOTTO[i]));

    assert_frame_observation_controls(&actual);

    if PINNED_PLATFORM && facet_map_hash != CRACKOTTO[4] {
        let labels: Vec<_> = (0..facet_map.facet_count())
            .map(|facet_id| {
                format!(
                    "{}:{}@{:?}",
                    facet_map.tier_of(facet_id).map_or(u64::MAX, |t| t as u64),
                    facet_map.facet_label(facet_id),
                    facet_map.index_on_gear(facet_id)
                )
            })
            .collect();
        println!(
            "PIN {FIXTURE} facet map: {} facets, {} preform planes; tier:label@index: {}",
            facet_map.facet_count(),
            facet_map.preform_plane_count(),
            labels.join(" ")
        );
    }
    if PINNED_PLATFORM {
        assert_linux_frames(FIXTURE, &expected, &actual);
        report_linux_pin_reached();
    }
}

#[test]
fn solid_identity_pin_rbc_445() {
    const FIXTURE: &str = "RBC-445";
    let planes = rbc_planes();
    let mesh = closed_mesh(&planes);
    let style = SolidStyle::default();

    let mut cache = MeshCache::default();
    let prepared = cache.get_or_build(&planes).expect("RBC-445 must close");

    let mut plain = SolidRasterizer::try_new(PIN_WIDTH, PIN_HEIGHT).expect("a pin frame size");
    plain
        .try_render(&mesh, &pin_camera(), &style)
        .expect("the pin mesh numbers its facets");
    let plain_hash = hash_rasterizer(FIXTURE, "ordinary raster", &plain);

    let mut fast = SolidRasterizer::try_new(PIN_WIDTH, PIN_HEIGHT).expect("a pin frame size");
    fast.render_prepared(prepared, &pin_camera(), &style);
    assert_raster_parity(FIXTURE, &plain, &fast);
    let prepared_hash = hash_rasterizer(FIXTURE, "prepared raster", &fast);

    let diagram_config = DiagramConfig {
        width: PIN_WIDTH,
        height: PIN_HEIGHT,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 8,
        mirror: false,
    };
    let diagram_style = DiagramStyle::default();
    let three_panel = diagram2d::try_render_diagram(&mesh, &diagram_config, &diagram_style)
        .expect("the pin frame is drawn");
    let three_panel_hash = hash_diagram_frame(FIXTURE, "three-panel diagram", &three_panel);

    let expected = [
        ("ordinary raster", RBC_RASTER),
        ("prepared raster", RBC_RASTER),
        ("three-panel diagram", RBC_DIAGRAM),
    ];
    let actual = [
        ("ordinary raster", plain_hash),
        ("prepared raster", prepared_hash),
        ("three-panel diagram", three_panel_hash),
    ];
    if PINNED_PLATFORM {
        assert_linux_frames(FIXTURE, &expected, &actual);
        report_linux_pin_reached();
    }
}

#[test]
fn solid_identity_pin_box() {
    const FIXTURE: &str = "Box";
    let planes = box_planes();
    let mesh = closed_mesh(&planes);
    let style = SolidStyle::default();
    let camera = Camera::new(0.4, 0.3, 4.0, 40.0).expect("a fixed pose is a valid camera");

    let mut plain = SolidRasterizer::try_new(PIN_WIDTH, PIN_HEIGHT).expect("a pin frame size");
    plain
        .try_render(&mesh, &camera, &style)
        .expect("the pin mesh numbers its facets");
    let plain_hash = hash_rasterizer(FIXTURE, "ordinary raster", &plain);

    let mut cache = MeshCache::default();
    let prepared = cache.get_or_build(&planes).expect("box must close");
    let mut fast = SolidRasterizer::try_new(PIN_WIDTH, PIN_HEIGHT).expect("a pin frame size");
    fast.render_prepared(prepared, &camera, &style);
    assert_raster_parity(FIXTURE, &plain, &fast);
    let prepared_hash = hash_rasterizer(FIXTURE, "prepared raster", &fast);

    let expected = [("ordinary raster", BOX_RASTER), ("prepared raster", BOX_RASTER)];
    let actual = [("ordinary raster", plain_hash), ("prepared raster", prepared_hash)];
    if PINNED_PLATFORM {
        assert_linux_frames(FIXTURE, &expected, &actual);
        report_linux_pin_reached();
    }
}
