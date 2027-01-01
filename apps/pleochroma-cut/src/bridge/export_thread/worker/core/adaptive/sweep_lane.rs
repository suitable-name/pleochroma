//! The coordinator's connection of one adaptive sweep: [`SweepLane`].

use super::remote_lane::RemoteEngine;
use crate::bridge::export_thread::remote::LivePassFailure;
use glam::Vec3;
use pleochroma::{optics::raytracer::FrameSolveReport, renderer::adaptive::LiveTiles};
use pleochroma_net::SceneState;
use std::sync::atomic::AtomicBool;

/// Opens a new connection, or says why there is none.
pub(super) type Connect = Box<dyn FnMut() -> Result<Box<dyn RemoteEngine>, String> + Send>;

/// One coordinator over the frames of a sweep: its connection while it is alive, and how to
/// open another.
pub(in crate::bridge::export_thread::worker) struct SweepLane {
    connect: Connect,
    live: Option<Box<dyn RemoteEngine>>,
    /// The connection is from an earlier frame and this frame has not used it yet, so it may
    /// have died in between.
    kept: bool,
}

impl SweepLane {
    /// Makes the lane in `slot` ready for the next frame; the first frame creates it. The error
    /// says why there is no connection.
    pub(super) fn prepare(
        slot: &mut Option<Self>,
        connect: impl FnOnce() -> Connect,
    ) -> Result<(), String> {
        let lane = slot.get_or_insert_with(|| Self {
            connect: connect(),
            live: None,
            kept: false,
        });
        lane.kept = lane.live.is_some();
        if !lane.kept {
            lane.live = Some((lane.connect)()?);
        }
        Ok(())
    }
}

impl RemoteEngine for SweepLane {
    fn trace(
        &mut self,
        scene: &SceneState,
        samples: (u32, u32),
        live: &LiveTiles,
        cancel: &AtomicBool,
    ) -> Result<Vec<(Vec3, Vec3)>, LivePassFailure> {
        let kept = std::mem::take(&mut self.kept);
        let Some(engine) = self.live.as_mut() else {
            return Err(LivePassFailure::Broken(
                "the connection is closed".to_owned(),
            ));
        };
        let mut result = engine.trace(scene, samples, live, cancel);
        // A pass that failed has delivered nothing, so it is safe to ask again.
        if kept && matches!(result, Err(LivePassFailure::Broken(_))) {
            self.live = None;
            if let Ok(mut engine) = (self.connect)() {
                result = engine.trace(scene, samples, live, cancel);
                self.live = Some(engine);
            }
        }
        // The stream is broken, or an answer may still be on its way.
        if matches!(
            result,
            Err(LivePassFailure::Broken(_) | LivePassFailure::Cancelled)
        ) {
            self.live = None;
        }
        result
    }

