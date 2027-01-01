use super::{
    render::{Pixels, RenderedFrame},
    state::ModelPicture,
    test_planner::{frame_of, planner, rough_scene},
    *,
};
use crate::{
    MainWindow, MessageModel, RoughPlanResult,
    gui::rough_plan::{
        editor_link::tests::memory_db,
        host::{close_planner_window, host_for_test},
    },
    harness_support::refuse_next_thread,
};
use pleochroma_cut_core::{
    crystal_axis::CrystalOrientation,
    rough_plan::{
        DesignPlacement, RoughBase, RoughCut,
        orientation::StoneChoice,
        readout::centred_mesh,
        saved::fixtures::{exact_fit_layout_in, plain_block, sample_layout_in},
    },
};
use slint::Model as _;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::rough_planner::view::scene::SceneKind;
use pleochroma_rules::{SourceText, flat, module_doc};
use std::collections::{BTreeMap, BTreeSet};

mod pick;

const WORKING: &str = "The axis angle is being worked out.";
const ALONG: &str = "Axis 0\u{b0} from the table normal";
const NONE: &str = "The axis angle is not available.";

/// A planner whose one layout, a stone of design 1, is selected.
struct RowsBench {
    _main: MainWindow,
    host: Rc<Host>,
}

impl RowsBench {
    fn new() -> Self {
        let (main, host) = host_for_test(&memory_db());
        {
            let mut session = host.session.borrow_mut();
            let mut rough = plain_block();
            rough.orientation = Some(CrystalOrientation::from_angles(0.0, 0.0, None));
            session.run.shown.material_name = "Sapphire".to_owned();
            session.run.shown.plan_model = Some(rough);
            session.run.shown.layouts = vec![exact_fit_layout_in(&plain_block())];
        }
        host.window
            .global::<RoughPlanModel>()
            .set_selected_result(0);
        Self { _main: main, host }
    }

    /// The angle text of the first stone row.
    fn angle(&self) -> String {
        self.host
            .stone_rows
            .row_data(0)
            .map_or_default(|row| row.angle_text.to_string())
    }

    fn epoch(&self) -> u64 {
        self.host.session.borrow().view.plan.epoch
    }

    fn begin(&self) -> u64 {
        self.host
            .session
            .borrow_mut()
            .view
            .begin_build(0, Picture::marked(0))
    }

    fn new_list(&self) {
        self.host.session.borrow_mut().view.results_replaced(0);
        axis::push_stone_rows(&self.host);
    }

    fn building(&self) -> bool {
        self.host.session.borrow().view.building
    }

    fn shows(&self, scene: &Arc<Scene>) -> bool {
        let session = self.host.session.borrow();
        session
            .view
            .scene
            .as_ref()
            .is_some_and(|shown| Arc::ptr_eq(shown, scene))
    }

    /// A scene answer that found the design of the stone.
    fn found() -> BuiltFit {
        BuiltFit {
            scene: Arc::new(Scene::new(SceneKind::Fit(Box::default()))),
            placements: BTreeMap::from([(1, Some(DesignPlacement::IDENTITY))]),
            axes: None,
        }
    }
}

