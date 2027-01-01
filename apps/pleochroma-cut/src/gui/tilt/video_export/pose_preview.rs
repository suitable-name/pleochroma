//! The Start and End pictures of the "Export Tilt Video" section: for every axis of the
//! video, the solid renderer draws the stone at the Start angle and at the End angle, with
//! the camera, framing and image roll the video's frames use, so the person sees what the
//! numbers mean before rendering anything.
//!
//! The drawing runs on its own thread behind a latest-request-wins mailbox
//! (`LatestWorker`): typing in the angle fields asks again and again, and only the newest
//! request is drawn. Each picture is a few milliseconds of software rasterizing. An answer that
//! a newer question or an emptied stone overtook is dropped.

use super::{
    frames::{axis_roll, video_distance},
    params,
};
use crate::{
    MainWindow, TiltPosePreview, TiltVideoExportModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::{Asked, Question},
        latest_worker::LatestWorker,
        solid_preview::{
            mesh_cache::MeshCache,
            raster::{SolidRasterizer, SolidStyle},
            to_pixel_buffer,
        },
        thread_start::refusal_sentence,
        tilt::tilt_hover_preview::camera_pose_for_axis_tilt,
    },
};
use pleochroma::{
    cast::f32_to_u32,
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
};
use pleochroma_solid::{
    preview::{StoneGeometryBuf, size_refused_sentence},
    raster::FrameSizeError,
};
use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer, VecModel};
use std::{
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
};

/// The smallest long side of a picture in pixels.
const MIN_EDGE: u32 = 32;
/// The largest long side of a picture in pixels.
const MAX_EDGE: u32 = 1024;

/// One request: everything the drawing needs, taken on the UI thread.
struct PoseRequest {
    /// Whether this request is still the newest one.
    asked: Asked,
    stone: StoneGeometryBuf,
    /// The image roll of the video's first axis. The camera distance is the video's own fit
    /// ([`video_distance`]) and the stone is centred, so neither depends on the viewport.
    base_roll: f32,
    axes: Vec<usize>,
    start_deg: f64,
    end_deg: f64,
    /// The picture size, with the video's aspect ratio.
    width: u32,
    height: u32,
}

/// One axis's two finished pictures, `Send` so they can cross back to the UI thread.
struct AxisPictures {
    axis_index: usize,
    start: SharedPixelBuffer<Rgba8Pixel>,
    end: SharedPixelBuffer<Rgba8Pixel>,
}

/// The pixels the long side of a picture has: the `logical` pixels of the square it fits into
/// at the display's `scale`, rounded up, between [`MIN_EDGE`] and [`MAX_EDGE`].
fn picture_edge(logical: f32, scale: f32) -> u32 {
    let pixels = (logical * scale).ceil();
    if !pixels.is_finite() {
        return MIN_EDGE;
    }
    f32_to_u32(pixels).clamp(MIN_EDGE, MAX_EDGE)
}

/// The picture size for a video of `width` x `height`: `edge` on the longer side, the video's
/// aspect ratio, at least 32 pixels on the shorter side.
fn picture_size(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let (width, height) = (width.max(1), height.max(1));
    let short = |long_side: u32, short_side: u32| {
        (u64::from(edge) * u64::from(short_side) / u64::from(long_side)).max(u64::from(MIN_EDGE))
    };
    if width >= height {
        (edge, u32::try_from(short(width, height)).unwrap_or(edge))
    } else {
        (u32::try_from(short(height, width)).unwrap_or(edge), edge)
    }
}

/// The camera of the video's frames about `axis_index` at `(yaw, pitch)`, as
/// `frames::render_frames_tapped` builds it: the base roll plus this axis's roll, centred, at
/// the video's fitted `distance`. `None` when the pose or distance does not make a camera.
fn frame_camera(
    request: &PoseRequest,
    distance: f32,
    axis_index: usize,
    yaw: f32,
    pitch: f32,
) -> Option<Camera> {
    Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG)
        .ok()
        .map(|camera| camera.with_roll(request.base_roll + axis_roll(&request.axes, axis_index)))
}

