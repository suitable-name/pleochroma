//! The payloads of the frame pipeline: [`RedrawRequest`] (one redraw), [`PlanJob`]
//! (the input of [`super::build_planned_frame`]) and [`PlannedFrame`] (its result).

use super::{
    codes::{ViewMode, ViewSerial},
    state::{is_provisional_generation, same_stone, stored_planes},
    tables::FacetTables,
    types::{CameraPose, FacetOverlay, GearWheel, StoneGeometryBuf},
    view::ReplanBasis,
};
use crate::{diagram2d::PanelKind, raster::SolidStyle};
use glam::Vec3;
use pleochroma::geometry::{ToolPrimitive, meet_solver::SolvedTier};
use std::sync::Arc;

/// One redraw request for [`super::render_request`].
pub enum RedrawRequest {
    /// Cheap camera-follow: re-render the SAME geometry/mesh at a new pose (an
    /// orbit/zoom drag, no `Design` to plan against). Reuses whatever
    /// [`SolidStyle`] the pipeline last computed for a [`Self::Planned`] request, so
    /// a camera drag while viewing an overlay does not lose it.
    Reproject {
        /// The stone to draw: its planes plus any concave tools (see
        /// [`StoneGeometryBuf`]); [`StoneGeometryBuf::from_halfspaces`] wraps a bare
        /// `(normal, offset)` plane arrangement.
        /// Shared, so a camera drag hands back the geometry it already holds
        /// ([`super::WorkerMemory::geometry`]) without a copy.
        geometry: Arc<StoneGeometryBuf>,
        /// The order of the stone `geometry` is: the design generation of the planned frame
        /// it was drawn from ([`PlannedFrame::generation`]), a provisional tag (`state::provisional_generation`) for
        /// a provisional stone. A queued plan of a newer generation is never replaced by a
        /// camera redraw of an older stone ([`RedrawRequest::coalesce`]).
        stone_generation: u64,
        /// The camera pose to render at.
        camera: CameraPose,
        /// Output size in physical pixels.
        size: (u32, u32),
        /// What the picture shows.
        view_mode: ViewMode,
        /// The loaded design's index wheel, with its index offset in teeth, for a Diagram-mode reproject. `Some`
        /// sets the wheel of the stone this request draws (after a different stone reset
        /// the pipeline's memory): a stone that replaces another sends the whole wheel
        /// ([`GearWheel::whole`]); `None` leaves the wheel exactly as it was.
        gear: Option<GearWheel>,
        /// When this view (camera, size, view mode) was asked for.
        view_serial: ViewSerial,
        /// A facet highlight that arrived behind this request ([`RedrawRequest::coalesce`]);
        /// `None` from an app.
        overlay: Option<FacetOverlay>,
        /// `geometry` is the app's copy of the stone it published last, redrawn for a new
        /// view. It brings no stone of its own: it never replaces a stone of the same
        /// generation, whose frame the app may not have received yet (a new cut).
        echo: bool,
    },
    /// A facet-id-keyed highlight update (see [`FacetOverlay`]) with no new
    /// camera/planes/size of its own -- re-rendered at whatever the pipeline last
    /// used for a [`Self::Reproject`]/[`Self::Planned`] request (remembered in
    /// [`super::WorkerMemory`]).
    UpdateFacetOverlay(FacetOverlay),
    /// A finished replan ([`super::build_planned_frame`]), ready to rasterize.
    /// Boxed for `clippy::large_enum_variant` since [`PlannedFrame`] carries a
    /// whole `Design` plus its solved masts.
    Planned(Box<PlannedFrame>),
}

/// Which diagram panel a raw `enlarged_panel` index names: `0` Crown, `1` Pavilion,
/// `2` Profile ([`PanelKind`]'s order). Anything else, including the UI's `-1` default,
/// is `None`, the three-panel layout.
#[must_use]
pub const fn panel_kind_from_index(index: i32) -> Option<PanelKind> {
    match index {
        0 => Some(PanelKind::Crown),
        1 => Some(PanelKind::Pavilion),
        2 => Some(PanelKind::Profile),
        _ => None,
    }
}