/// A chosen layout has its rows at once; the angle comes with the scene, also with a scene that
/// is too old; a failure is said; an answer for another list is not taken.
#[test]
fn the_scene_answer_fills_the_stone_rows() {
    on_ui_thread(|| {
        let bench = RowsBench::new();
        let host = &bench.host;

        // Nothing has been read yet.
        axis::push_stone_rows(host);
        assert_eq!(host.stone_rows.row_count(), 1);
        assert_eq!(bench.angle(), WORKING);

        // The scene lands.
        let ticket = bench.begin();
        let built = RowsBench::found();
        let scene = Arc::clone(&built.scene);
        scene_ready(host, ticket, bench.epoch(), built);
        assert_eq!(bench.angle(), ALONG);
        assert!(bench.shows(&scene));
        assert_eq!(host.window.global::<RoughPlanModel>().get_view_mode(), 1);

        // An older build fails, then the newest one.
        bench.new_list();
        assert_eq!(bench.angle(), WORKING);
        let old = bench.begin();
        let newest = bench.begin();
        scene_failed(host, old);
        assert_eq!(bench.angle(), WORKING);
        assert!(bench.building());
        scene_failed(host, newest);
        assert_eq!(bench.angle(), NONE);
        assert!(!bench.building());

        // A later build succeeds.
        let ticket = bench.begin();
        scene_ready(host, ticket, bench.epoch(), RowsBench::found());
        assert_eq!(bench.angle(), ALONG);

        // A scene that is too old still brings its placements.
        bench.new_list();
        let old = bench.begin();
        let _newest = bench.begin();
        let late = RowsBench::found();
        let late_scene = Arc::clone(&late.scene);
        scene_ready(host, old, bench.epoch(), late);
        assert_eq!(bench.angle(), ALONG);
        assert!(!bench.shows(&late_scene) && bench.building());

        // The placements of the list before are not taken.
        let before = bench.epoch();
        bench.new_list();
        let ticket = bench.begin();
        scene_ready(host, ticket, before, RowsBench::found());
        assert_eq!(bench.angle(), WORKING);
        assert!(!bench.building());

        // The drawing fails, and then once more with nothing being built.
        bench.begin();
        draw_failed(host);
        assert_eq!(bench.angle(), NONE);
        draw_failed(host);
        assert_eq!(bench.angle(), NONE);

        close_planner_window();
    });
}

#[test]
fn the_chip_stays_off_while_a_stone_is_turned() {
    on_ui_thread(|| {
        let bench = RowsBench::new();
        let host = &bench.host;
        let model = host.window.global::<RoughPlanModel>();
        host.session.borrow_mut().view.rough_mesh = Some(Arc::new(RoughMesh::new(plain_block())));

        show_fit_with(host, 0, true);
        assert!(model.get_view_busy());
        let ticket = host.session.borrow().view.build_ticket;
        scene_ready(host, ticket, bench.epoch(), RowsBench::found());
        assert!(!model.get_view_busy());
        assert_eq!(model.get_view_mode(), 1);

        show_fit_with(host, 0, false);
        assert!(!model.get_view_busy());
        assert!(bench.building());
        close_planner_window();
    });
}

/// A planner on the plain block with `layouts` sample layouts planned in it, the first one
/// selected, and the rough mesh the scenes and thumbnails share.
fn planned(layouts: usize) -> (MainWindow, Rc<Host>) {
    let (main, host) = host_for_test(&memory_db());
    {
        let mut session = host.session.borrow_mut();
        let layout = sample_layout_in(&plain_block());
        session.run.shown.base = vec![layout.clone(); layouts];
        session.run.shown.layouts = vec![layout; layouts];
        session.run.shown.plan_model = Some(plain_block());
        session.view.rough_mesh = Some(Arc::new(RoughMesh::new(plain_block())));
    }
    host.window
        .global::<RoughPlanModel>()
        .set_selected_result(0);
    (main, host)
}

/// The scene of the build under way arrives.
fn land_scene(host: &Rc<Host>) {
    let (ticket, epoch) = {
        let session = host.session.borrow();
        (session.view.build_ticket, session.view.plan.epoch)
    };
    scene_ready(host, ticket, epoch, RowsBench::found());
}

fn ticket(host: &Rc<Host>) -> u64 {
    host.session.borrow().view.build_ticket
}

fn generation(host: &Rc<Host>) -> u64 {
    host.session.borrow().view.thumbnails.generation()
}

fn pending(host: &Rc<Host>) -> bool {
    host.session
        .borrow()
        .view
        .thumbnails
        .due()
        .next()
        .is_some()
}

fn scene_on_screen(host: &Rc<Host>) -> Option<Arc<Scene>> {
    host.session.borrow().view.scene.clone()
}

