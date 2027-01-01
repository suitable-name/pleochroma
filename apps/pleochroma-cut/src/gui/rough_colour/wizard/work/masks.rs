//! The masks of a prepared view: the flags of the mesh and of the brush, their sum with the
//! sampling flags, and the share each kind of flag takes. They change only through methods, so
//! the numbers are always those of the mask.

use crate::gui::rough_colour::wizard::brush::{self, BrushMode};
use pleochroma_cut_core::rough_plan::photometry::{PixelMask, flag};

/// The flags of a view from the mesh and from the brush, their sum with the sampling flags, and
/// its numbers.
#[derive(Debug, Clone)]
pub struct ViewMasks {
    auto: PixelMask,
    user: PixelMask,
    combined: PixelMask,
    shares: MaskShares,
}

/// The share of the working pixels each kind of flag takes, 0 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MaskShares {
    /// Pixels without any flag.
    pub usable: f64,
    /// Outside the outline of the stone.
    pub outside: f64,
    /// In the band along the outline.
    pub edge: f64,
    /// Saturated in the photo.
    pub saturated: f64,
    /// Below the noise floor.
    pub noise: f64,
    /// Behind an inclusion or a ghost of one.
    pub inclusion: f64,
    /// Behind the holder.
    pub holder: f64,
    /// Marked with the brush.
    pub user: f64,
}

impl MaskShares {
    fn of(mask: &PixelMask) -> Self {
        let total = (mask.width() * mask.height()).max(1) as f64;
        let share = |count: usize| count as f64 / total;
        Self {
            usable: share(mask.clear_count()),
            outside: share(mask.count(flag::OUTSIDE_OUTLINE)),
            edge: share(mask.count(flag::EDGE_BAND)),
            saturated: share(mask.count(flag::SATURATED)),
            noise: share(mask.count(flag::BELOW_NOISE)),
            inclusion: share(mask.count(flag::INCLUSION | flag::GHOST)),
            holder: share(mask.count(flag::HOLDER)),
            user: share(mask.count(flag::USER)),
        }
    }
}

/// The three masks of one size as one.
fn sum(sampling: &PixelMask, auto: &PixelMask, user: &PixelMask) -> PixelMask {
    let mut mask = sampling.clone();
    let _ = mask.merge(auto);
    let _ = mask.merge(user);
    mask
}

impl ViewMasks {
    /// The masks of a view: `sampling` holds the flags of its photo, `auto` those of the mesh
    /// and `user` those of the brush.
    #[must_use]
    pub fn new(sampling: &PixelMask, auto: PixelMask, user: PixelMask) -> Self {
        let combined = sum(sampling, &auto, &user);
        let shares = MaskShares::of(&combined);
        Self {
            auto,
            user,
            combined,
            shares,
        }
    }

    /// Every flag together: sampling, mesh and brush.
    #[must_use]
    pub const fn combined(&self) -> &PixelMask {
        &self.combined
    }

    /// The share of each kind of flag in [`combined`](Self::combined).
    #[must_use]
    pub const fn shares(&self) -> &MaskShares {
        &self.shares
    }

    /// The flags of the mesh.
    #[must_use]
    pub const fn auto(&self) -> &PixelMask {
        &self.auto
    }

    /// The flags of the brush.
    #[must_use]
    pub const fn user(&self) -> &PixelMask {
        &self.user
    }

    /// Takes the flags of the mesh computed anew.
    pub fn set_auto(&mut self, sampling: &PixelMask, mask: PixelMask) {
        self.auto = mask;
        self.merge(sampling);
    }

    /// One click of the brush. Returns how many pixels changed.
    pub fn paint(
        &mut self,
        sampling: &PixelMask,
        centre: [f64; 2],
        radius_px: f64,
        mode: BrushMode,
    ) -> usize {
        let changed = brush::apply(&mut self.user, centre, radius_px, mode);
        if changed > 0 {
            self.merge(sampling);
        }
        changed
    }

    /// Takes every brush mark off. Returns how many pixels changed.
    pub fn clear_user(&mut self, sampling: &PixelMask) -> usize {
        let changed = brush::clear_user(&mut self.user);
        if changed > 0 {
            self.merge(sampling);
        }
        changed
    }

    /// Takes over the brush marks of `old`, a mask of the same size. Returns how many pixels
    /// were copied; 0 for another size, which changes nothing.
    pub fn carry_user_from(&mut self, sampling: &PixelMask, old: &PixelMask) -> usize {
        let copied = brush::carry_user_marks(old, &mut self.user);
        if copied > 0 {
            self.merge(sampling);
        }
        copied
    }

    fn merge(&mut self, sampling: &PixelMask) {
        self.combined = sum(sampling, &self.auto, &self.user);
        self.shares = MaskShares::of(&self.combined);
    }
}

#[cfg(test)]
mod tests {
    use super::ViewMasks;
    use crate::gui::rough_colour::wizard::brush::BrushMode;
    use pleochroma_cut_core::rough_plan::photometry::{PixelMask, flag};

    fn small(width: usize, height: usize) -> PixelMask {
        PixelMask::new(width, height).expect("a small mask")
    }

    fn check(masks: &ViewMasks, after: &str) {
        let combined = masks.combined();
        let shares = masks.shares();
        let share = |bits: u8| combined.count(bits) as f64 / 12.0;
        assert_eq!(shares.usable, combined.clear_count() as f64 / 12.0, "{after}");
        assert_eq!(shares.outside, share(flag::OUTSIDE_OUTLINE), "{after}");
        assert_eq!(shares.edge, share(flag::EDGE_BAND), "{after}");
        assert_eq!(shares.saturated, share(flag::SATURATED), "{after}");
        assert_eq!(shares.noise, share(flag::BELOW_NOISE), "{after}");
        assert_eq!(
            shares.inclusion,
            share(flag::INCLUSION | flag::GHOST),
            "{after}"
        );
        assert_eq!(shares.holder, share(flag::HOLDER), "{after}");
        assert_eq!(shares.user, share(flag::USER), "{after}");
    }

    #[test]
    fn the_mask_numbers_are_those_of_the_mask_after_every_change() {
        let mut sampling = small(4, 3);
        sampling.set(0, 0, flag::SATURATED);
        let mut masks = ViewMasks::new(&sampling, small(4, 3), small(4, 3));
        check(&masks, "new");

        let click = [1.5, 1.5];
        assert_eq!(
            masks.paint(&sampling, click, 0.75, BrushMode::Exclude),
            1
        );
        check(&masks, "paint");
        assert_eq!(
            masks.paint(&sampling, click, 0.75, BrushMode::Exclude),
            0
        );
        check(&masks, "paint again");
        assert_eq!(
            masks.paint(&sampling, click, 0.75, BrushMode::Restore),
            1
        );
        check(&masks, "restore");

        let mut auto = small(4, 3);
        auto.set(3, 2, flag::EDGE_BAND);
        masks.set_auto(&sampling, auto);
        check(&masks, "set_auto");

        let mut old = small(4, 3);
        old.set_user(2, 0, true);
        assert_eq!(masks.carry_user_from(&sampling, &old), 1);
        check(&masks, "carry");

        let before = masks.combined().clone();
        let mut other = small(5, 5);
        other.set_user(0, 0, true);
        assert_eq!(masks.carry_user_from(&sampling, &other), 0);
        assert_eq!(*masks.combined(), before);
        check(&masks, "carry of another size");

        assert_eq!(masks.clear_user(&sampling), 1);
        check(&masks, "clear");
        assert_eq!(masks.clear_user(&sampling), 0);
        check(&masks, "clear again");
    }
}
