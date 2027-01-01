//! The edits of the masks, the polished windows and the surface model. Each returns what changed
//! and forgets the fit only when something did.

use super::State;
use crate::gui::rough_colour::wizard::{
    brush::{self, BrushMode},
    fitwork::SurfaceChoice,
};
use std::sync::Arc;

impl State {
    /// Excludes or restores a patch of a view's mask. Returns how many pixels changed; 0 without
    /// such a view.
    pub fn paint_mask(
        &mut self,
        view: usize,
        working: [f64; 2],
        radius_px: f64,
        mode: BrushMode,
    ) -> usize {
        let Some(Some(prepared)) = self.prepared.get_mut(view) else {
            return 0;
        };
        let changed = Arc::make_mut(prepared).paint(working, radius_px, mode);
        if changed > 0 {
            self.forget_fit();
        }
        changed
    }

    /// Takes every brush mark off a view. Returns how many pixels changed.
    pub fn clear_brush(&mut self, view: usize) -> usize {
        let Some(Some(prepared)) = self.prepared.get_mut(view) else {
            return 0;
        };
        let prepared = Arc::make_mut(prepared);
        let changed = prepared.masks.clear_user(&prepared.observed.mask);
        if changed > 0 {
            self.forget_fit();
        }
        changed
    }

    /// Paints (`paint`) or erases triangles of the polished windows, the one set both the photo
    /// brush and the 3D brush edit. Returns how many triangles changed.
    pub fn paint_triangles(
        &mut self,
        triangles: impl IntoIterator<Item = u32>,
        paint: bool,
    ) -> usize {
        let mut changed = 0;
        for triangle in triangles {
            let did = if paint {
                self.windows.insert(triangle)
            } else {
                self.windows.remove(&triangle)
            };
            changed += usize::from(did);
        }
        if changed > 0 {
            self.forget_fit();
        }
        changed
    }

    /// Paints or erases the windows under a brush on the photo of `view`: the triangles the
    /// pixels of the patch see. Returns how many triangles changed; 0 without such a view.
    pub fn paint_windows(
        &mut self,
        view: usize,
        working: [f64; 2],
        radius_px: f64,
        paint: bool,
    ) -> usize {
        let Some(prepared) = self.prepared.get(view).and_then(Option::as_ref) else {
            return 0;
        };
        let (width, height) = (prepared.grid.width, prepared.grid.height);
        let touched: Vec<u32> = brush::patch(working, radius_px, width, height)
            .filter_map(|(x, y)| prepared.triangles.get(y * width + x).copied())
            .filter(|triangle| *triangle != u32::MAX)
            .collect();
        self.paint_triangles(touched, paint)
    }

    /// Takes every polished window away. Returns how many triangles changed.
    pub fn clear_windows(&mut self) -> usize {
        let changed = self.windows.len();
        if changed > 0 {
            self.windows.clear();
            self.forget_fit();
        }
        changed
    }

    /// Takes the surface pill `index`; a fixed frosted skin gets the typed roughness. The pill
    /// that is on already changes nothing. Returns whether the model changed.
    pub fn choose_surface(&mut self, index: i32) -> bool {
        let choice = match SurfaceChoice::from_index(index) {
            SurfaceChoice::Frosted(_) => SurfaceChoice::Frosted(self.inputs.roughness),
            other => other,
        };
        if choice.index() == self.surface.index() {
            return false;
        }
        self.surface = choice;
        self.forget_fit();
        true
    }
}
