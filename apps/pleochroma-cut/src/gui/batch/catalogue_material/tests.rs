//! Resolution, sizing and persistence of catalogue materials.

use super::*;
use crate::gui::editor::CataloguePlanesSource;
use pleochroma::geometry::{GpuFacetPlane, cuts::StandardGemCuts};
use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_vault::model::{entry::FacetingDiagramEntry, preview::PreviewMaterialState};

/// An in-memory database with one design.
pub(super) fn db_with_one_entry() -> (Mutex<Database>, i64) {
    let db = Database::new(Some(":memory:")).expect("an in-memory database opens");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Catalog Material".to_string(),
                url: "local://catalogue-material.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves");
    (Mutex::new(db), entry_id)
}

fn planes() -> Vec<GpuFacetPlane> {
    StandardGemCuts::standard_round_brilliant()
}

/// A design-file resolution of the standard round brilliant with the given material,
/// size and snapshot.
pub(super) fn resolved(
    material: Option<MaterialSelection>,
    girdle_diameter_mm: Option<f64>,
    custom_material: Option<CustomMaterialSnapshot>,
) -> CataloguePlanes {
    CataloguePlanes {
        planes: planes(),
        gear_teeth: 96,
        gear_index_offset: 0.0,
        source: CataloguePlanesSource::DesignFile,
        preform_plane_count: 0,
        tools: Vec::new(),
        concave_error: None,
        recovery_notice: None,
        render_tools: Vec::new(),
        render_placements: Vec::new(),
        material,
        girdle_diameter_mm,
        custom_material,
        render_effects: StoneRenderEffects::default(),
        surface_table: Vec::new(),
        finishes_unavailable: false,
    }
}

pub(super) fn named(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_string()),
        ..MaterialSelection::none()
    }
}

/// One candidate, so the refractive-index pick needs no raytraced scoring.
pub(super) fn quartz_only() -> [RiPresetCandidate; 1] {
    [RiPresetCandidate {
        name: "Quartz".to_string(),
        refractive_index: 1.545,
    }]
}

fn garnet() -> GemMaterial {
    GemMaterial::new_custom("My Garnet", 1.74, 0.02, 0.0, [0.0; 3])
}

pub(super) fn state(db: &Mutex<Database>, entry_id: i64) -> PreviewMaterialState {
    lock(db)
        .get_preview_material_state(entry_id)
        .expect("the state reads")
}

/// The material the shipped rule gives for the design as it is stored now; `None` for any other
/// answer.
pub(super) fn resolve(
    db: &Mutex<Database>,
    entry_id: i64,
    design: &CataloguePlanes,
    materials: &StoredMaterials,
    candidates: &[RiPresetCandidate],
    target_ri: Option<f64>,
) -> Option<CatalogueMaterial> {
    let read_at = stamp(db, entry_id);
    let pick = RiPick { candidates, target_ri, cancel: &|| false };
    match catalogue_material_checked(db, entry_id, read_at, design, materials, pick)
        .expect("the material resolves")
    {
        CheckedMaterial::Material { material, .. } => Some(*material),
        CheckedMaterial::Untraceable(_) | CheckedMaterial::Moved | CheckedMaterial::Cancelled => None,
    }
}

/// A design naming Sapphire, with a body-color override and a girdle width of 9 mm,
/// is traced as Sapphire with the overridden absorption, sized for 9 mm, and recorded
/// as a design-file material.
#[test]
fn a_design_file_material_is_traced_with_its_overrides_at_its_size() {
    let (db, entry_id) = db_with_one_entry();
    let yellow = [0.2_f32, 0.4, 2.8];
    let selection = named("Sapphire").with_body_color(Some(yellow));
    let resolved = resolved(Some(selection.clone()), Some(9.0), None);

    let got = resolve(&db, entry_id, &resolved, StoredMaterials::empty(), &[], Some(1.76))
        .expect("Sapphire resolves");

    assert_eq!(got.name, "Sapphire");
    assert_eq!(got.source, CatalogueMaterialSource::DesignFile);
    assert_eq!(got.girdle_mm, 9.0);
    let traced = selection.apply_overrides(GemMaterial::by_name("Sapphire").unwrap());
    assert_eq!(got.material.absorption, traced.absorption);
    assert_ne!(
        got.material.absorption,
        GemMaterial::by_name("Sapphire").unwrap().absorption,
        "the body color replaced the species' own absorption"
    );
    assert_eq!(
        got.material,
        render_setup::material_for_stone(traced, 9.0, &planes())
    );
    assert_eq!(
        state(&db, entry_id),
        PreviewMaterialState {
            name: Some("Sapphire".to_string()),
            girdle_mm: Some(9.0),
            source: PreviewMaterialSource::DesignFile,
        }
    );
}

