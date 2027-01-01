//! The typed codes of the frame pipeline: [`ViewMode`] (what the picture shows) and
//! [`ViewSerial`] (which view request is newer).
//!
//! The UI layers hold these as plain integers. Each type has one conversion from that
//! integer which says `None` for a value it does not know, so an unknown code is the
//! caller's decision and never silently another view.

use std::sync::atomic::{AtomicU64, Ordering};

/// What the viewport shows, the codes of the UI's view tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// `0`: the rasterized solid.
    #[default]
    Solid,
    /// `1`: the path-traced image; the solid raster only serves picking.
    PathTraced,
    /// `2`: the solid's transparent fill and edges over the path-traced image.
    Both,
    /// `3`: the 2D diagram (three panels, or one enlarged panel).
    Diagram,
    /// `4`: the ray-traced image; the solid raster only serves picking.
    RayTraced,
    /// `5`: the solid's transparent fill and edges over the ray-traced image.
    SolidRayTraced,
}

impl ViewMode {
    /// The view of the UI code `index` (`0` to `5`); `None` for any other value.
    #[must_use]
    pub const fn from_index(index: u8) -> Option<Self> {
        match index {
            0 => Some(Self::Solid),
            1 => Some(Self::PathTraced),
            2 => Some(Self::Both),
            3 => Some(Self::Diagram),
            4 => Some(Self::RayTraced),
            5 => Some(Self::SolidRayTraced),
            _ => None,
        }
    }

    /// The UI code of this view: the inverse of [`Self::from_index`].
    #[must_use]
    pub const fn index(self) -> u8 {
        match self {
            Self::Solid => 0,
            Self::PathTraced => 1,
            Self::Both => 2,
            Self::Diagram => 3,
            Self::RayTraced => 4,
            Self::SolidRayTraced => 5,
        }
    }

    /// Whether the frame carries the combined edges layer the caller composes over its
    /// traced image (the solid combined with either tracer).
    #[must_use]
    pub const fn draws_edges(self) -> bool {
        matches!(self, Self::Both | Self::SolidRayTraced)
    }

    /// Whether the frame is the 2D diagram.
    #[must_use]
    pub const fn is_diagram(self) -> bool {
        matches!(self, Self::Diagram)
    }
}

/// The next number [`ViewSerial::next`] hands out. `0` is [`ViewSerial::NONE`].
static NEXT_VIEW_SERIAL: AtomicU64 = AtomicU64::new(1);

/// The order in which view requests (camera, size, view mode) were made.
///
/// A plan can take seconds, so its frame may arrive after a camera move that was made
/// while it ran. Every [`super::PlanJob`] and every camera or size
/// [`super::RedrawRequest::Reproject`] is stamped when it is made, and the pipeline keeps
/// the view of the highest serial, whichever request reaches it last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct ViewSerial(u64);

impl ViewSerial {
    /// No view request seen yet: older than every serial from [`Self::next`].
    pub const NONE: Self = Self(0);

    /// A serial newer than every one handed out before, in this process.
    #[must_use]
    pub fn next() -> Self {
        Self(NEXT_VIEW_SERIAL.fetch_add(1, Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every code converts, the round trip holds and an unknown value is `None`, never
    /// the Solid view.
    #[test]
    fn view_mode_converts_every_code_and_refuses_an_unknown_one() {
        for index in 0..=5 {
            let mode = ViewMode::from_index(index).expect("a known code");
            assert_eq!(mode.index(), index, "round trip of code {index}");
        }
        assert_eq!(ViewMode::from_index(3), Some(ViewMode::Diagram));
        assert_eq!(ViewMode::from_index(4), Some(ViewMode::RayTraced));
        assert_eq!(ViewMode::from_index(5), Some(ViewMode::SolidRayTraced));
        assert_eq!(ViewMode::from_index(6), None);
        assert_eq!(ViewMode::from_index(u8::MAX), None);
        let edges: Vec<u8> = (0..=5)
            .filter(|&i| ViewMode::from_index(i).is_some_and(ViewMode::draws_edges))
            .collect();
        assert_eq!(
            edges,
            [2, 5],
            "the two combined views carry the edges layer"
        );
    }

    #[test]
    fn view_serials_are_strictly_increasing() {
        let first = ViewSerial::next();
        let second = ViewSerial::next();
        assert!(first < second);
        assert!(ViewSerial::NONE < first);
    }
}
