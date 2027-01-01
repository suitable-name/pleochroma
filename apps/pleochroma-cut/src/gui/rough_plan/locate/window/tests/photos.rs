//! Which photos fit a camera, and what the window does with one that does not.

use super::super::flow::{prepare_align, prepare_solve};
use super::*;
use crate::locate_io::overlay::{KIND_REPROJECTION, PATH_PREDICTED};

const MISFIT: &str = "2000 x 1000 px does not fit the rig's 4000 x 3000 px";

/// Marks on a reduced copy of a photo give the same point as marks on the photo itself.
#[test]
fn marks_on_a_reduced_copy_solve_to_the_same_point() {
    let old = bench_rig();
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a box");
    let target = DVec3::new(0.8, -0.5, 0.3);
    let fractions = [0, 4].map(|view| {
        let pose = &old.views[view];
        let [x, y] = pose.project(target).expect("in front").to_array();
        [
            pleochroma::cast::f64_to_f32(x / 4000.0),
            pleochroma::cast::f64_to_f32(y / 3000.0),
        ]
    });
    for size in [[4000, 3000], [2000, 1500]] {
        let mut state = State::new();
        state.adopt_rigs(vec![old.clone()]);
        for (view, fraction) in [0, 4].into_iter().zip(fractions) {
            state.photos[view] = Some(photo_of("view.png", size));
            state.active = view;
            assert_eq!(state.click_marks(fraction), Ok(true));
        }
        let solution = pipeline::solve(&mesh, &old, Rigid::IDENTITY, &state.marks).expect("solved");
        let pipeline::Found::Point(located) = &solution.found else {
            panic!("a point");
        };
        assert!(
            (located.point_vec() - target).length() < 1e-3,
            "{size:?}: {located:?}"
        );
    }
}

#[test]
fn a_photo_of_another_shape_is_refused_and_named() {
    let old = bench_rig();
    let mut state = State::new();
    state.adopt_rigs(vec![old.clone()]);
    state.photos[0] = Some(photo_of("small.png", [2000, 1000]));
    assert_eq!(state.photo_problem(0).as_deref(), Some(MISFIT));
    assert_eq!(state.canvas_size(0), [2000, 1000]);
    assert_eq!(state.click_marks([0.5, 0.5]), Err(MISFIT.to_owned()));
    assert_eq!(state.marks.summary(0), "");

    state.photos[0] = Some(photo_of("copy.png", [2000, 1500]));
    assert_eq!(state.photo_problem(0), None);
    assert_eq!(state.canvas_size(0), [4000, 3000]);
    assert_eq!(state.click_marks([0.5, 0.5]), Ok(true));

    state.photos[0] = None;
    assert_eq!(state.photo_problem(0), None);
    assert_eq!(state.canvas_size(0), [1, 1]);
    assert_eq!(state.click_marks([0.5, 0.5]), Ok(false));
    state.photos[0] = Some(photo_of("small.png", [2000, 1000]));
    state.job = Some(1);
    assert_eq!(state.click_marks([0.5, 0.5]), Ok(false));

    let mut loose = State::new();
    loose.photos[0] = Some(photo_of("small.png", [2000, 1000]));
    assert_eq!(loose.photo_problem(0), None);
    assert_eq!(loose.canvas_size(0), [2000, 1000]);
    assert_eq!(loose.click_marks([0.5, 0.5]), Ok(true));
    loose.adopt_rigs(vec![old.clone()]);
    assert_eq!(
        loose.marked_misfit(),
        Some(format!("View \"+X upper\": {MISFIT}"))
    );
    let mut wide = old.clone();
    wide.views[0].image_size = [2000, 1000];
    loose.adopt_rigs(vec![wide]);
    assert_eq!(loose.marked_misfit(), None);

    let mut unmarked = State::new();
    unmarked.adopt_rigs(vec![old]);
    unmarked.photos[1] = Some(photo_of("small.png", [2000, 1000]));
    assert_eq!(unmarked.marked_misfit(), None);
}

#[test]
fn loading_and_solving_refuse_a_photo_of_another_shape() {
    on_ui_thread(|| {
        let host = create().expect("the locate window is built");
        host.state.borrow_mut().adopt_rigs(vec![bench_rig()]);
        push_all(&host);
        let load = |name: &str, full_size: [u32; 2]| {
            let decoded = Decoded {
                buffer: SharedPixelBuffer::<Rgba8Pixel>::new(4, 4),
                full_size,
            };
            let asked = host.state.borrow().photo_questions[0].ask();
            let photo = Photo::new(PathBuf::from(name), decoded);
            photo_ready(&host, 0, &asked, Ok(photo));
        };
        let error = || host.window.get_error_text().to_string();
        let status = || host.window.get_status_text().to_string();
        let file = || {
            host.window
                .get_slots()
                .row_data(0)
                .map(|row| row.file.to_string())
        };

        load("IMG_0.jpg", [4000, 3000]);
        load("IMG_1.jpg", [2000, 1000]);
        assert_eq!(
            error(),
            "IMG_1.jpg is 2000 x 1000 px, but the view \"+X upper\" of the rig is 4000 x 3000 px. Use a photo of the same shape, or correct the image size of the view in Edit Rigs..."
        );
        assert_eq!(status(), "");
        assert_eq!(file().as_deref(), Some("IMG_0.jpg"));

        load("IMG_2.jpg", [2000, 1500]);
        assert_eq!(status(), "Loaded IMG_2.jpg (2000 x 1500 px).");

        {
            let mut state = host.state.borrow_mut();
            for view in [0, 1] {
                for at in [[0.1, 0.1], [0.2, 0.1], [0.2, 0.2]] {
                    state.marks.click(view, MarkLayer::Outline, at);
                }
            }
            state.alignment = Some(Alignment {
                transform: Rigid::IDENTITY,
                scan: hull::scan_of(5),
            });
            state.photos[0] = Some(photo_of("small.png", [2000, 1000]));
        }
        let refusal = format!("View \"+X upper\": {MISFIT}");
        assert_eq!(prepare_align(&host).err(), Some(refusal.clone()));
        assert_eq!(prepare_solve(&host).err(), Some(refusal));
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_photo_that_does_not_fit_shows_no_solution_and_its_own_size() {
    on_ui_thread(|| {
        let rig = bench_rig();
        let host = create().expect("the locate window is built");
        {
            let mut state = host.state.borrow_mut();
            state.adopt_rigs(vec![rig.clone()]);
            assert!(state.install_solution(&rig, point_solution(&rig)));
            state.alignment = Some(Alignment {
                transform: Rigid::IDENTITY,
                scan: hull::scan_of(5),
            });
        }
        let shown = |size: [u32; 2]| {
            host.state.borrow_mut().photos[0] = Some(photo_of("view.png", size));
            push_canvas(&host);
            (
                host.window.get_image_w(),
                host.window.get_image_h(),
                host.window
                    .get_markers()
                    .iter()
                    .any(|marker| marker.kind == KIND_REPROJECTION),
                host.window
                    .get_paths()
                    .iter()
                    .any(|path| path.kind == PATH_PREDICTED),
            )
        };
        let fitting = shown([2000, 1500]);
        assert_eq!((fitting.0, fitting.1, fitting.2), (4000, 3000, true));
        assert_eq!(shown([2000, 1000]), (2000, 1000, false, false));
        host.state.borrow_mut().photos[0] = None;
        push_canvas(&host);
        assert_eq!(
            (host.window.get_image_w(), host.window.get_image_h()),
            (1, 1)
        );
        crate::gui::window_local::release_all();
    });
}
