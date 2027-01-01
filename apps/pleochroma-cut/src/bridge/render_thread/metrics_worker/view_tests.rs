//! What the view card is scored under, and what its evaluator traces again.
//!
//! Expected figures come from the crate's own entry points, called here with a hand-built
//! environment and pose: the pose entry point for a viewed lighting, the rating entry point for
//! the rated standard and the pose figures under a named sky for a tilted card.

use super::{figures::newest_only, *};
use pleochroma::{
    color::metrics::{
        FACE_GRID, FinishedStone, GemOpticalMetrics, Head, MetricsWanted, Sky,
        canonical_environment, evaluate_gem_optical_metrics_finished, evaluate_pose_figures,
    },
    geometry::cuts::StandardGemCuts,
    observation::{ObservationReason, ObservationStatus},
    renderer::env_map::HdrOrientation,
};

const HEAD: f32 = pleochroma::optics::raytracer::DEFAULT_HEAD_SHADOW_DEG;
const LIGHT: [f32; 2] = [0.85, 0.95];
const TRAY: LightingPreset = LightingPreset::IsoHemisphere;

/// The camera pitch `deg` degrees below the pole.
fn tilted(deg: f32) -> f32 {
    FACE_UP_PITCH - deg.to_radians()
}

/// A worker without a thread and the evaluator its thread would hold, over one stone.
struct Card {
    worker: MetricsWorker,
    evaluator: Evaluator,
    planes: Arc<Vec<GpuFacetPlane>>,
    tools: Arc<Vec<ToolPrimitive>>,
    finishes: Vec<FacetFinish>,
    material: GemMaterial,
}

impl Card {
    fn new() -> Self {
        Self {
            worker: MetricsWorker::without_thread(Arc::default()).0,
            evaluator: Evaluator::new(),
            planes: Arc::new(StandardGemCuts::standard_round_brilliant()),
            tools: Arc::new(Vec::new()),
            finishes: Vec::new(),
            material: GemMaterial::diamond(),
        }
    }

    /// Queues a view through the production entry and takes the request, as the thread does
    /// once it is due; `None` when nothing was queued.
    fn queue(
        &mut self,
        [yaw, pitch]: [f32; 2],
        preset: LightingPreset,
        map: Option<ViewMap<'_>>,
        head: f32,
    ) -> Option<Request> {
        self.worker.request_with_head_shadow(
            SharedGeometry {
                planes: &self.planes,
                tools: &self.tools,
                finishes: &self.finishes,
                own_material: None,
            },
            &self.material,
            [yaw, pitch, LIGHT[0], LIGHT[1]],
            preset,
            map,
            head,
        );
        let pending = self.worker.shared.lock().pending.take();
        pending.map(|pending| pending.request)
    }

    /// The result of a view that differs from the last one.
    fn show(
        &mut self,
        pose: [f32; 2],
        preset: LightingPreset,
        map: Option<ViewMap<'_>>,
        head: f32,
    ) -> ViewFigures {
        let request = self.queue(pose, preset, map, head).expect("a new view");
        self.evaluator.evaluate(&request)
    }

    fn stone(&self) -> FinishedStone<'_> {
        FinishedStone::new(
            StoneGeometry {
                planes: &self.planes,
                tools: &self.tools,
            },
            &self.finishes,
        )
    }

    /// The pose entry point for the card's stone.
    fn direct(
        &self,
        [yaw, pitch]: [f32; 2],
        environment: EnvironmentSource<'_>,
    ) -> GemOpticalMetrics {
        evaluate_gem_optical_metrics_finished(self.stone(), &self.material, yaw, pitch, environment)
    }

    /// The counts of traces, sums of a kept trace and whole-pose calls so far.
    const fn work(&self) -> (usize, usize, usize) {
        (
            self.evaluator.traces,
            self.evaluator.sums,
            self.evaluator.whole_poses,
        )
    }
}

fn studio(preset: LightingPreset, head: f32) -> EnvironmentSource<'static> {
    preset
        .studio(1.0, LIGHT[0], LIGHT[1])
        .with_head_shadow(head)
}

/// The six rows of the card, by bits.
fn rows(metrics: &GemOpticalMetrics) -> [u32; 6] {
    [
        metrics.brilliance_pct,
        metrics.fire_index,
        metrics.scintillation_pct,
        metrics.windowing_pct,
        metrics.extinction_pct,
        metrics.aset.expect("a measured view").contrast,
    ]
    .map(f32::to_bits)
}

