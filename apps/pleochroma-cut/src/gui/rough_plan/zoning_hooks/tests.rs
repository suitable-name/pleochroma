//! The rough color of the shown list: what a read puts into the window, and when the layouts are
//! drawn and formatted again.

use super::*;
use crate::{
    MainWindow, MessageModel,
    gui::{
        background::Lost,
        rough_colour::{
            store::PoseChoices,
            test_store::{LibraryFile, save_colour, save_wizard_poses, watermelon},
        },
        rough_plan::{
            host::{close_planner_window, host_for_test},
            run::{ResultsSource, RowsBasis},
            saved::{
                fixtures::{plain_block, sample_layout},
                tests_db::{TestVault, library},
            },
        },
    },
    harness_support::refuse_next_thread,
};
use pleochroma_cut_core::rough_plan::{
    RoughBase,
    zoned_plan::{RoughColour, ZONING_FORMAT_VERSION},
};
use pleochroma_cut_ui_units::on_ui_thread;

mod orientation;

/// The option that stored `poses` stand for in these fixtures.
fn option_of(poses: &PoseChoices) -> PoseOption {
    if poses.is_empty() {
        PoseOption::Keep
    } else {
        PoseOption::BestColour
    }
}

/// The planner over a library with one colored plan, showing that plan's list.
struct Planner {
    /// Kept alive: the host holds the main window weakly.
    main: MainWindow,
    host: Rc<Host>,
    plan: i64,
    _library: LibraryFile,
}

impl Planner {
    fn offered(&self) -> (bool, i32) {
        let zoning = self.host.window.global::<Zoning>();
        (zoning.get_colour_available(), zoning.get_pose_option())
    }

    fn generation(&self) -> u64 {
        self.host.session.borrow().run.generation
    }

    fn ask(&self) -> Asked {
        self.host.session.borrow().view.color_question.ask()
    }

    /// Lands what the library holds now, as the newest read.
    fn land_stored(&self) {
        let read = read_plan_color(&self.host.db.lock().expect("vault"), self.plan)
            .map_err(|error| format!("{error:#}"));
        land_color(&self.host, &self.ask(), read);
    }
}

/// A planner whose list is the saved plan of a colored library, with the wizard's `poses` as an
/// opening brings them and no color read yet.
fn colored_planner(poses: &PoseChoices) -> Planner {
    let library = LibraryFile::new();
    save_colour(
        &library.open(),
        library.plan,
        &RoughColour {
            zoned: watermelon(),
            fit_json: "{}".to_owned(),
            version: ZONING_FORMAT_VERSION,
            created: 0,
        },
        &[],
    );
    let (main, host) = host_for_test(&Arc::new(library.window()));
    {
        let mut session = host.session.borrow_mut();
        session.history.model = plain_block();
        let basis = RowsBasis::of(&session.history, poses);
        session.run.shown = ShownPlan {
            layouts: vec![sample_layout()],
            base: vec![sample_layout()],
            plan_model: Some(plain_block()),
            basis,
            source: ResultsSource::Loaded {
                plan_id: library.plan,
                name: "Plan".to_owned(),
                created_at: 1,
            },
            color: PlanColor::opened_with(poses.clone(), option_of(poses)),
            ..ShownPlan::default()
        };
    }
    push(&host);
    Planner {
        main,
        host,
        plan: library.plan,
        _library: library,
    }
}

fn zones_read(poses: PoseChoices, plan_id: i64) -> PlanColorRead {
    PlanColorRead {
        option: option_of(&poses),
        poses,
        color: StoredColor::Ready(Arc::new(PreviewInputs {
            plan_id,
            rough_zoned: watermelon(),
        })),
    }
}

fn turned() -> PoseChoices {
    PoseChoices::from([((0, 0), 1)])
}

