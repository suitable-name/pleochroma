//! The Pick in View recipe: the rings are placed when a frame of the stone has landed, so the
//! recipe goes on in a repeating timer after its press.

use super::{picked_row, progress, run_is_live, select_row};
use crate::{MainWindow, ManipulateModel};
use slint::{ComponentHandle, Model as _, Timer, TimerMode};
use std::time::Duration;

/// How often the pick recipe looks at pick mode and the corner rings.
const PICK_POLL: Duration = Duration::from_millis(100);

/// How many looks the pick recipe lets pass before it starts pick mode, so the selection of
/// the tier's row has settled and cannot end the mode again.
pub(super) const PICK_SETTLE_POLLS: u32 = 3;

/// How many looks the pick recipe takes at most (about the recipe's own wait of
/// [`super::SETTLE_TICKS`]) before it leaves pick mode again.
const PICK_MAX_POLLS: u32 = 30;

/// What the pick recipe does on one look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PickLook {
    /// Nothing yet: the selection settles, or no ring is placed.
    Wait,
    /// Start pick mode.
    Start,
    /// Click the first pickable ring.
    Click,
    /// The recipe is over: the learner left the mode it started.
    Stop,
}

/// The pick recipe's decision for look number `polls`. A mode the recipe started and that is
/// now off was left by the learner (Escape, another tool): it is not started again.
pub(super) const fn pick_look(
    polls: u32,
    pick_mode: bool,
    started: bool,
    has_ring: bool,
) -> PickLook {
    if !pick_mode {
        if started {
            PickLook::Stop
        } else if polls < PICK_SETTLE_POLLS {
            PickLook::Wait
        } else {
            PickLook::Start
        }
    } else if has_ring {
        PickLook::Click
    } else {
        PickLook::Wait
    }
}

crate::gui::window_local::window_local! {
    /// The running pick recipe: its timer, and the pick mode it has to give back.
    static PICK_RUN: PickRun, holds: |_| false;
}

/// What the running pick recipe holds.
#[derive(Default)]
struct PickRun {
    /// The timer, kept alive until the next recipe replaces it.
    timer: Option<Timer>,
    /// The window whose pick mode this recipe switched on, until the recipe has ended it.
    armed: Option<slint::Weak<MainWindow>>,
}

/// Ends the recipe: its timer stops (without being dropped, it may be running its callback)
/// and the pick mode it started goes off again.
pub(super) fn end() {
    let armed = PICK_RUN.with_mut(|run| {
        if let Some(timer) = &run.timer {
            timer.stop();
        }
        run.armed.take()
    });
    if let Some(ui) = armed.and_then(|weak| weak.upgrade()) {
        leave_pick_mode(&ui);
    }
}

/// Forgets the pick mode the recipe started, without a call into the window: for a window
/// that is going away.
pub(super) fn forget() {
    PICK_RUN.with_mut(|run| run.armed = None);
}

/// Leaves pick mode, if it is still on.
fn leave_pick_mode(ui: &MainWindow) {
    let model = ui.global::<ManipulateModel>();
    if model.get_pick_mode() {
        model.set_pick_mode(false);
        model.invoke_pick_toggled();
    }
}

/// Picks the row called `tier`, starts pick mode for it and clicks the first corner ring, as
/// the learner does with Pick in View and a click in the viewport.
///
/// The work goes on in a timer after this returns; the step's goal is checked as the timer
/// clicks. The recipe is over once the run ends or the learner picks another row; however it
/// ends, the mode it started ends with it.
pub(super) fn start(ui: &MainWindow, serial: u64, tier: &str) -> Result<(), String> {
    let row = select_row(ui, tier)?;
    let weak = ui.as_weak();
    let mut polls = 0_u32;
    let poll_timer = Timer::default();
    poll_timer.start(TimerMode::Repeated, PICK_POLL, move || {
        polls += 1;
        let Some(ui) = weak.upgrade() else {
            end();
            return;
        };
        // Back, Escape of the guide, another step or design, a newer press: the recipe is
        // over. Another row: the recipe's click would cut a tier the learner did not choose.
        if !run_is_live(&ui, serial) || picked_row(&ui) != row || polls > PICK_MAX_POLLS {
            end();
        } else if pick_poll(&ui, polls) {
            end();
            progress::check_now(&ui);
        }
    });
    PICK_RUN.with_mut(|run| run.timer = Some(poll_timer));
    Ok(())
}

