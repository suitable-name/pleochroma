//! The solid-renderer catalogue preview: a flat-shaded, edge-outlined picture of a
//! design drawn by the software rasterizer in a few milliseconds, as a stand-in until
//! the traced preview is rendered.

use super::{PREVIEW_DISTANCE, PREVIEW_YAW, PreviewView};
use pleochroma::{
    color::ColorSpace,
    geometry::{plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::raytracer::{Camera, CameraError, DEFAULT_FOV_DEG},
    render_setup::encode_png_with_icc,
};
use pleochroma_solid::{
    mesh_cache::MeshCache,
    preview::{
        StoneGeometryBuf,
        camera::{
            fit_distance_for_view, orbit_distance_bounds, planar_bounding_radius,
            planar_bounding_radius_cached,
        },
        size_refused_sentence,
    },
    raster::{FrameSizeError, SolidRasterizer, SolidStyle},
};

/// Why a solid preview picture was not made. No picture stands in for one of these.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SolidPreviewError {
    /// The picture size is one the rasterizer refuses (over its frame limit).
    Size(FrameSizeError),
    /// The picture size is zero.
    Empty,
    /// The stone does not close into a solid, so there is no mesh to draw.
    NoSolid,
    /// The preview pose does not make a camera.
    Camera(CameraError),
    /// The drawn picture could not be encoded as PNG.
    Encode,
}

impl std::fmt::Display for SolidPreviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Size(error) => f.write_str(&size_refused_sentence(*error)),
            Self::Empty => f.write_str("The preview cannot be drawn: the picture size is zero."),
            Self::NoSolid => f.write_str("the stone does not close into a solid"),
            Self::Camera(error) => write!(f, "the preview pose makes no camera: {error}"),
            Self::Encode => f.write_str("the picture could not be encoded as PNG"),
        }
    }
}

impl std::error::Error for SolidPreviewError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Size(error) => Some(error),
            Self::Camera(error) => Some(error),
            Self::Empty | Self::NoSolid | Self::Encode => None,
        }
    }
}

/// The camera distance that fits the stone `planes` into the square catalogue preview.
///
/// Matches the viewport's Fit: the bounding sphere at the vertical field of view, with Fit's
/// margin. One distance per design, so its front and top views share a scale. Planes that do
/// not close a solid fall back to the fixed default pose distance. Concave tools only remove
/// material, so the planes alone bound the stone.
#[must_use]
pub fn preview_distance(planes: &[GpuFacetPlane]) -> f32 {
    fitted_distance(planar_bounding_radius(&StoneGeometryBuf {
        planes: planes.to_vec(),
        ..StoneGeometryBuf::default()
    }))
}

/// The distance that fits a bounding sphere of `radius`; the default pose distance for a stone
/// that does not close.
fn fitted_distance(radius: Option<f64>) -> f32 {
    radius.map_or(PREVIEW_DISTANCE, |radius| {
        let (min, _) = orbit_distance_bounds(radius);
        fit_distance_for_view(radius, 1.0).max(min)
    })
}

/// The solid stand-in of one design: its mesh is built once and drawn from each view.
///
/// Uses the same camera as [`super::render_view`], so a solid picture and the traced one
/// that replaces it frame the stone identically. CPU only; it never touches the GPU.
pub struct StandIn {
    geometry: StoneGeometryBuf,
    cache: MeshCache,
    raster: SolidRasterizer,
    size: u32,
    distance: f32,
}

impl StandIn {
    /// The stone `planes` minus the concave `tools` (the grooves and dimples the traced preview
    /// that replaces this picture shows), drawn into pictures of `size` x `size` pixels.
    ///
    /// # Errors
    ///
    /// [`SolidPreviewError::Empty`] for size 0, [`SolidPreviewError::Size`] for a size the
    /// rasterizer refuses. The size is checked first, whatever the stone.
    pub fn new(
        planes: &[GpuFacetPlane],
        tools: &[ToolPrimitive],
        size: u32,
    ) -> Result<Self, SolidPreviewError> {
        if size == 0 {
            return Err(SolidPreviewError::Empty);
        }
        let raster = SolidRasterizer::try_new(size, size).map_err(SolidPreviewError::Size)?;
        let geometry = StoneGeometryBuf {
            planes: planes.to_vec(),
            tools: tools.to_vec(),
            // Bookkeeping for the facet map and the hover text; the picture needs neither.
            placements: Vec::new(),
            // The solid picture is flat shaded: no finish shows.
            frosted: Vec::new(),
            // The plain ownership rule on purpose: the picture is flat shaded with the default
            // style (no preform tint, no hover, no pick), so which plane owns a face in a
            // preform wall is not visible; the polygon is the same either way.
            preform_plane_count: 0,
        };
        let mut cache = MeshCache::default();
        let distance = fitted_distance(planar_bounding_radius_cached(&geometry, &mut cache));
        Ok(Self {
            geometry,
            cache,
            raster,
            size,
            distance,
        })
    }

