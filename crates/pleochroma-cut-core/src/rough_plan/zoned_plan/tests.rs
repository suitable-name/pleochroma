//! Tests of the planner integration of rough color: frames, pose choice, adoption, codecs and
//! the cached photos. Pure geometry and bytes; no database.

use super::*;
use crate::rough_plan::{
    Axis, PlacedStone,
    colour_fit::solve::{
        ChoiceReason, ColourFit, FIT_VERSION, ModelComparison, ModelFit, ModelKind, ModelScore,
        ResidualMap,
    },
    fit::StonePose,
};
use glam::DVec3;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    zoning::{
        MAX_ZONES, Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption, ZoningError, zone_lengths,
    },
};

const EPS: f64 = 1e-9;

fn absorber(centre_nm: f32, peak: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        centre_nm, 40.0, peak,
    )]))
}

fn clear() -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()))
}

fn identity_pose(centre: [f64; 3], mm_per_unit: f64) -> StonePose {
    StonePose {
        center_mm: centre,
        axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        mm_per_unit,
    }
}

/// A 6 mm cube stone centred on the origin, table facing +y.
fn cube_stone() -> PlacedStone {
    PlacedStone {
        entry_id: 1,
        piece_origin_mm: [-3.0; 3],
        piece_size_mm: [6.0; 3],
        stone_size_mm: [6.0; 3],
        table_axis: Axis::Y,
        carat: 1.0,
        volume_mm3: 100.0,
        pose: identity_pose([0.0; 3], 1.0),
    }
}

/// The stone's height along its table axis, from its bounding box: the height of a box pose.
fn box_height(stone: &PlacedStone) -> f64 {
    stone.stone_size_mm[stone.table_axis.index()]
}

/// Zone 1 is everything above the plane `y = 1`.
fn layered() -> ZonedAbsorption {
    let mut zoned = ZonedAbsorption::new(clear());
    zoned.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::Y,
            offset: 1.0,
        },
        absorption: absorber(600.0, 0.8),
    });
    zoned
}

/// A watermelon: a rod of red core (zone 1) along x through `(y, z) = (-3, 0)`, 3 mm in radius,
/// inside a pale rind.
fn watermelon() -> ZonedAbsorption {
    let mut zoned = ZonedAbsorption::new(absorber(480.0, 0.05));
    zoned.zones.push(Zone {
        shape: ZoneShape::CoaxialCylinder {
            axis_point: DVec3::new(0.0, -3.0, 0.0),
            axis_dir: DVec3::X,
            r_in: 0.0,
            r_out: 3.0,
        },
        absorption: absorber(600.0, 0.9),
    });
    zoned
}

fn close(a: DVec3, b: DVec3) -> bool {
    (a - b).length() < 1e-9
}

// ---- frames ----------------------------------------------------------------------------------

#[test]
fn the_stone_frame_maps_a_known_pose_and_design_placement() {
    // axes x = +z, y = +y, z = -x (right handed), scale 2, centre (10, 0, 0).
    let pose = StonePose {
        center_mm: [10.0, 0.0, 0.0],
        axes: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
        mm_per_unit: 2.0,
    };
    // The design is turned about the vertical by width_dir = (0, 1) -- model (px, py, pz) becomes
    // (pz, py, -px) -- and centred by (0.5, 0.25, -0.5).
    let design = DesignPlacement {
        width_dir: [0.0, 1.0],
        centre_units: [0.5, 0.25, -0.5],
    };
    let frame = rough_to_stone_frame(&pose, &design).expect("a proper pose");
    // The model point (1, 2, 3) is (3, 2, -1) in the turned frame, (2.5, 1.75, -0.5) after
    // centring, (0.5, 1.75, 2.5) * 2 + centre = (11, 3.5, 5) in the rough, and 2 * (1, 2, 3)
    // = (2, 4, 6) mm in the stone frame.
    let stone = frame.point(DVec3::new(11.0, 3.5, 5.0));
    assert!(close(stone, DVec3::new(2.0, 4.0, 6.0)), "{stone:?}");
    // A rotation, not a reflection: lengths and the handedness are kept.
    let a = frame.direction(DVec3::X);
    let b = frame.direction(DVec3::Y);
    let c = frame.direction(DVec3::Z);
    assert!((a.length() - 1.0).abs() < EPS);
    assert!(close(a.cross(b), c));
}

