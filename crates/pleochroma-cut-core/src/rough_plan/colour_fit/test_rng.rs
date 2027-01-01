//! The deterministic random numbers of the tests of the forward model, the photometry, the camera
//! calibration, the solver and the zone code: one definition of each generator (the zone code
//! reaches [`Noise`] through its own `test_support` alias).
//!
//! The two generators are different on purpose: a test's data (and with it the bound its
//! statistics were tuned to) depends on the sequence its generator gives.

use glam::DVec3;

/// A linear congruential generator (high bits), with normal numbers from Box-Muller.
pub struct Lcg(pub u64);

impl Lcg {
    /// The next uniform number in `0..1`.
    pub fn unit(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }

    /// The next standard normal number (Box-Muller).
    pub fn gauss(&mut self) -> f64 {
        let first = self.unit().max(1e-12);
        let second = self.unit();
        (-2.0 * first.ln()).sqrt() * (std::f64::consts::TAU * second).cos()
    }
}

/// Gaussian noise from splitmix64 and Box-Muller: the seeded noise of the synthetic points and
/// photos.
pub struct Noise(pub u64);

impl Noise {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The next uniform number in `0..1`, never 0.
    pub fn uniform(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
    }

    /// The next uniform number in `lo..hi`.
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        (hi - lo).mul_add(self.uniform(), lo)
    }

    /// The next standard normal number (Box-Muller).
    pub fn gauss(&mut self) -> f64 {
        let u1 = self.uniform();
        let u2 = self.uniform();
        (-2.0 * u1.ln()).sqrt() * (std::f64::consts::TAU * u2).cos()
    }

    /// A point of three independent normal numbers of standard deviation `sigma`.
    pub fn noise(&mut self, sigma: f64) -> DVec3 {
        DVec3::new(self.gauss(), self.gauss(), self.gauss()) * sigma
    }
}
