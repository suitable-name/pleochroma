//! A sample of the optical image against hand numbers, the chain's own leaves and the
//! area figures of a pose.

use glam::Vec3;

use super::{
    super::{
        appearance::AppearanceSink,
        chain::trace_cell_within_segments,
        frame::{PoseFrame, silhouette_half_extent},
        pose::trace_pose_ledger,
        test_stones::{designs, plate, roof},
    },
    *,
};
use crate::{
    color::metrics::{OpticalImage, OpticalImageRequest, evaluate_optical_image, metric_sky},
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::StoneGeometry},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, LightingPreset, camera::FACE_UP_PITCH},
    },
};

/// The Grading tray with a head of `head_deg` degrees; 0 is no head.
fn tray(head_deg: f32) -> EnvironmentSource<'static> {
    LightingPreset::IsoHemisphere
        .studio(1.0, 0.85, 0.95)
        .with_head_shadow(head_deg)
}

fn image(
    camera: &Camera,
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    (size, projection, origin): (u32, Option<[u32; 2]>, Option<[u32; 2]>),
) -> OpticalImage {
    let request = OpticalImageRequest {
        camera,
        width: size,
        height: size,
        samples: 1,
        projection_size: projection,
        tile_origin: origin,
        geometry: StoneGeometry::planes_only(planes),
        finishes: &[],
        material,
        environment,
        want_fire: true,
        want_scintillation: false,
        pose: None,
    };
    evaluate_optical_image(&request, || false).expect("a valid request")
}

/// A ray straight down onto the roof's table returns straight up after two total
/// reflections. With the head at the eye all of it is blocked; without, the pixel is lit.
///
/// Hand numbers for the index 1.54 at normal incidence: `R0 = (0.54 / 2.54)^2 = 0.045198` is
/// reflected off the table as glare, and the rest, `1 - R0`, comes back through the stone
/// (what the table holds back inside returns by the same two reflections). The dome is 1
/// straight up. Fails when the head is not at the sample's eye, or the energy is not `w L V`.
#[test]
fn a_pixel_on_the_roof_table_is_observer_shadow_with_a_head_and_brilliance_without() {
    let stone = roof(1.54);
    // The one pixel of a 2 x 2 projection at (1, 1) looks straight along `forward`, down
    // through x = 0.3, beside the ridge.
    let camera = Camera {
        origin: Vec3::new(0.3, 5.0, 0.0),
        forward: Vec3::NEG_Y,
        right: Vec3::X,
        up: Vec3::NEG_Z,
        fov_tan: 0.1,
    };
    let frame = (1, Some([2, 2]), Some([1, 1]));
    let with = image(&camera, &stone.planes, &stone.material, tray(16.0), frame);
    let pixel = with.pixels[0];
    assert_eq!(pixel.classes, [0, 1, 0, 0]);
    assert_eq!(pixel.centre.reason, ExtinctionReason::ObserverShadow);
    assert_eq!(pixel.centre.entry_facet, Some(0));
    assert_eq!(pixel.centre.exit_facet, Some(0));
    assert_eq!(pixel.centre.bounces, 2);
    assert!(pixel.energy_brilliance.abs() < 1.0e-6 && pixel.energy_glare.abs() < 1.0e-6);

    let without = image(&camera, &stone.planes, &stone.material, tray(0.0), frame);
    let pixel = without.pixels[0];
    assert_eq!(pixel.classes, [0, 0, 1, 0]);
    assert_eq!(pixel.centre.reason, ExtinctionReason::None);
    let reflectance = 0.045_198_f32;
    assert!(
        (pixel.energy_brilliance - (1.0 - reflectance)).abs() < 2.0e-3,
        "{}",
        pixel.energy_brilliance
    );
    assert!(
        (pixel.energy_glare - reflectance).abs() < 1.0e-4,
        "{}",
        pixel.energy_glare
    );
}

/// Under an environment without white, a see-through sample is still a window and every
/// other sample is dark for want of light, with energies of zero.
///
/// The ray runs straight down: through the plate most of it leaves by the back, through the
/// roof it returns. Fails when such a sample reads a light, or words another reason.
#[test]
fn without_a_sky_only_windows_are_told_from_dark_samples() {
    let ray = Ray {
        origin: Vec3::new(0.3, 5.0, 0.0),
        dir: Vec3::NEG_Y,
    };
    let dark = ImageLight::new(None, Vec3::Y);
    let mut buffers = SampleBuffers::new();
    for (stone, class) in [
        (plate(1.54), SampleClass::Window),
        (
            roof(1.54),
            SampleClass::Extinct(ExtinctionReason::InsufficientIllumination),
        ),
    ] {
        let eval = stone.prepare();
        let sample = dark
            .sample(&eval, ray, false, &mut buffers)
            .expect("the ray meets the stone");
        assert_eq!(sample.class, class);
        assert_eq!(sample.energy_brilliance.to_bits(), 0);
        assert_eq!(sample.energy_glare.to_bits(), 0);
        assert!(sample.spread_deg.is_none(), "Fire was not asked for");
    }
}

