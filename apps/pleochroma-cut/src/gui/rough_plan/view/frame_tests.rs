//! Tests of the desktop's frame hand-over: the shared renderer's RGBA frame becomes a Slint
//! pixel buffer and carries the scan's layers, drawn on the render thread.

use super::{
    axis_gizmo::StoneAxes,
    render::{FrameRequest, Pixels, render_frame, to_pixels},
    renderer::{RenderOptions, RenderRequest, ViewRenderer, camera_for},
    scan_overlay::ScanOverlay,
    scene::{ModelScene, Scene, SceneKind, WorldFrame, box_faces},
};
use glam::{DVec3, Vec3};
use pleochroma::geometry::stone_metrics::SolidMesh;
use pleochroma_cut_core::rough_plan::{RoughBase, mesh_io::ScanLayers};
use pleochroma_solid::preview::CameraPose;
use std::sync::Arc;

const SIZE: (u32, u32) = (64, 48);

/// A model scene of an opaque cube of half size 0.5 whose six faces are the facets 0..6.
fn cube_scene() -> Arc<Scene> {
    let mut mesh = SolidMesh::default();
    for (id, (normal, ring)) in box_faces(DVec3::splat(-0.5), DVec3::splat(0.5))
        .into_iter()
        .enumerate()
    {
        mesh.facet_id.push(id);
        mesh.normals.push(normal);
        mesh.rings.push((id, ring.to_vec()));
    }
    Arc::new(Scene::new(SceneKind::Model(Box::new(ModelScene {
        mesh,
        inclusions: SolidMesh::default(),
        base_facets: 6,
        cut_count: 0,
        half_extents: [0.5; 3],
        block: true,
        cut_planes: Vec::new(),
    }))))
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
        size: SIZE,
        area: (SIZE.0 as f32, SIZE.1 as f32),
        options,
    }
}

/// How many pixels of `pixels` are amber (the color of the repaired triangles).
fn amber(pixels: &Pixels) -> usize {
    pixels
        .as_bytes()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            i32::from(p[0]) - i32::from(p[2]) > 60 && p[0] > 120 && p[0] > p[1] && p[1] > p[2]
        })
        .count()
}

/// The scan's amber repaired triangles are drawn by the frame function the render thread
/// runs (the frame comes back with the overlay in it), so no triangle is rasterized on the
/// event loop after the frame arrives.
#[test]
fn the_rendered_frame_carries_the_scan_overlay_drawn_by_the_render_thread() {
    let base = RoughBase::Block {
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };
    let scene = cube_scene();
    let options = RenderOptions::default();
    let plain_request = FrameRequest {
        render: request(&scene, options),
        scan_overlay: None,
        stone_axes: None,
    };
    let plain = render_frame(&mut ViewRenderer::default(), &plain_request);
    assert_eq!(
        amber(&plain.pixels),
        0,
        "the plain model frame has no amber"
    );

    let camera = camera_for(plain_request.render.pose).expect("the test pose is a valid camera");
    let eye = camera.origin;
    let toward_eye = eye.normalize();
    let right = toward_eye.cross(Vec3::Y).normalize();
    let up = right.cross(toward_eye).normalize();
    let centre = eye * 0.5;
    let a = centre - right * 0.4 - up * 0.4;
    let mut b = centre + right * 0.4 - up * 0.4;
    let mut c = centre + up * 0.45;
    if (b - a).cross(c - a).dot(eye - a) < 0.0 {
        std::mem::swap(&mut b, &mut c);
    }
    let frame = WorldFrame::for_base(&base);
    let to_mm = |world: Vec3| {
        frame.centre
            + DVec3::new(f64::from(world.x), f64::from(world.y), f64::from(world.z)) / frame.scale
    };
    let layers = ScanLayers {
        scan: 0,
        scale: 1.0,
        extents_mm: base.bounding_box_extents(),
        outline: Vec::new(),
        repaired: vec![[to_mm(a), to_mm(b), to_mm(c)]],
        crossings: Vec::new(),
    };
    let with_overlay = FrameRequest {
        render: request(&scene, options),
        scan_overlay: Some(ScanOverlay {
            layers: Arc::new(layers),
            base,
            factor: 1.0,
            focus: None,
            problems: true,
            outline: false,
        }),
        stone_axes: None,
    };
    let drawn = render_frame(&mut ViewRenderer::default(), &with_overlay);
    let amber_pixels = amber(&drawn.pixels);
    assert!(
        amber_pixels > 20,
        "the render thread drew the amber repaired triangle: {amber_pixels} amber pixels"
    );
    assert_eq!(drawn.meta.pose, plain.meta.pose);
    assert_eq!((drawn.pixels.width(), drawn.pixels.height()), (64, 48));
}

/// The lines through the stones are drawn by the render thread with the frame's own camera, and
/// the frame says what it shows.
#[test]
fn the_axis_lines_are_those_of_the_layout_in_the_frame() {
    let base = RoughBase::Block {
        x_mm: 10.0,
        y_mm: 8.0,
        z_mm: 6.0,
    };
    let fit = Arc::new(Scene::new(SceneKind::Fit(Box::default())));
    let axes = Arc::new(StoneAxes {
        lines: vec![[DVec3::new(5.0, -2.0, 3.0), DVec3::new(5.0, 10.0, 3.0)]],
        base,
    });
    let draw = |scene: &Arc<Scene>, stone_axes: Option<Arc<StoneAxes>>, area: (f32, f32)| {
        let mut render = request(scene, RenderOptions::default());
        render.area = area;
        render_frame(
            &mut ViewRenderer::default(),
            &FrameRequest {
                render,
                scan_overlay: None,
                stone_axes,
            },
        )
    };
    let area = (SIZE.0 as f32, SIZE.1 as f32);
    let with_lines = draw(&fit, Some(Arc::clone(&axes)), area);
    assert!(amber(&with_lines.pixels) > 20, "{}", amber(&with_lines.pixels));
    let without = draw(&fit, None, area);
    assert_eq!(amber(&without.pixels), 0);
    let rough = draw(&cube_scene(), None, area);
    assert!(!with_lines.of_rough && !without.of_rough && rough.of_rough);
    let no_area = draw(&fit, Some(axes), (0.0, 0.0));
    assert_eq!(amber(&no_area.pixels), 0);
}

#[test]
fn to_pixels_copies_the_frame_bytes_and_size() {
    let scene = cube_scene();
    let options = RenderOptions {
        show_rough: false,
        show_saw: false,
        ..RenderOptions::default()
    };
    let frame = ViewRenderer::default().render(&request(&scene, options));
    let pixels = to_pixels(&frame);
    assert_eq!((pixels.width(), pixels.height()), SIZE);
    assert_eq!(pixels.as_bytes(), frame.rgba.as_slice());
}
