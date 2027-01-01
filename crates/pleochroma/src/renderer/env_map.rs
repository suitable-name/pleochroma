//! CPU-side HDR equirectangular environment-map loading and importance sampling.
//!
//! `optics::raytracer::sample_studio_environment` is a reasonable analytic studio
//! stand-in but cannot reproduce a real environment, and real gem photography is judged
//! against real environments. This module loads a real HDR panorama and
//! importance-samples it so the renderer spends samples where the environment is
//! actually bright, rather than wasting most of them on a typical HDR capture's dark
//! majority: [`EnvironmentMap::sample`] draws directions proportional to the map's own
//! (solid-angle-corrected) luminance via a 2D piecewise-constant inverse-CDF sampler
//! (see [`super::env_map_distribution`]).
//!
//! `trace_spectral_ray`'s ray-miss branch takes an `EnvironmentSource<'_>` -- `Studio`
//! (the analytic rig, still the default) or `HdrMap { map, exposure, rotation }` -- dispatching
//! each spectral channel's lookup to `sample_studio_environment` or
//! [`EnvironmentMap::radiance_rgb_rotated`] (a world direction, looked up at
//! `rotation.to_map(dir)`; at the source's exposure, see
//! `optics::raytracer::environment::hdr_rgb_at_exposure`) accordingly. The map itself is
//! exposure-free and turn-free: it holds the decoded texels and their importance distribution,
//! shared by every scene that lights with it, and a scene's turn is applied at each lookup.
//!
//! [`EnvironmentMap::sample_rotated`]/[`EnvironmentMap::pdf_rotated`] (the unrotated
//! [`EnvironmentMap::sample`]/[`EnvironmentMap::pdf`] in the map's own frame) back next-event
//! estimation. `optics::raytracer::environment::{sample_environment_for_nee,
//! environment_nee_pdf}` wrap them for the Henyey-Greenstein NEE
//! (`nee_contribution_hg_scatter`) and the frosted-exterior NEE. Both draw a light-sampling
//! direction and evaluate an arbitrary direction's density for a Veach-style balance-heuristic
//! MIS weight.

use std::{
    f32::consts::PI,
    sync::{Arc, OnceLock},
};

use glam::Vec3;

// Live alongside `env_map.rs` in `renderer/`, not in an `env_map/` subdirectory, so the
// path is spelled out explicitly.
mod env_map_distribution;
// The blurred copy the optical figures read, built at first use; see that module's doc comment.
mod env_map_acceptance;
// The one `.hdr`-bytes-to-map builder every node shares (viewer and render workers);
// see that module's doc comment for why bit-identity across machines depends on it.
#[cfg(feature = "hdr")]
mod env_map_hdr;
// The luminance of a texel and the light above the horizon; see that module's doc comment.
mod env_map_levels;
// The map's yaw about the vertical axis; see that module's doc comment.
mod env_map_rotation;
mod env_map_spectrum;

#[cfg(feature = "hdr")]
pub use env_map_hdr::{
    HdrHeaderInfo, HdrLimits, environment_from_hdr_bytes, environment_from_hdr_bytes_with_info,
};

// Re-exported so the GPU self-test banks can name the types that `Distribution2D::marginal`
// and `conditional` return. `env_map_distribution` stays a private submodule, so these types
// have one module path. `Distribution1D` is named only by the banks (`feature = "gpu"` with
// `cfg(test)` or `feature = "gpu-self-test"`); `Distribution2D` is the type of the
// `distribution` field, so it is always needed.
pub(crate) use env_map_acceptance::{AcceptanceLuminance, acceptance_weight};
#[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
pub(crate) use env_map_distribution::Distribution1D;
pub(crate) use env_map_distribution::Distribution2D;
use env_map_levels::LUMINANCE_WEIGHTS;
pub use env_map_rotation::{EnvRotation, HdrOrientation};
#[cfg(test)]
pub(crate) use env_map_spectrum::basis_builds_on_this_thread;
pub use env_map_spectrum::{SpectralBasis, rgb_to_spectral_radiance};

