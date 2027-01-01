//! Drawing a design into a small picture, away from the UI thread: the History tab's steps and
//! the pictures of the variants both come from [`draw_design`].
//!
//! The same flat solid raster the compare window and the Design picture's Solid view use, at
//! one fixed three-quarter pose so the pictures of different steps can be compared at a
//! glance. The background is transparent: the tile the picture sits in follows the theme.
//! The stone is drawn with the cuts of its concave tiers (the grooves and dimples), the
//! geometry the compare window draws ([`cut_geometry`]); a design without concave tiers
//! draws exactly the planar picture.

use crate::gui::{
    background,
    render::camera_lighting::fit_distance_for_radius,
    solid_preview::{
        cut_slider::cut_geometry,
        mesh_cache::MeshCache,
        raster::{SolidRasterizer, SolidStyle},
        to_pixel_buffer,
    },
};
use pleochroma::optics::raytracer::{Camera, DEFAULT_FOV_DEG, DEFAULT_POSE};
use pleochroma_cut_core::Design;
use pleochroma_editor::HistorySnapshot;
use pleochroma_solid::preview::StoneGeometryBuf;
use slint::{Rgba8Pixel, SharedPixelBuffer};

/// A finished picture's pixels, `Send` so they can cross back to the UI thread.
pub(in crate::gui::editor) type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// The solid style of a picture: the Solid view's defaults with the rough's own planes
/// tinted, no orientation caption and a transparent background.
fn thumb_style(preform_planes: usize) -> SolidStyle {
    SolidStyle {
        background: [0, 0, 0, 0],
        preform_facets: SolidStyle::leading_preform_flags(preform_planes),
        show_orientation_marker: false,
        ..SolidStyle::default()
    }
}

/// Why there is no picture of a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui::editor) enum NoPicture {
    /// The design at that step does not solve.
    DoesNotSolve,
    /// Its facets do not close into a solid.
    NotClosed,
    /// A fault of the program: a step that cannot be replayed, a refused size or a panic.
    Fault,
    /// The drawing thread could not be started.
    NotStarted,
}

impl NoPicture {
    /// What stands in the row's picture box.
    #[must_use]
    pub(super) const fn text(self) -> &'static str {
        match self {
            Self::DoesNotSolve => "Does Not Solve",
            Self::NotClosed => "Not a Closed Solid",
            Self::Fault | Self::NotStarted => "No Picture",
        }
    }
}

/// The camera of a picture of a solid of `bounding_radius`.
fn camera_for(bounding_radius: f64) -> Result<Camera, NoPicture> {
    Camera::new(
        DEFAULT_POSE.yaw,
        DEFAULT_POSE.pitch,
        fit_distance_for_radius(bounding_radius),
        DEFAULT_FOV_DEG,
    )
    .map_err(|error| {
        tracing::warn!("A small picture of a design has no camera: {error}");
        NoPicture::Fault
    })
}

/// Owns the mesh cache and the rasterizer a worker draws every picture with.
pub(in crate::gui::editor) struct ThumbRenderer {
    cache: MeshCache,
    raster: SolidRasterizer,
}

impl Default for ThumbRenderer {
    fn default() -> Self {
        Self {
            cache: MeshCache::default(),
            raster: SolidRasterizer::one_pixel(),
        }
    }
}

impl ThumbRenderer {
    /// Draws the solid the half-spaces `planes` (`n . x <= m`) bound, framed to fill an `edge`
    /// by `edge` picture.
    ///
    /// The rough's own `preform_planes` come first. Fails like [`Self::render_stone`].
    #[cfg(test)]
    pub(super) fn render_planes(
        &mut self,
        planes: &[(glam::Vec3, f32)],
        preform_planes: usize,
        edge: u32,
    ) -> Result<Pixels, NoPicture> {
        self.render_stone(
            &StoneGeometryBuf::from_halfspaces(planes).with_preform_planes(preform_planes),
            preform_planes,
            edge,
        )
    }

    /// Draws `stone` (its planes and the concave tools cut into them), framed to fill an `edge`
    /// by `edge` picture.
    ///
    /// The rough's own `preform_planes` come first.
    ///
    /// # Errors
    ///
    /// [`NoPicture::NotClosed`] when the stone does not close into a solid,
    /// [`NoPicture::Fault`] when the camera or the size is refused.
    pub(super) fn render_stone(
        &mut self,
        stone: &StoneGeometryBuf,
        preform_planes: usize,
        edge: u32,
    ) -> Result<Pixels, NoPicture> {
        let prepared = self
            .cache
            .get_or_build_geometry(stone)
            .ok_or(NoPicture::NotClosed)?;
        let camera = camera_for(prepared.bounding_radius())?;
        if let Err(error) = self.raster.resize(edge.max(1), edge.max(1)) {
            tracing::warn!("A small picture of a design is not drawn: {error}");
            return Err(NoPicture::Fault);
        }
        self.raster
            .render_prepared(prepared, &camera, &thumb_style(preform_planes));
        Ok(to_pixel_buffer(&self.raster))
    }

