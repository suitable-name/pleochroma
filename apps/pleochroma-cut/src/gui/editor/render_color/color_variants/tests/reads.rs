//! The two color actions that read the library: the suggested name and "Nearest Variant".

use std::sync::atomic::Ordering;

use super::super::save::tests::{ports_on, ports_with};
use super::*;
use pleochroma_cut_ui_units::on_ui_thread;

/// A sapphire design that holds a legacy single color.
fn legacy_sapphire() -> MaterialSelection {
    sapphire().with_body_color(Some([0.2, 0.4, 2.8]))
}

/// What a read finds when the saved variant "user.pale" is the closest one.
fn found_pale() -> Nearest {
    Nearest {
        entry: ColorEntry::Variant {
            key: "user.pale".to_owned(),
        },
        label: "Pale".to_owned(),
        variants: vec![saved("user.pale", "Pale", 0.05, 0.05)],
    }
}

#[test]
fn a_design_in_use_is_told_with_the_one_sentence() {
    let state = Rc::new(RefCell::new(EditorState::fresh()));
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let _edit = state.borrow_mut();
    assert_eq!(
        design_snapshot(&state, &ctx).err(),
        Some(BUSY_EDIT_TEXT.to_owned())
    );
}

#[test]
fn the_name_row_opens_with_a_free_name_also_without_the_library() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<BodyColorEditorModel>();
        let open = |families: &[&'static str], answer: Result<Vec<ColorVariant>, String>| {
            model.set_naming(false);
            model.set_variant_name("old".into());
            land_suggestion(&ui, families, "No Such Material", answer);
            assert!(model.get_naming());
            model.get_variant_name().to_string()
        };
        let taken = vec![saved("user.1", "Blue", 0.6, 0.3)];
        assert_eq!(open(&["Blue"], Ok(taken)), "Blue 2");
        assert_eq!(open(&["Blue"], Err("locked".into())), "Blue");
        assert_eq!(open(&[], Ok(Vec::new())), "Custom");
        assert_eq!(ui.get_toast_message().as_str(), "");
        crate::gui::window_local::release_all();
    });
}

#[test]
fn the_nearest_variant_comes_from_the_library_or_is_refused() {
    let folder = tempfile::tempdir().expect("a scratch folder");
    let path = folder.path().join("library.db");
    let db = Database::new(path.to_str()).expect("a library");
    let host = GemMaterial::sapphire();
    let kept = persist(&db, &host, "Pale", &custom_choice(tensor(0.05, 0.05))).expect("saved");
    let lab = face_up_lab(&host, &tensor(0.05, 0.05), AbsorptionUnit::PerMm, 7.0);

    let found = read_nearest(&db, &host, lab, 7.0).expect("read");
    assert_eq!(found.label, "Pale");
    assert_eq!(
        found.entry,
        ColorEntry::Variant {
            key: kept.key.clone()
        }
    );
    assert!(found.variants.iter().any(|variant| variant.key == kept.key));

    // A missing table reads as no saved colors; a table without one of its columns is an
    // unreadable library.
    let fault = rusqlite::Connection::open(&path).expect("a second connection");
    pleochroma_vault::db::sqlite::register_sql_functions(&fault).expect("the functions");
    fault
        .execute_batch("ALTER TABLE material_color_variants RENAME COLUMN label TO name")
        .expect("the column is renamed");
    let refused = read_nearest(&db, &host, lab, 7.0)
        .err()
        .expect("an unreadable library");
    assert!(
        refused.starts_with("The saved colors could not be read: "),
        "{refused}"
    );
}

#[test]
fn the_nearest_variant_is_not_put_on_another_color() {
    let legacy = legacy_sapphire();
    let pale = found_pale();
    let next = nearest_selection(&legacy, &legacy, &pale).expect("the same color");
    assert_eq!(
        next.color_variant_override.as_ref().map(|c| c.key.as_str()),
        Some("user.pale")
    );
    assert_eq!(next.body_color_override, None);

    let own = Nearest {
        entry: ColorEntry::MaterialDefault,
        ..found_pale()
    };
    let next = nearest_selection(&legacy, &legacy, &own).expect("the same color");
    assert_eq!(next.color_variant_override, None);
    assert_eq!(next.body_color_override, None);

    let edited = sapphire().with_body_color(Some([0.1, 0.1, 0.1]));
    for current in [edited, sapphire()] {
        assert_eq!(
            nearest_selection(&current, &legacy, &pale),
            Err(NEAREST_STALE)
        );
    }
}

#[test]
fn a_late_nearest_variant_changes_nothing_and_says_so() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let mut fresh = EditorState::fresh();
        fresh.design.material = legacy_sapphire();
        fresh.design.girdle_diameter_mm = Some(7.0);
        let state = Rc::new(RefCell::new(fresh));
        let edits = Rc::new(Cell::new(0));
        let ports = ports_on(&state, &edits);
        let ticket = || ColorTicket::now(&ports.state, &ports.render_ctx).expect("a ticket");
        let asked_for = state.borrow().design.material.clone();
        let land = |ports: &VariantPorts, bound: &ColorTicket, found: Result<Nearest, String>| {
            land_nearest(&ui, ports, &asked_for, bound, found);
            ui.get_toast_message().to_string()
        };

        let bound = ticket();
        let lost = "The nearest variant could not be found: the work was stopped.";
        assert_eq!(land(&ports, &bound, Err(lost.to_owned())), lost);
        {
            let _edit = state.borrow_mut();
            assert_eq!(land(&ports, &bound, Ok(found_pale())), BUSY_EDIT_TEXT);
        }
        state.borrow().design_epoch.fetch_add(1, Ordering::SeqCst);
        assert_eq!(land(&ports, &bound, Ok(found_pale())), NEAREST_STALE);

        let bound = ticket();
        state.borrow_mut().design.material.body_color_override = Some([0.1, 0.1, 0.1]);
        assert_eq!(land(&ports, &bound, Ok(found_pale())), NEAREST_STALE);
        state.borrow_mut().design.material = asked_for.clone();
        assert_eq!(edits.get(), 0);

        assert_eq!(
            land(&ports, &bound, Ok(found_pale())),
            "This design now uses the color variant 'Pale'."
        );
        assert_eq!(edits.get(), 1);

        let refusing = ports_with(
            &state,
            Rc::new(|_: &dyn Fn(&MaterialSelection) -> Option<MaterialSelection>| {
                Err("no".to_owned())
            }),
        );
        assert_eq!(land(&refusing, &bound, Ok(found_pale())), "no");
        assert_eq!(edits.get(), 1);
        crate::gui::window_local::release_all();
    });
}
