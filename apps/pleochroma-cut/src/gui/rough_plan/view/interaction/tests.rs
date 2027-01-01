use super::*;
use crate::gui::rough_plan::{
    axis::PickMode,
    host::close_planner_window,
    view::{
        axis_gizmo,
        picking::BoxTarget,
        scene::{FitScene, ModelScene, PiecePosition, Scene},
        test_planner::{frame_of, planner},
        tip,
    },
};
use pleochroma::geometry::stone_metrics::SolidMesh;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::rough_planner::view::camera::ToolClick;
use pleochroma_solid::raster::project_point;
use std::sync::Arc;

mod pointer_look;
mod view_keys;

const VIEW: (f32, f32) = (800.0, 600.0);

fn model_view(block: bool) -> ViewState {
    ViewState {
        view_size: VIEW,
        scene: Some(Arc::new(Scene::new(SceneKind::Model(Box::new(
            ModelScene {
                mesh: SolidMesh::default(),
                inclusions: SolidMesh::default(),
                base_facets: 6,
                cut_count: 1,
                half_extents: [0.6, 0.5, 0.4],
                block,
                cut_planes: Vec::new(),
            },
        ))))),
        ..ViewState::default()
    }
}

fn fit_view() -> ViewState {
    let fit = FitScene {
        info: vec![StoneInfo {
            title: "Barion".to_string(),
            carat: 0.62,
            position: Some(PiecePosition {
                slab: 2,
                bar: 1,
                piece: 3,
            }),
            note: String::new(),
        }],
        ..FitScene::default()
    };
    ViewState {
        view_size: VIEW,
        scene: Some(Arc::new(Scene::new(SceneKind::Fit(Box::new(fit))))),
        ..ViewState::default()
    }
}

/// The pixel 4 px below the middle of the Top-Front edge of the model view's box.
fn near_top_front_edge(view: &ViewState) -> (f32, f32) {
    let camera = camera_for(view.pose).expect("the test pose is a valid camera");
    let ends = BoxTarget::Edge(0).points([0.6, 0.5, 0.4]);
    let a = project_point(&camera, ends[0], 800, 600).expect("in front of the camera");
    let b = project_point(&camera, ends[1], 800, 600).expect("in front of the camera");
    (a.0.midpoint(b.0), a.1.midpoint(b.1) + 4.0)
}

fn context(picked: Picked) -> ClickContext {
    ClickContext {
        picked,
        editable: true,
        building: false,
        mode: ViewMode::Model,
        group_selected: false,
    }
}

/// A click on a stone selects its design. It is a new selection only when another row was
/// selected, which is when the lesson's goal is raised.
#[test]
fn a_click_on_a_stone_is_a_new_design_selection_only_on_another_row() {
    let fit = FitScene {
        stone_group: vec![1, 0],
        ..FitScene::default()
    };
    let view = ViewState {
        scene: Some(Arc::new(Scene::new(SceneKind::Fit(Box::new(fit))))),
        ..ViewState::default()
    };
    assert_eq!(stone_selection(&view, -1, 0), Some((1, true)));
    assert_eq!(stone_selection(&view, 1, 0), Some((1, false)));
    assert_eq!(stone_selection(&view, 1, 1), Some((0, true)));
    assert_eq!(stone_selection(&view, -1, 2), None, "no such stone");

    let building = ViewState {
        building: true,
        ..view
    };
    assert_eq!(stone_selection(&building, -1, 0), None);
}