#[test]
fn a_typed_reason_starts_no_build() {
    on_ui_thread(|| {
        let (_main, host) = planned(1);
        let model = host.window.global::<RoughPlanModel>();
        show_fit(&host, 0);
        start_thumbnails(&host);
        land_scene(&host);
        thumbnail_ready(&host, generation(&host), 0, Pixels::new(2, 2));
        assert!(!pending(&host));
        let built = ticket(&host);

        model.invoke_stone_action(0, 4, "flaw".into());
        assert_eq!(ticket(&host), built);
        assert!(!pending(&host));

        model.invoke_stone_action(0, 0, "1".into());
        assert_eq!(ticket(&host), built + 1);
        assert!(pending(&host));

        let batch = generation(&host);
        redraw_changed(&host);
        assert_eq!(ticket(&host), built + 1);
        assert_eq!(generation(&host), batch);

        model.set_selected_result(-1);
        redraw_changed(&host);
        assert_eq!(ticket(&host), built + 1);

        thumbnails_failed(&host, batch);
        assert!(!pending(&host));
        close_planner_window();
    });
}

#[test]
fn an_undone_pose_puts_the_kept_scene_back() {
    on_ui_thread(|| {
        let (_main, host) = planned(2);
        let model = host.window.global::<RoughPlanModel>();
        host.result_rows
            .set_vec(vec![RoughPlanResult::default(); 2]);

        // Both thumbnails are due, then drawn one by one.
        start_thumbnails(&host);
        let batch = generation(&host);
        thumbnail_ready(&host, batch, 0, Pixels::new(2, 2));
        assert!(pending(&host));
        thumbnail_ready(&host, batch, 1, Pixels::new(2, 2));
        assert!(!pending(&host));
        assert!(host.result_rows.row_data(0).is_some_and(|row| row.has_thumbnail));

        show_fit(&host, 0);
        land_scene(&host);
        let first = scene_on_screen(&host).expect("a scene");
        model.invoke_select_result(1);
        land_scene(&host);
        let built = ticket(&host);
        model.invoke_select_result(0);
        assert_eq!(ticket(&host), built);
        assert!(scene_on_screen(&host).is_some_and(|scene| Arc::ptr_eq(&scene, &first)));
        assert_eq!(model.get_view_mode(), 1);

        // A pose is drawn anew; taken back before the new scene lands, the kept one of the
        // layout is the right one again, without a build.
        model.invoke_stone_action(0, 0, "1".into());
        let built = ticket(&host);
        assert!(host.session.borrow_mut().history.edit_overrides(|overrides| {
            overrides.set_stone_choice(0, 0, StoneChoice::default());
        }));
        redraw_changed(&host);
        assert_eq!(ticket(&host), built);
        assert!(scene_on_screen(&host).is_some_and(|scene| Arc::ptr_eq(&scene, &first)));
        assert_eq!(model.get_view_mode(), 1);

        // Without a rough mesh nothing is drawn, and an old answer changes no row.
        host.session.borrow_mut().view.rough_mesh = None;
        start_thumbnails(&host);
        assert!(!pending(&host));
        let row = host.result_rows.row_data(0).expect("a row");
        thumbnail_ready(&host, 0, 0, Pixels::new(3, 3));
        assert_eq!(
            host.result_rows.row_data(0).map(|row| row.thumbnail.size()),
            Some(row.thumbnail.size())
        );
        close_planner_window();

        // A refused thread leaves nothing waiting.
        let (_main, host) = planned(2);
        let fault = refuse_next_thread("rough-view-thumbnails");
        start_thumbnails(&host);
        assert!(fault.reached());
        assert!(!pending(&host));
        close_planner_window();
    });
}

/// Whether any pixel of the view's picture is the color of the rough's axis.
fn axis_pixels(host: &Rc<Host>) -> bool {
    let image = host.window.global::<RoughPlanModel>().get_view_image();
    let pixels = image.to_rgba8().expect("a picture");
    pixels
        .as_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[..3] == [56, 189, 248])
}

