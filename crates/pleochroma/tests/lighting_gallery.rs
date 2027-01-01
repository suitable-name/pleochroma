//! A PNG gallery of the lighting presets, for judging the look by eye rather than by
//! assertion.
//!
//! The standard round brilliant in Diamond, Rutile and Sapphire, face-up and tilted,
//! under the studio ring lights (the reference look) and the three lit models, plus the
//! light tent's free parameters (exposure, key-light elevation). Every image has the
//! app's grey backdrop card behind the stone.
//!
//! The gallery renders on the GPU through the production frame renderer, at full
//! size and a high sample count, so it is ignored by default and takes hours:
//!
//! ```text
//! cargo test -p pleochroma --release --features gpu,hdr --test lighting_gallery -- --ignored --nocapture
//! ```
//!
//! It is resumable: every finished image is written at once, a complete image of the
//! run's size already on disk is kept rather than re-rendered (delete it, or set
//! `PLEOCHROMA_GALLERY_FORCE=1`, to redo it; a damaged one is rendered again), and a lost GPU device -- the renderer's 4 s watchdog trips when a shared
//! integrated GPU stalls, not only on a real driver crash -- re-acquires the GPU and
//! starts that one image over instead of failing the run.
//!
//! `PLEOCHROMA_GALLERY_SIZE` (pixels, square) and `PLEOCHROMA_GALLERY_SPP` (samples per
//! pixel) override the defaults. Images land in `target/tmp/lighting_gallery/`
//! (`CARGO_TARGET_TMPDIR`); the test prints the directory and the seconds each image
//! took, and `index.txt` there lists every image with its settings and what to look
//! for. The small non-ignored test at the bottom keeps the shot description, tone map
//! and PNG encoder exercised on every ordinary test run, on the CPU, at postage-stamp
//! size.

use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{
            BACKDROP_GREY, Camera, DEFAULT_FOV_DEG, EnvironmentSource, LightingPreset, TraceRay,
            build_plane_soa, hash_u32, trace_spectral_ray_with_finish_soa, xyz_to_srgb_gamma,
        },
    },
};
use std::f32::consts::FRAC_PI_2;

#[cfg(feature = "hdr")]
mod gallery_reuse;

const MAX_BOUNCES: u32 = 12;
/// The editor's own default camera distance (with [`DEFAULT_FOV_DEG`] as its field of
/// view), so the gallery matches what the Live Render tab shows.
const CAMERA_DISTANCE: f32 = 2.4;
/// The editor's default key-light pose (azimuth / elevation in degrees).
const DEFAULT_LIGHT_YAW_DEG: f32 = 48.0;
const DEFAULT_LIGHT_PITCH_DEG: f32 = 54.0;

#[derive(Clone, Copy)]
struct View {
    name: &'static str,
    yaw: f32,
    pitch: f32,
}

/// Straight down onto the table -- the batch previews' own top pose.
const TOP: View = View {
    name: "top",
    yaw: 0.0,
    pitch: FRAC_PI_2,
};

#[derive(Clone, Copy)]
struct Shot {
    material: &'static str,
    view: View,
    preset: LightingPreset,
    exposure: f32,
    light_yaw_deg: f32,
    light_pitch_deg: f32,
}

impl Shot {
    const fn standard(material: &'static str, view: View, preset: LightingPreset) -> Self {
        Self {
            material,
            view,
            preset,
            exposure: 1.0,
            light_yaw_deg: DEFAULT_LIGHT_YAW_DEG,
            light_pitch_deg: DEFAULT_LIGHT_PITCH_DEG,
        }
    }

    fn file_name(&self) -> String {
        format!(
            "{}_{}_{}_exp{:.1}_light{:.0}-{:.0}.png",
            slug(self.material),
            self.view.name,
            slug(self.preset.label()),
            self.exposure,
            self.light_yaw_deg,
            self.light_pitch_deg
        )
    }

    fn material(&self) -> GemMaterial {
        // Through the render's size rule (no stone size set is the 7 mm look), so the gallery
        // shows built-in materials as the app renders them.
        pleochroma::render_setup::material_for_stone(
            GemMaterial::by_name(self.material)
                .unwrap_or_else(|| panic!("{} is a built-in material", self.material)),
            0.0,
            &[],
        )
    }