/// Errors constructing an [`EnvironmentMap`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnvMapError {
    /// `pixels.len() != width * height`.
    DimensionMismatch {
        width: usize,
        height: usize,
        len: usize,
    },
    /// `width == 0 || height == 0`.
    ZeroSized,
    /// Decoding the supplied HDR bytes failed (only constructible with the `hdr`
    /// feature enabled).
    #[cfg(feature = "hdr")]
    Decode(String),
    /// The HDR header declares an image larger than the decode [`HdrLimits`] allow --
    /// rejected from the header alone, before any pixel buffer is allocated.
    #[cfg(feature = "hdr")]
    TooLarge {
        /// Declared width in texels.
        width: u32,
        /// Declared height in texels.
        height: u32,
        /// The bounds it exceeded.
        limits: HdrLimits,
    },
}

impl std::fmt::Display for EnvMapError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DimensionMismatch { width, height, len } => {
                write!(
                    f,
                    "environment map pixel buffer has {len} texels, expected width*height = {width}*{height} = {}",
                    width.saturating_mul(*height)
                )
            }
            Self::ZeroSized => write!(f, "environment map width and height must both be non-zero"),
            #[cfg(feature = "hdr")]
            Self::Decode(msg) => write!(f, "failed to decode HDR image: {msg}"),
            #[cfg(feature = "hdr")]
            Self::TooLarge {
                width,
                height,
                limits,
            } => write!(
                f,
                "HDR image {width}x{height} exceeds the decode limits ({}x{} texels, {} MiB decoded)",
                limits.max_width,
                limits.max_height,
                limits.max_decoded_bytes / (1024 * 1024)
            ),
        }
    }
}

impl std::error::Error for EnvMapError {}

/// An equirectangular HDR environment map plus a precomputed 2D importance-sampling
/// distribution over its texels.
///
/// # Direction / UV convention
///
/// `v` runs `0.0` (north pole, `+Y`) to `1.0` (south pole, `-Y`); `u` runs `0.0` to
/// `1.0` counter-clockwise around `Y` starting from `+Z`. Row `0` of the pixel buffer is
/// `v = 0` (the north pole row); column `0` is `u = 0`. See [`Self::uv_to_direction`]
/// and [`Self::direction_to_uv`] for the exact formulas.
#[derive(Debug, Clone)]
pub struct EnvironmentMap {
    width: usize,
    height: usize,
    /// Row-major linear RGB radiance, one texel per `[r, g, b]`.
    pixels: Vec<[f32; 3]>,
    distribution: Distribution2D,
    /// Whether any texel above the horizon gives light, taken at construction.
    upper_light: bool,
    /// The blurred copy of [`Self::acceptance_luminance`], empty until it is first asked for. The
    /// texels never change, so it cannot go stale; a clone shares it.
    acceptance: OnceLock<Arc<AcceptanceLuminance>>,
    /// Process-unique id assigned at construction; a clone keeps it (the map is immutable).
    id: u64,
    /// What the map was made from, for the program that loaded it. The crate never looks at it; it
    /// lives exactly as long as the map and its clones.
    origin: Option<Arc<dyn std::any::Any + Send + Sync>>,
}

/// The widest [`EnvironmentMap::uniform`] map, as wide as a decoded `.hdr` may be.
pub const MAX_UNIFORM_WIDTH: usize = 16_384;

/// The tallest [`EnvironmentMap::uniform`] map, as tall as a decoded `.hdr` may be.
pub const MAX_UNIFORM_HEIGHT: usize = 8_192;

/// The size an [`EnvironmentMap::uniform`] map is built at: each side clamped into its limit,
/// so `width * height` cannot overflow and the buffer stays bounded.
pub(crate) fn uniform_dimensions(width: usize, height: usize) -> (usize, usize) {
    (
        width.clamp(1, MAX_UNIFORM_WIDTH),
        height.clamp(1, MAX_UNIFORM_HEIGHT),
    )
}

