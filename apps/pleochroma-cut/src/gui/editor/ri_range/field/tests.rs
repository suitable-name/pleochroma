use super::super::{
    latest_for,
    worker::tests::{brilliant, editor_on, hold},
};
use super::*;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{ConstraintTier, MaterialSelection, PreformSpec, ScheduleMeta};
use pleochroma_cut_ui_units::{Calls, click_at, keys, on_ui_thread, pump};
use pleochroma_editor::{
    ResultBasis,
    cut_sheet::{SheetDetails, SheetLayout, SheetMaterials},
};

const FILE: Option<StatedRange> = Some((1.7, Some(2.15)));

fn designer(low: f64, high: Option<f64>) -> RiRangeChoice {
    RiRangeChoice::Designer { low, high }
}

/// The standard round brilliant on `material`, with `choice` as its RI range.
fn design_with(material: MaterialSelection, choice: RiRangeChoice) -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = material;
    design.ri_range_choice = choice;
    design
}

fn named(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        ..MaterialSelection::default()
    }
}

fn estimate_statement(low: f64, high: Option<f64>) -> RiStatement {
    RiStatement {
        low,
        high,
        source: RiSource::Estimate,
    }
}

#[test]
fn the_stored_choice_picks_the_segment() {
    assert_eq!(source_for(RiRangeChoice::Off, None, None), SOURCE_OFF);
    assert_eq!(
        source_for(RiRangeChoice::Estimate, None, None),
        SOURCE_ESTIMATE
    );
    // The file's own range is From File, any other designer range is Type.
    assert_eq!(
        source_for(designer(1.7, Some(2.15)), FILE, None),
        SOURCE_FILE
    );
    assert_eq!(source_for(designer(1.63, None), FILE, None), SOURCE_TYPED);
    assert_eq!(
        source_for(designer(1.7, Some(2.15)), None, None),
        SOURCE_TYPED
    );
    assert_eq!(source_for(designer(1.7, None), FILE, None), SOURCE_TYPED);
}

#[test]
fn type_stays_shown_while_the_boxes_are_empty_or_hold_the_files_numbers() {
    let typing = Some(SOURCE_TYPED);
    assert_eq!(source_for(RiRangeChoice::Off, FILE, typing), SOURCE_TYPED);
    assert_eq!(
        source_for(designer(1.7, Some(2.15)), FILE, typing),
        SOURCE_TYPED
    );
    // Any other segment on show follows the stored choice.
    assert_eq!(
        source_for(RiRangeChoice::Off, FILE, Some(SOURCE_ESTIMATE)),
        SOURCE_OFF
    );
    assert_eq!(
        source_for(RiRangeChoice::Estimate, FILE, typing),
        SOURCE_ESTIMATE
    );
}

#[test]
fn typed_boxes_hold_only_a_designers_range() {
    assert_eq!(
        typed_texts(designer(1.63, None)),
        ("1.63".to_string(), String::new())
    );
    assert_eq!(
        typed_texts(designer(1.7, Some(2.0))),
        ("1.7".to_string(), "2".to_string())
    );
    assert_eq!(
        typed_texts(RiRangeChoice::Off),
        (String::new(), String::new())
    );
    assert_eq!(
        typed_texts(RiRangeChoice::Estimate),
        (String::new(), String::new())
    );
}

#[test]
fn a_low_end_alone_is_an_open_range() {
    assert_eq!(parse_typed("1.63", ""), Ok(designer(1.63, None)));
    assert_eq!(parse_typed(" 1.63 ", "  "), Ok(designer(1.63, None)));
}

#[test]
fn a_range_with_both_ends_is_kept_as_typed() {
    assert_eq!(parse_typed("1.54", "1.80"), Ok(designer(1.54, Some(1.80))));
    // A comma is a decimal mark; equal ends are one index stated twice.
    assert_eq!(parse_typed("1,54", "1,54"), Ok(designer(1.54, Some(1.54))));
}

