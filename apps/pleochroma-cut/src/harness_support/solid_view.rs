//! Reads the live application facts for the Solid preview's wait.

use super::{
    REGISTERED, editor_generation, hover_diagnostic_snapshot,
    view_work::{ViewFacts, unsettled_reason, with_queue},
};
use crate::{MainWindow, SolidPreviewModel, ViewportModel};
use pleochroma_solid::preview::{CameraPose, ViewSerial, ViewSlot};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::{Rc, Weak as LocalWeak},
    sync::Weak,
};

thread_local! {
    static IMAGES: RefCell<LocalWeak<RefCell<ObservedWork>>> = RefCell::default();
}

/// The request the worker rasterized, after coalescing any queued work.
#[derive(Clone, Copy)]
pub enum SolidRasterRequest {
    Planned(ViewSerial),
    Reproject { view: ViewSerial, echo: bool },
    FacetOverlay,
}

impl SolidRasterRequest {
    const fn view(self) -> Option<ViewSerial> {
        match self {
            Self::Planned(view) | Self::Reproject { view, .. } => Some(view),
            Self::FacetOverlay => None,
        }
    }

    fn describe(self) -> String {
        match self {
            Self::Planned(view) => format!("planned view {view:?}"),
            Self::Reproject { view, echo } => format!("reproject view {view:?}, echo {echo}"),
            Self::FacetOverlay => "facet overlay".to_owned(),
        }
    }
}

struct SolidImage {
    generation: u64,
    request: SolidRasterRequest,
    picture: Option<(CameraPose, (u32, u32))>,
}

struct Resize {
    view: ViewSlot,
    covers: (f32, f32),
    scale: f32,
    layout_revision: i32,
}

#[derive(Default)]
struct ObservedWork {
    images: Vec<SolidImage>,
    resizes: Vec<Resize>,
}

/// Solid raster deliveries recorded while this observation lives.
pub struct SolidImages(Rc<RefCell<ObservedWork>>);

impl SolidImages {
    /// An offset for observing later image deliveries.
    #[must_use]
    pub fn mark(&self) -> usize {
        self.0.borrow().images.len()
    }

    /// The design generation stamped on every image delivered after `mark`.
    #[must_use]
    pub fn generations_since(&self, mark: usize) -> Vec<u64> {
        self.0.borrow().images.iter().skip(mark).map(|image| image.generation).collect()
    }

    /// The actual pixel size of the last accepted Solid raster.
    #[must_use]
    pub fn last_size(&self) -> Option<(u32, u32)> {
        self.0.borrow().images.last()?.picture.map(|(_, size)| size)
    }

    /// Whether a matching viewport resize produced an accepted raster at the requested size.
    #[must_use]
    pub fn delivered_resize_since(&self, mark: usize, generation: u64, size: (u32, u32)) -> bool {
        let work = self.0.borrow();
        work.images.iter().skip(mark).any(|image| {
            let SolidRasterRequest::Reproject { view, echo: true } = image.request else {
                return false;
            };
            image.generation == generation
                && image.picture.is_some_and(|(_, delivered)| delivered == size)
                && work.resizes.iter().any(|resize| {
                    resize.view.serial == view && resize.view.size == size
                })
        })
    }

    /// Verifies one planned raster for the edit, plus at most one new fits-to-overlays raster.
    /// The second raster has to match the observed layout revision and the changed free band
    /// at the same physical size. Its camera must have changed, and its generation must match.
    #[must_use]
    pub fn edit_frames_match(
        &self,
        mark: usize,
        generation: u64,
        before_covers: (f32, f32),
        ui: &MainWindow,
    ) -> bool {
        let solid = ui.global::<SolidPreviewModel>();
        let covers = (solid.get_frame_top_cover(), solid.get_frame_bottom_cover());
        let revision = solid.get_viewport_layout_applied();
        let work = self.0.borrow();
        let [first, rest @ ..] = &work.images[mark..] else {
            return false;
        };
        let (SolidRasterRequest::Planned(planned), Some((old_camera, old_size))) =
            (first.request, first.picture)
        else {
            return false;
        };
        if first.generation != generation {
            return false;
        }
        let [extra] = rest else {
            return rest.is_empty();
        };
        let (SolidRasterRequest::Reproject { view, echo: true }, Some((camera, size))) =
            (extra.request, extra.picture)
        else {
            return false;
        };
        let cover_changed = (covers.0 - before_covers.0).abs() > 0.5
            || (covers.1 - before_covers.1).abs() > 0.5;
        cover_changed
            && extra.generation == generation
            && view != planned
            && size == old_size
            && camera != old_camera
            && work.resizes.iter().any(|resize| {
                resize.view.serial == view
                    && resize.layout_revision == revision
                    && resize.covers == covers
                    && resize.view.size == size
                    && resize.view.camera == camera
            })
    }

