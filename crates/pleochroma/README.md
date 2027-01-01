# pleochroma

A gemstone renderer with a spectral Path-Traced engine and a deterministic Ray-Traced
engine. It turns GemCAD-style cutting
schedules — a table of facet angles and index positions, as used by faceting
diagrams — into rendered output: full spectral analytical / Monte-Carlo
raytracing through faceted gemstone geometry, plus the gemological brilliance /
fire / scintillation metrics derived along the way.

`pleochroma` has no dependency on any particular UI toolkit or data source: callers
supply plain facet-plane geometry and a material, and get back rendered pixels
and/or optical metrics. It is used by `apps/pleochroma-cut` (interactive viewer),
`apps/pleochroma-worker` (headless CLI / remote render coordinator and workers), and
`crates/pleochroma-net` (the wire protocol between the two).

Besides the tracer, `renderer` holds the display pipeline both applications share, so
a remote picture matches a local one: `renderer::denoise` (À-Trous denoiser),
`renderer::tonemap`, `renderer::guide_pass` (the primary-ray prepass that produces the
denoiser's depth/normal/facet-id guide buffers for radiance that arrived without
them — GPU or remote samples), and `renderer::frame_denoise` (average → denoise →
tone-map for one displayed frame — the GUI's live view and the coordinator's
finished display frames both call it).

## Ray-Traced: The Lightweight Renderer

`renderer::engine::EngineSpec` selects the engine beside `FrameScene`; existing scene
literals and the spectral tracer remain unchanged. `renderer::whitted::WhittedPrep`
prepares tint, indices, lighting and frost once per scene. The tracer returns the same
summed XYZ buffers as Path-Traced, with 1, 4, 8 or 16 fixed AA taps instead of Monte Carlo
samples; Ray-Traced is final after those taps and bypasses denoising. Fire traces three
indices at 615, 545 and 465 nm; without it, one chain uses the material's d-line index.

RGB Beer-Lambert tint is calibrated to the measured spectral absorption at the face-up
path length, with direction-sensitive uniaxial tint and a biaxial mean. Other path lengths
are approximate. Frost uses a fixed outside-light quadrature. This engine omits
polarization, birefringent doubling, scattering and edge rounding.
Paths beyond the bounce cap are lost.
Metrics, tilt sweeps and optical diagnostics retain their separate analytic tracer.

The small GPU kernel uses four storage buffers and has CPU fallback. Browser GPU admission
is independent from the spectral event-wavefront records. Remote scenes carry the engine
(`SceneState::engine`), so older peers are refused instead of mixing different renderers' sums.
`--features hdr --example whitted_gallery -- --out DIRECTORY` writes the comparison gallery;
it must be run by the owner. Device performance and GPU comparisons require validation.

## What Path-Traced Physically Models

- **8-channel stratified hero-wavelength spectral sampling (HWSS)** — each ray
  carries 8 wavelengths at once (one "hero" plus 7 rotated companions), avoiding
  both the color-banding of naive RGB rendering and the noise of fully independent
  per-wavelength sampling.
- **Full Stokes–Mueller polarized light transport** — 4D Stokes vectors and
  Mueller matrices for Fresnel reflection/transmission, total-internal-reflection
  phase retardation, and Brewster-angle extinction, not a scalar reflectance
  approximation.
- **Sellmeier / Cauchy dispersion** — continuous, per-wavelength refractive index
  from real dispersion equations, not three fixed RGB indices.
- **Birefringence** — uniaxial materials split into ordinary/extraordinary rays
  with spatial walk-off. **Uniaxial and biaxial birefringence both run on CPU and
  GPU** (equivalence-checked, see below) — the `BiaxialIndicatrix` machinery is
  ported to WGSL, so `GemMaterial::gpu_supported` is `true` for every built-in
  material, Alexandrite/Topaz/Tanzanite included, and declines only the CPU-only cases
  `renderer::buffers::gpu_material_decline` names (oversized band sets, some zoned
  materials).
- **Beer–Lambert absorption with pleochroism** — directional absorption tensors
  (isotropic / uniaxial o-ray+e-ray / biaxial α+β+γ) so a pleochroic
  stone's color genuinely depends on the electric-field direction relative to the
  crystal's optical axes, not just on wavelength.

