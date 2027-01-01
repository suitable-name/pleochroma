//! The run thread of Design Paths: a worker that calls the engine and a ticker that reports.
//!
//! It follows the Optimize run (`optimize_solve`): two `std::thread` threads per run, a 250 ms
//! ticker that alone asks the event loop for a redraw, and the result back through
//! `Weak::upgrade_in_event_loop`. The hooks the engine gets are called from its lane threads, so
//! they only write into a mutex-guarded record; they never touch Slint.
//!
//! Every call into `pleochroma_cut_core::explore`'s search is in this file ([`run_engine`]).

use super::state::SensedBase;
use crate::{
    MainWindow,
    bridge::render_thread::stone_key_of,
    gui::{background::guarded, batch::pattern_score::RemoteScorer, thread_start::refusal_sentence},
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design,
    explore::{
        ExploreConfig, ExploreHooks, ExploreOptions, ExploreProgress, ExploreResult, ExploreRun,
        PathId, SenseResult, SensedStone,
        score::{FinalScorer, LocalScorer},
    },
};
use pleochroma_editor::{
    explore_view::{RunProgress, run_paths},
    optimize_view::prepare_optimize_material,
};
use std::{
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Progress redraw interval, as Optimize's.
const TICK_INTERVAL: Duration = Duration::from_millis(250);

/// A run to start, everything cloned so it can leave the UI thread.
pub(super) struct RunRequest {
    /// The base design: the open design, or the design of the path explored from.
    pub design: Design,
    /// The catalogue's custom materials the design's material selection may name.
    pub custom: Arc<Vec<GemMaterial>>,
    /// The specific gravity of the design's material, for the carat estimate.
    pub specific_gravity: Option<f64>,
    /// The material of an earlier level of the chain (explore further keeps the first one).
    pub material: Option<GemMaterial>,
    /// The request of the run.
    pub config: ExploreConfig,
    /// What the run may change.
    pub options: ExploreOptions,
    /// The render server as the final scorer, when one is set.
    pub remote: Option<Arc<RemoteScorer>>,
    /// The result and path explored from; `None` for a first-level run.
    pub further: Option<(Arc<ExploreResult>, PathId)>,
}

/// What the ticker reports to the UI thread.
#[derive(Debug, Clone)]
pub(super) struct Tick {
    /// How far the run is.
    pub progress: RunProgress,
    /// The base sensing, once stage 1 ended (delivered once).
    pub base: Option<SensedBase>,
    /// The render server gave up: the sentence shows until the run ends.
    pub gave_up: bool,
}

/// How a run ended.
pub(super) enum Outcome {
    /// The engine answered.
    Finished(Box<Finished>),
    /// The path explored from is not in the earlier result.
    PathGone,
    /// The run ended without a result: the sentence, when there is one.
    Failed {
        /// Why it ended.
        problem: Option<String>,
    },
}

/// The answer of a run that finished.
pub(super) struct Finished {
    /// What the engine found.
    pub result: ExploreResult,
    /// The material the run rated in.
    pub material: GemMaterial,
    /// The run took this long.
    pub elapsed: Duration,
    /// The render server gave up during the run.
    pub gave_up: bool,
    /// The base sensing when no tick delivered it (a run shorter than one tick).
    pub base: Option<SensedBase>,
}

/// What [`run_engine`] answers: `None` for a path that is not in the earlier result, else the
/// sentence of what stopped the run before it began.
type EngineAnswer = Result<Option<(ExploreResult, GemMaterial)>, String>;

/// The record the engine's hooks write.
#[derive(Default)]
struct Shared {
    progress: RunProgress,
    base: Option<SensedBase>,
    base_sent: bool,
}

// Design Paths starts its named threads like every window action.
pub(super) use crate::gui::thread_start::start_thread;

/// Starts the worker and the ticker of `request`; the ticker calls `on_tick` and the worker
/// `on_done`, both on the UI thread, both with `epoch`. Raising `cancel` stops the engine.
pub(super) fn spawn(
    ui_weak: &slint::Weak<MainWindow>,
    request: RunRequest,
    cancel: Arc<AtomicBool>,
    epoch: u64,
    on_tick: fn(&MainWindow, u64, Tick),
    on_done: fn(&MainWindow, u64, Outcome),
) {
    let shared = Arc::new(Mutex::new(Shared::default()));
    let done = Arc::new(AtomicBool::new(false));
    let remote = request.remote.clone();
    let failed_start = |outcome: Outcome| {
        let _ = ui_weak.upgrade_in_event_loop(move |ui| on_done(&ui, epoch, outcome));
    };
    {
        let (shared, done, remote) = (Arc::clone(&shared), Arc::clone(&done), remote.clone());
        let ticker_ui = ui_weak.clone();
        let ticker = start_thread("paths-ticker", move || {
            loop {
                thread::sleep(TICK_INTERVAL);
                if done.load(Ordering::Relaxed) {
                    break;
                }
                let tick = take_tick(&shared, remote.as_deref());
                let _ = ticker_ui.upgrade_in_event_loop(move |ui| on_tick(&ui, epoch, tick));
            }
        });
        if let Err(error) = ticker {
            // No ticker, no run: the worker is not started and the UI is told why.
            failed_start(refused(&error));
            return;
        }
    }
    let worker_done = Arc::clone(&done);
    let worker_ui = ui_weak.clone();
    let spawned = start_thread("paths-run", move || {
        let started = Instant::now();
        let answer = guarded("paths-run", || run_engine(&request, &cancel, &shared));
        // The ticker stops whatever happened to the engine.
        worker_done.store(true, Ordering::Relaxed);
        let gave_up = remote.as_deref().is_some_and(RemoteScorer::gave_up_seen);
        let outcome = outcome_of(answer, started.elapsed(), gave_up, unsent_base(&shared));
        let _ = worker_ui.upgrade_in_event_loop(move |ui| on_done(&ui, epoch, outcome));
    });
    if let Err(error) = spawned {
        done.store(true, Ordering::Relaxed);
        failed_start(refused(&error));
    }
}

/// The end of a run whose thread the system refused.
pub(super) fn refused(error: &std::io::Error) -> Outcome {
    Outcome::Failed {
        problem: Some(refusal_sentence("Design Paths could not start", error)),
    }
}

/// The end of the worker: `answer` is the engine's, its outer `Err` a panic (which `guarded`
/// has logged).
fn outcome_of(
    answer: Result<EngineAnswer, String>,
    elapsed: Duration,
    gave_up: bool,
    base: Option<SensedBase>,
) -> Outcome {
    match answer {
        Err(_) => Outcome::Failed { problem: None },
        Ok(Err(problem)) => Outcome::Failed {
            problem: Some(problem),
        },
        Ok(Ok(None)) => Outcome::PathGone,
        Ok(Ok(Some((result, material)))) => Outcome::Finished(Box::new(Finished {
            result,
            material,
            elapsed,
            gave_up,
            base,
        })),
    }
}

/// The base sensing no tick has delivered yet (it is delivered with the outcome instead, so a
/// run shorter than one tick does not lose it).
fn unsent_base(shared: &Mutex<Shared>) -> Option<SensedBase> {
    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
    let Shared {
        base, base_sent, ..
    } = &mut *guard;
    let unsent = take_once(base.as_ref(), base_sent);
    drop(guard);
    unsent
}

/// `value` the first time it is there, `None` after that: `sent` remembers it was handed out.
fn take_once<T: Clone>(value: Option<&T>, sent: &mut bool) -> Option<T> {
    if *sent {
        return None;
    }
    *sent = value.is_some();
    value.cloned()
}

/// The ticker's report: the progress, the base once, and whether the server gave up.
fn take_tick(shared: &Mutex<Shared>, remote: Option<&RemoteScorer>) -> Tick {
    let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
    let Shared {
        base, base_sent, ..
    } = &mut *guard;
    let base = take_once(base.as_ref(), base_sent);
    Tick {
        progress: guard.progress,
        base,
        gave_up: remote.is_some_and(RemoteScorer::gave_up_seen),
    }
}

/// A design's stone as a run rates it, solved once.
pub(super) struct RatedStone {
    /// The material it is rated in.
    pub material: GemMaterial,
    /// Its name as the live figures give it, for the figures card's Center line.
    pub stone: String,
}

/// The material a run rates in (the design's own selection resolved against the catalogue and
/// sized for the starting stone, as Optimize's run does with `prepare_optimize_material`) and
/// the name of the finished stone in it. Solves the design, so a worker calls it.
///
/// # Errors
///
/// The sentence for a material that cannot be resolved or a design that does not solve.
pub(super) fn rated_stone(design: &Design, custom: &[GemMaterial]) -> Result<RatedStone, String> {
    let masts = design
        .solve_aligned()
        .map_err(|_| "The design does not solve yet, so it cannot be rated.".to_owned())?;
    let solved = masts.as_slice();
    let material = prepare_optimize_material(design, solved, custom)?.gem;
    let sensed = SensedStone::of(design, solved, &design.planes_from_aligned(&masts));
    let finished = sensed.finished();
    let stone = stone_key_of(finished.geometry(), finished.finishes(), &material.name);
    Ok(RatedStone { material, stone })
}

/// The stone of `request`: the chain's own material when it has one, with no name (the base of a
/// further run is never kept), else rated afresh.
fn run_material(request: &RunRequest) -> Result<RatedStone, String> {
    request.material.as_ref().map_or_else(
        || rated_stone(&request.design, &request.custom),
        |material| {
            Ok(RatedStone {
                material: material.clone(),
                stone: String::new(),
            })
        },
    )
}

/// The one place the app calls the engine, through the shared `run_paths`: contract 3.6.
///
/// The final scoring goes to the render server when `request.remote` is set (the server's own
/// retry and the search's fall back to this computer are inside the engine), else to
/// [`LocalScorer`].
fn run_engine(
    request: &RunRequest,
    cancel: &AtomicBool,
    shared: &Mutex<Shared>,
) -> EngineAnswer {
    let RatedStone { material, stone } = run_material(request)?;
    let cancelled = || cancel.load(Ordering::Relaxed);
    let on_progress = |event: ExploreProgress| {
        shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .progress
            .apply(event);
    };
    let on_base = |sense: &SenseResult| {
        let mut guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
        guard.base = Some(SensedBase {
            sense: Arc::new(sense.clone()),
            stone: stone.clone(),
        });
    };
    let hooks = ExploreHooks {
        cancel: &cancelled,
        on_progress: &on_progress,
        on_base: &on_base,
    };
    let local = LocalScorer;
    let scorer: &dyn FinalScorer = match &request.remote {
        Some(remote) => &**remote,
        None => &local,
    };
    let further = request
        .further
        .as_ref()
        .map(|(earlier, from)| (&**earlier, *from));
    let run = ExploreRun {
        config: &request.config,
        options: &request.options,
        extra: &[],
        hooks: &hooks,
        scorer,
        specific_gravity: request.specific_gravity,
    };
    let result = run_paths(&request.design, &material, further, &run);
    Ok(result.map(|result| (result, material)))
}

#[cfg(test)]
mod tests {
    use super::{super::staged::result, *};
    use crate::{
        bridge::render_thread::{RenderContext, held_stone_key},
        gui::solid_preview::cut_slider::cut_geometry,
    };
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{
        ConstraintTier, CutMeets, PreformSpec, ScheduleMeta,
        explore::{
            Gated, GirdleState, MoveFamily, MoveParams, Path, ScoredOn, WeaknessKind,
            explore_design_with, explore_further_run,
        },
    };

    /// The standard round brilliant.
    fn brilliant() -> Design {
        Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        )
    }

    /// `earlier` with one path, id 10, whose design is the brilliant with its Crown Main at 37
    /// degrees; its figures are the base's, a measured observation.
    fn with_a_parent_path(earlier: &ExploreResult) -> ExploreResult {
        let mut design = brilliant();
        design
            .tiers
            .iter_mut()
            .find(|tier| tier.name == "Crown Main")
            .expect("the brilliant has a Crown Main")
            .angle_deg = 37.0;
        let params = MoveParams::new(MoveFamily::Culet);
        let figures = earlier.base.figures.clone();
        let mut result = earlier.clone();
        result.paths.push(Path {
            id: PathId(10),
            parent: None,
            family: params.family,
            chain: vec![params.clone()],
            steps: Vec::new(),
            params,
            design,
            addresses: WeaknessKind::Static,
            figures: figures.clone(),
            base_figures: figures.clone(),
            gated: Gated {
                meets: CutMeets {
                    tiers: Vec::new(),
                    size: 1.0,
                    place: Vec::new(),
                },
                floating: Vec::new(),
                girdle: GirdleState::Level,
                table_set_by_size: false,
                outline_changed: false,
                snapped: Vec::new(),
                shape: figures.shape,
                planes_hash: 0,
            },
            utility: 0.5,
            costs: Vec::new(),
        });
        result
    }

    /// Every answer of the worker is one of the three ends; a panic in the engine comes back as
    /// a failed run, so the run is never stranded.
    #[test]
    fn a_panicking_engine_is_reported_not_propagated() {
        let ended = |answer| outcome_of(answer, Duration::from_secs(2), true, None);
        let panicked = guarded("paths-run", || -> EngineAnswer { panic!("engine") });
        assert!(matches!(ended(panicked), Outcome::Failed { problem: None }));
        assert!(matches!(
            ended(Ok(Err("no material".to_owned()))),
            Outcome::Failed { problem: Some(problem) } if problem == "no material"
        ));
        assert!(matches!(ended(Ok(Ok(None))), Outcome::PathGone));
        let answer = Ok(Ok(Some((result(), GemMaterial::sapphire()))));
        assert!(matches!(
            ended(answer),
            Outcome::Finished(finished)
                if finished.material == GemMaterial::sapphire()
                    && finished.elapsed == Duration::from_secs(2)
                    && finished.gave_up
        ));
    }

    /// A new run senses the request's own design and an extension senses the path it names in
    /// the earlier result, both under the request's inputs and scorer; the progress the hooks
    /// keep is the shared one, ending on the engine's last stage.
    #[test]
    fn the_run_dispatches_a_new_run_and_an_extension_with_their_own_inputs() {
        let mut config = ExploreConfig::quick(7);
        config.max_lanes = Some(1);
        let options = ExploreOptions {
            families: Some(std::collections::BTreeSet::new()),
            ..ExploreOptions::default()
        };
        let mut request = RunRequest {
            design: brilliant(),
            custom: Arc::default(),
            specific_gravity: None,
            material: Some(GemMaterial::diamond()),
            config,
            options,
            remote: None,
            further: None,
        };
        let cancel = AtomicBool::new(false);
        let shared = Mutex::new(Shared::default());
        let (new_run, material) = run_engine(&request, &cancel, &shared)
            .expect("a material")
            .expect("a design run always answers");
        assert_eq!(
            material,
            GemMaterial::diamond(),
            "the chain's material is kept"
        );
        assert_eq!(new_run.scored_on, ScoredOn::ThisComputer);
        let hooks = ExploreHooks::none();
        assert_eq!(
            new_run,
            explore_design_with(
                &request.design,
                &material,
                None,
                &request.config,
                &request.options,
                &[],
                &hooks
            )
        );
        let progress = shared.lock().expect("not poisoned").progress;
        assert!(
            progress.stage.is_some(),
            "the hooks reported into the shared progress"
        );

        // An extension runs from the named path of the earlier result, not from the request's
        // design.
        let earlier = Arc::new(with_a_parent_path(&new_run));
        request.further = Some((Arc::clone(&earlier), PathId(10)));
        let (extension, _) = run_engine(&request, &cancel, &shared)
            .expect("a material")
            .expect("the path is in the earlier result");
        assert_eq!(
            Some(&extension),
            explore_further_run(
                &earlier,
                PathId(10),
                &material,
                &ExploreRun {
                    config: &request.config,
                    options: &request.options,
                    extra: &[],
                    hooks: &hooks,
                    scorer: &LocalScorer,
                    specific_gravity: None,
                }
            )
            .as_ref()
        );
        assert_ne!(extension, new_run, "the parent's design was sensed");

        // A path that is not in the earlier result has no run: it must not fall back to a new
        // run of the request's design.
        request.further = Some((earlier, PathId(u32::MAX)));
        let missing = run_engine(&request, &cancel, &shared).expect("a material");
        assert!(missing.is_none());
    }

    /// Fails while the desktop's run does not hand the request's specific gravity to the
    /// engine (the run of a stone without a built-in material has no weight).
    #[test]
    fn the_run_weighs_with_the_gravity_it_is_handed() {
        let mut design = brilliant();
        design.girdle_diameter_mm = Some(10.0);
        let solved = design.solve().expect("the brilliant solves");
        let volume = design
            .yield_report(&solved)
            .finished_volume_mm3
            .expect("a sized stone has a volume");
        let mut request = RunRequest {
            design,
            custom: Arc::default(),
            specific_gravity: Some(5.0),
            material: Some(GemMaterial::diamond()),
            config: ExploreConfig::quick(7),
            options: ExploreOptions {
                families: Some(std::collections::BTreeSet::new()),
                ..ExploreOptions::default()
            },
            remote: None,
            further: None,
        };
        let weight = |request: &RunRequest| {
            let cancel = AtomicBool::new(false);
            let shared = Mutex::new(Shared::default());
            let (result, _) = run_engine(request, &cancel, &shared)
                .expect("a material")
                .expect("a design run always answers");
            result.base.figures.shape.carat_weight
        };
        let expected = volume * 5.0 / 200.0;
        let weighed = weight(&request).expect("a recorded gravity weighs");
        assert!((weighed - expected).abs() <= 1e-9 * expected, "{weighed}");
        request.specific_gravity = None;
        assert_eq!(weight(&request), None, "no gravity, no weight");
    }

    #[test]
    fn a_run_rates_in_the_custom_material_it_was_given() {
        let mut design = brilliant();
        design.material.name = Some("My Garnet".to_owned());
        let mut garnet = GemMaterial::sapphire();
        garnet.name = "My Garnet".into();
        let custom = Arc::new(vec![garnet]);
        let rated_in = |custom: &[GemMaterial]| {
            rated_stone(&design, custom).map(|rated| rated.material)
        };
        let rated = rated_in(&custom).expect("the list names the material");
        assert_eq!(rated.name, "My Garnet");
        let refusal = rated_in(&[]).expect_err("no such material");
        assert!(refusal.contains("is not in the library"), "{refusal}");
    }

    #[test]
    fn the_measured_stone_has_the_name_the_live_figures_give_it() {
        let mut frosted = brilliant();
        frosted.render_effects.girdle_frosted = true;
        for mut design in [brilliant(), frosted, Design::concave_fixture()] {
            design.material.name = Some("Diamond".to_owned());
            design.material.refractive_index_override = None;
            let solved = design.solve().expect("the design solves");
            let measured = rated_stone(&design, &[])
                .expect("the design can be rated")
                .stone;
            let held = |steps| {
                let cut = cut_geometry(&design, Some(&solved), steps);
                let mut ctx = RenderContext {
                    active_planes: Arc::new(cut.planes),
                    active_tools: Arc::new(cut.tools),
                    active_frosted: Arc::new(cut.frosted),
                    material_name: "Diamond".to_owned(),
                    ..RenderContext::default()
                };
                ctx.switches.girdle_frosted = design.render_effects.girdle_frosted;
                ctx
            };
            let mut ctx = held(None);
            assert_eq!(held_stone_key(&ctx), measured);
            ctx.material_override = Some(GemMaterial::ruby());
            assert_ne!(held_stone_key(&ctx), measured, "another material");
            assert_ne!(held_stone_key(&held(Some(3))), measured, "cut back");
            let mut ctx = held(None);
            ctx.switches.girdle_frosted = !ctx.switches.girdle_frosted;
            assert_ne!(held_stone_key(&ctx), measured, "frosting turned round");
        }
    }

    #[test]
    fn a_design_that_cannot_be_rated_has_no_name() {
        let mut unsolvable = brilliant();
        unsolvable.tiers = vec![ConstraintTier {
            angle_deg: 30.0,
            name: "C1".to_owned(),
            indices: vec![0.0],
            constraint: MeetConstraint::MeetExisting,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }];
        let refusal = rated_stone(&unsolvable, &[])
            .map(|rated| rated.stone)
            .expect_err("the design does not solve");
        assert_eq!(
            refusal,
            "The design does not solve yet, so it cannot be rated."
        );

        let prepared = |design: &Design| {
            let solved = design.solve().expect("the brilliant solves");
            prepare_optimize_material(design, &solved, &[]).map(|prepared| prepared.gem)
        };
        let mut design = brilliant();
        design.material.name = Some("Unobtainium".to_owned());
        assert_eq!(
            rated_stone(&design, &[])
                .map(|rated| rated.material)
                .expect_err("no such material"),
            prepared(&design).expect_err("no such material")
        );

        design.material.name = Some("Diamond".to_owned());
        design.girdle_diameter_mm = Some(10.87);
        assert_eq!(
            rated_stone(&design, &[])
                .map(|rated| rated.material)
                .expect("diamond rates"),
            prepared(&design).expect("diamond resolves")
        );
    }

    #[test]
    fn a_first_run_names_its_stone_and_a_further_run_does_not() {
        let mut design = brilliant();
        design.material.name = Some("Diamond".to_owned());
        let named = rated_stone(&design, &[])
            .expect("the brilliant can be rated")
            .stone;
        let mut config = ExploreConfig::quick(7);
        config.max_lanes = Some(1);
        let mut request = RunRequest {
            design,
            custom: Arc::default(),
            specific_gravity: None,
            material: None,
            config,
            options: ExploreOptions {
                families: Some(std::collections::BTreeSet::new()),
                ..ExploreOptions::default()
            },
            remote: None,
            further: None,
        };
        let delivered = |request: &RunRequest| {
            let shared = Mutex::new(Shared::default());
            let (_, material) = run_engine(request, &AtomicBool::new(false), &shared)
                .expect("a material")
                .expect("a design run always answers");
            let first = take_tick(&shared, None).base;
            assert!(take_tick(&shared, None).base.is_none(), "delivered once");
            assert!(unsent_base(&shared).is_none(), "the tick delivered it");
            (first.expect("the first tick has the base"), material)
        };

        let (base, _) = delivered(&request);
        assert_eq!(base.stone, named);

        request.material = Some(GemMaterial::diamond());
        let (base, material) = delivered(&request);
        assert_eq!(material, GemMaterial::diamond());
        assert_eq!(base.stone, "");
    }

    /// A base the ticker did not deliver (a run shorter than one tick)
    /// goes out once, with the outcome; one the tick delivered is not sent again.
    #[test]
    fn a_base_is_delivered_once_and_a_short_run_still_delivers_it() {
        let mut sent = false;
        assert_eq!(
            take_once::<i32>(None, &mut sent),
            None,
            "nothing sensed yet"
        );
        assert_eq!(take_once(Some(&5), &mut sent), Some(5));
        assert_eq!(take_once(Some(&5), &mut sent), None, "delivered once");
        let mut ticked = true;
        assert_eq!(
            take_once(Some(&5), &mut ticked),
            None,
            "the tick delivered it"
        );
    }
}
