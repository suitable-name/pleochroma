//! The biaxial optical indicatrix [`BiaxialIndicatrix`] (Fresnel's equation of the wave
//! normals, eigenvector extraction, walk-off) and the general Poynting-direction formula.

use super::{
    helpers::{canonicalize_eigenvector_sign, dot_fma, stable_orthonormal_basis},
    uniaxial::BirefringenceParams,
};
use glam::{Mat3, Vec3};
#[cfg(test)]
use std::cell::Cell;

/// A biaxial crystal's optical indicatrix.
///
/// Three principal refractive indices `n_alpha <= n_beta <= n_gamma` and the
/// orthonormal frame (world/model space) they are defined along (`axes` columns 0, 1,
/// 2 correspond to alpha, beta, gamma respectively). Uniaxial crystals are the special
/// case `n_alpha == n_beta` (positive) or `n_beta == n_gamma` (negative); isotropic is
/// all three equal.
#[derive(Debug, Clone, Copy)]
pub struct BiaxialIndicatrix {
    /// Smallest principal refractive index.
    pub n_alpha: f32,
    /// Intermediate principal refractive index.
    pub n_beta: f32,
    /// Largest principal refractive index.
    pub n_gamma: f32,
    /// Columns are the principal axes for alpha, beta and gamma.
    pub axes: Mat3,
}

impl BiaxialIndicatrix {
    /// Builds an indicatrix from its three principal indices and axis frame directly,
    /// with no ordering or orthonormality check on `axes`.
    ///
    /// The caller keeps `n_alpha <= n_beta <= n_gamma`: `GemMaterial::biaxial_indicatrix`
    /// guarantees it for materials, while [`Self::uniaxial`] passes `n_gamma = n_e`, which is
    /// below `n_alpha` for a negative crystal, so this constructor cannot assert the order.
    #[must_use]
    pub const fn new(n_alpha: f32, n_beta: f32, n_gamma: f32, axes: Mat3) -> Self {
        Self {
            n_alpha,
            n_beta,
            n_gamma,
            axes,
        }
    }

    /// Convenience constructor for the uniaxial special case (`n_alpha == n_beta ==
    /// n_o`, `n_gamma == n_e`), used by tests to pin the biaxial equation's reduction
    /// to the existing uniaxial formula (`BirefringenceParams::effective_extraordinary_index`).
    #[must_use]
    pub fn uniaxial(n_o: f32, n_e: f32, c_axis: Vec3) -> Self {
        let c = c_axis.normalize_or_zero();
        let (a1, a2) = stable_orthonormal_basis(c);
        Self::new(n_o, n_o, n_e, Mat3::from_cols(a1, a2, c))
    }

    /// Builds a genuinely biaxial indicatrix from the three principal indices plus a
    /// single reference axis (`gamma_axis`, the `n_gamma` principal direction): the
    /// other two principal axes are an arbitrary orthonormal completion via
    /// `stable_orthonormal_basis` -- the same placeholder-orientation convention used
    /// for every uniaxial material's `c_axis` (it does not model a gem's
    /// crystallographic orientation relative to its cut). See
    /// `materials::GemMaterial::biaxial_indicatrix` for the built-in entries that use this.
    #[must_use]
    pub fn from_gamma_axis(n_alpha: f32, n_beta: f32, n_gamma: f32, gamma_axis: Vec3) -> Self {
        let g = gamma_axis.normalize_or_zero();
        let (a1, a2) = stable_orthonormal_basis(g);
        Self::new(n_alpha, n_beta, n_gamma, Mat3::from_cols(a1, a2, g))
    }

    /// `1/n_i^2` for each principal index, in axis order -- the natural variable
    /// Fresnel's equation of the wave normals is quadratic in.
    #[cfg(test)]
    pub(super) fn b_coeffs(&self) -> [f32; 3] {
        [
            1.0 / (self.n_alpha * self.n_alpha),
            1.0 / (self.n_beta * self.n_beta),
            1.0 / (self.n_gamma * self.n_gamma),
        ]
    }

