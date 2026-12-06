//! The biaxial optical indicatrix [`BiaxialIndicatrix`] (Fresnel's equation of the wave
//! normals, eigenvector extraction, walk-off) and the general Poynting-direction formula.

use super::{
    helpers::{canonicalize_eigenvector_sign, cross_fma, dot_fma, stable_orthonormal_basis},
    uniaxial::BirefringenceParams,
};
use glam::{Mat3, Vec3};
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
    /// Near/exact degeneracy between two (or three) principal indices is detected up
    /// front via `indices_are_degenerate` and short-circuited to the closed forms below.
    /// They are exact and cheaper than the general solve; the threshold is the one that
    /// keeps every uniaxial and isotropic result unchanged. Isotropic materials skip the
    /// solve entirely; uniaxial ones (most gems in this crate's catalogue) reuse
    /// `BirefringenceParams::effective_extraordinary_index` rather than duplicating its
    /// algebra.
    #[must_use]
    pub fn wave_indices(&self, wave_normal: Vec3) -> (f32, f32) {
        let k = wave_normal.normalize_or_zero();

        let alpha_beta_degenerate = Self::indices_are_degenerate(self.n_alpha, self.n_beta);
        let beta_gamma_degenerate = Self::indices_are_degenerate(self.n_beta, self.n_gamma);

        if alpha_beta_degenerate && beta_gamma_degenerate {
            // Isotropic: all three principal indices agree, so every direction gives
            // exactly that index for both roots -- no quadratic (and no sqrt) needed.
            let n = (self.n_alpha + self.n_beta + self.n_gamma) / 3.0;
            return (n, n);
        }
        if alpha_beta_degenerate {
            // Positive-uniaxial degeneracy: n_alpha == n_beta == n_o, n_gamma == n_e,
            // optic axis along principal axis 2 (gamma).
            return Self::uniaxial_wave_indices(
                k,
                self.axes.z_axis,
                f32::midpoint(self.n_alpha, self.n_beta),
                self.n_gamma,
            );
        }
        if beta_gamma_degenerate {
            // Negative-uniaxial degeneracy: n_beta == n_gamma == n_o, n_alpha == n_e,
            // optic axis along principal axis 0 (alpha).
            return Self::uniaxial_wave_indices(
                k,
                self.axes.x_axis,
                f32::midpoint(self.n_beta, self.n_gamma),
                self.n_alpha,
            );
        }

        // Genuinely biaxial (no two principal indices numerically degenerate): the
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

    /// True when two principal refractive indices are closer than `sqrt(f32::EPSILON)` ~=
    /// 3.45e-4 (scaled by their own magnitude), so `wave_indices` uses its exact closed
    /// forms instead of the general solve.
    ///
    /// The general solve does not cancel near a degeneracy; the closed forms are exact and
    /// cheaper, and the threshold stays where it is so that no uniaxial or isotropic
    /// result moves.
    fn indices_are_degenerate(a: f32, b: f32) -> bool {
        let scale = a.abs().max(b.abs()).max(1.0);
        (a - b).abs() <= f32::EPSILON.sqrt() * scale
    }

    /// The two eigenmodes' electric-DISPLACEMENT (D) direction at `wave_normal`, in
    /// the same (slow, fast) order as `wave_indices`.
    ///
    /// For a root `x` of the Fresnel equation above, the D-eigenvector in the
    /// principal frame is proportional to `(a/(x-b_alpha), b/(x-b_beta),
    /// g/(x-b_gamma))` (Born & Wolf, same section); built via `eigenvector_world`'s
    /// numerically-conditioned construction (see that method's doc comment).
    ///
    /// Uses D (not E) as the pleochroism axis fed to `AbsorptionTensor3::quadratic_form`
    /// -- the two coincide along a principal axis and are close elsewhere, the same
    /// approximation this renderer makes treating gem dichroism as diagonal in a fixed
    /// crystal frame. `d_to_e_direction` below recovers E for the walk-off calculation.
    #[must_use]
    pub fn eigen_polarizations(&self, wave_normal: Vec3) -> (Vec3, Vec3) {
        let k = wave_normal.normalize_or_zero();
        let local = self.axes.transpose() * k;
        let [b1, b2, b3] = self.b_coeffs();
        let (n_slow, n_fast) = self.wave_indices(wave_normal);
        let x_slow = 1.0 / (n_slow * n_slow);
        let x_fast = 1.0 / (n_fast * n_fast);

        let d_slow = self.eigenvector_world(local, [b1, b2, b3], x_slow, k);
        let d_fast = self.eigenvector_world(local, [b1, b2, b3], x_fast, k);
        (d_slow, d_fast)
    }

    /// Shared body of `eigen_polarizations` for a single root `x`.
    ///
    /// Builds the eigenvector from the symmetric transverse impermeability matrix
    /// `Gamma = P . B . P` (`P = I - k k^T`, `B = diag(b_alpha, b_beta, b_gamma)`) in the
    /// principal-axis frame (`local` is `k_hat`'s direction cosines there). `k` is
    /// `Gamma`'s zero-eigenvalue eigenvector and the other two eigenvalues are `x_slow` and
    /// `x_fast` (Yariv & Yeh, *Optical Waves in Crystals*).
    ///
    /// The "cleared-denominator" form `v_i = local_i * prod_{j!=i}(x-b_j)` is avoided: its
    /// magnitude collapses near a principal `b_i`, which is common for weakly birefringent
    /// gems. There a 1-ULP difference in `x` between CPU and GPU is amplified by `normalize`
    /// into a different unit vector.
    ///
    /// Given `M = Gamma - x*I` (singular by construction), its null direction is the cross
    /// product of any pair of rows. For a rank-2 `M` all three row-pair cross products are
    /// (anti)parallel, so `c02`/`c12` are sign-aligned to `c01` and all three are summed.
    /// The sum is a positive multiple of the null direction and, unlike a hard
    /// largest-pair selection, varies continuously under a few-ULP change in `x`.
    /// Falls back to `stable_orthonormal_basis` on the wave normal only when `M` has rank
    /// <= 1 (the uniaxial ordinary ray), where any perpendicular direction is valid.
    ///
    /// Sign convention (an eigenvector is only defined up to an overall sign): the
    /// returned vector's largest-magnitude component is made positive, deterministically
    /// -- see `canonicalize_eigenvector_sign`. The WGSL port (`biaxial_eigenvector_world`
    /// in `transport_physics/02_biaxial_eigenmodes.wgsl`) mirrors every operation, including
    /// this sign policy, so CPU and GPU agree on which of the two valid signs to return.
    ///
    /// Near-degenerate directions amplify error in `x` by roughly `1/gap`, so
    /// `precise_root_near` re-derives the root without the `B^2-4C` cancellation.
    fn eigenvector_world(&self, local: Vec3, b: [f32; 3], x: f32, k_hat: Vec3) -> Vec3 {
        let x = Self::precise_root_near(local, b, x);

        let s = b[0].mul_add(
            local.x * local.x,
            b[1].mul_add(local.y * local.y, b[2] * local.z * local.z),
        );

        let m00 = (local.x * local.x).mul_add(2.0f32.mul_add(-b[0], s), b[0] - x);
        let m11 = (local.y * local.y).mul_add(2.0f32.mul_add(-b[1], s), b[1] - x);
        let m22 = (local.z * local.z).mul_add(2.0f32.mul_add(-b[2], s), b[2] - x);
        let m01 = local.x * local.y * (s - b[0] - b[1]);
        let m02 = local.x * local.z * (s - b[0] - b[2]);
        let m12 = local.y * local.z * (s - b[1] - b[2]);

        let row0 = Vec3::new(m00, m01, m02);
        let row1 = Vec3::new(m01, m11, m12);
        let row2 = Vec3::new(m02, m12, m22);

        // Explicit `mul_add` cross products (rather than `Vec3::cross`) for the same
        // reason `wave_indices`' own discriminant uses `mul_add` rather than plain
        // `*`/`-`: a plain multiply-then-subtract chain is free to be auto-contracted
        // into a fused multiply-add by one compiler (CPU LLVM or the GPU shader
        // compiler) and not the other, which would round differently and silently
        // break CPU/GPU bit-parity.
        let c01 = cross_fma(row0, row1);
        let c02 = cross_fma(row0, row2);
        let c12 = cross_fma(row1, row2);

        // Sign-align c02/c12 to c01 and sum (see this method's doc comment).
        let sign02 = if dot_fma(c01, c02) < 0.0 { -1.0 } else { 1.0 };
        let sign12 = if dot_fma(c01, c12) < 0.0 { -1.0 } else { 1.0 };
        let v_local = c01 + c02 * sign02 + c12 * sign12;

        let v_world = self.axes * v_local;
        if v_world.length_squared() > 1e-12 {
            canonicalize_eigenvector_sign(v_world).normalize()
        } else {
            stable_orthonormal_basis(k_hat).0
        }
    }

    /// Recomputes the biaxial Fresnel discriminant without the `B^2-4C` cancellation and
    /// returns the root (`x_lo` or `x_hi`) nearest the input `x`.
    ///
    /// The input `x` is `1 / n^2` of an index from `wave_indices`. That round trip costs a few
    /// `f32` steps of `x`: nothing for telling the two roots apart, but next to an optic axis,
    /// where the roots are close, enough to turn the eigenvector.
    ///
    /// With `a = local.x^2`, `bb = local.y^2`, `cc = local.z^2` (`a+bb+cc = 1`) and
    /// `p, q, r = b`, the discriminant satisfies, after eliminating `cc = 1-a-bb`:
    ///   `disc^2 = (a+cc)^2 * X^2  +  2*(a - bb*cc) * X*Y  +  (a+bb)^2 * Y^2`
    /// with `X = p-q` and `Y = r-p`. These are direct differences of the `1/n^2` values, each
    /// exact by Sterbenz's lemma for realistic indices, so no precision is lost to
    /// cancellation. Pinned against the expanded form `B^2 - 4C` by
    /// `discriminant_reformulation_matches_naive_b2_minus_4c`.
    fn precise_root_near(local: Vec3, b: [f32; 3], x: f32) -> f32 {
        let a = local.x * local.x;
        let bb = local.y * local.y;
        let cc = local.z * local.z;
        let big_b = a.mul_add(b[1] + b[2], bb.mul_add(b[0] + b[2], cc * (b[0] + b[1])));

        let xdiff = b[0] - b[1]; // p - q, Sterbenz-exact
        let ydiff = b[2] - b[0]; // r - p, Sterbenz-exact

        let a_plus_c = a + cc;
        let a_plus_bb = a + bb;
        let two_a_minus_bc = 2.0 * bb.mul_add(-cc, a);

        let disc_sq = (a_plus_c * a_plus_c).mul_add(
            xdiff * xdiff,
            (a_plus_bb * a_plus_bb).mul_add(ydiff * ydiff, two_a_minus_bc * xdiff * ydiff),
        );
        let disc = disc_sq.max(0.0).sqrt();

        let x_lo = 0.5 * (big_b - disc);
        let x_hi = f32::midpoint(big_b, disc);

        if (x - x_lo).abs() <= (x - x_hi).abs() {
            x_lo
        } else {
            x_hi
        }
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
    /// Solves the wave-index quadratic once and builds the one D eigenvector the mode needs;
    /// [`Self::eigen_polarizations`] builds both. Every value is the one the separate helpers
    /// ([`Self::wave_indices`], [`Self::assigned_mode_e_field`], [`Self::mode_poynting_dir`])
    /// return.
    #[must_use]
    pub fn mode_state(&self, wave_normal: Vec3, want_slow: bool) -> BiaxialModeState {
        let k = wave_normal.normalize_or_zero();
        let local = self.axes.transpose() * k;
        let [b1, b2, b3] = self.b_coeffs();
        let (n_slow, n_fast) = self.wave_indices(wave_normal);
        let index = if want_slow { n_slow } else { n_fast };
        let x = 1.0 / (index * index);
        let d_hat = self.eigenvector_world(local, [b1, b2, b3], x, k);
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

    /// [`Self::mode_state`], remembered per thread for the last input. For the two callers that
    /// ask for the hero channel's mode at the same wave normal one after the other (the energy
    /// direction after a bounce, the field direction of the next segment); a caller that walks
    /// several indicatrices or directions gains nothing and should call `mode_state`.
    #[must_use]
    pub fn mode_state_memo(&self, wave_normal: Vec3, want_slow: bool) -> BiaxialModeState {
        let key = ModeKey {
            indices: [self.n_alpha, self.n_beta, self.n_gamma].map(f32::to_bits),
            axes: self.axes.to_cols_array().map(f32::to_bits),
            wave_normal: wave_normal.to_array().map(f32::to_bits),
            want_slow,
        };
        if let Some((_, stored_state)) = LAST_MODE
            .with(Cell::get)
            .filter(|(stored_key, _)| *stored_key == key)
        {
            return stored_state;
        }
        let state = self.mode_state(wave_normal, want_slow);
        LAST_MODE.with(|last| last.set(Some((key, state))));
        state
    }
}

/// The input of one mode solve, as bit patterns: the three indices, the nine axis components,
/// the wave normal and the mode.
#[derive(Clone, Copy, PartialEq, Eq)]
struct ModeKey {
    /// The principal indices `n_alpha`, `n_beta`, `n_gamma`.
    indices: [u32; 3],
    /// The nine components of the axis frame, column by column.
    axes: [u32; 9],
    /// The wave normal as passed in.
    wave_normal: [u32; 3],
    /// Whether the slow mode was asked for.
    want_slow: bool,
}

thread_local! {
    /// The last mode this thread solved through [`BiaxialIndicatrix::mode_state_memo`].
    static LAST_MODE: Cell<Option<(ModeKey, BiaxialModeState)>> = const { Cell::new(None) };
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