/// The reason of a dark sample: the head where it blocks at least what is lost elsewhere,
/// the unfollowed share where it is the largest loss, else want of light.
///
/// Each budget is dark (nothing comes through the stone) with a small leak. Fails when the
/// order of the reasons changes.
#[test]
fn the_reason_of_a_dark_sample_follows_its_largest_loss() {
    let lit = ImageLight::new(Some((Sky::standard(), Head::none())), Vec3::Y);
    let dark = |h: f32, d: f32, u: f32| CellBudget {
        b: 0.0,
        g: 0.0,
        h,
        k: 0.05,
        d,
        u,
        t: 0.0,
    };
    for (budget, reason) in [
        (dark(0.8, 0.1, 0.05), ExtinctionReason::ObserverShadow),
        (dark(0.1, 0.2, 0.6), ExtinctionReason::BounceBudget),
        (
            dark(0.1, 0.6, 0.2),
            ExtinctionReason::InsufficientIllumination,
        ),
    ] {
        assert_eq!(lit.class_of(&budget), SampleClass::Extinct(reason));
    }
}

/// A hit whose light is still under way is dark for the bounce budget and keeps what is
/// known of it.
///
/// The Roof of index 1.54 is entered straight down at x = 0.3 and the chain is stopped after
/// one internal segment, at the first slope: the table's reflection
/// `R0 = (0.54 / 2.54)^2 = 0.045198` is the one leaf, and `1 - R0` is unresolved. No leaf
/// left through the stone, so there is no exit facet, no reflection, no returned energy and no
/// Fire. The control is the same ray with the full limits, which is lit. Fails when an
/// unresolved hit is dropped, loses its entry facet or is worded as another kind of dark.
#[test]
fn an_unresolved_hit_is_dark_for_the_bounce_budget_and_keeps_its_entry() {
    let stone = roof(1.54);
    let eval = stone.prepare();
    let ray = Ray {
        origin: Vec3::new(0.3, 5.0, 0.0),
        dir: Vec3::NEG_Y,
    };
    let light = ImageLight::new(Some((Sky::standard(), Head::none())), Vec3::Y);
    let mut buffers = SampleBuffers::new();
    let sample = light
        .sample_traced(&eval, ray, true, &mut buffers, |eval, ray, cells| {
            trace_cell_within_segments(1, eval, ray, cells)
        })
        .expect("the ray meets the stone");
    let reflectance = 0.045_198_f32;
    assert_eq!(
        sample.class,
        SampleClass::Extinct(ExtinctionReason::BounceBudget)
    );
    assert_eq!(sample.detail.reason, ExtinctionReason::BounceBudget);
    assert_eq!(sample.detail.entry_facet, Some(0));
    assert_eq!(sample.detail.exit_facet, None);
    assert_eq!(sample.detail.bounces, 0);
    assert_eq!(sample.energy_brilliance.to_bits(), 0);
    assert!(
        (sample.energy_glare - reflectance).abs() < 1.0e-4,
        "{}",
        sample.energy_glare
    );
    assert!(sample.spread_deg.is_none(), "Fire is rejected");

    let full = light
        .sample(&eval, ray, true, &mut buffers)
        .expect("the ray meets the stone");
    assert_eq!(full.class, SampleClass::Lit);
}