    /// Fresnel's equation of the wave normals (Born & Wolf, *Principles of Optics*,
    /// Sec. 14.2; Hecht, *Optics*, the "normal ellipsoid" construction), giving the two
    /// refractive indices allowed for a wave whose unit wave-normal direction is
    /// `wave_normal` (world space). Closed-form: with `(a, b, g)` the direction
    /// cosines of `wave_normal` in the principal frame and `b_i = 1/n_i^2`, the
    /// equation
    ///   a^2 (x-b_beta)(x-b_gamma) + b^2 (x-b_alpha)(x-b_gamma) + g^2 (x-b_alpha)(x-b_beta) = 0
    /// (x = 1/n^2) is a quadratic in `x`, solved directly -- no iteration. Returns
    /// `(n_slow, n_fast)` with `n_slow >= n_fast`.
    ///
    /// The unknown is shifted to the middle coefficient, `y = x - b_beta`, with
    /// `p = b_alpha - b_beta`, `q = b_beta - b_gamma` and `a^2 + b^2 + g^2 = 1`. The
    /// equation becomes `y^2 + M*y - b^2*p*q = 0` with `M = q*(a^2+b^2) - p*(b^2+g^2)`, whose
    /// discriminant `M^2 + 4*b^2*p*q` is a sum of two non-negative terms at the scale of the
    /// birefringence itself: nothing cancels. (The expanded form `x^2 - B*x + C = 0` has a
    /// discriminant `B^2 - 4*C` that subtracts two numbers near 0.4 to leave one near 1e-6,
    /// which keeps two digits in `f32`.) `p` and `q` come from the differences of the
    /// indices, `(n_beta - n_alpha) * (n_beta + n_alpha) / (n_alpha^2 * n_beta^2)`, because the
    /// difference of two nearly equal indices is exact in `f32` and the difference of their
    /// inverse squares is not. The root of larger magnitude comes from the sum of the roots
    /// and the other from their product `-b^2*p*q`, so neither is a difference of nearly equal
    /// numbers.
    ///
    /// Reduces exactly to the uniaxial formula when `n_alpha == n_beta`: substituting
    /// `b_alpha = b_beta = b_o` collapses the equation to `x = b_o` for every direction
    /// and the other root to `sin^2(theta)*b_e + cos^2(theta)*b_o` -- algebraically
    /// identical to `BirefringenceParams::effective_extraordinary_index`.
    ///
    /// Equal principal indices take the exact isotropic or uniaxial limit. A small
    /// nonzero difference still uses the two distinct optical eigenvalues.
    #[must_use]
    pub fn wave_indices(&self, wave_normal: Vec3) -> (f32, f32) {
        #[cfg(test)]
        WAVE_INDEX_SOLVES.with(|solves| solves.set(solves.get() + 1));
        let k = wave_normal.normalize_or_zero();

        let alpha_beta_degenerate = self.n_alpha == self.n_beta;
        let beta_gamma_degenerate = self.n_beta == self.n_gamma;

        if alpha_beta_degenerate && beta_gamma_degenerate {
            // Isotropic: all three principal indices agree, so every direction gives
            // exactly that index for both roots -- no quadratic (and no sqrt) needed.
            return (self.n_beta, self.n_beta);
        }
        if alpha_beta_degenerate {
            // Positive-uniaxial degeneracy: n_alpha == n_beta == n_o, n_gamma == n_e,
            // optic axis along principal axis 2 (gamma).
            return Self::uniaxial_wave_indices(k, self.axes.z_axis, self.n_beta, self.n_gamma);
        }
        if beta_gamma_degenerate {
            // Negative-uniaxial degeneracy: n_beta == n_gamma == n_o, n_alpha == n_e,
            // optic axis along principal axis 0 (alpha).
            return Self::uniaxial_wave_indices(k, self.axes.x_axis, self.n_beta, self.n_alpha);
        }

        // The shifted quadratic below assumes alpha <= beta <= gamma. A standalone
        // indicatrix may permute the principal indices together with its frame.
        if self.n_alpha > self.n_beta || self.n_beta > self.n_gamma {
            let (_, _, m) = self.transverse_projection(k, self.coefficient_shifts());
            let diagonal = m.x - m.z;
            let off = 2.0 * m.y;
            // The WGSL twin takes the square root of a fused sum, which `hypot` is not.
            let radius_sq = diagonal.mul_add(diagonal, off * off);
            let radius = radius_sq.sqrt();
            let b_mid = 1.0 / (self.n_beta * self.n_beta);
            // The WGSL twin rounds the product and the sum separately (no `fma`).
            let half_lo = 0.5 * (m.x + m.z - radius);
            let half_hi = 0.5 * (m.x + m.z + radius);
            let lo = b_mid + half_lo;
            let hi = b_mid + half_hi;
            return (lo.max(1e-12).sqrt().recip(), hi.max(1e-12).sqrt().recip());
        }

        // Genuinely biaxial (distinct ordered principal indices): the
        // general solve in `y = x - b_beta` (see the doc comment).
        let local = self.axes.transpose() * k;
        let (a2, b2, g2) = (local.x * local.x, local.y * local.y, local.z * local.z);
        let (n_alpha, n_beta, n_gamma) = (self.n_alpha, self.n_beta, self.n_gamma);

        let nb2 = n_beta * n_beta;
        let b_mid = 1.0 / nb2;
        // The differences of the coefficients from the differences of the indices: the
        // subtraction of two nearly equal indices is exact, the subtraction of their inverse
        // squares would not be.
        let p = (n_beta - n_alpha) * (n_beta + n_alpha) / ((n_alpha * n_alpha) * nb2);
        let q = (n_gamma - n_beta) * (n_gamma + n_beta) / (nb2 * (n_gamma * n_gamma));
        // `lin` is the doc comment's `M`, `prod` its `b^2*p*q`.
        let lin = q.mul_add(a2 + b2, -(p * (b2 + g2)));
        let prod = b2 * p * q;
        let disc = lin.mul_add(lin, 4.0 * prod).max(0.0).sqrt();

        // The root of larger magnitude from the sum, the other from the product of the roots
        // (-prod), so neither is a difference of nearly equal numbers.
        let (y_lo, y_hi) = if lin >= 0.0 {
            let y_lo = -0.5 * (lin + disc);
            (y_lo, if y_lo == 0.0 { 0.0 } else { -prod / y_lo })
        } else {
            let y_hi = 0.5 * (disc - lin);
            (if y_hi == 0.0 { 0.0 } else { -prod / y_hi }, y_hi)
        };

        let x_lo = b_mid + y_lo; // smaller x -> larger n (slow ray)
        let x_hi = b_mid + y_hi; // larger x -> smaller n (fast ray)

        let n_slow = 1.0 / x_lo.max(1e-12).sqrt();
        let n_fast = 1.0 / x_hi.max(1e-12).sqrt();
        (n_slow, n_fast)
    }