    /// Runs `draw` and turns a panic in it into [`NoPicture::Fault`].
    ///
    /// The renderer may be left half changed by the panic, so it starts anew.
    pub(in crate::gui::editor) fn guarded(
        &mut self,
        draw: impl FnOnce(&mut Self) -> Result<Pixels, NoPicture>,
    ) -> Result<Pixels, NoPicture> {
        background::guarded("drawing a history picture", || draw(self)).unwrap_or_else(|_| {
            *self = Self::default();
            Err(NoPicture::Fault)
        })
    }
}

/// The picture of the design at step `position` of `session`: replays the steps between,
/// solves, and draws.
///
/// # Errors
///
/// The cause when there is no picture: the step is out of range ([`NoPicture::Fault`]), the
/// design does not solve, or its facets do not close into a solid.
pub(super) fn render_step(
    renderer: &mut ThumbRenderer,
    session: &HistorySnapshot,
    position: usize,
    edge: u32,
) -> Result<Pixels, NoPicture> {
    let design = session
        .design_at(position)
        .map_err(|_| NoPicture::Fault)?;
    draw_design(renderer, &design, edge)
}

/// The picture of `design`: solves it and draws the finished stone with its concave tools.
///
/// # Errors
///
/// Why there is none: it does not solve, or it does not close into a solid.
pub(in crate::gui::editor) fn draw_design(
    renderer: &mut ThumbRenderer,
    design: &Design,
    edge: u32,
) -> Result<Pixels, NoPicture> {
    let preform_planes = design.preform.plane_count();
    let solved = design.solve().map_err(|_| NoPicture::DoesNotSolve)?;
    // Without concave tiers the planes equal `design_to_gpu_planes_from_solved`'s.
    let stone = cut_geometry(design, Some(&solved), None);
    renderer.render_stone(&stone, preform_planes, edge)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Edit};
    use pleochroma_editor::EditorSession;

    /// The six half-spaces of the cube `|x|, |y|, |z| <= 1`.
    fn cube() -> Vec<(Vec3, f32)> {
        [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .into_iter()
        .map(|normal| (normal, 1.0))
        .collect()
    }

    fn opaque_pixels(pixels: &Pixels) -> usize {
        pixels
            .as_slice()
            .iter()
            .filter(|pixel| pixel.a == 255)
            .count()
    }

    #[test]
    fn a_closed_solid_is_drawn_at_the_asked_size_on_a_transparent_background() {
        let mut renderer = ThumbRenderer::default();
        let pixels = renderer
            .render_planes(&cube(), 0, 48)
            .expect("a cube closes");
        assert_eq!((pixels.width(), pixels.height()), (48, 48));
        let opaque = opaque_pixels(&pixels);
        assert!(
            opaque > 100,
            "the cube covers part of the picture: {opaque}"
        );
        assert!(
            opaque < 48 * 48,
            "and the corners stay transparent: {opaque}"
        );
        let corner = pixels.as_slice()[0];
        assert_eq!(corner.a, 0, "the background is transparent");
    }

    #[test]
    fn planes_that_do_not_close_draw_nothing() {
        let mut renderer = ThumbRenderer::default();
        let open = renderer.render_planes(&[(Vec3::Y, 1.0)], 0, 32);
        assert_eq!(open.err(), Some(NoPicture::NotClosed));
        let nothing = renderer.render_planes(&[], 0, 32);
        assert_eq!(nothing.err(), Some(NoPicture::NotClosed));
    }

    #[test]
    fn each_missing_picture_names_its_own_cause() {
        let mut renderer = ThumbRenderer::default();

        let mut unsolved = EditorSession::fresh();
        unsolved
            .apply(Edit::AddTier {
                index: 0,
                tier: ConstraintTier {
                    angle_deg: 41.0,
                    name: "A".to_owned(),
                    indices: vec![0.0, 24.0, 48.0, 72.0],
                    constraint: MeetConstraint::MeetExisting,
                    imported_meet: None,
                    original_notes: None,
                    detached: Vec::new(),
                },
            })
            .expect("edit must apply");
        let failed = render_step(&mut renderer, &unsolved.history_snapshot(), 1, 32);
        assert_eq!(failed.err(), Some(NoPicture::DoesNotSolve));

        for planes in [&[(Vec3::Y, 1.0)][..], &[]] {
            let open = renderer.render_planes(planes, 0, 32);
            assert_eq!(open.err(), Some(NoPicture::NotClosed));
        }

        let mut stepped = EditorSession::fresh();
        for offset in [0.1, 0.2] {
            stepped
                .apply(Edit::SetPreformYOffset { y_offset: offset })
                .expect("edit must apply");
        }
        let unknown = render_step(&mut renderer, &stepped.history_snapshot(), 9, 32);
        assert_eq!(unknown.err(), Some(NoPicture::Fault));

        let huge = renderer.render_planes(&cube(), 0, 20_000);
        assert_eq!(huge.err(), Some(NoPicture::Fault));
        let after = renderer.render_planes(&cube(), 0, 24);
        assert_eq!(after.map(|pixels| pixels.width()), Ok(24));

        assert_eq!(camera_for(f64::MAX).err(), Some(NoPicture::Fault));
        assert!(camera_for(1.7).is_ok());
    }

    #[test]
    fn a_missing_picture_says_it_in_the_words_of_a_cutter() {
        for (cause, words) in [
            (NoPicture::DoesNotSolve, "Does Not Solve"),
            (NoPicture::NotClosed, "Not a Closed Solid"),
            (NoPicture::Fault, "No Picture"),
            (NoPicture::NotStarted, "No Picture"),
        ] {
            assert_eq!(cause.text(), words);
        }
    }

    #[test]
    fn a_drawing_that_panics_is_a_fault_and_the_next_one_draws() {
        let mut renderer = ThumbRenderer::default();
        let broken = renderer.guarded(|broken_renderer| {
            let _ = broken_renderer.raster.resize(64, 64);
            panic!("broken")
        });
        assert_eq!(broken.err(), Some(NoPicture::Fault));
        assert_eq!(renderer.raster.width(), 1);

        let drawn = renderer.guarded(|fresh| fresh.render_planes(&cube(), 0, 24));
        assert_eq!(drawn.map(|pixels| pixels.width()), Ok(24));

        let refused = renderer.guarded(|_| Err(NoPicture::NotClosed));
        assert_eq!(refused.err(), Some(NoPicture::NotClosed));
        assert_eq!(renderer.raster.width(), 24);
    }

    #[test]
    fn a_design_without_a_solid_has_no_picture_and_says_why() {
        let mut session = EditorSession::fresh();
        session
            .apply(Edit::AddTier {
                index: 0,
                tier: ConstraintTier {
                    angle_deg: 41.0,
                    name: "A".to_owned(),
                    indices: vec![0.0, 24.0, 48.0, 72.0],
                    constraint: MeetConstraint::MeetExisting,
                    imported_meet: None,
                    original_notes: None,
                    detached: Vec::new(),
                },
            })
            .expect("edit must apply");
        let snapshot = session.history_snapshot();
        let unsolvable = snapshot.design_at(1).expect("the step replays");
        let mut renderer = ThumbRenderer::default();
        let drawn = draw_design(&mut renderer, &unsolvable, 32);
        assert_eq!(drawn.err(), Some(NoPicture::DoesNotSolve));
        let stepped = render_step(&mut renderer, &snapshot, 1, 32);
        assert_eq!(stepped.err(), Some(NoPicture::DoesNotSolve));

        let brilliant = Design::new(
            pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
            pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let session =
            EditorSession::with_history(brilliant.clone(), pleochroma_cut_core::History::new());
        let drawn = draw_design(&mut renderer, &brilliant, 48).expect("the stone draws");
        let stepped = render_step(&mut renderer, &session.history_snapshot(), 0, 48)
            .expect("the step draws");
        assert_eq!(drawn.as_slice(), stepped.as_slice());
    }

    #[test]
    fn the_renderer_can_be_reused_at_another_size() {
        let mut renderer = ThumbRenderer::default();
        let small = renderer.render_planes(&cube(), 0, 24).unwrap();
        let large = renderer.render_planes(&cube(), 0, 96).unwrap();
        assert_eq!((small.width(), large.width()), (24, 96));
    }

    /// The picture of a concave design carries its tools' cuts: it is not the picture of
    /// the same design with its concave tiers taken away.
    #[test]
    fn a_concave_step_is_drawn_with_its_tools() {
        let concave = Design::concave_fixture();
        let mut flat = concave.clone();
        flat.concave_tiers.clear();
        flat.concave_tier_ids.clear();
        let picture_of = |design: Design| {
            let session = EditorSession::with_history(design, pleochroma_cut_core::History::new());
            let snapshot = session.history_snapshot();
            let mut renderer = ThumbRenderer::default();
            render_step(&mut renderer, &snapshot, 0, 128).expect("the stone draws")
        };
        let carved = picture_of(concave);
        let shell = picture_of(flat);
        assert!(
            carved.as_slice() != shell.as_slice(),
            "the grooves and dimples are in the picture"
        );
    }

    #[test]
    fn a_step_of_a_real_session_is_drawn_and_an_unknown_one_is_not() {
        let mut session = EditorSession::fresh();
        session
            .apply(Edit::SetPreformYOffset { y_offset: 0.1 })
            .expect("edit must apply");
        let snapshot = session.history_snapshot();
        let mut renderer = ThumbRenderer::default();
        for position in 0..=1 {
            let pixels = render_step(&mut renderer, &snapshot, position, 40)
                .unwrap_or_else(|why| panic!("step {position} draws: {why:?}"));
            assert_eq!(pixels.width(), 40);
            assert!(opaque_pixels(&pixels) > 0, "step {position} has a solid");
        }
        let past = render_step(&mut renderer, &snapshot, 2, 40);
        assert_eq!(past.err(), Some(NoPicture::Fault));
    }
}
