//! The "Stone Orientation" job and switch: what it says in the planner, what its landing puts
//! into the window and what the work of its thread answers.

use super::*;
use crate::{
    RoughPlanModel,
    bridge::library::source::LibrarySource,
    gui::{
        background::Question,
        rough_colour::{
            store::load_pose_choices,
            test_store::{save_wizard_poses, watermelon},
        },
        rough_plan::{
            axis,
            run::DesignStatus,
            saved::{fixtures::write, tests_db::store_plan_text},
        },
        vault_desk::Vault,
    },
    settings::WorkerSettings,
};
use pleochroma_cut_core::rough_plan::orientation::StoneChoice;
use pleochroma_cut_ui_units::pump;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::collections::BTreeMap;

const CHANGED: &str = "The saved plan changed while the stone orientation was worked out, so \
                       nothing was stored. Choose it again.";
const REPLACED: &str =
    "The layouts changed while the stone orientation was worked out. Choose it again.";
const ALL_BEST: &str = "Every stone already shows its best color in the planner's pose.";

/// A shown planner over the colored library with `poses`, its color landed.
fn shown_planner(poses: &PoseChoices) -> Planner {
    let planner = colored_planner(poses);
    ComponentHandle::show(&planner.host.window).expect("the planner shows");
    planner.land_stored();
    planner
}

/// Takes the running orientation job of the shown list.
fn begin(planner: &Planner) -> PoseTicket {
    let generation = planner.generation();
    planner
        .host
        .session
        .borrow_mut()
        .view
        .pose_jobs
        .begin(generation, planner.plan)
        .expect("free")
}

fn busy(planner: &Planner) -> bool {
    planner.host.session.borrow().view.pose_jobs.is_busy()
}

fn cancel(planner: &Planner) {
    planner.host.session.borrow_mut().view.pose_jobs.cancel();
}

fn poses_held(planner: &Planner) -> PoseChoices {
    planner.host.session.borrow().run.shown.color.poses().clone()
}

fn reading(planner: &Planner) -> bool {
    planner.host.session.borrow().run.shown.color.is_reading()
}

/// The planner's newest message is `text` of `kind`; it is taken away again. An empty `text`
/// means that there is none.
fn told(planner: &Planner, text: &str, kind: &str) {
    let messages = planner.host.window.global::<MessageModel>();
    assert_eq!(messages.get_text().as_str(), text);
    if !text.is_empty() {
        assert_eq!(messages.get_kind().as_str(), kind, "{text}");
        messages.invoke_dismiss_newest();
    }
    assert_eq!(planner.main.get_toast_message().as_str(), "", "{text}");
}

#[test]
fn a_refused_orientation_is_told_in_the_planner() {
    on_ui_thread(|| {
        let planner = shown_planner(&PoseChoices::new());
        let host = &planner.host;
        let zoning = host.window.global::<Zoning>();

        zoning.invoke_pose_option_changed(7);
        told(&planner, "", "");

        host.session.borrow_mut().run.shown.statuses =
            BTreeMap::from([(1, DesignStatus::Deleted)]);
        zoning.invoke_pose_option_changed(1);
        told(
            &planner,
            "A planned design has no local match for the color orientation.",
            "error",
        );
        host.session.borrow_mut().run.shown.statuses = BTreeMap::new();

        let running = begin(&planner);
        zoning.invoke_pose_option_changed(1);
        told(
            &planner,
            "The stone orientation is still being worked out.",
            "info",
        );
        assert!(running.asked.still_wanted());
        cancel(&planner);

        *host.source.lock().expect("source") = LibrarySource::Remote(WorkerSettings::default());
        zoning.invoke_adopt_colour(0, 0);
        told(&planner, editor_link::LOCAL_LIBRARY_FIRST, "info");
        *host.source.lock().expect("source") = LibrarySource::Local;

        zoning.invoke_adopt_colour(0, 9);
        told(
            &planner,
            "This design has no stone to take the color of.",
            "info",
        );
        zoning.invoke_adopt_colour(-1, 0);
        told(&planner, "", "");

        host.session.borrow_mut().run.shown.color = PlanColor::default();
        zoning.invoke_pose_option_changed(1);
        told(&planner, "", "");
        assert!(!busy(&planner));
        close_planner_window();
    });
}

/// One landing on a fresh planner: `row` gets the planner, the ticket of a job just taken and
/// the generation it was taken at.
fn landing(row: impl FnOnce(&Planner, PoseTicket, u64) + Send + 'static) {
    on_ui_thread(move || {
        let planner = shown_planner(&PoseChoices::new());
        let ticket = begin(&planner);
        let generation = planner.generation();
        row(&planner, ticket, generation);
        assert_eq!(planner.main.get_toast_message().as_str(), "");
        close_planner_window();
    });
}

const fn stored(poses: PoseChoices, option: PoseOption) -> Orientation {
    (PoseCommit::Stored, poses, option)
}