#[test]
fn nothing_typed_is_off_with_type_still_shown() {
    assert_eq!(parse_typed("", ""), Ok(RiRangeChoice::Off));
    assert_eq!(parse_typed("  ", " "), Ok(RiRangeChoice::Off));
}

#[test]
fn typed_text_that_is_no_index_is_refused_with_a_reason() {
    for (low, high) in [("abc", ""), ("1.6x", ""), ("1.63", "high"), ("", "2.1")] {
        assert!(parse_typed(low, high).is_err(), "{low:?} {high:?}");
    }
    for out_of_range in ["0", "1", "0.5", "-1.6", "4.5", "inf", "NaN"] {
        let message = parse_typed(out_of_range, "").unwrap_err();
        assert!(
            message.starts_with("Lowest RI must be a number"),
            "{message}"
        );
    }
    let sentence =
        |what: &str| format!("{what} must be a number above 1.00 and at most 4.00, such as 1.63.");
    assert_eq!(
        parse_typed("1.63", "9").unwrap_err(),
        sentence("Highest RI")
    );
    for refused in ["1", "4.0001"] {
        assert_eq!(
            parse_typed(refused, "").unwrap_err(),
            sentence("Lowest RI"),
            "{refused}"
        );
    }
    for taken in ["1.0001", "4"] {
        assert!(parse_typed(taken, "").is_ok(), "{taken}");
    }
    assert_eq!(
        parse_typed("1.90", "1.60").unwrap_err(),
        "The highest RI cannot be below the lowest."
    );
    assert_eq!(
        parse_typed("", "2.1").unwrap_err(),
        "Type the lowest RI too, or clear the highest."
    );
}

#[test]
fn the_highest_typed_index_is_above_every_gem() {
    let built_in = GemMaterial::built_in();
    let diamond = built_in
        .iter()
        .find(|gem| gem.name == "Diamond")
        .expect("diamond is built in");
    let largest = built_in
        .iter()
        .map(|gem| gem.dispersion.n_d())
        .fold(0.0_f32, f32::max);
    assert!(diamond.dispersion.n_d() < largest);
    assert!(f64::from(largest) < HIGHEST_TYPED_RI);
}

#[test]
fn each_segment_stores_what_it_names() {
    let typed = ("1.63", "");
    assert_eq!(
        choice_for_source(SOURCE_OFF, FILE, typed),
        Ok(RiRangeChoice::Off)
    );
    assert_eq!(
        choice_for_source(SOURCE_ESTIMATE, None, typed),
        Ok(RiRangeChoice::Estimate)
    );
    assert_eq!(
        choice_for_source(SOURCE_FILE, FILE, typed),
        Ok(designer(1.7, Some(2.15)))
    );
    assert_eq!(
        choice_for_source(SOURCE_TYPED, FILE, typed),
        Ok(designer(1.63, None))
    );
    // From File without a stated range is refused, and nothing invents one.
    assert!(choice_for_source(SOURCE_FILE, None, typed).is_err());
    assert!(choice_for_source(7, FILE, typed).is_err());
}

#[test]
fn the_estimate_is_never_a_number_in_the_choice() {
    // Whatever the worker holds, picking the estimate stores the choice alone.
    let choice = choice_for_source(SOURCE_ESTIMATE, FILE, ("1.63", "2.31")).unwrap();
    assert_eq!(choice, RiRangeChoice::Estimate);
    assert_eq!(typed_texts(choice), (String::new(), String::new()));
}

