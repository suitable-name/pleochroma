//! The planner's saved-plan callbacks: which flow each one reaches, and how each flow ends.

mod saving;

use super::{
    fixtures::{plain_block, sample_layout, settings, write},
    list::{land_delete, land_list, land_rename},
    open::{finish_open, prepare_open},
    save::{SaveAsk, land_prepared, land_written, prepare_save, snapshot},
    store::{self, ListedPlan, RenameRefusal},
    tests_db::{TestVault, add_design, library, store_plan_text},
    transfer::{Exported, Imported, finish_import, land_export},
};
use crate::{
    MainWindow, MessageModel, RoughPlanModel,
    gui::{
        background::{self, Lost},
        rough_plan::{
            editing,
            host::{Host, close_planner_window, host_for_test},
            run::{ResultsSource, Screen, restore_previous},
        },
    },
    local_time::WallClock,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::rough_planner::{
    inputs::built_in_choices,
    saved_texts::{PLAN_RUNNING_MESSAGE, banner_text},
};
use slint::{ComponentHandle, Model};
use std::{collections::BTreeMap, path::PathBuf, rc::Rc};

const CREATED: i64 = 1_790_726_400;

#[test]
fn the_reason_of_an_error_is_the_whole_chain() {
    let error = anyhow::anyhow!("disk is full").context("The library edit could not be committed");
    assert_eq!(
        super::reason(&error),
        "The library edit could not be committed: disk is full"
    );
}

/// A planner that shows `count` planned layouts nobody has saved, over `vault`.
fn planner_with_layouts(vault: &TestVault, count: usize) -> (MainWindow, Rc<Host>) {
    let (main, host) = host_for_test(&vault.handle());
    host.session.borrow_mut().choices = built_in_choices();
    host.window.global::<RoughPlanModel>().set_material_index(0);
    editing::install_base(&host, plain_block().base);
    {
        let mut session = host.session.borrow_mut();
        session.run.shown.layouts = vec![sample_layout(); count];
        session.run.shown.plan_model = Some(plain_block());
        session.run.shown.plan_settings = Some(settings());
        session.run.shown.material_name = "Aquamarine".into();
        session.run.shown.titles =
            BTreeMap::from([(1, "Barion Oval".to_owned()), (2, "Emerald".to_owned())]);
        session.run.keep = vec![false; count];
        session.run.generation += 1;
        session.run.publish_revision(false, count);
    }
    editing::push_history_flags(&host);
    (main, host)
}

/// [`planner_with_layouts`] with three layouts that are saved plan 4, opened and unchanged.
fn planner_with_plan_four(vault: &TestVault) -> (MainWindow, Rc<Host>) {
    let (main, host) = planner_with_layouts(vault, 3);
    {
        let mut session = host.session.borrow_mut();
        session.run.shown.source = ResultsSource::Loaded {
            plan_id: 4,
            name: "Old".to_owned(),
            created_at: CREATED,
        };
        session.saved.bind_for_test(vault, 4, "Old", plain_block());
        let revision = session.run.revision;
        assert!(session.run.checkpoint(revision));
    }
    editing::push_history_flags(&host);
    (main, host)
}

#[test]
fn a_save_whose_worker_was_refused_gives_the_typed_name_back() {
    const TEXT: &str = "The plan could not be saved: the worker thread could not be created (limit).";
    on_ui_thread(|| {
        let vault = library();
        let (_main, host) = planner_with_layouts(&vault, 1);
        let model = host.window.global::<RoughPlanModel>();
        let ask = || SaveAsk {
            name: "Refused".into(),
            count: 1,
            all_rows: 1,
            revision: host.session.borrow().run.revision,
            asked: host.session.borrow().history.overrides.stones.clone(),
            #[cfg(feature = "ui-harness")]
            action: 0,
        };
        for written in [false, true] {
            model.set_save_name_open(false);
            model.set_save_name("".into());
            model.set_error_text("".into());
            if written {
                land_written(&host, ask(), Err(TEXT.into()));
            } else {
                land_prepared(&host, ask(), Err(TEXT.into()));
            }
            assert!(model.get_save_name_open(), "written {written}");
            assert_eq!(model.get_save_name().as_str(), "Refused");
            assert_eq!(model.get_error_text().as_str(), TEXT);
            assert!(host.session.borrow().run.results_unsaved);
        }
        close_planner_window();
    });
}

#[test]
fn every_other_flow_of_the_saved_plans_says_why_it_failed() {
    on_ui_thread(|| {
        let vault = library();
        let (_main, host) = planner_with_layouts(&vault, 1);
        let model = host.window.global::<RoughPlanModel>();
        let list_seq = || host.session.borrow().saved.list_seq;
        let check = |text: &str, land: &dyn Fn(), reads_again: bool| {
            model.set_error_text("".into());
            let before = list_seq();
            land();
            assert_eq!(model.get_error_text().as_str(), text);
            assert_eq!(list_seq(), before + u64::from(reads_again), "{text}");
        };
        let text = "The saved plans could not be listed: x";
        check(
            text,
            &|| land_list(&host, list_seq(), Err(text.into())),
            false,
        );
        let text = "The plan could not be renamed: x";
        check(
            text,
            &|| land_rename(&host, 4, "New", Err(RenameRefusal::Failed(text.into()))),
            false,
        );
        let text = "The plan could not be deleted: x";
        check(text, &|| land_delete(&host, 4, Err(text.into())), true);
        let text = "The saved plan could not be opened: x";
        let open_seq = host.session.borrow().saved.open_seq;
        check(
            text,
            &|| finish_open(&host, open_seq, Err(text.into())),
            false,
        );
        close_planner_window();
    });
}

#[test]
fn a_refused_rename_leaves_the_field_open() {
    on_ui_thread(|| {
        let vault = library();
        let (_main, host) = planner_with_layouts(&vault, 1);
        let model = host.window.global::<RoughPlanModel>();
        let list_seq = || host.session.borrow().saved.list_seq;
        let rows = [
            (Ok(()), "", true),
            (Err(RenameRefusal::Gone("g".into())), "g", true),
            (Err(RenameRefusal::Taken("t".into())), "t", false),
            (Err(RenameRefusal::Failed("f".into())), "f", false),
        ];
        for (answer, text, reads_again) in rows {
            model.set_error_text("".into());
            let before = list_seq();
            land_rename(&host, 4, "A", answer);
            assert_eq!(model.get_error_text().as_str(), text);
            assert_eq!(list_seq(), before + u64::from(reads_again), "{text}");
        }
        let before = list_seq();
        model.invoke_rename_saved(4, "   ".into());
        assert_eq!(
            model.get_error_text().as_str(),
            "A saved plan needs a name."
        );
        assert_eq!(list_seq(), before);
        close_planner_window();
    });
}

#[test]
fn only_the_newest_list_answer_is_shown() {
    on_ui_thread(|| {
        let vault = library();
        let (_main, host) = planner_with_layouts(&vault, 1);
        let model = host.window.global::<RoughPlanModel>();
        let plan = |id, name: &str| ListedPlan {
            id,
            name: name.into(),
            summary: "s".into(),
            date: "2026-09-30".into(),
        };
        let names = || {
            model
                .get_saved_plans()
                .iter()
                .map(|row| row.name.to_string())
                .collect::<Vec<_>>()
        };
        let seq = host.session.borrow().saved.list_seq;
        land_list(&host, seq - 1, Ok(vec![plan(1, "A")]));
        assert_eq!(names(), [] as [&str; 0]);
        land_list(&host, seq, Ok(vec![plan(1, "A"), plan(2, "B")]));
        assert_eq!(names(), ["A", "B"]);
        land_list(&host, seq, Ok(Vec::new()));
        assert_eq!(names(), [] as [&str; 0]);
        close_planner_window();
    });
}

#[test]
fn a_panicking_saved_plan_job_ends_in_a_sentence() {
    let what = "The plan could not be saved";
    assert_eq!(
        background::settled::<()>(Err(Lost::Panicked), what),
        Err("The plan could not be saved: the work stopped because of an internal error.".to_owned())
    );
    assert_eq!(
        background::settled(Ok(Err::<(), _>("disk".to_owned())), what),
        Err("disk".to_owned())
    );
    assert_eq!(background::settled(Ok(Ok(7)), "x"), Ok(7));
}

#[test]
fn the_banner_on_screen_follows_a_rename() {
    on_ui_thread(|| {
        let vault = library();
        let (_main, host) = planner_with_plan_four(&vault);
        let model = host.window.global::<RoughPlanModel>();
        model.set_error_text("".into());

        model.set_loaded_banner("old".into());
        land_rename(&host, 4, "New", Ok(()));
        let banner = banner_text("New", WallClock::at(CREATED).seconds());
        assert_eq!(model.get_loaded_banner(), banner.as_str());

        model.set_loaded_banner("".into());
        land_rename(&host, 4, "Newer", Ok(()));
        assert_eq!(model.get_loaded_banner(), "");

        model.set_loaded_banner("old".into());
        land_rename(&host, 5, "Other", Ok(()));
        assert_eq!(model.get_loaded_banner(), "old");
        assert_eq!(model.get_error_text().as_str(), "");
        close_planner_window();
    });
}

#[test]
fn a_cancelled_run_shows_the_banner_with_the_present_name() {
    on_ui_thread(|| {
        let vault = library();
        let (_main, host) = planner_with_plan_four(&vault);
        let model = host.window.global::<RoughPlanModel>();
        model.set_loaded_banner("old".into());
        let screen = Screen::capture(&model);
        host.session.borrow_mut().begin_result_run(screen);
        land_rename(&host, 4, "New", Ok(()));

        assert!(restore_previous(&host));
        let banner = model.get_loaded_banner();
        assert!(banner.starts_with("Saved plan \"New\""), "{banner}");
        assert!(!restore_previous(&host));
        assert_eq!(model.get_loaded_banner(), banner);
        close_planner_window();
    });
}

#[test]
fn a_delete_is_followed_on_screen_and_a_missing_plan_is_told() {
    on_ui_thread(|| {
        let vault = library();
        let (_main, host) = planner_with_plan_four(&vault);
        let model = host.window.global::<RoughPlanModel>();
        model.set_loaded_banner("b".into());
        let rows: [(i64, Result<bool, String>, &str, bool); 4] = [
            (5, Ok(true), "", false),
            (7, Ok(false), "Saved rough plan #7 no longer exists.", false),
            (4, Err("x".into()), "x", false),
            (4, Ok(true), "", true),
        ];
        for (id, result, error, lost) in rows {
            model.set_error_text("".into());
            let before = host.session.borrow().saved.list_seq;
            land_delete(&host, id, result);
            assert_eq!(model.get_error_text().as_str(), error, "plan {id}");
            assert_eq!(model.get_loaded_banner(), if lost { "" } else { "b" });
            assert_eq!(model.get_results_unsaved(), lost, "plan {id}");
            assert_eq!(host.session.borrow().saved.list_seq, before + 1);
        }
        close_planner_window();
    });
}

#[test]
fn a_save_that_finds_its_plan_gone_detaches_the_layouts() {
    on_ui_thread(|| {
        let vault = library();
        add_design(&vault, "Barion Oval", 3.0);
        add_design(&vault, "Emerald", 4.0);
        let (_main, host) = planner_with_layouts(&vault, 3);
        let model = host.window.global::<RoughPlanModel>();

        let taken = snapshot(&host.session.borrow(), false).expect("snapshot");
        let first = prepare_save(&vault, "Three", &taken)
            .expect("prepared")
            .commit(&vault)
            .expect("saved");
        let id = first.revision.plan.id;
        {
            let mut session = host.session.borrow_mut();
            session.run.shown.source = ResultsSource::Loaded {
                plan_id: id,
                name: "Three".into(),
                created_at: first.revision.plan.created,
            };
            session.saved.bind_for_test(&vault, id, "Three", plain_block());
            let revision = session.run.revision;
            assert!(session.run.checkpoint(revision));
        }
        model.set_loaded_banner("b".into());
        editing::push_history_flags(&host);
        assert!(!model.get_results_unsaved());

        assert_eq!(store::delete_saved(&vault, id), Ok(true));

        // The binding above stands for the row as stored, without its content.
        host.session.borrow_mut().run.keep = vec![true, false, false];
        let taken = snapshot(&host.session.borrow(), true).expect("snapshot");
        let prepared = prepare_save(&vault, "One", &taken).expect("prepared");
        assert_eq!(prepared.lost_source, Some(id));
        let committed = prepared.commit(&vault).expect("saved");
        let ask = |name: &str, count| {
            let session = host.session.borrow();
            SaveAsk {
                name: name.into(),
                count,
                all_rows: 3,
                revision: session.run.revision,
                asked: session.history.overrides.stones.clone(),
                #[cfg(feature = "ui-harness")]
                action: 0,
            }
        };
        land_written(&host, ask("One", 1), Ok(committed));
        {
            let session = host.session.borrow();
            assert_eq!(session.run.shown.source, ResultsSource::Detached);
            assert_eq!(session.saved.source_plan(), None);
            assert!(session.run.results_unsaved);
        }
        assert!(model.get_results_unsaved());
        assert_eq!(model.get_loaded_banner(), "");

        let taken = snapshot(&host.session.borrow(), false).expect("snapshot");
        let committed = prepare_save(&vault, "All", &taken)
            .expect("prepared")
            .commit(&vault)
            .expect("saved");
        let all = committed.revision.plan.id;
        land_written(&host, ask("All", 3), Ok(committed));
        {
            let session = host.session.borrow();
            assert!(matches!(
                &session.run.shown.source,
                ResultsSource::Loaded { plan_id, name, .. } if *plan_id == all && name == "All"
            ));
            assert_eq!(session.saved.source_plan(), Some((all, "All")));
            assert!(!session.run.results_unsaved);
        }
        let banner = model.get_loaded_banner();
        assert!(banner.starts_with("Saved plan \"All\""), "{banner}");
        close_planner_window();
    });
}

#[test]
fn the_end_of_an_export_is_told() {
    on_ui_thread(|| {
        let vault = library();
        let (_main, host) = planner_with_layouts(&vault, 1);
        host.window.show().expect("the planner shows");
        let model = host.window.global::<RoughPlanModel>();
        let messages = host.window.global::<MessageModel>();
        let target = PathBuf::from("x/plan.psrd");
        let told = format!("Exported the plan to {}.", target.display());

        land_export(&host, 1, Ok(Exported::Written(target)));
        assert_eq!(messages.get_text().as_str(), told);
        assert_eq!(messages.get_kind().as_str(), "success");
        assert_eq!(model.get_status_text().as_str(), told);

        land_export(&host, 1, Err("E".into()));
        assert_eq!(model.get_error_text().as_str(), "E");
        close_planner_window();
    });
}

#[test]
fn an_import_reports_itself_whatever_was_edited() {
    const BAD: &str = "a.psrd is not a usable rough plan: x";
    const SHOWN: &str = "Imported the plan as \"Two\".";
    const RUNS: &str = "Imported the plan as \"Two\". Open it from Saved Plans when the running plan has finished.";
    const EDITED: &str = "Imported the plan as \"Two\". It was not opened, because the rough or a layout was changed meanwhile. Open it from Saved Plans.";
    on_ui_thread(|| {
        let vault = library();
        let (_main, host) = planner_with_layouts(&vault, 1);
        host.window.show().expect("the planner shows");
        let model = host.window.global::<RoughPlanModel>();
        let messages = host.window.global::<MessageModel>();
        let text = write(&plain_block(), &[sample_layout(), sample_layout()]);
        let id = store_plan_text(&vault, "Two", &text);
        let imported = || -> Result<Imported, String> {
            Ok(Imported {
                name: "Two".into(),
                opened: prepare_open(&vault, id),
            })
        };
        let unread = || -> Result<Imported, String> {
            Ok(Imported {
                name: "Two".into(),
                opened: Err("gone".into()),
            })
        };
        // The row, the answer, how old its number is, whether a plan runs, the error line,
        // the message ("" for none) and whether the rows of the plan are asked for.
        let rows = [
            (1, Err(BAD.into()), 0, false, BAD, "", false),
            (2, Err(BAD.into()), 1, false, BAD, "", false),
            (3, imported(), 0, true, "", RUNS, false),
            (4, imported(), 1, false, "", EDITED, false),
            (5, unread(), 0, false, "gone", SHOWN, false),
            (6, imported(), 0, false, "", SHOWN, true),
        ];
        for (row, result, age, running, error, said, asks) in rows {
            model.set_running(running);
            model.set_error_text("".into());
            messages.invoke_dismiss_newest();
            let (seq, list_seq, generation, shown) = {
                let session = host.session.borrow();
                (
                    session.saved.open_seq.wrapping_sub(age),
                    session.saved.list_seq,
                    session.run.generation,
                    session.run.shown.layouts.clone(),
                )
            };
            finish_import(&host, seq, result);
            assert_eq!(model.get_error_text().as_str(), error, "row {row}");
            assert_eq!(messages.get_visible(), !said.is_empty(), "row {row}");
            if !said.is_empty() {
                assert_eq!(messages.get_text().as_str(), said, "row {row}");
                assert_eq!(messages.get_kind().as_str(), "success", "row {row}");
            }
            let session = host.session.borrow();
            assert_eq!(session.saved.list_seq, list_seq + 1, "row {row}");
            assert_eq!(
                session.run.generation,
                generation + u64::from(asks),
                "row {row}"
            );
            assert_eq!(session.run.shown.layouts, shown, "row {row}");
        }
        close_planner_window();
    });
}

#[test]
fn the_three_callbacks_reach_their_flows() {
    on_ui_thread(|| {
        let vault = library();
        let (_main, host) = planner_with_layouts(&vault, 1);
        let model = host.window.global::<RoughPlanModel>();
        assert!(host.session.borrow().run.results_unsaved);

        model.invoke_open_saved(7);
        assert!(model.get_confirm_replace_open());
        assert_eq!(model.get_confirm_replace_count(), 1);
        assert_eq!(host.session.borrow().run.shown.layouts, [sample_layout()]);

        {
            let mut session = host.session.borrow_mut();
            let revision = session.run.revision;
            assert!(session.run.checkpoint(revision));
        }
        model.set_running(true);
        model.invoke_open_saved(7);
        assert_eq!(model.get_error_text().as_str(), PLAN_RUNNING_MESSAGE);
        assert_eq!(host.session.borrow().run.shown.layouts, [sample_layout()]);

        model.invoke_delete_saved(7);
        close_planner_window();
    });
}