fn same(card: &GemOpticalMetrics, direct: &GemOpticalMetrics) {
    assert_eq!(format!("{card:?}"), format!("{direct:?}"));
}

fn scored(figures: &ViewFigures) -> &ViewScoredUnder {
    figures.scored_under.as_deref().expect("an evaluated view")
}

/// A map with one bright quarter of the sky: no turn maps it onto itself.
fn quarter_map(quarter: usize, bright: f32) -> Arc<EnvironmentMap> {
    let (width, height) = (16, 8);
    let pixels = (0..height)
        .flat_map(|row| {
            (0..width).map(move |column| {
                let lit = row < height / 2 && column / 4 == quarter;
                [if lit { bright } else { 0.25 }; 3]
            })
        })
        .collect();
    Arc::new(EnvironmentMap::from_rgb(width, height, pixels).expect("a map"))
}

const fn loft(map: &Arc<EnvironmentMap>, rotation: EnvRotation) -> ViewMap<'_> {
    ViewMap {
        map,
        rotation,
        source: Some("C:/hdr/loft.hdr"),
    }
}

/// Fails when a result does not name its lighting, head, budget, pose kind, request or
/// material as the figures used them.
#[test]
fn the_result_says_what_it_was_scored_under() {
    let mut card = Card::new();
    let under = |label: &str, head_deg, has_budget, table_up| ViewScoredUnder {
        lighting_label: label.to_owned(),
        head_deg,
        has_budget,
        table_up,
    };

    let tray = card.show([0.7, FACE_UP_PITCH], TRAY, None, HEAD);
    assert_eq!(
        *scored(&tray),
        under("the grading tray", Some(16.0), true, true)
    );
    assert_eq!(tray.request, 1);
    assert_eq!(tray.material.as_deref(), Some(card.material.name.as_str()));

    let tent = card.show([0.7, tilted(40.0)], LightingPreset::LightTent, None, 19.0);
    assert_eq!(
        *scored(&tent),
        under("Light Tent", Some(19.0), false, false)
    );
    assert_eq!(tent.request, 2);

    let contrast = card.show([0.7, tilted(40.0)], LightingPreset::Aset, None, 0.0);
    assert_eq!(
        *scored(&contrast),
        under("the grading tray", None, true, false)
    );

    let ring = card.show([0.7, tilted(40.0)], LightingPreset::RingLights, None, 19.0);
    assert_eq!(*scored(&ring), under("Ring Lights", None, false, false));

    let map = quarter_map(0, 4.0);
    let mapped = card.show(
        [0.7, tilted(40.0)],
        TRAY,
        Some(loft(&map, EnvRotation::IDENTITY)),
        19.0,
    );
    assert_eq!(*scored(&mapped), under("loft.hdr", None, false, false));
}

/// Fails when a change of preset or head angle traces again, when a re-sum differs from a
/// fresh evaluation, or when a changed stone, finish, material or pose keeps the old trace.
#[test]
fn a_change_of_lighting_alone_traces_nothing() {
    let mut card = Card::new();
    let pose = [0.4, tilted(30.0)];

    let tray = card.show(pose, TRAY, None, HEAD);
    let tent = card.show(pose, LightingPreset::LightTent, None, 19.0);
    assert_eq!(card.work(), (1, 2, 0));
    assert_ne!(rows(&tray.metrics), rows(&tent.metrics));
    same(
        &tent.metrics,
        &card.direct(pose, studio(LightingPreset::LightTent, 19.0)),
    );

    let turned = [1.1, tilted(30.0)];
    card.show(turned, TRAY, None, HEAD);
    assert_eq!(card.work().0, 2, "another pose");
    card.material = GemMaterial::ruby();
    card.show(turned, TRAY, None, HEAD);
    assert_eq!(card.work().0, 3, "another material");
    card.finishes = vec![FacetFinish::Frosted];
    card.show(turned, TRAY, None, HEAD);
    assert_eq!(card.work().0, 4, "another finish");
    card.planes = Arc::new(StandardGemCuts::emerald_cut());
    let emerald = card.show(turned, TRAY, None, HEAD);
    assert_eq!(card.work(), (5, 6, 0), "another stone");
    same(&emerald.metrics, &card.direct(turned, studio(TRAY, HEAD)));
}

