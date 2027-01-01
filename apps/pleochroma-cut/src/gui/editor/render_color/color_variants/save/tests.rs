use super::super::super::tests::fake_solve;
use super::*;
use crate::gui::{
    background::Lost, optics::color_variant_store::user_color_variants, window_local,
};
use pleochroma::optics::materials::variants::TensorRank;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::{AbsorptionUnit, variants::VariantProvenance},
};
use pleochroma_cut_core::material::{CUSTOM_VARIANT_KEY, CUSTOM_VARIANT_LABEL};
use pleochroma_cut_ui_units::on_ui_thread;

fn memory_vault() -> Database {
    Database::new(Some(":memory:")).expect("in-memory vault")
}

/// A sapphire design, 7 mm wide, that holds `choice`.
fn sapphire_state(choice: VariantChoice) -> Rc<RefCell<EditorState>> {
    let mut state = EditorState::fresh();
    state.design.material = MaterialSelection {
        name: Some("Sapphire".to_owned()),
        ..MaterialSelection::none()
    }
    .with_color_variant(Some(choice));
    state.design.girdle_diameter_mm = Some(7.0);
    Rc::new(RefCell::new(state))
}

pub(in super::super) fn ports_with(
    state: &Rc<RefCell<EditorState>>,
    edit: MaterialEdit,
) -> Rc<VariantPorts> {
    Rc::new(VariantPorts {
        state: Rc::clone(state),
        render_ctx: Arc::new(Mutex::new(RenderContext::default())),
        edit,
        axes: Arc::new(Mutex::new(super::super::super::AxisState::closed())),
        update: Question::default(),
        opening: Question::default(),
        naming: Question::default(),
        nearest: Question::default(),
    })
}

/// Ports whose edit changes the material of `state` and counts the changes in `edits`.
pub(in super::super) fn ports_on(
    state: &Rc<RefCell<EditorState>>,
    edits: &Rc<Cell<u32>>,
) -> Rc<VariantPorts> {
    let (edit_state, edits) = (Rc::clone(state), Rc::clone(edits));
    let edit: MaterialEdit = Rc::new(move |change: &dyn Fn(
        &MaterialSelection,
    ) -> Option<MaterialSelection>|
          -> Result<(), String> {
        let next = change(&edit_state.borrow().design.material);
        if let Some(next) = next {
            edit_state.borrow_mut().design.material = next;
            edits.set(edits.get() + 1);
        }
        Ok(())
    });
    ports_with(state, edit)
}

/// A saved sapphire variant with the ordinary ray's peak `peak`.
fn stored_variant(key: &str, label: &str, peak: f32) -> ColorVariant {
    ColorVariant {
        key: key.to_owned(),
        label: label.to_owned(),
        material: "Sapphire".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(540.0, 3000.0, peak)],
            vec![AbsorptionBand::energy(450.0, 3000.0, 0.3)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
        provenance: VariantProvenance::User,
    }
}

/// A pleochroic uniaxial color for a sapphire.
fn custom_choice() -> VariantChoice {
    VariantChoice {
        key: CUSTOM_VARIANT_KEY.to_owned(),
        label: CUSTOM_VARIANT_LABEL.to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(540.0, 3000.0, 0.6)],
            vec![AbsorptionBand::energy(450.0, 3000.0, 0.3)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
    }
}

fn stored(vault: &Database) -> usize {
    user_color_variants(vault, "Sapphire")
        .expect("read")
        .len()
}

/// The design edit comes with the save. When the design refuses it, or
/// the stone is another one by then, the saved color is reported for taking back and, taken
/// back, nothing stays saved, so a retry does not leave a second variant with the same name.
/// A refusal of the vault itself never reaches the gate or the design.
#[test]
fn a_refused_commit_leaves_nothing_saved() {
    let vault = memory_vault();
    let host = GemMaterial::sapphire();
    let choice = custom_choice();

    let saved = persist(&vault, &host, "Rosewater", &choice);
    let refused = settle_saved(
        saved,
        || Ok(()),
        |_| Err(BUSY_EDIT_TEXT.to_owned()),
    );
    let Settled::Refused { message, key } = refused else {
        panic!("the design refused the edit");
    };
    assert_eq!(message, BUSY_EDIT_TEXT);
    assert_eq!(stored(&vault), 1, "saved until it is taken back");
    take_back(&vault, &key);
    assert_eq!(stored(&vault), 0, "the refused color was taken back");

    // A stone that changed while the vault worked refuses before the design is asked.
    let mut asked = false;
    let saved = persist(&vault, &host, "Rosewater", &choice);
    let moved = settle_saved(
        saved,
        || Err("The girdle width changed.".to_owned()),
        |_| {
            asked = true;
            Ok(())
        },
    );
    assert!(matches!(moved, Settled::Refused { .. }) && !asked);
    let Settled::Refused { key, .. } = moved else {
        panic!("refused");
    };
    take_back(&vault, &key);
    assert_eq!(stored(&vault), 0);

    // A retry once the edit works saves exactly one.
    let saved = persist(&vault, &host, "Rosewater", &choice);
    let applied = settle_saved(saved, || Ok(()), |_| Ok(()));
    assert_eq!(applied, Settled::Applied("Rosewater".to_owned()));
    assert_eq!(stored(&vault), 1);

    // The vault's own refusal (a blank name) reaches neither the gate nor the design.
    let mut reached = false;
    let blank = settle_saved(
        persist(&vault, &host, " ", &choice),
        || {
            reached = true;
            Ok(())
        },
        |_| Ok(()),
    );
    assert!(matches!(blank, Settled::Failed(_)) && !reached);
}

