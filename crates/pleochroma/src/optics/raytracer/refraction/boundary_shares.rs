//! Energy balance of the solved boundary: nothing is absorbed at it.
//!
//! For each incident polarization the shares of the outgoing waves add up to one. Where the solve
//! is off by more than [`SHARE_TOLERANCE`], the error sits in the crystal wave that runs almost
//! parallel to the facet (its normal flux is a small difference of large numbers), so that wave
//! gets what the others leave over. A solve within the tolerance is not touched.
//! The WGSL twin is `crystal_conserve` in `07e_crystal_boundary.wgsl`.

use std::cmp::Ordering;

use super::{
    boundary::{NormalizedMode, one_wave},
    boundary_math::Complex,
};

/// How far a sum of outgoing shares may be from one before it is corrected.
const SHARE_TOLERANCE: f64 = 1e-3;

/// Which of the four modes (air, air, crystal, crystal) take the difference: the propagating
/// crystal wave with the weakest normal flux, or both modes of one coherent wave. None when no
/// crystal wave propagates.
fn takers(modes: &[NormalizedMode; 4], shares: [f64; 4]) -> [bool; 4] {
    let [_, _, a, b] = *modes;
    let (a_real, b_real) = (a.mode.propagates, b.mode.propagates);
    if a_real && b_real && one_wave(a.mode, b.mode) {
        return [false, false, true, true];
    }
    let weaker = match a.mode.power.abs().total_cmp(&b.mode.power.abs()) {
        Ordering::Less => true,
        Ordering::Greater => false,
        Ordering::Equal => shares[2] >= shares[3],
    };
    let first = a_real && (!b_real || weaker);
    [false, false, first, b_real && !first]
}

/// Sets the shares of each incident polarization to a sum of one. `raw` are the solved field
/// amplitudes, whose phase a wave keeps (a tangent wave has no normalized amplitude of its own).
pub(super) fn conserve(modes: &mut [NormalizedMode; 4], raw: &[[Complex; 2]; 4], single: bool) {
    for input in 0..if single { 1 } else { 2 } {
        let shares = modes.map(|m| m.amplitudes[input].abs_sq());
        let sum: f64 = shares.iter().sum();
        if (sum - 1.0).abs() <= SHARE_TOLERANCE {
            continue;
        }
        let takes = takers(modes, shares);
        if takes == [false; 4] {
            // Only the air carries light.
            if sum > 0.0 {
                for mode in modes.iter_mut() {
                    mode.amplitudes[input] = mode.amplitudes[input] * sum.sqrt().recip();
                }
            }
            continue;
        }
        let part = |wanted: bool| -> f64 {
            (0..4)
                .filter(|&i| takes[i] == wanted)
                .map(|i| shares[i])
                .sum()
        };
        let (held, others) = (part(true), part(false));
        let target = (1.0 - others).max(0.0);
        let rest = if others > 1.0 {
            others.sqrt().recip()
        } else {
            1.0
        };
        let weights: f64 = (0..4)
            .filter(|&i| takes[i])
            .map(|i| raw[i][input].abs_sq())
            .sum();
        let first_taker = takes.iter().position(|&taken| taken);
        for (i, mode) in modes.iter_mut().enumerate() {
            let amplitude = mode.amplitudes[input];
            mode.amplitudes[input] = if !takes[i] {
                amplitude * rest
            } else if held > 0.0 {
                amplitude * held.sqrt().recip() * target.sqrt()
            } else if weights > 0.0 {
                raw[i][input] * weights.sqrt().recip() * target.sqrt()
            } else if first_taker == Some(i) {
                Complex::real(target.sqrt())
            } else {
                Complex::ZERO
            };
            if takes[i] && target > 0.0 {
                mode.open = true;
            }
        }
    }
}