    fn camera(&self) -> Camera {
        Camera::new(
            self.view.yaw,
            self.view.pitch,
            CAMERA_DISTANCE,
            DEFAULT_FOV_DEG,
        )
        .expect("a fixed pose is a valid camera")
    }

    /// The scene's environment, with the grey card behind the stone as in the app's own
    /// pictures.
    const fn environment(&self) -> EnvironmentSource<'static> {
        self.preset
            .studio(
                self.exposure,
                self.light_yaw_deg.to_radians(),
                self.light_pitch_deg.to_radians(),
            )
            .with_backdrop(BACKDROP_GREY)
    }
}

/// Lower-case, non-alphanumerics collapsed to single dashes: a label as a file name.
fn slug(label: &str) -> String {
    let mut out = String::new();
    for c in label.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// Averages accumulated XYZ sums into tightly packed 8-bit sRGB.
fn encode_rgb(accum: &[Vec3], samples_per_pixel: u32) -> Vec<u8> {
    let inv = 1.0 / samples_per_pixel as f32;
    accum
        .iter()
        .flat_map(|xyz| {
            let rgba = xyz_to_srgb_gamma(*xyz * inv);
            [rgba[0], rgba[1], rgba[2]]
        })
        .collect()
}

/// Renders `shot` on the CPU, rows split across every available core -- the smoke
/// test's path.
fn render_cpu(shot: &Shot, size: u32, samples_per_pixel: u32) -> Vec<u8> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let material = shot.material();
    let camera = shot.camera();
    // The camera and the lighting of one picture, as `FrameScene::lit_for_viewer` pairs them.
    let environment = shot.environment().for_viewer(camera.forward);
    let shot_salt = shot
        .file_name()
        .bytes()
        .fold(0x9E37_79B9u32, |h, b| hash_u32(h ^ u32::from(b)));
    let threads = std::thread::available_parallelism().map_or(4, usize::from);
    let dim = size as f32;

    let mut accum = vec![Vec3::ZERO; (size * size) as usize];
    std::thread::scope(|scope| {
        // Spawn every worker before joining any, so the rows really render in parallel.
        let mut handles = Vec::with_capacity(threads);
        for t in 0..threads {
            let (planes, plane_soa, material, camera) = (&planes, &plane_soa, &material, &camera);
            handles.push(scope.spawn(move || {
                let mut thread_rows = Vec::new();
                for y in (u32::try_from(t).expect("a worker index fits u32")..size).step_by(threads)
                {
                    let mut row = Vec::with_capacity(size as usize);
                    for x in 0..size {
                        let pixel = y * size + x;
                        let mut xyz = Vec3::ZERO;
                        for s in 0..samples_per_pixel {
                            let seed =
                                hash_u32(shot_salt ^ hash_u32(pixel ^ hash_u32(s ^ 0x51ED_270B)));
                            let jitter_x = pleochroma::optics::raytracer::unit_from_u32(hash_u32(
                                seed ^ 0xA511_E9B3,
                            ));
                            let jitter_y = pleochroma::optics::raytracer::unit_from_u32(hash_u32(
                                seed ^ 0x63D8_3595,
                            ));
                            let hero_rand =
                                pleochroma::optics::raytracer::unit_from_u32(hash_u32(seed));
                            let ray = camera
                                .generate_ray(x as f32, y as f32, dim, dim, jitter_x, jitter_y);
                            xyz += trace_spectral_ray_with_finish_soa(
                                TraceRay {
                                    initial_ray: ray,
                                    max_bounces: MAX_BOUNCES,
                                    environment,
                                    rng_seed: seed,
                                    hero_rand,
                                },
                                planes,
                                plane_soa,
                                &[],
                                material,
                                None,
                            );
                        }
                        row.push(xyz);
                    }
                    thread_rows.push((y, row));
                }
                thread_rows
            }));
        }
        for handle in handles {
            for (y, row) in handle.join().expect("render thread panicked") {
                let start = (y * size) as usize;
                accum[start..start + size as usize].copy_from_slice(&row);
            }
        }
    });
    encode_rgb(&accum, samples_per_pixel)
}