/// One look of the pick recipe. Starts pick mode once the row selection has settled, then
/// clicks the first pickable corner ring. Returns whether the recipe is finished. A mode the
/// recipe started is noted in [`PickRun::armed`], so one the learner left is not started
/// again.
fn pick_poll(ui: &MainWindow, polls: u32) -> bool {
    let model = ui.global::<ManipulateModel>();
    let rings = model.get_pick_rings();
    let ring = rings.iter().find(|ring| ring.kind == 0);
    let armed = PICK_RUN.with(|run| run.armed.is_some());
    match pick_look(polls, model.get_pick_mode(), armed, ring.is_some()) {
        PickLook::Wait => false,
        PickLook::Start => {
            model.set_pick_mode(true);
            model.invoke_pick_toggled();
            // A refused start says why in a toast and leaves the mode off.
            let on = model.get_pick_mode();
            if on {
                let weak = ui.as_weak();
                PICK_RUN.with_mut(|run| run.armed = Some(weak));
            }
            !on
        }
        PickLook::Click => {
            // A mode that is still on afterwards means the pick was refused; `end` takes it
            // back.
            if let Some(ring) = ring {
                model.invoke_pick_click(ring.x, ring.y);
            }
            true
        }
        PickLook::Stop => {
            // The learner left the mode: what he switches on afterwards is his own.
            forget();
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{begin_run, cancel, cancel_run, release},
        *,
    };
    use crate::MeetPickRing;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{ModelRc, VecModel};
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    /// A window whose pick callbacks are answered by the test.
    struct Fixture {
        ui: MainWindow,
        /// How often `pick_toggled` was called.
        toggles: Rc<Cell<u32>>,
        /// Whether `pick_toggled` switches a starting mode off again (a refusal).
        refuses: Rc<Cell<bool>>,
        /// Whether a click applies the pick, which switches the mode off.
        applies: Rc<Cell<bool>>,
        clicks: Rc<RefCell<Vec<(f32, f32)>>>,
    }

    impl Fixture {
        fn new() -> Self {
            let ui = MainWindow::new().expect("a test window");
            let toggles = Rc::new(Cell::new(0));
            let refuses = Rc::new(Cell::new(false));
            let applies = Rc::new(Cell::new(false));
            let clicks = Rc::new(RefCell::new(Vec::new()));
            let model = ui.global::<ManipulateModel>();
            let (count, refuse, weak) = (Rc::clone(&toggles), Rc::clone(&refuses), ui.as_weak());
            model.on_pick_toggled(move || {
                count.set(count.get() + 1);
                if let Some(ui) = weak.upgrade()
                    && refuse.get()
                {
                    ui.global::<ManipulateModel>().set_pick_mode(false);
                }
            });
            let (log, apply, weak) = (Rc::clone(&clicks), Rc::clone(&applies), ui.as_weak());
            model.on_pick_click(move |x, y| {
                log.borrow_mut().push((x, y));
                if let Some(ui) = weak.upgrade()
                    && apply.get()
                {
                    ui.global::<ManipulateModel>().set_pick_mode(false);
                }
            });
            Self {
                ui,
                toggles,
                refuses,
                applies,
                clicks,
            }
        }

        fn model(&self) -> ManipulateModel<'_> {
            self.ui.global::<ManipulateModel>()
        }

        /// Rings of the given kinds, all at (10, 20).
        fn rings(&self, kinds: &[i32]) {
            let rings: Vec<MeetPickRing> = kinds
                .iter()
                .map(|&kind| MeetPickRing {
                    x: 10.0,
                    y: 20.0,
                    kind,
                    ..Default::default()
                })
                .collect();
            self.model()
                .set_pick_rings(ModelRc::new(VecModel::from(rings)));
        }
    }

    /// Pick mode is on and the recipe owns it.
    fn arm(ui: &MainWindow) {
        ui.global::<ManipulateModel>().set_pick_mode(true);
        let weak = ui.as_weak();
        PICK_RUN.with_mut(|run| run.armed = Some(weak));
    }

    fn armed() -> bool {
        PICK_RUN.peek(|run| run.armed.is_some())
    }

    #[test]
    fn every_end_of_the_recipe_gives_back_the_mode_it_started() {
        on_ui_thread(|| {
            let fixture = Fixture::new();
            let ui = &fixture.ui;
            let ends: [&dyn Fn(); 3] = [&|| cancel(ui), &cancel_run, &|| {
                begin_run("g", 1, None);
            }];
            for (calls, end_run) in (1..).zip(ends) {
                arm(ui);
                end_run();
                assert!(!fixture.model().get_pick_mode(), "end {calls}");
                assert_eq!(fixture.toggles.get(), calls);
                assert!(!armed());
                end_run();
                assert!(!fixture.model().get_pick_mode());
                assert_eq!(fixture.toggles.get(), calls, "a second call does nothing");
            }
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn a_mode_the_recipe_does_not_own_is_left_alone() {
        on_ui_thread(|| {
            let fixture = Fixture::new();
            // The learner's own mode.
            fixture.model().set_pick_mode(true);
            end();
            assert!(fixture.model().get_pick_mode());
            assert_eq!(fixture.toggles.get(), 0);
            // The pick was applied.
            arm(&fixture.ui);
            fixture.model().set_pick_mode(false);
            end();
            assert_eq!(fixture.toggles.get(), 0);
            // The window is gone.
            arm(&fixture.ui);
            drop(fixture);
            end();
            assert!(!armed());
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn one_look_starts_clicks_or_stops() {
        on_ui_thread(|| {
            let fixture = Fixture::new();
            the_start_is_taken_or_refused(&fixture);
            a_ring_is_clicked_or_the_learner_has_left(&fixture);
            a_refused_pick_gives_the_mode_back(&fixture);
            crate::gui::window_local::release_all();
        });
    }

    fn the_start_is_taken_or_refused(fixture: &Fixture) {
        let ui = &fixture.ui;
        assert!(!pick_poll(ui, 1));
        assert_eq!(fixture.toggles.get(), 0);
        assert!(fixture.clicks.borrow().is_empty());

        assert!(!pick_poll(ui, PICK_SETTLE_POLLS));
        assert!(armed() && fixture.model().get_pick_mode());
        end();

        fixture.refuses.set(true);
        assert!(pick_poll(ui, PICK_SETTLE_POLLS));
        assert!(!armed() && !fixture.model().get_pick_mode());
        fixture.refuses.set(false);
    }

    fn a_ring_is_clicked_or_the_learner_has_left(fixture: &Fixture) {
        let ui = &fixture.ui;
        arm(ui);
        fixture.rings(&[]);
        assert!(!pick_poll(ui, 9));
        fixture.rings(&[1]);
        assert!(!pick_poll(ui, 9));
        assert!(fixture.clicks.borrow().is_empty());
        fixture.rings(&[1, 0]);
        assert!(pick_poll(ui, 9));
        assert_eq!(*fixture.clicks.borrow(), [(10.0, 20.0)]);
        end();

        arm(ui);
        fixture.model().set_pick_mode(false);
        assert!(pick_poll(ui, 9));
        assert!(!armed());
        fixture.model().set_pick_mode(true);
        end();
        assert!(fixture.model().get_pick_mode(), "the learner's own mode");
        fixture.model().set_pick_mode(false);
    }

    fn a_refused_pick_gives_the_mode_back(fixture: &Fixture) {
        let ui = &fixture.ui;
        fixture.rings(&[1, 0]);
        arm(ui);
        assert!(pick_poll(ui, 9));
        assert!(fixture.model().get_pick_mode());
        end();
        assert!(!fixture.model().get_pick_mode());

        fixture.applies.set(true);
        arm(ui);
        assert!(pick_poll(ui, 9));
        let toggles = fixture.toggles.get();
        end();
        assert_eq!(fixture.toggles.get(), toggles);
    }

    #[test]
    fn a_released_window_is_not_called_by_its_recipe() {
        on_ui_thread(|| {
            let fixture = Fixture::new();
            arm(&fixture.ui);
            release();
            assert_eq!(fixture.toggles.get(), 0);
            assert!(fixture.model().get_pick_mode());
            crate::gui::window_local::release_all();
            assert_eq!(fixture.toggles.get(), 0);
            assert!(fixture.model().get_pick_mode());
            assert!(!armed());
        });
    }
}