#[test]
fn an_identity_placement_gives_a_pure_translation() {
    let pose = identity_pose([4.0, 5.0, 6.0], 3.0);
    let frame = rough_to_stone_frame(&pose, &DesignPlacement::IDENTITY).unwrap();
    assert!(close(frame.point(DVec3::new(4.0, 5.0, 6.0)), DVec3::ZERO));
    assert!(close(
        frame.point(DVec3::new(5.0, 5.0, 6.0)),
        DVec3::new(1.0, 0.0, 0.0)
    ));
}

#[test]
fn zones_moved_into_the_stone_frame_keep_every_segment_length() {
    let rough = watermelon();
    let pose = StonePose {
        center_mm: [1.0, -2.0, 0.5],
        axes: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]],
        mm_per_unit: 1.5,
    };
    let design = DesignPlacement {
        width_dir: [0.6, 0.8],
        centre_units: [0.1, -0.2, 0.3],
    };
    let stone_zones = zones_in_stone_frame(&rough, &pose, &design).expect("usable placement");
    let frame = rough_to_stone_frame(&pose, &design).unwrap();
    for (from, to) in [
        (DVec3::new(-3.0, 3.0, 0.0), DVec3::new(2.0, -4.0, 1.0)),
        (DVec3::new(0.0, 0.0, -3.0), DVec3::new(0.5, -5.0, 2.0)),
        (DVec3::new(-6.0, -1.0, 1.0), DVec3::new(6.0, -1.0, 1.0)),
    ] {
        let in_rough = zone_lengths(&rough, from, to);
        let in_stone = zone_lengths(&stone_zones, frame.point(from), frame.point(to));
        for zone in 0..=MAX_ZONES {
            assert!(
                (in_rough[zone] - in_stone[zone]).abs() < 1e-9,
                "zone {zone}: {in_rough:?} against {in_stone:?}"
            );
        }
    }
    // The absorptions are untouched.
    assert_eq!(stone_zones.base, rough.base);
    assert_eq!(stone_zones.zones[0].absorption, rough.zones[0].absorption);
}

