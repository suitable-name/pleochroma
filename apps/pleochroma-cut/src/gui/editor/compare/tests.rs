//! Tests for the desktop's compare window: its Escape key, the desktop session over the shared
//! rules and the pure render paths. The shared rules themselves (pose, split, frame order,
//! status line, difference overlay, image sizes, reference picker) are tested in the editor
//! crate.

use super::{
    entries::Refusal,
    render::{render_solid_pick, render_solid_rgba, render_traced_rgba},
    session::{
        CompareSession, CompareSide, SideInput, build_session, build_session_until, status_text,
    },
};
use crate::gui::{
    render::camera_lighting::orbit_distance_bounds, solid_preview::preview_state::CameraPose,
};
use crate::{CompareModel, CompareWindow};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::raytracer::camera::FACE_UP_PITCH};
use pleochroma_cut_core::{ConstraintTier, Design, MaterialSelection, PreformSpec, ScheduleMeta};
use pleochroma_cut_ui_units::{Calls, keys, on_ui_thread, pump};
use pleochroma_editor::compare_view::{
    overlay::{ADDED_TINT, AFTER_OUTLINE, REMOVED_TINT, difference_overlay},
    session::{
        CompareOrigin, Renderer, TracedProgress, default_pose, fitted_pose, orbit,
        resolve_side_material, zoom,
    },
    strip::SessionMetrics,
};
use pleochroma_solid::preview::StoneGeometryBuf;
use slint::ComponentHandle as _;

/// Both sides of a session that has two.
fn both(session: &CompareSession) -> (&CompareSide, &CompareSide) {
    (
        session.before.as_ref().expect("built"),
        session.after.as_ref().expect("built"),
    )
}

/// The standard round brilliant, named Diamond so the traced material resolves.
fn round_brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::default()
    };
    design
}

/// [`round_brilliant`] with the crown mains steepened from 34.5 to 37 degrees --
/// one tier angle changed, as a Retarget or Optimize result would.
fn round_brilliant_steeper_crown() -> Design {
    let mut design = round_brilliant();
    let main = design
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Crown Main")
        .expect("the standard round brilliant has a Crown Main tier");
    main.angle_deg = 37.0;
    design
}

#[test]
fn an_open_comparison_says_what_it_still_waits_for() {
    use super::settled::{Pictures, Shown, unsettled_text};

    let pictures = |current: bool, traced: bool, progress: TracedProgress| Shown {
        failure: None,
        pictures: Some(Pictures {
            current,
            traced,
            progress,
        }),
    };
    let failed = Shown {
        failure: Some("The design does not solve."),
        pictures: None,
    };
    let solving = Shown {
        failure: None,
        pictures: None,
    };
    let older = pictures(false, true, TracedProgress::Done);
    let waiting = pictures(true, true, TracedProgress::Waiting);
    let rendering = pictures(true, true, TracedProgress::Rendering { side: 1 });
    let done = pictures(true, true, TracedProgress::Done);
    let solid = pictures(true, false, TracedProgress::Waiting);
    let cases = [
        (None, Some("no comparison is open")),
        (Some(&failed), Some("The design does not solve.")),
        (Some(&solving), Some("the sides are still being solved")),
        (Some(&older), Some("the pictures are of an older view")),
        (Some(&waiting), Some("the pictures are still being traced")),
        (Some(&rendering), Some("the pictures are still being traced")),
        (Some(&done), None),
        (Some(&solid), None),
    ];
    for (at, (live, expected)) in cases.into_iter().enumerate() {
        assert_eq!(unsettled_text(live).as_deref(), expected, "case {at}");
    }
}

#[test]
fn comparing_pictures_gives_the_open_design_no_material() {
    use super::origins::{SideMaterial, VariantSide, variants_request};
    use crate::{bridge::render_thread::RenderContext, gui::editor::state::EditorState};
    use pleochroma::optics::materials::GemMaterial;
    use std::sync::{Arc, Mutex};

    const OWN: &str = "Shared Material (from design file)";
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let catalog = RenderContext::custom_catalog(&ctx);
    let st = EditorState::fresh();
    let mut design = round_brilliant();
    design.material.name = Some(OWN.to_owned());
    let mut gem = GemMaterial::sapphire();
    gem.name = OWN.to_owned();
    let pair = |own: Option<SideMaterial>| {
        [
            VariantSide::fixed_with(design.clone(), "Variant \"A\"".into(), own),
            VariantSide::fixed(round_brilliant(), "Current Design".into()),
        ]
    };

    let with = variants_request(
        &st,
        &ctx,
        &pair(Some(SideMaterial {
            gem,
            physics_color: None,
        })),
    );
    let material = |side: super::origins::RequestSide| side.into_input().expect("a side").material;
    assert_eq!(material(with.before).expect("the side brings it").name(), OWN);
    assert_eq!(material(with.after).expect("built in").name(), "Diamond");

    let without = variants_request(&st, &ctx, &pair(None));
    assert!(material(without.before).is_err());
    assert_eq!(material(without.after).expect("built in").name(), "Diamond");
    assert!(Arc::ptr_eq(&catalog, &RenderContext::custom_catalog(&ctx)));
}