40 built-in materials ship with cited dispersion and absorption data
(`GemMaterial::all_materials()` in `src/optics/materials/mod.rs`,
`GemMaterial::by_name(...)`): Diamond, Sapphire, Ruby, Emerald, Zircon, Alexandrite,
Topaz, Spinel, Quartz, Tourmaline, Tanzanite, Synthetic Moissanite, Cubic Zirconia,
Aquamarine, Morganite, Chrysoberyl (Yellow), Amethyst, Citrine, Pyrope Garnet,
Almandine Garnet, Spessartine Garnet, Color-Change Garnet (Pyrope-Spessartine), Grossular Garnet (Tsavorite), Andradite Garnet
(Demantoid), Peridot, YAG, GGG, Benitoite, Andalusite, Opal, Glass (N-BK7), Glass (F2),
Rutile, Precious Opal (White), Precious Opal (Black), Labradorite, Moonstone, Titanite (Sphene),
Nanosital (a glass-ceramic) and Ametrine (the one zoned built-in: an amethyst base with a citrine
half space).

## Documentation map

This file is the entry point: the public API, feature flags, and dependency
policy. Two companion documents hold the deeper material:

- [`docs/physics.md`](docs/physics.md) — what the tracer, the lighting models and
  the metrics actually compute (each claim cites its function), the deliberate
  deviations from physical truth (do not "fix" these), the known simplifications,
  and the bit-exact golden tests that guard against unintended drift.
- [`docs/gpu.md`](docs/gpu.md) — the GPU port of the spectral transport
  physics and its tiered equivalence harness against the CPU tracer.

## Public API tour

The pipeline is: **facet planes + material → `trace_spectral_ray` (per sample) →
CIE XYZ → tone-map/encode (per pixel)**, and separately: **facet planes + material
→ `evaluate_gem_optical_metrics` → brilliance / fire / scintillation**.

### Rendering a sample

Use the planes from the ASC import below or from
`StandardGemCuts::standard_round_brilliant()`. For a studio-lit diamond sample,
pass `GemMaterial::diamond()` and `LightingPreset::RingLights.studio(1.0, 0.85, 0.95)`.

```rust
use glam::Vec3;
use pleochroma::{
    geometry::plane::GpuFacetPlane,
    optics::{
        materials::GemMaterial,
        raytracer::{
            EnvironmentSource, Ray, TraceRay, hash_u32, trace_spectral_ray, unit_from_u32,
            xyz_to_srgb_gamma,
        },
    },
};

pub fn render_sample(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> (Vec3, [u8; 4]) {
    let seed = 12_345;
    let trace = TraceRay {
        initial_ray: Ray {
            origin: Vec3::new(0.0, 2.5, 0.0),
            dir: Vec3::new(0.18, -1.0, 0.07).normalize(),
        },
        max_bounces: 12,
        environment,
        rng_seed: seed,
        hero_rand: unit_from_u32(hash_u32(seed)),
    };
    let xyz = trace_spectral_ray(trace, planes, material, None);
    (xyz, xyz_to_srgb_gamma(xyz))
}
```

Real rendering accumulates many samples per pixel across `Camera::generate_ray`'s
jittered rays and sums the resulting `Vec3` radiance — never averages inline; see
`pleochroma-net`'s README for why the sum, not the average, is the thing that
composes across a distributed render.

### Optical metrics (brilliance / fire / scintillation)

Pass the same planes, material and environment to evaluate face-up metrics.
The camera angles in this example are in radians.

```rust
use pleochroma::{
    color::metrics::{GemOpticalMetrics, evaluate_gem_optical_metrics},
    geometry::plane::GpuFacetPlane,
    optics::{materials::GemMaterial, raytracer::EnvironmentSource},
};

pub fn measure_cut(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> GemOpticalMetrics {
    let cam_yaw = 0.0;
    let cam_pitch = std::f32::consts::FRAC_PI_2;
    evaluate_gem_optical_metrics(planes, material, cam_yaw, cam_pitch, environment)
}
```

One ray per cell of a square grid over the face is followed from facet to facet until its
light has left the stone, and the figures are sums over those exits under a named sky and
viewer's head; the Monte-Carlo path tracer is not run. The indices are read at 589.3 nm, and
Fire follows the strong exits again at 420 and 620 nm (`docs/physics.md`, section 7).

### From `.asc` cutting instructions