/// The refractive-index override moves the species' curve to the typed value, as it
/// does in the viewport.
#[test]
fn the_refractive_index_override_applies() {
    let (db, entry_id) = db_with_one_entry();
    let selection = MaterialSelection {
        refractive_index_override: Some(1.66),
        ..named("Quartz")
    };
    let got = resolve(
        &db,
        entry_id,
        &resolved(Some(selection), None, None),
        StoredMaterials::empty(),
        &[],
        Some(1.54),
    )
    .expect("Quartz resolves");
    let curve = got.material.dispersion;
    let own = GemMaterial::by_name("Quartz").unwrap().dispersion;
    let shift = 1.66 - f64::from(own.evaluate(589.3));
    for nm in [420.0_f32, 589.3, 620.0] {
        let error = f64::from(curve.evaluate(nm)) - (f64::from(own.evaluate(nm)) + shift);
        assert!(error.abs() < 2e-6, "{nm} nm: {error:e}");
    }
    assert!(
        curve.evaluate(420.0) - curve.evaluate(620.0) > 0.005,
        "the curve is not flat: {curve:?}"
    );
}

/// Tourmaline's `n_e` would be 0.989 at a typed 1.01, so the design has no file material
/// (and no snapshot can stand in for it); 1.70 resolves.
#[test]
fn an_index_the_material_cannot_take_gives_no_design_file_material() {
    let typed = |index| MaterialSelection {
        refractive_index_override: Some(index),
        ..named("Tourmaline")
    };
    let snapshot = CustomMaterialSnapshot::new(1.74, 0.02, 0.0, None, "Cubic", "Isotropic");
    for snapshot in [None, Some(&snapshot)] {
        assert!(matches!(
            design_file_material(&typed(1.01), snapshot, &[], None),
            FileMaterial::Refused(MaterialProblem::IndexDoesNotFit { material, index })
                if material == "Tourmaline" && index.to_bits() == 1.01_f64.to_bits()
        ));
    }
    assert!(matches!(design_file_material(&typed(1.70), None, &[], None), FileMaterial::Found { .. }));
}

/// A design naming a custom material the vault has uses that material (custom
/// over built-in), unsized when the file sets no girdle width.
#[test]
fn a_design_naming_a_custom_material_uses_the_vaults_one() {
    let (db, entry_id) = db_with_one_entry();
    let custom = [garnet()];
    let got = resolve(
        &db,
        entry_id,
        &resolved(Some(named("my garnet")), None, None),
        &StoredMaterials::of(Vec::from(custom)),
        &[],
        Some(1.54),
    )
    .expect("the custom material resolves");

    assert_eq!(got.name, "my garnet");
    assert_eq!(got.source, CatalogueMaterialSource::DesignFile);
    assert_eq!(got.girdle_mm, 0.0);
    assert_eq!(
        got.material,
        render_setup::material_for_stone(garnet(), 0.0, &planes())
    );
    assert_eq!(state(&db, entry_id).girdle_mm, None);
}


/// A material the vault lacks is rebuilt from the design file's snapshot, with the
/// selection's overrides on top.
#[test]
fn a_missing_custom_material_is_rebuilt_from_the_snapshot() {
    let (db, entry_id) = db_with_one_entry();
    let snapshot = CustomMaterialSnapshot::new(1.74, 0.02, 0.0, None, "Cubic", "Isotropic");
    let selection = MaterialSelection {
        refractive_index_override: Some(1.80),
        ..named("My Garnet")
    };
    let got = resolve(
        &db,
        entry_id,
        &resolved(Some(selection.clone()), Some(8.0), Some(snapshot.clone())),
        StoredMaterials::empty(),
        &[],
        Some(1.54),
    )
    .expect("the snapshot restores the material");

    assert_eq!(got.name, "My Garnet");
    assert_eq!(got.source, CatalogueMaterialSource::DesignFile);
    let expected = selection.apply_overrides(
        pleochroma_cut_core::native::try_gem_material_from_custom_snapshot("My Garnet", &snapshot)
            .expect("usable"),
    );
    assert_eq!(
        got.material,
        render_setup::material_for_stone(expected, 8.0, &planes())
    );
    let curve = got.material.dispersion;
    assert!((f64::from(curve.evaluate(589.3)) - 1.80).abs() < 2e-6);
    assert!(
        curve.evaluate(450.0) > 1.80,
        "the snapshot's dispersion stays"
    );

    // The vault's own material wins over the snapshot when both exist.
    let (db, entry_id) = db_with_one_entry();
    let vault_garnet = GemMaterial::new_custom("My Garnet", 1.70, 0.0, 0.0, [0.0; 3]);
    let got = resolve(
        &db,
        entry_id,
        &resolved(Some(named("My Garnet")), None, Some(snapshot)),
        &StoredMaterials::of(vec![vault_garnet.clone()]),
        &[],
        Some(1.54),
    )
    .expect("resolves");
    assert_eq!(
        got.material,
        render_setup::material_for_stone(vault_garnet, 0.0, &planes())
    );
}