/// Draws `stone` at the video's pose for `axis_index` tilted by `tilt_deg`.
fn draw(
    cache: &mut MeshCache,
    request: &PoseRequest,
    distance: f32,
    axis_index: usize,
    tilt_deg: f64,
) -> Result<Option<SharedPixelBuffer<Rgba8Pixel>>, FrameSizeError> {
    let Some(mesh) = cache.get_or_build_geometry(&request.stone) else {
        return Ok(None);
    };
    let (yaw, pitch) = camera_pose_for_axis_tilt(axis_index, tilt_deg);
    let Some(camera) = frame_camera(request, distance, axis_index, yaw, pitch) else {
        return Ok(None);
    };
    let style = SolidStyle {
        show_orientation_marker: false,
        ..SolidStyle::default()
    };
    // A size the rasterizer refuses draws no picture, not a 0 x 0 one: the refusal is carried
    // out and the section says why (`pose_preview_note`).
    let mut raster = SolidRasterizer::try_new(request.width, request.height)?;
    raster.render_prepared(mesh, &camera, &style);
    Ok(Some(to_pixel_buffer(&raster)))
}

/// Draws both pictures of every axis in `request`, or nothing when the stone does not
/// close into a solid.
///
/// # Errors
///
/// The refusal of a picture size the rasterizer cannot draw.
fn draw_all(
    cache: &mut MeshCache,
    request: &PoseRequest,
) -> Result<Vec<AxisPictures>, FrameSizeError> {
    let distance = video_distance(&request.stone.planes, request.width, request.height);
    let mut pictures = Vec::new();
    for &axis_index in &request.axes {
        let Some(start) = draw(cache, request, distance, axis_index, request.start_deg)? else {
            continue;
        };
        let Some(end) = draw(cache, request, distance, axis_index, request.end_deg)? else {
            continue;
        };
        pictures.push(AxisPictures {
            axis_index,
            start,
            end,
        });
    }
    Ok(pictures)
}

/// The pictures of `request` and the note the section shows with them: empty when they drew,
/// the sentence of the refusal when the picture size cannot be drawn.
fn draw_with_note(cache: &mut MeshCache, request: &PoseRequest) -> (Vec<AxisPictures>, String) {
    match draw_all(cache, request) {
        Ok(pictures) => (pictures, String::new()),
        Err(error) => (Vec::new(), size_refused_sentence(error)),
    }
}

/// [`draw_with_note`] with the meshes of the earlier requests.
fn draw_request(cache: &Mutex<MeshCache>, request: &PoseRequest) -> (Vec<AxisPictures>, String) {
    let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
    draw_with_note(&mut cache, request)
}

/// Puts an empty cache in place of one that a panic may have left half written.
fn forget_meshes(cache: &Mutex<MeshCache>) {
    *cache.lock().unwrap_or_else(PoisonError::into_inner) = MeshCache::default();
}

/// The drawing thread; `show` runs on it with the question, the pictures and the note of each
/// request, `failed` with the question of a request whose drawing panicked.
fn pose_worker(
    show: impl Fn(Asked, Vec<AxisPictures>, String) + Send + 'static,
    failed: impl Fn(Asked) + Send + 'static,
) -> LatestWorker<PoseRequest> {
    // Kept between requests: a step of an angle field draws the same stone again.
    let cache = Arc::new(Mutex::new(MeshCache::default()));
    let meshes = Arc::clone(&cache);
    LatestWorker::new(
        "tilt-pose-previews",
        |request: &PoseRequest| request.asked.clone(),
        move |request: PoseRequest, _| {
            let (pictures, note) = draw_request(&cache, &request);
            show(request.asked, pictures, note);
        },
        move |asked, _text| {
            forget_meshes(&meshes);
            failed(asked);
        },
    )
}

/// What of an answer is shown: nothing once its question was overtaken or withdrawn.
fn landed(
    asked: &Asked,
    pictures: Vec<AxisPictures>,
    note: String,
) -> Option<(Vec<AxisPictures>, String)> {
    asked.still_wanted().then_some((pictures, note))
}

/// Says that the drawing failed, while its question is still wanted.
fn land_failure(ui: &MainWindow, asked: &Asked) {
    if asked.still_wanted() {
        show(ui, Vec::new(), "The Start and End pictures could not be drawn.");
    }
}

/// Takes the pictures away, and with them the question whose answer would bring them back.
fn clear(ui: &MainWindow, question: &Question) {
    question.withdraw();
    show(ui, Vec::new(), "");
}