    /// Closed-form `wave_indices` for a uniaxial degeneracy: `n_o` is the
    /// direction-independent ordinary index, `n_e` the extraordinary principal index,
    /// and `c_axis` the optic axis. Reuses
    /// `BirefringenceParams::effective_extraordinary_index` rather than duplicating its
    /// algebra, and returns `(n_slow, n_fast)` with `n_slow >= n_fast` regardless of
    /// whether this is a positive (`n_e > n_o`) or negative (`n_e < n_o`) material.
    fn uniaxial_wave_indices(k_hat: Vec3, c_axis: Vec3, n_o: f32, n_e: f32) -> (f32, f32) {
        let theta = k_hat.dot(c_axis).clamp(-1.0, 1.0).abs().acos();
        let n_eff = BirefringenceParams::effective_extraordinary_index(n_o, n_e, theta);
        (n_o.max(n_eff), n_o.min(n_eff))
    }

    /// The two transverse electric-displacement eigenvectors, in (slow, fast) index order.
    ///
    /// Diagonalizes the 2-by-2 restriction of the impermeability tensor to the plane
    /// perpendicular to the wave normal. Shifting by the beta coefficient preserves the
    /// small anisotropic part. The fast vector is the orthogonal complement of the slow
    /// vector, including at a repeated root.
    ///
    /// At a repeated root the reference is the projected middle-index principal axis,
    /// or another principal axis if it is longitudinal. This choice follows the
    /// physical crystal under axis permutations and preserves distinct absorption axes.
    #[must_use]
    pub fn eigen_polarizations(&self, wave_normal: Vec3) -> (Vec3, Vec3) {
        let normal = wave_normal.normalize_or_zero();
        let shifts = self.coefficient_shifts();
        let (tangent, bitangent, projection) = self.transverse_projection(normal, shifts);
        let diagonal = projection.x - projection.z;
        let off = 2.0 * projection.y;
        // The WGSL twin takes the square root of a fused sum, which `hypot` is not.
        let radius_sq = diagonal.mul_add(diagonal, off * off);
        let radius = radius_sq.sqrt();
        let rounding = 4.0 * f32::EPSILON * shifts.x.abs().max(shifts.y.abs());
        let mix = if radius <= rounding {
            (1.0, 0.0)
        } else {
            // The component involving the root is evaluated as a same-sign sum.
            let (comp_x, comp_y) = if diagonal >= 0.0 {
                (-off, diagonal + radius)
            } else {
                (radius - diagonal, -off)
            };
            // Fused sum under the root, as in the WGSL twin; not `hypot`.
            let length_sq = comp_x.mul_add(comp_x, comp_y * comp_y);
            let length = length_sq.sqrt();
            (comp_x / length, comp_y / length)
        };
        let slow = canonicalize_eigenvector_sign(
            (tangent * mix.0 + bitangent * mix.1).normalize_or_zero(),
        );
        let fast = canonicalize_eigenvector_sign(normal.cross(slow).normalize_or_zero());
        (slow, fast)
    }

