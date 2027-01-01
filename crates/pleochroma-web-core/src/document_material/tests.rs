//! Tests of the custom-material data of an open design.

use super::*;
use crate::custom_material_store::commit::stored_for_save;
use pleochroma_cut_core::templates::TEMPLATES;
use pleochroma_editor::{
    EditorSession, cut_sheet::SheetMaterials, material_editor::LibraryMaterialRecord,
    view_model::yield_report::yield_report_texts_from_solved,
};

/// A stored library material with a recorded gravity and default axis.
fn stored(name: &str, refractive_index: f32) -> StoredCustomMaterial {
    stored_for_save(
        LibraryMaterialRecord {
            name: name.to_owned(),
            refractive_index,
            dispersion: 0.014,
            specific_gravity: Some(3.9),
            c_axis_tilt_deg: Some(30.0),
            c_axis_azimuth_deg: Some(120.0),
            ..LibraryMaterialRecord::default()
        },
        None,
        None,
    )
}

fn design(material: &str) -> Design {
    let template = &TEMPLATES[0];
    let spec = template.fresh_spec(template.default_material_selection());
    let mut session = EditorSession::from_template(spec, 1);
    session.design.material.name = Some(material.to_owned());
    session.design.girdle_diameter_mm = Some(6.5);
    session.design
}

fn file_data(mean_ri: f64) -> CustomMaterialSnapshot {
    CustomMaterialSnapshot::new(mean_ri, 0.02, 0.0, Some(2.5), "Cubic", "Isotropic")
}

/// The notes sentence leaves out what another sentence of the message already says, and
/// there is no sentence for no note.
#[test]
fn load_notes_are_one_sentence_without_what_is_already_said() {
    let notes = ["One.".to_owned(), "Two.".to_owned()];
    assert_eq!(
        load_notes_sentence(&notes, None).as_deref(),
        Some("Notes: One; Two.")
    );
    assert_eq!(
        load_notes_sentence(&notes, Some("Carried. One.")).as_deref(),
        Some("Notes: Two.")
    );
    assert_eq!(load_notes_sentence(&notes, Some("One. Two.")), None);
    assert_eq!(load_notes_sentence(&[], None), None);
}

/// Fails when a stored material the design names leaves its autosave behind, or when a
/// material the design only carries a copy of rewrites it.
#[test]
fn an_autosave_follows_the_material_the_design_names() {
    assert!(autosave_follows(&design("My Ametrine"), "my ametrine"));
    assert!(!autosave_follows(
        &design("My Ametrine (from design file)"),
        "My Ametrine"
    ));
    assert!(!autosave_follows(&design("Sapphire"), "My Ametrine"));
}

/// The data of `name` carried beside the library `records`.
fn carried(name: &str, records: &[StoredCustomMaterial]) -> Carried {
    carry_file_material(name.to_owned(), file_data(1.62), records, &[], None, || {
        "one".to_owned()
    })
    .expect("the file's data differs from the library's")
}

/// Fails when a built-in or unnamed design carries data, a library name is matched by case, or
/// the carried material's selection name reaches the library.
#[test]
fn a_name_is_judged_by_the_document_then_the_library() {
    let records = [stored("My Glass", 1.7)];
    let carried = carried("My Glass", &records).material;
    let embedded = Some(&carried.embedded);
    let judge = |name| material_data(name, embedded, &records);
    assert!(matches!(judge(None), MaterialData::Plain));
    assert!(matches!(judge(Some("Sapphire")), MaterialData::Plain));
    assert!(matches!(judge(Some("my glass")), MaterialData::Library(_)));
    assert!(matches!(
        judge(Some("My Glass (from design file)")),
        MaterialData::Embedded(_)
    ));
    assert!(matches!(
        judge(Some("Other")),
        MaterialData::Missing("Other")
    ));
}

/// Fails when a file's equal data is carried beside the library's material, or other data is
/// not carried.
#[test]
fn equal_data_stays_on_the_library_material() {
    let records = [stored("My Glass", 1.7)];
    let held = record_snapshot(&records[0]).expect("snapshots");
    assert!(
        carry_file_material("my glass".to_owned(), held, &records, &[], None, || {
            "one".to_owned()
        })
        .is_none()
    );
    let other = carried("My Glass", &records);
    assert_eq!(
        other.material.embedded.selection_name,
        "My Glass (from design file)"
    );
    assert_eq!(
        other.note,
        "'My Glass' uses the embedded material from this file."
    );
    assert!(!other.problem);
    assert!(!library_holds(&records, &other.material.embedded));
}