If the schedule records mast (depth) values, import them directly as plane
offsets with `StandardGemCuts::try_from_asc_schedule`. The checked import
propagates file, parse and plane-construction errors. For angle-and-index data
alone, `from_database_angles` assigns approximate proportional offsets for a
preview.

Reconstruction derives missing masts from the schedule's angle, index, gear and
meet constraints. Keep tiers in file order and supply a positive, finite
`ScaleReference` mast for every populated block (crown, pavilion and girdle).
The vertical girdle sets the horizontal scale, and independent crown and pavilion
references constrain their respective vertical positions. Stated scale
instructions can use their recorded masts. For a schedule without those masts,
`apply_ratio_anchors` can set a girdle unit and estimate crown and pavilion
anchors from printed `C/W` and `P/W` ratios when supplied.

The example catches a missing block reference before solving and rejects partial
named meets using the solver's final incidence report. A successful solver call
can return individual failed tiers or estimated masts. Inspect
`SolvedTier::mast_observation` for their status and `SolvedTierFacts` for named
meet provenance. `build_reconstructed_schedule` requires usable solved masts.
`build_estimated_schedule` explicitly accepts supported estimates and labels
them in the exported headers. Verify reconstructed instructions before cutting.

```rust
use std::{collections::BTreeSet, error::Error, io, path::Path};

use pleochroma::geometry::{
    cuts::StandardGemCuts,
    meet_solver::{
        MeetConstraint, SolveControl, build_reconstructed_schedule, classify_blocks,
        meet_tier_inputs_from_asc, solve_meet_points_with_facts,
    },
    plane::GpuFacetPlane,
};
use pleochroma_formats::asc::{AscSchedule, parse_asc};

pub fn import(path: &Path) -> Result<(AscSchedule, Vec<GpuFacetPlane>), Box<dyn Error>> {
    let text = std::fs::read_to_string(path)?;
    let schedule = parse_asc(&text)?;
    let planes = StandardGemCuts::try_from_asc_schedule(&schedule)?;
    Ok((schedule, planes))
}

pub fn reconstruct(
    schedule: &AscSchedule,
    references: &[(usize, f64)],
) -> Result<AscSchedule, Box<dyn Error>> {
    let mut tiers = meet_tier_inputs_from_asc(schedule);
    let mut supplied = BTreeSet::new();
    for &(index, mast) in references {
        if !supplied.insert(index) {
            return Err(
                io::Error::new(io::ErrorKind::InvalidInput, "duplicate reference tier").into(),
            );
        }
        let tier = tiers
            .get_mut(index)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "unknown reference tier"))?;
        tier.constraint = MeetConstraint::ScaleReference(mast);
    }

    let blocks = classify_blocks(&tiers);
    let mut anchored = Vec::new();
    for (block, tier) in blocks.iter().zip(&tiers) {
        if let MeetConstraint::ScaleReference(mast) = tier.constraint {
            if !mast.is_finite() || mast <= 0.0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "reference mast must be finite and positive",
                )
                .into());
            }
            anchored.push(block);
        }
    }
    for block in &blocks {
        if !anchored.contains(&block) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("missing scale reference for {block:?}"),
            )
            .into());
        }
    }

    let (solved, facts) =
        solve_meet_points_with_facts(schedule.gear_teeth_abs(), &tiers, &SolveControl::default())?;
    for (index, (tier, fact)) in tiers.iter().zip(&facts).enumerate() {
        if matches!(tier.constraint, MeetConstraint::MeetNamed(_)) && !fact.final_named_complete {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("tier {} has an unresolved named meet", index + 1),
            )
            .into());
        }
    }
    Ok(build_reconstructed_schedule(schedule, &solved)?)
}
```

The [synthetic ASC fixture](tests/cutting_guide/beveled_box.asc) has four tiers.
Import reads every recorded mast. For reconstruction, supply the girdle, culet
and table references `[(0, 1.25), (1, 0.5), (2, 0.75)]` in schedule units.
The bevel's mast is derived from its named meet. Use the rebuilt schedule with
`StandardGemCuts::try_from_asc_schedule` to obtain its planes. The integration
test runs the published code with the fixture, a missing file and incomplete
reconstruction inputs.

```text
cargo test -p pleochroma --test cutting_guide
```

## Key types and invariants