/// Encodes tightly packed 8-bit RGB as a PNG with the production encoder
/// (`encode_png_with_icc`, sRGB, opaque alpha): the gallery writes the bytes the app writes.
/// The gallery has no PNG writer of its own.
#[cfg(feature = "hdr")]
fn gallery_png(rgb: &[u8], width: u32, height: u32) -> Vec<u8> {
    assert_eq!(rgb.len(), (width * height * 3) as usize);
    let rgba: Vec<u8> = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
        .collect();
    pleochroma::render_setup::encode_png_with_icc(
        &rgba,
        width,
        height,
        pleochroma::color::ColorSpace::Srgb,
    )
    .expect("the production encoder takes a well-formed buffer")
}

/// The GPU gallery itself: the shot list, the production frame renderer, the index. It writes
/// PNGs with the production encoder, which lives behind `hdr`.
#[cfg(all(feature = "gpu", feature = "hdr"))]
mod gallery {
    use super::{
        MAX_BOUNCES, Shot, TOP, Vec3, View, encode_rgb, gallery_png,
        gallery_reuse::{Outcome, run_shots},
    };
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::raytracer::LightingPreset,
        renderer::gpu::{GpuFrameError, GpuFrameRenderer, GpuFrameScene},
    };
    use std::{
        fs,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    };

    /// Image size in pixels (square) unless `PLEOCHROMA_GALLERY_SIZE` says otherwise.
    const GALLERY_SIZE: u32 = 1024;
    /// Samples per pixel unless `PLEOCHROMA_GALLERY_SPP` says otherwise -- enough that
    /// the sun and spark flashes converge instead of reading as noise.
    const GALLERY_SAMPLES_PER_PIXEL: u32 = 4096;
    /// Samples per `GpuFrameRenderer::accumulate` call; the renderer chunks pixels
    /// within a call by its byte budget, so this only bounds how often progress can be
    /// reported.
    const GPU_BATCH_SPP: u32 = 128;
    /// How often one image is started over after a lost device before the run gives
    /// up (a rerun resumes from the images already on disk), and the pause before each
    /// re-acquisition so a resetting driver has time to come back.
    const RECOVERY_ATTEMPTS: u32 = 6;
    const RECOVERY_PAUSE: Duration = Duration::from_secs(10);

    /// The editor's default camera pose.
    const TILTED: View = View {
        name: "tilted",
        yaw: 0.60,
        pitch: 0.45,
    };

    const INDEX_HEADER: &str = "\
Lighting gallery -- the standard round brilliant on Pleochroma's grey backdrop card,
rendered on the GPU by crates/pleochroma/tests/lighting_gallery.rs. Look for:
  * Gem Studio Ring Lights (reference, the old look): black stone with hard white
    flashes and rainbow speckle, nothing in between.
  * ISO hemisphere: evenly white facets, black leakage, and the dark
    head-shadow pattern in the table -- the ISO picture.
  * Light tent + black cards: grey-to-white gradation across the facets, black card
    reflections for contrast, one hard spark; Rutile keeps its pale straw body color
    (lab-grown rutile, since 2026-11-04) with dark facets; Sapphire stays deep blue.
  * Daylight sky (no sun): grey sky facets and a soft glow, no flashes; dark head
    shadow, dark ground.
  * Daylight sky + direct sun: the same sky plus a 0.27 degree sun (about 82 % of the
    light): a facet that mirrors the sun flashes white with rainbow fringes.
The exposure and key-light elevation variants show how far the light tent moves with
the two controls the editor exposes.

