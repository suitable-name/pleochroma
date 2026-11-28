//! Typed desktop view modes at the boundary with Slint's integer properties.

use pleochroma::renderer::engine::RenderEngine;

/// Design viewport choices. Existing discriminants are durable UI settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum EditViewMode {
    #[default]
    Solid = 0,
    PathTraced = 1,
    Both = 2,
    Diagram = 3,
    RayTraced = 4,
    SolidRayTraced = 5,
}

impl EditViewMode {
    /// Unknown persisted or toolkit values explicitly fall back to Solid.
    pub(crate) const fn from_raw(raw: i32) -> Self {
        match raw {
            1 => Self::PathTraced,
            2 => Self::Both,
            3 => Self::Diagram,
            4 => Self::RayTraced,
            5 => Self::SolidRayTraced,
            _ => Self::Solid,
        }
    }

    pub(crate) const fn raw(self) -> i32 {
        self as i32
    }

    pub(crate) const fn is_traced(self) -> bool {
        matches!(
            self,
            Self::PathTraced | Self::Both | Self::RayTraced | Self::SolidRayTraced
        )
    }

    pub(crate) const fn engine(self) -> RenderEngine {
        match self {
            Self::RayTraced | Self::SolidRayTraced => RenderEngine::RayTraced,
            _ => RenderEngine::PathTraced,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_mode_roundtrips_and_selects_its_engine() {
        for raw in 0..=5 {
            let mode = EditViewMode::from_raw(raw);
            assert_eq!(mode.raw(), raw);
            assert_eq!(mode.is_traced(), matches!(raw, 1 | 2 | 4 | 5));
            assert_eq!(
                mode.engine() == RenderEngine::RayTraced,
                matches!(raw, 4 | 5)
            );
        }
        for raw in [-1, 6, i32::MAX] {
            assert_eq!(EditViewMode::from_raw(raw), EditViewMode::Solid);
        }
    }
}
