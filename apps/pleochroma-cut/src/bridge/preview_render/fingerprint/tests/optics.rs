//! What a key names of the optics of a material, and of the renderer that drew with them.

use super::*;

const RAY: CacheKind = CacheKind::RayPreview {
    size: 160,
    taps: 8,
    fire: true,
    max_bounces: 12,
};

const DRAFT: CacheKind = CacheKind::RayDraft {
    size: 160,
    taps: 8,
    fire: true,
    max_bounces: 12,
};

/// Each of the four traced keys carries the optics stamp of a library material, and the solid
/// stand-in carries none.
#[test]
fn every_traced_key_moves_with_the_optics_of_a_library_material() {
    let keys = |kind| {
        [Some("00000000000000aa"), Some("00000000000000bb"), None]
            .map(|stamp| cache_fingerprint(kind, picked("My Garnet").with_optics(stamp)))
    };
    for (kind, prefix) in [
        (PREVIEW, "preview;"),
        (RAY, "ray-preview;"),
        (DRAFT, "ray-draft;"),
        (CacheKind::TiltCurves, "tilt;"),
    ] {
        let [a, b, none] = keys(kind);
        assert!(a.starts_with(prefix), "{a}");
        assert!(a.ends_with("material=My Garnet;optics=00000000000000aa"), "{a}");
        assert!(b.ends_with("material=My Garnet;optics=00000000000000bb"), "{b}");
        assert!(none.ends_with("material=My Garnet"), "{none}");
        assert_ne!(a, b);
        assert_eq!(a.matches(";optics=").count(), 1, "{a}");
        assert!(!none.contains("optics="), "{none}");
        for key in [&a, &b, &none] {
            assert!(!key.contains("bands="), "{key}");
        }
    }
    for key in keys(CacheKind::SolidDraft { size: 160 }) {
        assert_eq!(key, "solid-draft;size=160;framing=fit");
    }
}

/// The band hash of a built-in is looked up by name only while no stamp is given, in every
/// traced kind.
#[test]
fn a_library_material_named_like_a_built_in_is_keyed_by_its_stamp_in_every_traced_kind() {
    for kind in [PREVIEW, RAY, DRAFT, CacheKind::TiltCurves] {
        let plain = cache_fingerprint(kind, picked("Ruby"));
        let stamped = cache_fingerprint(
            kind,
            picked("Ruby").with_optics(Some("00000000000000aa")),
        );
        assert!(plain.contains(";bands="), "{plain}");
        assert!(!plain.contains("optics="), "{plain}");
        assert!(plain.ends_with(";material=Ruby"), "{plain}");
        assert!(!stamped.contains("bands="), "{stamped}");
        assert!(
            stamped.ends_with(";material=Ruby;optics=00000000000000aa"),
            "{stamped}"
        );
        assert_ne!(plain, stamped);
    }
}

/// The stored hashes of a design's frosting and inclusion text keep their numbers, so no stored
/// key moves.
#[test]
fn the_stored_hashes_of_a_design_keep_their_numbers() {
    assert_eq!(frosting_hash(&[]), 0);
    assert_eq!(
        frosting_hash(&[StoredTierFrosting::whole(2)]),
        0x81d7_e65d_6221_e292
    );
    assert_eq!(
        frosting_hash(&[
            StoredTierFrosting {
                tier: 1,
                facets: vec![0, 2],
            },
            StoredTierFrosting::whole(3),
        ]),
        0xe669_15ad_8fab_a509
    );
    assert_eq!(
        EffectsKey::NONE
            .with_stored_inclusions(Some("silk"))
            .inclusions,
        0x4e27_8418_e64c_3dc4
    );
}

/// FNV-1a with the multiplication by 2^40 + 0x1b3 written as shifts, so it shares no line with
/// the shipped one.
fn by_shifts(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        let h = hash ^ u64::from(byte);
        [1, 4, 5, 7, 8, 40]
            .iter()
            .fold(h, |sum, by| sum.wrapping_add(h << by))
    })
}

/// The band hash of a built-in is the published FNV-1a over the text of its band data.
#[test]
fn the_band_hash_of_a_built_in_is_the_published_hash_of_its_data() {
    assert_eq!(by_shifts(""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(by_shifts("a"), 0xaf63_dc4c_8601_ec8c);
    let hashes = ["Diamond", "Ruby"].map(|name| {
        let m = GemMaterial::by_name(name).expect("a built-in");
        let want = by_shifts(&format!(
            "{:?}|{:?}|{:?}",
            m.absorption, m.absorption_unit, m.zoning
        ));
        let key = cache_fingerprint(PREVIEW, picked(name));
        assert!(key.contains(&format!("bands={want:016x};")), "{key}");
        want
    });
    assert_ne!(hashes[0], hashes[1]);
}

/// Both Ray-Traced kinds name the tracer build and the bounce cap, as the path-traced one does.
#[test]
fn a_ray_traced_key_moves_with_the_build_and_the_bounce_cap() {
    let capped = [
        CacheKind::RayPreview {
            size: 160,
            taps: 8,
            fire: true,
            max_bounces: 8,
        },
        CacheKind::RayDraft {
            size: 160,
            taps: 8,
            fire: true,
            max_bounces: 8,
        },
    ];
    for (kind, capped) in [RAY, DRAFT].into_iter().zip(capped) {
        let key = cache_fingerprint(kind, picked("Diamond"));
        let other = cache_fingerprint(capped, picked("Diamond"));
        assert!(
            key.contains(&format!(";tracer={};", pleochroma::BUILD_ID)),
            "{key}"
        );
        assert!(key.contains(";bounces=12;"), "{key}");
        assert_eq!(other, key.replace(";bounces=12;", ";bounces=8;"));
    }
    let solid = cache_fingerprint(CacheKind::SolidDraft { size: 160 }, picked("Diamond"));
    assert!(!solid.contains("tracer="), "{solid}");
    assert!(!solid.contains("bounces="), "{solid}");
}
