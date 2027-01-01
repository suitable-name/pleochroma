use super::{
    follow_facts, plan_saved, refresh_from_planner, reload_done, restore_done, window_free,
    with_reason,
};
use crate::{
    gui::rough_colour::wizard::{
        brush::BrushMode,
        compare::fixtures::sample_fit,
        fitwork::SurfaceChoice,
        host::Host,
        locate_changed,
        question::Question,
        state::{Job, LoadedColour, LocateFacts, RestoredColour, State, StoredOffer},
        steps::Step,
        test_fixtures::{
            Planner, context, fitted_state, one_zone, ready_state, two_view_rig, wizard,
        },
        view_model::push_all,
    },
    settings::{SettingsFile, SettingsPersister},
};
use pleochroma_cut_core::rough_plan::photometry::flag;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::model::zoning::{ColourRevision, RoughColourRow};
use slint::{ComponentHandle as _, Model as _};
use std::{
    rc::Rc,
    sync::{Arc, atomic::AtomicBool},
};

/// What the restore job answers when the plan has a stored color.
fn restored(problems: Vec<String>) -> RestoredColour {
    RestoredColour {
        zoned: one_zone(),
        fit: Some(sample_fit()),
        views: Vec::new(),
        problems,
        revision: ColourRevision::default(),
    }
}

/// A window on the saved plan 7 with nothing made yet.
fn on_plan_7() -> Rc<Host> {
    let mut state = State::new();
    state.context = Some(context(1, Some(7)));
    wizard(&Planner::default(), state)
}

const SENTENCE: &str = "Restored the rough color stored with this plan (no cached photos). The fit report and the zones are shown; the render is not stored, so run the fit again to compare it with the photos.";

#[test]
fn opening_the_wizard_on_another_rough_starts_clean() {
    on_ui_thread(|| {
        let mut state = State::new();
        state.context = Some(context(7, Some(1)));
        state.sync_views();
        state.windows.extend([4, 5]);
        state.marks.click(0, [1.0, 2.0]);
        state.surface = SurfaceChoice::FrostedAuto;
        state.files[0].stone = Some("stone.tif".into());
        state.files[0].white = vec!["white.tif".into()];
        let planner = Planner::default();
        let host = wizard(&planner, state);
        push_all(&host);
        let w = &host.window;
        assert!(w.get_windows_text().starts_with("2 faces"));
        assert_eq!(w.get_surface_index(), 2);

        planner.context.replace(Some(context(8, None)));
        refresh_from_planner(&host, None);

        assert!(w.get_windows_text().starts_with("0 faces"));
        assert_eq!(w.get_surface_index(), 0);
        assert_eq!(w.get_mark_text().as_str(), "No marks yet.");
        let slot = w.get_slots().row_data(0).expect("view 0");
        assert_eq!(slot.stone.as_str(), "");
        assert_eq!(slot.white.as_str(), "white.tif");
        assert_eq!(w.get_status_text().as_str(), "");
    });
}

/// A save of the plan is only remembered: nothing is read, although the library of the test
/// holds no plan 7. A save under another plan forgets the loaded color.
#[test]
fn a_saved_plan_keeps_the_loaded_color() {
    on_ui_thread(|| {
        let loaded = LoadedColour {
            revision: ColourRevision {
                colour: Some(RoughColourRow {
                    plan_id: 7,
                    zoned_json: "{}".into(),
                    fit_json: "{}".into(),
                    version: 1,
                    created: 5,
                }),
                ..ColourRevision::default()
            },
            plan_saved: false,
        };
        let planner = Planner::default();
        planner.context.replace(Some(context(1, Some(7))));
        let window_with = |loaded: Option<LoadedColour>| {
            let mut state = State::new();
            state.context = Some(context(1, Some(7)));
            state.geometry = Some(one_zone());
            state.loaded_colour = loaded;
            wizard(&planner, state)
        };

        let host = window_with(Some(loaded.clone()));
        plan_saved(&host);
        {
            let state = host.state.borrow();
            let kept = state.loaded_colour.as_ref().expect("still loaded");
            assert!(kept.plan_saved);
            let created = kept.revision.colour.as_ref().map(|row| row.created);
            assert_eq!(created, Some(5));
        }

        let host = window_with(None);
        plan_saved(&host);
        assert!(host.state.borrow().loaded_colour.is_none());

        let host = window_with(Some(loaded));
        planner.context.replace(Some(context(1, None)));
        plan_saved(&host);
        let state = host.state.borrow();
        assert!(state.loaded_colour.is_none());
        assert!(state.geometry.is_none() && state.job.is_none());
    });
}