/// A click on a stone or beside the stones leaves the design whose rule is being typed.
#[test]
fn a_click_in_the_picture_settles_the_rule_it_leaves() {
    use crate::gui::rough_plan::test_host;
    use pleochroma_cut_core::rough_plan::orientation::RuleChoice;

    on_ui_thread(|| {
        let (_main, host) = planner();
        test_host::sapphire(&host);
        test_host::axis(&host, 10.0, 0.0);
        test_host::layout(&host);
        let scene = Scene::new(SceneKind::Fit(Box::new(FitScene {
            stone_group: vec![1, 0],
            ..FitScene::default()
        })));
        host.session.borrow_mut().view.scene = Some(Arc::new(scene));
        let model = host.window.global::<RoughPlanModel>();
        let tolerance = |entry: i64| {
            let session = host.session.borrow();
            let RuleChoice::Set(rule) = session.history.overrides.designs[&entry].choice else {
                panic!("design {entry} has a rule of its own");
            };
            rule.tolerance_deg
        };
        model.invoke_rule_edit(1, 0, "2".into());

        model.set_design_rule_tolerance("5".into());
        select_stone(&host, 0);
        assert!((tolerance(1) - 5.0).abs() < 1e-9);
        assert_eq!(model.get_selected_group(), 1);

        model.invoke_rule_edit(2, 0, "2".into());
        model.set_design_rule_tolerance("7".into());
        clear_group(&host);
        assert!((tolerance(2) - 7.0).abs() < 1e-9);
        assert_eq!(model.get_selected_group(), -1);

        model.invoke_select_group(0, 0);
        model.set_design_rule_tolerance("abc".into());
        select_stone(&host, 0);
        clear_group(&host);
        assert_eq!(model.get_selected_group(), 0);
        assert_eq!(model.get_design_rule_tolerance().as_str(), "abc");
        assert_eq!(model.get_refused_field().as_str(), "design-tolerance");
        close_planner_window();
    });
}

#[test]
fn a_missed_click_shows_its_note_and_keeps_the_pick() {
    const MISSED: &str = "The click missed the rough. Click on the rough itself.";
    on_ui_thread(|| {
        let (_main, host) = planner();
        let model = host.window.global::<RoughPlanModel>();
        let note = || (model.get_axis_note().to_string(), model.get_axis_note_level());
        assert!(!axis_gizmo::click(&host, 4.0, 4.0), "no pick waits");

        model.invoke_axis_pick_start(2);
        assert!(axis_gizmo::click(&host, 4.0, 4.0));
        assert_eq!(model.get_axis_pick(), 2);
        assert_eq!(note(), (MISSED.to_owned(), 2));

        assert!(axis_gizmo::click(&host, 400.0, 300.0));
        assert_eq!(model.get_axis_pick(), 3);
        assert_eq!(note(), ("Click the second end of the edge.".to_owned(), 0));

        assert!(axis_gizmo::click(&host, 400.0, 300.0));
        assert_eq!(model.get_axis_pick(), 3);
        let same = "The two ends are the same point. Click another point.";
        assert_eq!(note(), (same.to_owned(), 2));

        model.set_running(true);
        assert!(axis_gizmo::click(&host, 4.0, 4.0));
        assert_eq!(model.get_axis_pick(), 3);
        assert_eq!(note(), (same.to_owned(), 2));
        close_planner_window();
    });
}

#[test]
fn a_click_on_the_box_asks_for_its_cut_unless_the_planner_runs() {
    let edge = BoxTarget::Edge(3);
    assert_eq!(
        click_action(&context(Picked::Box(edge))),
        ClickAction::AddBoxCut(edge)
    );
    assert_eq!(
        click_action(&context(Picked::Facet(4))),
        ClickAction::AddFaceCut(4)
    );
    for picked in [Picked::Box(edge), Picked::Facet(4)] {
        let running = ClickContext {
            editable: false,
            ..context(picked)
        };
        assert_eq!(click_action(&running), ClickAction::Nothing, "{picked:?}");
    }
}

#[test]
fn selecting_clicks_work_while_a_plan_runs() {
    let busy = ClickContext {
        editable: false,
        ..context(Picked::Cut(2))
    };
    assert_eq!(click_action(&busy), ClickAction::SelectCut(2));
    let busy_stone = ClickContext {
        picked: Picked::Stone(7),
        ..busy
    };
    assert_eq!(click_action(&busy_stone), ClickAction::SelectStone(7));
}