/// Fails when the tilted card under the Grading tray is not the pose figure of the standard
/// sky, or is that of a dome that turns with the stone.
#[test]
fn a_tilted_card_under_the_grading_tray_is_the_rated_tilt_figure() {
    let mut card = Card::new();
    let pitch = tilted(40.0);
    let shown = card.show([0.0, pitch], TRAY, None, HEAD);
    let under = |sky: Sky| {
        evaluate_pose_figures(
            card.stone(),
            &card.material,
            (0.0, pitch),
            FACE_GRID,
            &sky,
            Head::soft(16.0),
            MetricsWanted::ALL,
        )
        .into_display()
    };
    assert_eq!(
        shown.metrics.brilliance_pct.to_bits(),
        under(Sky::standard()).brilliance_pct.to_bits()
    );
    assert_ne!(
        shown.metrics.brilliance_pct.to_bits(),
        under(Sky::other_motion()).brilliance_pct.to_bits()
    );
}

/// Fails when Fire, Scintillation or Contrast stay table-up on a tilted card, or ignore the
/// preset.
#[test]
fn all_six_rows_follow_the_view() {
    let mut card = Card::new();
    let flat = card.show([0.0, FACE_UP_PITCH], TRAY, None, HEAD).metrics;
    let over = card.show([0.0, tilted(40.0)], TRAY, None, HEAD).metrics;
    let tent = card
        .show([0.0, tilted(40.0)], LightingPreset::LightTent, None, HEAD)
        .metrics;
    assert_eq!(card.work().0, 2, "the preset change traces nothing");
    // Fire, Scintillation, Contrast.
    for row in [1, 2, 5] {
        assert_ne!(rows(&flat)[row], rows(&over)[row], "row {row}, tilt");
        assert_ne!(rows(&over)[row], rows(&tent)[row], "row {row}, preset");
    }
}

/// Fails when a table-up card under the Grading tray shows other numbers than the rating, at
/// whatever camera yaw.
#[test]
fn a_table_up_card_under_the_standard_shows_the_rated_figures() {
    let mut card = Card::new();
    let rated = rows(&card.direct([0.0, FACE_UP_PITCH], canonical_environment()));
    let unturned = card.show([0.0, FACE_UP_PITCH], TRAY, None, HEAD);
    assert_eq!(rows(&unturned.metrics), rated);
    assert!(
        card.queue([0.7, FACE_UP_PITCH], TRAY, None, HEAD).is_none(),
        "a turn about the line of sight asks for nothing new"
    );
    let mut other = Card::new();
    let turned = other.show([0.7, FACE_UP_PITCH], TRAY, None, HEAD);
    assert_eq!(rows(&turned.metrics), rated);
    // The control: the grid turned by 0.7 gives other numbers.
    assert_ne!(
        rows(&other.direct([0.7, FACE_UP_PITCH], canonical_environment())),
        rated
    );
}

/// Fails when a view below, at or above the edge of the tolerance snaps wrongly.
#[test]
fn a_view_one_degree_off_is_not_table_up() {
    // Degrees below the pole, whether that is table-up, and whether to rate it.
    for (deg, table_up, rate) in [
        (0.3, true, true),
        (0.5, true, false),
        (0.6, false, false),
        (1.0, false, true),
    ] {
        let mut card = Card::new();
        let request = card
            .queue([0.7, tilted(deg)], TRAY, None, HEAD)
            .expect("a new view");
        let rated = if table_up {
            [0.0, FACE_UP_PITCH]
        } else {
            [0.7, tilted(deg)]
        };
        assert_eq!(request.table_up, table_up, "{deg}");
        assert_eq!(
            [request.pose[0], request.pose[1]].map(f32::to_bits),
            rated.map(f32::to_bits),
            "{deg}"
        );
        if rate {
            let shown = card.evaluator.evaluate(&request);
            assert_eq!(scored(&shown).table_up, table_up);
            same(&shown.metrics, &card.direct(rated, studio(TRAY, HEAD)));
        }
    }
}