/// A design that names no material falls back to the refractive-index pick, unsized:
/// the persisted name, material and width are those of `pick_balanced_material` and
/// `material_for_stone` at width 0.
#[test]
fn a_design_without_a_material_name_keeps_the_refractive_index_pick() {
    let (db, entry_id) = db_with_one_entry();
    let got = resolve(
        &db,
        entry_id,
        &resolved(Some(MaterialSelection::none()), None, None),
        StoredMaterials::empty(),
        &quartz_only(),
        Some(1.544),
    )
    .expect("Quartz fits");

    assert_eq!(got.name, "Quartz");
    assert_eq!(got.source, CatalogueMaterialSource::RefractiveIndex);
    assert_eq!(got.girdle_mm, 0.0);
    assert_eq!(
        got.material,
        render_setup::material_for_stone(GemMaterial::by_name("Quartz").unwrap(), 0.0, &planes())
    );
    assert_eq!(
        state(&db, entry_id),
        PreviewMaterialState {
            name: Some("Quartz".to_string()),
            girdle_mm: None,
            source: PreviewMaterialSource::RefractiveIndex,
        }
    );

    // The angle-table path has no material selection at all: the same answer.
    let (db, entry_id) = db_with_one_entry();
    let angle_table = CataloguePlanes {
        source: CataloguePlanesSource::AngleTable,
        ..resolved(None, None, None)
    };
    let again = resolve(&db, entry_id, &angle_table, StoredMaterials::empty(), &quartz_only(), Some(1.544))
        .expect("Quartz fits");
    assert_eq!(again.material, got.material);
    assert_eq!(again.name, got.name);
}

/// A design file that sets no Crystal Axis gets the plain size rule's material unchanged
/// (a Tourmaline keeps its built-in axis); one that sets an axis orients the stone with it.
#[test]
fn a_design_files_crystal_axis_orients_its_thumbnail_material() {
    let (db, entry_id) = db_with_one_entry();
    let plain = resolved(Some(named("Tourmaline")), Some(9.0), None);
    let got = resolve(&db, entry_id, &plain, StoredMaterials::empty(), &[], Some(1.62))
        .expect("Tourmaline resolves");
    assert_eq!(
        got.material,
        render_setup::material_for_stone(
            GemMaterial::by_name("Tourmaline").unwrap(),
            9.0,
            &planes()
        ),
        "no axis set: the plain size rule"
    );

    let with_axis = CataloguePlanes {
        render_effects: StoneRenderEffects {
            c_axis_override_enabled: true,
            c_axis_tilt_deg: 0.0,
            c_axis_azimuth_deg: 0.0,
            ..StoneRenderEffects::default()
        },
        ..plain
    };
    let (db, entry_id) = db_with_one_entry();
    let oriented = resolve(&db, entry_id, &with_axis, StoredMaterials::empty(), &[], Some(1.62))
        .expect("Tourmaline resolves");
    assert_eq!(oriented.material.c_axis, glam::Vec3::Y);
    assert_ne!(oriented.material, got.material);
}

/// A name that resolves nowhere and has no snapshot does not refuse the design (the
/// viewport would): the refractive-index pick renders it.
#[test]
fn a_name_that_resolves_nowhere_falls_through_to_the_pick() {
    let (db, entry_id) = db_with_one_entry();
    let got = resolve(
        &db,
        entry_id,
        &resolved(Some(named("Deleted Custom Garnet")), None, None),
        StoredMaterials::empty(),
        &quartz_only(),
        Some(1.544),
    )
    .expect("the pick renders it");
    assert_eq!(got.name, "Quartz");
    assert_eq!(got.source, CatalogueMaterialSource::RefractiveIndex);
}