";

    /// The file name of `shot` at `size` pixels and `samples_per_pixel`: a gallery run at
    /// other settings never mistakes an image of an earlier run for its own.
    fn image_name(shot: &Shot, size: u32, samples_per_pixel: u32) -> String {
        let name = shot.file_name();
        let stem = name.strip_suffix(".png").unwrap_or(&name);
        format!("{stem}_{size}px_{samples_per_pixel}spp.png")
    }

    fn describe(shot: &Shot, size: u32, samples_per_pixel: u32) -> String {
        format!(
            "{}  ->  {} on the standard round brilliant, {size} px, {samples_per_pixel} spp, {} view (camera yaw {:.2} rad, pitch {:.2} rad), \
             lighting \"{}\", exposure {:.1}x, key light azimuth {:.0} deg / elevation {:.0} deg",
            image_name(shot, size, samples_per_pixel),
            shot.material,
            shot.view.name,
            shot.view.yaw,
            shot.view.pitch,
            shot.preset.label(),
            shot.exposure,
            shot.light_yaw_deg,
            shot.light_pitch_deg
        )
    }

    fn gallery_shots() -> Vec<Shot> {
        let presets = [
            LightingPreset::RingLights,
            LightingPreset::IsoHemisphere,
            LightingPreset::LightTent,
            LightingPreset::DaylightDome,
            LightingPreset::DaylightSun,
        ];
        let mut shots = Vec::new();
        for material in ["Diamond", "Rutile"] {
            for view in [TOP, TILTED] {
                for preset in presets {
                    shots.push(Shot::standard(material, view, preset));
                }
            }
        }
        // A saturated colored stone, tilted, under the two presentation models.
        for preset in [LightingPreset::LightTent, LightingPreset::DaylightDome] {
            shots.push(Shot::standard("Sapphire", TILTED, preset));
        }
        // The light tent's free parameters, on the diamond's tilted view.
        let tent = Shot::standard("Diamond", TILTED, LightingPreset::LightTent);
        for exposure in [0.6, 1.6] {
            shots.push(Shot { exposure, ..tent });
        }
        for light_pitch_deg in [35.0, 75.0] {
            shots.push(Shot {
                light_pitch_deg,
                ..tent
            });
        }
        shots.push(Shot {
            exposure: 0.6,
            ..Shot::standard("Rutile", TILTED, LightingPreset::LightTent)
        });
        shots
    }

    /// Renders `shot` through the production GPU frame renderer -- the same default engine
    /// (the staged megakernel) the editor's Live Render tab and the worker use.
    fn render_gpu(
        renderer: &mut GpuFrameRenderer,
        shot: &Shot,
        size: u32,
        samples_per_pixel: u32,
    ) -> Result<Vec<u8>, GpuFrameError> {
        let planes = StandardGemCuts::standard_round_brilliant();
        let material = shot.material();
        let camera = shot.camera();
        let scene = GpuFrameScene {
            camera: &camera,
            width: size,
            height: size,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: MAX_BOUNCES,
            environment: shot.environment(),
        }
        .lit_for_viewer();
        let mut accum = vec![Vec3::ZERO; (size * size) as usize];
        let mut done = 0u32;
        while done < samples_per_pixel {
            let batch = GPU_BATCH_SPP.min(samples_per_pixel - done);
            renderer.accumulate(&scene, done, batch, &mut accum)?;
            done += batch;
        }
        Ok(encode_rgb(&accum, samples_per_pixel))
    }

    /// Opens the GPU, retrying with pauses -- after a driver reset the adapter can be
    /// unavailable for a few seconds.
    fn acquire_gpu() -> GpuFrameRenderer {
        let mut last_error = None;
        for attempt in 1..=RECOVERY_ATTEMPTS {
            match GpuFrameRenderer::new() {
                Ok(renderer) => {
                    println!("GPU: {}", renderer.adapter_label());
                    return renderer;
                }
                Err(e) => {
                    eprintln!("no GPU yet (attempt {attempt}/{RECOVERY_ATTEMPTS}): {e}");
                    last_error = Some(e);
                    std::thread::sleep(RECOVERY_PAUSE);
                }
            }
        }
        panic!("the gallery renders on the GPU and none could be acquired: {last_error:?}")
    }

    /// [`render_gpu`], starting the image over on a fresh device after a lost one. The
    /// lost renderer is dropped before the new one is opened so the lost device is
    /// released first; the partial accumulation is discarded, since nothing says which
    /// batch the loss interrupted.
    fn render_gpu_resilient(
        renderer: &mut Option<GpuFrameRenderer>,
        shot: &Shot,
        size: u32,
        samples_per_pixel: u32,
    ) -> Vec<u8> {
        let mut losses = 0u32;
        loop {
            let live = renderer.get_or_insert_with(acquire_gpu);
            match render_gpu(live, shot, size, samples_per_pixel) {
                Ok(rgb) => return rgb,
                Err(e) => {
                    losses += 1;
                    *renderer = None;
                    assert!(
                        losses < RECOVERY_ATTEMPTS,
                        "gave up on {} after {losses} lost devices ({e}); rerun the gallery to \
                         resume from the images already written",
                        shot.file_name()
                    );
                    eprintln!(
                        "{}: {e}\n  -> re-acquiring the GPU in {} s and starting the image over \
                         (loss {losses}/{RECOVERY_ATTEMPTS})",
                        shot.file_name(),
                        RECOVERY_PAUSE.as_secs()
                    );
                    std::thread::sleep(RECOVERY_PAUSE);
                }
            }
        }
    }

    fn gallery_dir() -> PathBuf {
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("lighting_gallery")
    }

    fn env_or(name: &str, default: u32) -> u32 {
        std::env::var(name)
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(default)
    }

    #[test]
    #[ignore = "PNG gallery for judging the lighting by eye, hours on the GPU and resumable; run with: cargo test -p pleochroma --release --features gpu --test lighting_gallery -- --ignored --nocapture"]
    fn render_lighting_gallery() {
        let size = env_or("PLEOCHROMA_GALLERY_SIZE", GALLERY_SIZE);
        let samples_per_pixel = env_or("PLEOCHROMA_GALLERY_SPP", GALLERY_SAMPLES_PER_PIXEL);
        let force = std::env::var_os("PLEOCHROMA_GALLERY_FORCE").is_some();
        println!("{size}x{size} px, {samples_per_pixel} spp, {MAX_BOUNCES} bounces");
        let mut gpu: Option<GpuFrameRenderer> = None;

        let dir = gallery_dir();
        fs::create_dir_all(&dir).expect("gallery directory must be creatable");
        let mut index = String::from(INDEX_HEADER);
        let shots = gallery_shots();
        let paths: Vec<PathBuf> = shots
            .iter()
            .map(|entry| dir.join(image_name(entry, size, samples_per_pixel)))
            .collect();
        let tally = run_shots(
            &paths,
            size,
            force,
            |n| {
                let started = Instant::now();
                let rgb = render_gpu_resilient(&mut gpu, &shots[n], size, samples_per_pixel);
                println!("rendered in {:.0} s", started.elapsed().as_secs_f32());
                gallery_png(&rgb, size, size)
            },
            |n, outcome| {
                let done = match outcome {
                    Outcome::Kept => "kept",
                    Outcome::Rendered => "wrote",
                };
                println!("[{}/{}] {done} {}", n + 1, shots.len(), paths[n].display());
                index.push_str(&describe(&shots[n], size, samples_per_pixel));
                index.push('\n');
                // Rewritten after every image, so an interrupted run still leaves a complete
                // index for what is on disk.
                fs::write(dir.join("index.txt"), &index).expect("gallery index must be writable");
            },
        )
        .unwrap_or_else(|error| panic!("{error}"));
        println!(
            "gallery: {} ({} rendered, {} kept from an earlier run)",
            dir.display(),
            tally.rendered,
            tally.kept
        );
    }
}