#[test]
fn nothing_is_clicked_while_a_result_is_being_built() {
    for picked in [
        Picked::Box(BoxTarget::Corner(1)),
        Picked::Facet(2),
        Picked::Cut(0),
        Picked::Stone(3),
        Picked::Nothing,
    ] {
        let building = ClickContext {
            building: true,
            mode: ViewMode::Result,
            group_selected: true,
            ..context(picked)
        };
        assert_eq!(click_action(&building), ClickAction::Nothing, "{picked:?}");
    }
}

#[test]
fn a_click_on_nothing_clears_the_outline_only_in_a_result_with_one() {
    let mut nothing = context(Picked::Nothing);
    assert_eq!(click_action(&nothing), ClickAction::Nothing);
    nothing.mode = ViewMode::Result;
    assert_eq!(click_action(&nothing), ClickAction::Nothing);
    nothing.group_selected = true;
    assert_eq!(click_action(&nothing), ClickAction::ClearGroup);
    nothing.mode = ViewMode::Model;
    assert_eq!(click_action(&nothing), ClickAction::Nothing);
}

#[test]
fn nothing_is_picked_without_a_scene() {
    let view = ViewState {
        view_size: VIEW,
        ..ViewState::default()
    };
    assert_eq!(pick_at(&view, (400.0, 300.0), false), Picked::Nothing);
    assert_eq!(pick_at(&view, (400.0, 300.0), true), Picked::Nothing);
}

#[test]
fn the_edge_under_the_pointer_is_picked_on_a_block() {
    let view = model_view(true);
    let cursor = near_top_front_edge(&view);
    assert_eq!(
        pick_at(&view, cursor, false),
        Picked::Box(BoxTarget::Edge(0))
    );
    // Far from the box nothing is picked.
    assert_eq!(pick_at(&view, (3.0, 3.0), false), Picked::Nothing);
}

#[test]
fn a_cut_away_edge_is_not_picked() {
    // A plane y <= 0.3 takes the whole Top-Front edge (at y = 0.5) away.
    let mut view = model_view(true);
    let cursor = near_top_front_edge(&view);
    let Some(scene) = view.scene.take() else {
        panic!("a scene");
    };
    let Ok(mut scene) = Arc::try_unwrap(scene) else {
        panic!("the only owner");
    };
    let SceneKind::Model(model) = &mut scene.kind else {
        panic!("a model scene");
    };
    model.cut_planes = vec![(glam::Vec3::Y, 0.3)];
    view.scene = Some(Arc::new(scene));
    assert_ne!(
        pick_at(&view, cursor, false),
        Picked::Box(BoxTarget::Edge(0)),
        "the edge no longer exists"
    );
}

#[test]
fn other_bases_offer_no_edges_and_the_face_mode_looks_for_facets_only() {
    let cylinder = model_view(false);
    let cursor = near_top_front_edge(&cylinder);
    assert_eq!(pick_at(&cylinder, cursor, false), Picked::Nothing);
    // Armed, the box edges are not offered either (a facet is wanted); without a
    // rendered frame to read a facet from, nothing is under the pointer.
    let block = model_view(true);
    assert_eq!(pick_at(&block, cursor, true), Picked::Nothing);
}

#[test]
fn a_result_scene_picks_stones_from_the_frame_only() {
    let view = fit_view();
    assert_eq!(pick_at(&view, (400.0, 300.0), false), Picked::Nothing);
}

#[test]
fn a_result_scene_offers_no_stones_while_another_result_is_built() {
    let mut view = fit_view();
    assert!(view.fit_pickable());
    view.begin_build(1, crate::gui::rough_plan::view::pictures::Picture::marked(1));
    assert!(!view.fit_pickable());
    assert_eq!(pick_at(&view, (400.0, 300.0), false), Picked::Nothing);
    // The model scene is not affected by a build under way.
    let mut model = model_view(true);
    model.begin_build(1, crate::gui::rough_plan::view::pictures::Picture::marked(1));
    let cursor = near_top_front_edge(&model);
    assert_eq!(
        pick_at(&model, cursor, false),
        Picked::Box(BoxTarget::Edge(0))
    );
}