/// Fails when the snap to the pole drops the turn of a map that follows the camera, or turns
/// it twice.
#[test]
fn a_snapped_rating_is_that_of_the_same_light_on_the_unturned_stone() {
    let mut card = Card::new();
    let map = quarter_map(0, 4.0);
    let following = HdrOrientation {
        yaw: 0.3,
        follows_camera: true,
    };
    let camera_yaw = 1.2_f32;
    let shown = card.show(
        [camera_yaw, tilted(0.2)],
        TRAY,
        Some(loft(&map, following.rotation_for(camera_yaw))),
        HEAD,
    );
    let under = |turn: f32| {
        let environment =
            EnvironmentSource::hdr(&map).with_hdr_rotation(EnvRotation::from_yaw(turn));
        card.direct([0.0, FACE_UP_PITCH], environment)
    };
    same(&shown.metrics, &under(0.3 + 1.2));
    assert_ne!(rows(&shown.metrics), rows(&under(0.3)), "the turn dropped");
    assert_ne!(
        rows(&shown.metrics),
        rows(&under(0.3 + 1.2 + 1.2)),
        "the turn taken twice"
    );
}

/// Fails when the receiver takes the result it has again, takes an older one, drops request 0
/// or lets a clone of itself forget what was taken.
#[test]
fn each_result_is_taken_once_and_no_older_one() {
    let figures = |request: u64| ViewFigures {
        request,
        ..NOT_YET_EVALUATED
    };
    let taken = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&taken);
    let receive = newest_only(move |(): &(), new: &ViewFigures| {
        record.lock().unwrap().push(new.request);
    });
    for request in [0, 0, 5, 3, 5] {
        receive(&(), figures(request));
    }
    let second = receive.clone();
    second(&(), figures(5));
    second(&(), figures(6));
    receive(&(), figures(5));
    assert_eq!(*taken.lock().unwrap(), [0, 5, 6]);
}

/// Fails when a late or replaced lighting pairs with the wrong figures: a turn that follows the
/// camera, a map replaced in flight by one of the same file name, a head angle off the ladder,
/// a light without a reference, and a result older than the one the window has.
#[test]
fn captured_light_and_orientation_survive_late_replies() {
    let mut card = Card::new();
    let first = quarter_map(0, 4.0);
    let second = quarter_map(1, 9.0);
    let pitch = tilted(30.0);
    let fresh = |card: &Card, yaw: f32, map: &Arc<EnvironmentMap>, rotation: EnvRotation| {
        let environment = EnvironmentSource::hdr(map).with_hdr_rotation(rotation);
        card.direct([yaw, pitch], environment)
    };

    // A fixed and a following map at two camera yaws.
    for follows_camera in [false, true] {
        let orientation = HdrOrientation {
            yaw: 0.3,
            follows_camera,
        };
        for yaw in [0.4_f32, 1.2] {
            let rotation = orientation.rotation_for(yaw);
            let shown = card.show([yaw, pitch], TRAY, Some(loft(&first, rotation)), HEAD);
            same(&shown.metrics, &fresh(&card, yaw, &first, rotation));
        }
    }

    // The map is replaced while the request with the first one is still to be evaluated.
    let turn = EnvRotation::from_yaw(2.0);
    let old = card
        .queue([1.2, pitch], TRAY, Some(loft(&first, turn)), HEAD)
        .expect("a turned map");
    let traces = card.work().0;
    let new = card
        .queue([1.2, pitch], TRAY, Some(loft(&second, turn)), HEAD)
        .expect("another map of the same name");
    let old = card.evaluator.evaluate(&old);
    let new = card.evaluator.evaluate(&new);
    same(&old.metrics, &fresh(&card, 1.2, &first, turn));
    same(&new.metrics, &fresh(&card, 1.2, &second, turn));
    assert_ne!(rows(&old.metrics), rows(&new.metrics));
    assert_eq!(scored(&new).lighting_label, "loft.hdr");
    assert_eq!(card.work().0, traces, "a map only sums again");

    let taken = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&taken);
    let window = newest_only(move |(): &(), figures: &ViewFigures| {
        record.lock().unwrap().push(figures.request);
    });
    window(&(), new.clone());
    window(&(), old.clone());
    window(&(), new.clone());
    assert_eq!(
        *taken.lock().unwrap(),
        vec![new.request],
        "the obsolete reply is dropped, and so is the repeated one"
    );
    assert!(old.request < new.request);

    // A head angle that is no rung of the ladder.
    let tent = card.show([1.2, pitch], LightingPreset::LightTent, None, 19.0);
    let direct = card.direct([1.2, pitch], studio(LightingPreset::LightTent, 19.0));
    assert_eq!(scored(&tent).head_deg, Some(19.0));
    assert!(direct.active_energy.is_some());
    assert_eq!(tent.metrics.active_energy, direct.active_energy);

    // No reference, then recovery on the kept trace.
    let dark = Arc::new(EnvironmentMap::uniform(4, 2, [0.0; 3]));
    let none = card.show(
        [1.2, pitch],
        TRAY,
        Some(loft(&dark, EnvRotation::IDENTITY)),
        HEAD,
    );
    assert!(none.lacks_reference() && !none.metrics.measured);
    assert_eq!(card.work().0, traces, "no light: nothing is traced");
    let back = card.show([1.2, pitch], TRAY, Some(loft(&second, turn)), HEAD);
    assert!(!back.lacks_reference());
    same(&back.metrics, &new.metrics);
    assert_eq!(card.work().0, traces);

    // Another reason for no figures is not a missing reference.
    card.planes = Arc::new(Vec::new());
    let empty = card.show([1.2, pitch], TRAY, None, HEAD);
    assert!(!empty.metrics.measured && !empty.lacks_reference());
}

