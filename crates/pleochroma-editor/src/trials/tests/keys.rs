//! Trial keys: what tells figures scored under one material, optics, effects or axis from
//! those scored under another, and why two keys do not match.

use crate::trials::{
    Mismatch, axis_part, material_key, material_part, mismatch, trial_key, trial_key_with_optics,
};
use pleochroma_cut_core::{
    CrystalOrientation, EdgeAbrasionEffects, MaterialSelection, StoneRenderEffects,
};

#[test]
fn a_material_key_tells_materials_apart() {
    let quartz = MaterialSelection {
        name: Some("Quartz".to_owned()),
        ..MaterialSelection::none()
    };
    let beryl = MaterialSelection {
        name: Some("Beryl".to_owned()),
        ..MaterialSelection::none()
    };
    assert_eq!(material_key(&quartz), material_key(&quartz.clone()));
    assert_ne!(material_key(&quartz), material_key(&beryl));
    assert_ne!(
        material_key(&quartz),
        material_key(&MaterialSelection::none())
    );
}

/// The trial key names the design's own Crystal Axis when it is on, and is exactly the material
/// key otherwise (a stone with no axis of its own, or the override left off).
#[test]
fn a_trial_key_names_the_crystal_axis_only_when_the_override_is_on() {
    let quartz = MaterialSelection {
        name: Some("Quartz".to_owned()),
        ..MaterialSelection::none()
    };
    let off = StoneRenderEffects::default();
    assert_eq!(trial_key(&quartz, &off, None), material_key(&quartz));
    // An axis that is stored but not switched on changes nothing.
    let stored_only = StoneRenderEffects {
        c_axis_tilt_deg: 30.0,
        c_axis_azimuth_deg: 120.0,
        ..off
    };
    assert_eq!(
        trial_key(&quartz, &stored_only, None),
        material_key(&quartz)
    );

    let on = StoneRenderEffects {
        c_axis_override_enabled: true,
        ..stored_only
    };
    let key = trial_key(&quartz, &on, None);
    assert_ne!(key, material_key(&quartz));
    assert!(key.ends_with(";caxis=30.00/120.00"), "{key}");
    assert_eq!(material_part(&key), material_key(&quartz));
    assert_eq!(material_part(&material_key(&quartz)), material_key(&quartz));
    assert_eq!(axis_part(&key), ";caxis=30.00/120.00");
    assert_eq!(axis_part(&material_key(&quartz)), "");

    let other_tilt = StoneRenderEffects {
        c_axis_tilt_deg: 31.0,
        ..on
    };
    assert_ne!(trial_key(&quartz, &other_tilt, None), key, "another tilt");
    let turned = StoneRenderEffects {
        c_axis_second_azimuth_deg: Some(20.0),
        ..on
    };
    let turned_key = trial_key(&quartz, &turned, None);
    assert!(
        turned_key.ends_with(";caxis=30.00/120.00/20.00"),
        "{turned_key}"
    );
    assert_ne!(turned_key, key, "a Second Axis turn");
}

/// A custom material's stored default axis is part of the key while the design's own axis is
/// off; the design's own axis, when on, wins over it; no default keeps the plain key.
#[test]
fn a_trial_key_follows_the_materials_stored_default_axis() {
    let custom = MaterialSelection {
        name: Some("My Rutile".to_owned()),
        ..MaterialSelection::none()
    };
    let off = StoneRenderEffects::default();
    let flat = CrystalOrientation::from_angles(0.0, 0.0, None);
    let tilted = CrystalOrientation::from_angles(30.0, 120.0, Some(20.0));

    assert_eq!(trial_key(&custom, &off, None), material_key(&custom));
    let flat_key = trial_key(&custom, &off, Some(flat));
    assert!(flat_key.ends_with(";caxis=0.00/0.00"), "{flat_key}");
    let tilted_key = trial_key(&custom, &off, Some(tilted));
    assert!(
        tilted_key.ends_with(";caxis=30.00/120.00/20.00"),
        "{tilted_key}"
    );
    assert_ne!(flat_key, tilted_key, "a changed default is another key");
    assert_eq!(material_part(&tilted_key), material_key(&custom));

    // The design's own axis is what renders, so the default does not matter then.
    let own = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 10.0,
        c_axis_azimuth_deg: 5.0,
        ..off
    };
    assert_eq!(
        trial_key(&custom, &own, Some(tilted)),
        trial_key(&custom, &own, None)
    );
}