- **`geometry::GpuFacetPlane { normal: [f32;3], d: f32 }`** — the core half-space
  plane type (`#[repr(C)]`, `bytemuck::Pod`), used for both CPU intersection and
  GPU buffer upload. `GpuFacetPlane::try_new` normalizes `normal` and keeps `d` as the offset
  along the unit normal: `n . x + d <= 0`, with `d < 0` when the origin is inside. A zero or
  non-finite coefficient is refused as a typed `FacetPlaneError`.
- **`geometry::GemPolyhedron`** — a validated boundary representation (vertices,
  facet polygons, triangle indices) built from a plane set by enumerating the plane
  arrangement's feasible triple intersections (the same deterministic walk
  `stone_metrics` uses; no convex-hull library). Its output is
  byte-identical for identical input. Vertex welding uses a tolerance relative to the
  solid's size (`VERTEX_WELD_EPS_REL`, 1e-4); designs whose crease points aren't
  computed exactly (as opposed to rounded to a few decimal places) can end up with an
  intended-coincident vertex split into two nearby ones — see
  `StandardGemCuts::emerald_cut` for how a profile-derived cut avoids this by
  computing crease points exactly.
- **`optics::materials::GemMaterial`** — crystal system, optical character,
  dispersion model, absorption tensors, birefringence delta, and (for biaxial
  materials) `biaxial_delta_beta_alpha`. `new_custom(...)` builds a material from a
  mean RI + dispersion/birefringence deltas + RGB absorption for cases with no
  cited spectroscopic data.
- **`optics::raytracer::trace_spectral_ray`** — the single entry point for one
  sample's radiance. `hero_rand` is caller-supplied, not derived internally, so
  callers can drive stratified sampling across pixels/samples themselves.

## Feature flags

All of these are **off by default** (color zoning is always built and has no flag). The base
dependency set (`glam`, `bytemuck`, `tracing`, `pleochroma-formats`, `serde`, `toml` and
`web-time`) is deliberately small so the crate stays lean and publishable standalone (see below).