#[test]
fn a_reason_stands_before_the_result_of_the_restore() {
    on_ui_thread(|| {
        const OTHER: &str = "The saved plan in the Rough Planner is not the plan this fit was made for. Open the wizard again.";
        assert_eq!(with_reason(Some("A."), "B."), "A. B.");
        assert_eq!(with_reason(None, "B."), "B.");
        let cancelled = || Err("Cancelled.".to_owned());
        let damaged = || vec!["One part is damaged.".to_owned()];
        let rows = [
            (
                Some(OTHER),
                Ok(Some(restored(Vec::new()))),
                format!("{OTHER} {SENTENCE}"),
                "",
            ),
            (Some(OTHER), Ok(None), OTHER.to_owned(), ""),
            (
                Some(OTHER),
                cancelled(),
                format!("{OTHER} Cancelled."),
                "",
            ),
            (None, Ok(Some(restored(Vec::new()))), String::new(), SENTENCE),
            (
                None,
                Ok(Some(restored(damaged()))),
                format!("{SENTENCE} One part is damaged."),
                "",
            ),
            (None, Ok(None), String::new(), ""),
            (None, cancelled(), "Cancelled.".to_owned(), ""),
        ];
        for (reason, result, error, status) in rows {
            let host = wizard(&Planner::default(), State::new());
            restore_done(&host, reason, result);
            assert_eq!(host.window.get_error_text().as_str(), error);
            assert_eq!(host.window.get_status_text().as_str(), status);
        }
    });
}

#[test]
fn each_answer_of_a_restore_and_a_reload_is_shown_and_settles_the_offer() {
    on_ui_thread(|| {
        let offer = |host: &Host| {
            let offer = host.state.borrow().stored_offer;
            assert_eq!(
                host.window.get_reload_offered(),
                offer == StoredOffer::OnRequest
            );
            offer
        };
        let restore_rows = [
            (Ok(None), StoredOffer::Settled),
            (Ok(Some(restored(Vec::new()))), StoredOffer::Settled),
            (Err("Cancelled.".to_owned()), StoredOffer::OnRequest),
        ];
        for (answer, expected) in restore_rows {
            let host = on_plan_7();
            restore_done(&host, None, answer);
            assert_eq!(offer(&host), expected);
        }

        let host = on_plan_7();
        reload_done(&host, Ok(None));
        assert_eq!(offer(&host), StoredOffer::Settled);
        assert_eq!(
            host.window.get_status_text().as_str(),
            "This saved plan holds no rough color."
        );

        let host = on_plan_7();
        reload_done(&host, Ok(Some(restored(Vec::new()))));
        assert_eq!(offer(&host), StoredOffer::Settled);
        assert_eq!(host.window.get_status_text().as_str(), SENTENCE);

        let host = on_plan_7();
        reload_done(
            &host,
            Ok(Some(restored(vec!["One part is damaged.".to_owned()]))),
        );
        assert_eq!(offer(&host), StoredOffer::Settled);
        assert_eq!(
            host.window.get_error_text().as_str(),
            format!("{SENTENCE} One part is damaged.")
        );

        let host = on_plan_7();
        reload_done(
            &host,
            Err("The stored rough color cannot be used: x".to_owned()),
        );
        assert_eq!(offer(&host), StoredOffer::OnRequest);
        assert_eq!(
            host.window.get_error_text().as_str(),
            "The stored rough color cannot be used: x"
        );
    });
}

#[test]
fn a_finished_step_takes_up_a_restore_that_is_due() {
    on_ui_thread(|| {
        let host = on_plan_7();
        window_free(&host);
        assert!(host.state.borrow().job.is_some());
        assert_eq!(
            host.window.get_busy_text().as_str(),
            "Loading the stored rough color..."
        );

        let host = on_plan_7();
        host.state.borrow_mut().stored_offer = StoredOffer::Settled;
        window_free(&host);
        assert!(host.state.borrow().job.is_none());
    });
}

/// `state`'s rigs and alignment, moved along x by `x` mm.
fn facts(state: &State, x: f64) -> LocateFacts {
    let mut facts = LocateFacts {
        rigs: state.rigs.clone(),
        alignment: state.alignment.clone(),
    };
    if let Some(alignment) = facts.alignment.as_mut() {
        alignment.transform.translation = [x, 0.0, 0.0];
    }
    facts
}