#[test]
fn the_hover_mark_and_the_hint_follow_what_is_picked() {
    let model = model_view(true);
    assert_eq!(
        describe(&model, Picked::Nothing),
        (Hover::None, String::new())
    );
    let edge = BoxTarget::Edge(0);
    assert_eq!(
        describe(&model, Picked::Box(edge)),
        (Hover::Box(edge), "Click to cut edge Top-Front".to_string())
    );
    assert_eq!(
        describe(&model, Picked::Facet(4)),
        (Hover::Facet(4), FACE_HINT.to_string())
    );
    assert_eq!(
        describe(&model, Picked::Cut(2)),
        (Hover::None, "Click to select cut 3".to_string()),
        "rows are numbered from 1"
    );
}

#[test]
fn a_stone_hint_names_design_weight_and_position_in_the_cut_plan() {
    let view = fit_view();
    assert_eq!(
        describe(&view, Picked::Stone(0)),
        (
            Hover::None,
            "Barion \u{00B7} 0.62 ct \u{00B7} slab 2, bar 1, piece 3".to_string()
        )
    );
    // A stone the scene has no info for gets no hint, and a model scene has none.
    assert_eq!(describe(&view, Picked::Stone(9)).1, "");
    assert_eq!(describe(&model_view(true), Picked::Stone(0)).1, "");
}

#[test]
fn the_click_after_a_press_on_a_handle_is_taken() {
    assert!(!click_taken_by_press(&ViewState::default()));
    let pressed = ViewState {
        press_on_handle: true,
        ..ViewState::default()
    };
    assert!(click_taken_by_press(&pressed));
}

/// Puts a frame newer than any before on screen, its pick buffer holding `entry` everywhere.
/// Setting a planner up has used frame numbers already.
fn show_next_frame(view: &mut ViewState, entry: u32) {
    let scene = view.scene.clone().expect("a scene");
    view.generation += 1;
    let meta = frame_of(&scene, view.pose, view.view_size, entry);
    assert!(view.accept_frame(view.generation, meta));
}

/// Puts a frame on screen whose pick buffer names facet 3 everywhere, and arms Face from View.
fn face_mode(host: &Rc<Host>) {
    {
        let mut session = host.session.borrow_mut();
        show_next_frame(&mut session.view, 4);
    }
    host.window
        .global::<RoughPlanModel>()
        .set_face_from_view_armed(true);
}

/// A press and release at `at`, with the pointer resting there.
fn press_at(host: &Rc<Host>, at: (f32, f32)) {
    drag_begin(host, at.0, at.1);
}

#[test]
fn a_click_on_the_axis_handle_queues_no_cut() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        let tip = axis_gizmo::handle_at(&host).expect("the handle is in the picture");
        face_mode(&host);

        press_at(&host, tip);
        drag_end(&host);
        click(&host, tip.0, tip.1);
        {
            let session = host.session.borrow();
            assert!(session.view.press_on_handle);
            assert!(!session.view.adds.is_pending());
            assert_eq!(session.history.model.cuts, [] as [pleochroma_cut_core::rough_plan::RoughCut; 0]);
        }
        assert!(
            host.window
                .global::<RoughPlanModel>()
                .get_face_from_view_armed()
        );

        press_at(&host, (40.0, 40.0));
        drag_end(&host);
        click(&host, 40.0, 40.0);
        assert!(!host.session.borrow().view.press_on_handle);
        assert!(host.session.borrow().view.adds.is_pending());
        close_planner_window();
    });
    on_ui_thread(|| {
        let (_main, host) = planner();
        face_mode(&host);
        host.window
            .global::<RoughPlanModel>()
            .invoke_view_click(40.0, 40.0);
        assert!(host.session.borrow().view.adds.is_pending());
        close_planner_window();
    });
}