#[test]
fn a_color_read_lands_only_while_it_is_wanted() {
    on_ui_thread(|| {
        let planner = colored_planner(&turned());
        let host = &planner.host;
        let ready = zones_read(turned(), planner.plan);
        let generation = planner.generation();
        let old = planner.ask();
        let new = planner.ask();

        land_color(host, &old, Ok(ready.clone()));
        assert_eq!(planner.offered(), (false, 1), "an older read");
        land_color(host, &new, Ok(ready.clone()));
        assert_eq!(planner.offered(), (true, 1), "the newest read");
        assert_eq!(planner.generation(), generation);
        land_color(host, &new, Ok(ready));
        assert_eq!(planner.offered(), (true, 1), "the same answer again");
        assert_eq!(planner.generation(), generation);
        land_color(host, &planner.ask(), Err("E.".to_owned()));
        assert_eq!(planner.offered(), (false, 1), "a failed read");
        assert_eq!(planner.generation(), generation);
        {
            let session = host.session.borrow();
            let color = &session.run.shown.color;
            assert_eq!(color.color(), &StoredColor::Unusable("E.".to_owned()));
            assert_eq!(color.poses(), &turned());
        }
        land_color(
            host,
            &planner.ask(),
            Ok(PlanColorRead {
                poses: turned(),
                option: PoseOption::BestColour,
                color: StoredColor::Absent,
            }),
        );
        assert_eq!(planner.offered(), (false, 1), "no color");
        assert_eq!(planner.generation(), generation);
        close_planner_window();
    });
}

#[test]
fn a_list_without_a_plan_has_no_color() {
    on_ui_thread(|| {
        let planner = colored_planner(&turned());
        let host = &planner.host;
        // The poses the list was opened with are the library's.
        save_wizard_poses(&host.db.lock().expect("vault"), planner.plan, 0, &[1]);
        planner.land_stored();

        refresh(host);
        {
            let session = host.session.borrow();
            let color = &session.run.shown.color;
            assert!(color.is_reading());
            assert!(color.inputs().is_some());
            assert_eq!(color.poses(), &turned());
        }
        assert!(planner.offered().0, "what is held stays offered");

        let asked = planner.ask();
        host.session.borrow_mut().run.shown.source = ResultsSource::Planned;
        refresh(host);
        assert!(!asked.still_wanted());
        {
            let session = host.session.borrow();
            let color = &session.run.shown.color;
            assert!(!color.is_reading());
            assert_eq!(color.color(), &StoredColor::Absent);
        }
        assert_eq!(planner.offered(), (false, 0));

        host.window.global::<Zoning>().invoke_pose_option_changed(1);
        assert!(!host.session.borrow().view.pose_jobs.is_busy());
        close_planner_window();
    });
}

#[test]
fn a_refused_color_read_is_told_as_unusable() {
    on_ui_thread(|| {
        let planner = colored_planner(&turned());
        let host = &planner.host;
        let fault = refuse_next_thread("rough-color-inputs");
        refresh(host);
        assert!(fault.reached());

        // What the refused start answers on the window thread.
        let what = "The plan's rough color could not be read";
        let answer = settled::<PlanColorRead>(Err(Lost::NotStarted("no".to_owned())), what);
        let asked = host.session.borrow().view.color_question.clone().ask();
        land_color(host, &asked, answer);
        let session = host.session.borrow();
        let color = &session.run.shown.color;
        assert!(!color.is_reading());
        assert!(
            matches!(color.color(), StoredColor::Unusable(why) if why.starts_with(what)),
            "{:?}",
            color.color()
        );
        drop(session);
        close_planner_window();
    });
}

/// Binds the planner's list to plan 1, "Aqua", as planned here and saved since.
fn save_here(planner: &Planner, vault: &TestVault) {
    let mut session = planner.host.session.borrow_mut();
    session.run.shown.source = ResultsSource::Planned;
    session.saved.bind_for_test(vault, 1, "Aqua", plain_block());
    let revision = session.run.revision;
    assert!(session.run.checkpoint(revision));
}

