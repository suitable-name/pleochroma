//! The keys of a design's render physics.

use super::*;
use pleochroma::optics::raytracer::surface::FacetingMachine;
use pleochroma_vault::model::surface_finish::{
    StoredEdgeAbrasion, StoredSurfaceFinish, StoredSurfaceGrade, StoredTierSurface,
};

const MACHINE: FacetingMachine = FacetingMachine::DEFAULT;
const OTHER: FacetingMachine = FacetingMachine {
    arm_offset_deg: 20.0,
    ..FacetingMachine::DEFAULT
};
const EDGE: StoredEdgeAbrasion = StoredEdgeAbrasion {
    width: 0.02,
    alpha: 0.3,
    halo_rq_nm: 0.0,
};

/// One tier at place `tier` with the grade the design file calls `name`.
fn tier(tier: u32, name: &str) -> StoredTierSurface {
    StoredTierSurface {
        tier,
        grade: StoredSurfaceGrade {
            surface: Some(name.to_owned()),
            ..StoredSurfaceGrade::default()
        },
        ..StoredTierSurface::default()
    }
}

/// The keys of a stored finish with these tiers and this edge, for `machine`.
fn key_of(
    tiers: &[StoredTierSurface],
    edge: Option<StoredEdgeAbrasion>,
    machine: &FacetingMachine,
) -> EffectsKey {
    let finish = StoredSurfaceFinish {
        tiers: tiers.to_vec(),
        edge,
    };
    EffectsKey::of_stored(&finish, machine)
}

/// A Ray-Traced thumbnail of a design with effects draws its ground facets,
/// so one cached without them must not match. Fails when such a key reads like the old one.
#[test]
fn a_ray_thumbnail_of_a_design_with_effects_names_the_ground_facets() {
    let ray = CacheKind::RayPreview {
        size: 160,
        taps: 8,
        fire: true,
        max_bounces: 12,
    };
    let plain = picked("Sapphire");
    let with = plain.with_effects(EffectsKey {
        surfaces: 1,
        ..EffectsKey::NONE
    });
    assert!(cache_fingerprint(ray, with).contains("ground-facets;"));
    assert!(!cache_fingerprint(ray, plain).contains("ground-facets;"));
    assert!(!cache_fingerprint(PREVIEW, with).contains("ground-facets;"));
}

#[test]
fn a_design_without_effects_adds_nothing_to_its_key() {
    assert_eq!(key_of(&[], None, &MACHINE), EffectsKey::NONE);
    assert_eq!(key_of(&[], None, &OTHER), EffectsKey::NONE);
    assert_eq!(
        key_of(&[], Some(StoredEdgeAbrasion::default()), &MACHINE),
        EffectsKey::NONE
    );
    assert_eq!(
        EffectsKey::NONE.with_stored_inclusions(None),
        EffectsKey::NONE
    );
    for kind in [PREVIEW, CacheKind::TiltCurves] {
        let with = cache_fingerprint(kind, picked("Sapphire").with_effects(EffectsKey::NONE));
        let plain = cache_fingerprint(kind, picked("Sapphire"));
        assert_eq!(with, plain);
        for tag in [";incl=", ";surf=", ";edge="] {
            assert!(!plain.contains(tag), "{plain}");
        }
    }
}

#[test]
fn each_stored_effect_moves_its_own_key() {
    let base = key_of(&[tier(0, "Commercial")], None, &MACHINE);
    assert_ne!(base.surfaces, 0);
    assert_eq!((base.inclusions, base.edge), (0, 0));
    let rows = [
        key_of(&[tier(0, "Ground (Fine)")], None, &MACHINE),
        key_of(&[tier(2, "Commercial")], None, &MACHINE),
        key_of(
            &[tier(0, "Commercial"), tier(2, "Commercial")],
            None,
            &MACHINE,
        ),
        key_of(&[tier(0, "Commercial")], None, &OTHER),
    ];
    for (row, key) in rows.iter().enumerate() {
        assert_ne!(key.surfaces, base.surfaces, "row {row}");
        assert_eq!((key.inclusions, key.edge), (0, 0), "row {row}");
    }

    let edge = key_of(&[], Some(EDGE), &MACHINE);
    assert_ne!(edge.edge, 0);
    assert_eq!(edge.surfaces, 0);
    let rougher = StoredEdgeAbrasion { alpha: 0.4, ..EDGE };
    assert_ne!(key_of(&[], Some(rougher), &MACHINE).edge, edge.edge);

    let a = EffectsKey::NONE.with_stored_inclusions(Some("silk 0.35"));
    let b = EffectsKey::NONE.with_stored_inclusions(Some("silk 0.36"));
    let empty = EffectsKey::NONE.with_stored_inclusions(Some(""));
    assert_ne!(a.inclusions, b.inclusions);
    assert_ne!(empty.inclusions, 0);
    let both = base.with_stored_inclusions(Some("silk 0.35"));
    assert_eq!(both.surfaces, base.surfaces);
    assert_eq!(both.inclusions, a.inclusions);
}

#[test]
fn the_effects_stand_in_the_key_in_a_fixed_order() {
    let one = |key| cache_fingerprint(PREVIEW, picked("Sapphire").with_effects(key));
    let tags = [";incl=", ";surf=", ";edge="];
    let singles = [
        EffectsKey {
            inclusions: 1,
            ..EffectsKey::NONE
        },
        EffectsKey {
            surfaces: 2,
            ..EffectsKey::NONE
        },
        EffectsKey {
            edge: 3,
            ..EffectsKey::NONE
        },
    ];
    let ends = [
        ";incl=0000000000000001",
        ";surf=0000000000000002",
        ";edge=0000000000000003",
    ];
    for (set, (key, end)) in singles.into_iter().zip(ends).enumerate() {
        let text = one(key);
        assert!(text.ends_with(end), "{text}");
        for (other, tag) in tags.iter().enumerate() {
            assert_eq!(text.contains(tag), other == set, "{text}");
        }
    }
    let all = EffectsKey {
        inclusions: 1,
        surfaces: 2,
        edge: 3,
    };
    for kind in [PREVIEW, CacheKind::TiltCurves] {
        let text = cache_fingerprint(kind, picked("Sapphire").with_effects(all));
        assert!(
            text.ends_with(";incl=0000000000000001;surf=0000000000000002;edge=0000000000000003"),
            "{text}"
        );
    }
}
