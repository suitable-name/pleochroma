//! Tests of the frame renderer: frame keys, pick publishing, frame buffers and the reset pose.

use super::*;
use crate::rough_planner::view::scene::box_faces;
use glam::DVec3;

/// A fit scene of one cube stone of half size 0.3 at the origin, in a rough box of half
/// size 0.5.
fn cube_scene() -> Arc<Scene> {
    let mut fit = FitScene::default();
    for (id, (normal, ring)) in box_faces(DVec3::splat(-0.3), DVec3::splat(0.3))
        .into_iter()
        .enumerate()
    {
        fit.stones.facet_id.push(id);
        fit.stones.normals.push(normal);
        fit.stones.rings.push((id, ring.to_vec()));
        fit.facet_colors.push([200, 60, 60]);
    }
    let mut rough = SolidMesh::default();
    for (id, (normal, ring)) in box_faces(DVec3::splat(-0.5), DVec3::splat(0.5))
        .into_iter()
        .enumerate()
    {
        rough.facet_id.push(id);
        rough.normals.push(normal);
        rough.rings.push((id, ring.to_vec()));
    }
    fit.rough = Arc::new(rough);
    fit.stone_starts = vec![0, 6];
    fit.stone_group = vec![0];
    Arc::new(Scene::new(SceneKind::Fit(Box::new(fit))))
}

fn request(scene: &Arc<Scene>, options: RenderOptions) -> RenderRequest {
    RenderRequest {
        generation: 1,
        scene: Arc::clone(scene),
        pose: CameraPose {
            roll: 0.0,
            pan: [0.0, 0.0],
            yaw: 0.6,
            pitch: 0.45,
            distance: 3.0,
        },
        size: (64, 48),
        area: (64.0, 48.0),
        options,
    }
}

fn pixel(frame: &ViewFrame, x: usize, y: usize) -> [u8; 3] {
    let at = (y * frame.width as usize + x) * 4;
    [frame.rgba[at], frame.rgba[at + 1], frame.rgba[at + 2]]
}