#[test]
fn a_short_drag_on_the_handle_is_one_step() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        let tip = axis_gizmo::handle_at(&host).expect("the handle is in the picture");
        face_mode(&host);
        let before = host.session.borrow().history.model.orientation;

        press_at(&host, tip);
        orbit(&host, 2.0, 0.0);
        drag_end(&host);
        click(&host, tip.0 + 2.0, tip.1);
        assert_ne!(host.session.borrow().history.model.orientation, before);
        assert!(!host.session.borrow().view.adds.is_pending());

        host.window.global::<RoughPlanModel>().invoke_undo_shape();
        let session = host.session.borrow();
        assert_eq!(session.history.model.orientation, before);
        assert_eq!(session.history.model.cuts, [] as [pleochroma_cut_core::rough_plan::RoughCut; 0]);
        drop(session);
        close_planner_window();
    });
}

#[test]
fn an_uncut_face_is_a_surface_and_the_background_is_nothing() {
    // A frame whose pick buffer holds `entry` everywhere: a facet plus 1, 0 is the background.
    for (entry, armed, expected) in [
        (4, false, Picked::Surface),
        (7, false, Picked::Cut(0)),
        (0, false, Picked::Nothing),
        (4, true, Picked::Facet(3)),
        (0, true, Picked::Nothing),
    ] {
        let mut view = model_view(false);
        let scene = view.scene.clone().expect("a scene");
        assert!(view.accept_frame(1, frame_of(&scene, view.pose, VIEW, entry)));
        assert_eq!(
            pick_at(&view, (400.0, 300.0), armed),
            expected,
            "entry {entry}, armed {armed}"
        );
    }
    let view = model_view(false);
    assert_eq!(
        describe(&view, Picked::Surface),
        (Hover::None, String::new())
    );
    assert!(tip::tip_for(&view, &[], Picked::Surface, "").is_none());
}

#[test]
fn a_double_click_of_a_tool_or_during_a_build_is_spent() {
    let mut view = ViewState::default();
    assert!(!double_click_is_spent(&view, (5.0, 5.0), 0.0));
    view.tool_click.note((5.0, 5.0), 0.0);
    assert!(double_click_is_spent(&view, (6.0, 5.0), 200.0));
    assert!(!double_click_is_spent(&view, (6.0, 5.0), 600.0), "too late");
    assert!(!double_click_is_spent(&view, (40.0, 5.0), 200.0), "elsewhere");
    let building = ViewState {
        building: true,
        ..ViewState::default()
    };
    assert!(double_click_is_spent(&building, (5.0, 5.0), 0.0));
}

/// Puts a frame on screen whose pick buffer holds `entry` everywhere.
fn show_entry(host: &Rc<Host>, entry: u32) {
    show_next_frame(&mut host.session.borrow_mut().view, entry);
}

/// The camera of the planner's view.
fn pose_of(host: &Rc<Host>) -> CameraPose {
    host.session.borrow().view.pose
}

/// Notes a tool's click at `at` that no clock reading can follow by the interval.
fn note_tool_click_ahead(host: &Rc<Host>, at: (f32, f32)) {
    host.session
        .borrow_mut()
        .view
        .tool_click
        .note(at, f64::MAX);
}

/// The middle of the Top-Front edge of the planner's rough, on screen.
fn top_front_edge(host: &Rc<Host>) -> (f32, f32) {
    let session = host.session.borrow();
    let view = &session.view;
    let Some(SceneKind::Model(model)) = view.scene.as_deref().map(|scene| &scene.kind) else {
        panic!("a model scene");
    };
    let camera = camera_for(view.pose).expect("the test pose is a valid camera");
    let ends = BoxTarget::Edge(0).points(model.half_extents);
    let a = project_point(&camera, ends[0], 800, 600).expect("in front of the camera");
    let b = project_point(&camera, ends[1], 800, 600).expect("in front of the camera");
    (a.0.midpoint(b.0), a.1.midpoint(b.1))
}