#[test]
fn the_open_side_of_a_pair_is_the_design_of_the_moment() {
    use super::origins::{KeepGuard, SideDesign, VariantSide, variants_request};
    use crate::{bridge::render_thread::RenderContext, gui::editor::state::EditorState};
    use pleochroma_cut_core::{Edit, History};
    use pleochroma_editor::{EditorSession, compare_view::origins::CURRENT_DESIGN_LABEL};
    use std::sync::{Arc, Mutex};

    let session = EditorSession::with_history(round_brilliant(), History::new());
    let mut state = EditorState::fresh_from_session(session);
    let copy = state.design.clone();
    let fixed = || VariantSide::fixed(copy.clone(), "Trial 3".to_owned());
    let pairs = [
        [fixed(), VariantSide::open_design()],
        [VariantSide::open_design(), fixed()],
        [fixed(), fixed()],
    ];
    state
        .apply(Edit::SetPreformYOffset { y_offset: 0.1 })
        .expect("the offset applies");
    assert_ne!(state.design, copy);

    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    for pair in pairs {
        let request = variants_request(&state, &ctx, &pair);
        assert_eq!(request.origin, CompareOrigin::Variants);
        assert_eq!(request.guard, KeepGuard::ViewOnly);
        for (side, input) in pair.iter().zip([request.before, request.after]) {
            let input = input.into_input().expect("a side");
            let (design, label) = match side.design {
                SideDesign::Open => (&state.design, CURRENT_DESIGN_LABEL),
                SideDesign::Fixed(_) => (&copy, "Trial 3"),
            };
            assert_eq!(&input.design, design);
            assert_eq!(input.label, label);
        }
    }
}

#[test]
fn an_optimize_result_is_kept_only_while_it_is_the_pending_one() {
    use super::origins::{KeepGuard, guard_still_matches};
    use crate::gui::editor::{
        optimize_panel::tests::{fixture, outcome_of},
        state::EditorState,
    };
    use pleochroma_cut_core::{Edit, History};
    use pleochroma_editor::{EditorSession, ResultBasis};
    use std::sync::PoisonError;

    let session = EditorSession::with_history(round_brilliant(), History::new());
    let mut state = EditorState::fresh_from_session(session);
    let outcome = outcome_of(&fixture().2);
    let basis = ResultBasis::of(&state.session);
    let guard = KeepGuard::Optimize {
        outcome: Box::new(outcome.clone()),
        basis: basis.clone(),
    };
    let pending = state.pending_optimize.clone();
    let hold = |result| {
        *pending.lock().unwrap_or_else(PoisonError::into_inner) = result;
    };

    hold(Some((outcome.clone(), basis.clone())));
    assert!(guard_still_matches(&guard, &state), "nothing changed");
    let mut other = outcome.clone();
    other.after_score = 8.0;
    hold(Some((other, basis.clone())));
    assert!(!guard_still_matches(&guard, &state), "another outcome");
    hold(None);
    assert!(!guard_still_matches(&guard, &state), "nothing pending");

    hold(Some((outcome, basis)));
    state
        .apply(Edit::SetPreformYOffset { y_offset: 0.1 })
        .expect("the offset applies");
    assert!(!guard_still_matches(&guard, &state), "the design moved");
    assert!(state.undo().expect("the edit undoes").is_some());
    assert!(guard_still_matches(&guard, &state), "back where it was");
    assert!(!guard_still_matches(&KeepGuard::ViewOnly, &state));
}

/// A design with no scale-reference anchor at all: it cannot solve.
fn unsolvable_design() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "A".to_string(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design
}

fn input(design: Design, label: &str) -> SideInput {
    let material = resolve_side_material(&design, &[]);
    SideInput {
        physics_color: None,
        machine: pleochroma::optics::raytracer::surface::FacetingMachine::DEFAULT,
        design,
        label: label.to_string(),
        material,
    }
}

const START_POSE: CameraPose = CameraPose {
    roll: 0.0,
    yaw: 0.6,
    pitch: 0.45,
    distance: 2.4,
    pan: [0.0, 0.0],
};