#[test]
fn the_preview_is_the_sheet_row_on_one_line() {
    let typed_index = MaterialSelection {
        refractive_index_override: Some(1.54),
        ..MaterialSelection::default()
    };
    let materials = [
        named("Sapphire"),
        MaterialSelection::default(),
        typed_index,
        named("  "),
    ];
    let found = estimate_statement(1.63, None);
    let choices = [
        (RiRangeChoice::Off, None, Estimate::Computing),
        (
            designer(1.54, Some(1.80)),
            Some(RiStatement {
                low: 1.54,
                high: Some(1.80),
                source: RiSource::Designer,
            }),
            Estimate::Computing,
        ),
        (
            RiRangeChoice::Estimate,
            Some(found),
            Estimate::Found(found),
        ),
    ];
    for (which, material) in materials.iter().enumerate() {
        for (choice, statement, estimate) in choices {
            let design = design_with(material.clone(), choice);
            let solved = design.solve().expect("every tier is pinned");
            let details = SheetDetails {
                ri_range: statement,
                ..SheetDetails::default()
            };
            let layout =
                SheetLayout::build(&design, &solved, SheetMaterials::default(), &details)
                    .expect("the solve has one entry per tier");
            let n_d = design.effective_refractive_index_with(&[]);
            let preview = preview_text(&design, n_d, estimate);
            assert_eq!(
                layout.design_data[0].1.replace(LINE_BREAK, " "),
                preview,
                "material {which}, {choice:?}"
            );
            if which == 2 && choice == RiRangeChoice::Off {
                assert_eq!(preview, "1.540", "a typed index names no species");
            }
            if which == 0 && matches!(choice, RiRangeChoice::Designer { .. }) {
                assert_eq!(preview, format!("1.54 to 1.80 (Sapphire {n_d:.3})"));
            }
        }
    }
}

#[test]
fn the_sentences_of_the_estimate_do_not_need_a_material() {
    let design = design_with(MaterialSelection::default(), RiRangeChoice::Estimate);
    let text = |estimate| preview_text(&design, 1.54, estimate);
    assert_eq!(
        text(Estimate::Computing),
        "Pleochroma estimate (computing...)"
    );
    assert_eq!(
        text(Estimate::Unsolved),
        "Pleochroma estimate (shown once the design is solved)"
    );
    assert_eq!(
        text(Estimate::NoRange),
        "Pleochroma estimate (no range found)"
    );
    assert_eq!(
        text(Estimate::Unavailable),
        "Pleochroma estimate (unavailable)"
    );
}

#[test]
fn the_preview_uses_the_index_of_a_custom_material() {
    let house_glass = || {
        let mut design = brilliant();
        design.material = named("House Glass");
        editor_on(design)
    };
    on_ui_thread(move || {
        let ui = MainWindow::new().expect("the window is built");
        let custom = GemMaterial::new_custom("House Glass", 1.7432, 0.0, 0.0, [0.0; 3]);
        let ctx = Arc::new(Mutex::new(RenderContext {
            custom_materials: Arc::new(vec![custom]),
            ..RenderContext::default()
        }));
        auto_solve::init(
            &crate::gui::solid_preview::preview_state::SolidPreviewState::new(Arc::new(
                crate::gui::solid_preview::preview_state::NullSink,
            )),
            &Arc::default(),
            &ctx,
            &crate::gui::editor::activity::ActivityRegistry::new(&ui),
        );
        ui.global::<crate::EditorModel>()
            .set_effective_ri_text("9.9999".into());
        push(&ui, &house_glass(), true);
        assert_eq!(
            ui.global::<RiFieldModel>().get_preview(),
            "1.743 (House Glass)"
        );
    });
    on_ui_thread(move || {
        let ui = MainWindow::new().expect("the window is built");
        let st = house_glass();
        push(&ui, &st, true);
        let n_d = st.design.effective_refractive_index_with(&[]);
        assert_eq!(
            ui.global::<RiFieldModel>().get_preview(),
            format!("{n_d:.3} (House Glass)")
        );
    });
}