#[test]
fn a_pick_that_used_the_first_click_keeps_the_second_and_the_camera() {
    // An axis pick on the top face, beside the handle.
    on_ui_thread(|| {
        let (_main, host) = planner();
        host.session.borrow_mut().axis.pick = PickMode::Face;
        let pose = pose_of(&host);
        click(&host, 430.0, 330.0);
        assert_ne!(host.session.borrow().view.tool_click, ToolClick::default());
        assert!(matches!(host.session.borrow().axis.pick, PickMode::Off));
        note_tool_click_ahead(&host, (430.0, 330.0));
        click(&host, 430.0, 330.0);
        note_tool_click_ahead(&host, (430.0, 330.0));
        double_click(&host, 430.0, 330.0);
        {
            let session = host.session.borrow();
            assert_eq!(session.history.model.cuts, [] as [pleochroma_cut_core::rough_plan::RoughCut; 0]);
            assert!(!session.view.adds.is_pending());
        }
        assert_eq!(pose_of(&host), pose);
        close_planner_window();
    });
    // A face is not empty space.
    on_ui_thread(|| {
        let (_main, host) = planner();
        show_entry(&host, 4);
        let pose = pose_of(&host);
        double_click(&host, 400.0, 300.0);
        assert_eq!(pose_of(&host), pose);
        close_planner_window();
    });
    // The background is.
    on_ui_thread(|| {
        let (_main, host) = planner();
        show_entry(&host, 0);
        double_click(&host, 3.0, 3.0);
        assert_eq!(pose_of(&host), reset_pose(800.0 / 600.0));
        close_planner_window();
    });
}

#[test]
fn a_double_click_on_an_edge_cuts_and_a_click_on_the_handle_is_noted() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        let edge = top_front_edge(&host);
        let pose = pose_of(&host);
        click(&host, edge.0, edge.1);
        double_click(&host, edge.0, edge.1);
        {
            let session = host.session.borrow();
            assert_eq!(session.history.model.cuts.len(), 1);
            assert!(!session.view.adds.is_pending());
        }
        assert_eq!(pose_of(&host), pose);
        close_planner_window();
    });
    on_ui_thread(|| {
        let (_main, host) = planner();
        show_entry(&host, 4);
        let tip = axis_gizmo::handle_at(&host).expect("the handle is in the picture");
        let model = host.window.global::<RoughPlanModel>();
        model.invoke_view_drag_begin(tip.0, tip.1);
        model.invoke_view_drag_end();
        click(&host, tip.0, tip.1);
        assert_ne!(host.session.borrow().view.tool_click, ToolClick::default());
        close_planner_window();
    });
}

#[test]
fn only_one_tool_takes_a_press() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        let tip = axis_gizmo::handle_at(&host).expect("the handle is in the picture");
        assert!(
            (tip.0 - 400.0).abs() <= 1.0 && (tip.1 - 300.0).abs() <= 1.0,
            "{tip:?}"
        );

        host.session.borrow_mut().axis.pick = PickMode::Face;
        assert_eq!(axis_gizmo::handle_at(&host), None, "a pick waits");
        host.session.borrow_mut().axis.pick = PickMode::Off;

        let axis = host.session.borrow_mut().history.model.orientation.take();
        assert_eq!(axis_gizmo::handle_at(&host), None, "no axis");
        host.session.borrow_mut().history.model.orientation = axis;

        let scene = host
            .session
            .borrow_mut()
            .view
            .scene
            .replace(Arc::new(Scene::new(SceneKind::Fit(Box::default()))));
        assert_eq!(axis_gizmo::handle_at(&host), None, "a layout is shown");
        host.session.borrow_mut().view.scene = scene;

        host.session.borrow_mut().view.view_size = (0.0, 0.0);
        assert_eq!(axis_gizmo::handle_at(&host), None, "no size");
        host.session.borrow_mut().view.view_size = VIEW;

        host.window.global::<RoughPlanModel>().set_running(true);
        let before = host.session.borrow().history.model.orientation;
        let pose = host.session.borrow().view.pose;
        press_at(&host, tip);
        orbit(&host, 30.0, 0.0);
        assert!(host.session.borrow().view.press_on_handle);
        assert_eq!(host.session.borrow().history.model.orientation, before);
        assert_ne!(host.session.borrow().view.pose, pose, "the camera turned");
        drag_end(&host);
        close_planner_window();
    });
    assert!(press_owner(true, || panic!("the axis is not asked")));
    assert!(press_owner(false, || true));
    assert!(!press_owner(false, || false));
}