/// Everything [`super::build_planned_frame`] needs to run
/// [`crate::live_update::plan_preview_limited`] and style its result.
pub struct PlanJob {
    /// The design to plan (shared, never deep-cloned along the pipeline).
    pub design: Arc<pleochroma_cut_core::Design>,
    /// What the plan starts from: the solve of this very design ([`ReplanBasis::Current`],
    /// nothing is solved), the masts of an earlier design with the tiers the edit touched
    /// ([`ReplanBasis::Chain`], always solves) or nothing ([`ReplanBasis::FullSolve`]).
    pub basis: ReplanBasis,
    /// The camera pose to render at.
    pub camera: CameraPose,
    /// Output size in physical pixels.
    pub size: (u32, u32),
    /// The tier selected in the tier list, tinted in the view.
    pub selected_tier: Option<usize>,
    /// The design's effective refractive index (critical-angle overlay).
    pub n_d: f64,
    /// What the picture shows.
    pub view_mode: ViewMode,
    /// When this view (camera, size, view mode) was asked for: the plan's frame never
    /// replaces a newer view ([`super::WorkerMemory`]).
    pub view_serial: ViewSerial,
    /// The design generation this job describes, echoed onto the frame.
    pub generation: u64,
    /// Whether the faces of the rough that are still on the stone are tinted. The faces
    /// are always drawn; the tint only colors them.
    pub tint_preform: bool,
    /// The enlarged diagram panel, `None` for the three-panel layout.
    pub enlarged_panel: Option<PanelKind>,
    /// The Cut slider: `Some(k)` draws the stone after the first `k` cutting steps
    /// (`Design::preview_steps`), `0` being the rough; `None` the finished stone.
    pub cut_steps: Option<usize>,
}

impl PlanJob {
    /// The [`crate::live_update::CutLimit`] this job asks for.
    #[must_use]
    pub fn cut_limit(&self) -> crate::live_update::CutLimit {
        use crate::live_update::CutLimit;
        self.cut_steps.map_or(CutLimit::Finished, CutLimit::Steps)
    }
}

/// [`super::build_planned_frame`]'s result: everything [`super::render_request`] needs to
/// finish and rasterize without calling `plan_preview_limited` itself.
///
/// `style` is undimmed; the render step decides whether the frame is dimmed.
pub struct PlannedFrame {
    /// The planned design (the same `Arc` the job carried).
    pub design: Arc<pleochroma_cut_core::Design>,
    /// How many of `planes` (the leading ones) are the rough's own: the mesh is built with it,
    /// so a cut plane lying in a preform wall owns that face
    /// ([`StoneGeometryBuf::preform_plane_count`]).
    pub preform_plane_count: usize,
    /// The plane arrangement to draw this frame.
    pub planes: Vec<(Vec3, f32)>,
    /// The concave tools subtracted from `planes`; empty for a design with no
    /// concave tiers. Tool `k` is facet id `planes.len() + k`.
    pub tools: Vec<ToolPrimitive>,
    /// `(concave tier, placement)` of each tool, parallel to `tools`.
    pub placements: Vec<(usize, usize)>,
    /// The facet-level style (flagged/selected, preform handling).
    pub style: SolidStyle,
    /// The facet tables of the drawn planes (labels, hover texts, tiers), built by the
    /// planner from the masts the planes were drawn from.
    pub tables: Arc<FacetTables>,
    /// The masts this frame solved, to chain forward as the next call's `last_solved`.
    /// `None` when nothing solved -- an `Unsolvable` frame in particular carries none: the
    /// previous masts do not describe this frame's design, and a caller that files a
    /// frame's masts under its generation must not be handed them. A caller keeps its
    /// own cache as it is when this is `None`.
    pub solved: Option<Vec<SolvedTier>>,
    /// `live_update::Freshness::Unsolvable`'s "Preview cannot be solved: ..."
    /// text. `None` does NOT mean "this frame is fine": it may still turn out
    /// `Unbounded` once the render step checks the mesh.
    pub unsolvable_status: Option<String>,
    /// Whether the planes rest on masts that are not current
    /// ([`crate::live_update::PreviewPlan::held_over`]): the frame is dimmed. The rough of
    /// an unsolvable design is not.
    pub held_over: bool,
    /// The camera pose to render at.
    pub camera: CameraPose,
    /// Output size in physical pixels.
    pub size: (u32, u32),
    /// What the picture shows.
    pub view_mode: ViewMode,
    /// When the view of this plan was asked for.
    pub view_serial: ViewSerial,
    /// The job's generation.
    pub generation: u64,
    /// The enlarged diagram panel, `None` for three panels.
    pub enlarged_panel: Option<PanelKind>,
    /// Which flat tiers (indexed like `design.tiers`) `planes` contains: `None` for the
    /// finished stone, `Some` for a partly cut one (the Cut slider). The facet ids of the
    /// frame number the facets the way these planes are numbered.
    pub visible_tiers: Option<Vec<bool>>,
    /// A facet highlight that arrived while this frame was still queued behind a busy
    /// render ([`RedrawRequest::coalesce`]); applied over the planned style, exactly as the
    /// [`RedrawRequest::UpdateFacetOverlay`] it replaces would have been. `None` from the
    /// planner.
    pub overlay: Option<FacetOverlay>,
}