/// "Update" reads the saved variant through `load_stored`: the stored color comes back for a
/// key that exists and nothing for one that does not.
#[test]
fn update_reads_the_stored_variant_or_says_it_is_gone() {
    let vault = memory_vault();
    let host = GemMaterial::sapphire();
    let saved = persist(&vault, &host, "Dusk", &custom_choice()).expect("saved");
    let loaded = load_stored(&vault, &saved.key)
        .expect("read")
        .expect("stored");
    assert_eq!(loaded.label, "Dusk");
    take_back(&vault, &saved.key);
    assert_eq!(load_stored(&vault, &saved.key), Ok(None));
}

#[test]
fn an_update_key_is_read_only_from_a_held_saved_variant() {
    let empty = MaterialSelection::none();
    assert_eq!(held_variant_key(&empty), None);
    let held = |key: &str| {
        MaterialSelection::none().with_color_variant(Some(VariantChoice {
            key: key.to_owned(),
            ..custom_choice()
        }))
    };
    assert_eq!(held_variant_key(&held(CUSTOM_VARIANT_KEY)), None);
    assert_eq!(held_variant_key(&held("sapphire.blue")), None);
    assert_eq!(held_variant_key(&held("user.1")).as_deref(), Some("user.1"));
}

#[test]
fn a_lost_answer_is_a_failed_save_with_its_reason() {
    let what = "The color could not be saved";
    let failed = |sentence: &str| Settled::Failed(sentence.to_owned());
    let rows = [
        (
            Err(Lost::Panicked),
            failed("The color could not be saved: the work stopped because of an internal error."),
            0,
        ),
        (
            Err(Lost::NotStarted("no threads".into())),
            failed(
                "The color could not be saved: the worker thread could not be created (no threads).",
            ),
            0,
        ),
        (
            Err(Lost::Closed),
            failed("The color could not be saved: the work was stopped before it ended."),
            0,
        ),
        (Ok(Err("disk full".into())), failed("disk full"), 0),
        (
            Ok(Ok(custom_choice())),
            Settled::Applied(CUSTOM_VARIANT_LABEL.to_owned()),
            1,
        ),
    ];
    for (answer, expected, calls) in rows {
        let (mut gated, mut applied) = (0, 0);
        let settled = settle_saved(
            background::settled::<VariantChoice>(answer, what),
            || {
                gated += 1;
                Ok(())
            },
            |_| {
                applied += 1;
                Ok(())
            },
        );
        assert_eq!(settled, expected);
        assert_eq!((gated, applied), (calls, calls), "{expected:?}");
    }
}

#[test]
fn the_save_stops_at_a_typed_text_that_cannot_be_applied() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ports = ports_on(&sapphire_state(custom_choice()), &Rc::default());
        let busy = Rc::new(Cell::new(true));
        let nudges = Rc::clone(&busy);
        ui.global::<EditorModel>()
            .on_flush_pending_nudges(move || nudges.get());
        assert_eq!(save_design_variant(&ui, &ports, ""), Ok(()));
        assert_eq!(
            ui.get_toast_message().as_str(),
            "Finish the active design edit, then try again."
        );
        busy.set(false);
        assert_eq!(
            save_design_variant(&ui, &ports, ""),
            Err(BLANK_NAME.to_owned())
        );
        window_local::release_all();
    });
}

#[test]
fn only_a_stored_and_used_color_closes_the_editor() {
    let applied = || Settled::Applied("Blue".to_owned());
    let rows = [
        (applied(), true, true),
        (applied(), false, false),
        (Settled::Failed("no".to_owned()), true, false),
        (
            Settled::Refused {
                message: "moved".to_owned(),
                key: "user.1".to_owned(),
            },
            true,
            false,
        ),
    ];
    for (settled, still_open, expected) in rows {
        assert_eq!(closes_editor(&settled, still_open), expected, "{settled:?}");
    }
}