    /// The alpha and gamma impermeability coefficients relative to beta.
    fn coefficient_shifts(&self) -> glam::Vec2 {
        let (a, b, g) = (self.n_alpha, self.n_beta, self.n_gamma);
        let b2 = b * b;
        glam::Vec2::new(
            (b - a) * (b + a) / ((a * a) * b2),
            (b - g) * (b + g) / ((g * g) * b2),
        )
    }

    fn transverse_projection(&self, normal: Vec3, shifts: glam::Vec2) -> (Vec3, Vec3, Vec3) {
        let between = |value: f32, first: f32, second: f32| {
            value >= first.min(second) && value <= first.max(second)
        };
        let (alpha, beta, gamma) = (self.n_alpha, self.n_beta, self.n_gamma);
        let axes = self.axes;
        let (middle, alternate) = if between(beta, alpha, gamma) {
            (axes.y_axis, axes.x_axis)
        } else if between(alpha, beta, gamma) {
            (axes.x_axis, axes.y_axis)
        } else {
            (axes.z_axis, axes.x_axis)
        };
        let seed = if dot_fma(normal, middle).abs() < 0.9 {
            middle
        } else {
            alternate
        };
        let bitangent = normal.cross(seed).normalize_or_zero();
        let tangent = bitangent.cross(normal).normalize_or_zero();
        let (ta, tg) = (
            dot_fma(tangent, self.axes.x_axis),
            dot_fma(tangent, self.axes.z_axis),
        );
        let (sa, sg) = (
            dot_fma(bitangent, self.axes.x_axis),
            dot_fma(bitangent, self.axes.z_axis),
        );
        let projection = Vec3::new(
            shifts.x.mul_add(ta * ta, shifts.y * (tg * tg)),
            shifts.x.mul_add(ta * sa, shifts.y * (tg * sg)),
            shifts.x.mul_add(sa * sa, shifts.y * (sg * sg)),
        );
        (tangent, bitangent, projection)
    }