    fn take_lost(&mut self) -> FrameSolveReport {
        self.live
            .as_deref_mut()
            .map_or_else(FrameSolveReport::default, RemoteEngine::take_lost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{
        export_thread::{remote::scene_state_from_snapshot, scene_snapshot::SceneSnapshot},
        render_thread::RenderContext,
    };
    use std::{
        collections::VecDeque,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    };

    type Answer = Result<Vec<(Vec3, Vec3)>, LivePassFailure>;

    /// The answers still to give, how many connections were opened, and from which one on they
    /// are refused.
    #[derive(Default)]
    struct Script {
        answers: Mutex<VecDeque<Answer>>,
        connects: AtomicUsize,
        refuse_from: Option<usize>,
    }

    struct Scripted(Arc<Script>);

    impl RemoteEngine for Scripted {
        fn trace(
            &mut self,
            _scene: &SceneState,
            _samples: (u32, u32),
            _live: &LiveTiles,
            _cancel: &AtomicBool,
        ) -> Answer {
            let next = self.0.answers.lock().unwrap().pop_front();
            next.expect("an answer is scripted")
        }

        fn take_lost(&mut self) -> FrameSolveReport {
            let mut lost = FrameSolveReport::default();
            lost.add_counts(1, 1);
            lost
        }
    }

    fn script(answers: Vec<Answer>, refuse_from: Option<usize>) -> Arc<Script> {
        Arc::new(Script {
            answers: Mutex::new(answers.into()),
            connects: AtomicUsize::new(0),
            refuse_from,
        })
    }

    fn connect_to(script: &Arc<Script>) -> Connect {
        let script = Arc::clone(script);
        Box::new(move || {
            let number = script.connects.fetch_add(1, Ordering::SeqCst) + 1;
            if script.refuse_from.is_some_and(|from| number >= from) {
                return Err("no route".to_owned());
            }
            Ok(Box::new(Scripted(Arc::clone(&script))) as Box<dyn RemoteEngine>)
        })
    }

    fn prepare(slot: &mut Option<SweepLane>, script: &Arc<Script>) -> Result<(), String> {
        SweepLane::prepare(slot, || connect_to(script))
    }

    fn ask_through(lane: &mut dyn RemoteEngine) -> Answer {
        let snapshot = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("Diamond resolves");
        let scene = scene_state_from_snapshot(&snapshot, 16, 16, snapshot.yaw, snapshot.pitch);
        lane.trace(
            &scene,
            (0, 2),
            &LiveTiles::all(16, 16, 8),
            &AtomicBool::new(false),
        )
    }

    fn ask(lane: &mut Option<SweepLane>) -> Answer {
        ask_through(lane.as_mut().expect("prepared"))
    }

    fn gone() -> Answer {
        Err(LivePassFailure::Broken("gone".to_owned()))
    }

    fn good() -> Vec<(Vec3, Vec3)> {
        vec![(Vec3::ONE, Vec3::ZERO)]
    }

    fn closed() -> Answer {
        Err(LivePassFailure::Broken(
            "the connection is closed".to_owned(),
        ))
    }

    #[test]
    fn a_connection_that_died_between_two_frames_is_opened_again_for_the_first_request() {
        for (answers, refuse_from, expected, connects) in [
            (
                vec![Ok(good()), gone(), Ok(good()), Ok(good())],
                None,
                [Ok(good()), Ok(good()), Ok(good())],
                2,
            ),
            (
                vec![Ok(good()), gone(), gone()],
                None,
                [Ok(good()), gone(), closed()],
                2,
            ),
            (
                vec![Ok(good()), Ok(good()), gone()],
                None,
                [Ok(good()), Ok(good()), gone()],
                1,
            ),
            (
                vec![Ok(good()), gone()],
                Some(2),
                [Ok(good()), gone(), closed()],
                2,
            ),
        ] {
            let script = script(answers, refuse_from);
            let mut slot = None;
            prepare(&mut slot, &script).unwrap();
            let first = ask(&mut slot);
            prepare(&mut slot, &script).unwrap();
            let second = ask(&mut slot);
            let third = ask(&mut slot);
            assert_eq!([first, second, third], expected);
            assert_eq!(script.connects.load(Ordering::SeqCst), connects);
        }
    }

    #[test]
    fn a_connection_is_kept_dropped_or_opened_again_by_how_a_pass_ended() {
        let refused = Err(LivePassFailure::Refused {
            code: 5,
            message: "no".to_owned(),
        });
        let no_route = Err("no route".to_owned());
        for (answer, refuse_from, connects, second) in [
            (Ok(good()), None, 1, Ok(())),
            (refused, None, 1, Ok(())),
            (gone(), None, 2, Ok(())),
            (Err(LivePassFailure::Cancelled), None, 2, Ok(())),
            (gone(), Some(2), 2, no_route.clone()),
        ] {
            let script = script(vec![answer.clone()], refuse_from);
            let mut slot = None;
            prepare(&mut slot, &script).unwrap();
            assert_eq!(ask(&mut slot), answer);
            assert_eq!(prepare(&mut slot, &script), second, "{answer:?}");
            assert_eq!(
                script.connects.load(Ordering::SeqCst),
                connects,
                "{answer:?}"
            );
        }

        let script = script(Vec::new(), Some(1));
        assert_eq!(prepare(&mut None, &script), no_route);
        assert_eq!(script.connects.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_losses_are_those_of_the_connection_in_use() {
        let script = script(vec![gone()], None);
        let mut slot = None;
        prepare(&mut slot, &script).unwrap();
        let mut borrowed: Box<dyn RemoteEngine + '_> = Box::new(slot.as_mut().expect("prepared"));
        assert!(!borrowed.take_lost().is_clean());
        assert_eq!(ask_through(&mut *borrowed), gone());
        assert!(borrowed.take_lost().is_clean());
    }
}