/// What [`brought_materials`] takes for one pair of compared designs.
struct Pair {
    first: Design,
    second: Design,
    brought: Vec<GemMaterial>,
}

impl Pair {
    /// The two designs' material names after the call.
    fn names(&self) -> [&str; 2] {
        [&self.first, &self.second].map(|d| d.material.name.as_deref().unwrap_or_default())
    }
}

fn compared(
    [mut first, mut second]: [Design; 2],
    data: [Option<CustomMaterialSnapshot>; 2],
    records: &[StoredCustomMaterial],
    held: &[CarriedMaterial],
) -> Pair {
    let [first_data, second_data] = data;
    let mut next = 0;
    let brought = brought_materials(
        [(&mut first, first_data), (&mut second, second_data)],
        records,
        held,
        &[],
        || {
            next += 1;
            next.to_string()
        },
    );
    Pair {
        first,
        second,
        brought,
    }
}

/// Fails when a comparison brings a material twice, not at all, or one the library or the
/// document holds already.
#[test]
fn two_compared_designs_bring_their_materials_and_leave_the_document() {
    let glass = || design("My Glass");
    let mine = || Some(file_data(1.62));
    let renamed = "My Glass (from design file)";

    let plain = compared(
        [design("Sapphire"), design("Ruby")],
        [None, None],
        &[],
        &[],
    );
    assert_eq!(plain.brought.len(), 0);
    assert_eq!(plain.names(), ["Sapphire", "Ruby"]);

    let one = compared([glass(), glass()], [mine(), None], &[], &[]);
    assert_eq!(one.brought.len(), 1);
    assert_eq!(one.names(), [renamed, "My Glass"]);
    assert_eq!(one.brought[0].name, renamed);

    let same = compared([glass(), glass()], [mine(), mine()], &[], &[]);
    assert_eq!(same.brought.len(), 1);
    assert_eq!(same.names(), [renamed, renamed]);

    let two = compared([glass(), glass()], [mine(), Some(file_data(1.70))], &[], &[]);
    assert_eq!(two.brought.len(), 2);
    assert_ne!(two.brought[0].name, two.brought[1].name);
    assert_eq!(
        two.names(),
        [two.brought[0].name.as_str(), two.brought[1].name.as_str()]
    );

    let records = [stored("My Glass", 1.7)];
    let held = record_snapshot(&records[0]).expect("snapshots");
    let library = compared(
        [glass(), glass()],
        [Some(held.clone()), Some(held)],
        &records,
        &[],
    );
    assert_eq!(library.brought.len(), 0);
    assert_eq!(library.names(), ["My Glass", "My Glass"]);

    let document = [carried("My Glass", &[]).material];
    let again = compared([glass(), glass()], [mine(), None], &[], &document);
    assert_eq!(again.brought.len(), 0);
    assert_eq!(again.names(), [renamed, "My Glass"]);

    // Data this build cannot use names the design's material and brings nothing.
    let unusable = compared([glass(), glass()], [Some(file_data(0.5)), None], &[], &[]);
    assert_eq!(unusable.brought.len(), 0);
    assert_eq!(unusable.names(), [renamed, "My Glass"]);
}

/// Fails when a file's per-axis curves in the wrong order are left out without a word.
#[test]
fn carried_curves_in_the_wrong_order_are_said() {
    let mut snapshot =
        CustomMaterialSnapshot::new(1.76, 0.02, -0.008, None, "Trigonal", "UniaxialNegative");
    // Above the ordinary curve of a negative material at every wavelength.
    snapshot.dispersion_model_e = Some(pleochroma_formats::native::DispersionModelDto::Cauchy {
        a: 1.8,
        b: 0.0105,
        c: 0.0,
    });
    let carried = carry_file_material("Crossed".to_owned(), snapshot, &[], &[], None, || {
        "one".to_owned()
    })
    .expect("carried");
    assert!(carried.problem);
    assert!(carried.material.optics.is_some(), "the material is used");
    assert!(
        carried
            .note
            .contains("The custom material's per-axis curves are not used. At 380 nm"),
        "{}",
        carried.note
    );
}