#[test]
fn one_end_of_the_range_is_read_with_the_other() {
    let sentence = |what: &str, text: &str| parse_index(what, text).unwrap_err();
    let below = "The highest RI cannot be below the lowest.";
    let alone = "Type the lowest RI too, or clear the highest.";
    let stored = designer(1.54, Some(1.60));
    let low = |text, other, stored| choice_of_typed(End::Low, text, other, stored);
    let high = |text, other, stored| choice_of_typed(End::High, text, other, stored);
    let off = RiRangeChoice::Off;

    assert_eq!(low("1.63", None, stored), Err(below.to_owned()));
    assert_eq!(
        low("1.63", Some("1.80"), stored),
        Ok(designer(1.63, Some(1.80)))
    );
    assert_eq!(
        high("1.8", None, designer(1.543_219, None)),
        Ok(designer(1.543_219, Some(1.8)))
    );
    assert_eq!(high("1.8", None, off), Err(alone.to_owned()));
    assert_eq!(low("", None, stored), Err(alone.to_owned()));
    assert_eq!(low("", Some(""), stored), Ok(off));
    assert_eq!(high("", None, stored), Ok(designer(1.54, None)));
    assert_eq!(
        low("1,54", None, RiRangeChoice::Estimate),
        Ok(designer(1.54, None))
    );
    assert_eq!(low("abc", None, off), Err(sentence("Lowest RI", "abc")));
    assert_eq!(
        low("1.6", Some("9"), off),
        Err(sentence("Highest RI", "9"))
    );
    assert_eq!(
        low("1.54", Some("1.54"), off),
        Ok(designer(1.54, Some(1.54)))
    );
    assert_eq!(End::of_draft("ri-high"), End::High);
    assert_eq!(End::of_draft("ri-low"), End::Low);
}

#[test]
fn a_visit_of_another_source_keeps_the_typed_range_and_a_blanked_one_stays_in_type() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        state.borrow_mut().file_extras.file_ri_range = Some((1.5, None));
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup(&ui, &state, &ctx);
        let drafts = ui.global::<TypedDrafts>();
        drafts.on_text(|_, saved, _| saved);
        let model = ui.global::<RiFieldModel>();
        let choice = || state.borrow().design.ri_range_choice;
        let boxes = || {
            (
                model.get_typed_low().to_string(),
                model.get_typed_high().to_string(),
            )
        };
        let commit = |id: &str, text: &str| {
            model.invoke_commit_ri_end(id.into(), text.into()).to_string()
        };
        let both = ("1.54".to_owned(), "1.8".to_owned());

        model.invoke_source_chosen(SOURCE_TYPED);
        assert_eq!(commit("ri-low", "1.54"), "");
        assert_eq!(commit("ri-high", "1.80"), "");
        for other in [SOURCE_OFF, SOURCE_ESTIMATE, SOURCE_FILE] {
            model.invoke_source_chosen(other);
            assert_eq!(boxes(), both, "during the visit of {other}");
            model.invoke_source_chosen(SOURCE_TYPED);
            assert_eq!(boxes(), both, "after the visit of {other}");
            assert_eq!(choice(), designer(1.54, Some(1.80)), "{other}");
        }

        assert_eq!(commit("ri-high", ""), "");
        assert_eq!(boxes(), ("1.54".to_owned(), String::new()));
        drafts.on_text(|id, saved, _| {
            if id == "ri-high" {
                SharedString::new()
            } else {
                saved
            }
        });
        model.set_typed_high("1.8".into());
        assert_eq!(commit("ri-low", ""), "");
        assert_eq!(boxes(), (String::new(), String::new()));
        assert_eq!(choice(), RiRangeChoice::Off);
        assert_eq!(model.get_source_index(), SOURCE_TYPED);
        assert_eq!(model.get_error(), "");
    });
}