#[test]
fn an_unusable_pose_or_placement_gives_no_frame() {
    let design = DesignPlacement::IDENTITY;
    let mut mirrored = identity_pose([0.0; 3], 1.0);
    mirrored.axes[2] = [0.0, 0.0, -1.0];
    assert!(rough_to_stone_frame(&mirrored, &design).is_none());
    assert!(rough_to_stone_frame(&identity_pose([0.0; 3], 0.0), &design).is_none());
    assert!(rough_to_stone_frame(&identity_pose([f64::NAN, 0.0, 0.0], 1.0), &design).is_none());
    let skewed = StonePose {
        axes: [[1.0, 0.1, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        ..identity_pose([0.0; 3], 1.0)
    };
    assert!(rough_to_stone_frame(&skewed, &design).is_none());
    let bad_design = DesignPlacement {
        width_dir: [2.0, 0.0],
        ..DesignPlacement::IDENTITY
    };
    assert!(rough_to_stone_frame(&identity_pose([0.0; 3], 1.0), &bad_design).is_none());
}

// The box-symmetric poses (`pose_variant`, `candidate_poses`) are tested with their definition in
// `rough_plan::placement`.

// ---- pose choice -----------------------------------------------------------------------------

#[test]
fn the_face_up_prediction_splits_the_path_between_the_zones() {
    let stone = cube_stone();
    let layers = layered();
    let height = box_height(&stone);
    let predictor = FaceUpPredictor::new(&layers);
    let up = predictor.predict(&stone, &stone.pose, height);
    // Table up: every line starts at y = 3. Zone 1 (above y = 1) is 2 mm of each. The centre
    // line is 6 mm long and the ring lines 3.75 mm, so zone 1 is 18 of the 36 mm.
    assert!((up.fractions[1] - 0.5).abs() < EPS, "{:?}", up.fractions);
    assert!((up.fractions[0] - 0.5).abs() < EPS);
    assert!((up.fractions.iter().sum::<f64>() - 1.0).abs() < EPS);
    assert!(up.path_mm > 0.0, "a face-up path in mm");

    let flipped = pose_variant(&stone.pose, 1).unwrap();
    let down = predictor.predict(&stone, &flipped, height);
    // Table down: only the centre line reaches y = 1 at all (2 of 36 mm).
    assert!(
        (down.fractions[1] - 2.0 / 36.0).abs() < EPS,
        "{:?}",
        down.fractions
    );
}

#[test]
fn best_colour_turns_a_watermelon_stone_so_the_core_is_face_up() {
    let stone = cube_stone();
    let rough = watermelon();
    let height = box_height(&stone);
    let predictor = FaceUpPredictor::new(&rough);
    let canonical = predictor.predict(&stone, &stone.pose, height).fractions[1];
    let flipped = predictor
        .predict(&stone, &pose_variant(&stone.pose, 1).unwrap(), height)
        .fractions[1];
    assert!(
        flipped > canonical + 0.05,
        "the core lies below the center, so turning the stone over shows more of it: \
         {flipped} against {canonical}"
    );

    // The default keeps the planner's pose.
    assert_eq!(
        choose_pose(&rough, &stone, false, PoseGoal::KeepCanonical),
        0
    );
    // "Best color": the most core face-up is the lowest-index pose that turns the stone over.
    assert_eq!(
        choose_pose(&rough, &stone, false, PoseGoal::MostOfZone(1)),
        1
    );
    // The opposite wish keeps the canonical pose, which already shows the least core.
    assert_eq!(
        choose_pose(&rough, &stone, false, PoseGoal::LeastOfZone(1)),
        0
    );
    // An exact single-stone fit has a unique pose.
    assert_eq!(
        choose_pose(&rough, &stone, true, PoseGoal::MostOfZone(1)),
        0
    );
}

#[test]
fn a_symmetric_zoning_keeps_the_canonical_pose_on_a_tie() {
    let stone = cube_stone();
    // Zone 1 is a vertical rod through the stone's centre: every pose sees the same thing.
    let mut rough = ZonedAbsorption::new(clear());
    rough.zones.push(Zone {
        shape: ZoneShape::CoaxialCylinder {
            axis_point: DVec3::ZERO,
            axis_dir: DVec3::Y,
            r_in: 0.0,
            r_out: 1.0,
        },
        absorption: absorber(600.0, 0.9),
    });
    assert_eq!(
        choose_pose(&rough, &stone, false, PoseGoal::MostOfZone(1)),
        0
    );
    assert_eq!(
        choose_pose(&rough, &stone, false, PoseGoal::MostOfZone(7)),
        0
    );
}

/// A stone 8 x 5 x 6 mm in the rough's axes whose table faces rough x; its caliper axes are
/// `(y, x, -z)`, so the lines run along x and the ring is spread over 5 mm (y) and 6 mm (z).
fn sideways_stone() -> PlacedStone {
    PlacedStone {
        stone_size_mm: [8.0, 5.0, 6.0],
        table_axis: Axis::X,
        pose: StonePose {
            center_mm: [0.0; 3],
            axes: [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
            mm_per_unit: 1.0,
        },
        ..cube_stone()
    }
}

/// The face-up prediction takes the stone's own height and reads the ring from
/// the pose's axes, not the rough-axis bounding box.
#[test]
fn the_face_up_prediction_reads_the_height_and_the_ring_from_the_right_axes() {
    let stone = sideways_stone();
    let layers = layered();
    // The centre line (8 mm, y = 0) misses the zone above y = 1. The ring is 1.25 mm wide along
    // y and 1.5 mm along z; only the line at angle 0 (y = 1.25) lies above y = 1, over its whole
    // length of 8 * (0.75 * 0.5 + 0.25) = 5 mm. The weight is 8 + 8 * 5 = 48 mm.
    let predictor = FaceUpPredictor::new(&layers);
    let up = predictor.predict(&stone, &stone.pose, box_height(&stone));
    assert!(
        (up.fractions[1] - 5.0 / 48.0).abs() < EPS,
        "{:?}",
        up.fractions
    );
    // A stone only 5 mm high along its table normal has shorter lines: 5 mm in the centre, 3.125
    // mm in the ring, so the zone holds 3.125 of 30 mm.
    let low = predictor.predict(&stone, &stone.pose, 5.0);
    assert!(
        (low.fractions[1] - 3.125 / 30.0).abs() < EPS,
        "{:?}",
        low.fractions
    );
}

#[test]
fn one_predictor_serves_every_stone_and_pose() {
    let predictor = FaceUpPredictor::new(&layered());
    let share = |stone: &PlacedStone, pose: &StonePose, height_mm: f64| {
        predictor.predict(stone, pose, height_mm).fractions[1]
    };
    let cube = cube_stone();
    let flipped = pose_variant(&cube.pose, 1).unwrap();
    assert!((share(&cube, &cube.pose, 6.0) - 0.5).abs() < EPS);
    assert!((share(&cube, &flipped, 6.0) - 2.0 / 36.0).abs() < EPS);
    let sideways = sideways_stone();
    assert!((share(&sideways, &sideways.pose, 8.0) - 5.0 / 48.0).abs() < EPS);
    assert!((share(&sideways, &sideways.pose, 5.0) - 3.125 / 30.0).abs() < EPS);
    // Lines without a length lie in no zone.
    let far = identity_pose([0.0, -100.0, 0.0], 1.0);
    let none = predictor.predict(&cube, &far, 0.0);
    assert_eq!(none.fractions, [0.0; MAX_ZONES + 1]);
}

/// A zoning placed by a pose keeps the pose's frame, so it must not follow the crystal axis
/// (the renderer would replace the stone frame by the axis frame).
#[test]
fn a_zoning_placed_by_a_pose_does_not_follow_the_crystal_axis() {
    let mut rough = watermelon();
    rough.follows_axis = true;
    let placed = zones_in_stone_frame(
        &rough,
        &identity_pose([0.0; 3], 1.0),
        &DesignPlacement::IDENTITY,
    )
    .expect("usable placement");
    assert!(!placed.follows_axis);
    assert_eq!(placed.zones.len(), rough.zones.len());
}

#[test]
fn a_layout_gets_one_pose_per_stone() {
    use crate::rough_plan::{CutOrder, CutPlan, RoughLayout};
    let layout = RoughLayout {
        cut_order: CutOrder::Xyz,
        stones: vec![cube_stone(), cube_stone()],
        cut_plan: CutPlan { slabs: Vec::new() },
        total_carat: 2.0,
        total_volume_mm3: 200.0,
        yield_fraction: 0.5,
        exact_fit: false,
    };
    let poses = choose_poses(&watermelon(), &layout, PoseGoal::MostOfZone(1));
    assert_eq!(poses, vec![1, 1]);
    let single = RoughLayout {
        exact_fit: true,
        ..layout
    };
    assert_eq!(
        choose_poses(&watermelon(), &single, PoseGoal::MostOfZone(1)),
        vec![0, 0]
    );
}

// ---- adoption --------------------------------------------------------------------------------

#[test]
fn the_adopted_material_name_is_cleaned() {
    assert_eq!(
        adopted_material_name("Mozambique rough", "Round Brilliant"),
        "Mozambique rough - Round Brilliant color"
    );
    assert_eq!(
        adopted_material_name("  Tourmaline\n", "\tOval \u{7} "),
        "Tourmaline - Oval color"
    );
    // A blank plan name is "Rough", a blank design title is "design".
    assert_eq!(adopted_material_name("   ", "Oval"), "Rough - Oval color");
    assert_eq!(
        adopted_material_name("Melon", "\n "),
        "Melon - design color"
    );
    assert_eq!(adopted_material_name("", ""), "Rough - design color");
    // Each stem is cut to 40 characters, so the whole name has a bound.
    let long = "x".repeat(200);
    let name = adopted_material_name(&long, &long);
    assert_eq!(
        name.chars().count(),
        40 + 3 + 40 + ADOPTED_SUFFIX.chars().count()
    );
    assert!(name.starts_with(&"x".repeat(40)));
    // Two designs of one plan get two names, so adopting the second never replaces the first.
    assert_ne!(
        adopted_material_name("Melon", "Oval"),
        adopted_material_name("Melon", "Round")
    );
}

#[test]
fn adopting_a_stone_keeps_the_base_zone_as_band_rows_and_the_zones_in_the_stone_frame() {
    let rough = watermelon();
    let placement = StonePlacement {
        pose: identity_pose([0.0, 0.0, 0.0], 2.0),
        design: DesignPlacement::IDENTITY,
    };
    let adopted = adopt_colour("Melon", "Round", &rough, &placement, 7.0).expect("adoptable");
    assert_eq!(adopted.material_name, "Melon - Round color");
    assert_eq!(adopted.base_bands, vec![[480.0, 40.0, 0.05]]);
    assert_eq!(adopted.zoning.zones.len(), 1);
    adopted.zoning.validate().unwrap();

    // A bad width, or an unusable pose, adopts nothing.
    assert!(adopt_colour("Melon", "Round", &rough, &placement, 0.0).is_none());
    assert!(adopt_colour("Melon", "Round", &rough, &placement, f64::NAN).is_none());
    let broken = StonePlacement {
        pose: identity_pose([0.0; 3], 0.0),
        ..placement
    };
    assert!(adopt_colour("Melon", "Round", &rough, &broken, 7.0).is_none());
}

#[test]
fn a_clear_base_zone_gives_no_band_rows_and_unusable_bands_are_dropped() {
    assert_eq!(base_zone_bands(&clear()), [] as [[f32; 3]; 0]);
    let odd = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![
        AbsorptionBand::new(500.0, 30.0, 0.2),
        AbsorptionBand::new(600.0, 0.0, 0.2),
        AbsorptionBand::new(650.0, 30.0, 0.0),
        AbsorptionBand::new(f32::NAN, 30.0, 0.2),
    ]));
    assert_eq!(base_zone_bands(&odd), vec![[500.0, 30.0, 0.2]]);
}

#[test]
fn a_base_zone_of_energy_bands_keeps_its_rows_and_round_trips() {
    use crate::material::pattern::bands_from_rows;
    use pleochroma::optics::absorption::BandShape;

    // An energy row has a width above 500 (the wavenumber sigma); a wavelength row does not.
    let rows = vec![[560.0_f32, 1800.0, 0.3], [450.0, 40.0, 0.1]];
    let bands = bands_from_rows(&rows);
    assert_eq!(bands[0].shape, BandShape::GaussianEnergy);
    assert_eq!(bands[1].shape, BandShape::GaussianWavelength);

    let base = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(bands));
    assert_eq!(
        base_zone_bands(&base),
        rows,
        "the energy band is no longer dropped"
    );
    // Rebuilt from its rows, the base zone holds the same bands.
    let again = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(bands_from_rows(
        &base_zone_bands(&base),
    )));
    assert_eq!(again.tensor.o_ray, base.tensor.o_ray);
}