#[cfg(not(all(feature = "gpu", feature = "hdr")))]
#[test]
#[ignore = "PNG gallery for judging the lighting by eye; it renders on the GPU and writes PNGs, so build with --features gpu,hdr"]
fn render_lighting_gallery() {
    panic!(
        "the lighting gallery renders on the GPU and writes PNGs: cargo test -p pleochroma \
         --release --features gpu,hdr --test lighting_gallery -- --ignored --nocapture"
    );
}

/// The gallery's PNG is the production encoder's: the bytes equal `encode_png_with_icc` of the
/// same pixels, carry the PNG signature, an `IHDR` of the right size (8 bit, color type 6) and
/// no `iCCP` chunk (sRGB is written untagged), with the image data after the header.
/// The bytes are the app's, not a second encoder's.
#[cfg(feature = "hdr")]
#[test]
fn light_tent_render_encodes_to_a_production_png() {
    const SIZE: u32 = 24;
    let shot = Shot::standard("Diamond", TOP, LightingPreset::LightTent);
    let rgb = render_cpu(&shot, SIZE, 2);
    let png = gallery_png(&rgb, SIZE, SIZE);
    let rgba: Vec<u8> = rgb
        .as_chunks::<3>()
        .0
        .iter()
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2], 255])
        .collect();
    let production = pleochroma::render_setup::encode_png_with_icc(
        &rgba,
        SIZE,
        SIZE,
        pleochroma::color::ColorSpace::Srgb,
    )
    .expect("the production encoder takes a well-formed buffer");
    assert_eq!(
        png, production,
        "the gallery PNG is the production encoder's"
    );
    assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    assert_eq!(&png[12..16], b"IHDR");
    assert_eq!(&png[16..20], &SIZE.to_be_bytes());
    assert_eq!(&png[20..24], &SIZE.to_be_bytes());
    assert_eq!((png[24], png[25]), (8, 6), "8 bit, RGBA");
    let has = |kind: &[u8; 4]| png.windows(4).any(|w| w == kind);
    assert!(has(b"IDAT") && has(b"IEND"), "image data and end chunk");
    assert!(!has(b"iCCP"), "an sRGB PNG is untagged");
}