/// The desktop's session takes the shared rules for every origin, with a symmetric and a
/// sized (asymmetric) pair: a bounded start pose, the front view on reset, bounded pitch and
/// zoom, and Keep only for a pending change with both sides solved.
#[test]
fn every_origin_gets_the_shared_pose_and_keep_rules() {
    let mut sized = round_brilliant();
    sized.girdle_diameter_mm = Some(10.87);
    let wild = CameraPose {
        pitch: 9.0,
        distance: 1.0e6,
        ..START_POSE
    };
    for (origin, keeps) in [
        (CompareOrigin::Retarget, true),
        (CompareOrigin::Optimize, true),
        (CompareOrigin::Snapshot, false),
        (CompareOrigin::Variants, false),
    ] {
        for after in [round_brilliant(), sized.clone()] {
            let session = build_session(
                input(round_brilliant(), "before"),
                input(after, "after"),
                origin,
                wild,
            );
            let (min, max) = orbit_distance_bounds(session.radius);
            assert!((session.pose.pitch - FACE_UP_PITCH).abs() < f32::EPSILON);
            assert!((session.pose.distance - max).abs() < 1e-3);
            assert_eq!(session.can_keep(), keeps, "{origin:?}");
            let front = default_pose(session.radius);
            assert!(front.yaw.abs() < f32::EPSILON && front.pitch.abs() < f32::EPSILON);
            assert!(front.distance >= min && front.distance <= max);
            assert!((zoom(front, 1.0e6, session.radius).distance - min).abs() < f32::EPSILON);
            assert!((orbit(front, 0.0, -1.0e4).pitch + FACE_UP_PITCH).abs() < f32::EPSILON);
        }
        let broken = build_session(
            input(round_brilliant(), "before"),
            input(unsolvable_design(), "after"),
            origin,
            START_POSE,
        );
        assert!(!broken.can_keep(), "nothing to keep blind: {origin:?}");
    }
}

#[test]
fn solid_renders_are_identical_for_identical_inputs_and_see_one_changed_tier() {
    let session = build_session(
        input(round_brilliant(), "before"),
        input(round_brilliant(), "same"),
        CompareOrigin::Retarget,
        START_POSE,
    );
    let changed = build_session(
        input(round_brilliant(), "before"),
        input(round_brilliant_steeper_crown(), "after"),
        CompareOrigin::Retarget,
        START_POSE,
    );
    let size = (64, 64);
    let render = |side: &super::session::CompareSide| {
        render_solid_rgba(&side.stone, side.preform_planes, START_POSE, size)
    };
    let before = render(both(&session).0);
    assert_eq!(before.len(), 64 * 64 * 4);
    assert_eq!(
        before,
        render(both(&session).1),
        "identical inputs, identical pixels"
    );
    assert_eq!(
        before,
        render(both(&changed).0),
        "rendering is deterministic"
    );
    assert_ne!(
        before,
        render(both(&changed).1),
        "one steeper crown tier must show up in the solid render"
    );
}

#[test]
fn real_solid_renders_give_an_overlay_that_sees_the_change() {
    let same = build_session(
        input(round_brilliant(), "a"),
        input(round_brilliant(), "b"),
        CompareOrigin::Retarget,
        START_POSE,
    );
    let size = (96, 96);
    let pick = |side: &super::session::CompareSide| {
        render_solid_pick(&side.stone, side.preform_planes, START_POSE, size)
    };
    let (before, after) = (pick(both(&same).0), pick(both(&same).1));
    assert!(before.iter().any(|&p| p != 0), "the stone covers pixels");
    let overlay = difference_overlay(&before, &after, None, size);
    assert_eq!(overlay.len(), 96 * 96 * 4);
    assert!(
        overlay
            .as_chunks::<4>()
            .0
            .iter()
            .map(<[u8; 4]>::as_slice)
            .all(|p| p != REMOVED_TINT && p != ADDED_TINT),
        "identical stones differ nowhere"
    );
    assert!(
        overlay
            .as_chunks::<4>()
            .0
            .iter()
            .map(<[u8; 4]>::as_slice)
            .any(|p| p == AFTER_OUTLINE),
        "the silhouette is outlined"
    );
    // A stone against nothing: everything it covers is added.
    let nothing = vec![0u32; before.len()];
    let added = difference_overlay(&nothing, &after, None, size);
    assert!(
        added
            .as_chunks::<4>()
            .0
            .iter()
            .map(<[u8; 4]>::as_slice)
            .any(|p| p == ADDED_TINT)
    );
    assert!(
        added
            .as_chunks::<4>()
            .0
            .iter()
            .map(<[u8; 4]>::as_slice)
            .all(|p| p != REMOVED_TINT)
    );
}