#[test]
fn the_handle_of_the_rough_is_never_drawn_over_a_layout() {
    on_ui_thread(|| {
        let (_main, host) = planner();
        let (scene, pose, area, first) = {
            let mut session = host.session.borrow_mut();
            session.view.pose = renderer::reset_pose(800.0 / 600.0);
            (
                session.view.scene.clone().expect("the rough"),
                session.view.pose,
                session.view.view_size,
                session.view.applied + 1,
            )
        };
        let frame = |generation: u64, of_rough: bool| RenderedFrame {
            generation,
            pixels: Pixels::new(64, 48),
            meta: frame_of(&scene, pose, area, 0),
            of_rough,
        };
        frame_ready(&host, frame(first, false));
        assert!(!axis_pixels(&host), "a frame of a layout gets no handle");
        frame_ready(&host, frame(first + 1, true));
        assert!(axis_pixels(&host), "a frame of the rough gets it");
        host.session.borrow_mut().view.put_on_screen(
            Some(Arc::new(Scene::new(SceneKind::Fit(Box::default())))),
            None,
        );
        frame_ready(&host, frame(first + 2, true));
        assert!(!axis_pixels(&host), "the layout is shown now");
        close_planner_window();
    });
}

/// A block rough of width `x_mm`.
fn rough(x_mm: f64) -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        Vec::new(),
    )
}

/// A planner whose kept and shown scene is that of rough A, while the rough being edited is B
/// with its mesh stored.
fn edited_rough() -> (MainWindow, Rc<Host>) {
    let (main, host) = host_for_test(&memory_db());
    ComponentHandle::show(&host.window).expect("the planner shows");
    {
        let mut guard = host.session.borrow_mut();
        let session = &mut *guard;
        let scene = rough_scene(&rough(10.0));
        session.view.model_scene = Some(ModelPicture {
            model: rough(10.0),
            scene: Arc::clone(&scene),
        });
        session.view.put_on_screen(Some(scene), None);
        session.history.model = rough(11.0);
        session.model_mesh = Some(Arc::new(centred_mesh(&rough(11.0)).expect("a valid block")));
    }
    (main, host)
}

fn told(host: &Rc<Host>) -> String {
    host.window.global::<MessageModel>().get_text().to_string()
}

fn model_ticket(host: &Rc<Host>) -> u64 {
    host.session.borrow().view.model_ticket
}

#[test]
fn a_failed_picture_of_the_rough_empties_the_view_and_is_asked_for_again() {
    on_ui_thread(|| {
        let (_main, host) = edited_rough();
        let kept = scene_on_screen(&host).expect("a scene");
        model_changed(&host);
        assert!(scene_on_screen(&host).is_some_and(|scene| Arc::ptr_eq(&scene, &kept)));
        let asked = model_ticket(&host);
        model_scene_failed(&host, asked - 1);
        assert!(scene_on_screen(&host).is_some());
        model_scene_failed(&host, asked);
        assert!(scene_on_screen(&host).is_none());
        let image = host.window.global::<RoughPlanModel>().get_view_image();
        assert_eq!(image.size().width, 0);
        model_changed(&host);
        assert!(model_ticket(&host) > asked);

        // With a layout selected its scene stays.
        {
            let mut session = host.session.borrow_mut();
            session.run.shown.layouts = vec![sample_layout_in(&rough(11.0))];
            session.run.shown.plan_model = Some(rough(11.0));
            session.view.put_on_screen(
                Some(Arc::new(Scene::new(SceneKind::Fit(Box::default())))),
                None,
            );
        }
        host.window
            .global::<RoughPlanModel>()
            .set_selected_result(0);
        let fit = scene_on_screen(&host).expect("a scene");
        model_scene_failed(&host, model_ticket(&host));
        model_changed(&host);
        model_scene_failed(&host, model_ticket(&host));
        assert!(scene_on_screen(&host).is_some_and(|scene| Arc::ptr_eq(&scene, &fit)));
        close_planner_window();

        // Without the threads the view is empty and the planner says so.
        let (_main, host) = edited_rough();
        host.session.borrow_mut().view.runtime = None;
        model_changed(&host);
        assert!(scene_on_screen(&host).is_none());
        assert_eq!(told(&host), Undrawn::RoughScene.sentence());
        close_planner_window();

        // Without a mesh it is empty and nothing is told.
        let (_main, host) = edited_rough();
        host.session.borrow_mut().model_mesh = None;
        model_changed(&host);
        assert!(scene_on_screen(&host).is_none());
        assert_eq!(told(&host), "");
        close_planner_window();
    });
}

