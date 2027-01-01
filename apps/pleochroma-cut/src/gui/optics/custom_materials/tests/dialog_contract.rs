//! The desktop dialog against the save and validation contract it shares with the browser:
//! the rows are written through the same function the Save button runs, the templates, seeds
//! and reasons through the functions the dialog's callbacks run.

use super::{
    super::{
        curves::{SeedNumbers, seed_text},
        inclusions::{PhysicsForm, family_to_row},
        rules::{
            blocked_reason, dialog_checks, gravity_reason, gravity_value, template_index,
            template_view,
        },
        color_outdated,
        save::{commit_job, commit_material, name_problem},
        setup_delete_callback, setup_material_name_probe, setup_save_callback,
        transaction::{DraftRevision, EditorSource, fills_from_built_in, source_of},
    },
    *,
};
use crate::{
    MainWindow, MessageModel, ViewportModel,
    gui::{
        messages,
        optics::{
            draft_session::{DraftSession, Drafts},
            physics_state::PhysicsState,
        },
        rough_colour::test_store::{store_zones, watermelon},
    },
};
use pleochroma_cut_core::native::CustomMaterialSnapshot;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::material_editor::carried_material;
use slint::ComponentHandle;
use pleochroma::optics::inclusions::{CrystalDir, Family, FamilyKind};
use pleochroma_cut_core::material::{PerAxisDispersion, per_axis_dispersion_from_json};
use pleochroma_editor::material_editor::{CurvesForm, StructureForm, curves::curve_model};

mod template_zones;

/// The dialog form as the template entry `label` fills it, saved under `name`.
fn templated(label: &str, name: &str) -> CustomMaterialForm {
    let view = template_view(label);
    assert!(view.found, "{label} is a template");
    CustomMaterialForm {
        ri: view.ri,
        disp: view.disp,
        biref: view.biref,
        crystal_system_idx: view.crystal_system_idx,
        optical_character_idx: view.optical_character_idx,
        biaxial_delta_beta_alpha: view.biaxial_delta,
        ..form(name, view.color_idx, "")
    }
}

/// A Cauchy curve with the constant term `a` as typed.
fn cauchy(a: &str) -> Vec<String> {
    [a, "0.0040", "0", "", "", ""].map(str::to_owned).to_vec()
}

/// The sections with the two per-axis curves and nothing else.
fn curve_sections(curves: CurvesForm) -> PhysicsForm {
    PhysicsForm {
        curves,
        curves_filled: CurvesForm::default(),
        families: Vec::new(),
        structure: StructureForm::with_defaults(0, false),
    }
}

/// The constant term of a stored Cauchy curve.
fn constant(model: &DispersionModel) -> f32 {
    match model {
        DispersionModel::Cauchy { a, .. } => *a,
        other => panic!("not a Cauchy curve: {other:?}"),
    }
}

/// The constant terms of the stored curves of `name`: the extraordinary ray, or alpha and
/// gamma, to four places.
fn stored_constants(db: &Arc<Mutex<Database>>, name: &str) -> Vec<String> {
    let text = stored(db, name)
        .per_axis_dispersion_json
        .expect("curves stored");
    let constants = match per_axis_dispersion_from_json(&text).expect("readable curves") {
        PerAxisDispersion::Uniaxial(e) => vec![constant(&e)],
        PerAxisDispersion::Biaxial([alpha, gamma]) => vec![constant(&alpha), constant(&gamma)],
    };
    constants.iter().map(|a| format!("{a:.4}")).collect()
}

/// The revision of `name` as the dialog takes it.
fn capture(db: &Arc<Mutex<Database>>, name: &str) -> DraftRevision {
    DraftRevision::capture(&db.lock().unwrap(), name).expect("a revision")
}

fn carried_source() -> EditorSource {
    let snapshot = CustomMaterialSnapshot::new(1.62, 0.017, 0.0, None, "Cubic", "Isotropic");
    let carried = carried_material("Beryl", &snapshot, 7.0).expect("copies");
    EditorSource::Carried(Box::new(carried))
}