#[test]
fn the_zones_move_into_the_stone_frame_with_their_lengths() {
    let pose = identity_pose([0.0, 1.0, 0.0], 1.0);
    let zoning = zones_in_stone_frame(&layered(), &pose, &DesignPlacement::IDENTITY)
        .expect("usable");
    // The plane y = 1 of the rough is the plane y = 0 of a stone centred at y = 1.
    let frame = rough_to_stone_frame(&pose, &DesignPlacement::IDENTITY).expect("usable");
    let lengths = zone_lengths(
        &zoning,
        frame.point(DVec3::ZERO),
        frame.point(DVec3::new(0.0, 2.0, 0.0)),
    );
    assert!((lengths[0] - 1.0).abs() < EPS && (lengths[1] - 1.0).abs() < EPS);
}

#[test]
fn relative_zoning_scales_with_the_stone_width_and_back() {
    let mm = watermelon();
    let unit = make_relative(&mm, 6.0).expect("scalable");
    match &unit.zones[0].shape {
        ZoneShape::CoaxialCylinder {
            r_out, axis_point, ..
        } => {
            assert!((r_out - 0.5).abs() < EPS);
            assert!(close(*axis_point, DVec3::new(0.0, -0.5, 0.0)));
        }
        other => panic!("{other:?}"),
    }
    let at_twelve = resolve_relative(&unit, 12.0).expect("scalable");
    match &at_twelve.zones[0].shape {
        ZoneShape::CoaxialCylinder { r_out, .. } => assert!((r_out - 6.0).abs() < EPS),
        other => panic!("{other:?}"),
    }
    assert!(resolve_relative(&unit, 0.0).is_none());
    assert!(make_relative(&mm, f64::INFINITY).is_none());
}

