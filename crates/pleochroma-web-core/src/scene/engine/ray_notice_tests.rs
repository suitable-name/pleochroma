//! The Ray-Traced notice reaches the browser and the phone through one function.

use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        inclusions::spec::InclusionSpec,
        raytracer::{LightingPreset, surface::SurfaceScene},
    },
    render_setup::Backdrop,
    renderer::{
        engine::{EngineSpec, RenderEngine},
        whitted::{approximation_notice, approximations},
    },
};

use super::{
    SceneTarget, deliver_scene, ray_approximation_notice_for, ray_approximation_notice_of_spec,
};
use crate::scene::{
    CameraSpec, EffectsSpec, FinishSpec, LightingSpec, MaterialSpec, OwnedScene, SceneSpec,
    planes_to_data,
};
use pleochroma::geometry::tool::ToolPrimitive;
use pleochroma_editor::compare_view::{ray_notes::PairNotices, session::Renderer};
use std::cell::RefCell;

/// What reached the page, in order.
#[derive(Debug, PartialEq)]
enum Reached {
    Scene(Box<SceneSpec>, RenderEngine),
    Notice(Option<String>),
}

#[derive(Default)]
struct Capture(RefCell<Vec<Reached>>);

impl SceneTarget for Capture {
    fn set_scene(
        &self,
        spec: SceneSpec,
        _tools: Vec<ToolPrimitive>,
        engine: EngineSpec,
        _effects: EffectsSpec,
    ) {
        self.0
            .borrow_mut()
            .push(Reached::Scene(Box::new(spec), engine.engine));
    }

    fn show_notice(&self, sentence: Option<&str>) {
        self.0
            .borrow_mut()
            .push(Reached::Notice(sentence.map(str::to_owned)));
    }
}

/// The sentence for a silky sapphire under Ray-Traced.
const SILK_SENTENCE: &str =
    "Ray-Traced leaves out inclusions and double refraction. Path-Traced shows them.";

/// One side of the compare view as a delivery target.
struct Side<'a> {
    notices: &'a RefCell<PairNotices>,
    side: usize,
}

impl SceneTarget for Side<'_> {
    fn set_scene(
        &self,
        _spec: SceneSpec,
        _tools: Vec<ToolPrimitive>,
        _engine: EngineSpec,
        _effects: EffectsSpec,
    ) {
    }

    fn show_notice(&self, sentence: Option<&str>) {
        self.notices.borrow_mut().set(self.side, sentence);
    }
}

/// The compare view's status line with the notices of `notices` under `renderer`.
fn status(notices: &RefCell<PairNotices>, renderer: Renderer) -> String {
    let mut text = "Ray-Traced (8 taps)".to_owned();
    notices.borrow().append_to(&mut text, renderer);
    text
}

/// The compare view's status line names the side a sentence concerns,
/// says it once when both sides lose the same, and drops it when that side's next scene loses
/// nothing, when the renderer changes or when the view is redrawn.
///
/// Fails when `deliver_scene` stops reporting `None`, when a sentence goes to the other side,
/// or when a sentence outlives its scene.
#[test]
fn the_compare_status_names_the_side_and_drops_a_stale_sentence() {
    let notices = RefCell::new(PairNotices::default());
    let deliver = |side, material: &str, effects| {
        let target = Side {
            notices: &notices,
            side,
        };
        let ray = engine(RenderEngine::RayTraced);
        deliver_scene(&target, spec(material), Vec::new(), ray, effects);
    };
    let base = "Ray-Traced (8 taps)";

    deliver(0, "Sapphire", silk());
    deliver(1, "Spinel", EffectsSpec::default());
    assert_eq!(
        status(&notices, Renderer::Ray),
        format!("{base}  \u{b7}  Before: {SILK_SENTENCE}")
    );
    assert_eq!(status(&notices, Renderer::Traced), base);
    assert_eq!(status(&notices, Renderer::Solid), base);

    deliver(1, "Sapphire", silk());
    assert_eq!(
        status(&notices, Renderer::Ray),
        format!("{base}  \u{b7}  {SILK_SENTENCE}")
    );

    deliver(0, "Spinel", EffectsSpec::default());
    assert_eq!(
        status(&notices, Renderer::Ray),
        format!("{base}  \u{b7}  After: {SILK_SENTENCE}")
    );

    notices.borrow_mut().clear();
    assert_eq!(status(&notices, Renderer::Ray), base);
}