/// The pick is sized by the file's girdle width too, and the size is recorded
/// beside the pick (which stays write-once).
#[test]
fn the_pick_is_sized_by_the_files_girdle_diameter() {
    let (db, entry_id) = db_with_one_entry();
    let got = resolve(
        &db,
        entry_id,
        &resolved(Some(MaterialSelection::none()), Some(9.0), None),
        StoredMaterials::empty(),
        &quartz_only(),
        Some(1.544),
    )
    .expect("Quartz fits");

    assert_eq!(got.source, CatalogueMaterialSource::RefractiveIndex);
    assert_eq!(got.girdle_mm, 9.0);
    assert_eq!(
        got.material,
        render_setup::material_for_stone(GemMaterial::by_name("Quartz").unwrap(), 9.0, &planes())
    );
    assert_eq!(
        state(&db, entry_id),
        PreviewMaterialState {
            name: Some("Quartz".to_string()),
            girdle_mm: Some(9.0),
            source: PreviewMaterialSource::RefractiveIndex,
        }
    );
}

/// The design file is the authority: a later resolution overwrites the material an
/// earlier one persisted, and a design whose file stops naming one forgets it and
/// takes the pick.
#[test]
fn the_design_file_overwrites_and_a_dropped_name_is_forgotten() {
    let (db, entry_id) = db_with_one_entry();
    let candidates = quartz_only();
    let named_sapphire = resolved(Some(named("Sapphire")), Some(9.0), None);
    let first = resolve(&db, entry_id, &named_sapphire, StoredMaterials::empty(), &candidates, Some(1.544))
        .expect("resolves");
    assert_eq!(first.name, "Sapphire");

    let named_ruby = resolved(Some(named("Ruby")), None, None);
    let second = resolve(&db, entry_id, &named_ruby, StoredMaterials::empty(), &candidates, Some(1.544))
        .expect("resolves");
    assert_eq!(second.name, "Ruby");
    assert_eq!(state(&db, entry_id).name.as_deref(), Some("Ruby"));
    assert_eq!(state(&db, entry_id).girdle_mm, None);

    let unnamed = resolved(Some(MaterialSelection::none()), None, None);
    let third = resolve(&db, entry_id, &unnamed, StoredMaterials::empty(), &candidates, Some(1.544))
        .expect("the pick resolves");
    assert_eq!(third.name, "Quartz");
    assert_eq!(third.source, CatalogueMaterialSource::RefractiveIndex);
    assert_eq!(
        state(&db, entry_id).source,
        PreviewMaterialSource::RefractiveIndex
    );
}

/// `design_file_material` is the shared first rule, also the library detail view's.
#[test]
fn design_file_material_names_nothing_for_an_unnamed_or_unresolvable_selection() {
    assert!(matches!(design_file_material(&MaterialSelection::none(), None, &[], None), FileMaterial::Unnamed));
    assert!(matches!(design_file_material(&named("   "), None, &[], None), FileMaterial::Unnamed));
    assert!(matches!(
        design_file_material(&named("Nowhere At All"), None, &[], None),
        FileMaterial::Refused(MaterialProblem::NotInCatalog(name)) if name == "Nowhere At All"
    ));
    let FileMaterial::Found { name, material } = design_file_material(&named("Quartz"), None, &[], None)
    else {
        panic!("Quartz resolves");
    };
    assert_eq!(name, "Quartz");
    assert_eq!(material.name, "Quartz");
}

pub(super) fn stamp(db: &Mutex<Database>, entry_id: i64) -> Option<i64> {
    lock(db)
        .entry_updated_at(entry_id)
        .expect("the stamp reads")
}

/// The material's own first write moves the stamp, and the checked resolution
/// hands back the stamp after it: a result saved under it is stored on the FIRST pass, a
/// result saved under the stamp read before the resolution is refused.
#[test]
fn the_checked_resolution_returns_the_stamp_after_its_own_writes() {
    let (db, entry_id) = db_with_one_entry();
    let before = stamp(&db, entry_id);
    let resolved = resolved(Some(named("Sapphire")), Some(9.0), None);

    let CheckedMaterial::Material { stamp: after, .. } = catalogue_material_checked(
        &db,
        entry_id,
        before,
        &resolved,
        StoredMaterials::empty(),
        RiPick {
            candidates: &[],
            target_ri: Some(1.76),
            cancel: &|| false,
        },
    )
    .unwrap() else {
        panic!("Sapphire resolves");
    };
    assert_eq!(after, stamp(&db, entry_id));
    assert!(after > before, "storing the material moved the stamp");

    let save = |expected| {
        lock(&db)
            .save_preview_images(entry_id, Some(&[1]), Some(&[2]), 1, "fp", expected)
            .unwrap()
    };
    assert!(
        !save(before),
        "a result keyed on the stamp read before the write is refused"
    );
    assert!(
        save(after),
        "a result keyed on the returned stamp is stored"
    );

    // The same resolution again changes nothing: the stamp stays.
    let CheckedMaterial::Material { stamp: again, .. } = catalogue_material_checked(
        &db,
        entry_id,
        after,
        &resolved,
        StoredMaterials::empty(),
        RiPick {
            candidates: &[],
            target_ri: Some(1.76),
            cancel: &|| false,
        },
    )
    .unwrap() else {
        panic!("resolves again");
    };
    assert_eq!(again, after);
}