#[test]
fn the_model_style_outlines_the_selected_cut_and_tints_only_cut_faces() {
    use crate::rough_planner::view::scene::CUT_TINT;
    use pleochroma_cut_core::rough_plan::{
        BoxFace, RoughBase, RoughCut, RoughModel, readout::centred_mesh,
    };

    let mut model = RoughModel::new(
        RoughBase::Block {
            x_mm: 10.0,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        Vec::new(),
    );
    model.cuts.push(RoughCut::Edge {
        faces: [BoxFace::Top, BoxFace::Front],
        setbacks_mm: [1.0, 1.0],
    });
    model.cuts.push(RoughCut::Corner {
        faces: [BoxFace::Bottom, BoxFace::Back, BoxFace::Left],
        setbacks_mm: [1.0, 1.0, 1.0],
    });
    let centred = centred_mesh(&model).expect("a valid model");
    let scene = ModelScene::new(&centred, &model);
    let options = RenderOptions {
        selected_cut: Some(1),
        hover: Hover::Facet(3),
        ..RenderOptions::default()
    };

    let style = model_style(&scene, &options);
    // Six base planes and two cuts: only the second cut's face is selected.
    assert_eq!(style.selected.len(), 8);
    assert_eq!(style.selected.iter().filter(|&&on| on).count(), 1);
    assert!(style.selected[7]);
    assert_eq!(style.hovered, Some(3));
    assert_eq!(style.facet_base_colors[5], BASE_GREY);
    assert_eq!(style.facet_base_colors[6], CUT_TINT);
    assert_eq!(style.facet_base_colors[7], CUT_TINT);

    let plain = model_style(
        &scene,
        &RenderOptions {
            cut_faces: CutFaces::Plain,
            selected_cut: None,
            hover: Hover::Box(BoxTarget::Edge(0)),
            ..options
        },
    );
    assert!(plain.selected.iter().all(|&on| !on));
    assert_eq!(plain.hovered, None);
    assert_eq!(plain.facet_base_colors[6], BASE_GREY);
}

#[test]
fn the_stone_is_drawn_in_the_middle_on_the_background() {
    let scene = cube_scene();
    let mut renderer = ViewRenderer::default();
    let options = RenderOptions {
        show_rough: false,
        show_saw: false,
        ..RenderOptions::default()
    };
    let pixels = renderer.render(&request(&scene, options));
    assert_eq!(
        pixel(&pixels, 0, 0),
        [0x12, 0x14, 0x1c],
        "background corner"
    );
    let middle = pixel(&pixels, 32, 24);
    assert!(middle[0] > middle[1], "a red stone face, got {middle:?}");
}

#[test]
fn hiding_the_stones_leaves_only_the_background_and_no_pick() {
    let scene = cube_scene();
    let mut renderer = ViewRenderer::default();
    let options = RenderOptions {
        show_rough: false,
        show_saw: false,
        show_stones: false,
        ..RenderOptions::default()
    };
    let frame = renderer.render_frame(&request(&scene, options));
    assert_eq!(pixel(&frame.frame, 32, 24), [0x12, 0x14, 0x1c]);
    assert_eq!(frame.meta.pick.facet_at(0.5, 0.5), None);
}

#[test]
fn the_published_pick_names_the_facet_under_a_pixel() {
    let scene = cube_scene();
    let mut renderer = ViewRenderer::default();
    let options = RenderOptions {
        show_rough: false,
        show_saw: false,
        ..RenderOptions::default()
    };
    let snapshot = renderer.render_frame(&request(&scene, options)).meta.pick;
    assert_eq!(snapshot.serial, scene.serial);
    let SceneKind::Fit(fit) = &scene.kind else {
        panic!("a fit scene");
    };
    let facet = snapshot
        .facet_at(0.5, 0.5)
        .expect("the stone is in the middle");
    assert_eq!(fit.stone_at_facet(facet), Some(0));
    assert_eq!(snapshot.facet_at(0.01, 0.01), None);
    assert_eq!(snapshot.facet_at(1.5, 0.5), None, "outside the image");
}

#[test]
fn the_glass_rough_tints_the_background_it_covers_and_draws_edges() {
    let scene = cube_scene();
    let mut renderer = ViewRenderer::default();
    let plain = RenderOptions {
        show_rough: false,
        show_saw: false,
        show_stones: false,
        ..RenderOptions::default()
    };
    let glass = RenderOptions {
        show_rough: true,
        ..plain
    };
    let without = renderer.render(&request(&scene, plain));
    let with = renderer.render(&request(&scene, glass));
    // The middle of the frame is inside the rough's silhouette: brighter than the
    // background by the glass tint.
    let (before, after) = (pixel(&without, 32, 24), pixel(&with, 32, 24));
    assert!(after[2] > before[2], "tinted: {before:?} -> {after:?}");
    // Some edge pixel differs by much more than the tint.
    let edge_pixels = (0..64 * 48)
        .filter(|index| {
            let (col, row) = (index % 64, index / 64);
            let (old, new) = (pixel(&without, col, row), pixel(&with, col, row));
            new[2].abs_diff(old[2]) > 60
        })
        .count();
    assert!(edge_pixels > 20, "edge pixels: {edge_pixels}");
}

#[test]
fn only_the_hover_marker_differs_and_the_raster_is_reused() {
    let scene = cube_scene();
    let model = ModelScene {
        mesh: SolidMesh::default(),
        inclusions: SolidMesh::default(),
        base_facets: 0,
        cut_count: 0,
        half_extents: [0.6, 0.5, 0.4],
        block: true,
        cut_planes: Vec::new(),
    };
    let model_scene = Arc::new(Scene::new(SceneKind::Model(Box::new(model))));
    let mut renderer = ViewRenderer::default();
    let calm = RenderOptions::default();
    let marked = RenderOptions {
        hover: Hover::Box(BoxTarget::Corner(1)),
        ..calm
    };
    assert_eq!(
        FrameKey::of(&request(&model_scene, calm)),
        FrameKey::of(&request(&model_scene, marked)),
        "a box hover is not part of the raster key"
    );
    assert_ne!(
        FrameKey::of(&request(&model_scene, calm)),
        FrameKey::of(&request(
            &model_scene,
            RenderOptions {
                hover: Hover::Facet(2),
                ..calm
            }
        )),
        "a facet hover is"
    );
    assert_ne!(
        FrameKey::of(&request(&scene, calm)).serial,
        FrameKey::of(&request(&model_scene, calm)).serial
    );
    let plain = renderer.render(&request(&model_scene, calm));
    let with_marker = renderer.render(&request(&model_scene, marked));
    let (plain_pixels, _) = plain.rgba.as_chunks::<4>();
    let (marked_pixels, _) = with_marker.rgba.as_chunks::<4>();
    let differing = plain_pixels
        .iter()
        .zip(marked_pixels)
        .filter(|(left, right)| left != right)
        .count();
    assert!(
        differing > 20,
        "the corner dot was drawn: {differing} pixels"
    );
    // The marker sits where the corner projects.
    let camera =
        camera_for(request(&model_scene, calm).pose).expect("the test pose is a valid camera");
    let at = project_point(
        &camera,
        BoxTarget::Corner(1).points([0.6, 0.5, 0.4])[0],
        64,
        48,
    )
    .expect("in front");
    // The projected marker lies inside the 64x48 image: small, non-negative coordinates.
    let (px, py) = (
        pleochroma::cast::f32_to_usize(at.0.round()),
        pleochroma::cast::f32_to_usize(at.1.round()),
    );
    assert_eq!(pixel(&with_marker, px, py), HOVER_MARK);
}

#[test]
fn the_frame_key_ignores_the_options_its_scene_kind_does_not_draw() {
    let fit = cube_scene();
    let model = Arc::new(Scene::new(SceneKind::Model(Box::new(ModelScene {
        mesh: SolidMesh::default(),
        inclusions: SolidMesh::default(),
        base_facets: 0,
        cut_count: 0,
        half_extents: [0.6, 0.5, 0.4],
        block: true,
        cut_planes: Vec::new(),
    }))));
    let base = RenderOptions::default();
    let key = |scene: &Arc<Scene>, options: RenderOptions| FrameKey::of(&request(scene, options));

    // Selecting a cut or tinting cut faces does not redraw a result ...
    let cut_selected = RenderOptions {
        selected_cut: Some(2),
        cut_faces: CutFaces::Plain,
        ..base
    };
    assert_eq!(key(&fit, base), key(&fit, cut_selected));
    // ... but it does redraw the model, and so does its facet hover.
    assert_ne!(key(&model, base), key(&model, cut_selected));
    let facet_hover = RenderOptions {
        hover: Hover::Facet(1),
        ..base
    };
    assert_eq!(key(&fit, base), key(&fit, facet_hover));
    assert_ne!(key(&model, base), key(&model, facet_hover));

    // Outlining a design group or hiding a layer redraws a result, not the model.
    let outlined = RenderOptions {
        highlight_group: Some(0),
        show_saw: false,
        ..base
    };
    assert_ne!(key(&fit, base), key(&fit, outlined));
    assert_eq!(key(&model, base), key(&model, outlined));
}

#[test]
fn a_frame_keeps_the_pick_buffer_and_camera_it_was_drawn_with() {
    let scene = cube_scene();
    let mut renderer = ViewRenderer::default();
    let options = RenderOptions {
        show_rough: false,
        show_saw: false,
        ..RenderOptions::default()
    };
    let first = renderer.render_frame(&request(&scene, options));
    let taken = first.meta.pick.clone();
    assert_eq!(taken.pick.len(), 64 * 48);
    assert_eq!(first.meta.pose, request(&scene, options).pose);

    let mut moved = request(&scene, options);
    moved.pose.yaw = 1.2;
    let second = renderer.render_frame(&moved);
    let now = second.meta.pick;
    assert_eq!(
        second.meta.pose, moved.pose,
        "the frame carries its own camera"
    );
    assert_eq!(first.meta.pose, request(&scene, options).pose);
    assert!(
        !Arc::ptr_eq(&taken.pick, &now.pick),
        "a new buffer was made for the new picture"
    );
    assert_eq!(taken.pick.len(), now.pick.len());
    assert_ne!(
        taken.pick, now.pick,
        "the reader's buffer still shows the old frame"
    );
}

#[test]
fn a_frame_the_caller_holds_is_never_overwritten() {
    let scene = cube_scene();
    let mut renderer = ViewRenderer::default();
    let options = RenderOptions {
        show_rough: false,
        show_saw: false,
        ..RenderOptions::default()
    };
    let first = renderer.render(&request(&scene, options));
    let kept = first.rgba.clone();
    let second = renderer.render(&request(&scene, options));
    assert_eq!(first.rgba, kept, "the held frame was not overwritten");
    assert_eq!(second.rgba, kept, "the same scene draws the same bytes");
    let mut moved = request(&scene, options);
    moved.pose.yaw = 1.2;
    let third = renderer.render(&moved);
    assert_ne!(third.rgba, kept, "another pose is another picture");
    assert_eq!(first.rgba, kept, "the held frame is still the same");
}

/// The frame key includes the roll: a redraw that changed only the roll must draw a new
/// raster and publish a new pick buffer.
#[test]
fn a_roll_only_change_is_a_new_frame() {
    let scene = cube_scene();
    let options = RenderOptions {
        show_rough: false,
        show_saw: false,
        ..RenderOptions::default()
    };
    let flat = request(&scene, options);
    let mut rolled = request(&scene, options);
    rolled.pose.roll = 0.5;
    assert_ne!(FrameKey::of(&flat), FrameKey::of(&rolled));
    let mut renderer = ViewRenderer::default();
    let before = renderer.render_frame(&flat);
    let after = renderer.render_frame(&rolled);
    assert_ne!(before.frame.rgba, after.frame.rgba);
    assert_ne!(before.meta.pick.pick, after.meta.pick.pick);
    assert_eq!(after.meta.pose.roll, 0.5);
}

/// A refused frame size draws one background pixel and no pick, and the next request of an
/// accepted size draws normally.
#[test]
fn a_refused_frame_size_draws_the_background_and_the_next_size_recovers() {
    let scene = cube_scene();
    let options = RenderOptions {
        show_rough: false,
        show_saw: false,
        ..RenderOptions::default()
    };
    let mut renderer = ViewRenderer {
        pixel_limit: 64 * 48,
        ..ViewRenderer::default()
    };
    let drawn = renderer.render_frame(&request(&scene, options));
    assert!(drawn.meta.pick.facet_at(0.5, 0.5).is_some());

    let mut too_big = request(&scene, options);
    too_big.size = (100, 100);
    let refused = renderer.render_frame(&too_big);
    assert_eq!((refused.frame.width, refused.frame.height), (1, 1));
    assert_eq!(pixel(&refused.frame, 0, 0), [0x12, 0x14, 0x1c]);
    assert_eq!(refused.meta.pick.facet_at(0.5, 0.5), None);
    assert_eq!(refused.meta.pick.serial, scene.serial);

    let again = renderer.render_frame(&request(&scene, options));
    assert_eq!((again.frame.width, again.frame.height), (64, 48));
    assert!(again.meta.pick.facet_at(0.5, 0.5).is_some());
}

/// A canvas of size zero draws the one background pixel of the smallest frame with no
/// pick instead of panicking, and draws normally once it has a size.
#[test]
fn a_zero_canvas_draws_the_background_and_no_pick() {
    let scene = cube_scene();
    let options = RenderOptions::default();
    let mut renderer = ViewRenderer::default();
    let mut empty = request(&scene, options);
    empty.size = (0, 0);
    let frame = renderer.render_frame(&empty);
    assert_eq!((frame.frame.width, frame.frame.height), (1, 1));
    assert_eq!(pixel(&frame.frame, 0, 0), [0x12, 0x14, 0x1c]);
    assert_eq!(frame.meta.pick.facet_at(0.5, 0.5), None);
    let drawn = renderer.render_frame(&request(&scene, options));
    assert_eq!((drawn.frame.width, drawn.frame.height), (64, 48));
    assert!(drawn.meta.pick.facet_at(0.5, 0.5).is_some());
}

/// A model scene without a mesh (no model yet, or a model with no solid) draws the
/// background only and does not panic.
#[test]
fn an_empty_model_scene_draws_only_the_background() {
    let scene = Arc::new(Scene::new(SceneKind::Model(Box::new(ModelScene {
        mesh: SolidMesh::default(),
        inclusions: SolidMesh::default(),
        base_facets: 0,
        cut_count: 0,
        half_extents: [0.5; 3],
        block: true,
        cut_planes: Vec::new(),
    }))));
    let mut renderer = ViewRenderer::default();
    let frame = renderer.render_frame(&request(&scene, RenderOptions::default()));
    assert_eq!((frame.frame.width, frame.frame.height), (64, 48));
    let (pixels, _) = frame.frame.rgba.as_chunks::<4>();
    assert!(pixels.iter().all(|pixel| *pixel == BACKGROUND));
    assert_eq!(frame.meta.pick.facet_at(0.5, 0.5), None);
}

#[test]
fn a_resized_image_keeps_its_zoom_relative_to_the_framing() {
    let wide = reset_pose(1.5).distance;
    // A square image needs the same distance as a wide one; a tall one, twice at 0.5.
    assert!((refit_distance(wide, 1.5, 1.0) - wide).abs() < 1e-6);
    assert!((refit_distance(wide, 1.5, 0.75) - reset_pose(0.75).distance).abs() < 1e-5);
    assert!(
        wide.mul_add(-(1.0 / 0.75), refit_distance(wide, 1.5, 0.75))
            .abs()
            < 1e-5
    );
    // Back to the wide image it came from.
    let tall = reset_pose(0.75).distance;
    assert!((refit_distance(tall, 0.75, 1.5) - wide).abs() < 1e-5);
    // Whatever the ratio, the result stays inside the orbit limits.
    let (near, far) = orbit_distance_bounds(super::super::scene::SCENE_RADIUS);
    assert!(refit_distance(far, 1.5, 0.1) <= far);
    assert!(refit_distance(near, 0.1, 1.5) >= near);
}

#[test]
fn the_reset_view_frames_the_scene_and_backs_off_for_a_tall_image() {
    let wide = reset_pose(1.5);
    let tall = reset_pose(0.5);
    let (near, far) = orbit_distance_bounds(super::super::scene::SCENE_RADIUS);
    assert!(wide.distance >= near && wide.distance <= far);
    assert!(tall.distance > wide.distance);
    assert!(tall.distance <= far);
    assert_eq!(reset_pose(f32::NAN).distance, reset_pose(1.0).distance);
}

/// A model scene of an opaque cube of half size 0.5 whose six faces are the facets 0..6,
/// with a cube shell of half size 0.2 in the middle when `shells` is set.
fn model_scene_with_shells(shells: bool) -> Arc<Scene> {
    let cube = |half: f64| {
        let mut mesh = SolidMesh::default();
        for (id, (normal, ring)) in box_faces(DVec3::splat(-half), DVec3::splat(half))
            .into_iter()
            .enumerate()
        {
            mesh.facet_id.push(id);
            mesh.normals.push(normal);
            mesh.rings.push((id, ring.to_vec()));
        }
        mesh
    };
    Arc::new(Scene::new(SceneKind::Model(Box::new(ModelScene {
        mesh: cube(0.5),
        inclusions: if shells {
            cube(0.2)
        } else {
            SolidMesh::default()
        },
        base_facets: 6,
        cut_count: 0,
        half_extents: [0.5; 3],
        block: true,
        cut_planes: Vec::new(),
    }))))
}

#[test]
fn inclusion_shells_show_through_the_opaque_rough_and_are_never_picked() {
    let options = RenderOptions::default();
    let (plain_scene, shell_scene) = (
        model_scene_with_shells(false),
        model_scene_with_shells(true),
    );
    let mut renderer = ViewRenderer::default();
    let plain_frame = renderer.render_frame(&request(&plain_scene, options));
    let shell_frame = renderer.render_frame(&request(&shell_scene, options));
    let (plain, shelled) = (&plain_frame.frame, &shell_frame.frame);

    // The shell lies wholly inside the opaque cube, yet the middle of the frame is tinted
    // and its edges are drawn: it is a layer of its own, not part of the rough's raster.
    assert_ne!(pixel(plain, 32, 24), pixel(shelled, 32, 24));
    let (plain_pixels, _) = plain.rgba.as_chunks::<4>();
    let (shell_pixels, _) = shelled.rgba.as_chunks::<4>();
    let differing = plain_pixels
        .iter()
        .zip(shell_pixels)
        .filter(|(left, right)| left != right)
        .count();
    assert!(differing > 20, "the shell was drawn: {differing} pixels");
    assert_eq!(
        pixel(plain, 0, 0),
        pixel(shelled, 0, 0),
        "the background is untouched"
    );

    // The pick buffer is the rough's alone: identical with and without the shell, and it
    // names only the cube's six facets, wherever the shell is drawn.
    let (plain_pick, shell_pick) = (plain_frame.meta.pick, shell_frame.meta.pick);
    assert_eq!(plain_pick.pick, shell_pick.pick);
    assert!(shell_pick.pick.iter().all(|&value| value <= 6));
    let middle = shell_pick
        .facet_at(0.5, 0.5)
        .expect("the cube is in the middle");
    assert!(middle < 6, "{middle}");
    assert_eq!(plain_pick.facet_at(0.5, 0.5), Some(middle));
}