/// The check box of a refused save does not reach the next save.
#[test]
fn a_refused_save_leaves_nothing_for_the_next_one() {
    let (_directory, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Other", 3, "")).expect("saves");
    store_zones(&db.lock().unwrap(), "Other", &watermelon());
    let zone_row = || {
        db.lock()
            .unwrap()
            .load_material_zoning("Other")
            .unwrap()
            .expect("a zone row")
    };
    let before = zone_row();
    let kept = |relative_to_stone| CustomMaterialForm {
        relative_to_stone,
        ..form("Other", CUSTOM_KEEP_COLOR_INDEX, "")
    };

    let refused_form = CustomMaterialForm {
        relative_to_stone: Some(true),
        ..form("Diamond", 3, "")
    };
    let (_, refused) = commit_job(
        &db.lock().unwrap(),
        refused_form,
        Drafts::default(),
        None,
        7.0,
    );
    assert_eq!(
        refused.err().as_deref(),
        Some("'Diamond' is a built-in material name. Pick another name.")
    );
    assert_eq!(db.lock().unwrap().get_custom_materials().unwrap().len(), 1);

    for (choice, relative) in [(None, false), (Some(true), true)] {
        let mut source = EditorSource::Saved(capture(&db, "Other"));
        let destination = capture(&db, "Other");
        commit_material(
            &db.lock().unwrap(),
            kept(choice),
            &mut source,
            Some(destination),
            7.0,
        )
        .expect("saves");
        let row = zone_row();
        assert_eq!(row.relative_to_stone, relative, "{choice:?}");
        if choice.is_none() {
            assert_eq!(row, before, "the zone row is kept byte for byte");
        }
    }
}

/// The start by name and revision: what the source is and what it is called.
#[test]
fn the_source_says_what_the_dialog_was_opened_on() {
    let (_directory, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Mine", 3, "")).expect("saves");

    let mut saved = source_of("Mine", Some(capture(&db, "Mine")));
    assert!(matches!(saved, EditorSource::Saved(_)));
    assert_eq!(saved.material_name(), "Mine");
    assert!(saved.saved().is_some() && saved.saved_mut().is_some());

    let mut built_in = source_of(" ametrine ", None);
    assert!(matches!(&built_in, EditorSource::BuiltIn(name) if name == "Ametrine"));
    assert_eq!(built_in.material_name(), "Ametrine");
    assert!(built_in.saved().is_none() && built_in.saved_mut().is_none());

    for mut blank in [
        source_of("Nobody", None),
        source_of("", None),
        source_of("Nobody", Some(capture(&db, "Nobody"))),
    ] {
        assert!(matches!(blank, EditorSource::Blank));
        assert_eq!(blank.material_name(), "");
        assert!(blank.saved().is_none() && blank.saved_mut().is_none());
    }

    let carried = carried_source();
    assert_eq!(carried.material_name(), "");
    assert!(carried.saved().is_none());
}

/// The text of the message on screen, which is then dismissed.
fn take_message(ui: &MainWindow) -> String {
    let text = ui.global::<MessageModel>().get_text().to_string();
    messages::dismiss_test_window(ui);
    text
}

/// Both handlers refuse before anything is asked of the library.
#[test]
fn a_closed_editor_saves_and_deletes_nothing() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        messages::install(&ui);
        let (_directory, db, ctx) = setup();
        apply_custom_material_save(&db, &ctx, form("Mine", 3, "")).expect("saves");
        let drafts = DraftSession::default();
        let physics = Arc::new(Mutex::new(PhysicsState::open(
            "",
            [0.0; 3],
            "Mine",
            0.0,
            ChromophoreCatalogue::global(),
            0,
        )));
        setup_save_callback(&ui, &ctx, Arc::clone(&physics), &drafts);
        setup_delete_callback(&ui, &ctx, &drafts);
        let model = ui.global::<ViewportModel>();
        let save = || {
            model.invoke_save_custom_material(
                "Mine".into(),
                1.9,
                0.018,
                -0.008,
                3,
                3,
                2,
                0.0,
                0.0,
                false,
            );
        };
        model.set_material_editor_open(false);

        save();
        assert_eq!(take_message(&ui), "Open the Material Editor first.");
        model.invoke_delete_custom_material("Mine".into());
        assert_eq!(take_message(&ui), "Open the Material Editor first.");
        assert!(!model.get_material_saving());
        assert!((stored(&db, "Mine").refractive_index - 1.768).abs() < 1e-6);

        model.set_material_editor_open(true);
        model.invoke_delete_custom_material("Mine".into());
        assert_eq!(
            take_message(&ui),
            "This material is not saved yet."
        );

        // An error of the draft still stops the save of an open editor.
        model.set_material_draft_error("X".into());
        save();
        assert_eq!(take_message(&ui), "X");
        assert!((stored(&db, "Mine").refractive_index - 1.768).abs() < 1e-6);
    });
}