/// Wires `TiltVideoExportModel.request_pose_previews`: the section calls it whenever the
/// axes, the angles or the picture size change, with the chart's axis for the case that
/// no axis chip is chosen.
///
/// The pictures have the pixels of the screen. A window moved to a display with another scale
/// draws them again at the next change of the section or when it is opened again.
pub(super) fn setup(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let question = Question::default();
    let ui_weak = ui.as_weak();
    let failing = ui.as_weak();
    let worker = pose_worker(
        move |asked, pictures, note| {
            let _ = ui_weak.upgrade_in_event_loop(move |ui| {
                if let Some((pictures, note)) = landed(&asked, pictures, note) {
                    show(&ui, pictures, &note);
                }
            });
        },
        move |asked| {
            let _ = failing.upgrade_in_event_loop(move |ui| land_failure(&ui, &asked));
        },
    );
    let ui_weak = ui.as_weak();
    let render_ctx = Arc::clone(render_ctx);
    ui.global::<TiltVideoExportModel>()
        .on_request_pose_previews(move |fallback_axis| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let model = ui.global::<TiltVideoExportModel>();
            let (video_width, video_height) = params::resolve_resolution(
                model.get_resolution_preset(),
                model.get_custom_width(),
                model.get_custom_height(),
            );
            let edge = picture_edge(model.get_pose_edge(), ui.window().scale_factor());
            let (width, height) = picture_size(video_width, video_height, edge);
            // The stone the viewport holds; the video renders the finished stone, which is
            // the same one unless the Cut slider is pulled back.
            // "Turn Stone 90°" turns the pictures like the frames (`build_request`).
            let quarter_turn = if model.get_quarter_turn() {
                std::f32::consts::FRAC_PI_2
            } else {
                0.0
            };
            let (stone, base_roll) = {
                let guard = RenderContext::lock(&render_ctx);
                (
                    StoneGeometryBuf {
                        planes: guard.active_planes.to_vec(),
                        tools: guard.active_tools.to_vec(),
                        // Bookkeeping for the facet map and the finish; the solid picture
                        // needs neither.
                        placements: Vec::new(),
                        frosted: Vec::new(),
                        preform_plane_count: guard.active_preform_planes,
                    },
                    guard.camera_roll + quarter_turn,
                )
            };
            if stone.planes.is_empty() {
                clear(&ui, &question);
                return;
            }
            if let Err(refused) = worker.submit(PoseRequest {
                asked: question.ask(),
                stone,
                base_roll,
                axes: super::selected_axes(&ui, fallback_axis),
                start_deg: params::clamp_angle_deg(f64::from(model.get_start_angle_deg())),
                end_deg: params::clamp_angle_deg(f64::from(model.get_end_angle_deg())),
                width,
                height,
            }) {
                // The next change of the section asks again.
                let sentence = refusal_sentence(
                    "The Start and End pictures could not be drawn",
                    &refused.error,
                );
                show(&ui, Vec::new(), &sentence);
            }
        });
}