#[test]
fn a_finished_save_closes_the_row_only_when_the_design_uses_the_color() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<BodyColorEditorModel>();
        let closed = pleochroma_cut_ui_units::Calls::<()>::default();
        let sink = closed.sink();
        model.on_close_requested(move |_| sink(()));
        let land = |still_open: bool, settled: Settled, saved_before: i32| {
            model.set_saving_variant(true);
            model.set_naming(true);
            model.set_variant_name("Blue".into());
            model.set_variants_saved(saved_before);
            let key = land_save(&ui, still_open, settled);
            assert!(!model.get_saving_variant());
            assert_eq!(model.get_variant_name().as_str(), "Blue");
            (
                key,
                model.get_naming(),
                model.get_variants_saved(),
                ui.get_toast_message().to_string(),
            )
        };
        let applied = || Settled::Applied("Blue".to_owned());
        let done = "Saved the color 'Blue' and applied it to this design.".to_owned();
        assert_eq!(land(true, applied(), 4), (None, false, 5, done.clone()));
        assert_eq!(closed.take().len(), 1);
        assert_eq!(land(false, applied(), 4), (None, true, 4, done));
        let taken = "A variant named 'Blue' already exists for Sapphire. Choose another name";
        assert_eq!(
            land(true, Settled::Failed(taken.to_owned()), 4),
            (None, true, 4, taken.to_owned())
        );
        let moved = Settled::Refused {
            message: "The girdle width changed.".to_owned(),
            key: "user.1".to_owned(),
        };
        assert_eq!(
            land(true, moved, 4),
            (
                Some("user.1".to_owned()),
                true,
                4,
                "The girdle width changed.".to_owned()
            )
        );
        assert_eq!(closed.take().len(), 0, "a refused or late save closes nothing");
        assert_eq!(land(true, applied(), i32::MAX).2, i32::MIN);
        assert_eq!(closed.take().len(), 1);
        window_local::release_all();
    });
}

#[test]
fn a_save_that_cannot_start_leaves_the_editor_unlocked() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = sapphire_state(custom_choice());
        let ports = ports_on(&state, &Rc::default());
        let model = ui.global::<BodyColorEditorModel>();
        let before = ports.opening.current();
        let untouched = |step: &str| {
            assert!(!model.get_saving_variant(), "{step}");
            assert!(!model.get_naming(), "{step}");
            assert!(before.still_wanted(), "{step}");
        };

        assert_eq!(
            save_design_variant(&ui, &ports, "  "),
            Err(BLANK_NAME.to_owned())
        );
        untouched("a blank name");

        let ticket = ColorTicket::now(&ports.state, &ports.render_ctx).expect("a ticket");
        {
            let mut axes = lock_axes(&ports.axes);
            axes.host_known = true;
            axes.rank = TensorRank::Uniaxial;
            axes.material_name = Some("Sapphire".to_owned());
            axes.ticket = Some(ticket);
            axes.lch = vec![[50.0, 40.0, 265.0], [60.0, 40.0, 140.0]];
            axes.solves = vec![Some(fake_solve(axes.lch[0])), None];
        }
        assert_eq!(
            save_design_variant(&ui, &ports, "Blue"),
            Err("Wait for the color to finish matching, then save it.".to_owned())
        );
        untouched("a row that is not matched");

        {
            let mut axes = lock_axes(&ports.axes);
            let second = fake_solve(axes.lch[1]);
            axes.solves[1] = Some(second);
        }
        assert_eq!(
            save_design_variant(&ui, &ports, "Blue"),
            Err(NO_VAULT.to_owned())
        );
        untouched("no library");

        model.set_saving_variant(true);
        let said = ui.get_toast_message();
        assert_eq!(save_design_variant(&ui, &ports, "  "), Ok(()));
        assert_eq!(ui.get_toast_message(), said);
        assert!(before.still_wanted());
        window_local::release_all();
    });
}

#[test]
fn a_design_in_use_is_told_with_the_one_sentence() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = sapphire_state(custom_choice());
        let ports = ports_on(&state, &Rc::default());
        let edit = state.borrow_mut();
        assert_eq!(
            update_stale_variant(&ui, &ports),
            Err(BUSY_EDIT_TEXT.to_owned())
        );
        drop(edit);
        window_local::release_all();
    });
}