/// The numbers of the dialog belong to the zones the copy takes.
#[test]
fn a_zoned_built_in_opens_on_its_own_numbers() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let (_directory, db, ctx) = setup();
        apply_custom_material_save(&db, &ctx, form("Mine", 3, "")).expect("saves");
        let built_in = |name: &str| EditorSource::BuiltIn(name.to_owned());
        let rows = [
            (built_in("Ametrine"), false, true),
            (built_in("Ametrine"), true, true),
            (built_in("Citrine"), false, false),
            (built_in("Citrine"), true, true),
            (EditorSource::Blank, true, false),
            (EditorSource::Saved(capture(&db, "Mine")), true, false),
        ];
        for (source, named, expected) in rows {
            assert_eq!(
                fills_from_built_in(&source, named),
                expected,
                "{} {named}",
                source.material_name()
            );
        }

        let model = ui.global::<ViewportModel>();
        let fill = |name: &str| {
            let source = source_of(name, None);
            let from_built_in = fills_from_built_in(&source, false);
            model.set_selected_custom_material_valid(false);
            if from_built_in {
                crate::gui::material_reference::push_built_in_simple_optics(&ui, name);
            }
        };
        fill("Ametrine");
        assert!(model.get_selected_custom_material_valid());
        assert_eq!(
            model.get_selected_custom_material_optical_character_idx(),
            1
        );
        assert!((model.get_selected_custom_material_ri() - 1.544).abs() < 1e-3);
        fill("Citrine");
        assert!(!model.get_selected_custom_material_valid());
    });
}

/// The templates come in the shared order, and a template saved
/// unchanged persists and reopens identically. Fails when a desktop default differs from the
/// shared template or a reopen drops a column.
#[test]
fn ordered_templates_save_and_reopen_identically() {
    let labels = [
        "Custom",
        "Cubic Zirconia",
        "Diamond",
        "Emerald",
        "Quartz",
        "Ruby",
        "Sapphire",
        "Spinel",
        "Synthetic Moissanite",
        "Tanzanite",
        "Topaz",
        "Zircon",
    ];
    for (index, label) in labels.iter().enumerate() {
        assert_eq!(template_index(label), Some(index), "{label}");
    }
    assert!(!template_view("Custom").found);

    let (_directory, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, templated("Tanzanite", "New Tanzanite"))
        .expect("an unchanged template is valid");
    let first = record_of(&stored(&db, "New Tanzanite"));
    assert!((first.refractive_index - 1.691).abs() < 1e-6);
    assert!((first.birefringence - 0.013).abs() < 1e-6);
    assert!((first.biaxial_delta_beta_alpha.expect("biaxial") - 0.007).abs() < 1e-6);
    assert_eq!(first.optical_character.as_deref(), Some("BiaxialPositive"));

    apply_custom_material_save(&db, &ctx, reopened(&db, "New Tanzanite")).expect("saves again");
    assert_eq!(record_of(&stored(&db, "New Tanzanite")), first);
}