// ---- codecs ----------------------------------------------------------------------------------

#[test]
fn zones_round_trip_through_json() {
    let mut zoned = watermelon();
    zoned.boundary_softness_mm = 0.25;
    let text = encode_zoned(&zoned).expect("valid zones");
    assert_eq!(decode_zoned(&text).expect("reads back"), zoned);
}

#[test]
fn invalid_or_hostile_zone_text_is_refused() {
    let mut too_many = ZonedAbsorption::new(clear());
    for _ in 0..=MAX_ZONES {
        too_many.zones.push(Zone {
            shape: ZoneShape::HalfSpace {
                normal: DVec3::Y,
                offset: 0.0,
            },
            absorption: clear(),
        });
    }
    assert!(matches!(
        encode_zoned(&too_many),
        Err(CodecError::Zoning(_))
    ));
    // The same zones sneaked in as text are refused on the way back.
    let text = serde_json::to_string(&too_many).unwrap();
    assert!(matches!(decode_zoned(&text), Err(CodecError::Zoning(_))));
    assert!(matches!(
        decode_zoned("{\"not\":\"zones\"}"),
        Err(CodecError::Json(_))
    ));
    assert!(matches!(decode_zoned(""), Err(CodecError::Json(_))));
    assert!(check_version(ZONING_FORMAT_VERSION).is_ok());
    assert_eq!(
        check_version(ZONING_FORMAT_VERSION + 1),
        Err(CodecError::UnsupportedVersion(ZONING_FORMAT_VERSION + 1))
    );
}