/// The material writes of this window's batches (the design file's
/// material, its removal, the refractive-index pick) move the stamp but keep the design, so a
/// result for the revision loaded before them is still stored. Fails for the write that is
/// not recorded.
#[test]
fn the_batch_material_writes_keep_the_loaded_revision_storable() {
    use crate::gui::library::own_writes;
    let directory = tempfile::tempdir().expect("a scratch folder");
    let path = directory.path().join("vault.sqlite");
    let db = Database::new(path.to_str()).expect("the library opens");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Own material".to_string(),
                url: "local://own-material.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves");
    let from = own_writes::loaded(&db, entry_id);
    let db = Mutex::new(db);
    let candidates = quartz_only();
    // First the file's material is stored; then the file names none, so it is removed and the
    // refractive-index pick is stored.
    for material in [Some(named("Sapphire")), None] {
        let expected = stamp(&db, entry_id);
        let checked = catalogue_material_checked(
            &db,
            entry_id,
            expected,
            &resolved(material, Some(9.0), None),
            StoredMaterials::empty(),
            RiPick {
                candidates: &candidates,
                target_ri: Some(1.545),
                cancel: &|| false,
            },
        )
        .expect("resolves");
        assert!(matches!(checked, CheckedMaterial::Material { .. }));
        assert!(own_writes::takes_a_result(&lock(&db), &from));
    }
    assert_ne!(own_writes::loaded(&lock(&db), entry_id), from, "rows moved");
}

/// A design that changed after the caller read it (a stamp that is not the expected one) is
/// reported as moved, and nothing is written for it.
#[test]
fn a_moved_stamp_is_reported_and_nothing_is_written() {
    let (db, entry_id) = db_with_one_entry();
    let stale = stamp(&db, entry_id);
    lock(&db)
        .rename_diagram_entry(entry_id, "Renamed since")
        .unwrap();
    assert_ne!(stamp(&db, entry_id), stale, "the rename moved the stamp");
    let after_rename = stamp(&db, entry_id);

    let got = catalogue_material_checked(
        &db,
        entry_id,
        stale,
        &resolved(Some(named("Sapphire")), Some(9.0), None),
        StoredMaterials::empty(),
        RiPick {
            candidates: &[],
            target_ri: Some(1.76),
            cancel: &|| false,
        },
    )
    .unwrap();
    assert!(matches!(got, CheckedMaterial::Moved));
    assert_eq!(state(&db, entry_id), PreviewMaterialState::default());
    assert_eq!(stamp(&db, entry_id), after_rename);
}

#[test]
fn the_render_width_preserves_positive_f32_boundaries_and_rounds_once() {
    for width in [f32::from_bits(1), f32::MIN_POSITIVE, 7.0, f32::MAX] {
        assert_eq!(render_width_mm(f64::from(width)).to_bits(), width.to_bits());
    }
    assert_eq!(render_width_mm(8.1).to_bits(), 8.1_f32.to_bits());
}

#[test]
fn invalid_or_unrepresentable_widths_size_the_material_as_unset() {
    let design = resolved(Some(named("Sapphire")), None, None);
    let stone = GemMaterial::by_name("Sapphire").unwrap();
    let expected = render_setup::material_for_stone(stone.clone(), 0.0, &design.planes);
    for width in [
        0.0,
        -0.0,
        -1.0,
        f64::NAN,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::MIN_POSITIVE,
        f64::from(f32::MAX) * 2.0,
    ] {
        assert_eq!(
            render_width_mm(width).to_bits(),
            0.0_f32.to_bits(),
            "{width}"
        );
        assert_eq!(sized(stone.clone(), width, &design), expected, "{width}");
    }
}

mod zones;