/// An invalid biaxial delta and a built-in name are refused with the shared
/// sentences and nothing is written.
#[test]
fn refusals_write_nothing() {
    let (_directory, db, ctx) = setup();
    let mut invalid = templated("Tanzanite", "Bad Delta");
    invalid.biaxial_delta_beta_alpha = 0.02;
    assert_eq!(
        apply_custom_material_save(&db, &ctx, invalid)
            .err()
            .as_deref(),
        Some(
            "Could not save 'Bad Delta': n\u{3b2} \u{2212} n\u{3b1} must be above 0 and at most \
             the birefringence. If it is 0, the stone has one optic axis: choose Uniaxial (+)."
        )
    );
    assert_eq!(
        apply_custom_material_save(&db, &ctx, templated("Ruby", "Diamond"))
            .err()
            .as_deref(),
        Some("'Diamond' is a built-in material name. Pick another name.")
    );
    assert_eq!(db.lock().unwrap().get_custom_materials().unwrap().len(), 0);

    let passing = dialog_checks([false; 4]);
    assert_eq!(
        blocked_reason("  ", passing),
        "Give the material a name first."
    );
    assert_eq!(
        blocked_reason("Diamond", passing),
        "This is the name of a built-in material. Pick another name."
    );
    assert_eq!(
        blocked_reason("Mine", dialog_checks([true, true, false, false])),
        "Close the Color Pattern window first."
    );
    assert_eq!(blocked_reason("Mine", passing), "");
}

/// The Gem Data field's gravity is judged by the shared rule
/// before the press, and a save that fails on it reads as the shared save sentence and writes
/// nothing. Fails when the desktop keeps its own range or wording.
#[test]
fn an_unusable_specific_gravity_is_refused_in_the_shared_words() {
    const SENTENCE: &str = "The specific gravity must be a number above 0 and up to 30.";
    assert_eq!(gravity_reason("40"), SENTENCE);
    assert_eq!(gravity_reason("0"), SENTENCE);
    for text in ["30", "3.52", "3,52", ""] {
        assert_eq!(gravity_reason(text), "", "{text:?}");
    }
    assert_eq!(gravity_value("3,53").to_bits(), 3.53_f32.to_bits());
    for text in ["", "40", "heavy"] {
        assert_eq!(gravity_value(text).to_bits(), 0.0_f32.to_bits(), "{text:?}");
    }

    let (_directory, db, ctx) = setup();
    let mut heavy = templated("Ruby", "Heavy");
    heavy.specific_gravity = 40.0;
    assert_eq!(
        apply_custom_material_save(&db, &ctx, heavy).err(),
        Some(format!("Could not save 'Heavy': {SENTENCE}"))
    );
    assert_eq!(db.lock().unwrap().get_custom_materials().unwrap().len(), 0);

    let mut light = templated("Ruby", "Light");
    light.specific_gravity = gravity_value("3,53");
    apply_custom_material_save(&db, &ctx, light).expect("saves");
    assert_eq!(stored(&db, "Light").specific_gravity, Some(3.53));
    let again = reopened(&db, "Light");
    assert_eq!(again.specific_gravity.to_bits(), 3.53_f32.to_bits());
    apply_custom_material_save(&db, &ctx, again).expect("saves again");
    assert_eq!(stored(&db, "Light").specific_gravity, Some(3.53));
}

/// A material with families, a structure, curves and a default axis keeps every one
/// of them when it is reopened and only the refractive index changes.
#[test]
fn hidden_physics_survives_an_edit() {
    let (_directory, db, ctx) = setup();
    let family = Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.25,
        p: 0,
        lobe: 0.15,
        rho: 0.3,
    };
    let axis = DefaultAxisForm {
        tilt: Some(30.0),
        azimuth: Some(40.0),
        second: None,
    };
    let mut authored = templated("Ruby", "Rich Ruby");
    authored.default_axis = axis;
    authored.physics = PhysicsForm {
        curves: CurvesForm {
            on: true,
            kinds: [2, 2],
            texts: [cauchy("1.7500"), vec![String::new(); 6]],
        },
        curves_filled: CurvesForm::default(),
        families: vec![family_to_row(&family)],
        structure: StructureForm::with_defaults(0, true),
    };
    apply_custom_material_save(&db, &ctx, authored).expect("saves");
    let first = record_of(&stored(&db, "Rich Ruby"));
    assert!(first.inclusion_families_json.is_some());
    assert!(first.structure_json.is_some());
    assert_eq!(first.c_axis_tilt_deg, Some(30.0));

    let mut edit = reopened(&db, "Rich Ruby");
    edit.ri = 1.77;
    edit.default_axis = axis;
    edit.physics = PhysicsForm::from_row(Some(&stored(&db, "Rich Ruby")));
    apply_custom_material_save(&db, &ctx, edit).expect("saves the edit");
    let second = record_of(&stored(&db, "Rich Ruby"));
    assert!((second.refractive_index - 1.77).abs() < 1e-6);
    assert_eq!(
        second.inclusion_families_json,
        first.inclusion_families_json
    );
    assert_eq!(second.structure_json, first.structure_json);
    assert_eq!(
        second.per_axis_dispersion_json,
        first.per_axis_dispersion_json
    );
    assert_eq!(second.c_axis_tilt_deg, first.c_axis_tilt_deg);
    assert_eq!(second.c_axis_azimuth_deg, first.c_axis_azimuth_deg);
}