#[test]
fn the_end_of_an_orientation_job_updates_the_planner() {
    landing(|planner, ticket, generation| {
        land_poses(&planner.host, &ticket, Ok(stored(turned(), PoseOption::BestColour)));
        assert_eq!(poses_held(planner), turned());
        assert_eq!(planner.offered().1, 1);
        assert_eq!(planner.generation(), generation + 1, "one refresh of the rows");
        assert!(!reading(planner));
        told(planner, "", "");
        assert!(!busy(planner));
    });
    landing(|planner, ticket, generation| {
        land_poses(&planner.host, &ticket, Ok(stored(PoseChoices::new(), PoseOption::Keep)));
        assert_eq!(planner.generation(), generation);
        told(planner, "", "");
        assert!(!busy(planner));
    });
    landing(|planner, ticket, _| {
        let old = planner.ask();
        planner.host.session.borrow_mut().run.shown.color.begin_read();
        land_poses(&planner.host, &ticket, Ok(stored(turned(), PoseOption::BestColour)));
        assert_eq!(poses_held(planner), turned());
        assert!(!old.still_wanted(), "the older read is dropped");
        assert!(reading(planner));
        assert!(!busy(planner));
    });
    landing(|planner, ticket, _| {
        cancel(planner);
        land_poses(&planner.host, &ticket, Ok(stored(turned(), PoseOption::BestColour)));
        assert_eq!(poses_held(planner), PoseChoices::new());
        assert!(reading(planner));
        assert!(!busy(planner));
    });
    landing(|planner, ticket, _| {
        cancel(planner);
        planner.host.session.borrow_mut().run.detach_from_plan();
        land_poses(&planner.host, &ticket, Ok(stored(turned(), PoseOption::BestColour)));
        assert!(!reading(planner));
        assert!(!busy(planner));
    });
    landing(|planner, ticket, _| {
        let outcome = Ok((PoseCommit::DataChanged, turned(), PoseOption::BestColour));
        land_poses(&planner.host, &ticket, outcome);
        assert_eq!(poses_held(planner), PoseChoices::new());
        assert!(reading(planner));
        told(planner, CHANGED, "info");
        assert!(!busy(planner));
    });
    landing(|planner, ticket, _| {
        cancel(planner);
        let outcome = Ok((PoseCommit::Superseded, turned(), PoseOption::BestColour));
        land_poses(&planner.host, &ticket, outcome);
        told(planner, REPLACED, "info");
        assert_eq!(planner.offered().1, 0);
        assert!(!busy(planner));
    });
    landing(|planner, ticket, _| {
        cancel(planner);
        let newer = begin(planner);
        let outcome = Ok((PoseCommit::Superseded, turned(), PoseOption::BestColour));
        land_poses(&planner.host, &ticket, outcome);
        told(planner, "", "");
        assert!(busy(planner));
        assert!(newer.asked.still_wanted());
    });
    landing(|planner, ticket, _| {
        let sentence = "Could not store the stone orientation: x";
        land_poses(&planner.host, &ticket, Err(sentence.to_owned()));
        told(planner, sentence, "error");
        assert!(!busy(planner));
    });
    landing(|planner, ticket, _| {
        cancel(planner);
        land_poses(&planner.host, &ticket, Err("x".to_owned()));
        told(planner, "", "");
        assert!(!busy(planner));
    });
}

#[test]
fn the_switch_shows_the_stored_choice() {
    on_ui_thread(|| {
        let planner = shown_planner(&PoseChoices::new());
        let host = &planner.host;
        host.session
            .borrow_mut()
            .run
            .shown
            .color
            .store(PoseChoices::new(), PoseOption::BestColour);
        push(host);
        assert_eq!(planner.offered().1, 1);
        let read = PlanColorRead {
            option: PoseOption::BestColour,
            ..zones_read(PoseChoices::new(), planner.plan)
        };
        land_color(host, &planner.ask(), Ok(read));
        assert_eq!(planner.offered().1, 1);

        let ticket = begin(&planner);
        land_poses(host, &ticket, Ok(stored(PoseChoices::new(), PoseOption::BestColour)));
        assert_eq!(planner.offered().1, 1);
        told(&planner, ALL_BEST, "info");

        let ticket = begin(&planner);
        land_poses(host, &ticket, Ok(stored(turned(), PoseOption::BestColour)));
        assert_eq!(planner.offered().1, 1);
        told(&planner, "", "");

        let ticket = begin(&planner);
        land_poses(host, &ticket, Ok(stored(PoseChoices::new(), PoseOption::Keep)));
        assert_eq!(planner.offered().1, 0);
        told(&planner, "", "");
        close_planner_window();
    });
}

/// Puts the color every fixture uses on plan `plan` of `db`.
fn give_color(db: &Database, plan: i64) {
    save_colour(
        db,
        plan,
        &RoughColour {
            zoned: watermelon(),
            fit_json: "{}".to_owned(),
            version: ZONING_FORMAT_VERSION,
            created: 0,
        },
        &[],
    );
}