/// Puts the finished pictures on `TiltVideoExportModel.pose_previews` and the note on
/// `pose_preview_note`.
fn show(ui: &MainWindow, pictures: Vec<AxisPictures>, note: &str) {
    ui.global::<TiltVideoExportModel>()
        .set_pose_preview_note(note.into());
    let rows: Vec<TiltPosePreview> = pictures
        .into_iter()
        .map(|axis| TiltPosePreview {
            axis_index: i32::try_from(axis.axis_index).unwrap_or(0),
            start: slint::Image::from_rgba8(axis.start),
            end: slint::Image::from_rgba8(axis.end),
        })
        .collect();
    ui.global::<TiltVideoExportModel>()
        .set_pose_previews(Rc::new(VecModel::from(rows)).into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use pleochroma::geometry::plane::GpuFacetPlane;
    use slint::Model;

    /// A unit cube's six faces.
    fn cube() -> StoneGeometryBuf {
        StoneGeometryBuf {
            planes: [
                Vec3::X,
                Vec3::NEG_X,
                Vec3::Y,
                Vec3::NEG_Y,
                Vec3::Z,
                Vec3::NEG_Z,
            ]
            .into_iter()
            .map(|n| GpuFacetPlane::try_new(n, -0.5).expect("a valid cube face"))
            .collect(),
            ..StoneGeometryBuf::default()
        }
    }

    #[test]
    fn the_pictures_have_the_pixels_of_the_screen() {
        for (scale, edge) in [
            (1.0, 120),
            (1.25, 150),
            (1.5, 180),
            (2.0, 240),
            (0.1, 32),
            (10.0, 1024),
            (f32::NAN, 32),
        ] {
            assert_eq!(picture_edge(120.0, scale), edge, "{scale}");
        }
        for ((width, height, edge), size) in [
            ((1920, 1080, 120), (120, 67)),
            ((1920, 1080, 240), (240, 135)),
            ((720, 1280, 240), (135, 240)),
            ((1024, 1024, 180), (180, 180)),
            ((8192, 128, 120), (120, 32)),
            ((128, 8192, 120), (32, 120)),
            ((0, 0, 120), (120, 120)),
        ] {
            assert_eq!(picture_size(width, height, edge), size, "{width}x{height}");
        }
    }

    /// A request for the cube from `start_deg` to `end_deg` about the first axis.
    fn angles(stone: StoneGeometryBuf, start_deg: f64, end_deg: f64) -> PoseRequest {
        PoseRequest {
            asked: Asked::always(),
            stone,
            base_roll: 0.0,
            axes: vec![0],
            start_deg,
            end_deg,
            width: 32,
            height: 32,
        }
    }

    #[test]
    fn one_stone_is_built_once_for_many_angles() {
        let cache = Mutex::new(MeshCache::default());
        let builds = || cache.lock().unwrap().build_count();
        let _ = draw_request(&cache, &angles(cube(), -30.0, 30.0));
        let _ = draw_request(&cache, &angles(cube(), -40.0, 40.0));
        assert_eq!(builds(), 1);
        let mut moved = cube();
        moved.planes[0] = GpuFacetPlane::try_new(Vec3::X, -0.4).expect("a valid cube face");
        let _ = draw_request(&cache, &angles(moved, -30.0, 30.0));
        assert_eq!(builds(), 2);
        forget_meshes(&cache);
        assert_eq!(builds(), 0);
        let _ = draw_request(&cache, &angles(cube(), -30.0, 30.0));
        assert_eq!(builds(), 1);
    }

    #[test]
    fn a_failed_drawing_leaves_a_usable_cache() {
        let cache = Mutex::new(MeshCache::default());
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _held = cache.lock().unwrap();
            panic!("x");
        }));
        assert!(panicked.is_err());
        forget_meshes(&cache);
        let (pictures, note) = draw_request(&cache, &angles(cube(), -30.0, 30.0));
        assert_eq!(pictures.len(), 1);
        assert_eq!(note, "");
    }

    #[test]
    fn a_late_picture_of_the_earlier_stone_is_dropped() {
        let question = Question::default();
        let first = question.ask();
        let drawn = || draw_with_note(&mut MeshCache::default(), &angles(cube(), 0.0, 10.0));
        let land = |asked: &Asked| {
            let (pictures, note) = drawn();
            landed(asked, pictures, note).map(|(pictures, _)| pictures.len())
        };
        assert_eq!(land(&first), Some(1));
        let second = question.ask();
        assert_eq!(land(&first), None);
        assert_eq!(land(&second), Some(1));
        question.withdraw();
        assert_eq!(land(&second), None);
    }

    #[test]
    fn a_stone_that_goes_takes_its_pictures_and_its_question() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<TiltVideoExportModel>();
            let question = Question::default();
            let (pictures, _) =
                draw_with_note(&mut MeshCache::default(), &angles(cube(), 0.0, 10.0));
            show(&ui, pictures, "note");
            assert_eq!(model.get_pose_previews().row_count(), 1);
            assert_eq!(model.get_pose_preview_note(), "note");

            let asked = question.ask();
            clear(&ui, &question);

            assert_eq!(model.get_pose_previews().row_count(), 0);
            assert_eq!(model.get_pose_preview_note(), "");
            assert!(!asked.still_wanted());
        });
    }

    #[test]
    fn a_refused_worker_is_said_in_the_section() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let ctx = Arc::new(Mutex::new(RenderContext::default()));
            setup(&ui, &ctx);
            let fault = crate::harness_support::refuse_next_thread("tilt-pose-previews");
            let model = ui.global::<TiltVideoExportModel>();
            model.invoke_request_pose_previews(0);

            assert!(fault.reached());
            let note = model.get_pose_preview_note();
            assert!(
                note.starts_with("The Start and End pictures could not be drawn"),
                "{note}"
            );
            assert_eq!(model.get_pose_previews().row_count(), 0);
        });
    }

    #[test]
    fn a_drawing_that_fails_is_said_while_it_is_wanted() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<TiltVideoExportModel>();
            let question = Question::default();
            let outdated = question.ask();
            let wanted = question.ask();

            model.set_pose_preview_note("old".into());
            land_failure(&ui, &outdated);
            assert_eq!(model.get_pose_preview_note(), "old");

            land_failure(&ui, &wanted);
            assert_eq!(
                model.get_pose_preview_note(),
                "The Start and End pictures could not be drawn."
            );
            assert_eq!(model.get_pose_previews().row_count(), 0);
        });
    }

    #[test]
    fn every_axis_gets_a_start_and_an_end_picture_of_the_requested_size() {
        let request = PoseRequest {
            asked: Asked::always(),
            stone: cube(),
            base_roll: 0.0,
            axes: vec![0, 2],
            start_deg: -30.0,
            end_deg: 30.0,
            width: 48,
            height: 32,
        };
        let pictures = draw_all(&mut MeshCache::default(), &request).expect("a small size");
        assert_eq!(pictures.len(), 2);
        assert_eq!(pictures[1].axis_index, 2);
        for axis in &pictures {
            for picture in [&axis.start, &axis.end] {
                assert_eq!((picture.width(), picture.height()), (48, 32));
            }
        }
    }

    /// The pictures frame the stone as the frames do: centred at the video's fitted distance,
    /// and the face-up picture of every axis keeps the first axis's eye.
    #[test]
    fn the_pictures_frame_the_stone_centred_at_the_videos_distance() {
        let request = PoseRequest {
            asked: Asked::always(),
            stone: cube(),
            base_roll: 0.0,
            axes: vec![1, 3],
            start_deg: 0.0,
            end_deg: 0.0,
            width: 32,
            height: 32,
        };
        let distance = video_distance(&request.stone.planes, 32, 32);
        let eye = |axis: usize| {
            let (yaw, pitch) = camera_pose_for_axis_tilt(axis, 0.0);
            frame_camera(&request, distance, axis, yaw, pitch)
                .expect("the video's pose is a valid camera")
                .origin
        };
        assert!((eye(1).length() - distance).abs() < 1e-4);
        assert!(eye(1).distance(eye(3)) < 2e-5);
    }

    /// A picture size the rasterizer refuses draws no picture for
    /// the axis, instead of a silent 0 x 0 one.
    ///
    /// Fails while `draw` builds the rasterizer with `SolidRasterizer::new`, which gives an empty
    /// 0 x 0 frame for the over-limit size and one picture pair per axis, or while the refusal is
    /// dropped instead of reaching the section's note.
    #[test]
    fn a_refused_picture_size_draws_no_axis_pictures_and_says_why() {
        let request = PoseRequest {
            asked: Asked::always(),
            stone: cube(),
            base_roll: 0.0,
            axes: vec![0, 2],
            start_deg: 0.0,
            end_deg: 10.0,
            width: u32::MAX,
            height: u32::MAX,
        };
        let (pictures, note) = draw_with_note(&mut MeshCache::default(), &request);
        assert!(pictures.is_empty());
        assert!(
            note.contains("cannot be drawn") && note.contains("4294967295"),
            "{note}"
        );
        let request = PoseRequest {
            width: 48,
            height: 32,
            ..request
        };
        let (pictures, note) = draw_with_note(&mut MeshCache::default(), &request);
        assert_eq!(pictures.len(), 2);
        assert_eq!(note, "", "a size that draws has no note");
    }

    #[test]
    fn a_refused_thread_is_asked_for_again_by_the_next_request() {
        let (send, shown) = std::sync::mpsc::channel();
        let worker = pose_worker(
            move |_, pictures, _| {
                let _ = send.send(pictures.len());
            },
            |_| {},
        );
        let request = || PoseRequest {
            asked: Asked::always(),
            stone: cube(),
            base_roll: 0.0,
            axes: vec![0],
            start_deg: 0.0,
            end_deg: 10.0,
            width: 32,
            height: 32,
        };
        let fault = crate::harness_support::refuse_next_thread("tilt-pose-previews");
        assert!(worker.submit(request()).is_err());
        assert!(fault.reached());
        assert!(worker.submit(request()).is_ok());
        assert_eq!(
            shown.recv_timeout(std::time::Duration::from_secs(10)),
            Ok(1)
        );
    }

    #[test]
    fn an_open_stone_draws_no_pictures() {
        let mut stone = cube();
        stone.planes.truncate(3);
        let request = PoseRequest {
            asked: Asked::always(),
            stone,
            base_roll: 0.0,
            axes: vec![0],
            start_deg: 0.0,
            end_deg: 10.0,
            width: 32,
            height: 32,
        };
        let (pictures, note) = draw_with_note(&mut MeshCache::default(), &request);
        assert!(pictures.is_empty(), "an open stone draws no axis pictures");
        assert_eq!(note, "", "an open stone is not a size refusal");
    }
}