/// What one delivery of `material` with `effects` under `selected` sends to the page.
fn delivered(material: &str, effects: EffectsSpec, selected: RenderEngine) -> Vec<Reached> {
    let page = Capture::default();
    deliver_scene(&page, spec(material), Vec::new(), engine(selected), effects);
    page.0.into_inner()
}

/// The one delivery of the page's renderers sets the scene and then
/// reports its sentence once; the next deliveries (Path-Traced, a clear stone) report none.
/// Dropping `show_notice` from `deliver_scene`, or a sentence under Path-Traced, fails here.
#[test]
fn a_delivered_scene_shows_the_ray_traced_notice_once_and_never_a_stale_one() {
    let ray = RenderEngine::RayTraced;
    let path = RenderEngine::PathTraced;
    assert_eq!(
        delivered("Sapphire", silk(), ray),
        [
            Reached::Scene(Box::new(spec("Sapphire")), ray),
            Reached::Notice(Some(SILK_SENTENCE.to_owned())),
        ]
    );
    assert_eq!(
        delivered("Sapphire", silk(), path),
        [
            Reached::Scene(Box::new(spec("Sapphire")), path),
            Reached::Notice(None)
        ]
    );
    assert_eq!(
        delivered("Spinel", EffectsSpec::default(), ray),
        [
            Reached::Scene(Box::new(spec("Spinel")), ray),
            Reached::Notice(None)
        ]
    );
}

fn spec(material: &str) -> SceneSpec {
    SceneSpec {
        planes: planes_to_data(&StandardGemCuts::standard_round_brilliant()),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue(material),
        camera: CameraSpec {
            yaw: 0.35,
            pitch: 0.28,
            distance: 5.0,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.4,
            0.35,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 6,
        width: 8,
        height: 8,
        hdr_id: None,
    }
}

/// Stone A's effects: silk inclusions.
fn silk() -> EffectsSpec {
    EffectsSpec {
        inclusions: Some(InclusionSpec {
            preset: "Fine Silk".to_owned(),
            density: 0.35,
            turn_deg: None,
            sheen: None,
            color: None,
        }),
        ..EffectsSpec::default()
    }
}

fn engine(engine: RenderEngine) -> EngineSpec {
    EngineSpec {
        engine,
        ..EngineSpec::default()
    }
}

/// The Ray-Traced notice reaches this front end.
#[test]
fn every_front_end_reports_what_ray_traced_leaves_out() {
    let ray = engine(RenderEngine::RayTraced);
    let path = engine(RenderEngine::PathTraced);

    // Stone A: a silky sapphire. The expected sentence is computed, not typed.
    let mut scene = OwnedScene::build(&spec("Sapphire"), None).expect("fixture scene builds");
    scene.set_effects(silk()).expect("the record is valid");
    let expected = approximation_notice(&approximations(scene.material(), &scene.surface_scene()))
        .expect("a silky sapphire loses features");
    assert!(expected.starts_with("Ray-Traced leaves out"), "{expected}");
    assert!(expected.contains("inclusions"), "{expected}");
    assert!(expected.contains("double refraction"), "{expected}");

    scene.set_engine(ray).expect("the scene prepares");
    assert_eq!(
        scene.ray_approximation_notice().as_deref(),
        Some(&*expected)
    );
    assert_eq!(
        ray_approximation_notice_for(ray, scene.material(), &scene.surface_scene()).as_deref(),
        scene.ray_approximation_notice().as_deref(),
        "the free function the web page calls says the same"
    );
    assert_eq!(
        ray_approximation_notice_of_spec(ray, &spec("Sapphire"), &silk()).as_deref(),
        Some(&*expected),
        "the spec-level function the page and the phone call says the same"
    );

    // Path-Traced shows everything: no notice anywhere.
    scene.set_engine(path).expect("the scene prepares");
    assert_eq!(scene.ray_approximation_notice(), None);
    assert_eq!(
        ray_approximation_notice_for(path, scene.material(), &SurfaceScene::IDEAL),
        None
    );
    assert_eq!(
        ray_approximation_notice_of_spec(path, &spec("Sapphire"), &silk()),
        None
    );

    // Stone B: a clear cubic stone loses nothing.
    let mut clear = OwnedScene::build(&spec("Spinel"), None).expect("fixture scene builds");
    clear.set_engine(ray).expect("the scene prepares");
    assert_eq!(clear.ray_approximation_notice(), None);
    assert_eq!(
        ray_approximation_notice_of_spec(ray, &spec("Spinel"), &EffectsSpec::default()),
        None
    );
}
