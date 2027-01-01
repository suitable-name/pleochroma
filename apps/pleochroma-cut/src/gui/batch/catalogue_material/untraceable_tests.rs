use super::{
    tests::{db_with_one_entry, named, quartz_only, resolved, stamp, state},
    *,
};
use crate::bridge::preview_render::ri_candidates;
use pleochroma_vault::model::{
    entry::FacetingDiagramEntry,
    tilt_curves::{
        AxisTiltCurves, TILT_CURVE_AXIS_COUNT, TILT_CURVE_POINTS_PER_AXIS, TILT_FIGURE_MODEL,
        TiltPerformanceCurves,
    },
};

fn typed(name: &str, index: f64) -> MaterialSelection {
    MaterialSelection {
        refractive_index_override: Some(index),
        ..named(name)
    }
}

fn snapshot(index: f64) -> CustomMaterialSnapshot {
    CustomMaterialSnapshot::new(index, 0.02, 0.0, None, "Cubic", "Isotropic")
}

fn pick(target_ri: Option<f64>, candidates: &[RiPresetCandidate]) -> RiPick<'_> {
    RiPick { target_ri, candidates, cancel: &|| false }
}

/// A file-backed library with one design, for a second connection to damage.
fn file_library() -> (tempfile::TempDir, std::path::PathBuf, Mutex<Database>, i64) {
    let directory = tempfile::tempdir().expect("a scratch folder");
    let path = directory.path().join("vault.sqlite");
    let db = Database::new(path.to_str()).expect("the library opens");
    let entry_id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Stamped".to_owned(),
                url: "local://stamped.asc".to_owned(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves");
    (directory, path, Mutex::new(db), entry_id)
}

#[test]
fn a_design_deleted_while_its_material_is_chosen_has_moved_on() {
    let quartz = quartz_only();
    let unnamed = || resolved(Some(MaterialSelection::none()), None, None);
    let cases = [
        (resolved(Some(named("Sapphire")), Some(9.0), None), &[][..], Some(1.76)),
        (unnamed(), &quartz[..], Some(1.544)),
        (unnamed(), &quartz[..], None),
    ];
    for (design, candidates, target_ri) in cases {
        let (db, entry_id) = db_with_one_entry();
        let read_at = stamp(&db, entry_id);
        lock(&db).delete_diagram_entry(entry_id).expect("the design deletes");
        let got = catalogue_material_checked(
            &db,
            entry_id,
            read_at,
            &design,
            StoredMaterials::empty(),
            pick(target_ri, candidates),
        );
        assert!(matches!(got, Ok(CheckedMaterial::Moved)), "{got:?}");
    }
}

#[test]
fn a_stamp_that_was_never_set_is_compared_as_none() {
    let (_directory, path, db, entry_id) = file_library();
    rusqlite::Connection::open(&path)
        .expect("a second connection opens")
        .execute("UPDATE diagram_entries SET updated_at = NULL", [])
        .expect("the stamp clears");
    let is = |id, expected| stamp_is(&lock(&db), id, expected).expect("the stamp reads");
    assert!(is(entry_id, None));
    assert!(!is(entry_id, Some(5)));
    assert!(!is(entry_id + 1, None));
}

#[test]
fn an_unreadable_stamp_is_still_an_error() {
    let (_directory, path, db, entry_id) = file_library();
    let read_at = stamp(&db, entry_id);
    let second = rusqlite::Connection::open(&path).expect("a second connection opens");
    pleochroma_vault::db::sqlite::register_sql_functions(&second).expect("the functions");
    second
        .execute("ALTER TABLE diagram_entries RENAME COLUMN updated_at TO gone", [])
        .expect("the column renames");
    let error = catalogue_material_checked(
        &db,
        entry_id,
        read_at,
        &resolved(Some(named("Sapphire")), Some(9.0), None),
        StoredMaterials::empty(),
        pick(Some(1.76), &[]),
    )
    .expect_err("the stamp cannot be read");
    assert!(error.to_string().contains("updated_at"), "{error}");
}

#[test]
fn the_file_material_says_which_of_three_it_is() {
    for selection in [MaterialSelection::none(), named(""), named("   ")] {
        assert!(matches!(design_file_material(&selection, None, &[], None), FileMaterial::Unnamed));
    }
    assert!(matches!(
        design_file_material(&named("Nowhere At All"), None, &[], None),
        FileMaterial::Refused(MaterialProblem::NotInCatalog(name)) if name == "Nowhere At All"
    ));
    assert!(matches!(
        design_file_material(&named("Quartz"), None, &[], None),
        FileMaterial::Found { name, .. } if name == "Quartz"
    ));
    let data = snapshot(1.90);
    for data in [None, Some(&data)] {
        assert!(matches!(
            design_file_material(&typed("Tourmaline", 1.01), data, &[], None),
            FileMaterial::Refused(MaterialProblem::IndexDoesNotFit { material, index })
                if material == "Tourmaline" && index.to_bits() == 1.01_f64.to_bits()
        ));
    }
    assert!(matches!(design_file_material(&typed("Tourmaline", 1.70), None, &[], None), FileMaterial::Found { .. }));

    for index in [1.0, f64::NAN] {
        for (name, snapshot) in [("Tourmaline", None), ("Tourmaline", Some(&data)), ("Embedded Stone", Some(&data))] {
            assert!(matches!(
                design_file_material(&typed(name, index), snapshot, &[], None),
                FileMaterial::Refused(MaterialProblem::IndexDoesNotFit { material, index: refused })
                    if material == name && refused.to_bits() == index.to_bits()
            ));
        }
        assert!(matches!(
            design_file_material(&typed("Missing Stone", index), None, &[], None),
            FileMaterial::Refused(MaterialProblem::NotInCatalog(name)) if name == "Missing Stone"
        ));
    }
    let garnet = GemMaterial::new_custom("My Garnet", 1.74, 0.02, 0.0, [0.0; 3]);
    for (custom, index) in [(std::slice::from_ref(&garnet), 1.74_f32), (&[][..], 1.90_f32)] {
        let FileMaterial::Found { material, .. } =
            design_file_material(&named("My Garnet"), Some(&data), custom, None)
        else {
            panic!("garnet resolves");
        };
        assert!((material.dispersion.n_d() - index).abs() < 0.0001);
    }
    let uniaxial = CustomMaterialSnapshot::new(1.76, 0.02, -0.02, None, "Trigonal", "UniaxialNegative");
    assert!(matches!(
        design_file_material(&typed("Embedded Stone", 1.01), Some(&uniaxial), &[], None),
        FileMaterial::Refused(MaterialProblem::IndexDoesNotFit { material, .. }) if material == "Embedded Stone"
    ));
}

#[derive(Debug)]
enum Expected {
    Material(&'static str, CatalogueMaterialSource),
    Skip(Untraceable),
}

#[test]
fn a_design_without_index_and_material_is_skipped_and_named() {
    use Expected::{Material, Skip};
    use Untraceable::{IndexDoesNotFit, NoMatch, NoMaterial, NotInLibrary};
    use PreviewMaterialSource::{DesignFile, RefractiveIndex, Unresolved};

    let quartz = || Material("Quartz", RefractiveIndex);
    let absent = || NotInLibrary("Deleted Custom Garnet".to_owned());
    let deleted = || Some(named("Deleted Custom Garnet"));
    let tourmaline = || Some(typed("Tourmaline", 1.01));
    let cases = vec![
        (None, None, None, None, Skip(NoMaterial)),
        (Some(named("")), None, None, None, Skip(NoMaterial)),
        (Some(named("   ")), None, None, None, Skip(NoMaterial)),
        (None, None, Some(1.544), None, quartz()),
        (None, None, Some(9.0), None, Skip(NoMatch)),
        (deleted(), None, None, None, Skip(absent())),
        (deleted(), None, Some(1.544), None, quartz()),
        (deleted(), Some(snapshot(0.5)), Some(1.544), None, Skip(absent())),
        (deleted(), Some(snapshot(1.74)), None, None, Material("Deleted Custom Garnet", DesignFile)),
        (tourmaline(), None, None, None, Skip(IndexDoesNotFit("Tourmaline".to_owned()))),
        (tourmaline(), None, Some(1.544), None, quartz()),
        // A stored pick that no built-in material answers to is made again.
        (None, None, Some(1.544), Some("Unobtainium"), quartz()),
    ];
    let materials = StoredMaterials::of(Vec::new());
    let candidates = quartz_only();
    for (selection, data, index, stored, expected) in cases {
        let (db, id) = db_with_one_entry();
        if let Some(name) = stored {
            lock(&db).set_preview_material(id, name, None, RefractiveIndex).expect("store old pick");
        }
        let result = catalogue_material_checked(
            &db, id, stamp(&db, id), &resolved(selection, None, data), &materials,
            pick(index, &candidates),
        ).expect("check material");
        match (result, expected) {
            (CheckedMaterial::Material { material, .. }, Material(name, source)) => {
                assert_eq!(material.name, name);
                assert_eq!(material.source, source);
            }
            (CheckedMaterial::Untraceable(why), Skip(expected)) => {
                assert_eq!(why, expected);
                assert_eq!(state(&db, id).source, Unresolved);
                let marks = lock(&db).unresolved_preview_materials().expect("marked rows");
                let expected_name = match expected {
                    NoMaterial | NoMatch | Untraceable::NeedsPathTraced => None,
                    NotInLibrary(_) => Some("Deleted Custom Garnet"),
                    IndexDoesNotFit(_) => Some("Tourmaline"),
                };
                assert_eq!(marks[0].name.as_deref(), expected_name);
                assert_eq!(
                    marks[0].fingerprint,
                    Some(untraceable_text(expected_name, None, index)),
                );
            }
            pair => panic!("material outcome differs: {pair:?}"),
        }
    }
}

/// Two lanes that pick for one design with the same stamp: the first stores its material, the
/// other is told that the design moved on and writes nothing.
#[test]
fn the_second_lane_that_picks_for_a_design_is_told_that_it_moved_on() {
    let (db, id) = db_with_one_entry();
    let read_at = stamp(&db, id);
    let unnamed = resolved(None, None, None);
    let candidates = quartz_only();
    let pick_once = || {
        catalogue_material_checked(
            &db, id, read_at, &unnamed, StoredMaterials::empty(), pick(Some(1.544), &candidates),
        )
        .expect("check material")
    };
    let CheckedMaterial::Material { material, stamp: stored } = pick_once() else {
        panic!("the first lane picks a material");
    };
    assert_eq!(material.name, "Quartz");
    assert!(matches!(pick_once(), CheckedMaterial::Moved));
    assert_eq!(state(&db, id).name.as_deref(), Some("Quartz"));
    assert_eq!(stamp(&db, id), stored);
}

/// Resolves `design` as a batch does, against the stamp stored now.
fn choose(
    db: &Mutex<Database>,
    entry_id: i64,
    design: &CataloguePlanes,
    candidates: &[RiPresetCandidate],
    target_ri: Option<f64>,
    cancel: &(dyn Fn() -> bool + Sync),
) -> CheckedMaterial {
    catalogue_material_checked(
        db,
        entry_id,
        stamp(db, entry_id),
        design,
        StoredMaterials::empty(),
        RiPick {
            candidates,
            target_ri,
            cancel,
        },
    )
    .expect("the material resolves")
}

fn unnamed_design(girdle_mm: Option<f64>) -> CataloguePlanes {
    resolved(Some(MaterialSelection::none()), girdle_mm, None)
}

/// A library holding the stored pick `name` as its one design's material.
fn with_pick(name: &str, source: PreviewMaterialSource) -> (Mutex<Database>, i64) {
    let (db, entry_id) = db_with_one_entry();
    lock(&db)
        .set_preview_material(entry_id, name, None, source)
        .expect("stores");
    (db, entry_id)
}

#[test]
fn resolving_a_settled_design_writes_nothing() {
    let directory = tempfile::tempdir().expect("a scratch folder");
    let path = directory.path().join("vault.sqlite");
    let db = Database::new(path.to_str()).expect("the library opens");
    let save = |title: &str| {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: format!("local://{title}.asc"),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves")
    };
    let ids = [save("a"), save("b"), save("c")];
    let db = Mutex::new(db);
    let cases = [
        (ids[0], resolved(Some(named("Sapphire")), Some(9.0), None), None),
        (ids[1], unnamed_design(Some(9.0)), Some(1.544)),
        (ids[2], unnamed_design(Some(9.0)), Some(3.9)),
    ];
    let run = || {
        cases
            .iter()
            .map(|(id, design, target_ri)| {
                match choose(&db, *id, design, &quartz_only(), *target_ri, &|| false) {
                    CheckedMaterial::Material { material, stamp } => {
                        (material.name.clone(), Some(material.material.clone()), stamp)
                    }
                    other => (format!("{other:?}"), None, stamp(&db, *id)),
                }
            })
            .collect::<Vec<_>>()
    };
    let first = run();
    assert_eq!(
        first[2].0,
        format!("{:?}", CheckedMaterial::Untraceable(Untraceable::NoMatch))
    );
    let second = rusqlite::Connection::open(&path).expect("a second connection opens");
    second.execute_batch("BEGIN IMMEDIATE;").expect("locks");
    assert_eq!(run(), first);
}

#[test]
fn an_old_name_goes_with_the_write_of_the_new_state() {
    let held = |name: &str, source| {
        picked_before(PreviewMaterialState {
            name: Some(name.to_string()),
            girdle_mm: None,
            source,
        })
    };
    assert_eq!(held("Sapphire", PreviewMaterialSource::DesignFile), None);
    assert_eq!(held("X", PreviewMaterialSource::Unresolved), None);
    assert_eq!(
        held("Quartz", PreviewMaterialSource::RefractiveIndex).as_deref(),
        Some("Quartz")
    );
    assert_eq!(picked_before(PreviewMaterialState::default()), None);

    let pick_at = |db: &Mutex<Database>, id, ri| {
        choose(db, id, &unnamed_design(None), &quartz_only(), Some(ri), &|| false)
    };
    let is_quartz = |db: &Mutex<Database>, id| {
        let now = state(db, id);
        assert_eq!(now.name.as_deref(), Some("Quartz"));
        assert_eq!(now.source, PreviewMaterialSource::RefractiveIndex);
    };
    let (db, id) = with_pick("Sapphire", PreviewMaterialSource::DesignFile);
    pick_at(&db, id, 1.544);
    is_quartz(&db, id);

    let (db, id) = with_pick("Sapphire", PreviewMaterialSource::DesignFile);
    let got = pick_at(&db, id, 3.9);
    assert!(
        matches!(got, CheckedMaterial::Untraceable(Untraceable::NoMatch)),
        "{got:?}"
    );
    let marked = state(&db, id);
    assert_eq!(marked.name, None);
    assert_eq!(marked.source, PreviewMaterialSource::Unresolved);

    pick_at(&db, id, 1.544);
    is_quartz(&db, id);
}

#[test]
fn a_cancelled_pick_stores_nothing() {
    let candidates = ri_candidates();
    let design = unnamed_design(None);
    let (db, id) = db_with_one_entry();
    let before = stamp(&db, id);
    let got = choose(&db, id, &design, &candidates, Some(1.77), &|| true);
    assert!(matches!(got, CheckedMaterial::Cancelled), "{got:?}");
    assert_eq!(state(&db, id), PreviewMaterialState::default());
    assert_eq!(stamp(&db, id), before);

    let (db, id) = with_pick("Sapphire", PreviewMaterialSource::DesignFile);
    let before = stamp(&db, id);
    let got = choose(&db, id, &design, &candidates, Some(1.77), &|| true);
    assert!(matches!(got, CheckedMaterial::Cancelled), "{got:?}");
    assert_eq!(state(&db, id).name.as_deref(), Some("Sapphire"));
    assert_eq!(state(&db, id).source, PreviewMaterialSource::DesignFile);
    assert_eq!(stamp(&db, id), before);

    let (db, id) = db_with_one_entry();
    choose(&db, id, &design, &quartz_only(), Some(1.544), &|| false);
    let got = choose(&db, id, &design, &quartz_only(), Some(1.544), &|| true);
    assert!(matches!(got, CheckedMaterial::Material { .. }), "{got:?}");
}

#[test]
fn a_design_deleted_during_the_pick_has_moved_on() {
    let candidates = ["Quartz", "Amethyst"].map(|name| RiPresetCandidate {
        name: name.to_string(),
        refractive_index: 1.545,
    });
    let (db, id) = db_with_one_entry();
    let deleted = std::sync::Once::new();
    let hook = || {
        deleted.call_once(|| {
            lock(&db)
                .delete_diagram_entry(id)
                .expect("the design deletes");
        });
        false
    };
    let got = choose(&db, id, &unnamed_design(None), &candidates, Some(1.545), &hook);
    assert!(matches!(got, CheckedMaterial::Moved), "{got:?}");
}

#[test]
fn a_stored_pick_this_build_does_not_know_is_picked_anew() {
    let design = unnamed_design(Some(9.0));
    let pick_of = |db: &Mutex<Database>, id| {
        match choose(db, id, &design, &quartz_only(), Some(1.544), &|| false) {
            CheckedMaterial::Material { material, stamp } => (*material, stamp),
            other => panic!("a material is chosen: {other:?}"),
        }
    };
    let (db, id) = with_pick("NoSuchStone", PreviewMaterialSource::RefractiveIndex);
    let before = stamp(&db, id);
    let (material, after) = pick_of(&db, id);
    assert_eq!(material.name, "Quartz");
    assert_eq!(material.source, CatalogueMaterialSource::RefractiveIndex);
    assert_eq!(material.girdle_mm, 9.0);
    assert_eq!(
        state(&db, id),
        PreviewMaterialState {
            name: Some("Quartz".to_string()),
            girdle_mm: Some(9.0),
            source: PreviewMaterialSource::RefractiveIndex,
        }
    );
    assert_eq!(after, stamp(&db, id));
    assert_ne!(after, before);
    let (again, stamp_again) = pick_of(&db, id);
    assert_eq!(again.material, material.material);
    assert_eq!(stamp_again, after);

    let (db, id) = with_pick("Sapphire", PreviewMaterialSource::RefractiveIndex);
    assert_eq!(pick_of(&db, id).0.name, "Sapphire");
    assert_eq!(state(&db, id).name.as_deref(), Some("Sapphire"));
}

#[test]
fn an_unknown_pick_without_a_fitting_index_is_marked() {
    for (target_ri, expected) in [
        (Some(9.0), Untraceable::NoMatch),
        (None, Untraceable::NoMaterial),
    ] {
        let (db, id) = with_pick("NoSuchStone", PreviewMaterialSource::RefractiveIndex);
        let at = stamp(&db, id);
        assert!(
            lock(&db)
                .save_preview_images(id, Some(&[1]), Some(&[2]), 1, "fp", at)
                .expect("the images save")
        );
        let got = choose(&db, id, &unnamed_design(None), &quartz_only(), target_ri, &|| false);
        assert_eq!(
            format!("{got:?}"),
            format!("{:?}", CheckedMaterial::Untraceable(expected))
        );
        let marked = state(&db, id);
        assert_eq!(marked.source, PreviewMaterialSource::Unresolved);
        assert_eq!(marked.name, None);
        assert_eq!(
            lock(&db).get_preview_images(id).expect("reads").front,
            None
        );
    }
}

#[test]
fn a_cancelled_new_pick_leaves_the_old_name() {
    let (db, id) = with_pick("NoSuchStone", PreviewMaterialSource::RefractiveIndex);
    let before = stamp(&db, id);
    let got = choose(&db, id, &unnamed_design(None), &ri_candidates(), Some(1.77), &|| true);
    assert!(matches!(got, CheckedMaterial::Cancelled), "{got:?}");
    assert_eq!(state(&db, id).name.as_deref(), Some("NoSuchStone"));
    assert_eq!(stamp(&db, id), before);
}

#[test]
fn a_candidate_that_is_no_built_in_material_is_not_drawn() {
    let candidates = [RiPresetCandidate {
        name: "Nowhere".to_string(),
        refractive_index: 1.545,
    }];
    let (db, id) = db_with_one_entry();
    let got = choose(&db, id, &unnamed_design(None), &candidates, Some(1.545), &|| false);
    assert!(
        matches!(
            &got,
            CheckedMaterial::Untraceable(Untraceable::NotInLibrary(name)) if name == "Nowhere"
        ),
        "{got:?}"
    );
}

#[test]
fn an_untraceable_design_clears_the_old_pick_results() {
    let (db, id) = db_with_one_entry();
    {
        let guard = lock(&db);
        guard.set_preview_material(id, "Quartz", None, CatalogueMaterialSource::RefractiveIndex).expect("store Quartz pick");
        let stamp = guard.entry_updated_at(id).expect("entry stamp");
        assert!(guard.save_preview_images(id, Some(b"front"), Some(b"top"), 1, "picture", stamp).expect("store pictures"));
        let axis = AxisTiltCurves {
            brilliance_pct: [0.0; TILT_CURVE_POINTS_PER_AXIS],
            extinction_pct: [0.0; TILT_CURVE_POINTS_PER_AXIS],
            windowing_pct: [0.0; TILT_CURVE_POINTS_PER_AXIS],
        };
        let curves = TiltPerformanceCurves { axes: [axis; TILT_CURVE_AXIS_COUNT] };
        let curves_stored = guard
            .save_tilt_curves(id, &curves, 1, "curves", TILT_FIGURE_MODEL, stamp)
            .expect("store curves");
        drop(guard);
        assert!(curves_stored);
    }
    let outcome = catalogue_material_checked(
        &db, id, stamp(&db, id), &resolved(None, None, None),
        StoredMaterials::empty(), pick(None, &quartz_only()),
    ).expect("write the mark");
    assert!(matches!(outcome, CheckedMaterial::Untraceable(Untraceable::NoMaterial)));
    assert_eq!(state(&db, id).source, CatalogueMaterialSource::Unresolved);
    let guard = lock(&db);
    let images = guard.get_preview_images(id).expect("read images");
    let curves = guard.get_tilt_curves(id).expect("read curves");
    drop(guard);
    assert!(images.front.is_none() && images.top.is_none());
    assert!(curves.is_none());
}

#[test]
fn a_material_mark_checks_the_current_stamp_and_a_fresh_pick_replaces_it() {
    for (index, previous, why) in [
        (None, None, Untraceable::NoMaterial),
        (Some(9.0), None, Untraceable::NoMatch),
        (Some(9.0), Some("Sapphire"), Untraceable::NoMatch),
    ] {
        let (db, id) = db_with_one_entry();
        if let Some(previous) = previous {
            lock(&db).set_preview_material(id, previous, None, CatalogueMaterialSource::DesignFile).expect("store file material");
        }
        let original = stamp(&db, id);
        let design = resolved(None, None, None);
        let candidates = quartz_only();
        let check = |expected, target| {
            catalogue_material_checked(&db, id, expected, &design,
                StoredMaterials::empty(), pick(target, &candidates)).expect("check material")
        };
        assert!(matches!(check(Some(original.unwrap_or(0) + 10), index), CheckedMaterial::Moved));
        assert_eq!(
            lock(&db).unresolved_preview_materials().expect("marks"),
            [] as [pleochroma_vault::model::preview::UnresolvedMaterial; 0]
        );
        assert!(matches!(check(original, index), CheckedMaterial::Untraceable(got) if got == why));
        let marked = stamp(&db, id);
        assert_ne!(marked, original);
        assert!(matches!(
            check(marked, Some(1.544)),
            CheckedMaterial::Material { material, stamp } if material.name == "Quartz" && stamp != marked
        ));
        assert_eq!(state(&db, id).source, CatalogueMaterialSource::RefractiveIndex);
        assert_eq!(
            lock(&db).unresolved_preview_materials().expect("marks"),
            [] as [pleochroma_vault::model::preview::UnresolvedMaterial; 0]
        );
    }
}