    /// The picture of `view` as `size * size * 4` RGBA bytes.
    ///
    /// On opaque black, not on the tray of the traced previews: a black tile is a design whose
    /// preview is not traced yet.
    ///
    /// # Errors
    ///
    /// [`SolidPreviewError::NoSolid`] for planes that do not close,
    /// [`SolidPreviewError::Camera`] for a pose that makes no camera.
    pub fn rgba(&mut self, view: PreviewView) -> Result<Vec<u8>, SolidPreviewError> {
        let mesh = self
            .cache
            .get_or_build_geometry(&self.geometry)
            .ok_or(SolidPreviewError::NoSolid)?;
        let camera = Camera::new(PREVIEW_YAW, view.pitch(), self.distance, DEFAULT_FOV_DEG)
            .map_err(SolidPreviewError::Camera)?;
        // Deliberately the default style, whatever the theme: the catalogue stand-in is content
        // shown small (like the thumbnails, variants, history, rough plan and pose preview); only
        // the live viewports and Compare follow high contrast.
        let style = SolidStyle {
            background: [0, 0, 0, 255],
            // A catalogue stand-in is shown small and replaced by the traced picture: no caption.
            show_orientation_marker: false,
            ..SolidStyle::default()
        };
        self.raster.render_prepared(mesh, &camera, &style);
        Ok(self.raster.color().to_vec())
    }