/// The view slot of a request: what a camera or size step changes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewSlot {
    /// The camera pose.
    pub camera: CameraPose,
    /// The picture size in pixels.
    pub size: (u32, u32),
    /// What the picture shows.
    pub view_mode: ViewMode,
    /// When this view was asked for.
    pub serial: ViewSerial,
}

impl ViewSlot {
    /// The view of `camera`, `size` and `view_mode` asked for at `serial`.
    const fn new(
        camera: CameraPose,
        size: (u32, u32),
        view_mode: ViewMode,
        serial: ViewSerial,
    ) -> Self {
        Self {
            camera,
            size,
            view_mode,
            serial,
        }
    }

    /// The newer of two views: the one with the higher serial, `later` on a tie.
    fn newest(earlier: Self, later: Self) -> Self {
        if earlier.serial > later.serial {
            earlier
        } else {
            later
        }
    }
}

/// Whether a stone stamped `candidate` is newer than one stamped `held`: a provisional
/// stone is the newest of all, two real generations order numerically, and the same stamp is
/// not newer (the plan of a design is not replaced by a redraw of the same generation).
const fn stone_is_newer(candidate: u64, held: u64) -> bool {
    candidate != held
        && (is_provisional_generation(candidate)
            || (!is_provisional_generation(held) && candidate > held))
}

/// The stone slot of a [`RedrawRequest::Reproject`]: the geometry, its stamp and the wheel
/// of the design it belongs to.
struct StoneSlot {
    geometry: Arc<StoneGeometryBuf>,
    generation: u64,
    gear: Option<GearWheel>,
    echo: bool,
}

impl StoneSlot {
    /// The stone to keep of two reprojects, `earlier` queued and `later` arrived. The same
    /// geometry keeps the higher stamp and merges the wheels (`later`'s over `earlier`'s). A
    /// different geometry keeps the stone of the higher stamp, `later` on a tie, with its own
    /// wheel: another stone's wheel does not describe it. An echo never replaces a stone of
    /// its own stamp that is no echo.
    fn newest(earlier: Self, later: Self) -> Self {
        if earlier.geometry == later.geometry {
            return Self {
                generation: if stone_is_newer(earlier.generation, later.generation) {
                    earlier.generation
                } else {
                    later.generation
                },
                gear: merged_wheel(later.gear, earlier.gear),
                geometry: later.geometry,
                echo: earlier.echo && later.echo,
            };
        }
        let echoed = later.echo && !earlier.echo && earlier.generation == later.generation;
        if echoed || stone_is_newer(earlier.generation, later.generation) {
            earlier
        } else {
            later
        }
    }

    /// A [`RedrawRequest::Reproject`] of this stone at `view` with `overlay`.
    fn into_reproject(self, view: ViewSlot, overlay: Option<FacetOverlay>) -> RedrawRequest {
        RedrawRequest::Reproject {
            geometry: self.geometry,
            stone_generation: self.generation,
            camera: view.camera,
            size: view.size,
            view_mode: view.view_mode,
            gear: self.gear,
            view_serial: view.serial,
            overlay,
            echo: self.echo,
        }
    }
}