#[test]
fn an_undrawn_picture_is_named_by_its_kind() {
    assert_eq!(
        Undrawn::LayoutScene.sentence(),
        "Could not draw this layout. Select it again to try again."
    );
    assert_eq!(
        Undrawn::RoughScene.sentence(),
        "Could not draw the rough. Change one of its values to try again."
    );
    assert_eq!(
        Undrawn::LayoutFrame.sentence(),
        "Could not draw this layout. Turn the view to try again."
    );
    assert_eq!(
        Undrawn::RoughFrame.sentence(),
        "Could not draw the rough. Turn the view to try again."
    );
    let fit = Scene::new(SceneKind::Fit(Box::default()));
    let model = rough_scene(&plain_block());
    assert_eq!(Undrawn::frame_of(Some(&fit)), Undrawn::LayoutFrame);
    assert_eq!(Undrawn::frame_of(Some(&model)), Undrawn::RoughFrame);
    assert_eq!(Undrawn::frame_of(None), Undrawn::RoughFrame);
}

#[test]
fn a_failure_is_told_once_and_in_the_planner() {
    on_ui_thread(|| {
        let (main, host) = host_for_test(&memory_db());
        ComponentHandle::show(&host.window).expect("the planner shows");
        let told = || host.window.global::<MessageModel>().get_text().to_string();
        let model = plain_block();
        {
            let mut session = host.session.borrow_mut();
            session.view.generation = 7;
            session.view.scene = Some(rough_scene(&model));
        }

        frame_failed(&host, 6);
        assert_eq!(told(), "");
        frame_failed(&host, 7);
        assert_eq!(told(), Undrawn::RoughFrame.sentence());

        let ticket = host
            .session
            .borrow_mut()
            .view
            .begin_build(0, Picture::marked(0));
        scene_failed(&host, ticket - 1);
        assert_eq!(told(), Undrawn::RoughFrame.sentence());
        scene_failed(&host, ticket);
        assert_eq!(told(), Undrawn::LayoutScene.sentence());

        let ticket = host
            .session
            .borrow_mut()
            .view
            .begin_model_build(&model)
            .expect("a build");
        model_scene_failed(&host, ticket);
        assert_eq!(told(), Undrawn::RoughScene.sentence());

        host.session
            .borrow_mut()
            .view
            .begin_build(0, Picture::marked(0));
        draw_failed(&host);
        assert_eq!(told(), Undrawn::LayoutScene.sentence());
        assert_eq!(main.get_toast_message().as_str(), "");
        close_planner_window();
    });
}

/// The names of the threads that `code` starts.
fn started_threads(path: &str, code: &str) -> BTreeSet<String> {
    let shipped = SourceText::new(path, code)
        .expect("a Rust file")
        .without_test_items(&[])
        .code_and_strings();
    shipped
        .split("LatestWorker::new(")
        .skip(1)
        .map(|rest| rest.split('"').nth(1).expect("a literal name").to_owned())
        .collect()
}

#[test]
fn the_view_starts_the_threads_its_docs_name() {
    let doc = module_doc(include_str!("mod.rs")).expect("a module doc");
    let named: BTreeSet<String> = doc
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect();
    let mut started = started_threads("workers.rs", include_str!("workers.rs"));
    started.extend(started_threads(
        "thumbnails.rs",
        include_str!("thumbnails.rs"),
    ));
    let expected: BTreeSet<String> = [
        "rough-view",
        "rough-view-model",
        "rough-view-scan",
        "rough-view-scene",
        "rough-view-thumbnails",
    ]
    .map(str::to_owned)
    .into();
    assert_eq!(named, expected);
    assert_eq!(started, expected);
}

/// The comments of the file `text` on one line.
fn comment_text(path: &str, text: &str) -> String {
    let source = SourceText::new(path, text).expect("a Rust file");
    let lines: Vec<String> = source
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    flat(&lines.join(" "))
}