/// Fails when a save writes the selection name, the library's data for a carried material, stale
/// data for a library material, or nothing is said of a name without data.
#[test]
fn a_file_names_and_carries_the_material_of_now() {
    let mut records = [stored("My Glass", 1.7)];
    let carried = carried("My Glass", &records).material;
    let embedded = Some(&carried.embedded);

    let file =
        file_material(&design("My Glass (from design file)"), embedded, &records).expect("written");
    assert_eq!(file.design.material.name.as_deref(), Some("My Glass"));
    assert_eq!(file.snapshot, Some(file_data(1.62)));
    assert_eq!(file.missing, None);

    records[0].record.refractive_index = 1.9;
    let file = file_material(&design("My Glass"), embedded, &records).expect("written");
    assert_eq!(
        file.snapshot.expect("carried").mean_ri.to_bits(),
        f64::from(1.9_f32).to_bits()
    );

    let file = file_material(&design("Nobody's"), None, &records).expect("written");
    assert_eq!(file.snapshot, None);
    assert_eq!(file.missing.as_deref(), Some("Nobody's"));
}

/// Fails when a sheet of a carried material takes the library's optics, gravity or default axis,
/// or a library material's gravity does not reach the carat estimate.
#[test]
fn printed_figures_come_from_the_named_materials_own_data() {
    let records = [stored("My Glass", 1.7)];
    let catalogue = [records[0].record.as_library().gem_material()];
    let carried = carried("My Glass", &records).material;
    let mut custom = catalogue.to_vec();
    custom.extend(carried.optics.clone());

    let printed = printed_material(
        &design("My Glass (from design file)"),
        Some(&carried.embedded),
        &records,
        &custom,
    )
    .expect("printed");
    assert_eq!(printed.design.material.name.as_deref(), Some("My Glass"));
    assert_eq!(printed.specific_gravity, [("My Glass".to_owned(), 2.5)]);
    assert_eq!(printed.default_orientation, None);
    let named: Vec<&GemMaterial> = printed
        .custom
        .iter()
        .filter(|gem| gem.name == "My Glass")
        .collect();
    assert_eq!(named.len(), 1);
    assert!((named[0].dispersion.n_d() - 1.62).abs() < 1e-3);

    let library = design("My Glass");
    let printed = printed_material(&library, None, &records, &catalogue).expect("printed");
    let tilt = printed
        .default_orientation
        .expect("the stored default")
        .axis
        .tilt_deg();
    assert!((tilt - 30.0).abs() < 1e-9);
    let solved = library.solve().expect("the template solves");
    let (_, carat, gravity, _) = yield_report_texts_from_solved(
        &library,
        &solved,
        SheetMaterials {
            custom: &catalogue,
            specific_gravity: &printed.specific_gravity,
        },
    );
    assert_eq!(gravity, "3.900");
    assert!(carat.ends_with(" ct (est.)"), "{carat:?}");
}

/// Fails when the stamp of a library material misses its optics or pattern, or a carried
/// material is stamped like the library's of its name.
#[test]
fn the_optics_stamp_follows_the_data_in_use() {
    let record = stored("My Glass", 1.7);
    let stamp = |record: &StoredCustomMaterial| {
        material_data(Some("My Glass"), None, std::slice::from_ref(record)).optics_stamp()
    };
    let base = stamp(&record).expect("a record has a stamp");
    let mut later = record.clone();
    later.updated_ms += 1.0;
    assert_eq!(stamp(&later).as_deref(), Some(base.as_str()));
    let mut optics = record.clone();
    optics.record.refractive_index = 1.75;
    let mut pattern = record.clone();
    pattern.pattern_json = Some("{}".to_owned());
    for edited in [&optics, &pattern] {
        assert_ne!(stamp(edited).as_deref(), Some(base.as_str()));
    }

    let records = [record];
    let carried = carried("My Glass", &records).material;
    let own = material_data(
        Some("My Glass (from design file)"),
        Some(&carried.embedded),
        &records,
    )
    .optics_stamp();
    assert!(own.is_some());
    assert_ne!(own.as_deref(), Some(base.as_str()));
}
