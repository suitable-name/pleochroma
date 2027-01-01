# pleochroma — physics notes

What the tracer, the lighting models and the metrics actually compute today, the
deliberate deviations from physical truth, the known simplifications, and the
bit-exact golden tests that guard against unintended drift. Every statement cites the
function that implements it (paths are relative to `src/`). For the public API and the
feature-flag summary see [the README](../README.md); for the GPU port and its
equivalence harness see [gpu.md](gpu.md). The [numerical contracts](numerical-contracts.md)
record operation domains, backend consumers and independent checks.

When a change alters one of the behaviours below, update this file in the same commit:
a sentence here that the code no longer satisfies is worse than no sentence.

## 1. The estimator in one page

- **Spectral sampling.** Each traced ray carries `NUM_CHANNELS = 8` wavelengths: a
  hero drawn over 380-780 nm plus seven companions rotated round the visible range by
  50 nm steps (`optics/raytracer/transport/mod.rs::wrapped_hero_wavelengths`). The hero
  is always slot 0 (`transport/inner.rs::trace_spectral_ray_inner`, `hero_idx = 0`).
- **One geometric path, eight Stokes vectors.** The hero's refractive indices decide
  every reflect/transmit branch and every direction; each channel keeps its own 4-vector
  Stokes state and its own running density `path_pdf[k]` (the density of "channel k as
  hero would have produced this exact path"). Polarisation is tracked with Mueller
  matrices (`optics/polarization`) in the frame of the current plane of incidence,
  rotated between bounces by `absorption.rs::rotate_stokes_to_plane_of_incidence`.
- **Wave normal versus Poynting direction.** Snell's law, Fresnel coefficients and the
  plane-of-incidence frame use the wave normal `k`; intersection and path length use the
  energy direction `S`. They differ only for the extraordinary / biaxial mode B while
  inside the crystal (`refraction/geometry.rs::poynting_dir_for_mode`).
- **Deterministic randomness.** Every stochastic decision is a pure hash of
  `(rng_seed, bounce, stream id)` (`optics/raytracer/sampling.rs::hash_u32` and the
  `*_STREAM` constants), so a sample is a pure function of its inputs.
- **Spectral MIS.** The eight channels are combined with the balance-heuristic weight
  `N * path_pdf[hero] / sum_k path_pdf[k]`, applied as one shared scalar
  (`optics/raytracer/color.rs::spectral_mis_weight`). With exit-event splitting (always
  on at the public entry points, `transport/mod.rs::trace_spectral_ray`) the sum runs
  over each channel's own compatibility family instead
  (`color.rs::integrate_channels_to_xyz_families`, `refraction/context.rs::narrow_compat`).
  The densities are rescaled once per bounce so the hero's is 1
  (`color.rs::normalise_path_densities`); the `<= 1e-12` fallback is then reachable only for
  a family that carries no light.
- **Termination.** Russian roulette after bounce 4 with survival probability
  `q = max_intensity.clamp(0.05, 1.0)` and a `1/q` rescale of every Stokes vector and of
  the staged split radiance (`transport/bounce.rs::apply_russian_roulette`); the loop is
  also capped by `max_bounces`.
- **Output.** Per-channel radiance is integrated against the tabulated CIE 1931
  observer (`color.rs::cie_1931_cmf`, delegating to `color/cie1931.rs`) into XYZ, then
  optionally von-Kries white balanced (section 5.4), then encoded (section 6).
- **Which estimator at a partial Fresnel event.** `Estimator::Branching` draws reflect or
  transmit with the hero's clamped reflectance; `Estimator::ExitCollection` adds the
  transmitted leaf at once and continues along the reflection with its physical weight
  (`optics/raytracer/estimator.rs`). The library's process default stays `Branching`, so
  every golden, pin, twin and harness keeps its values. The applications
  and the command line run exit collection, set at start-up (`Estimator::APP_DEFAULT`, applied
  with `set_default_estimator`); the command line has no estimator flag. The branching
  transport is the per-frame fallback where collection does not apply, and the command line's
  `--path-cache` and `--persist-cache` runs render with it.
  A scene can name its estimator
  (`GpuSceneRef::estimator`, `Some(..)` wins over a renderer's choice and over the process
  default). Where collection does not apply (light sampling by an HDR map or the
  Daylight + Sun rig, a surface that is not ideal, a Tray Reflection, a stone with tools) the
  trace runs `Branching`, on the CPU and on every GPU engine alike. The legacy bounce
  wavefront never collects: a frame that would collect there (by the scene's, the renderer's
  or the process default's choice), where collection applies, is
  declined (`GpuFrameError::LegacyWavefrontCollect`) and traced on the CPU.
## 2. Interfaces

### 2.1 Polished and ground facets

A polished isotropic interface uses scalar Fresnel amplitudes and the usual critical-angle
test at each wavelength. A polished uniaxial or biaxial interface uses the coupled crystal
response in `refraction/boundary.rs` and the WGSL crystal boundary modules. Its geometry applies
to entry, partial internal reflection, exit and total internal reflection. Ground facets use
the rough-dielectric BSDF described in section 3.

### 2.2 Crystal boundary fields

The two tangential components of the wavevector are continuous across a plane interface. In
units of the vacuum wavenumber, the electric field satisfies

```text
(ε − |q|² I + q qᵀ) E = 0
H = q × E
```

Here `q·q` is used in the dispersion equation for complex wavevectors. Fixing both tangential
components leaves a quartic in the normal component in a biaxial crystal. Isotropic media and
uniaxial crystals have analytic normal roots. A propagating mode must carry energy away from
the interface. An evanescent mode must decay away from it. Both enter the four complex
tangential E and H continuity equations. The normals of the wave and of the energy flow can
point to different sides of the plane.

The amplitude ratios are converted to unit-normal-flux Jones amplitudes using
`Re(E × conj(H))·n`. Evanescent solutions carry zero outgoing normal power. Repeated
propagating roots retain independent eigenfields orthogonal in the normal-power form. A
wave parallel to a uniaxial optic axis can have two incident polarizations. The boundary
response still depends on the facet orientation and on the two media.

For an air channel the complex s and p amplitudes are combined coherently before the
Stokes update. Separate crystal rays carry their own wave normal, Poynting direction and
eigenmode power. Total internal reflection can convert energy between these crystal rays.

The dispersion and boundary conditions follow Sluijter et al., JOSA A 26 (2009), section 6,
equations 41–44. [Open-access paper](https://repository.tudelft.nl/file/File_7083f1ab-a7b3-45c0-8a33-dbbfd0ee7949?preview=1#page=8)

### 2.3 Sampling and companion wavelengths

The branching estimator draws one of the propagating directions using the hero wavelength.
Its proposal mixes flux-based weights with a uniform share over those directions. Each
represented wavelength applies its own physical Stokes response and divides by the hero's
selection probability. Its spectral path density accumulates the probability that wavelength
would assign to the same event. A closed direction has zero proposal density. Crystal
mode conversion can change both wavelength-dependent directions used by the shared path.

### 2.4 Exit collection

Collection evaluates the same channels. It adds the reflected air leaf at entry and the
transmitted air leaf at an interior event. It then samples the crystal continuation using the
proposal conditional on the crystal channels. The sampled continuation uses that
probability in its throughput and its spectral density. A totally reflected hero can
still evaluate the air leaves of transmissive companions using the spectral prefix
densities. At the final allowed bounce the usual leaf truncation applies.

### 2.6 Dispersion, direction mismatch and exit-event splitting

Channels whose own Snell direction differs from the hero's are **not** dropped for the
whole trace:

- The match test is `directions_match`: `|a - b|^2 <= DIRECTION_MATCH_DISTANCE_SQ (= 2e-6)`, the cosine tolerance `1 - 1e-6` evaluated as a squared distance
  (`reflect_refract.rs::apply_refract_channel`, `uniaxial_entry.rs::apply_uniaxial_entry_transmit_channels`,
  `uniaxial_internal.rs`, `refraction/context.rs::narrow_compat`).
- A mismatched channel's **radiance** is zeroed at that event, but its `path_pdf[k]`
  keeps accumulating (technique k remains a member of every compatible channel's MIS
  family), and `narrow_compat` records the incompatibility at entry events.
- At the **exit** event (leaving the gem) the mismatched channel is resolved along its
  own refracted direction by one extra intersection test and a deterministic environment
  lookup at its own wavelength (`refraction/exit_split.rs::try_split_exit_channel`,
  Fresnel transmission from `compute_channel_transmission`). A probe that would re-enter
  the stone declines (an energy-loss truncation, like `max_bounces`). The staged
  `split_radiance` is committed only if the shared path itself escapes.
- A channel that cannot transmit at all where the hero did (`sin2_t_k > 1`) has density
  zero for that path.
- With splitting disabled (tests only) the same mismatch is plain chromatic termination
  (`path_pdf[k] = 0`).
- **Rule M (the "Tray Reflection" on).** With a tray mirror attached (section 5.2), a
  mismatched channel `k` is split at an exit event only if **neither** the hero's outgoing
  exit direction (from `hit_point + dir · 1e-4`) **nor** channel `k`'s own direction
  (from `hit_point + dir_k · 1e-4`) meets the floor (`TrayMirror::hit(..).is_some()`).
  Otherwise the channel takes the splitting-disabled branch: `stokes_k = 0`,
  `path_pdf_k = 0`, no probe. If the hero did not leave the stone at this event, its
  direction does not meet the floor. The test is
  `refraction/mod.rs::exit_leaves_via_floor`. It covers every mismatched exit channel
  whatever its intensity, a channel with zero intensity too, because `path_pdf[k]` feeds the
  other techniques' MIS weights; the GPU does the same (see [gpu.md](gpu.md)). Why: a probe cannot follow a floor bounce. Technique
  `j` produces channel `k`'s exit contribution only when both directions avoid the floor,
  and in exactly those cases the other heroes' densities stay in `k`'s family. Otherwise
  they drop out (`path_pdf = 0`) and the `k`-hero path, which follows the floor bounce
  for real, carries the full weight, so the spectral MIS stays unbiased. With the mirror
  off, none of this runs.

## 3. Absorption, pleochroism, inclusions, finishes

Everything in this section beyond absorption is opt-in. With no inclusion preset, no structure, no
facet surface and no edge abrasion the trace is bit-identical to one without the code
(`SurfaceScene::IDEAL`, `GemMaterial::inclusions == None`); the one exception is the frosted
facet, whose Lambertian bounce was replaced (section 11).

- **Absorption** is Beer-Lambert with an absorption tensor, evaluated along the path's
  *assigned* eigenmode: `alpha = e_mode . A . e_mode`
  (`raytracer/absorption.rs::channel_absorption_alphas_solved`, `apply_absorption_solved`).
  For an optically isotropic material the coefficient is the midpoint of the two
  eigen-directions' quadratic forms, which equals `alpha_o` for every built-in because
  `alpha_o == alpha_e` there. Path lengths are multiplied by
  `GemMaterial::absorption_path_scale` (1.0 for every built-in). Absorption only attenuates the
  light at the wavelength it travels at; it adds nothing at another wavelength.
- **Unpolarised body color** (`color/body_color.rs`). The color of an anisotropic stone in
  unpolarised light is mixed per wavelength from the eigenmode transmittances, before the
  colorimetric integration (it is not a mix of colors): `(2 T_o + T_e) / 3` for a uniaxial
  pleochroic stone and `(T_o + T_beta + T_e) / 3` for a biaxial one, so each principal axis of
  the absorption tensor weighs the same.
- **Physical chromophore mode (`optics::chromophore`).** Custom materials can specify a physical
  gem recipe (`ColorRecipe`) combining a host crystal (every host in `data/chromophores.toml`) with real mineralogical
  chromophores (transition metals, intervalence charge-transfer pairs, radiation centres). The CPU
  forward model resolves the recipe into $\le 8$ energy-domain Gaussian bands
  (`BandShape::GaussianEnergy`) per eigenmode (ordinary, extraordinary, and optional β ray for
  biaxial hosts), converting catalogue coefficients ($\text{cm}^{-1}$) to model units ($\text{mm}^{-1}$).
  Colorimetry (`color::body_color`) integrates transmittance at 1 nm resolution (380–780 nm) against
  CIE 1931 2° observer functions under CIE Standard Illuminant D65 and Incandescent (Planckian 3200 K),
  using CIEDE2000 ($\Delta E_{00}$) for color matching and color-change quantification.
  When stone width is unset (`0.0 mm`), materials with physics color default to
  `PHYSICS_DEFAULT_STONE_WIDTH_MM = 7.0 mm` via `effective_stone_width_mm`.
- **Inclusion scattering (opt-in, `scattering_sigma_s > 0`).** Homogeneous
  Henyey-Greenstein medium: one free-path distance and one scattered direction are drawn
  from the hero's `sigma_t` and shared by all channels; each channel's weight carries its
  own extinction (`scattering/hg.rs::maybe_scatter_or_extinguish`,
  `sample_henyey_greenstein_direction`). A scatter depolarises the Stokes vector and sets
  `k = S`. Russian roulette runs at scatter events too (`hg.rs::try_scatter_step`).
- **Frosted facets (opt-in per facet, `FacetFinish::Frosted`, a Ground facet).** The
  polished dispatch is replaced by a GGX rough dielectric
  (`raytracer/surface/ground.rs::apply_ground_bounce`; Walter et al. 2007, visible normals
  of Heitz 2018). One broadband `r_unpol` from the **hero** channel (clamped
  `[0.02, 0.98]`, the `R_UNPOL_SELECT_MIN/MAX` of `refraction/mod.rs`; `0.98` past the
  critical angle) still selects reflect or transmit for every channel; the probability of the
  branch drawn (`r_sel` or `1 - r_sel`) is folded into `path_pdf`. A micro-normal `m` is
  drawn from the anisotropic visible-normal distribution about the macro normal, the exact
  mirror or Snell law gives the direction at `m`, and the
  throughput is `F(m)/r_sel` (or `(1 - F(m))/(1 - r_sel)`) times the masking ratio
  `G2(i, o)/G1(i)`, **divided by the tabulated directional albedo** of the whole event
  (`surface/compensation.rs`: a deterministic quadrature of `E(alpha, cos, n2/n1)` on a
  10 x 16 x 17 grid, `alpha` 0.05 to 1, cos 0 to 86 degrees, index ratio 1/3 to 3, with the
  boost capped at 20x). A single-scatter GGX dielectric at `alpha` 0.45 loses roughly 10 to
  15 % of the energy (the design estimate, not yet measured with compensation off); the table
  puts it back, so a lossless rough slab holds its energy under the white furnace. A
  direction that ends on the wrong side of the macro surface carries weight 0. All channels
  share the direction; the Stokes vector is depolarised. `Frosted` is `alpha` 0.45; the
  grades **Ground (Fine)** and **Ground (Coarse)** are 0.30 and 0.50. NEE evaluates the same
  lobe (`ground.rs`, `nee_contribution_ground` in WGSL) with the balance heuristic over the
  density of the direction given the branch, as the Lambertian version did over `cos / pi`.
  The frosted event of the figures (`color/metrics/frosted.rs`) shares `GroundCtx`, so with the
  same draws render and figures take the same direction bit for bit.
- **Polished facets with roughness (opt-in, `FacetSurface` kind 2).** A real polish of RMS
  roughness `Rq` far below the wavelength keeps its sharp specular event and sends a fraction
  into a halo. The fraction is the total integrated scatter in its saturating form
  (`surface/tis.rs`; Bennett and Porteus, Harvey et al.): reflection from the medium of
  index `n1`, `1 - exp(-(4 pi n1 Rq cos(theta_i)/lambda)^2)`; transmission into `n2`,
  `1 - exp(-(2 pi Rq |n1 cos(theta_i) - n2 cos(theta_t)|/lambda)^2)`, with `Rq = 0` giving
  exactly 0 and no cap. It falls as `lambda^-2`, so a poor polish hazes blue. The event
  (`surface/dispatch.rs`): with the hero's halo probability
  `P = clamp(max(TIS_r, TIS_t), 1e-4, 1 - 1e-4)` (`halo_probability`) a micro-normal is drawn
  from the anisotropic GGX visible-normal distribution about the macro normal, and the
  polished dispatch evaluates the interface at that micro-normal, including crystal mode
  conversion and spectral splitting. Afterwards
  (`finish_facet_surface`) the throughput of every channel `c` is scaled by the true scatter
  fraction of what happened over the probability used: `TIS(c) / P` for the halo branch and
  `(1 - TIS(c)) / (1 - P)` for the specular branch, where `TIS` is `TIS_r` of the channel's
  own wavelength when the event reflected and `TIS_t` when it transmitted. The halo scale also
  carries the Smith masking `G1` of the outgoing direction; a halo direction that ends on
  the wrong side of the macro surface carries masking 0 and is killed.
  `path_pdf` takes the probability the channel's own technique would have drawn the branch
  with: `clamp(max(TIS_r(c), TIS_t(c)))` for the halo, one minus that (clamped likewise) for
  the specular branch. A transmission's share of the staged exit-split radiance is scaled by
  the same factor. The halo width is
  `alpha = 2 Rq/l_c` (the Beckmann width for a Gaussian-correlated surface, `l_c` the
  correlation length), interpolated log-log between the four presets because the packed
  word stores `Rq` and not `l_c`. Presets: Mirror `Rq` 1 nm (`l_c` 0.20 um, `alpha`
  0.010), Fine 2.5 nm (0.33 um, 0.015), Commercial 6 nm (0.48 um, 0.025), Prepolish 25 nm
  (1.25 um, 0.040). The `Rq` values scale published AFM and abrasive data; `l_c` is not
  published for gem laps and only sets the halo width, so treat them as appearance presets.
  The roughness is anisotropic: scratches are grooves, `alpha_across > alpha_along`, so the
  halo stretches across them. The ratio is `1 + 0.3 (preset - 1)` (**Scratch Strength**
  0.3, because the stone is swept across the lap); Custom uses the typed ratio.
- **The scratch direction and the sweep (`surface/sweep.rs`).** The lap moves along the
  tangent of the circle through the contact point, so the scratch on the facet runs along
  that tangent projected into the facet. With a dop arm whose line is at perpendicular
  distance `d` (`mast_distance_mm`, signed) from the lap centre and a contact radius
  `r >= |d|`, the scratch is turned from the girdle-parallel direction by
  `arm_offset + asin(d/r)`; `d = 0` (arm at the centre) gives a fan of zero width. The
  stone travels between an inner and an outer radius (the sweep range of the last polishing
  pass), and each sample draws `r` uniformly over it (`SURFACE_SWEEP_STREAM`), so the image
  shows the true mix of directions, a fan-shaped halo. Presets: Narrow 55 to 65 %, Typical
  40 to 80 %, Wide 20 to 95 % of the lap radius. **Custom Angle** (flag bit 30) fixes the
  angle and ignores the machine; **No Sweep** (bit 31) collapses the fan to the angle at the
  middle of the sweep. The machine is a per-user preference (`FacetingMachine`), never part
  of a design: the same design renders per cutter. The CPU decodes the same quantised packed
  word the GPU reads (`FacetSurface`).
- **Abraded edges (opt-in, `EdgeAbrasion`).** Within `width` of another facet's plane (the
  nearest-plane search of edge rounding) the surface is Ground with `alpha`; an optional
  TIS boost raises the polish's roughness to `halo_rq_nm` at the band's rim and lets it fall
  to zero over one more width. HG NEE through a banded exit drops the shadow exit
  (`EdgeBand`), on the CPU and in WGSL, so the density matches the bounce loop.
- **Oriented inclusions (opt-in, `GemMaterial::inclusions`).** The homogeneous
  Henyey-Greenstein estimator with the scattering coefficient made direction- and
  wavelength-dependent (`scattering/oriented.rs`, WGSL `11_oriented_scattering`). Along a
  straight segment the direction is constant and the host homogeneous, so
  `sigma_t,k = alpha_k + sigma_s,k(w)` is constant per channel and the same exponential
  free-path sampler applies. `sigma_s,k(w) = sigma_HG + sum_f sigma_f(w, lambda_k)` with
  needles `sigma_f sin(theta)` (theta the angle to the axis), plates `sigma_f |w . m|`,
  random needles `pi/4` on average, each scaled by `(550/lambda)^p`, `p` in {0, 1, 2, 4},
  by multiplication only. The event picks a component with probability
  `sigma_c(hero)/sigma_s(hero)` and samples its phase function; the direction is shared by
  all channels, and each channel owes the ratio of its own mixture phase to the hero's. A
  needle scatters onto the cone that keeps `w . t`: `s = w_o . t` from a truncated logistic
  of scale β (the code's fit parameter) about `w_i . t` (closed-form CDF) and the azimuth from a wrapped Cauchy of
  forwardness `rho`; the pdf is the product, so NEE and MIS evaluate it. A plate is a
  microflake mirror (GGX flake normals of width `alpha_f` about `+-m`, weight
  `|w_i . m'|/|w_i . m|`, exact as `alpha_f -> 0`). Random needles are a fixed discrete
  mixture of 64 Fibonacci axes, sampled and evaluated alike. Zoned stones use a 48-step
  bisection of the optical depth (`oriented_zoned.rs`) and, like zoned haze, no
  scattering-point NEE. The cone is the physical origin of asterism and chatoyancy; a
  faceted stone shows fragments of it (a dome primitive is not modelled).
- **Bragg domains (opt-in, `InclusionSet::structure`; opal, labradorite).** A procedural
  domain map (`inclusions/domains.rs`: jittered grid, nearest of 27 cells, integer hashes
  identical on CPU and GPU) carries, per domain, a lattice normal (random for opal, the
  crystal-frame lamella normal plus a mosaic for labradorite), a period and an active flag.
  The first-order Bragg wavelength inside the medium is `lambda_B = 2 d n_eff cos(theta)`
  (opal `lambda_B(0) = 2.3325 D` with `d = sqrt(2/3) D`, `n_eff` from silica 1.45 and matrix
  1.365 at packing 0.74; labradorite `2 n d`, n = 1.56, pair period 150 to 250 nm), with a
  second order at 0.3 times the strength when `lambda_B/2 >= 380 nm`. The coefficient is
  `sigma_B = kappa_d G(lambda; lambda_B)` with a Gaussian profile of relative width
  "purity". The reflection direction is the mirror law at the (mosaic-perturbed) normal and
  does **not** depend on wavelength, so it fits hero-wavelength sampling. The free flight is
  sampled by **spectral delta tracking** (Kutz et al. 2017,
  `scattering/delta_tracking.rs`): a majorant drives tentative collisions along the
  segment, the hero accepts a real reflection with probability `sigma_B,hero/sigma_bar`, and
  each channel owes `sigma_B,k/sigma_B,hero` (real) or
  `(1 - sigma_B,k/sigma_bar)/(1 - sigma_B,hero/sigma_bar)` (null), both non-negative;
  `path_pdf[k]` carries the same ratios. At most 1024 tentative collisions are followed per
  segment. Tracking runs over `[0, min(t_h, hit_t))` and the homogeneous event (haze, silk)
  competes with it: independent Poisson processes superpose. A reflection takes no
  scattering-point NEE and no phase MIS partner. The patch sizes (0.05, 0.2, 0.5 model units
  for Pinfire, Harlequin, Broad Flash), the purity and the coverage are looks; real domain
  sizes are not published.
- **Edge rounding (opt-in, `GemMaterial::edge_rounding_radius > 0`).** A *shading-normal*
  perturbation, not geometry: within the radius of the nearest neighbouring facet plane the
  normal is blended toward the angle bisector of the two facet normals with a smoothstep
  (`optics/raytracer/intersect.rs::shading_normal_near_edge`, called from
  `transport/inner.rs::trace_spectral_ray_inner`). Intersections still use the flat
  planes. With radius `0.0` (every built-in) the function returns the facet normal
  untouched.

## 4. Next-event estimation and light/BSDF MIS

NEE exists for an `EnvironmentSource::HdrMap` (the map's importance distribution) and for
the sun cone of the `DaylightSun` rig (a uniform direction in the sun disc, pdf
`1 / solid angle`). `transport/mod.rs` passes `environment_supports_nee(environment)`
(`environment/nee.rs`) as `enable_nee`, and `environment/nee.rs::sample_environment_for_nee`
returns `None` for every other analytic rig, which has no importance distribution. It fires
at two kinds of event:

- **Volume scattering events** use the HDR map's importance distribution to draw an initial
  interior direction for Henyey–Greenstein scattering and oriented inclusions. The shadow
  follows Snell transmission at every crossing and looks up the environment along the final
  exterior direction. It applies extinction over the material segments and carries the two
  Fresnel polarization components separately. The shadow supports an ideal polished scalar
  exit, including a spectral split whose hero and split rays reach the environment. It also
  supports up to four parallel crossings, including cavity exit and re-entry. A dispersive
  chain with multiple crossings shares geometry at normal incidence, where each channel
  pays its own Fresnel transmittance over the common path. The path must fit in the
  remaining bounce budget, including the final environment lookup. Total internal
  reflection, crystal mode changes, rough or abraded interfaces, and other paths outside
  this domain use the full continuation weight.
- **Frosted exterior events** (`surface/ground.rs::nee_contribution_ground`): only for the two
  outcomes that leave the surface into the outward half-space (a reflection while outside, a
  transmission while inside). The light direction is drawn from the environment, the facet's
  GGX lobe is evaluated at it (`GroundCtx::eval`), and the deposit carries the balance
  heuristic of the light density against the lobe's density. The Lambertian
  `scattering/frosted.rs::nee_contribution_frosted_exterior` is kept only as a reference for
  the CPU unit tests. No shadow ray is needed for a convex stone: a surface
  point moving outward along its own outward normal cannot re-enter a convex solid. That
  argument fails for a concave stone, whose groove walls face a cavity, so with tools a
  real shadow probe is cast against the whole stone and the sample is deposited only on a
  miss. A frosted
  *entry* transmit (into the crystal) is deliberately not NEE-sampled.

Both volume proposals express their directional density in the initial interior solid
angle. Refraction moves the radiance lookup while the two balance weights stay in that
initial measure and sum to one on a shared path. The direct deposit evaluates the
transmission and no-scatter path deterministically. The continuation samples that same
path, with Fresnel branch and free-flight survival probabilities compensated in its
throughput. The direct calculation includes those factors in the terminal spectral
technique densities used for color integration.

A validated volume carry follows polished transmissions in either direction across an
interface and supplies the complementary weight at escape or when resolving an eligible
split channel. Reflection, a new scatter or an unsupported boundary ends that carry. A
frosted-surface carry applies to a direct escape from that surface.

## 5. Lighting

### 5.1 Models and presets

`environment/mod.rs::LightingPreset` has presets over six
`LightingModel`s; the table lists them (each model is described in 5.2). The CPU radiance is `environment/rig.rs::direction_lighting`; the WGSL
twins live under `renderer/shaders/` (see [gpu.md](gpu.md)).

| Preset | Model | Illuminant | White balance |
|---|---|---|---|
| Daylight | Studio | tabulated CIE D65 | identity |
| Incandescent | Studio | Planckian 3200 K | Planckian -> D65 |
| IlluminantA (Incandescent A) | Studio | Planckian 2856 K | Planckian -> D65 |
| RingLights | Studio | Planckian 5000 K | Planckian -> D65 |
| DarkSpotlight | Studio | Planckian 6000 K | Planckian -> D65 |
| IsoHemisphere | IsoHemisphere | tabulated CIE D65 | identity |
| LightTent (default) | LightTent | Planckian 5000 K | Planckian -> D65 |
| DaylightDome | DaylightDome | tabulated CIE D65 | identity |
| DaylightSun | DaylightSun | tabulated CIE D65 | identity |
| Aset | Aset | three Gaussian bands | identity |
| WhiteTray, ShopLights, WindowDaylight | LightTent (variants) | tabulated CIE D65 | identity |

`LightingPreset::params` gives each preset's color temperature and `spot_mult`
(Incandescent and IlluminantA 1.2, RingLights 1.6, DarkSpotlight 2.4, WhiteTray 0, all
others 1.0). The D65 curve is
the CIE 15:2004 table, not a 6500 K blackbody (`environment/spectral.rs::d65_relative_spectral_power`).

### 5.2 What each model computes

All rig directions come from `optics/studio_rig.rs::StudioRig::new(light_yaw,
light_pitch)`: the key at `(cos p sin y, sin p, cos p cos y)`, the fill at yaw
`+0.78 pi` and pitch `clamp(0.65 p, 0.15, 1.2)`, and sixteen ring emitters whose slot 0
shares the key's azimuth and whose following slots are `22.5 deg` apart in the key's
rotation sense.

- **Studio** (`rig.rs::studio_rig_lighting`): a dark charcoal backdrop
  (`0.015 + 0.012 (0.5 y + 0.5)`, floor `0.005`), a key softbox `key_dot^28 * 12 *
  spot_mult`, a fill softbox `fill_dot^18 * 4.5`, and the sixteen ring pinpoints
  (`((dot - 0.96) / 0.04)^6 * 22 * spot_mult` inside `dot > 0.96`), all times exposure.
  It ignores the observer.
- **Sky axis.** The Grading tray and the Contrast view measure the elevation `e` of a
  direction from the plane normal to a unit vector, the sky axis
  (`EnvironmentSource::Studio::sky_axis`): `sin e = dot(direction, sky axis)`. At `e = 0` a
  direction is on their horizon, at `e = 90` degrees on their zenith. These two read the axis;
  every other lighting is fixed to the stone. The default axis is `+Y`, table up. The code
  that builds the lighting of a frame points the axis from the stone to the camera
  (`EnvironmentSource::for_viewer`, `-forward`). The engines draw the description they are
  given.
- **IsoHemisphere** (`rig.rs::iso_hemisphere_lighting`), the Grading tray: an evenly lit half
  sky about the sky axis. The radiance is 1 above its horizon and zero below (smoothstep over
  `dot(direction, sky axis) = -0.05..0.05`), times the observer head-shadow term. At
  0 degrees of elevation the radiance is 0.5; at 90 degrees, along the sky axis, it is 1
  (without the head). It stays with the viewer: turning the view turns the stone in front of
  the light.
- **LightTent** (`rig.rs::light_tent_lighting`): tent walls `0.14 + 0.08 max(y, 0)` cut to
  a tenth by three black cards at ring slots 4, 8 and 12 (`CARD_RING_SLOTS`, the ring
  positions a quarter, half and three quarters of a turn round from the key), an overhead
  softbox `1.4 * spot_mult`, a spark light at the fill direction `5 * spot_mult`, and
  `0.02` black velvet below the horizon.
- **DaylightDome** (`rig.rs::daylight_dome_lighting`): sky only, `0.10 + 0.08 (1 - max(y, 0))`,
  an aureole `0.30 * max(sun_dot, 0)^8`, and `0.04` ground. There is no sun disc.
- **DaylightSun** (`LightingModel::DaylightSun`): the same sky and aureole plus a
  hard-edged sun disc of angular radius 0.27 degrees (diameter 0.54; `SUN_DISC_COS = 0.9999889`,
  solid angle about `7.0e-5` sr) at radiance `SUN_RADIANCE = 40 000`, D65 spectrum. At the
  default key pitch of 72 degrees the sky irradiance on a horizontal plane is `0.577` and the
  sun's `2.65`, so the sun is about 82 % of the light (74 % at 30 degrees, 83 % at 90).
  It is sampled analytically: next-event estimation draws a uniform direction in the cone
  (pdf `1 / solid angle`) and combines with the BSDF by the balance heuristic, on CPU and
  GPU alike. NEE acts at frosted exteriors; a polished facet is a delta interface, so it
  finds the sun by its exit direction and flashes whole, with dispersion fringes. The sun
  follows the horizon blend but is not shadowed by the observer's head.
- **Aset** (`rig/aset.rs::aset_radiance`, `DirectionLighting::Banded`), the Contrast view:
  zones by elevation `e` about the sky axis (smoothed 2 percent in `sin e`): green
  0-45 degrees, red 45-75, blue 75-90, black below the horizon with As Lit (a lit backdrop
  takes the place of the black), each a 20 nm FWHM Gaussian band at 540, 610 and 460 nm. At
  0 degrees of elevation it is half green and half black; at 90 degrees, along the sky axis,
  it is blue alone. The zones stay with the viewer. The wavelength is passed in place of the
  spectral power. Identity white balance, no head shadow in the picture; the figures score it
  as the Grading tray, with the scene's head angle (`color/metrics/ledger/sky.rs::metric_sky`).
- **Light-tent variants** use `TentParams { walls, cards, spark, ground, flat }`:
  ShopLights walls x3, no cards, ground 0.05; WindowDaylight walls x0.4, no cards or
  spark, ground 0.03, one broad key; WhiteTray walls x5 with `flat = 1` (uniform
  `0.9`), ground 0.8, `spot_mult` 0 (key and spark off). LightTent keeps the defaults.
- **Head shadow.** The lit models (every model but Studio and Aset) darken every exit
  direction inside the observer
  cone (dark within 14 degrees of the eye direction, gone by 18;
  `rig.rs::observer_visibility`, `HEAD_SHADOW_*_COS`). The observer is the reverse of the
  pixel's primary ray (`transport/inner.rs::trace_spectral_ray_inner`, `observer`).
- **Backdrop (a lit tray).** With `EnvironmentSource::Studio { backdrop > 0 }` the
  environment below the horizon is a matte tray of radiance `albedo * E_rig / pi`
  (`E_rig` = the rig's irradiance on an upward-facing plane, resolved on the host by
  `render_setup::Backdrop::resolve` and carried as one `f32` at exposure 1; the model
  arms apply the exposure and the spectrum). There is one lookup for every escape: a
  camera ray that misses the stone and a ray that leaves it through the pavilion at any
  bounce see the same tray in the same direction. The horizon is `y = 0` under a lighting
  fixed to the stone. Under the Grading tray and the Contrast view it is the horizon of the
  sky axis, so the tray stays behind the stone in every view. White is albedo 0.90 (the
  default), Grey 0.18, Black 0.02; `backdrop = 0` is **As Lit**: the preset's own ground is
  used unchanged (nothing below the horizon of the sky axis for the grading dome, the ISO
  convention, and for the Contrast view). The Contrast view's Ray-Traced table
  (`renderer/whitted/env.rs`) holds the tray too and is read at the height about the sky
  axis. An HDR map ignores the backdrop. The metrics, tilt curves and the optical overlay do
  not read it. The figures close the back of the stone: light that leaves through a
  down-facing facet reads nothing, whatever its direction. The picture lights such a ray by
  its direction, from the backdrop or from the preset's own ground.
- **Stone shadow.** The optional "Stone Shadow" uses a horizontal plane touching the
  culet, at `y_p = y_min − 1e-5 R_b` (`y_min` the lowest vertex, `R_b` the bounding-sphere
  radius). Its spectral irradiance ratio is `T(p, λ) = E_with(p, λ) / E_open(λ)`,
  decomposed as `T = 1 − B + C`: `B` is the blocked geometric fraction and `C` is light
  redirected through the stone by forward photons. Every preset has one illuminant
  spectrum and the geometry factor `G` does not depend on wavelength, so the spectrum
  cancels from the ratio. Exposure, paper albedo, observer glare, head shadow and camera
  position do not affect the map. Ordinary-index refraction, dispersion and directional
  absorption determine the transmitted color.
  - **Light tables.** Both tables run over the 32 768 cells of the hemisphere, each of
    solid angle `ΔΩ = 2π / 32768`. Gathering uses the weight `g_i = G(ω_i) cos θ_i ΔΩ`
    and photon emission `e_i = G(ω_i) ΔΩ`, without the cosine, so `Σ g = E_open`. The
    direct sun disc is added analytically to both tables as one more cell, with
    `g_sun = L_sun Ω_sun max(key_y, 0)` and `e_sun = L_sun Ω_sun`.
  - **Blocked fraction (gather).** For the center `p` of each texel, lifted by
    `ε = 1e-4 R_b`, `B(p) = (1/n_B) Σ_k blocked(p, ω_k)` with `ω_k` drawn from the gather
    table at the stratified points `(k + ξ) / n_B`; `ξ` is a per-texel
    Cranley–Patterson offset and `blocked` is 1 when the ray hits the bounding sphere and
    then the stone (tools included), else 0.
  - **Redirected fraction (photons).** A photon starts on the bounding-sphere disc of
    radius `R_b` perpendicular to its emission direction and carries incident flux
    `w = Λ π R_b² / N_emit` with `Λ = Σ e`. A photon that hits the stone selects one of 20
    spectral bands. Each group of 20 emissions within a photon chunk rotates the band
    order independently, including a partial group at the end of a chunk. The selected band has probability `1/20` and a photon landing on the
    tray deposits `20 w τ_b` into that band by a bilinear splat over four texel centers.
    The band contribution to `C` is the deposited flux divided by `A_texel E_open`,
    where `A_texel = (2H / N)²`. A separable Gaussian filters `C` using five rows of
    scratch storage. The blocked fraction retains its original texel values.
  - **Transport.** The 20 bands are centered at `λ_b = 390 + 20 b` nm. The selected band's
    index determines refraction and its unpolarized Fresnel reflectance sets the reflection
    probability at every interface. The band stays fixed during internal reflection and
    re-entry from air gaps. An interior segment of length `L` in direction `d` transmits
    `t_b = 1/(2 m) Σ_modes Σ_{j ∈ {2b, 2b+1}} exp(−(p_j L + q_j (d·axis)² L))`.
    Each band averages two of Ray-Traced's 10 nm absorption bins over the `m` absorption modes,
    retaining directional pleochroism. From the eighth bounce on, Russian roulette keeps an
    interior path with probability `q = min(1, τ_b)` and divides the retained weight by `q`.
  - **Map geometry.** The map is centered on the midpoint `(c_x, c_z)` of the vertex
    ranges with half extent `H = 3 R_xz`, where `R_xz` is the largest horizontal distance
    of a vertex from the center. It has `N × N` texels (256 for Preview, 512 for Final)
    and 20 bands. With `u = (x − c_x)/H`, `v = (z − c_z)/H`, the stored value fades to one
    toward the edge: `T ← 1 + (T − 1)(1 − smoothstep(0.85, 1.0, max(|u|, |v|)))`.
  - **Lookup (identical on CPU and GPU).** A ray with `dir.y < 0` that starts above the
    plane hits it at `t = (y_p − origin.y) / dir.y`; if `|u| > 1` or `|v| > 1` there
    is no shadow. Otherwise `f_x = clamp((u + 1) N/2 − 0.5, 0, N − 1)` (likewise `f_y`),
    `f_b = clamp((λ − 390)/20, 0, 19)`, and `T` is the bilinear value at the four
    surrounding texels, interpolated linearly between the two nearest band centers with
    plain multiplies and adds (no fused multiply-add on either side).
  - **Applying the factor.** An escaping downward ray intersects the plane and scales
    only its tray term: `tray = max(backdrop · T, f32::MIN_POSITIVE)`. The positive
    floor preserves the distinction between a fully dark tray and As Lit.
  - **Where it applies.** Analytic studio lights with a backdrop, excluding the Grading
    tray, "Contrast View (ASET-Style)" and HDR panoramas. Under the two lightings that stay
    with the viewer the request is kept and applies under a studio light. Tilt views, metrics, thumbnails and optical
    overlays omit it. Preview maps serve the live viewport (an interactive render
    request); every other render (exports, jobs, final images, batches and the passes
    of an adaptive export) uses a Final map.
- **Tray reflection.** The optional "Tray Reflection" makes the tray a smooth, glossy
  surface on the Stone Shadow's plane (`y_p` above, bit for bit; the same operations as
  the map's frame, shared by `tray_plane.rs`), infinite like the tray itself. Its value is
  the head-on reflectance `R0`, and the reflectance rises towards 1 at grazing angles by
  Schlick's approximation, `F = R0 + (1 − R0)(1 − cos θ)^5` with `cos θ = −dir.y`. It is
  wavelength-independent and unpolarized: the floor depolarizes the Stokes vector
  (`miss.rs::handle_miss`, `depolarize_and_scale`). About 0.04 is black acrylic or glass (with the Black backdrop,
  the classic jewelry-photo look); 1 is a mirror. What the surface does not reflect is
  the matte tray, including the Stone Shadow's factor when that is on:
  `L = (1 − F) · tray(P) + F · L(P, reflected)`, where the reflected direction is
  `(dir.x, −dir.y, dir.z)`. The arithmetic of `TrayMirror::hit` is plain multiplies and
  adds (no explicit `fma`), so the WGSL twins repeat it operation for operation.
  - **Floor bounce and flush (path tracer).** A ray that escapes downward and meets the
    plane deposits the tray part with the MIS weight times `(1 − F)` (the shadow
    included), then **flushes**: the radiance and split radiance so far are integrated
    with the family integration that finishing a path uses
    (`bounce_body.rs::flush_radiance_to_nee`), at *that moment's* `path_pdf`
    and `compat`, and added to the NEE accumulator, and both are zeroed. Deposits made
    before the floor must not be weighted by the later path. The Stokes vector is
    depolarized and scaled by `F`, the previous plane normal is forgotten, and the path
    continues along the reflection from `point + reflected · 1e-4`. No termination and no
    miss record: the path has not escaped. After a floor bounce the next escape takes the
    MIS weight 1, since the carried weight was consumed. A floor bounce uses one of
    `max_bounces` (CPU and GPU), so a path with none left drops the reflected continuation.
    A ray that does not meet the plane is the matte miss, bit for bit.
  - **Rule M.** Spectral MIS with exit splitting needs a companion channel's exit to be
    resolved along its own direction; a probe cannot follow a floor bounce, so a
    companion is split only when neither the hero's exit direction nor its own meets the
    floor (section 2.6, `refraction/mod.rs::exit_leaves_via_floor`).
  - **Exit collection.** The collected-leaf estimator is off while the mirror is on, on
    CPU and GPU (`bounce_body.rs`, `collect_active`). It is also off for a stone with tools on
    every engine, so a hybrid frame never mixes estimators.
  - **Ray-Traced.** Deterministic: both escape sites call `whitted/chain.rs::resolve_escape`
    (twin `wt_floor_escape`). A ray that meets the floor adds `(1 − F) · leaf` and pushes a
    reflected branch with factor `F` (starting at `point + reflected · 1e-4`, outside the
    stone). A leaf leaving a stone with tools is still traced for re-entry; only a convex
    stone's leaf (or a leaf met when the worklist has no room) resolves directly through the
    floor split. The reflected child is pushed only while the depth cap allows it and the
    worklist keeps its reserved last slot; otherwise it resolves as the environment along
    the reflected direction, without searching the stone, on CPU and GPU. Frosted facets
    keep their per-facet mean and do not see the floor.
  - **Where it applies.** As the shadow: analytic studio lights with a backdrop, excluding
    the Grading tray, "Contrast View (ASET-Style)" and HDR panoramas. Otherwise the request is declined with
    "Tray reflection needs a studio light with a backdrop." (or, for a stone that is not
    closed, "Tray reflection needs a closed, nondegenerate stone."), decided by
    `render_setup/tray_mirror.rs::tray_mirror_for`. Tilt views, metrics,
    thumbnails and optical overlays omit it. It works together with the Stone Shadow.
- **Metered exposure.** The presets give very different amounts of light: `E_rig / pi` is
  about 0.18 for the daylight sky, 0.27 for the window, 0.51 for the light tent, 1 for the
  grading dome and 4 to 9 for the Studio rigs (key plus ring sparks). The apps therefore
  hand the tracer `tray.rs::metered_exposure(exposure, preset, yaw, pitch)` =
  `exposure * METERED_PAPER_RADIANCE / (0.90 * E_rig / pi)`, an incident-light meter:
  white paper under any preset at any light pose gets the radiance the grading dome gives
  it (0.90, an off-white sheet after the ACES curve), and the user's exposure is a
  compensation on top. The dome's own reading is 1, so under the grading tray the exposure factor is the
  user's exposure alone.
  HDR maps are not metered. Render jobs and the wire scene carry the
  metered value, so a worker or the CLI reproduces the picture without knowing about the
  meter. Scores never read it: the figures read a dome, or under another lighting the light
  against white paper in that same light, both at exposure 1
  (`color/metrics/ledger/sky.rs::metric_sky`).

### 5.3 HDR panoramas

`EnvironmentSource::HdrMap` looks up RGB and lifts it to a spectrum per channel with
`renderer/env_map/env_map_spectrum.rs::rgb_to_spectral_radiance`. The triple is split into a
neutral part `w = min(r, g, b)` and a non-negative chroma remainder `(r - w, g - w, b - w)`.
The neutral part is lifted with three wide asymmetric Gaussian bumps centred at 615, 545
and 465 nm, whose coefficients come through a fixed 3x3 matrix (`NEUTRAL_TO_BUMP`) chosen
so the spectrum's XYZ equals the linear-sRGB image of `(w, w, w)`; a grey texel therefore
keeps its smooth wide-bump spectrum unchanged. The chroma is lifted with three narrower
bumps centred at 635, 540 and 450 nm through an entrywise-positive matrix
(`CHROMA_TO_BUMP`), so its coefficients are never negative and the final `max(0, ..)` never
acts. XYZ is linear in the spectrum, so the sum reproduces the XYZ of the input triple
for every non-negative RGB, saturated primaries included, to within 2e-3 per linear-sRGB
channel when the spectrum is integrated at 1 nm (`tests/env_map_tests.rs`).
There is no metamerism, and values above 1.0 scale the bump height instead of acting
narrow-band. No white balance is applied to an HDR frame (section 5.4). The CPU constants
and the `mul_add` order are mirrored by the WGSL twins
(`transport_physics/05_nee_env_sampling.wgsl`, `environment.wgsl`).

The scene's exposure (unmetered, section 5.2) scales the looked-up RGB before the lift
(`environment::hdr_rgb_at_exposure`, carried as `EnvironmentSource::HdrMap::exposure`):
every miss lookup, every NEE draw and every Ray-Traced leaf, on the CPU and on the GPU
(`GpuTransportParams::hdr_exposure`, the Ray-Traced uniform's exposure slot). The importance
distribution and its pdfs do not depend on it, and exposure 1 skips the multiply, so an
unexposed map renders as it always did.

A map can be turned. `EnvironmentSource::HdrMap::rotation` (`EnvRotation`) is a yaw about the
vertical axis, computed once in `f64` and stored as a cosine and a sine. Every lookup turns the
world direction into the map's frame, and every direction drawn from the map is turned back
into the world; the texel colors, the pdfs and the importance tables are unchanged. The scene
carries the turn as `HdrOrientation`: a yaw, and a switch that adds the camera's yaw so the map
turns with the camera. A map that is not turned (a yaw of exactly zero) returns each direction
untouched: no rotation arithmetic is applied, so the lookup is bit-identical to an unrotated
map.

### 5.4 White balance

For `EnvironmentSource::Studio` the final XYZ is multiplied by a Bradford-LMS von Kries
scale that maps the preset's illuminant white to D65 at equal luminance
(`color.rs::compute_illuminant_white_balance`, `apply_von_kries_white_balance`, applied in
`transport/inner.rs::trace_spectral_ray_inner`). The rule is explicit:
`LightingPreset::uses_white_balance()` is true only for the presets with a Planckian
illuminant, so only those five are adapted: Incandescent, IlluminantA, RingLights,
DarkSpotlight and LightTent. The scale is the identity for the presets that sample the tabulated D65 curve
(`uses_d65`: Daylight, IsoHemisphere, DaylightDome, DaylightSun, Aset and the tent variants).
`HdrMap` skips the transform entirely (the Bradford matrices are not exact
inverses, so running it at scale one would not be the identity in `f32`).

## 6. Tone mapping and encoding

`color/space.rs::ColorSpace::encode` with `ToneMap::AcesFilmic`: the ACES curve
(`color.rs::aces_tonemap`) is applied to **luminance only**, the XYZ vector is rescaled by
that one ratio, any channel above 1.0 is brought back by the highlight rule (below), then the
true piecewise transfer function is applied and each channel is quantised by rounding to the
nearest code value (`mul_add(255.0, 0.5)`).

The default rule, `HighlightRule::KeepColor` (`color/gamut.rs::fit_keeping_color`), keeps a
too-bright color's chromaticity and dims it; it blends toward white only for tone-mapped
luminance above 0.8 (diffuse white), fully from 1.0. `HighlightRule::Whiten` (the bounded
radial gamut walk toward the white point, `color/gamut.rs::project_to_gamut_bounded`, selected
per process with `color::set_highlight_rule`, on the command line `--highlights whiten`)
keeps the luminance instead, so a bright saturated red, blue or violet turns pale (red to
pink): those hues carry little luminance for their channel values and reach the ceiling
first. KeepColor is the default because it keeps lightness and hue and gives up to 60 % more
chroma on a bright sapphire than Whiten.

## 7. The metrics model

The figures describe what one eye sees of the stone from one direction. They do **not** run the
spectral path tracer. A ray leaves the eye, meets the stone and is followed until its light has
left the stone again. What is recorded is the **ledger** (`color/metrics/ledger/record.rs`): for
every cell of the face the directions in which its light leaves (the leaves), and the share of the
cell's incident light that each leaf carries. The ledger depends on the stone (planes, concave
tools, finishes, material) and on the eye direction, not on the lighting. Every figure is a sum
over it under a named sky and head, so one trace gives the figures under every light
(`color/metrics/pose_figures.rs::trace_pose_set` and `sum_pose_figures`;
`color/metrics/evaluate.rs::evaluate_gem_optical_metrics` is the two in a row).

**Cells and rays.** A pose has one eye direction and parallel rays. The cells are a square grid
in the view plane through the stone's origin: `FACE_GRID` = 48 cells across for every shown or
stored pose figure, `SCREEN_GRID` = 24 inside search loops (`color/metrics/model.rs`). Half the
side of the square is the widest vertex of the stone along the picture's right or down axis times
`GRID_MARGIN` = 1.01, so the square holds the whole silhouette, the ends of an elongated outline
included (`color/metrics/ledger/frame.rs::silhouette_half_extent`). Each cell's ray starts twice
the bounding radius before its point (`anchored_cell_ray`). A cell whose ray misses the stone is
not part of the face. Every energy and area figure reads the refractive indices at
`FIGURE_WAVELENGTH_NM` = 589.3 nm, and the stone counts as clear: body color absorbs nothing in
these figures. An index override moves the material's curves by one difference; a Cauchy curve
moves exactly, any other curve becomes the Cauchy curve that is exact at 420, 589.3 and 620 nm and
approximates it between them, and a flat curve stays flat
(`pleochroma-cut-core`, `material/selection.rs::apply_overrides`).

**The chain.** `color/metrics/ledger/chain.rs::trace_cell` follows the light of one cell from
facet to facet. At a polished surface the light is split by the crate's own Fresnel amplitudes,
with one Stokes vector carried along and the phase shift of total reflection
(`color/metrics/ledger/interface.rs`); the light that leaves is a leaf, the reflection off the
outside of the stone as glare, and the reflected light inside goes on. A birefringent stone is
followed as up to two rays, one per crystal mode, with every polished surface solved by the
crystal boundary solver of the path tracer (`color/metrics/ledger/crystal.rs`,
`color/metrics/ledger/chain/walk.rs`). A frosted facet does not split the light: one seeded
draw of the render tracer's ground lobe (`GroundCtx`, `alpha` 0.45) takes all of it, unpolarized
(`color/metrics/frosted.rs`), so a frosted figure is a Monte Carlo estimate, reproducible but not
smooth in the facet angles. Each segment starts `RESTART_SHARE` = 0.0001 girdle half-widths past
the surface it left. The light of a ray stops being followed, and counts as **unresolved**, when
it is below `CHAIN_CUTOFF` = 0.001 of the cell's incident light, after `CHAIN_MAX_SEGMENTS` = 128
internal segments, when the cell has met `CHAIN_MAX_SURFACE_EVENTS` = 4096 surfaces, when it
meets no facet, or when the crystal solver has no answer. On a stone with concave tools, light that leaves and meets the stone again is
followed as a branch; at most `WORKLIST_CAPACITY` = 4 branches wait at one time, and a branch the
list cannot take is unresolved (`color/metrics/ledger/chain/reentry.rs`). A leaf that leaves
through a facet whose outward normal has `y` below `DOWN_FACING_Y` = -0.05 leaves through the back.

**What the figures ignore.** Oriented inclusions, Bragg domains (play-of-color, schiller), the
polish halo (TIS and scratches) and abraded edges are not in the ledger; the Checks tooltip, the
Verdict and the Compare header say "Figures ignore Inclusions / Surface Finish / Play-of-Color"
when one is on. Of the surface finishes only Frosted is traced; Ground Fine and Ground Coarse
stay polished here. Every face-up entry point has a `_finished` twin that takes a
`FinishedStone` (planes, tools and one `FacetFinish` per facet).

**Skies and head.** A sky gives a leaf its light `L`, 1 being the white of the model, and the
viewer's head a visibility `V` of its direction; a figure reads `L` (the head removed) and `L V`
(`color/metrics/ledger/sky.rs::Sky::light_toward`). Every sky has a **closed back**: a leaf
through the back reads 0, whatever its direction. The rated standard (`Sky::standard`) is an even
dome about the line of sight: `L = smoothstep(-0.05, 0.05, c)` with `c` the dot product of the
leaf and the axis, and the picture's soft head of `STANDARD_HEAD_DEG` = 16 degrees (dark within
14, gone by 18). Every rating uses it (`color/metrics/canonical.rs::canonical_environment`). The
comparison skies are an even dome, a dome that fades with `max(c, 0)` and a dome
`2 c sqrt(1 - c^2)`, read with a hard head of 10 degrees. The figures of a view are scored under
`color/metrics/ledger/sky.rs::metric_sky`: under the Grading tray and the Contrast view the
standard dome with the scene's head angle, under every other studio preset and every HDR map the
`RigSky` (`color/metrics/ledger/rig_sky.rs`). Its `L` is the picture's own light at 550 nm, at
exposure 1 and without the tray, divided by the light of white paper lying flat where the tray is;
it has a head only where the picture of the preset has one. The disc of the direct sun is read
through a cone of `RIG_ACCEPTANCE_DEG` = 3 degrees, and an HDR map through a copy blurred over
that cone. A light that gives white paper none has no reference: nothing is traced, and the
observation is unavailable with `ObservationReason::MissingReference`.

**Energy.** Each figure is a mean over the cells on the stone whose numbers are all finite
(`color/metrics/ledger/budget.rs::BudgetSink`), in percent of the light on a cell; `w` is the
weight of a leaf. **Brilliance** is `w L V` summed over the leaves that were inside the stone,
**Glare** the same over the reflections off the surface, **Brightness** their sum, **head
shadow** `w L (1 - V)` and **unresolved** the share that was not followed. These are the
**active energy record** (`ActiveEnergy`, `color/metrics/types.rs`), which every sky has; a rig
can light a direction above white, so Brilliance can pass 100 there. The **light budget**
(`LightBudget`) exists under an even dome only: it adds **leak** (the weight of the leaves that
went through the stone and out of its back) and **dark sky** (`w (1 - L)` of every other leaf),
and Brilliance + Glare + Head shadow + Leak + Dark sky + Unresolved = 100. Only under a dome does
the unresolved share bound the error that the cutoff leaves in an energy figure
(`ActiveEnergy::unresolved_bounds_error`); under a rig or a map the missing light could count
many times over. The **head ladder** (`HeadLadder`) holds Brilliance and Glare at head angles of
0, 10, 16, 23 and 30 degrees and Brightness under the three comparison skies; a rig whose picture
has no head has none.

**Classes.** Each cell is sorted by its own shares, every light clamped to the white of the model
(`color/metrics/ledger/appearance.rs`), the rules in this order. **Window**: at least
`WINDOW_LEAK_SHARE` = 0.5 of its light goes out of the back. **Lit**: the light through the stone,
glare left out, is at least `DARK_LUMINANCE_FACTOR` = 0.18 of white. **Extinct**: every other
cell; it is extinct by the head when the head blocks at least as much as the back, the dark sky
and the unresolved share together. Windowing and Extinction are the shares of the face in percent,
and lit, window and extinct cells add up to 100.

### 7.1 Zones (ASET-style) and Contrast

Two face-up figures are read from the same ledger as the others
(`color/metrics/ledger/appearance/zones.rs` and `contrast.rs`; the result is
`color/metrics/aset.rs::AsetAreaShares`).

- **One zone function.** `optics/raytracer/environment/rig/aset.rs::aset_zone_amplitudes_about(d,
  axis)` returns `[red, green, blue, below]` of the unit direction `d` about the unit direction
  `axis`, with `sin e = dot(d, axis)` the sine of the elevation above the plane normal to `axis`.
  `aset_zone_amplitudes(d)` is the same about `+Y`, table up. The Contrast view's `aset_radiance`
  calls it about the sky axis of the frame, and the figures of a view call it about the line of
  sight, so the picture and the counted shares follow one rule (test `tests_aset_zones.rs` pins the
  radiance bit for bit). The zones are green 0-45°, red 45-75° and blue 75-90° of that elevation,
  the ranges the published ASET key uses; they stay with the viewer. The edges are this program's
  own smoothing of the sharp limits: a smoothstep on `sin e` across 43.4-46.6°
  (`ASET_EDGE_45_LO/HI`, 0.6871-0.7271) and 71.1-80.4° (`ASET_EDGE_75_LO/HI`, 0.9459-0.9859),
  times the horizon blend `smoothstep(-0.05, 0.05, sin e)` (about ±2.87° around the horizon). Red,
  green and blue sum to the horizon blend and `below = 1 - horizon_blend`, so the four amplitudes
  sum to one. For any exit with `sin e > 0.05` the horizon blend is exactly 1 in `f32`, so `below`
  is exactly 0 there. The figures' closed back and the picture's backdrop are two things: the
  figures count light that leaves through a back facet as leak whatever its direction, and the
  picture shows the backdrop, or black with As Lit, below the horizon.
- **Which zone a cell counts in.** A cell's zones are those of its **main leaf**, the leaf with
  the most weight among those that were inside the stone, the first one on a tie; the elevation is
  measured from the plane perpendicular to the line of sight of the pose. A cell without such a
  leaf, or with more unresolved light than its main leaf carries, is Lost; a main leaf through the
  back is Leak; any other cell adds the four amplitudes of its main leaf, the `below` one to Leak.
  Glare takes no part. Every cell weighs the same (an area share), and Red + Green + Blue + Leak +
  Lost = 100. Only Leak corresponds to ASET's leakage; Lost has no ASET counterpart and is never
  called a color or zone of it. The zone Leak is decided by the main leaf and Windowing by the
  whole light of a cell, so the two are not one number.
- **Contrast** (`color/metrics/ledger/appearance/contrast.rs`) is Pleochroma's own measure. The
  lightness of a cell is the CIE `L* / 100` of the light the eye gets from it, glare included,
  above white counted as white. Contrast is 100 times the mean difference in lightness over every
  pair of left-right and up-down neighbors that both have a value, times the grid over
  `CONTRAST_GRID` = 48, at most 100, and 0 without a pair. An evenly bright or evenly dark face
  reads 0. A high value means a finely broken pattern of bright and dark, not a better grade. GIA
  and AGS describe contrast in words only (the relative size, arrangement and contrast of bright
  and dark areas seen face-up; Moses et al., Gems & Gemology 40(3), 2004); no numeric formula is
  published, so this one is not a GIA or AGS figure.
- **Trademark.** ASET is a registered trademark of the Gemological Institute of America, Inc. (GIA).
  Pleochroma is not affiliated with or endorsed by GIA or the American Gem Society; "ASET-style"
  only means that the zones use the same elevation ranges.

### 7.2 The tilt sweep

A sweep covers the four azimuths 0, 45, 90 and 135 degrees with 181 tilts each, from -90 to +90
degrees in steps of one (`color/metrics/sweep.rs`). The table-up pose is the rating's own pose and
is the same value at tilt 0 of every axis, so a sweep of all four axes traces it once: 721 poses
(`total_evaluations`). Each pose is one trace on the `FACE_GRID` square of its own view, summed as
it runs (`color/metrics/pose_batch/pose_sinks.rs`). The stored curves are Brilliance, Extinction
and Windowing under the standard: the sky and the head stay with the viewer while the stone is
tilted. A sweep of all axes reads further curves from the same leaves
(`color/metrics/sweep/extras.rs::AxisExtras`): the parts of the light budget, Brilliance without a
head, the three curves for a dome that stays with the stone (a viewer who walks around it, where
the zenith is over the table), Brightness under the even and the fading dome with the hard head,
and figures of the table cells, those whose ray enters through the table. A point without a value
holds -1. **Tilt to window** is the smallest tilt at which the Windowing of a half axis reaches
`WINDOW_ONSET_PCT` = 10, interpolated between two degrees, and "never" when none does
(`color/metrics/sweep/window_onset.rs::tilt_to_window`).

### 7.3 Fire, Scintillation and the rock difference

**Fire** (`color/metrics/ledger/fire.rs`) is the returned light that can show a spectral color.
Every leaf that was inside the stone and carries at least `FIRE_LEAF_MIN` = 0.05 of its cell's
light is followed again along its own path, surface by surface, at `FIRE_BLUE_NM` = 420 nm and at
`FIRE_RED_NM` = 620 nm (`color/metrics/ledger/dispersion.rs::leaf_dispersion`); in a
birefringent stone the leaf's own ray is followed with the crystal of each wavelength. The angle
`delta` between the two exit directions is the spread of the leaf. A leaf is **unpaired** when its
path cannot be followed at both wavelengths: another surface or none is met, a passage is a total
reflection, the crystal solver has no answer, or the light of a concave stone meets it again. The
color fill `f(delta)` rises linearly from 0 at `atan(FIRE_SPREAD_LO_MM / REFERENCE_DISTANCE_MM)`
(2.0 mm at 300 mm, 0.382 degrees) to 1 at `atan(FIRE_SPREAD_HI_MM / REFERENCE_DISTANCE_MM)`
(6.4 mm, 1.222 degrees). Fire is `100 / M` times the sum of `w f(delta) L V` over the paired
leaves, `M` the cells on the stone with finite numbers; the weight of the unpaired strong leaves
and the mean spread of the returned light are reported beside it.

**Scintillation** and the **rock difference** (`color/metrics/ledger/rock.rs`) use five views on
the cells of the pose: the pose and the same view turned by `ROCK_DEG` = 3 degrees about its right
and about its up axis, both ways. The light and the viewer stay where they are, so the direction
of a leaf of a turned view is turned back before the sky and the head are read. Scintillation is
100 times the mean over the cells of the largest lightness less the smallest; the rock difference
is 100 times the mean of half the difference of the two views about one axis plus half that about
the other. Both are means over the same cells: those on the stone with a value in all five views.
Without such a cell there is no figure.

### 7.4 Other consumers and determinism

**Doubling** (`color/metrics/doubling.rs::DoublingSink`) is the mean angle in arc-minutes between
the strongest leaf of each of the two rays of a cell, where both leave through one facet and light
the eye, weighted by the two weights and exit cosines; it is 0 without such a pair. The face-up
tone reads the leaves that were inside the stone, each with `w L V` at its path through the stone
(`color/metrics/tone/sink.rs`). The pattern stack classes each cell under the standard
(`color/metrics/pattern.rs`), and the diagnostic image follows the chain along the rays of its
perspective camera (`color/metrics/image.rs`, `color/metrics/image_scint.rs`). Sums are `f64`,
over the cells in row order and the leaves of each in ledger order; rows are split statically over
the workers, so the result does not depend on the number of threads. The optics call the
platform's `sin`, `cos`, `atan` and `atan2`, so the figures are deterministic per platform and
not promised equal across platforms.

## 8. The GPU routing predicate

`GemMaterial::gpu_supported` is `renderer::buffers::gpu_material_decline(self).is_none()`
(`optics/materials/optics.rs::gpu_supported`); it is not `const`. A scene whose materials are
all supported is routed to the GPU when it is otherwise eligible. A material is CPU only when
one of its band sets has more than `MAX_ABSORPTION_BANDS` (8) bands, or, for a zoned material
in per-millimeter units, when its zoning has a mesh-shell zone, a scattering haze without
oriented inclusions, is invalid, or has a zone over 8 bands (`gpu_zoning_decline` names the
reason). The check reads material data only, so the viewer and the worker agree. Every
built-in, the three biaxial ones included, is supported. Whether the GPU actually reproduces
the CPU is what [gpu.md](gpu.md) and the recorded harness run are for.

`renderer::gpu_backend::scene_routes_to_gpu(material, geom, lighting)` is the
plane-only per-scene predicate: it is false for a stone with tools. `scene_routes_to_gpu_with_tools` also admits a concave stone
of up to `GPU_MAX_TOOL_PRIMITIVES` (128, the CPU's own bound) tools (the megakernel and the event-wavefront kernels trace those, see
[gpu.md](gpu.md)).

With "Stone Shadow", spectral GPU tracing uses the megakernel with an additional
storage buffer. Other spectral GPU routes, including browser event wavefront and
legacy wavefront, or an adapter without spare buffer capacity, render on the CPU.
Ray-Traced uses the same map on CPU and GPU; its RGB factors occupy the existing
environment buffer. The path cache declines the shadow visibly.

With "Tray Reflection", spectral GPU tracing uses the same megakernel tray variant: the
buffer's header words 10 to 12 carry the mirror (see [gpu.md](gpu.md)), and a mirror-only
scene uploads a header-only buffer. The event wavefront, the legacy wavefront and devices
or pipelines that cannot run the variant render on the CPU ("Tray reflection is traced on
the CPU on this graphics card."); Ray-Traced GPU never declines it, since its row is always
carried. Ray-Traced GPU gets one more uniform row. The path cache declines the reflection
("Path cache off: the tray reflection needs paths the cache does not keep.") visibly.

## 9. Deliberate deviations from physical truth — do not "fix" these

- **The reflect/transmit selection clamp** (section 2.2) — `[0.02, 0.98]`, used for the
  branch draw *and* its weight. Without it, grazing incidence puts `1/p` at 1e4 and
  produces fireflies; with it the estimator is still unbiased. The clamp bounds the weight of a
  branch that is really random: a branch that is exactly deterministic (a reflectance of exactly
  0 or 1, or a crystal channel of exactly zero power) is not randomized.
- **The path-density clamp** (section 2.2) — `[1e-4, 1 - 1e-4]`, only inside `path_pdf`.
  It keeps every technique's density positive so the MIS weights stay finite.
- **The Russian-roulette survival floor** — `q = max_intensity.clamp(0.05, 1.0)` with a
  compensating `1/q` weight (`bounce.rs::apply_russian_roulette`). A hard cutoff would
  bias the estimator dark on the long internal-bounce trains of high-index stones.
- **Ray-offset epsilon** — a re-traced ray starts `1e-4` past the hit point along its new
  direction (`bounce.rs::dispatch_bounce`; the same offset in
  `exit_split.rs::try_split_exit_channel` and the NEE shadow rays) so it does not
  immediately re-hit the facet it just left.
- **The direction-match tolerance** (`DIRECTION_MATCH_COS_TOL = 1 - 1e-6`, section 2.6) —
  two evaluations of the same refraction formula at the same index agree to a few ULPs,
  two different indices differ by orders of magnitude more; the tolerance separates those
  two cases and is not exact float equality. It is tested as a squared distance, because an `f32` cosine cannot resolve `1 - 1e-6` (17 steps below 1).
- **Luminance-only tone mapping** (section 6) — a per-channel tonemap is a hue-shifting
  operator, exactly wrong for saturated dispersion colors.
- **Bounded exit-split probe** — one extra intersection test per split channel, with a
  re-entering probe declined rather than recursed (section 2.6).

The stone shadow omits paper–stone interreflection and birefringent doubling of
caustics. It treats frosted facets and rounded edges as polished, sharp surfaces;
haze attenuates every interior photon segment by `exp(-sigma_s * L)` (no scattered light
reaches the paper), and zoned materials use their base absorption.
A fixed chunk order makes maps bit-identical across thread counts on one machine;
small ULP differences between operating systems are accepted.

The tray reflection is deliberately approximate: the floor is unpolarized (a single
Schlick reflectance for every polarization and wavelength), perfectly smooth (no blur),
and an infinite plane (no fade); frosted facets in Ray-Traced keep their per-facet mean and
do not see it; and the shadow map ignores the mirror's own interreflection (light that
bounces off the floor, through the stone and back to the floor). A floor bounce uses one of
`max_bounces`, so the last bounce's reflected continuation is dropped, and an overflowing
Ray-Traced leaf reads the environment without testing the stone. Surface Glare applies at the
first bounce only, so the stone seen in the tray keeps its full first-surface glare. The
denoiser has no primary hit for the mirrored stone (only bounce 0 is captured) and passes
those pixels through unfiltered, so the reflection stays noisier than the direct image.

## 10. Known simplifications and asymmetries (measured or bounded, not deliberate)

- **NEE exit transmittance** and the **frosted BSDF split** use the hero channel's index /
  reflectance for every channel (sections 3 and 4).
- **Frosted entry mode draw** ignores incident polarization (section 3).
- **`spectral_mis_weight` fallback** to weight 1.0 when the density sum is at most `1e-12`;
  the densities are relative to the hero's (rescaled once per bounce, section 1), so only a
  family that carries no light reaches it.
- **The three spectral-MIS weight sites disagree on the `1e-12` edge case.** When the
  density sum (over all channels, or over a channel's family) is at most `1e-12`, which with
  the densities relative to the hero's (rescaled once per bounce, section 1) only a family
  that carries no light reaches,
  `color.rs::spectral_mis_weight` and the family weight of
  `color.rs::integrate_channels_to_xyz_families` return 1.0, while the collected-leaf weight
  `refraction/exit_split.rs::leaf_mis_weight` returns 0.0 (the leaf is dropped). The case is a
  "should not happen" one (a live hero keeps its own density in every family it belongs to);
  `leaf_mis_weight` also returns 0.0 when the hero is not in the family, which is the correct
  value there.
- **Chromatic termination at interior events**: a companion whose direction diverges at
  an entry event loses its radiance for the rest of the trace (only the exit event is
  split), and the mismatched fraction is re-sampled by other samples that draw that
  channel as hero.
- **Mismatched-direction re-entry** at an exit probe is truncated (energy loss, section 2.6).
- **Mueller depolarisation** at scatter and frosted events is total.
- **HDR spectral lift** has no metamerism: every color gets one fixed smooth spectrum, and the
  XYZ of saturated colors round-trips to within the integration error stated in section 5.3.
- **Figures** are computed for one eye direction per pose and for a clear stone at one
  wavelength (Fire at two), without scattering inside the stone (section 7).
- **Render-physics approximations.** The compensation table divides by the
  directional albedo of the whole ground event and uses the geometric-mean width for an
  anisotropic lobe; the directionality of multiple microfacet scattering is not modelled.
  Plates are exact only as `alpha_f -> 0` (documented for `alpha_f <= 0.3`). A Bragg
  reflection and zoned silk take no scattering-point NEE. The halo width interpolates `l_c`
  between the presets. The GPU-versus-CPU Tier 2 ULP budgets of the oriented, Bragg and
  surface kernels (1024 to 2048) are provisional until a recorded harness run confirms them.

The stone shadow uses twenty 20 nm bands over 380–780 nm. Preview maps start at
256 × 256 texels with 256 gathered directions per texel and 1,500,000 emitted photons;
Final maps start at 512 × 512 texels with 1,024 directions and 12,000,000 photons.
The side of a map grows with the frame that holds the whole shadow: the base size is
multiplied by a frame scale between 1 and 2 (`MAX_RESOLUTION_SCALE`), so a map is never
smaller than its base size and never larger than twice it.
The map extends three stone radii in the x/z plane and fades smoothly to one over
its outer 15 %. Only the redirected term is filtered: a separable radius-two
Gaussian with σ = 0.75 texel. Bilinear filtering uses texel centers, with linear
interpolation between wavelength-band centers. Outside the map the factor is one.
The live viewport (an interactive render request) gets Preview maps; exports, jobs,
final images, batches and the passes of an adaptive export get Final maps.

## Capabilities at a glance

Each value below is the constant or the tested bound of the code; the doc-facts tests read the
table and compare every row.

| Capability | Value |
| --- | --- |
| Concave tools per stone (CPU tracer and GPU) | up to 128 |
| Tool binding on the GPU | the megakernel and, through `accumulate_with_tools`, the event-wavefront kernels (`docs/gpu.md`) |
| Absorption | attenuates the light at the wavelength it travels at; adds nothing at another wavelength |
| HDR spectral lift, saturated colors | round trip to within 2e-3 per linear-sRGB channel |
| Preview stone shadow map | 256 texels per side; 256 directions; 1500000 photons |
| Final stone shadow map | 512 texels per side; 1024 directions; 12000000 photons |
| Stone shadow map side | the base side times a frame scale of 1 up to 2 |

## 11. Bit-exact golden tests

"Stone Shadow" defaults off. With no map, the existing tray lookup, spectral
kernels, output and job formats retain their original paths and values, so the
tests below pin them unchanged. "Tray Reflection" also defaults off (0): with it off or no
mirror attached, every pixel, job file, golden test and wire byte to an old peer is unchanged,
and the megakernel's unshadowed, unmirrored sources stay byte-identical; the Ray-Traced GPU
kernel's text and parameter block gain the mirror row, whose all-zero value keeps the old
path.

`tests/raytracer_tests/golden_regression.rs` pins `f32::to_bits()` patterns of
`trace_spectral_ray` on real materials; `optics/raytracer/environment/tests/baseline_tests.rs`
(its `tests_baseline_bits.txt` table) pins the studio environment; `renderer/tonemap.rs` and
`renderer/frame_denoise.rs` pin output hashes; `tests/denoise_tests/main.rs` pins the
denoiser; and, with the `gpu` feature, `renderer/gpu/pin_tests.rs` pins whole-frame
`cpu_accumulate` output. They exist to catch *any* unintended drift in render output,
however small, across a refactor. Values that hold the bits of the platform math library are
those of x86_64 Linux with glibc and are compared there only; `scripts/run_pins.sh` runs every
pin of the workspace.

**The convention is not "these values must never change" — it is "these values must never
change silently."** When a genuine physics fix moves the pinned bits (a white-balance
correction, a new spectral lift, a sampling-rule change), the new values are captured
*with* a comment recording the old ones and why they moved, and, where practical,
cross-checked by an independent method (for example re-running with the new code path
forced off). Do not rebaseline one of these tests just to make a change pass: an
unexplained rebaseline defeats the purpose of the test, which is to notice that physics
drifted when nobody meant it to.

**Pins for the render physics.** The values pinned by the tests named below are the current
ones. When a re-capture moves a value, the previous value is kept as a comment next to the new one.

*Wavelength-dependent birefringence.* The extraordinary ray of **Sapphire** and **Ruby** (Malitson
and Dodge 1972; `n_e - n_o` is -0.008074 at 589.3 nm, the stored -0.0081 is kept; the
ordinary ray's Sellmeier `c` terms are Malitson's published resonance wavelengths squared, to
full `f32` precision) and of
**Synthetic Moissanite** (Wang 2013, 6H) has a wavelength curve, as do the principal curves
(alpha, gamma) of **Alexandrite** (Walling 1980, total 0.007581) and **Chrysoberyl (Yellow)**
(the same fit, total 0.007567), and **Benitoite**'s per-ray Cauchy fits (ordinary B-G 0.039,
extraordinary 0.046). The walk-off direction uses the true `n_e(lambda)` per channel on both
render copies (CPU `refraction/geometry.rs`, `uniaxial_entry.rs`, `reflect_refract.rs`; WGSL
`08e` and `08d`), which moves the Quartz family and Rutile. Diamond and every material without
a curve are unchanged. The pins that cover these are `golden_regression.rs` (the sapphire
column), `pleochroic_biaxial_wiring.rs` (Sapphire, Ruby, Synthetic Moissanite; Diamond and
Cubic Zirconia are the control), `gpu_golden_capture` (Ruby and Moissanite scenes), the
walk-off tests of the Quartz family and Rutile, the Alexandrite, Chrysoberyl and Benitoite
renders, and the CPU-versus-GPU parity for those.

*Ground facet.* The ground facet (GGX with energy compensation, in place of the Lambertian
bounce) moves frosted renders and tilt sweeps. The pins and tests that cover it are `pin_tests.rs`
`cpu_accumulate_zircon_frosted_daylight_pin`; `material_equivalence_finish.rs` (the frosted
furnace and the face-up brightness threshold); `white_furnace_energy_conservation.rs:190`;
`furnace_noise_floor.rs`; `nee_tests.rs:213`; `scattering/tests.rs`
`frosted_exterior_nee_deposits_the_analytic_sun_value`; and the GPU `estimator_check` furnace and
frosted scenes with `FROSTED_FURNACE_CONVERGENCE_TOLERANCE`.
`a_frosted_event_is_the_render_tracers_frosted_bounce` pins the shared `GroundCtx`. The `frosted` key bytes of a design do not change.

*Shaders.* Each unit changes the generated text, so the shader hashes and the
event-wavefront `KERNEL_SET_HASH` and `SOURCE_HASH` are re-pinned (see [gpu.md](gpu.md)).

A default `cargo test -p pleochroma` does not compile the `gpu`-gated pins; run
`cargo test -p pleochroma --features gpu` after touching anything under `renderer::gpu`
(see the README).

## 12. Concave stones: transport shortcuts

A stone with tools (`StoneGeometry::is_convex() == false`) is traced by the same loop as a
planar one; every convexity shortcut is gated on that predicate, so a planar design takes
the old code and stays bit-identical.

- **Bounce loop.** `intersect_stone_soa` replaces `intersect_polyhedron_soa`. `inside_gem`
  still toggles per crossing, which stays correct because every boundary of the material is
  a crossing; a hit after an exit is a legitimate re-entry across a cavity. Debug builds
  assert the flag against a point classification just before the hit.
- **Exit split.** `try_split_exit_channel` still drops a channel whose exit probe re-enters
  the stone. On a concave stone that is the largest energy risk, so debug builds count the
  dropped intensity (`exit_split_truncated_energy_take`) and the concave white-furnace test
  reports it next to its gate. If the measured loss is above the gate, the fix is a
  bounded (four-crossing) continuation of the split channel through the re-entry.
- **Edge rounding.** `shading_normal_near_edge` blends toward the nearest *plane*, so it is
  skipped for a hit on a tool surface and for a plane hit within the rounding radius of a
  tool.
- **Figures.** The chain of the figures uses the same intersector and tests every leaf of a stone
  with tools against it: light that meets the stone again is followed as a branch, and what the
  list of `WORKLIST_CAPACITY` = 4 waiting branches cannot take, or what is below the cutoff, is
  unresolved (`color/metrics/ledger/chain/reentry.rs`). The cell grid is a fixed sample set and
  under-samples a narrow groove just as it under-samples a narrow facet.
- **Caches.** `hash_geometry` extends `hash_planes` with the tool bytes only when tools are
  present, so a planar key is unchanged.

## 13. Geometry conventions

Every consumer of facet planes reads the same conventions (`geometry/plane.rs`,
`geometry/girdle.rs`, `geometry/brep.rs`).

- **Half-space form.** A plane is `n . x + d <= 0` with a unit outward normal `n` and
  `d < 0`, so the origin is strictly inside (`GpuFacetPlane`, the form the tracer and the GPU
  read). `GpuFacetPlane::try_new` normalizes `normal` and keeps `d` as the offset along the unit
  normal: it does not rescale `d`, and a zero normal or a non-finite coefficient is a
  `FacetPlaneError`.
  `GpuFacetPlane::to_halfspace_f64` gives the other form, `n . x <= m` with `m = -d`, which
  `stone_metrics` and the SIMD feasibility scan read.
- **Tier side.** `geometry/plane.rs::tier_is_crown_side` decides crown or pavilion from the
  sign of the angle alone: positive is crown, negative is pavilion, and zero is crown (the
  table) unless it is a sign-negative zero (`-0.0`, the culet). File order is never consulted,
  and a NaN angle is pavilion (parsers reject non-finite angles).
- **Girdle plane.** A girdle plane is one with `|n.y| <= GIRDLE_NORMAL_Y_EPSILON`
  (`geometry/girdle.rs`): a facet standing vertical within that tolerance.
- **Reconstruction.** `GemPolyhedron::from_planes` is deterministic: identical input gives
  identical bytes. It checks the plane count first, then each plane in input order, and
  returns the first error (a non-finite plane, a non-unit normal, a non-negative offset).
  It then divides every offset by the power of two nearest the largest one, a bit-exact
  operation, so every tolerance is relative to the stone's size. `untouched_planes` lists the
  input planes that contribute no facet to the reconstructed hull.