/// `later` over `earlier`: a wheel without a symmetry takes the symmetry of the one it
/// replaces, so a teeth-only update never forgets the guides a whole one set.
fn merged_wheel(later: Option<GearWheel>, earlier: Option<GearWheel>) -> Option<GearWheel> {
    match (later, earlier) {
        (Some(later), Some(earlier)) => Some(GearWheel {
            symmetry: later.symmetry.or(earlier.symmetry),
            ..later
        }),
        (later, earlier) => later.or(earlier),
    }
}

impl PlannedFrame {
    /// The view this frame was planned at.
    #[must_use]
    pub const fn view(&self) -> ViewSlot {
        ViewSlot {
            camera: self.camera,
            size: self.size,
            view_mode: self.view_mode,
            serial: self.view_serial,
        }
    }

    /// Replaces the view of this frame.
    pub const fn set_view(&mut self, view: ViewSlot) {
        self.camera = view.camera;
        self.size = view.size;
        self.view_mode = view.view_mode;
        self.view_serial = view.serial;
    }
}

impl RedrawRequest {
    /// What a "latest wins" queue should keep when `newer` arrives while `queued` still
    /// waits for the renderer.
    ///
    /// A request has three independent slots and each keeps its newest value, so no
    /// pairing loses one:
    ///
    /// - **stone**: the newest [`Self::Planned`] (the only request that carries a `Design`,
    ///   so the only one that fills the facet tables), or the geometry and gear of a
    ///   [`Self::Reproject`] of a NEWER stone. A stone is as new as its stamp
    ///   (the `stone_generation` of the `Reproject` against [`PlannedFrame::generation`]; a
    ///   provisional stone is the newest of all): a camera redraw of an older stone, an orbit
    ///   or a resize while a solve runs, never replaces the plan of the edit. A `Reproject` of
    ///   the planned stone itself adds no stone, only its view;
    /// - **view**: the camera, size and view mode of the highest [`ViewSerial`];
    /// - **overlay**: the newest highlight. A queued highlight rides on a newer plan only
    ///   while the facet numbering of the plan is the one it was read from
    ///   ([`FacetOverlay::numbering`]); otherwise its ids would outline other facets.
    #[must_use]
    pub fn coalesce(queued: Self, newer: Self) -> Self {
        match (queued, newer) {
            (Self::UpdateFacetOverlay(_), Self::UpdateFacetOverlay(overlay)) => {
                Self::UpdateFacetOverlay(overlay)
            }
            (queued, Self::UpdateFacetOverlay(overlay)) => queued.with_overlay(overlay),
            (Self::UpdateFacetOverlay(overlay), newer) => newer.with_overlay_if_none(overlay),
            (Self::Planned(old), Self::Planned(planned)) => Self::plan_over_plan(old, planned),
            (
                Self::Planned(planned),
                Self::Reproject {
                    geometry,
                    stone_generation,
                    camera,
                    size,
                    view_mode,
                    gear,
                    view_serial,
                    overlay,
                    echo,
                },
            ) => {
                let stone = StoneSlot {
                    geometry,
                    generation: stone_generation,
                    gear,
                    echo,
                };
                let view = ViewSlot::new(camera, size, view_mode, view_serial);
                Self::reproject_over_plan(planned, stone, view, overlay)
            }
            (
                Self::Reproject {
                    camera,
                    size,
                    view_mode,
                    view_serial,
                    overlay,
                    ..
                },
                Self::Planned(planned),
            ) => {
                let view = ViewSlot::new(camera, size, view_mode, view_serial);
                Self::plan_over_reproject(view, overlay, planned)
            }
            (
                Self::Reproject {
                    camera,
                    size,
                    view_mode,
                    view_serial,
                    overlay,
                    gear,
                    stone_generation,
                    geometry: old_geometry,
                    echo,
                },
                Self::Reproject {
                    geometry,
                    stone_generation: new_generation,
                    camera: new_camera,
                    size: new_size,
                    view_mode: new_mode,
                    gear: new_gear,
                    view_serial: new_serial,
                    overlay: new_overlay,
                    echo: new_echo,
                },
            ) => {
                let view = ViewSlot::newest(
                    ViewSlot::new(camera, size, view_mode, view_serial),
                    ViewSlot::new(new_camera, new_size, new_mode, new_serial),
                );
                let stone = StoneSlot::newest(
                    StoneSlot {
                        geometry: old_geometry,
                        generation: stone_generation,
                        gear,
                        echo,
                    },
                    StoneSlot {
                        geometry,
                        generation: new_generation,
                        gear: new_gear,
                        echo: new_echo,
                    },
                );
                stone.into_reproject(view, new_overlay.or(overlay))
            }
        }
    }