#[test]
fn a_committed_end_reaches_the_design_with_the_draft_of_the_other_end() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup(&ui, &state, &ctx);
        let drafts = ui.global::<TypedDrafts>();
        drafts.on_text(|id, saved, _| {
            if id == "ri-high" {
                "1.80".into()
            } else {
                saved
            }
        });
        let model = ui.global::<RiFieldModel>();
        let choice = || state.borrow().design.ri_range_choice;
        let steps = || state.borrow().history_position();
        let commit = |id: &str, text: &str| {
            model.invoke_commit_ri_end(id.into(), text.into()).to_string()
        };

        assert_eq!(commit("ri-low", "1.63"), "");
        assert_eq!(choice(), designer(1.63, Some(1.80)));
        assert_eq!(model.get_typed_low(), "1.63");
        assert_eq!(model.get_typed_high(), "1.8");

        drafts.on_text(|_, saved, _| saved);
        assert_eq!(commit("ri-high", ""), "");
        assert_eq!(choice(), designer(1.63, None));

        let refusal = parse_index("Lowest RI", "x").unwrap_err();
        assert_eq!(commit("ri-low", "x"), refusal);
        assert_eq!(choice(), designer(1.63, None));
        assert_eq!(model.get_typed_low(), "1.63");

        let before = steps();
        assert_eq!(commit("ri-low", "1.63"), "");
        assert_eq!(steps(), before);

        {
            let held = state.borrow_mut();
            assert_eq!(commit("ri-low", "1.7"), BUSY_EDIT_TEXT);
            drop(held);
        }
        ui.global::<crate::EditorModel>()
            .on_flush_pending_nudges(|| true);
        assert_eq!(commit("ri-low", "1.7"), BUSY_EDIT_TEXT);
        assert_eq!(steps(), before);
    });
}

#[test]
fn setting_the_choice_is_an_undoable_edit_that_marks_the_design_unsaved() {
    let mut st = EditorState::fresh();
    assert!(!st.is_dirty());

    assert!(apply_choice(&mut st, RiRangeChoice::Estimate));
    assert!(st.is_dirty());
    assert_eq!(st.design.ri_range_choice, RiRangeChoice::Estimate);
    assert!(st.history().can_undo());

    // The same choice again changes nothing, and adds no history step.
    st.mark_saved();
    assert!(!apply_choice(&mut st, RiRangeChoice::Estimate));
    assert!(!st.is_dirty());

    // Another choice after a save is unsaved again.
    assert!(apply_choice(&mut st, RiRangeChoice::Off));
    assert!(st.is_dirty());
    assert_eq!(st.design.ri_range_choice, RiRangeChoice::Off);

    // Ctrl+Z and Ctrl+Y move the choice both ways.
    assert!(st.undo().expect("the undo replays").is_some());
    assert_eq!(st.design.ri_range_choice, RiRangeChoice::Estimate);
    assert!(st.undo().expect("the undo replays").is_some());
    assert_eq!(st.design.ri_range_choice, RiRangeChoice::Off);
    assert!(st.redo().expect("the redo replays").is_some());
    assert_eq!(st.design.ri_range_choice, RiRangeChoice::Estimate);
}

#[test]
fn each_typed_end_is_one_undo_step() {
    let mut st = EditorState::fresh();
    assert!(apply_choice(&mut st, designer(1.54, None)));
    assert!(apply_choice(&mut st, designer(1.54, Some(1.80))));
    assert!(!apply_choice(&mut st, designer(1.54, Some(1.80))));
    assert_eq!(st.history_position(), 2);

    assert!(st.undo().expect("the undo replays").is_some());
    assert_eq!(st.design.ri_range_choice, designer(1.54, None));
    assert!(st.undo().expect("the undo replays").is_some());
    assert_eq!(st.design.ri_range_choice, RiRangeChoice::Off);
    assert!(!st.history().can_undo());
}

#[test]
fn a_range_edit_keeps_a_current_solve_and_optimize_result_current() {
    let mut st = EditorState::fresh();
    let before = st.current_design_id();
    let original_basis = ResultBasis::of(&st.session);
    st.deep_solve_result_basis = Some(original_basis.clone());
    let outcome = crate::gui::editor::state::tests::outcome_for_test();
    *st.pending_optimize.lock().unwrap() = Some((outcome, original_basis.clone()));

    assert!(apply_choice(&mut st, RiRangeChoice::Estimate));
    let now = st.current_design_id();
    assert_ne!(now, before, "the edit is a step in the history");
    assert!(st.deep_solve_result_basis.as_ref().is_some_and(|basis| basis.describes(&now)));
    let pending = st.pending_optimize.lock().unwrap();
    assert!(pending.as_ref().is_some_and(|(_, basis)| basis.describes(&now)));
    drop(pending);

    st.deep_solve_result_basis = Some(original_basis.clone());
    assert!(apply_choice(&mut st, RiRangeChoice::Off));
    assert_eq!(st.deep_solve_result_basis, Some(original_basis));
}