    /// Converts a D-field eigen-direction to the corresponding E-field direction via
    /// `E = eps^-1 . D`, diagonal in the principal frame (`eps_i = n_i^2`). Needed
    /// because the Poynting/walk-off direction depends on E, not D: D is always
    /// exactly perpendicular to the wave normal by construction; E is what tilts away
    /// from that perpendicular by the walk-off angle (see `poynting_direction`).
    #[must_use]
    pub fn d_to_e_direction(&self, d_hat: Vec3) -> Vec3 {
        let d_local = self.axes.transpose() * d_hat;
        let e_local = Vec3::new(
            d_local.x / (self.n_alpha * self.n_alpha),
            d_local.y / (self.n_beta * self.n_beta),
            d_local.z / (self.n_gamma * self.n_gamma),
        );
        (self.axes * e_local).normalize_or_zero()
    }

    /// Fixed-point resolution of the refracted WAVE-NORMAL direction for
    /// one eigenmode (`want_slow`: the `n_slow` root if true, `n_fast` if false) at an
    /// air->crystal entry into a biaxial material.
    ///
    /// Two-iteration fixed point for the refracted wave normal of one mode at an air->crystal
    /// entry: the uniaxial `theta_c` iteration (`theta_c_for_bounce`) generalized to a full
    /// 3D direction. A biaxial index depends on the whole wave-normal direction, and that
    /// direction depends on the index through Snell's law. The iteration is seeded from
    /// `n_seed` (the material's base dispersion value, `n_beta` in practice), which is exact
    /// for neither root but is a reasonable start.
    ///
    /// Neither root has a direction-independent index, so this runs once per mode.
    ///
    /// Returns `(n, wave_normal)`: the converged index for the requested root and the
    /// wave-normal direction it was evaluated at.
    #[must_use]
    pub fn resolve_entry_mode(
        &self,
        incident_dir: Vec3,
        normal: Vec3,
        cos_i: f32,
        n_seed: f32,
        want_slow: bool,
    ) -> (f32, Vec3) {
        let mut n_guess = n_seed;
        let mut wave_dir = incident_dir;
        for _ in 0..2 {
            let eta_guess = 1.0 / n_guess;
            let sin2_t_guess = eta_guess * eta_guess * cos_i.mul_add(-cos_i, 1.0);
            // For n >= 1 (every real index) `sin2_t_guess <= 1`, so this only guards n < 1.
            if sin2_t_guess > 1.0 {
                break;
            }
            let cos_t_guess = (1.0 - sin2_t_guess).max(0.0).sqrt();
            wave_dir = (eta_guess * incident_dir + eta_guess.mul_add(cos_i, -cos_t_guess) * normal)
                .normalize();
            let (n_slow, n_fast) = self.wave_indices(wave_dir);
            n_guess = if want_slow { n_slow } else { n_fast };
        }
        (n_guess, wave_dir)
    }

    /// The Poynting (walk-off) energy-propagation direction for one eigenmode at
    /// `wave_normal`. Both biaxial modes walk off, since neither is exactly perpendicular to
    /// the D-field in general. The uniaxial analogue is
    /// `BirefringenceParams::extraordinary_poynting_dir`.
    ///
    /// Takes the mode's D-field eigenvector, converts it to E via `d_to_e_direction`, and
    /// passes both to [`poynting_direction`].
    #[must_use]
    pub fn mode_poynting_dir(&self, wave_normal: Vec3, want_slow: bool) -> Vec3 {
        self.mode_state(wave_normal, want_slow).poynting
    }