/// An edit of another field keeps a curve text this build would
/// write differently byte for byte, and one it cannot read is never replaced. Fails when the
/// save writes the section back from the controls.
#[test]
fn untouched_curves_keep_their_stored_bytes() {
    const NONCANONICAL: &str = r#"{ "e" : {"c":0.0,"b":0.0040,"a":1.750,"kind":"cauchy"} }"#;
    const UNSUPPORTED: &str = r#"{"e":{"kind":"spline","points":[1,2]}}"#;
    let (directory, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, templated("Ruby", "Curved")).expect("saves");
    let sql = rusqlite::Connection::open(directory.path().join("vault.sqlite")).expect("opens");
    for (text, saves) in [(NONCANONICAL, true), (UNSUPPORTED, false)] {
        sql.execute(
            "UPDATE custom_gem_materials SET per_axis_dispersion_json = ?1 WHERE name = ?2",
            [text, "Curved"],
        )
        .expect("writes");
        let mut edit = reopened(&db, "Curved");
        edit.ri = 1.77;
        edit.physics = PhysicsForm::from_row(Some(&stored(&db, "Curved")));
        let outcome = apply_custom_material_save(&db, &ctx, edit);
        assert_eq!(outcome.is_ok(), saves, "{text}");
        assert_eq!(
            stored(&db, "Curved").per_axis_dispersion_json.as_deref(),
            Some(text)
        );
    }
}

/// Unequal alpha and gamma curves are stored by ray, survive a
/// change to uniaxial and back and a reopen, and an incomplete second curve is refused. Fails
/// when the desktop swaps the two rays or drops the curve the character does not use.
#[test]
fn per_axis_curves_keep_their_rays() {
    let (_directory, db, ctx) = setup();
    let both = CurvesForm {
        on: true,
        kinds: [2, 2],
        // Around Topaz's main curve, and the first one below Ruby's.
        texts: [cauchy("1.6000"), cauchy("1.6200")],
    };
    let mut biaxial = templated("Topaz", "Two Curves");
    biaxial.physics = curve_sections(both.clone());
    apply_custom_material_save(&db, &ctx, biaxial).expect("saves");
    assert_eq!(stored_constants(&db, "Two Curves"), ["1.6000", "1.6200"]);

    // Uniaxial uses the first curve only.
    let mut uniaxial = templated("Ruby", "Two Curves");
    uniaxial.physics = curve_sections(both.clone());
    apply_custom_material_save(&db, &ctx, uniaxial).expect("saves uniaxial");
    assert_eq!(stored_constants(&db, "Two Curves"), ["1.6000"]);

    // The section still holds both, so going back loses nothing.
    let mut back = templated("Topaz", "Two Curves");
    back.physics = curve_sections(both.clone());
    apply_custom_material_save(&db, &ctx, back).expect("saves biaxial again");
    let opened = CurvesForm::from_stored(
        stored(&db, "Two Curves")
            .per_axis_dispersion_json
            .as_deref(),
    );
    assert!(opened.on);
    assert_eq!(opened.texts[0][0].parse::<f32>(), Ok(1.6));
    assert_eq!(opened.texts[1][0].parse::<f32>(), Ok(1.62));

    let mut incomplete = templated("Topaz", "Half");
    incomplete.physics = curve_sections(CurvesForm {
        texts: [cauchy("1.6100"), vec![String::new(); 6]],
        ..both
    });
    assert_eq!(
        apply_custom_material_save(&db, &ctx, incomplete)
            .err()
            .as_deref(),
        Some(
            "Could not save 'Half': The gamma-ray curve cannot be used. Check the Per-Axis \
             Curves section and try again."
        )
    );
}