| Feature | Pulls in | Unlocks |
|---|---|---|
| `gpu` | `wgpu`, `pollster`, `futures-channel` (wasm32 only) | `renderer::gpu`: a verified GPU port of the spectral transport physics (`shaders/spectral_transport.wgsl`'s `transport_main` compute kernel) plus the equivalence harness that checks it against the CPU path — see below. |
| `hdr` | `image` (default features off, HDR and PNG formats only) | Radiance `.hdr` equirectangular environment-map *decoding* for `renderer::env_map::EnvironmentMap`, and the in-memory PNG encoding of `render_setup::png_encode`. The CPU-side importance-sampling machinery itself (`Distribution2D`, `radiance_at`, `sample`/`pdf`) needs no extra dependency and is always available even without this feature — only file decoding and PNG encoding are gated. |
| `serde` | `glam/serde` only (serde itself is always a dependency) | `Serialize`/`Deserialize` on the scene-description types `pleochroma-net`'s wire protocol needs: `GemMaterial` and its nested types, `GpuFacetPlane`, `LightingPreset`. |
| `stone-shadow` | nothing | Builds the Stone Shadow map (`optics::raytracer::environment::tray_shadow`'s precompute); the precompute uses `std::thread::scope`, so only `pleochroma-cli`, `pleochroma-cut` and `pleochroma-worker` enable it. The map type and its lookups, `environment::TrayMirror` and `render_setup::tray_mirror_for` compile in every build. |
| `path-cache-disk` | `zstd`, `lz4_flex`, `crc32fast` | `renderer::path_cache::{compress, persist}`: compressed, checksummed path-cache tiles on disk. The desktop app and the CLI enable it. |
| `meet-resolver-probe` | nothing | Exposes the thread-local `MeetNameResolver::built_on_this_thread` counter so the facet-map tests can verify that each design builds one resolver. |
| `solid-build-probe` | nothing | Exposes `count_solid_builds`, which counts the arrangements, rings and measurements made for one plane list, so the tests of the crates above can verify that a solid is built once. Only dev-dependencies turn it on. |
| `figure-cell-probe` | nothing | Exposes `PoseTrace::zone_cells`, what each cell of a view adds to the zones, for the comparator of the figure golden. Only dev-dependencies turn it on. |
| `field-solve-injection` | nothing | Exposes the per-thread `InjectedFieldSolveFailure` seam and `GpuBackend::count_channel_three_as_failed`, so the frame-path tests of the other crates can make one crystal field solve fail on the processor or count one as failed on the graphics card. Only dev-dependencies turn it on. |
| `refuse-helpers` | nothing | Exposes `share_out::refuse_helpers`, which refuses the helper threads of the calling thread, so the tests of the other crates can run a split calculation without helpers. Only dev-dependencies turn it on. |
| `gpu-self-test` | `gpu` | The GPU self-test code: the `*_check` modules and the `run_*_equivalence` runners the equivalence harness and the integration tests call. Never enabled by the applications. |
| `gpu-bench-telemetry` | `gpu` | Host API timing (pipeline creation, queue submission) around the synchronous gpu_host benchmark workloads; only the gpu_host bench enables it. |

`renderer::adaptive` has no feature and compiles in every build, because the path cache uses it. Adaptive sampling itself is an optional build feature of the apps (`adaptive-sampling` in `pleochroma-cut`, `pleochroma-cli` and `pleochroma-worker`), not of this crate.

## Near-zero-dependency policy

This crate is meant to be publishable standalone, and its `Cargo.toml` says so at
every optional dependency: the `hdr` feature's `image` dependency is pulled in with
`default-features = false` and only the `hdr` and `png` format features, specifically to
avoid dragging in gif/webp/avif/exr decoders pleochroma has no use for; `serde` and `toml`
are unconditional dependencies, because the chromophore catalogue and the recipe types derive
`Serialize`/`Deserialize` unconditionally (the `serde` feature only turns on `glam/serde`).
Even a dev-only example
(`examples/meet_solver_validation/`) uses `std::thread::scope` instead of pulling
in `rayon`, citing this same policy. If you're adding a dependency here, ask
whether it can be feature-gated, and whether a zero-dependency alternative exists,
before adding it unconditionally.

## `BUILD_ID` and `SOURCE_HASH`

```rust
pub const fn build_identity() -> (&'static str, &'static str) {
    (pleochroma::BUILD_ID, pleochroma::SOURCE_HASH)
}
```

`BUILD_ID` is the 64-bit FNV-1a hash (16 lowercase hex chars) of the crate version, so
builds of the same release pair across platforms; it is the identity the handshake
enforces (together with the protocol version). `SOURCE_HASH` is the deterministic content
hash (16 lowercase hex chars, 64-bit FNV-1a) of the files the build reads: every module
file of the library and of `build.rs`, every file a literal `include_str!` or
`include_bytes!` names (the `data/` tables), and the WGSL sources `build.rs` reads. It is
computed at build time in `build.rs`; it travels in the handshake but `verify_compatible`
does not compare it, so it is diagnostic only. Files are visited in sorted, POSIX-normalized
relative-path order and line endings are normalized (`\r\n` → `\n`) before hashing, so the
same source produces the same `SOURCE_HASH` regardless of host OS or checkout line endings;
the relative path is hashed alongside each file's contents, so a rename alone changes the
hash. A file that nothing reads (a stale copy of a deleted module, a table a test reads at
run time) is no input, and neither is `Cargo.toml` (its comments and dev-dependencies never
reach a traced sample, and `cargo publish` rewrites it), so two machines that build the same
source get the same `SOURCE_HASH`.

`.wgsl` is included alongside `.rs` deliberately: a worker running a GPU backend
executes WGSL as its physics, not as decoration on top of it, and two workers with
byte-identical Rust but divergent WGSL differ in `SOURCE_HASH`.

**Why this exists**: `pleochroma-net`'s wire protocol handshake refuses to pair a
viewer and a remote render worker whose protocol version or `BUILD_ID` disagree. Mixing samples
traced by two different physics implementations produces a silently, plausibly
wrong image — no crash, no error, just numbers that look like a converged render
and aren't. `pleochroma`'s physics changes often, in ways a hand-maintained version number cannot
track (the intersection routine, the Fresnel PDF, the CMFs, birefringent splitting, spectral
MIS), so the identity is derived from the source. See `pleochroma-net`'s README for the
handshake itself.

## The GPU port and its equivalence harness

**There is a real, verified GPU port of the spectral transport physics.**
`renderer/shaders/spectral_transport.wgsl`'s `transport_main` compute kernel is
a complete megakernel covering camera-ray generation, polyhedron intersection,
Sellmeier dispersion, Fresnel/TIR, full Stokes–Mueller polarized transport,
pleochroic Beer–Lambert absorption, Russian roulette, spectral MIS, and uniaxial
birefringence — this is not a stub or a partial port. It renders real frames
today, checked against the CPU tracer by a tiered equivalence harness (bit-exact
integer checks, per-function ULP budgets, an analytically-computable furnace
anchor, and statistical comparison of real rendered images). The harness reports the
maximum genuine ULP per tier; see the recorded run in `docs/gpu_harness_last_run.json`
(committed by the owner with each physics change; see [`docs/gpu.md`](docs/gpu.md)). `gpu` is off by default everywhere, but the
port itself is complete: isotropic, uniaxial and biaxial materials all render on it, so
`GemMaterial::gpu_supported()` declines only the CPU-only cases
`renderer::buffers::gpu_material_decline` names (oversized band sets, some zoned materials).

Full detail — what's wired in where, how to run the harness and record a run, and what
each of its four tiers actually checks — is in [`docs/gpu.md`](docs/gpu.md).

The physics's deliberate deviations from strict physical truth, its known
simplifications, and the bit-exact golden tests that guard render output
against unintended drift are in [`docs/physics.md`](docs/physics.md).

## Dependency policy

Base (no-feature) dependencies: `glam`, `bytemuck`, `tracing`, `pleochroma-formats`,
`serde`, `toml` and `web-time` (one clock type for native and browser builds) — seven crates;
`GemPolyhedron` needs no convex-hull library (it uses the deterministic plane-arrangement
walk). Adding an eighth, unconditionally, should be treated as a deliberate
decision to be documented in `Cargo.toml`, in keeping with the near-zero-dependency
policy above; prefer a feature gate if the functionality is not needed by every
caller.

## Testing

```
cargo test -p pleochroma                    # default feature set
cargo test -p pleochroma --features gpu     # additionally compiles gpu-feature unit tests
```

**`cargo test -p pleochroma` alone does not exercise the `gpu` feature at all** — if you touch anything
under `renderer::gpu` or anything gated `#[cfg(feature = "gpu")]`, you must
additionally run `cargo test -p pleochroma --features gpu` to know whether it still
compiles and passes; `cargo test -p pleochroma` will report success while never having
looked at that code. (See the workspace root README for the same warning at the
workspace-verification level.)

The `--features gpu` unit tests in `renderer/gpu/furnace_check.rs` and
`renderer/gpu/ulp.rs` are pure-logic tests of the comparison/tolerance helpers. The unit
tests that do need an adapter (`renderer/gpu/frame/gpu_hardware_tests.rs`,
`renderer/gpu/merge_tests.rs`, `renderer/gpu_backend/tests.rs`) report a skip and pass
when no adapter exists, so a green run on a machine without a GPU tested nothing there;
set `PLEOCHROMA_REQUIRE_GPU=1` to make a missing adapter fail them instead. The
CPU-versus-GPU equivalence checking itself lives in `examples/gpu_equivalence_harness/`
(above), which `cargo test` never runs; its `--json` option records a run (see
[`docs/gpu.md`](docs/gpu.md)).

`examples/ew_kernel_probe.rs` builds every event-wavefront kernel of the three pass classes the
phone and the browser trace with, then kernels with a part edited (`VARIANTS`) and synthetic
shaders that grow one resource at a time, and prints which ones the device's driver builds. A
rejected pipeline loses the device, so the probe takes a fresh one after each rejection; it
dispatches nothing. Its doc comment has the commands for a run on an Android phone through `adb`.

`examples/meet_solver_validation/` compares reconstructed masts with
recorded `.asc` masts across a catalogue. It exercises two ways to anchor each
populated block. One uses recorded masts for missing scale references. The other
uses printed ratios where available and reports any fallback to recorded masts.
Supplied anchors are excluded from reconstruction scoring. The optional
`verified` mode also uses printed proportions to score candidate solutions.

This read-only harness requires a separate `facet_diagrams.sqlite` catalogue.

```
cargo run --profile probe -p pleochroma --example meet_solver_validation
```

It reads a database and writes nothing. Don't treat it as an example of this
crate's public API; it exists to measure, not to demonstrate.

The solver's own logic is covered by unit tests under
`geometry::meet_solver`, which `cargo test` runs normally. See that module's doc
comment for the solver's current accuracy rather than relying on this README.