    /// One eigenmode at `wave_normal` in a single solve: its index, D and E directions and
    /// Poynting direction. `want_slow` selects the `n_slow` root, otherwise the `n_fast` one.
    ///
    /// Solves the wave-index quadratic once and builds the complementary D eigenvectors
    /// together. Every value is the one the separate helpers
    /// ([`Self::wave_indices`], [`Self::assigned_mode_e_field`], [`Self::mode_poynting_dir`])
    /// return.
    #[must_use]
    pub fn mode_state(&self, wave_normal: Vec3, want_slow: bool) -> BiaxialModeState {
        let (n_slow, n_fast) = self.wave_indices(wave_normal);
        let (d_slow, d_fast) = self.eigen_polarizations(wave_normal);
        let (index, d_hat) = if want_slow {
            (n_slow, d_slow)
        } else {
            (n_fast, d_fast)
        };
        let e_hat = self.d_to_e_direction(d_hat);
        BiaxialModeState {
            index,
            d_hat,
            e_hat,
            poynting: poynting_direction(wave_normal, e_hat),
        }
    }

    /// The assigned biaxial eigenmode's world-space electric-field direction at
    /// `wave_normal`. `is_extraordinary` selects the SLOW D-eigenvector, otherwise the FAST
    /// one: the same `want_slow` convention as [`Self::mode_poynting_dir`]. The result is
    /// converted D -> E via [`Self::d_to_e_direction`].
    ///
    /// Evaluated from the current wave normal, not from a Stokes vector; see
    /// `assigned_mode_e_field_uniaxial` in `absorption_tensor.rs`.
    #[must_use]
    pub fn assigned_mode_e_field(&self, wave_normal: Vec3, is_extraordinary: bool) -> Vec3 {
        self.mode_state(wave_normal, is_extraordinary).e_hat
    }
}

#[cfg(test)]
thread_local! {
    /// The calls of [`BiaxialIndicatrix::wave_indices`] on this thread: the count the solve-sharing
    /// tests of the ray tracer read.
    static WAVE_INDEX_SOLVES: Cell<u32> = const { Cell::new(0) };
}

#[cfg(test)]
impl BiaxialIndicatrix {
    /// How many times `wave_indices` ran on this thread so far.
    pub(crate) fn wave_index_solves() -> u32 {
        WAVE_INDEX_SOLVES.with(Cell::get)
    }
}

/// One biaxial eigenmode at a wave normal, from [`BiaxialIndicatrix::mode_state`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiaxialModeState {
    /// The mode's refractive index at the wave normal.
    pub index: f32,
    /// The D-field (electric displacement) direction, unit.
    pub d_hat: Vec3,
    /// The E-field direction, unit.
    pub e_hat: Vec3,
    /// The Poynting (energy travel) direction, unit.
    pub poynting: Vec3,
}

/// The Poynting (ray/walk-off) energy-propagation direction for an eigenmode.
///
/// Takes the wave normal `wave_normal` and the world-space electric-FIELD direction
/// `e_field_hat` (see `BiaxialIndicatrix::d_to_e_direction`). This is the general
/// (uniaxial-or-biaxial) form of `BirefringenceParams::extraordinary_poynting_dir`.
/// From `S = E x H` with `H` parallel to `k_hat x E`, `S ~ k_hat - E (E.k_hat)` for unit
/// `E`: the wave normal tilted just enough to be perpendicular to `E`.
/// Falls back to `k_hat` (no walk-off) when `e_field_hat` is parallel to `k_hat`, which
/// should not happen for a genuine eigenmode; the guard avoids a zero-length normalize.
#[must_use]
pub fn poynting_direction(wave_normal: Vec3, e_field_hat: Vec3) -> Vec3 {
    let k_hat = wave_normal.normalize_or_zero();
    let e_hat = e_field_hat.normalize_or_zero();
    let perp = k_hat - e_hat * e_hat.dot(k_hat);
    let len2 = perp.length_squared();
    if len2 > 1e-10 {
        perp / len2.sqrt()
    } else {
        k_hat
    }
}