/// The desktop save reports a changed curve, which the axis-curves lesson waits for,
/// only for a curve that is stored and was not there before. Fails when the flag is lost on the
/// way from the shared rules to the callback, or a refused save reports anything.
#[test]
fn the_save_reports_a_changed_curve() {
    let (_directory, db, ctx) = setup();
    let with_curves = |curves: CurvesForm| {
        let mut entry = templated("Ruby", "Curved Ruby");
        entry.physics = curve_sections(curves);
        entry
    };
    let typed = |a: &str| CurvesForm {
        on: true,
        kinds: [2, 2],
        texts: [cauchy(a), vec![String::new(); 6]],
    };
    let changed = |entry| {
        apply_custom_material_save(&db, &ctx, entry)
            .expect("saves")
            .authored
            .axis_curve_changed
    };
    assert!(!changed(with_curves(CurvesForm::default())), "Simple mode");
    assert!(changed(with_curves(typed("1.7500"))), "a new curve");
    assert!(!changed(with_curves(typed("1.7500"))), "the stored curve");
    assert!(changed(with_curves(typed("1.7505"))), "a changed curve");
    let unusable = with_curves(CurvesForm {
        texts: [vec![String::new(); 6], vec![String::new(); 6]],
        ..typed("1.7600")
    });
    assert!(apply_custom_material_save(&db, &ctx, unusable).is_err());
    assert_eq!(stored_constants(&db, "Curved Ruby"), ["1.7505"]);

    // Curves switched on (the fields hold the seed of these numbers), then the index,
    // dispersion and birefringence sliders are moved: the curve itself was not changed.
    let template = templated("Ruby", "Seeded Ruby");
    let numbers = SeedNumbers {
        refractive_index: template.ri,
        dispersion: template.disp,
        birefringence: template.biref,
        biaxial_delta: 0.0,
        character_index: template.optical_character_idx,
    };
    let mut seed = typed("1");
    seed.texts[0] = (0..6).map(|field| seed_text(numbers, field)).collect();
    let moved = |name: &str, curves: CurvesForm| {
        let mut entry = templated("Ruby", name);
        entry.ri += 0.03;
        entry.disp += 0.002;
        entry.biref -= 0.001;
        entry.physics = PhysicsForm {
            curves_filled: seed.clone(),
            ..curve_sections(curves)
        };
        entry
    };
    assert!(
        !changed(moved("Seeded Ruby", seed.clone())),
        "an untouched seed"
    );
    let mut nudged = seed.clone();
    let constant: f32 = nudged.texts[0][0].parse().expect("a number");
    nudged.texts[0][0] = format!("{:.7}", constant + 0.0005);
    assert!(
        changed(moved("Nudged Ruby", nudged)),
        "one changed coefficient"
    );
}

/// The curves the desktop section starts from are the shared seed, alpha and gamma
/// for a biaxial material and the extraordinary ray alone for a uniaxial one.
#[test]
fn the_seed_follows_the_optical_character() {
    let index = |numbers: SeedNumbers, curve: i32| {
        let texts: Vec<String> = (0..6)
            .map(|field| seed_text(numbers, curve * 6 + field))
            .collect();
        curve_model(2, &texts).map(|model| model.n_d())
    };
    let biaxial = SeedNumbers {
        refractive_index: 1.62,
        dispersion: 0.0082,
        birefringence: 0.008,
        biaxial_delta: 0.0024,
        character_index: 3,
    };
    // alpha = 1.62 - 0.0024, gamma = alpha + 0.008.
    assert!((index(biaxial, 0).expect("alpha") - 1.6176).abs() < 1e-3);
    assert!((index(biaxial, 1).expect("gamma") - 1.6256).abs() < 1e-3);

    let uniaxial = SeedNumbers {
        refractive_index: 1.768,
        birefringence: -0.008,
        biaxial_delta: 0.0,
        character_index: 2,
        ..biaxial
    };
    assert!((index(uniaxial, 0).expect("extraordinary") - 1.760).abs() < 1e-3);
    assert_eq!(seed_text(uniaxial, 6), "");
    assert_eq!(seed_text(uniaxial, 12), "");
}