#[test]
fn the_docs_of_the_view_let_no_window_read_a_mesh() {
    let parent = comment_text("mod.rs", include_str!("mod.rs"));
    let design_info = comment_text("design_info.rs", include_str!("design_info.rs"));
    let all = [
        parent.clone(),
        design_info.clone(),
        comment_text("interaction.rs", include_str!("interaction.rs")),
        comment_text("workers.rs", include_str!("workers.rs")),
        comment_text("zoning_view.rs", include_str!("zoning_view.rs")),
    ]
    .join(" ");
    for old in [
        "publishes the pick buffer",
        "published pick buffer",
        "on the UI thread and reach",
        "adopt action reads on the UI thread",
        "built on the scene thread",
        "The two background threads",
    ] {
        assert!(!all.contains(old), "{old}");
    }
    assert!(parent.contains(
        "A frame brings its own pick buffer, so a click is looked up in the picture on screen."
    ));
    assert!(parent.contains("the window never asks for a mesh"));
    assert!(design_info.contains("never by the window"));
}

#[test]
fn frames_follow_the_view_size_the_display_scale_and_the_drag_rule() {
    assert_eq!(frame_size((800.0, 560.0), 1.0, false), (800, 560));
    assert_eq!(frame_size((800.0, 560.0), 1.0, true), (400, 280));
    assert_eq!(frame_size((800.0, 560.0), 1.5, false), (1200, 840));
    // A large display is capped on its longer side.
    assert_eq!(frame_size((1000.0, 700.0), 2.0, false), (1600, 1120));
    assert_eq!(frame_size((1000.0, 700.0), 2.0, true), (800, 560));
    // Not laid out yet, or a degenerate area.
    assert_eq!(frame_size((0.0, 0.0), 1.0, false), (0, 0));
    assert_eq!(frame_size((100.0, -3.0), 1.0, false), (0, 0));
    assert_eq!(frame_size((f32::NAN, 100.0), 1.0, false), (0, 0));
}

#[test]
fn a_result_index_must_name_one_of_the_results() {
    assert_eq!(result_index(0, 3), Some(0));
    assert_eq!(result_index(2, 3), Some(2));
    assert_eq!(result_index(3, 3), None, "one past the last result");
    assert_eq!(result_index(-1, 3), None, "nothing selected");
    assert_eq!(result_index(0, 0), None, "no results at all");
    assert_eq!(result_index(i32::MAX, 10), None);
}

#[test]
fn a_design_outline_belongs_to_the_result_it_was_picked_in() {
    // Picking the selected result again keeps the outline; another result drops it.
    assert_eq!(group_after_select(4, 4, 2), 2);
    assert_eq!(group_after_select(4, 5, 2), -1);
    assert_eq!(group_after_select(-1, 0, 1), -1, "from no selection");
    assert_eq!(group_after_select(4, 4, -1), -1, "no outline stays none");
}

#[test]
fn only_a_changed_model_leaves_the_planned_results() {
    let planned = RoughModel::new(
        RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        Vec::new(),
    );
    let mut edited = planned.clone();
    edited.cuts.push(RoughCut::Face {
        normal: [0.0, 1.0, 0.0],
        depth_mm: 1.0,
    });
    assert!(!edited_since_plan(Some(&planned), &planned.clone()));
    assert!(edited_since_plan(Some(&planned), &edited));
    assert!(
        !edited_since_plan(None, &edited),
        "no plan, nothing to leave"
    );
}

/// An inclusion added to a block keeps its base and cuts, yet the shape the
/// results were planned for is gone.
#[test]
fn an_inclusion_edit_leaves_the_planned_results() {
    use pleochroma_cut_core::rough_plan::{PrimitivePose, PrimitiveShape, primitive_mesh};
    let planned = RoughModel::new(
        RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        Vec::new(),
    );
    let inclusion = primitive_mesh(
        PrimitiveShape::Box { size_mm: [2.0; 3] },
        PrimitivePose::at([5.0, 4.0, 3.0]),
    )
    .expect("a box");
    let edited = planned
        .with_inclusions_added(&[inclusion], 0.0)
        .expect("the inclusion fits");
    assert_eq!((edited.base, &edited.cuts), (planned.base, &planned.cuts));
    assert!(edited_since_plan(Some(&planned), &edited));
}

#[test]
fn a_new_view_state_starts_at_the_reset_pose_with_nothing_shown() {
    let view = ViewState::default();
    assert_eq!(view.pose, renderer::reset_pose(1.5));
    assert!(view.scene.is_none() && view.runtime.is_none());
}