/// A fit report of a newer fit is refused with the fit's own counter, and the message
/// names the fit format, not the zoning format; a zones refusal keeps its cause.
#[test]
fn a_newer_fit_report_names_the_fit_format_and_a_zones_refusal_keeps_its_cause() {
    let error = CodecError::UnsupportedFitVersion(FIT_VERSION + 4);
    let text = error.to_string();
    assert!(
        text.contains(&format!("fit format {}", FIT_VERSION + 4))
            && text.contains(&format!("reads fit format {FIT_VERSION}")),
        "{text}"
    );
    // Force the two counters apart in the message of the zoning version: it names its own.
    let zoning = CodecError::UnsupportedVersion(ZONING_FORMAT_VERSION + 4).to_string();
    assert!(
        zoning.contains(&format!("reads format {ZONING_FORMAT_VERSION}"))
            && !zoning.contains("fit"),
        "{zoning}"
    );
    let mut newer = minimal_fit(2);
    newer.version = FIT_VERSION + 4;
    assert_eq!(
        stored_with(&newer).fit(),
        Err(CodecError::UnsupportedFitVersion(FIT_VERSION + 4))
    );
    // The cause of a refused zoning is the kernels' error value, not text.
    let mut soft = watermelon();
    soft.boundary_softness_mm = -1.0;
    assert_eq!(
        encode_zoned(&soft),
        Err(CodecError::Zoning(ZoningError::BadSoftness))
    );
}

/// Hostile zone text beyond the zone count (a negative softness, a non-unit quaternion)
/// is refused with the kernels' own error, and a text over the limit is refused before parsing.
#[test]
fn hostile_zone_values_are_refused_with_their_cause() {
    let mut value = serde_json::to_value(watermelon()).unwrap();
    value["boundary_softness_mm"] = serde_json::json!(-1.0);
    assert_eq!(
        decode_zoned(&value.to_string()),
        Err(CodecError::Zoning(ZoningError::BadSoftness))
    );

    let mut value = serde_json::to_value(watermelon()).unwrap();
    value["frame"]["rotation"] = serde_json::json!([0.0, 0.0, 0.0, 2.0]);
    assert_eq!(
        decode_zoned(&value.to_string()),
        Err(CodecError::Zoning(ZoningError::BadFrame))
    );

    // A text over the limit is refused before it is parsed.
    let long = " ".repeat(MAX_TEXT_BYTES + 1);
    assert_eq!(
        decode_zoned(&long),
        Err(CodecError::TooLarge(MAX_TEXT_BYTES + 1))
    );
}

/// A fit report of `n_zones` zones with one empty model.
fn minimal_fit(n_zones: usize) -> ColourFit {
    ColourFit {
        version: FIT_VERSION,
        n_zones,
        fits: vec![ModelFit {
            kind: ModelKind::SmoothBasis,
            host_id: None,
            param_names: Vec::new(),
            params: Vec::new(),
            view_ids: Vec::new(),
            log_gains: Vec::new(),
            covariance: Vec::new(),
            zone_tensors: Vec::new(),
            cost: 0.0,
            data_cost: 0.0,
            prior_terms: Vec::new(),
            birge_ratio: 1.0,
            chi2: 0.0,
            n_data: 0,
            effective_params: 0.0,
            aic: 0.0,
            iterations: 0,
            iterations_per_stage: Vec::new(),
            converged: true,
            seed_costs: Vec::new(),
            at_bound: Vec::new(),
            predictions: Vec::new(),
        }],
        chosen_index: 0,
        comparison: ModelComparison {
            scores: vec![ModelScore {
                kind: ModelKind::SmoothBasis,
                chi2: 0.0,
                effective_params: 0.0,
                aic: 0.0,
            }],
            noise_scale2: 1.0,
            likelihood_ratio: None,
            chosen: ModelKind::SmoothBasis,
            reason: ChoiceReason::OnlyOneModel,
        },
        roughness: None,
        alignment: None,
        lovo: None,
        residuals: Vec::new(),
        structured_score: 0.0,
        residual_rms: 0.0,
        suggest_zoning: false,
        warnings: Vec::new(),
        setup: None,
    }
}