#[test]
fn a_choice_of_the_range_row_keeps_the_traced_range() {
    let mut st = editor_on(brilliant());
    hold(&st, Some(1.63));
    let ready = |st: &EditorState| {
        matches!(
            admission_for(&DesignKey::of(st)),
            Admission::Ready(range) if range.n_low == Some(1.63)
        )
    };

    assert!(apply_choice(&mut st, RiRangeChoice::Estimate));
    assert!(ready(&st), "after the choice");
    assert!(latest_for(&DesignKey::of(&st)).is_some_and(|range| range.n_low == Some(1.63)));
    assert!(st.undo().expect("the undo replays").is_some());
    assert!(ready(&st), "after its Undo");
    assert!(st.redo().expect("the redo replays").is_some());
    assert!(ready(&st), "after its Redo");
    assert!(apply_choice(&mut st, designer(1.58, None)));
    assert!(apply_choice(&mut st, designer(1.6, None)));
    assert!(ready(&st), "after a typed range");

    hold(&st, None);
    let key = DesignKey::of(&st);
    assert!(matches!(
        admission_for(&key),
        Admission::Wait(WaitFor::Trace)
    ));
    assert!(latest_for(&key).is_none());
}

#[test]
fn the_estimate_is_stored_as_the_choice_only() {
    let mut st = EditorState::fresh();
    assert!(apply_choice(&mut st, RiRangeChoice::Estimate));
    let extras = st.file_extras_for_write();
    let metadata = &extras.metadata;
    assert!(!metadata.unknown.contains_key("ri_min"));
    assert!(!metadata.unknown.contains_key("ri_max"));
    assert_eq!(
        metadata
            .unknown
            .get("ri_range_source")
            .and_then(toml::Value::as_str),
        Some("estimate")
    );
}

#[test]
fn choosing_off_does_not_lose_the_range_the_file_states() {
    let mut opened = EditorState::fresh();
    opened.file_extras = crate::gui::editor::state::DesignFileExtras::new(
        {
            let mut metadata = pleochroma_cut_core::native::DesignMetadata::default();
            metadata.set_ri_range_choice(designer(1.7, Some(2.15)));
            metadata
        },
        Vec::new(),
    );
    // Opening a design takes the stated range into the design.
    let mut st = EditorState::fresh();
    st.replace_wholesale(opened);
    assert_eq!(st.design.ri_range_choice, designer(1.7, Some(2.15)));
    assert_eq!(st.file_extras.file_ri_range, FILE);
    assert!(apply_choice(&mut st, RiRangeChoice::Off));
    assert_eq!(
        st.file_extras.file_ri_range, FILE,
        "From File stays offered"
    );
    assert!(apply_choice(&mut st, designer(1.7, Some(2.15))));
    assert_eq!(
        source_for(
            st.design.ri_range_choice,
            st.file_extras.file_ri_range,
            None
        ),
        SOURCE_FILE
    );
}

#[test]
fn escape_and_a_click_beside_the_question_cancel_the_waiting_export() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        ui.window()
            .set_size(slint::LogicalSize::new(1280.0, 800.0));
        let model = ui.global::<RiFieldModel>();
        let cancels = Calls::<()>::default();
        let skips = Calls::<()>::default();
        let cancel = cancels.sink();
        model.on_cancel_export_wait(move || cancel(()));
        let skip = skips.sink();
        model.on_skip_export_wait(move || skip(()));
        model.set_export_waiting(true);
        pump(100);

        keys(&ui, "Escape");
        assert_eq!(cancels.take(), [()]);
        assert_eq!(skips.take(), [] as [(); 0]);

        pump(600);
        // Beside the card and below the window's menu bar.
        click_at(&ui, 20.0, 400.0);
        pump(100);
        assert_eq!(cancels.take(), [()]);
        assert_eq!(skips.take(), [] as [(); 0]);
    });
}