/// Fails when a panic in an evaluation leaves its request without an answer, or leaves the
/// evaluator unusable.
#[test]
fn a_panicking_evaluation_answers_its_own_request_and_the_next_one_works() {
    let mut card = Card::new();
    card.show([0.3, 0.9], LightingPreset::LightTent, None, 16.0);
    assert_eq!(card.work(), (1, 1, 0));

    let request = card
        .queue([0.6, 0.9], LightingPreset::LightTent, None, 16.0)
        .expect("a new view");
    assert_eq!(request.id, 2);
    let failed = answer(&mut card.evaluator, &request, |_, _| panic!("injected"))
        .expect("an open view receives the failure");
    assert_eq!(card.work(), (0, 0, 0), "a new evaluator");
    let next = answer(&mut card.evaluator, &request, |evaluator, request| {
        evaluator.evaluate_while(request, &|| false)
    })
    .expect("an open view receives the next answer");

    assert_eq!(failed.request, 2);
    assert!(!failed.metrics.measured);
    assert_eq!(
        failed.metrics.status,
        Some(ObservationStatus::Failed(ObservationReason::SolverFailed))
    );
    assert_eq!(
        failed.failure.as_deref(),
        Some("The figures of this view could not be computed.")
    );
    assert!(!failed.lacks_reference());
    assert!(!scored(&failed).table_up);
    assert_eq!(next.failure, None);
    same(&next.metrics, &Evaluator::new().evaluate(&request).metrics);
}

/// A result carries the shown row's own material and the identity of its stone and
/// material. Fails when another row with the same traced stone asks for nothing new, or when
/// two materials of one stone share an identity.
#[test]
fn the_result_carries_the_rows_own_material_and_stone() {
    let mut card = Card::new();
    let ask = |card: &mut Card, own: Option<&Arc<str>>| {
        card.worker.request_with_head_shadow(
            SharedGeometry {
                planes: &card.planes,
                tools: &card.tools,
                finishes: &card.finishes,
                own_material: own,
            },
            &card.material,
            [0.7, FACE_UP_PITCH, LIGHT[0], LIGHT[1]],
            TRAY,
            None,
            HEAD,
        );
        let pending = card.worker.shared.lock().pending.take();
        pending.map(|pending| card.evaluator.evaluate(&pending.request))
    };
    let quartz: Arc<str> = Arc::from("Quartz");
    let first = ask(&mut card, Some(&quartz)).expect("a new view");
    assert_eq!(first.own_material.as_deref(), Some("Quartz"));
    assert!(ask(&mut card, Some(&quartz)).is_none(), "nothing changed");
    let job = ask(&mut card, None).expect("a stone without a material of its own");
    assert_eq!(job.own_material, None);
    assert_eq!(job.stone, first.stone);
    card.material = GemMaterial::ruby();
    let ruby = ask(&mut card, None).expect("another material");
    assert_ne!(ruby.stone, first.stone);
}
