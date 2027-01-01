//! The four check boxes of the Optimize tab as one value: a set over [`Toggle`].

/// One of the check boxes of the Optimize tab that shape a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toggle {
    /// "Vary anchored tiers": move tiers that are pinned to a scale value too.
    VaryAnchored,
    /// "Keep the girdle": reject a candidate that thins the girdle below half.
    KeepGirdle,
    /// "Keep the Design's Look": fine-tune angles only (keep-look mode).
    KeepLook,
    /// "Polish": run the polish stage after the coordinate search.
    Polish,
}

impl Toggle {
    /// The bit of this toggle inside [`Toggles`].
    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// The set of [`Toggle`]s that are ticked. The empty set is the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Toggles(u8);

impl Toggles {
    /// No box ticked.
    pub const NONE: Self = Self(0);

    /// Whether `toggle` is ticked.
    #[must_use]
    pub const fn is_on(self, toggle: Toggle) -> bool {
        self.0 & toggle.bit() != 0
    }

    /// These toggles with `toggle` ticked or cleared.
    #[must_use]
    pub const fn with(mut self, toggle: Toggle, on: bool) -> Self {
        if on {
            self.0 |= toggle.bit();
        } else {
            self.0 &= !toggle.bit();
        }
        self
    }
}