#[test]
fn a_change_during_a_step_waits_for_its_end() {
    on_ui_thread(|| {
        let mut state = ready_state();
        let view = state.prepared[0]
            .as_mut()
            .map(Arc::make_mut)
            .expect("view 0");
        assert!(view.paint([1.5, 1.5], 1.0, BrushMode::Exclude) > 0);
        let same = facts(&state, 0.0);
        let moved = facts(&state, 1.0);
        let moved2 = facts(&state, 2.0);
        let host = wizard(&Planner::default(), state);
        let x = || {
            let state = host.state.borrow();
            state.alignment.as_ref().map(|a| a.transform.translation[0])
        };
        let kept_view = || host.state.borrow().prepared[0].is_some();
        let asked_x = || match &host.state.borrow().question {
            Some(Question::TakeLocate(facts)) => facts
                .alignment
                .as_ref()
                .map(|a| a.transform.translation[0]),
            _ => None,
        };

        {
            let mut state = host.state.borrow_mut();
            state.job = Some(Job {
                ticket: 1,
                cancel: Arc::new(AtomicBool::new(false)),
                epoch: state.input_epoch,
            });
        }
        follow_facts(&host, moved.clone());
        assert!(host.state.borrow().locate_waiting);
        assert_eq!(x(), Some(0.0));
        assert!(host.state.borrow().question.is_none());

        host.state.borrow_mut().job = None;
        window_free(&host);
        assert!(!host.state.borrow().locate_waiting);
        window_free(&host);
        assert_eq!(x(), Some(0.0));

        follow_facts(&host, moved);
        follow_facts(&host, moved2.clone());
        assert_eq!(asked_x(), Some(2.0));
        assert_eq!(x(), Some(0.0));
        assert!(kept_view());

        follow_facts(&host, same);
        assert!(host.state.borrow().question.is_none());

        follow_facts(&host, moved2.clone());
        host.window.invoke_question_kept();
        assert!(host.state.borrow().question.is_none());
        assert!(!host.window.get_question_open());
        assert_eq!(x(), Some(0.0));
        assert!(kept_view());

        follow_facts(&host, moved2);
        host.window.invoke_question_accepted();
        assert!(!host.window.get_question_open());
        assert_eq!(x(), Some(2.0));
        assert!(!kept_view());

        host.state.borrow_mut().question = Some(Question::ChangeRig {
            name: "Cube".into(),
        });
        let same = facts(&host.state.borrow(), 2.0);
        follow_facts(&host, same);
        assert!(matches!(
            host.state.borrow().question,
            Some(Question::ChangeRig { .. })
        ));
    });
}

/// [`fitted_state`] on the Fit step with the rigs "Bench" and "Cube", "Bench" in use, and one
/// brush mark on view 0.
fn marked_on_the_bench() -> State {
    let mut state = fitted_state();
    let rig = ready_state().rigs[0].clone();
    let mut bench = rig.clone();
    bench.name = "Bench".to_owned();
    let mut cube = rig;
    cube.name = "Cube".to_owned();
    state.rigs = vec![bench, cube];
    state.rig_index = Some(0);
    let view = state.prepared[0]
        .as_mut()
        .map(Arc::make_mut)
        .expect("view 0");
    view.paint(
        [1.5, 1.5],
        0.75,
        crate::gui::rough_colour::wizard::brush::BrushMode::Exclude,
    );
    state.step = Step::Fit;
    state
}

/// The typed numbers go in before the rig question, and a refused one stops the pick.
#[test]
fn a_typed_number_is_taken_before_the_rig_question() {
    on_ui_thread(|| {
        let host = wizard(&Planner::default(), marked_on_the_bench());
        push_all(&host);
        let w = &host.window;
        let rig = || host.state.borrow().rig_index;
        let softness = || {
            host.state
                .borrow()
                .geometry
                .as_ref()
                .map_or(0.0, |geometry| geometry.boundary_softness_mm)
        };

        w.set_softness_text("abc".into());
        w.invoke_rig_selected(1);
        assert!(!w.get_question_open());
        assert_eq!((rig(), w.get_rig_index()), (Some(0), 0));
        assert_eq!(w.get_softness_text().as_str(), "abc");
        assert_eq!(
            w.get_error_text().as_str(),
            "The softness is not a number."
        );
        assert!(host.state.borrow().fit.is_some());

        w.set_softness_text("0.5".into());
        w.invoke_rig_selected(1);
        assert!((softness() - 0.5).abs() < f32::EPSILON);
        assert!(host.state.borrow().fit.is_none());
        assert!(w.get_question_open());
        assert_eq!(rig(), Some(0));

        w.invoke_question_kept();
        assert!(!w.get_question_open());
        assert_eq!(rig(), Some(0));
        let marks = host.state.borrow().prepared[0]
            .as_ref()
            .map(|view| view.masks.user().count(flag::USER));
        assert_eq!(marks, Some(1));

        w.invoke_rig_selected(1);
        w.invoke_question_accepted();
        assert_eq!(rig(), Some(1));
        assert!(host.state.borrow().prepared.iter().all(Option::is_none));
        assert!((softness() - 0.5).abs() < f32::EPSILON);

        w.invoke_rig_selected(1);
        assert!(!w.get_question_open());
        assert_eq!(rig(), Some(1));
    });
}

#[test]
fn a_saved_rig_reaches_the_open_wizard() {
    on_ui_thread(|| {
        let dir = tempfile::tempdir().expect("a folder");
        let persister = Arc::new(SettingsPersister::spawn(
            dir.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        SettingsPersister::install_for_this_thread(&persister);
        let planner = Planner::default();
        planner.context.replace(Some(context(1, None)));
        let mut state = State::new();
        state.context = Some(context(1, None));
        let host = wizard(&planner, state);
        persister.update(|file| file.rig_profiles.push(two_view_rig()));

        locate_changed();
        assert_eq!(host.window.get_rig_names().row_count(), 0, "hidden");

        host.window.show().expect("a window");
        locate_changed();
        let names = host.window.get_rig_names();
        assert_eq!(names.row_count(), 1);
        assert_eq!(names.row_data(0).as_deref(), Some("test"));
        assert_eq!(host.window.get_rig_index(), 0);
        let text = host.window.get_align_text();
        assert!(
            text.starts_with("The mesh is not aligned to the rig yet."),
            "{text}"
        );
    });
}