/// The closed editor's window shows one value of the selected material: whether its recipe
/// predates the color data.
#[test]
fn the_badge_says_whether_the_recipe_is_old() {
    let (_directory, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Mine", 3, "")).expect("saves");
    let row = stored(&db, "Mine");
    let with = |recipe: Option<String>| CustomMaterialRow {
        color_recipe_json: recipe,
        ..row.clone()
    };
    let ruby = |version| {
        let cat = ChromophoreCatalogue::global();
        let mut recipe = ColorRecipe::new("corundum", version);
        recipe.set_amount("Cr", 0.3);
        let (tensor, _) = resolve(&recipe, cat).expect("ruby resolves");
        recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
        json_of(&ColorMode::physics(recipe, [0.1, 0.2, 0.3]))
    };
    let current = ChromophoreCatalogue::global().data_version;
    assert!(!color_outdated(None));
    for (recipe, expected) in [
        (None, false),
        (Some("not json".to_owned()), false),
        (Some(ruby(current)), false),
        (Some(ruby(0)), true),
    ] {
        assert_eq!(color_outdated(Some(&with(recipe.clone()))), expected, "{recipe:?}");
    }
}

#[test]
fn the_field_and_the_save_refuse_the_same_names() {
    let (_directory, db, _ctx) = setup();
    let taken = vec!["Zorbium (from design file)".to_owned()];
    let commit = |name: &str, taken: &[String]| {
        let entry = CustomMaterialForm {
            taken_names: taken.to_vec(),
            ..form(name, 3, "")
        };
        let guard = db.lock().unwrap();
        commit_material(&guard, entry, &mut EditorSource::Blank, None, 7.0).map(drop)
    };
    for (name, sentence) in [
        ("", "A material name is required."),
        ("  ", "A material name is required."),
        (
            "diamond",
            "'diamond' is a built-in material name. Pick another name.",
        ),
        ("(none)", "'(none)' is a reserved name. Pick another name."),
        (
            "ZORBIUM (from design file)",
            "Choose a different name. The open design uses this name for its embedded material.",
        ),
    ] {
        assert_eq!(name_problem(name, &taken).as_deref(), Some(sentence), "{name:?}");
        assert_eq!(commit(name, &taken), Err(sentence.to_owned()), "{name:?}");
    }
    assert_eq!(name_problem(" Mine ", &taken), None);
    assert_eq!(name_problem("Zorbium (from design file)", &[]), None);
    assert_eq!(commit(" Mine ", &taken), Ok(()));
    assert_eq!(commit("Zorbium (from design file)", &[]), Ok(()));
    assert_eq!(stored(&db, "Mine").name, "Mine");
}

#[test]
fn the_name_field_gets_the_sentence_at_once() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        setup_material_name_probe(&ui, &DraftSession::default());
        let model = ui.global::<ViewportModel>();
        model.set_material_draft_source("Mine".into());
        let typed = |name: &str| {
            model.invoke_material_name_edited(name.into());
            (
                model.get_material_name_problem().to_string(),
                model.get_material_name_is_blank(),
                model.get_material_name_matches_source(),
            )
        };
        let built_in = "'Diamond' is a built-in material name. Pick another name.";
        assert_eq!(typed(""), (String::new(), true, false));
        assert_eq!(typed("Diamond"), (built_in.to_owned(), false, false));
        assert_eq!(typed(" mine "), (String::new(), false, true));
        assert_eq!(typed("Other"), (String::new(), false, false));
    });
}

/// The probe pushes why Delete is off, from the drafts' source and the typed name.
#[test]
fn the_name_field_updates_the_delete_reason() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let (_directory, db, ctx) = setup();
        apply_custom_material_save(&db, &ctx, form("Mine", 3, "")).expect("saves");
        let drafts = DraftSession::default();
        let saved = capture(&db, "Mine");
        drafts.with_drafts(|held| held.source = EditorSource::Saved(saved));
        setup_material_name_probe(&ui, &drafts);
        let model = ui.global::<ViewportModel>();

        model.invoke_material_name_edited("Mine".into());
        assert_eq!(model.get_material_delete_blocked(), "");
        model.invoke_material_name_edited("Mine 2".into());
        assert_eq!(
            model.get_material_delete_blocked(),
            "Delete removes the saved material this editor was opened on. Put its name back first."
        );
    });
}