/// Source of [`EnvironmentMap::id`] values.
static NEXT_ENV_MAP_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl EnvironmentMap {
    /// Builds an environment map from an already-decoded row-major RGB radiance buffer.
    /// The constructor every other constructor funnels through, and the one tests use
    /// directly to build synthetic maps without needing the `hdr` feature.
    ///
    /// # Errors
    ///
    /// Returns [`EnvMapError::ZeroSized`] if `width == 0 || height == 0`, or
    /// [`EnvMapError::DimensionMismatch`] if `pixels.len() != width * height` (also when the
    /// product overflows `usize`).
    ///
    /// Every texel channel is made finite and bounded: NaN becomes `0.0` and values outside
    /// `[-MAX_TEXEL_RADIANCE, MAX_TEXEL_RADIANCE]` (including infinities) are clamped to
    /// that range, so one bad texel cannot make the importance integral non-finite. Texels
    /// already inside the range are untouched, bit for bit.
    pub fn from_rgb(
        width: usize,
        height: usize,
        mut pixels: Vec<[f32; 3]>,
    ) -> Result<Self, EnvMapError> {
        if width == 0 || height == 0 {
            return Err(EnvMapError::ZeroSized);
        }
        if width.checked_mul(height) != Some(pixels.len()) {
            return Err(EnvMapError::DimensionMismatch {
                width,
                height,
                len: pixels.len(),
            });
        }
        for texel in &mut pixels {
            for channel in texel {
                *channel = bounded_radiance(*channel);
            }
        }

        let distribution = build_distribution(&pixels, width, height);
        let upper_light = env_map_levels::has_upper_light(width, height, &pixels);
        Ok(Self {
            width,
            height,
            pixels,
            distribution,
            upper_light,
            acceptance: OnceLock::new(),
            id: NEXT_ENV_MAP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            origin: None,
        })
    }

    /// A process-unique id of this map, assigned when it was constructed. Two maps built
    /// separately never share an id, even when one is allocated at the address of a dropped
    /// other; a clone shares its source's id because it holds the same texels. Cache keys that
    /// must tell maps apart use this, never the address.
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// The map with `origin` attached; dropped with the last owner of the map.
    #[must_use]
    pub fn with_origin(mut self, origin: Arc<dyn std::any::Any + Send + Sync>) -> Self {
        self.origin = Some(origin);
        self
    }

    /// What [`Self::with_origin`] attached.
    #[must_use]
    pub const fn origin(&self) -> Option<&Arc<dyn std::any::Any + Send + Sync>> {
        self.origin.as_ref()
    }

    /// Builds a constant environment map (every direction returns `radiance`). Useful as
    /// a deliberately simple fallback and, principally, as the white-furnace test's
    /// fixture -- see `tests/env_map_tests.rs`.
    ///
    /// # Panics
    ///
    /// Never in practice: `width`/`height` are clamped to `1..=` [`MAX_UNIFORM_WIDTH`] and
    /// `1..=` [`MAX_UNIFORM_HEIGHT`] (the limits of a decoded `.hdr`) before building the
    /// (always dimensionally-consistent) pixel buffer, so the product cannot overflow, the
    /// allocation stays bounded and the internal `from_rgb` call cannot actually return `Err`.
    /// A constant map looks the same at any size, so the clamp changes no radiance.
    #[must_use]
    pub fn uniform(width: usize, height: usize, radiance: [f32; 3]) -> Self {
        let (width, height) = uniform_dimensions(width, height);
        Self::from_rgb(width, height, vec![radiance; width * height])
            .expect("uniform() constructs a self-consistent buffer")
    }

    /// Decodes a Radiance `.hdr` equirectangular image from raw bytes under
    /// [`HdrLimits::DEFAULT`] -- exactly [`environment_from_hdr_bytes`], the one builder
    /// every node shares.
    ///
    /// Requires the `hdr` feature, which pulls in the `image` crate's HDR decoder.
    ///
    /// # Errors
    ///
    /// See [`environment_from_hdr_bytes`].
    #[cfg(feature = "hdr")]
    pub fn from_hdr_bytes(bytes: &[u8]) -> Result<Self, EnvMapError> {
        environment_from_hdr_bytes(bytes, HdrLimits::DEFAULT)
    }

    /// Reads and decodes a Radiance `.hdr` file from `path`. Requires the `hdr` feature.
    ///
    /// # Errors
    ///
    /// Returns [`EnvMapError::Decode`] if the file cannot be read or is not a valid
    /// Radiance HDR image.
    #[cfg(feature = "hdr")]
    pub fn from_hdr_file(path: impl AsRef<std::path::Path>) -> Result<Self, EnvMapError> {
        let bytes = std::fs::read(path).map_err(|e| EnvMapError::Decode(e.to_string()))?;
        Self::from_hdr_bytes(&bytes)
    }

    /// Whether `self` and `other` are the same map bit for bit: dimensions, every texel
    /// channel and the whole importance-sampling [`Distribution2D`] (marginal and every
    /// conditional `func`/`cdf`/integral), compared by `f32::to_bits`. What "every node
    /// builds the identical map from the same bytes" means, checked.
    #[must_use]
    pub fn bitwise_eq(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.pixels.len() == other.pixels.len()
            && self
                .pixels
                .iter()
                .zip(&other.pixels)
                .all(|(a, b)| env_map_distribution::bits_equal(a, b))
            && self.distribution.same_bits(&other.distribution)
    }

    /// Whether any texel above the horizon gives light; the middle row of an odd-height map
    /// counts. The same at every [`EnvRotation`].
    #[must_use]
    pub(crate) const fn has_upper_light(&self) -> bool {
        self.upper_light
    }

    /// The map as the eye reads it through its acceptance cone: 360 x 180 texels of luminance
    /// in the map's own frame (no turn, no exposure), built at the first call and kept with the
    /// map.
    pub(crate) fn acceptance_luminance(&self) -> &Arc<AcceptanceLuminance> {
        self.acceptance.get_or_init(|| {
            Arc::new(env_map_acceptance::build(
                self.width,
                self.height,
                &self.pixels,
            ))
        })
    }

    /// Width in texels.
    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    /// Height in pixels.
    #[must_use]
    pub const fn height(&self) -> usize {
        self.height
    }

    /// The map's texels, row-major `[r, g, b]`, `width() * height()` entries.
    ///
    /// Read-only. Exposed so a front end can ship the EFFECTIVE map to a render server
    /// (`pleochroma_net::messages::envmap_asset`), which rebuilds it with
    /// [`Self::from_rgb`] and so holds the bit-identical map.
    #[must_use]
    pub const fn texels(&self) -> &[[f32; 3]] {
        self.pixels.as_slice()
    }

    /// Row-major `[r, g, b]` texel buffer, `width() * height()` entries -- exposed so
    /// `renderer::env_map_gpu::HdrEnvGpuData::upload` can build the
    /// `vec4<f32>`-padded storage buffer `spectral_transport.wgsl`'s `hdr_texels`
    /// binding reads, without duplicating this type's own row-major layout convention.
    /// `feature = "gpu"`: only that GPU-upload path calls this.
    #[cfg(feature = "gpu")]
    #[must_use]
    pub(crate) fn pixels(&self) -> &[[f32; 3]] {
        &self.pixels
    }

    /// The importance-sampling [`Distribution2D`] backing [`Self::sample`]/[`Self::pdf`].
    ///
    /// Exposed, like [`Self::pixels`], so `renderer::env_map_gpu::HdrEnvGpuData::upload`
    /// can flatten its marginal/conditional cdf and function
    /// arrays into the storage buffers `spectral_transport.wgsl`'s `dist1d_find_bucket`/
    /// `dist2d_sample`/`dist2d_pdf` binary-search, without duplicating this type's own
    /// row-major layout convention. `renderer::gpu::transport_check`'s Tier 2 self-test
    /// uses the same accessor to upload an independent synthetic map. `feature = "gpu"`:
    /// both callers only exist under that feature.
    #[cfg(feature = "gpu")]
    #[must_use]
    pub(crate) const fn distribution(&self) -> &Distribution2D {
        &self.distribution
    }

    /// Maps equirectangular `(u, v) in [0,1)^2` to a unit direction. See the struct docs
    /// for the convention. `u`/`v` outside `[0, 1)` are wrapped/clamped rather than
    /// producing an out-of-range angle.
    #[must_use]
    pub fn uv_to_direction(u: f32, v: f32) -> Vec3 {
        let u = u.rem_euclid(1.0);
        let v = v.clamp(0.0, 1.0);
        let theta = v * PI;
        let phi = u * 2.0 * PI;
        // `sin` of the reflected argument, `cos` of the direct one: `v * PI` rounds badly near
        // the south pole, while `cos` is well-conditioned there. This keeps the direction's
        // `sin(theta)` consistent with the pdf [`Self::sample`] reports for it (see
        // `pdf_uv_to_solid_angle`).
        let sin_theta = (v.min(1.0 - v) * PI).sin();
        let cos_theta = theta.cos();
        let (sin_phi, cos_phi) = phi.sin_cos();
        Vec3::new(sin_theta * sin_phi, cos_theta, sin_theta * cos_phi)
    }

    /// The inverse of [`Self::uv_to_direction`]: maps a (not-necessarily-normalized,
    /// non-zero) direction to equirectangular `(u, v) in [0,1)^2`. Degenerate at exactly
    /// the poles, where every `u` maps to the same point. The signed-zero convention
    /// of `atan2(x, z)` selects 0 for positive-zero `z` and 0.5 for negative-zero `z`.
    #[must_use]
    pub fn direction_to_uv(dir: Vec3) -> (f32, f32) {
        Self::scaled_map_direction(dir).map_or((0.0, 0.5), Self::scaled_direction_to_uv)
    }

    /// Divide by the largest component to keep angles even for directions that cannot
    /// be normalized by their original Euclidean norm in f32.
    fn scaled_map_direction(dir: Vec3) -> Option<Vec3> {
        let scale = dir.abs().max_element();
        (dir.is_finite() && scale > 0.0).then(|| dir / scale)
    }

    fn scaled_direction_to_uv(d: Vec3) -> (f32, f32) {
        let theta = d.x.hypot(d.z).atan2(d.y);
        let phi = d.x.atan2(d.z);
        let v = theta / PI;
        let u = (phi / (2.0 * PI)).rem_euclid(1.0);
        (u, v)
    }

    /// Bilinearly-filtered RGB radiance lookup for an arbitrary direction. Wraps around
    /// the seam in `u` and clamps at the poles in `v`.
    #[must_use]
    pub fn radiance_rgb(&self, dir: Vec3) -> [f32; 3] {
        let (u, v) = Self::direction_to_uv(dir);
        self.sample_bilinear(u, v)
    }

    /// Spectral radiance at `lambda_nm` for a direct (non-importance-sampled) direction
    /// lookup: bilinear RGB lookup, then [`rgb_to_spectral_radiance`].
    #[must_use]
    pub fn radiance_at(&self, dir: Vec3, lambda_nm: f32) -> f32 {
        rgb_to_spectral_radiance(self.radiance_rgb(dir), lambda_nm)
    }

    /// Importance-samples a direction from two independent uniform randoms in `[0, 1)`,
    /// proportional to the map's solid-angle-weighted luminance. Returns `(direction,
    /// rgb_radiance_at_that_direction, pdf)`, where `pdf` is in **solid-angle measure**
    /// (`integral of pdf(w) dw over the sphere == 1`), not the raw `(u,v)`-texel measure
    /// [`Distribution2D`] works in -- see [`pdf_uv_to_solid_angle`] for the Jacobian.
    #[must_use]
    pub fn sample(&self, u0: f32, u1: f32) -> (Vec3, [f32; 3], f32) {
        let (u, v, pdf_uv) = self.distribution.sample(u0, u1);
        let dir = Self::uv_to_direction(u, v);
        let rgb = self.sample_bilinear(u, v);
        let pdf = pdf_uv_to_solid_angle(pdf_uv, v);
        (dir, rgb, pdf)
    }

    /// The pdf (solid-angle measure) that [`Self::sample`] would assign to `dir`,
    /// computed independently of any particular sample -- what a future BSDF/light MIS
    /// combination needs (Veach's balance/power heuristic evaluates each technique's pdf
    /// at every sampled direction, including ones the other technique produced).
    #[must_use]
    pub fn pdf(&self, dir: Vec3) -> f32 {
        let Some(d) = Self::scaled_map_direction(dir) else {
            return 0.0;
        };
        let (u, v) = Self::scaled_direction_to_uv(d);
        let pdf_uv = self.distribution.pdf(u, v);
        let sin_theta = d.x.hypot(d.z) / d.length();
        pdf_uv_to_solid_angle_from_sin(pdf_uv, sin_theta)
    }

    /// [`Self::radiance_rgb`] for a WORLD direction of a map turned by `rotation`: the lookup
    /// happens at `rotation.to_map(dir)`. The identity looks `dir` up untouched, bit for bit.
    #[must_use]
    pub fn radiance_rgb_rotated(&self, dir: Vec3, rotation: EnvRotation) -> [f32; 3] {
        self.radiance_rgb(rotation.to_map(dir))
    }

    /// [`Self::sample`] for a map turned by `rotation`: the direction is returned in the
    /// WORLD (`rotation.to_world` of the map-frame draw); the RGB and the pdf are exactly the
    /// unrotated draw's (a rigid turn keeps solid angle).
    #[must_use]
    pub fn sample_rotated(&self, u0: f32, u1: f32, rotation: EnvRotation) -> (Vec3, [f32; 3], f32) {
        let (dir, rgb, pdf) = self.sample(u0, u1);
        (rotation.to_world(dir), rgb, pdf)
    }

    /// [`Self::pdf`] for a WORLD direction of a map turned by `rotation`: the density at
    /// `rotation.to_map(dir)`.
    #[must_use]
    pub fn pdf_rotated(&self, dir: Vec3, rotation: EnvRotation) -> f32 {
        self.pdf(rotation.to_map(dir))
    }

    /// Bilinear sample of the texel grid at continuous `(u, v)`, wrapping in `u` and
    /// clamping in `v`.
    fn sample_bilinear(&self, u: f32, v: f32) -> [f32; 3] {
        if self.width == 1 && self.height == 1 {
            return self.pixels[0];
        }
        let (x0i, x1i, y0i, y1i, tx, ty) = self.cell(u, v);

        let p00 = self.texel(x0i, y0i);
        let p10 = self.texel(x1i, y0i);
        let p01 = self.texel(x0i, y1i);
        let p11 = self.texel(x1i, y1i);

        let mut out = [0.0f32; 3];
        for c in 0..3 {
            let top = p10[c].mul_add(tx, p00[c] * (1.0 - tx));
            let bottom = p11[c].mul_add(tx, p01[c] * (1.0 - tx));
            out[c] = bottom.mul_add(ty, top * (1.0 - ty));
        }
        out
    }

    /// The texel of the grid whose cell holds `dir`: the radiance the importance-sampling
    /// distribution weighs (it is piecewise constant over the cells), where
    /// [`Self::radiance_rgb`] interpolates between texel centers.
    #[must_use]
    pub fn radiance_rgb_nearest(&self, dir: Vec3) -> [f32; 3] {
        let (u, v) = Self::direction_to_uv(dir);
        let (x0i, x1i, y0i, y1i, tx, ty) = self.cell(u, v);
        self.texel(
            if tx < 0.5 { x0i } else { x1i },
            if ty < 0.5 { y0i } else { y1i },
        )
    }

    /// The four texels around `(u, v)` as `(x0, x1, y0, y1)` (wrapping in `u`, clamping in `v`)
    /// and the fractions `(tx, ty)` toward `x1` and `y1`.
    fn cell(&self, u: f32, v: f32) -> (usize, usize, usize, usize, f32, f32) {
        let fx = u.rem_euclid(1.0).mul_add(self.width as f32, -0.5);
        let fy = v.clamp(0.0, 1.0).mul_add(self.height as f32, -0.5);

        let x0 = fx.floor();
        let y0 = fy.floor();
        let tx = fx - x0;
        let ty = fy - y0;

        let width_i = i64::try_from(self.width).expect("the texture width fits i64");
        let height_i = i64::try_from(self.height).expect("the texture height fits i64");
        let wrap_x = |x: i64| -> usize {
            usize::try_from(x.rem_euclid(width_i)).expect("rem_euclid by the width is in 0..width")
        };
        let clamp_y = |y: i64| -> usize {
            usize::try_from(y.clamp(0, height_i - 1)).expect("the row is clamped to 0..height")
        };

        // `x0` and `y0` are floors of finite texel coordinates within about +-width/height.
        let x0_cell = glam::Vec2::splat(x0).as_i64vec2().x;
        let y0_cell = glam::Vec2::splat(y0).as_i64vec2().x;
        let x0i = wrap_x(x0_cell);
        let x1i = wrap_x(x0_cell + 1);
        let y0i = clamp_y(y0_cell);
        let y1i = clamp_y(y0_cell + 1);
        (x0i, x1i, y0i, y1i, tx, ty)
    }

    fn texel(&self, x: usize, y: usize) -> [f32; 3] {
        self.pixels[y * self.width + x]
    }
}

