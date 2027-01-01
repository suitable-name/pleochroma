//! A camera ray that misses the stone: the primary intersection is
//! made once, a miss is one direct-view record with no tree traced at any dispersion, a hit gives
//! its hit to every tree of the position, and an all-miss pixel stores nothing.

use super::{
    BuildSettings, CacheOptions, PathCacheFrame,
    build::{Covered, DISPERSION_GATE_BG, TREES_TRACED, TraceKit, per_bin_records},
    layout::{HEADER_WORDS, TileCache},
    positions::{PositionData, build_pixel},
    record::{COMB_LEN, ExitRecord},
    tests_support::{MAX_BOUNCES, Rig, SIZE, dispersive_glass, glass},
};
use crate::{
    geometry::{cuts::StandardGemCuts, tool::PreparedTools},
    optics::{
        materials::GemMaterial,
        raytracer::{
            Camera, Ray, intersect_stone::intersect_stone_soa_side, transport::PreparedMaterial,
        },
    },
    renderer::{
        frame_scene::{FrameScene, StoneExtras},
        whitted::CUTOFF,
    },
};

/// The three dispersion settings of the cache: none, below the gate (neighbour trees), above it
/// (every branch per bin).
fn materials() -> Vec<(&'static str, GemMaterial)> {
    vec![
        ("no dispersion", glass()),
        (
            "below the gate",
            GemMaterial::by_name("Sapphire").expect("a built-in material"),
        ),
        ("above the gate", dispersive_glass()),
    ]
}

/// The standard brilliant seen from a camera moved far to the side: no ray meets the stone.
fn missing_rig(material: GemMaterial) -> Rig {
    let mut camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    camera.origin.x += 64.0;
    Rig::new(
        StandardGemCuts::standard_round_brilliant(),
        material,
        camera,
    )
}

fn kit_of<'a>(rig: &'a Rig, prepared: &PreparedMaterial<'a>) -> TraceKit<'a, 'a> {
    TraceKit::new(
        &rig.planes,
        &rig.soa,
        prepared,
        (MAX_BOUNCES, CUTOFF),
        DISPERSION_GATE_BG,
    )
    .expect("a material the cache traces")
}

fn hits(rig: &Rig, ray: Ray) -> bool {
    intersect_stone_soa_side(ray, &rig.soa, rig.planes.len(), PreparedTools::none()).is_some()
}

/// On an all-miss frame no tree is traced, no position is stored and the tile is the empty
/// tile of its size, for every dispersion setting. Fails when eight hero trees are traced per
/// position of a gated stone, or eight direct records are stored per pixel.
#[test]
fn an_all_miss_frame_traces_no_tree_and_stores_nothing() {
    for (name, material) in materials() {
        let rig = missing_rig(material);
        let scene: FrameScene<'_> = rig.scene(SIZE, MAX_BOUNCES);
        let prepared = PreparedMaterial::new(&rig.material);
        let kit = kit_of(&rig, &prepared);
        let settings = BuildSettings::default();
        let before = TREES_TRACED.with(std::cell::Cell::get);
        for y in 0..SIZE {
            for x in 0..SIZE {
                assert!(
                    build_pixel(&kit, &scene, (x, y), &settings).is_empty(),
                    "{name}: ({x}, {y})"
                );
            }
        }
        assert_eq!(
            TREES_TRACED.with(std::cell::Cell::get),
            before,
            "{name}: a tree was traced"
        );

        let frame = PathCacheFrame::new(
            &scene,
            &rig.soa,
            StoneExtras::plain(),
            CacheOptions::default(),
        )
        .expect("eligible");
        let tile: &TileCache = frame.tile(0).expect("the only tile");
        let header = tile.header();
        assert_eq!(
            (header.position_count, header.record_count),
            (0, 0),
            "{name}: stored exits"
        );
        let pixels = (SIZE * SIZE) as usize;
        assert_eq!(
            tile.byte_len(),
            (HEADER_WORDS + pixels + 2) * 4,
            "{name}: serialized bytes"
        );
    }
}

/// The size estimate counts no stone pixel, position or record on an all-miss frame at any
/// dispersion (a gated stone must not count eight records per probed pixel).
#[test]
fn the_size_estimate_of_an_all_miss_frame_is_empty() {
    for (name, material) in materials() {
        let rig = missing_rig(material);
        let scene = rig.scene(SIZE, MAX_BOUNCES);
        let prepared = PreparedMaterial::new(&rig.material);
        let measured = super::estimate::measure_prepass(
            &scene,
            &prepared,
            &rig.soa,
            &BuildSettings::default(),
        )
        .expect("a material the cache traces");
        assert!(measured.pixels > 0, "{name}");
        assert_eq!(
            (measured.stone_pixels, measured.positions, measured.records),
            (0, 0, 0),
            "{name}"
        );
    }
}

/// One miss ray is one direct-view record, no residual and signature 0, for every setting.
#[test]
fn a_missing_ray_is_one_direct_record() {
    for (name, material) in materials() {
        let rig = missing_rig(material);
        let prepared = PreparedMaterial::new(&rig.material);
        let kit = kit_of(&rig, &prepared);
        let ray = rig
            .camera
            .generate_ray(8.0, 8.0, SIZE as f32, SIZE as f32, 0.0, 0.0);
        assert!(!hits(&rig, ray), "{name}: the premise");
        let output = kit.position(ray);
        assert_eq!(output.records.len(), 1, "{name}");
        assert!(output.records[0].is_direct(), "{name}");
        assert_eq!((output.residual, output.signature), (0.0, 0), "{name}");
        let position = PositionData {
            records: output.records,
            residual: 0.0,
            signature: 0,
        };
        assert!(position.is_direct(), "{name}");
    }
}