#[test]
fn an_orientation_is_worked_out_and_stored_on_the_worker() {
    let vault = library();
    let text = write(&plain_block(), &[sample_layout()]);
    let plan = store_plan_text(&vault, "Plan", &text);
    give_color(&vault.lock().expect("vault"), plan);
    let desk = Vault::for_test(vault.handle(), None);
    let layouts = [sample_layout()];
    let question = Question::default();
    let asked = question.ask();
    let work = |vault: Option<&Vault>, plan: i64| {
        store_orientation(vault, plan, &layouts, PoseOption::Keep, &asked)
    };

    assert_eq!(
        work(None, plan),
        Err("Could not work out the stone orientation: the library is not open yet.".to_owned())
    );
    let error = work(Some(&desk), 9).expect_err("no color");
    assert!(
        error.starts_with("Could not work out the stone orientation: "),
        "{error}"
    );
    assert!(
        error.contains("The plan has no rough color any more"),
        "{error}"
    );
    assert_eq!(
        work(Some(&desk), plan),
        Ok((PoseCommit::Stored, PoseChoices::new(), PoseOption::Keep))
    );
    question.withdraw();
    assert_eq!(
        work(Some(&desk), plan),
        Ok((PoseCommit::Superseded, PoseChoices::new(), PoseOption::Keep))
    );

    // A library whose stored pose cannot be cleared.
    let directory = tempfile::tempdir().expect("a directory");
    let path = directory.path().join("vault.sqlite");
    let db = Database::new(Some(path.to_str().expect("UTF-8 path"))).expect("opens");
    let kept = db.save_rough_plan("Plan", 1, &text, "s", 1).expect("plan");
    give_color(&db, kept);
    save_wizard_poses(&db, kept, 0, &[1, 0, 0]);
    rusqlite::Connection::open(&path)
        .expect("a second connection")
        .execute_batch(
            "CREATE TRIGGER a BEFORE UPDATE ON stone_pose_choice
             BEGIN SELECT RAISE(ABORT, 'refused'); END;
             CREATE TRIGGER b BEFORE DELETE ON stone_pose_choice
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .expect("the triggers");
    let held = Arc::new(Mutex::new(db));
    let file_desk = Vault::for_test(Arc::clone(&held), None);
    let fresh = question.ask();
    let error = store_orientation(
        Some(&file_desk),
        kept,
        &layouts,
        PoseOption::Keep,
        &fresh,
    )
    .expect_err("refused");
    assert!(
        error.starts_with("Could not store the stone orientation: "),
        "{error}"
    );
    let stored_poses = load_pose_choices(&held.lock().expect("vault"), kept).expect("readable");
    assert_eq!(stored_poses, turned());
}

#[test]
fn a_colored_plan_comes_to_rest_in_the_planner() {
    on_ui_thread(|| {
        let planner = colored_planner(&turned());
        let host = &planner.host;
        save_wizard_poses(&host.db.lock().expect("vault"), planner.plan, 0, &[1, 0, 0]);
        let model = host.window.global::<RoughPlanModel>();
        model.set_confirm_replace_open(true);
        let generation = planner.generation();
        for round in 1..=5 {
            refresh(host);
            planner.land_stored();
            axis::sync(host);
            pump(250);
            assert_eq!(planner.generation(), generation, "round {round}");
            assert_eq!(planner.offered(), (true, 1), "round {round}");
        }
        assert!(model.get_confirm_replace_open());
        close_planner_window();
    });
}

#[test]
fn the_switch_acts_on_the_shown_plan_through_every_state() {
    on_ui_thread(|| {
        let planner = shown_planner(&turned());
        let host = &planner.host;
        let messages = host.window.global::<MessageModel>();

        let ticket = begin(&planner);
        land_poses(host, &ticket, Ok(stored(PoseChoices::new(), PoseOption::Keep)));
        messages.invoke_dismiss_newest();
        assert_eq!(planner.offered().1, 0);

        let ticket = begin(&planner);
        land_poses(host, &ticket, Ok(stored(PoseChoices::new(), PoseOption::BestColour)));
        messages.invoke_dismiss_newest();
        assert_eq!(planner.offered().1, 1);

        {
            let mut session = host.session.borrow_mut();
            session.history.edit_overrides(|rules| {
                let locked = StoneChoice {
                    locked: true,
                    ..Default::default()
                };
                rules.set_stone_choice(0, 0, locked);
            });
            session.after_history();
        }
        let ticket = begin(&planner);
        let outcome = Ok(stored(
            PoseChoices::from([((0, 1), 1)]),
            PoseOption::BestColour,
        ));
        land_poses(host, &ticket, outcome);
        assert_eq!(planner.offered().1, 1);
        assert_eq!(
            plan_of(&host.session.borrow()).map(|(plan, _)| plan),
            Some(planner.plan)
        );
        assert!(!messages.get_text().starts_with("The layouts changed"));
        messages.invoke_dismiss_newest();

        let vault = library();
        save_here(&planner, &vault);
        let session = host.session.borrow();
        assert_eq!(plan_of(&session).map(|(plan, _)| plan), Some(1));
        let picked = editor_link::pick_stone(&session, 0, 0).expect("a stone");
        assert!(stage_job(&session, &picked).is_some());
        drop(session);
        close_planner_window();
    });
}