/// The stored record of `fit` over the two-zone `layered()` zoning, as a row that was not
/// written by the constructor of the rough-color record would be.
fn stored_with(fit: &ColourFit) -> RoughColour {
    RoughColour {
        zoned: layered(),
        fit_json: serde_json::to_string(fit).unwrap(),
        version: ZONING_FORMAT_VERSION,
        created: 0,
    }
}

/// The `decode_fit` and `RoughColour::fit` cases: a stored fit report that parses but breaks its own rules (a chosen index past
/// the models, residual maps that do not match their grid, a zone count that differs from the
/// zoning's) is refused when read back, not trusted.
#[test]
fn a_stored_fit_that_breaks_its_own_rules_is_refused_not_trusted() {
    // The control: a consistent report is read back.
    let fit = minimal_fit(2);
    assert!(stored_with(&fit).fit().is_ok());

    // A model index past the end would panic in `chosen_fit` once the report is opened.
    let mut past_the_end = minimal_fit(2);
    past_the_end.chosen_index = 7;
    assert!(matches!(
        stored_with(&past_the_end).fit(),
        Err(CodecError::Invalid(_))
    ));
    assert!(matches!(
        decode_fit(&serde_json::to_string(&past_the_end).unwrap()),
        Err(CodecError::Invalid(_))
    ));

    let mut no_models = minimal_fit(2);
    no_models.fits.clear();
    assert!(matches!(
        stored_with(&no_models).fit(),
        Err(CodecError::Invalid(_))
    ));

    // A report of another zone count does not belong to this zoning.
    assert!(matches!(
        stored_with(&minimal_fit(3)).fit(),
        Err(CodecError::Invalid(_))
    ));

    // A residual map whose arrays do not match its grid.
    let mut bad_map = minimal_fit(2);
    bad_map.residuals.push(ResidualMap {
        view: 0,
        width: 2,
        height: 2,
        whitened: vec![[0.0; 3]; 3],
        valid: vec![true; 4],
        moran: 0.0,
        rms: 0.0,
    });
    assert!(matches!(
        stored_with(&bad_map).fit(),
        Err(CodecError::Invalid(_))
    ));

    // A comparison that scores another number of models than were fitted.
    let mut too_many_scores = minimal_fit(2);
    let extra_score = too_many_scores.comparison.scores[0].clone();
    too_many_scores.comparison.scores.push(extra_score);
    assert!(matches!(
        stored_with(&too_many_scores).fit(),
        Err(CodecError::Invalid(_))
    ));
    let mut no_scores = minimal_fit(2);
    no_scores.comparison.scores.clear();
    assert!(matches!(
        stored_with(&no_scores).fit(),
        Err(CodecError::Invalid(_))
    ));

    // A number that is not finite (JSON cannot carry it, so the rule is checked on the report
    // itself, as the decoder applies it to every parsed report).
    for spoil in [
        |fit: &mut ColourFit| fit.structured_score = f64::NAN,
        |fit: &mut ColourFit| fit.residual_rms = f64::INFINITY,
        |fit: &mut ColourFit| fit.comparison.noise_scale2 = f64::NAN,
        |fit: &mut ColourFit| fit.comparison.scores[0].aic = f64::NEG_INFINITY,
        |fit: &mut ColourFit| fit.fits[0].cost = f64::NAN,
    ] {
        let mut spoiled = minimal_fit(2);
        spoil(&mut spoiled);
        assert!(
            spoiled.validate().is_err(),
            "a non-finite number is refused"
        );
    }

    // A report of a newer fit is refused by its version, not by the rules of this one.
    let mut newer = minimal_fit(2);
    newer.version = FIT_VERSION + 1;
    newer.chosen_index = 7;
    assert_eq!(
        stored_with(&newer).fit(),
        Err(CodecError::UnsupportedFitVersion(FIT_VERSION + 1))
    );
}

mod hostile;
mod setup;

// The cached photos are tested in `tests_photo`.