/// The picture and the figures of a side share one material decision. A design that names
/// nothing is rated as the built-in its schedule index matches; one that matches nothing is
/// refused for both, with no figures measured in a substituted material (figures that never
/// refuse would measure such a stone as a guessed species).
#[test]
fn a_side_with_no_usable_material_is_refused_for_the_picture_and_the_figures() {
    let named = round_brilliant();
    assert_eq!(
        resolve_side_material(&named, &[])
            .expect("Diamond resolves")
            .name(),
        "Diamond"
    );
    // Between two built-ins: refused, and the side carries the editor's sentence.
    let mut nameless = round_brilliant();
    nameless.material = MaterialSelection::none();
    nameless.meta.refractive_index = 2.05;
    let reason = resolve_side_material(&nameless, &[]).expect_err("no species matches 2.05");
    let session = build_session(
        input(nameless.clone(), "Nameless"),
        input(round_brilliant(), "Named"),
        CompareOrigin::Optimize,
        START_POSE,
    );
    assert_eq!(both(&session).0.material.as_ref().err(), Some(&reason));
    assert_eq!(SessionMetrics::measure(&session).strip(10).note, reason);
    // Near sapphire: rated as the sapphire the index matches, not as Diamond.
    nameless.meta.refractive_index = 1.76;
    let guessed = resolve_side_material(&nameless, &[]).expect("the index matches Sapphire");
    assert_eq!(guessed.name(), "Sapphire");
}

// ---- concave stones: Compare draws, traces and measures them with their tools ----

/// The concave fixture (`Design::concave_fixture`), and the same design with its concave
/// tiers cleared.
fn concave_design() -> Design {
    Design::concave_fixture()
}

fn concave_design_cleared() -> Design {
    let mut design = Design::concave_fixture();
    design.concave_tiers.clear();
    design
}

/// A pose from below the girdle, where the pavilion groove is in view.
fn below(session: &CompareSession) -> CameraPose {
    CameraPose {
        pitch: -0.9,
        ..session.pose
    }
}

#[test]
fn the_concave_stones_solid_render_differs_from_the_same_design_without_its_tiers() {
    let session = build_session(
        input(concave_design(), "concave"),
        input(concave_design_cleared(), "flat"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    // The flat planes are the same on both sides; only the tools differ.
    let (before, after) = both(&session);
    assert_eq!(before.stone.planes, after.stone.planes);
    assert_eq!(after.stone.tools.len(), 0);
    let size = (96, 96);
    let differs = [-0.9_f32, -0.5, 0.0].iter().any(|&pitch| {
        let pose = CameraPose {
            pitch,
            ..session.pose
        };
        let render = |side: &super::session::CompareSide| {
            render_solid_rgba(&side.stone, side.preform_planes, pose, size)
        };
        render(before) != render(after)
    });
    assert!(
        differs,
        "the groove or the dimple shows in the solid render"
    );
    // The session radius is still the stone's own: finite, positive, and no larger than the
    // flat stone's (tools only remove material).
    let carved = before.bounding_radius.expect("closes");
    let flat = after.bounding_radius.expect("closes");
    assert!(carved > 0.0 && carved <= flat + 1e-9, "{carved} vs {flat}");
}

// The traced-render, concave-figure and Ray-Traced tests live in a child module that shares
// the fixtures above.
mod build_cancel;
mod combined_scene;
mod traced_sides;

/// The header of the window file says that Escape is the Close button.
#[test]
fn escape_closes_the_compare_window_and_other_keys_do_not() {
    on_ui_thread(|| {
        let window = CompareWindow::new().expect("the compare window");
        let model = window.global::<CompareModel>();
        let closed = Calls::<()>::default();
        let sink = closed.sink();
        model.on_close(move || sink(()));
        let answered = Calls::<()>::default();
        let sink = answered.sink();
        model.on_keep(move || sink(()));
        let sink = answered.sink();
        model.on_discard(move || sink(()));
        model.set_keep_problem("".into());
        model.set_reference_available(true);
        pump(0);
        for (key, closes) in [("A", 0), ("Return", 0), ("Escape", 1)] {
            keys(&window, key);
            assert_eq!(closed.take().len(), closes, "{key}");
        }
        assert_eq!(answered.take(), [] as [(); 0]);
    });
}

#[test]
fn a_refusal_names_its_reason_or_none() {
    assert_eq!(Refusal::Told.reason(), None);
    assert_eq!(
        Refusal::Because("No reason.".to_owned()).reason(),
        Some("No reason.")
    );
    assert_eq!(
        Refusal::Failed("No window.".to_owned()).reason(),
        Some("No window.")
    );
}