/// Converts a `(u,v)`-measure pdf (from [`Distribution2D`], `integral over the unit
/// square == 1`) to solid-angle measure for the equirectangular mapping used by
/// [`EnvironmentMap::uv_to_direction`].
///
/// # The Jacobian
///
/// `u = phi / (2*PI)` so `d(phi) = 2*PI du`; `v = theta / PI` so `d(theta) = PI dv`.
/// Solid angle `dw = sin(theta) d(theta) d(phi) = 2*PI^2*sin(theta) du dv`, and a pdf
/// transforms as the inverse of that Jacobian:
/// `pdf_solid_angle(w) = pdf_uv(u,v) / (2*PI^2*sin(theta))`.
///
/// Near the poles `sin(theta) -> 0` and this blows up; a texel row exactly at a pole
/// subtends zero solid angle, so this returns `0.0` there rather than `inf`/`NaN`
/// (matching the `sin(theta)` row-weighting in [`build_distribution`]).
///
/// # Why `sin(min(v, 1-v) * PI)` and not `sin(v * PI)`
///
/// The two are equal mathematically (`sin(PI - x) == sin(x)`), but not in `f32`: with `v` a few
/// ULPs below `1.0`, `v * PI` rounds to within half an ULP of `PI`, and `sin` of that argument
/// is of order `1e-6`. The rounding of the argument alone then moves `sin_theta`, and the pdf,
/// by several percent. Folding the reflection in first keeps the argument in `[0, PI/2]`, where
/// `1.0 - v` is exact (Sterbenz) and both `libm` and GPU `sin` are accurate to a couple of
/// ULPs. The CPU and the WGSL twin (`pdf_uv_to_solid_angle` in
/// `transport_physics/05_nee_env_sampling.wgsl`) then agree at the south pole. Away from the
/// poles the two forms differ by at most one rounding of the argument.
fn pdf_uv_to_solid_angle(pdf_uv: f32, v: f32) -> f32 {
    let theta = v.min(1.0 - v) * PI;
    pdf_uv_to_solid_angle_from_sin(pdf_uv, theta.sin())
}