/// The gallery has no PNG encoder of its own: no `png_bytes`, `crc32` or `adler32` function
/// (the needles are built so this file does not contain them), and the production encoder is
/// the one named.
#[test]
fn the_gallery_has_no_png_encoder_of_its_own() {
    let source = include_str!("lighting_gallery.rs");
    for needle in [
        concat!("fn ", "png_bytes"),
        concat!("fn ", "crc32"),
        concat!("fn ", "adler32"),
        concat!("fn ", "push_chunk"),
    ] {
        assert!(!source.contains(needle), "the gallery defines `{needle}`");
    }
    assert!(source.contains("encode_png_with_icc"));
}

/// The gallery pipeline end to end at postage-stamp size on the CPU: the stone of a face-up
/// diamond in the light tent shows both dark and bright pixels.
#[test]
fn light_tent_render_shows_stone_contrast() {
    const SIZE: u32 = 24;
    let shot = Shot::standard("Diamond", TOP, LightingPreset::LightTent);
    let rgb = render_cpu(&shot, SIZE, 2);

    // Only the stone counts: the disc of 8 pixels around the centre lies inside the stone's
    // outline at this camera, away from the grey card in the corners.
    let (pixels, _) = rgb.as_chunks::<3>();
    let half = SIZE as f32 / 2.0;
    let (min, max) = pixels
        .iter()
        .enumerate()
        .filter(|(i, _)| {
            let (x, y) = (
                (i % SIZE as usize) as f32 + 0.5,
                (i / SIZE as usize) as f32 + 0.5,
            );
            let (dx, dy) = (x - half, y - half);
            dy.mul_add(dy, dx * dx) <= 64.0
        })
        .map(|(_, p)| p.iter().copied().max().unwrap_or(0))
        .fold((u8::MAX, u8::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    assert!(
        max > min && max - min > 60,
        "a face-up diamond in the light tent must show dark and bright facets (min {min}, max {max})"
    );
}

/// An independent decoder (the `image` crate, behind the `hdr` feature the encoder needs too)
/// reads the gallery PNG back. PNG is lossless, so it must decode to exactly the pixels it was
/// given.
///
/// The production encoder is decoded by an independent decoder.
#[cfg(feature = "hdr")]
#[test]
fn gallery_pngs_decode_to_the_rendered_pixels() {
    const SIZE: u32 = 24;
    let shot = Shot::standard("Diamond", TOP, LightingPreset::LightTent);
    let rgb = render_cpu(&shot, SIZE, 2);
    let decode = |png: &[u8]| {
        image::load_from_memory_with_format(png, image::ImageFormat::Png)
            .expect("the bytes are a PNG")
            .to_rgb8()
            .into_raw()
    };
    assert_eq!(
        decode(&gallery_png(&rgb, SIZE, SIZE)),
        rgb,
        "the gallery PNG must round-trip the rendered pixels"
    );
}