    /// The picture of `view` as a PNG.
    ///
    /// # Errors
    ///
    /// As [`Self::rgba`], and [`SolidPreviewError::Encode`] for a failed PNG encode.
    pub fn png(&mut self, view: PreviewView) -> Result<Vec<u8>, SolidPreviewError> {
        let rgba = self.rgba(view)?;
        encode_png_with_icc(&rgba, self.size, self.size, ColorSpace::Srgb)
            .map_err(|_| SolidPreviewError::Encode)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use pleochroma::geometry::cuts::StandardGemCuts;

    /// A groove across the top face of the cube.
    const TOOL: ToolPrimitive =
        ToolPrimitive::cylinder(Vec3::new(0.0, 0.5, 0.0), Vec3::Z, 0.2, 2.0);

    /// A unit cube's six faces.
    fn cube() -> Vec<GpuFacetPlane> {
        [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .into_iter()
        .map(|n| GpuFacetPlane::try_new(n, -0.5).expect("a valid cube face"))
        .collect()
    }

    #[test]
    fn a_closed_stone_draws_a_png_of_the_requested_size_with_painted_pixels() {
        let png = StandIn::new(&cube(), &[], 48)
            .and_then(|mut stand_in| stand_in.png(PreviewView::Top))
            .expect("a cube closes");
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (48, 48));
        assert!(
            decoded.pixels().any(|p| p.0[..3] != [0, 0, 0]),
            "something other than the background was painted"
        );
    }

    #[test]
    fn both_views_of_a_stand_in_come_from_one_mesh() {
        let mut tops = Vec::new();
        for tools in [&[][..], &[TOOL][..]] {
            let mut stand_in = StandIn::new(&cube(), tools, 32).expect("the size is fine");
            let front = stand_in.rgba(PreviewView::Front).expect("drawn");
            let top = stand_in.rgba(PreviewView::Top).expect("drawn");
            let again = stand_in.rgba(PreviewView::Front).expect("drawn");
            assert_eq!(stand_in.cache.build_count(), 1, "{} tools", tools.len());
            assert!(front == again, "the first and the third picture");
            assert!(front != top, "the two views");
            tops.push(top);
        }
        assert!(tops[0] != tops[1], "the groove shows from above");
    }

    #[test]
    fn a_stand_in_frames_the_stone_like_its_traced_preview() {
        let distance = |planes: &[GpuFacetPlane], tools: &[ToolPrimitive]| {
            StandIn::new(planes, tools, 32)
                .expect("the size is fine")
                .distance
        };
        let brilliant = StandardGemCuts::standard_round_brilliant();
        for planes in [&cube()[..], &brilliant[..]] {
            let traced = preview_distance(planes);
            for tools in [&[][..], &[TOOL][..]] {
                let drawn = distance(planes, tools);
                assert!(
                    (drawn - traced).abs() <= 1e-5 * traced,
                    "{drawn} against {traced}"
                );
            }
        }
        let cube_distance = distance(&cube(), &[]);
        assert!((cube_distance - 2.735).abs() < 0.001, "{cube_distance}");
        assert_eq!(
            distance(&cube()[..3], &[]).to_bits(),
            PREVIEW_DISTANCE.to_bits()
        );
    }

    #[test]
    fn a_stand_in_is_on_opaque_black() {
        let mut stand_in = StandIn::new(&cube(), &[], 32).expect("the size is fine");
        for view in [PreviewView::Front, PreviewView::Top] {
            let rgba = stand_in.rgba(view).expect("drawn");
            for pixel in [0, 31, 31 * 32, 32 * 32 - 1] {
                assert_eq!(
                    rgba[pixel * 4..pixel * 4 + 4],
                    [0, 0, 0, 255],
                    "{view:?} {pixel}"
                );
            }
        }
    }

    /// Without tools the picture is the one of the plain half-spaces, byte for byte.
    #[test]
    fn one_entry_draws_the_planar_and_the_carved_stone() {
        let planes = cube();
        let half_spaces: Vec<(Vec3, f32)> = planes
            .iter()
            .map(|plane| (Vec3::from(plane.normal), -plane.d))
            .collect();
        for view in [PreviewView::Front, PreviewView::Top] {
            let mut cache = MeshCache::default();
            let mesh = cache.get_or_build(&half_spaces).expect("a cube closes");
            let camera = Camera::new(
                PREVIEW_YAW,
                view.pitch(),
                preview_distance(&planes),
                DEFAULT_FOV_DEG,
            )
            .expect("a valid pose");
            let style = SolidStyle {
                background: [0, 0, 0, 255],
                show_orientation_marker: false,
                ..SolidStyle::default()
            };
            let mut raster = SolidRasterizer::try_new(40, 40).expect("a small frame");
            raster.render_prepared(mesh, &camera, &style);
            let mut stand_in = StandIn::new(&planes, &[], 40).expect("the size is fine");
            let drawn = stand_in.rgba(view).expect("drawn");
            assert!(drawn == raster.color().to_vec(), "{view:?}");
        }
    }

    #[test]
    fn an_open_arrangement_and_a_zero_size_are_told_apart() {
        assert_eq!(
            StandIn::new(&cube(), &[], 0).err(),
            Some(SolidPreviewError::Empty)
        );
        // The size comes first.
        assert_eq!(
            StandIn::new(&cube()[..3], &[], 0).err(),
            Some(SolidPreviewError::Empty)
        );
        let mut open = StandIn::new(&cube()[..3], &[], 32).expect("the size is fine");
        assert_eq!(
            open.rgba(PreviewView::Front),
            Err(SolidPreviewError::NoSolid)
        );
        assert_eq!(
            open.png(PreviewView::Front),
            Err(SolidPreviewError::NoSolid)
        );
    }

    /// A size over the rasterizer's limit is returned to the caller as the
    /// typed refusal with the rejected dimensions. Fails while the entry answers `None` (or a
    /// picture) for it.
    #[test]
    fn a_size_over_the_frame_limit_is_refused_with_its_dimensions() {
        let refused = StandIn::new(&cube()[..3], &[], u32::MAX).err();
        assert_eq!(
            refused,
            Some(SolidPreviewError::Size(FrameSizeError {
                width: u32::MAX,
                height: u32::MAX,
            }))
        );
        assert!(StandIn::new(&cube(), &[], 32).is_ok());
    }
}