/// The Jacobian division of [`pdf_uv_to_solid_angle`] with `sin(theta)` supplied by the
/// caller -- [`EnvironmentMap::pdf`] takes it straight off the direction, where it is
/// better conditioned than any `v`-derived form (see that function's own comment).
fn pdf_uv_to_solid_angle_from_sin(pdf_uv: f32, sin_theta: f32) -> f32 {
    if sin_theta <= 1e-6 {
        return 0.0;
    }
    pdf_uv / (2.0 * PI * PI * sin_theta)
}

/// Largest texel channel magnitude an [`EnvironmentMap`] keeps.
///
/// Far above any physical radiance (the sun is about `1e5` in scene-linear units), and low enough that the mean of
/// a 16384 x 8192 texel map stays finite in `f32`.
pub const MAX_TEXEL_RADIANCE: f32 = 1.0e9;

/// `value` with NaN replaced by `0.0` and the range limited to `[-MAX_TEXEL_RADIANCE,
/// MAX_TEXEL_RADIANCE]`; an in-range value is returned unchanged.
fn bounded_radiance(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(-MAX_TEXEL_RADIANCE, MAX_TEXEL_RADIANCE)
    }
}

/// Rec.709 relative luminance -- used only to weight texels for the importance-sampling
/// distribution, not for any colorimetric output.
fn luminance(rgb: [f32; 3]) -> f32 {
    rgb[2].mul_add(
        LUMINANCE_WEIGHTS[2],
        rgb[1].mul_add(LUMINANCE_WEIGHTS[1], LUMINANCE_WEIGHTS[0] * rgb[0]),
    )
}

/// Builds the [`Distribution2D`] for an equirectangular image, weighting each row by
/// `sin(theta)` (theta measured at the row's vertical centre) before handing the
/// weights to `Distribution2D::new`.
///
/// The single most important line in this module: an equirectangular map compresses
/// solid angle toward the poles, so importance-sampling proportional to raw texel
/// luminance would over-sample them relative to their actual visual contribution. The
/// white-furnace test in `tests/env_map_tests.rs` catches a missing/misapplied version.
fn build_distribution(pixels: &[[f32; 3]], width: usize, height: usize) -> Distribution2D {
    let mut weighted = Vec::with_capacity(width * height);
    for y in 0..height {
        let theta = (y as f32 + 0.5) / height as f32 * PI;
        let sin_theta = theta.sin().max(0.0);
        for x in 0..width {
            weighted.push(luminance(pixels[y * width + x]) * sin_theta);
        }
    }
    Distribution2D::new(&weighted, width, height)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod pole_tests;