    /// Whether a facet overlay for the given design reached the Solid sink after `mark`.
    #[must_use]
    pub fn delivered_facet_overlay_since(&self, mark: usize, generation: u64) -> bool {
        self.0.borrow().images.iter().skip(mark).any(|image| {
            image.generation == generation && matches!(image.request, SolidRasterRequest::FacetOverlay)
        })
    }

    /// Identifies the worker request behind each accepted image and whether it used a resize view.
    #[must_use]
    pub fn describe_since(&self, mark: usize) -> String {
        let work = self.0.borrow();
        work.images.iter().skip(mark).map(|image| {
            let resize = work.resizes.iter().find(|resize| Some(resize.view.serial) == image.request.view());
            let layout = resize.map_or_else(String::new, |resize| {
                format!(", from viewport resize (covers {:?}, scale {}, view {:?})",
                    resize.covers, resize.scale, resize.view)
            });
            format!("generation {}: {}, camera/size {:?}{layout}",
                image.generation, image.request.describe(), image.picture)
        }).collect::<Vec<_>>().join("; ")
    }
}

/// Starts a scoped observation of images accepted by the Solid viewport's sink.
#[must_use]
pub fn observe_solid_images() -> SolidImages {
    let images = Rc::new(RefCell::new(ObservedWork::default()));
    IMAGES.with(|current| *current.borrow_mut() = Rc::downgrade(&images));
    SolidImages(images)
}

pub fn note_solid_image(
    generation: u64,
    request: SolidRasterRequest,
    picture: Option<(CameraPose, (u32, u32))>,
) {
    IMAGES.with(|current| {
        if let Some(work) = current.borrow().upgrade() {
            work.borrow_mut().images.push(SolidImage { generation, request, picture });
        }
    });
}

pub fn note_solid_resize(ui: &MainWindow, view: ViewSlot) {
    IMAGES.with(|current| {
        if let Some(work) = current.borrow().upgrade() {
            let model = ui.global::<SolidPreviewModel>();
            work.borrow_mut().resizes.push(Resize {
                view,
                covers: (model.get_frame_top_cover(), model.get_frame_bottom_cover()),
                scale: ui.window().scale_factor(),
                layout_revision: model.get_viewport_layout_submitted(),
            });
        }
    });
}

/// The facets lit as a group on the stone (the ticked tiers, or a tooth of the index wheel), as
/// the editor last sent them.
#[must_use]
pub fn lit_facets() -> Vec<u32> {
    crate::gui::solid_preview::facet_selection::cached_overlay().multi_selected
}

/// The reason the Solid preview still has work left, if any.
#[must_use]
pub fn solid_view_unsettled() -> Option<String> {
    let (window, preview) = REGISTERED.with(|cell| {
        let registered = cell.borrow();
        registered.as_ref().map_or((None, None), |registered| {
            (
                registered.window.upgrade(),
                registered.solid_preview.as_ref().and_then(Weak::upgrade),
            )
        })
    });
    let Some(ui) = window.filter(|ui| ui.window().is_visible()) else {
        return unsettled_reason(&ViewFacts::default());
    };
    let (queued, [planning, drawing, landing]) =
        with_queue(|| preview.as_ref().and_then(|state| state.harness_waiting()));
    unsettled_reason(&ViewFacts {
        window: true,
        queued,
        planning,
        drawing,
        landing,
        own_design: ui.global::<ViewportModel>().get_view_owner() == 1,
        planned: hover_diagnostic_snapshot().frames.last_planned.map(|frame| frame.generation),
        live: editor_generation(),
    })
}