#[test]
fn rows_of_another_material_and_a_changed_ticket_say_the_same() {
    let state = sapphire_state(custom_choice());
    let ports = ports_on(&state, &Rc::default());
    assert_eq!(
        apply_saved(&ports.edit, Some("Ruby"), &custom_choice()),
        Err(MATERIAL_CHANGED.to_owned())
    );
}

#[test]
fn the_words_of_an_update_say_what_happened() {
    let copy = Update::Copy(Box::new(MaterialSelection::none()));
    assert_eq!(
        update_notice(&copy, "Mine"),
        (
            "Updated this design to the saved color 'Mine'.".to_owned(),
            MessageKind::Success
        )
    );
    assert_eq!(
        update_notice(&Update::Current, "Mine"),
        (
            "This design already has the current numbers of 'Mine'.".to_owned(),
            MessageKind::Info
        )
    );
    assert_eq!(
        update_notice(&Update::OtherColor, "Mine"),
        (
            "This design uses another color now. Nothing was updated.".to_owned(),
            MessageKind::Info
        )
    );
}

#[test]
fn an_update_claims_only_an_edit_that_was_made() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let before = stored_variant("user.1", "Mine", 0.6);
        let edited = stored_variant("user.1", "Mine", 1.5);
        let state = sapphire_state(VariantChoice::from_variant(&before));
        let edits = Rc::new(Cell::new(0));
        let ports = ports_on(&state, &edits);
        let bound = ColorTicket::now(&ports.state, &ports.render_ctx).expect("a ticket");
        // What one answer says, and whether the marker is still on afterwards.
        let land = |ports: &VariantPorts, stored: Result<Option<ColorVariant>, String>| {
            ui.global::<EditorModel>()
                .set_body_color_variant_stale(true);
            land_update(&ui, ports, &bound, stored);
            (
                ui.get_toast_message().to_string(),
                ui.global::<EditorModel>().get_body_color_variant_stale(),
            )
        };
        let hold = |choice: VariantChoice| {
            state.borrow_mut().design.material.color_variant_override = Some(choice);
        };

        let unreadable = "The saved color could not be read: disk";
        assert_eq!(
            land(&ports, Err(unreadable.to_owned())),
            (unreadable.to_owned(), true)
        );
        assert_eq!(land(&ports, Ok(None)), (GONE.to_owned(), false));
        let (message, _) = land(&ports, Ok(Some(edited.clone())));
        assert_eq!(message, "Updated this design to the saved color 'Mine'.");
        assert_eq!(edits.get(), 1);
        assert_eq!(
            land(&ports, Ok(Some(edited.clone()))),
            (
                "This design already has the current numbers of 'Mine'.".to_owned(),
                false
            )
        );
        hold(custom_choice());
        assert_eq!(
            land(&ports, Ok(Some(edited.clone()))),
            (
                "This design uses another color now. Nothing was updated.".to_owned(),
                false
            )
        );
        state.borrow_mut().design.girdle_diameter_mm = Some(9.0);
        hold(VariantChoice::from_variant(&before));
        assert_eq!(
            land(&ports, Ok(Some(edited.clone()))),
            (MOVED.to_owned(), true)
        );
        state.borrow_mut().design.girdle_diameter_mm = Some(7.0);
        let borrowed = state.borrow_mut();
        assert_eq!(
            land(&ports, Ok(Some(edited.clone()))),
            (BUSY_EDIT_TEXT.to_owned(), true)
        );
        drop(borrowed);
        let refusing = ports_with(
            &state,
            Rc::new(|_: &dyn Fn(&MaterialSelection) -> Option<MaterialSelection>| {
                Err("no".to_owned())
            }),
        );
        assert_eq!(
            land(&refusing, Ok(Some(edited))),
            ("no".to_owned(), true)
        );
        assert_eq!(edits.get(), 1);
        window_local::release_all();
    });
}

#[test]
fn update_on_a_color_that_was_never_saved_asks_no_library() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = sapphire_state(custom_choice());
        let ports = ports_on(&state, &Rc::default());
        let update = |choice: Option<VariantChoice>| {
            state.borrow_mut().design.material.color_variant_override = choice;
            ui.global::<EditorModel>()
                .set_body_color_variant_stale(true);
            let answer = update_stale_variant(&ui, &ports);
            (
                answer,
                ui.global::<EditorModel>().get_body_color_variant_stale(),
            )
        };
        assert_eq!(update(None), (Ok(()), false));
        assert_eq!(update(Some(custom_choice())), (Ok(()), false));
        assert_eq!(ui.get_toast_message().as_str(), "");
        let saved = VariantChoice {
            key: "user.1".to_owned(),
            ..custom_choice()
        };
        assert_eq!(update(Some(saved)), (Err(NO_VAULT.to_owned()), true));
        window_local::release_all();
    });
}