/// Inclusions, play-of-color and an abraded edge tell trial keys apart; a design that sets none of
/// them keeps exactly the key it always had.
#[test]
fn a_trial_key_names_the_render_physics_only_when_one_is_set() {
    let quartz = MaterialSelection {
        name: Some("Quartz".to_owned()),
        ..MaterialSelection::none()
    };
    let off = StoneRenderEffects::default();
    assert_eq!(trial_key(&quartz, &off, None), material_key(&quartz));

    let edge = StoneRenderEffects {
        edge_abrasion: EdgeAbrasionEffects {
            width: 0.02,
            alpha: 0.4,
            halo_rq_nm: 0.0,
        },
        ..off
    };
    let edge_key = trial_key(&quartz, &edge, None);
    assert_ne!(edge_key, material_key(&quartz));
    assert!(edge_key.starts_with(&material_key(&quartz)));

    let wider = StoneRenderEffects {
        edge_abrasion: EdgeAbrasionEffects {
            width: 0.03,
            ..edge.edge_abrasion
        },
        ..off
    };
    assert_ne!(trial_key(&quartz, &wider, None), edge_key);
}

/// A grey figure names why it is not comparable: another material, other effects, other optics,
/// or another Crystal Axis. Equal keys have none, and the material, optics and effects come
/// before the axis.
#[test]
fn a_mismatch_names_material_effects_optics_or_axis() {
    assert_eq!(mismatch("A", "A"), None);
    assert_eq!(mismatch("A;caxis=1.00/2.00", "A;caxis=1.00/2.00"), None);
    assert_eq!(
        mismatch("A;caxis=1.00/2.00", "A;caxis=3.00/4.00"),
        Some(Mismatch::Axis)
    );
    assert_eq!(mismatch("A", "A;caxis=3.00/4.00"), Some(Mismatch::Axis));
    assert_eq!(
        mismatch("A;fx=x;caxis=1.00/2.00", "A;caxis=3.00/4.00"),
        Some(Mismatch::Effects)
    );
    assert_eq!(mismatch("A", "B"), Some(Mismatch::Material));
    assert_eq!(mismatch("A;fx=x", "A"), Some(Mismatch::Effects));
    assert_eq!(mismatch("A;fx=x", "A;fx=y"), Some(Mismatch::Effects));
    assert_eq!(
        mismatch("A;fx=x;optics=1", "A;fx=x;optics=2"),
        Some(Mismatch::Optics)
    );
    assert_eq!(
        mismatch("A;optics=1;caxis=1.00/2.00", "A;optics=2"),
        Some(Mismatch::Optics)
    );
    assert_eq!(mismatch("A;fx=x", "B;fx=x"), Some(Mismatch::Material));
}

/// A custom material edited in place keeps its name but not its optics stamp, so the trial key
/// (and its material part, which decides "scored in another material" and the Re-score offer)
/// changes; a built-in material keeps exactly the key it had, and the axis part still comes
/// last.
#[test]
fn a_custom_material_edited_in_place_is_another_trial_key() {
    let custom = MaterialSelection {
        name: Some("My Rutile".to_owned()),
        ..MaterialSelection::none()
    };
    let effects = StoneRenderEffects::default();
    let plain = trial_key(&custom, &effects, None);
    assert_eq!(
        trial_key_with_optics(&custom, &effects, None, None),
        plain,
        "no stamp, no change"
    );
    let before = trial_key_with_optics(&custom, &effects, None, Some("00aa"));
    let after = trial_key_with_optics(&custom, &effects, None, Some("00bb"));
    assert_ne!(before, after, "another row, another key");
    assert_ne!(material_part(&before), material_part(&after));
    assert_ne!(material_part(&before), material_part(&plain));
    assert_eq!(
        before,
        trial_key_with_optics(&custom, &effects, None, Some("00aa")),
        "the same row gives the same key"
    );
    assert!(before.contains(";optics=00aa"), "{before}");
}