/// Every pixel of a perspective picture has its head at its own eye and its dome about
/// the camera's axis.
///
/// The expected class and returned light of a pixel are the cell budget of the chain's own
/// trace of its ray. A head on the camera's axis must read some pixel otherwise, and it does:
/// the two slopes of the Roof send light in its cross-section straight back the way it came,
/// and the index 2.42 keeps both reflections total up to 30 degrees off the axis. Near the
/// middle row, more than 18 degrees off the axis, the returned light is therefore inside the
/// head at the pixel's eye and outside a 16 degree head on the axis. The view is 26.6 degrees
/// to each side. Fails when the image puts the head on the axis.
#[test]
fn every_pixel_of_a_perspective_image_has_its_head_at_its_own_eye() {
    let stone = roof(2.42);
    let camera = Camera {
        origin: Vec3::new(0.0, 1.5, 0.0),
        forward: Vec3::NEG_Y,
        right: Vec3::X,
        up: Vec3::NEG_Z,
        fov_tan: 0.5,
    };
    let picture = image(
        &camera,
        &stone.planes,
        &stone.material,
        tray(16.0),
        (33, None, None),
    );
    let eval = stone.prepare();
    let (sky, head, axis) = (Sky::standard(), Head::soft(16.0), -camera.forward);
    let mut cells = CellBuffers::new(false);
    let mut told_apart = 0;
    for (y, row) in (0..33_u32).zip(picture.pixels.chunks(33)) {
        for (x, pixel) in (0..33_u32).zip(row) {
            let ray = camera.generate_ray(x as f32, y as f32, 33.0, 33.0, 0.0, 0.0);
            let CellOutcome::Traced { unresolved } = trace_cell(&eval, ray, &mut cells) else {
                assert_eq!(pixel.hits, 0, "{x},{y}");
                continue;
            };
            let read = |eye: Vec3| cell_budget(&cells.leaves, unresolved, &sky, axis, eye, head);
            let (own, on_axis) = (read(-ray.dir), read(axis));
            let classes = match own.class() {
                CellClass::Window => [1, 0, 0, 0],
                CellClass::Extinct { .. } => [0, 1, 0, 0],
                CellClass::Lit => [0, 0, 1, 0],
            };
            assert_eq!(pixel.classes, classes, "{x},{y}");
            assert!(
                (pixel.energy_brilliance - own.t).abs() < 1.0e-5,
                "{x},{y}: {} {}",
                pixel.energy_brilliance,
                own.t
            );
            told_apart +=
                u32::from(own.class() != on_axis.class() || (own.t - on_axis.t).abs() > 0.1);
        }
    }
    assert!(told_apart > 0, "no pixel tells the two heads apart");
}

