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

    /// Whether the picture shows the solid raster of the stone, alone or beside a traced
    /// picture.
    pub(crate) const fn draws_solid_layer(self) -> bool {
        matches!(self, Self::Solid | Self::Both | Self::SolidRayTraced)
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
    fn the_stored_view_numbers_are_the_views_of_the_picture() {
        let views = [
            (0, EditViewMode::Solid, "Solid"),
            (1, EditViewMode::PathTraced, "Path-Traced"),
            (2, EditViewMode::Both, "Solid + Path-Traced"),
            (3, EditViewMode::Diagram, "Diagram"),
            (4, EditViewMode::RayTraced, "Ray-Traced"),
            (5, EditViewMode::SolidRayTraced, "Solid + Ray-Traced"),
        ];
        let list = pleochroma_rules::doc_block(
            include_str!("../settings/model/view_settings.rs"),
            "pub const DEFAULT_SOLID_VIEW_MODE",
        )
        .expect("the list of the view numbers");
        for (number, view, name) in views {
            assert_eq!(EditViewMode::from_raw(number), view);
            assert_eq!(view.raw(), number);
            assert!(list.contains(&format!("`{number}` {name}")), "{list}");
        }
    }

    #[test]
    fn every_known_mode_roundtrips_and_selects_its_engine() {
        for raw in 0..=5 {
            let mode = EditViewMode::from_raw(raw);
            assert_eq!(mode.raw(), raw);
            assert_eq!(mode.is_traced(), matches!(raw, 1 | 2 | 4 | 5));
            assert_eq!(mode.draws_solid_layer(), matches!(raw, 0 | 2 | 5));
            assert_eq!(
                mode.engine() == RenderEngine::RayTraced,
                matches!(raw, 4 | 5)
            );
        }
        for raw in [-1, 6, i32::MAX] {
            assert_eq!(EditViewMode::from_raw(raw), EditViewMode::Solid);
            assert!(EditViewMode::from_raw(raw).draws_solid_layer());
        }
    }
}