    /// A newer plan over a queued plan: the newest view, and the queued highlight when the
    /// newer plan has none and its facet numbering still fits.
    fn plan_over_plan(old: Box<PlannedFrame>, mut planned: Box<PlannedFrame>) -> Self {
        planned.set_view(ViewSlot::newest(old.view(), planned.view()));
        if planned.overlay.is_none() {
            planned.overlay = old.overlay.filter(|overlay| overlay.fits(&planned.tables));
        }
        Self::Planned(planned)
    }

    /// A newer reproject (of `stone`, at `view`) over a queued plan. It only adds its view and
    /// highlight when `stone` is the planned stone or an older one (a camera redraw of what
    /// was on screen before the edit); it replaces the plan only when its stone is newer than
    /// the plan's ([`stone_is_newer`]), because only then does the plan describe a stone that
    /// is no longer the one shown.
    fn reproject_over_plan(
        mut planned: Box<PlannedFrame>,
        stone: StoneSlot,
        view: ViewSlot,
        overlay: Option<FacetOverlay>,
    ) -> Self {
        let geometry = &stone.geometry;
        let same = planned.preform_plane_count == geometry.preform_plane_count
            && same_stone(
                planned.planes.iter().copied(),
                &planned.tools,
                stored_planes(geometry),
                &geometry.tools,
            );
        if !same && stone_is_newer(stone.generation, planned.generation) {
            return stone.into_reproject(view, overlay);
        }
        planned.set_view(ViewSlot::newest(planned.view(), view));
        // The highlight of a reproject of another stone is numbered for that stone.
        let overlay = overlay.filter(|overlay| same || overlay.fits(&planned.tables));
        if overlay.is_some() {
            planned.overlay = overlay;
        }
        Self::Planned(planned)
    }

    /// A newer plan over a queued reproject (at `view`, with `overlay`): the newest view, and
    /// the queued highlight when the plan has none and its facet numbering still fits.
    fn plan_over_reproject(
        view: ViewSlot,
        overlay: Option<FacetOverlay>,
        mut planned: Box<PlannedFrame>,
    ) -> Self {
        planned.set_view(ViewSlot::newest(view, planned.view()));
        if planned.overlay.is_none() {
            planned.overlay = overlay.filter(|overlay| overlay.fits(&planned.tables));
        }
        Self::Planned(planned)
    }

    /// This request with `overlay` as its highlight (the newest value wins).
    fn with_overlay(self, overlay: FacetOverlay) -> Self {
        match self {
            Self::Planned(mut planned) => {
                planned.overlay = Some(overlay);
                Self::Planned(planned)
            }
            Self::Reproject {
                geometry,
                stone_generation,
                camera,
                size,
                view_mode,
                gear,
                view_serial,
                echo,
                ..
            } => Self::Reproject {
                geometry,
                stone_generation,
                camera,
                size,
                view_mode,
                gear,
                view_serial,
                overlay: Some(overlay),
                echo,
            },
            Self::UpdateFacetOverlay(_) => Self::UpdateFacetOverlay(overlay),
        }
    }

    /// This request with `overlay` as its highlight unless it brings one of its own.
    fn with_overlay_if_none(self, overlay: FacetOverlay) -> Self {
        let has_own = match &self {
            Self::Planned(planned) => planned.overlay.is_some(),
            Self::Reproject { overlay, .. } => overlay.is_some(),
            Self::UpdateFacetOverlay(_) => true,
        };
        if has_own {
            self
        } else {
            self.with_overlay(overlay)
        }
    }
}