/// With one sample per pixel the Fire sum of a pixel is the dispersion of the main leaf
/// of its ray, bit for bit, and a sample without a paired main leaf is rejected.
///
/// The leaf and its path come from the chain itself. Fails when the sum is weighted, or read
/// from another leaf or ray.
#[test]
fn the_fire_of_a_pixel_is_the_spread_of_its_main_leaf() {
    let camera = Camera::new(0.6, 0.9, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let material = GemMaterial::diamond();
    for (name, planes) in designs() {
        let picture = image(&camera, &planes, &material, tray(16.0), (24, None, None));
        let eval =
            PreparedEval::new(StoneGeometry::planes_only(&planes), &material).expect("planes");
        let mut cells = CellBuffers::new(false);
        let (mut paired, mut unpaired) = (0_u32, 0_u32);
        for (y, row) in (0..24_u32).zip(picture.pixels.chunks(24)) {
            for (x, pixel) in (0..24_u32).zip(row) {
                let ray = camera.generate_ray(x as f32, y as f32, 24.0, 24.0, 0.0, 0.0);
                if trace_cell(&eval, ray, &mut cells) == CellOutcome::Miss {
                    assert_eq!(pixel.hits, 0, "{name} {x},{y}");
                    continue;
                }
                let spread = main_leaf_of(&cells.leaves).and_then(|leaf| {
                    let start = usize::from(leaf.path_start);
                    let path = &cells.facets[start..start + usize::from(leaf.path_len)];
                    leaf_dispersion(eval.stone(), &eval, ray, leaf, path)
                });
                let expected = spread.map_or((0.0_f32, 0, 1), |delta| (delta, 1, 0));
                assert_eq!(
                    (
                        pixel.fire_sum_deg.to_bits(),
                        pixel.fire_qualified,
                        pixel.fire_rejected
                    ),
                    (expected.0.to_bits(), expected.1, expected.2),
                    "{name} {x},{y}"
                );
                paired += expected.1;
                unpaired += expected.2;
            }
        }
        assert!(paired > 0, "{name}: {paired} paired, {unpaired} unpaired");
    }
}

/// A dome that stays with the viewer is built about the frame's axis, and the head sits
/// at the sample's eye.
///
/// One leaf, the light the plate's table reflects, is read by two samples whose eyes are 15
/// and 17 degrees from it, in the soft edge of a 16 degree head. Without a head both read the
/// same light; with it they differ; about an axis below the leaf it reads nothing from the
/// same eye. Fails when the dome is built about the eye.
#[test]
fn the_image_reads_the_dome_about_the_frames_axis() {
    let stone = plate(1.54);
    let eval = stone.prepare();
    let ray = Ray {
        origin: Vec3::new(0.3, 5.0, 0.0),
        dir: Vec3::NEG_Y,
    };
    let mut cells = CellBuffers::new(false);
    assert_ne!(trace_cell(&eval, ray, &mut cells), CellOutcome::Miss);
    let glare: Vec<Leaf> = cells
        .leaves
        .iter()
        .copied()
        .filter(|leaf| leaf.kind == LeafKind::Glare)
        .collect();
    assert_eq!(glare.len(), 1);
    let at = |degrees: f32| Vec3::new(degrees.to_radians().sin(), degrees.to_radians().cos(), 0.0);
    let read = |head: Head, axis: Vec3, eye: Vec3| {
        ImageLight::new(Some((Sky::standard(), head)), axis).energies(&glare, eye)[1]
    };
    let (near, far) = (at(15.0), at(17.0));
    assert_eq!(
        read(Head::none(), Vec3::Y, near).to_bits(),
        read(Head::none(), Vec3::Y, far).to_bits()
    );
    let head = Head::soft(16.0);
    let (hidden, shown) = (read(head, Vec3::Y, near), read(head, Vec3::Y, far));
    assert!(hidden < shown, "{hidden} {shown}");
    assert!(read(Head::none(), Vec3::Y, near) > 0.0);
    assert_eq!(read(Head::none(), Vec3::NEG_Y, near).to_bits(), 0);
}

/// The image hands every sample the camera's own axis, not the sample's eye.
///
/// A wide view of the plate from 45 degrees, where the reflection off the table stands at the
/// dome's horizon: each pixel's glare is that of a sample about `-forward`, bit for bit, and
/// for some pixel a dome about its eye gives another value. Fails when the image builds the
/// dome about `-ray.dir`.
#[test]
fn a_perspective_image_builds_its_dome_about_the_camera_axis() {
    let stone = plate(1.54);
    let camera = Camera::new(0.0, std::f32::consts::FRAC_PI_4, 12.0, 60.0)
        .expect("a fixed pose is a valid camera");
    let picture = image(
        &camera,
        &stone.planes,
        &stone.material,
        tray(16.0),
        (32, None, None),
    );
    let eval = stone.prepare();
    let mut buffers = SampleBuffers::new();
    let (mut seen, mut other) = (0, 0);
    for (y, row) in (0..32_u32).zip(picture.pixels.chunks(32)) {
        for (x, pixel) in (0..32_u32).zip(row) {
            let ray = camera.generate_ray(x as f32, y as f32, 32.0, 32.0, 0.0, 0.0);
            let glare = |axis: Vec3, buffers: &mut SampleBuffers| {
                ImageLight::new(metric_sky(&tray(16.0)), axis)
                    .sample(&eval, ray, false, buffers)
                    .map(|sample| sample.energy_glare.to_bits())
            };
            let Some(about_frame) = glare(-camera.forward, &mut buffers) else {
                continue;
            };
            seen += 1;
            assert_eq!(pixel.energy_glare.to_bits(), about_frame, "{x},{y}");
            other += u32::from(glare(-ray.dir, &mut buffers) != Some(about_frame));
        }
    }
    assert!(seen > 0 && other > 0, "{seen} seen, {other} differ");
}

/// A far camera with one sample per pixel on the cells of the table-up
/// pose counts the classes of that pose's area figures, within 1 % of the samples.
///
/// The camera looks down from 1000 half sides, shifted by half a cell, so that pixel `(x, y)`
/// looks at the point of cell `(x, y)`. The reference is the pose tracer and the area sink,
/// not the image. Fails when the image classifies by another rule or sky.
#[test]
fn the_image_agrees_with_the_pose_figures() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let eval = PreparedEval::new(StoneGeometry::planes_only(&planes), &material).expect("planes");
    let ledger = trace_pose_ledger(&eval, 0.0, FACE_UP_PITCH, 48, None, false).expect("a solid");
    let mut sink = AppearanceSink::new(ledger.eye, Sky::standard(), Head::soft(16.0));
    ledger.replay(&mut sink);
    let reading = sink.finish();

    let frame = PoseFrame::of(0.0, FACE_UP_PITCH);
    let half = silhouette_half_extent(eval.outline(), frame);
    let (right, down, forward) = (
        frame.right.as_vec3(),
        frame.down.as_vec3(),
        frame.forward.as_vec3(),
    );
    let distance = 1000.0 * half;
    let half_cell = half / 48.0;
    let camera = Camera {
        origin: (right + down) * half_cell - forward * distance,
        forward,
        right,
        up: -down,
        fov_tan: half / distance,
    };
    let picture = image(&camera, &planes, &material, tray(16.0), (48, None, None));

    let allowed = reading.on_stone / 100;
    assert!(reading.on_stone > 1000, "{}", reading.on_stone);
    let [window, extinct, lit, unclassified] = picture.total.classes;
    for (name, got, expected) in [
        ("hits", picture.total.hits, reading.on_stone),
        ("window", window, reading.counts.window),
        ("extinct", extinct, reading.counts.extinct),
        ("lit", lit, reading.counts.lit),
        ("unclassified", unclassified, 0),
    ] {
        assert!(
            got.abs_diff(expected) <= allowed,
            "{name}: {got} {expected}"
        );
    }
}
