// Camera ray-generation kernel -- driven by `renderer::gpu::camera_check`.
//
// Translation of `optics::raytracer::Camera::new` (pose -> screen-space basis) and
// `Camera::generate_ray` (screen coordinates + jitter -> world-space ray), run per case as the
// CPU renderer runs them per frame and sample.
//
// The pose becomes the `camera` record in `main`, as `Camera::new` and the host fill the
// megakernel's `camera` uniform. `generate_camera_ray` below is the megakernel's function of
// `transport_bounce/07_camera_and_mode_selection.wgsl` with the same text: the host test
// `same_named_functions_agree_everywhere_they_are_defined` compares the two bodies, so the
// kernel checks the shipped ray generation, not a copy. Every screen position of the case grid
// is a whole pixel, so `main` passes the row-major pixel index the megakernel decodes.
//
// Each case is self-contained (no shared uniform state), so one dispatch sweeps a grid of
// `(yaw, pitch, distance, fov_deg, screen_x, screen_y, width, height, jitter_x, jitter_y)`
// tuples, including adversarial ones (near-polar pitch where `Camera::new`'s `world_up` branch
// flips, screen corners, jitter at its `[-0.5, 0.5)` extremes), generated on the CPU side.

struct CameraRayCase {
    yaw: f32,
    pitch: f32,
    distance: f32,
    fov_deg: f32,
    screen_x: f32,
    screen_y: f32,
    width: f32,
    height: f32,
    jitter_x: f32,
    jitter_y: f32,
    _pad0: f32,
    _pad1: f32,
}

struct GpuRay {
    origin: vec3<f32>,
    dir: vec3<f32>,
}

@group(0) @binding(0) var<storage, read> cases: array<CameraRayCase>;
@group(0) @binding(1) var<storage, read_write> out_rays: array<GpuRay>;

const PI: f32 = 3.14159265358979323846;

// The fields of the megakernel's `camera` uniform that `generate_camera_ray` reads.
struct CameraRecord {
    origin: vec3<f32>,
    forward: vec3<f32>,
    right: vec3<f32>,
    up: vec3<f32>,
    width: f32,
    height: f32,
    fov_tan: f32,
}

var<private> camera: CameraRecord = CameraRecord();

struct RayGen {
    origin: vec3<f32>,
    dir: vec3<f32>,
}

fn generate_camera_ray(pixel: u32, jx: f32, jy: f32) -> RayGen {
    let x = f32(pixel % u32(camera.width));
    let y = f32(pixel / u32(camera.width));
    let aspect = camera.width / camera.height;
    let u = ((x + jx) / camera.width - 0.5) * 2.0 * aspect * camera.fov_tan;
    let v = (0.5 - (y + jy) / camera.height) * 2.0 * camera.fov_tan;
    let dir = normalize(camera.forward + camera.right * u + camera.up * v);
    return RayGen(camera.origin, dir);
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if (idx >= arrayLength(&cases)) {
        return;
    }
    let c = cases[idx];

    // Camera::new
    let cos_p = cos(c.pitch);
    let sin_p = sin(c.pitch);
    let cos_y = cos(c.yaw);
    let sin_y = sin(c.yaw);

    let origin = vec3<f32>(c.distance * cos_p * sin_y, c.distance * sin_p, c.distance * cos_p * cos_y);
    let forward = normalize(-origin);
    // Mirrors `Camera::new`'s own `right` in full. Exactly at the pole (`abs(cos_p) < 1e-4`)
    // the cross product degenerates and `right` follows the yaw circle's tangent, signed by the
    // pole. Past +/-90 deg of pitch (`cos_p < 0.0`) the camera is over the pole and `+Y` would
    // flip `right`, so the CPU uses `-Y` there to keep `right` continuous through the pole.
    var right = vec3<f32>(0.0, 0.0, 0.0);
    if (abs(cos_p) < 1e-4) {
        right = vec3<f32>(cos_y, 0.0, -sin_y) * sign(sin_p);
    } else {
        let world_up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, -1.0, 0.0), cos_p < 0.0);
        right = normalize(cross(forward, world_up));
    }
    let up = normalize(cross(right, forward));
    let fov_tan = tan((c.fov_deg * PI / 180.0) * 0.5);
    camera = CameraRecord(origin, forward, right, up, c.width, c.height, fov_tan);

    // Camera::generate_ray, through the megakernel's function.
    let pixel = u32(c.screen_y) * u32(c.width) + u32(c.screen_x);
    let ray = generate_camera_ray(pixel, c.jitter_x, c.jitter_y);

    out_rays[idx].origin = ray.origin;
    out_rays[idx].dir = ray.dir;
}