#[test]
fn use_color_is_answered_for_a_plan_saved_here() {
    on_ui_thread(|| {
        let planner = colored_planner(&PoseChoices::new());
        let host = &planner.host;
        slint::ComponentHandle::show(&host.window).expect("the planner shows");
        planner.land_stored();
        let vault = library();
        save_here(&planner, &vault);
        {
            let session = host.session.borrow();
            let picked = editor_link::pick_stone(&session, 0, 0).expect("a stone");
            assert_eq!(picked.plan_name.as_deref(), Some("Aqua"));
            assert!(stage_job(&session, &picked).is_some());
        }

        let messages = host.window.global::<MessageModel>();
        let zoning = host.window.global::<Zoning>();
        zoning.invoke_adopt_colour(0, 9);
        assert_eq!(
            messages.get_text().as_str(),
            "This design has no stone to take the color of."
        );
        messages.invoke_dismiss_newest();
        zoning.invoke_adopt_colour(-1, 0);
        assert_eq!(messages.get_text().as_str(), "");
        assert_eq!(planner.main.get_toast_message().as_str(), "");
        close_planner_window();
    });
}

#[test]
fn a_switch_without_a_saved_plan_says_so() {
    on_ui_thread(|| {
        let planner = colored_planner(&PoseChoices::new());
        let host = &planner.host;
        slint::ComponentHandle::show(&host.window).expect("the planner shows");
        planner.land_stored();
        host.session.borrow_mut().run.detach_from_plan();
        let messages = host.window.global::<MessageModel>();
        let zoning = host.window.global::<Zoning>();

        zoning.invoke_pose_option_changed(1);
        assert_eq!(
            messages.get_text().as_str(),
            "These layouts belong to no saved plan. Save them, then choose the stone \
             orientation."
        );
        assert_eq!(messages.get_kind().as_str(), "info");
        assert!(!host.session.borrow().view.pose_jobs.is_busy());
        assert_eq!(planner.main.get_toast_message().as_str(), "");

        messages.invoke_dismiss_newest();
        zoning.invoke_pose_option_changed(7);
        assert_eq!(messages.get_text().as_str(), "");
        close_planner_window();
    });
}

#[test]
fn the_problem_of_a_color_is_pushed_and_cleared() {
    on_ui_thread(|| {
        let planner = colored_planner(&turned());
        let host = &planner.host;
        let zoning = host.window.global::<Zoning>();
        let refused =
            "The plan's rough color could not be read: the worker thread could not be created \
             (limit).";
        let read = |color| {
            Ok(PlanColorRead {
                poses: turned(),
                option: PoseOption::BestColour,
                color,
            })
        };
        let rows = [
            (Err(refused.to_owned()), refused, false),
            (read(StoredColor::Unusable("U.".to_owned())), "U.", false),
            (Ok(zones_read(turned(), planner.plan)), "", true),
            (read(StoredColor::Absent), "", false),
            (Err("x".to_owned()), "x", false),
        ];
        for (row, (answer, problem, available)) in rows.into_iter().enumerate() {
            land_color(host, &planner.ask(), answer);
            assert_eq!(zoning.get_colour_problem().as_str(), problem, "row {row}");
            assert_eq!(zoning.get_colour_available(), available, "row {row}");
            assert_eq!(
                host.session.borrow().run.shown.color.poses(),
                &turned(),
                "row {row}"
            );
        }
        host.session.borrow_mut().run.shown.source = ResultsSource::Planned;
        refresh(host);
        assert_eq!(zoning.get_colour_problem().as_str(), "");
        close_planner_window();
    });
}