/// The eight per-bin direct records older builds stored for a miss of a gated stone are
/// still recognized as a direct position, and a position of a hit is not.
#[test]
fn a_legacy_all_direct_per_bin_set_is_a_direct_position() {
    let rig = missing_rig(dispersive_glass());
    let prepared = PreparedMaterial::new(&rig.material);
    let kit = kit_of(&rig, &prepared);
    let ray = rig
        .camera
        .generate_ray(8.0, 8.0, SIZE as f32, SIZE as f32, 0.0, 0.0);
    let mut legacy = Vec::new();
    for hero in 0..COMB_LEN {
        per_bin_records(&kit.trace(ray, hero), hero, Covered::default(), &mut legacy);
    }
    assert_eq!(
        legacy.len(),
        COMB_LEN,
        "the old shape: one per-bin record per hero"
    );
    let legacy = PositionData {
        records: legacy,
        residual: 0.0,
        signature: 0,
    };
    assert!(legacy.is_direct());

    let hit_rig = Rig::brilliant(dispersive_glass());
    let hit_prepared = PreparedMaterial::new(&hit_rig.material);
    let hit_kit = kit_of(&hit_rig, &hit_prepared);
    let centre = hit_rig
        .camera
        .generate_ray(8.0, 8.0, SIZE as f32, SIZE as f32, 0.0, 0.0);
    let output = hit_kit.position(centre);
    let hit = PositionData {
        records: output.records,
        residual: output.residual,
        signature: output.signature,
    };
    assert!(!hit.is_direct());
}

/// Controls: a gated hit ray gives exactly the records of the eight independently traced
/// hero trees (the shared primary hit changes nothing), also with a truncated path (one bounce);
/// a ray just inside the silhouette is a hit and one just outside is one direct record.
#[test]
fn a_hit_reuses_its_primary_hit_without_changing_the_records() {
    let rig = Rig::brilliant(dispersive_glass());
    let ray = rig
        .camera
        .generate_ray(8.0, 8.0, SIZE as f32, SIZE as f32, 0.0, 0.0);
    assert!(hits(&rig, ray), "the premise");
    for bounces in [1, MAX_BOUNCES] {
        let prepared = PreparedMaterial::new(&rig.material);
        let kit = TraceKit::new(
            &rig.planes,
            &rig.soa,
            &prepared,
            (bounces, CUTOFF),
            DISPERSION_GATE_BG,
        )
        .expect("traceable");
        assert!(kit.all_per_bin());
        let mut expected: Vec<ExitRecord> = Vec::new();
        for hero in 0..COMB_LEN {
            per_bin_records(
                &kit.trace(ray, hero),
                hero,
                Covered::default(),
                &mut expected,
            );
        }
        let actual = kit.position(ray).records;
        assert_eq!(
            bytemuck::cast_slice::<ExitRecord, u8>(&actual),
            bytemuck::cast_slice::<ExitRecord, u8>(&expected),
            "{bounces} bounces"
        );
    }

    let prepared = PreparedMaterial::new(&rig.material);
    let kit = kit_of(&rig, &prepared);
    let outside = rig
        .camera
        .generate_ray(0.0, 0.0, SIZE as f32, SIZE as f32, 0.0, 0.0);
    assert!(!hits(&rig, outside));
    let (mut inside_t, mut outside_t) = (0.0_f32, 1.0_f32);
    let toward = |t: f32| Ray {
        origin: ray.origin,
        dir: ray.dir.lerp(outside.dir, t).normalize(),
    };
    for _ in 0..40 {
        let middle = inside_t.midpoint(outside_t);
        if hits(&rig, toward(middle)) {
            inside_t = middle;
        } else {
            outside_t = middle;
        }
    }
    let grazing = kit.position(toward(inside_t));
    assert!(
        !grazing.records.iter().all(ExitRecord::is_direct),
        "just inside the silhouette is a hit"
    );
    let miss = kit.position(toward(outside_t));
    assert_eq!(miss.records.len(), 1, "just outside is one direct record");
    assert!(miss.records[0].is_direct());
}

/// Stored format: a tile with hit, boundary and miss pixels round-trips through its words,
/// a truncated buffer is refused, and no stored position is an all-direct set of several records.
#[test]
fn a_tile_with_misses_round_trips_and_stores_no_multi_record_direct_position() {
    for (name, material) in materials() {
        let rig = Rig::brilliant(material);
        let scene = rig.scene(SIZE, MAX_BOUNCES);
        let settings = BuildSettings {
            k0: 8,
            k_max: 8,
            ..BuildSettings::default()
        };
        let options = CacheOptions {
            settings,
            budget_bytes: None,
        };
        let frame =
            PathCacheFrame::new(&scene, &rig.soa, StoneExtras::plain(), options).expect("eligible");
        let tile = frame.tile(0).expect("the tile");
        assert!(
            tile.header().position_count > 0,
            "{name}: the stone is in the frame"
        );
        let words = tile.as_words().to_vec();
        let again = TileCache::from_words(words.clone()).expect("a valid tile");
        assert_eq!(again.as_words(), tile.as_words(), "{name}");
        let mut short = words;
        short.pop();
        assert!(
            TileCache::from_words(short).is_err(),
            "{name}: a truncated tile is refused"
        );
        for position in 0..tile.header().position_count as usize {
            let records = tile.position_records(position);
            let all_direct = records.iter().all(ExitRecord::is_direct);
            assert!(
                !(all_direct && records.len() > 1),
                "{name}: position {position}"
            );
        }
    }
}