#[test]
fn each_state_of_the_color_gives_its_job() {
    let mut session = Session::default();
    session.run.shown.layouts = vec![sample_layout()];
    session.run.shown.material_name = "Quartz".to_owned();
    session.run.shown.source = ResultsSource::Loaded {
        plan_id: 1,
        name: "Plan".to_owned(),
        created_at: 1,
    };
    let picked = editor_link::pick_stone(&session, 0, 0).expect("a stone");
    let ready = || zones_read(PoseChoices::new(), 1).color;
    let unusable = || StoredColor::Unusable("U.".to_owned());
    let rows = [
        (ready(), false, Some("known")),
        (ready(), true, Some("read 1")),
        (StoredColor::Absent, true, Some("read 1")),
        (StoredColor::Absent, false, None),
        (unusable(), false, Some("unusable U.")),
        (unusable(), true, Some("read 1")),
    ];
    let hold = |session: &mut Session, color, reading| {
        session.run.shown.color = PlanColor::default();
        session.run.shown.color.take(PlanColorRead {
            poses: PoseChoices::new(),
            option: PoseOption::Keep,
            color,
        });
        if reading {
            session.run.shown.color.begin_read();
        }
    };
    for (row, (color, reading, expected)) in rows.into_iter().enumerate() {
        hold(&mut session, color, reading);
        let job = stage_job(&session, &picked);
        let got = job.as_ref().map(|job| match &job.color {
            StageColor::Known(_) => "known".to_owned(),
            StageColor::Read { plan_id } => format!("read {plan_id}"),
            StageColor::Unusable(text) => format!("unusable {text}"),
        });
        assert_eq!(got.as_deref(), expected, "row {row}");
        if let Some(job) = job {
            assert_eq!(job.rough_name, "Plan", "row {row}");
            assert_eq!(job.material, "Quartz", "row {row}");
        }
    }

    // Layouts that are no saved plan have no job.
    session.run.shown.source = ResultsSource::Planned;
    let picked = editor_link::pick_stone(&session, 0, 0).expect("a stone");
    hold(&mut session, ready(), false);
    assert!(stage_job(&session, &picked).is_none());
}

#[test]
fn use_color_without_a_color_is_answered() {
    on_ui_thread(|| {
        let planner = colored_planner(&PoseChoices::new());
        let host = &planner.host;
        slint::ComponentHandle::show(&host.window).expect("the planner shows");
        host.window.global::<Zoning>().invoke_adopt_colour(0, 0);
        let messages = host.window.global::<MessageModel>();
        assert_eq!(
            messages.get_text().as_str(),
            "These layouts have no rough color."
        );
        assert_eq!(messages.get_kind().as_str(), "info");
        assert_eq!(planner.main.get_toast_message().as_str(), "");
        assert_eq!(host.session.borrow().view.handoff_seq, 0);
        close_planner_window();
    });
}

#[test]
fn the_arrival_of_the_color_keeps_a_running_hand_off() {
    on_ui_thread(|| {
        let planner = colored_planner(&turned());
        let host = &planner.host;
        let numbers = || {
            let session = host.session.borrow();
            (session.run.generation, session.view.handoff_seq)
        };
        let before = numbers();
        let ready = zones_read(turned(), planner.plan);
        land_color(host, &planner.ask(), Ok(ready));
        assert_eq!(numbers(), before);
        close_planner_window();
    });
}

#[test]
fn the_axis_takes_the_zones_of_its_own_rough_only() {
    let mut session = Session::default();
    session.run.shown.plan_model = Some(plain_block());
    session.history.model = plain_block();
    session.run.shown.color = PlanColor::opened_with(PoseChoices::new(), PoseOption::Keep);
    session
        .run
        .shown
        .color
        .take(zones_read(PoseChoices::new(), 1));
    assert_eq!(colour_zones(&session), Some(watermelon()));
    assert!(colour_job(&session.run.shown).is_some());

    session.history.model.base = RoughBase::Block {
        x_mm: 21.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };
    assert_eq!(colour_zones(&session), None, "another rough");
    assert!(colour_job(&session.run.shown).is_some());

    session.run.shown.color.take(PlanColorRead {
        poses: PoseChoices::new(),
        option: PoseOption::Keep,
        color: StoredColor::Absent,
    });
    assert_eq!(colour_zones(&session), None);
    assert!(colour_job(&session.run.shown).is_none());
}

