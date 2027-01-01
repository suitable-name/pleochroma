//! Opening the surfaces that controls lie on.

use slint::ComponentHandle;

use super::Page;
use crate::InspectorModel;

/// The least height of a window that shows a whole inspector tab.
const TALL_WINDOW: u32 = 2800;

/// The bar between the tier table and the inspector.
const SPLIT: &str = "DesignDock::split-touch";

impl Page {
    /// Unfolds the inspector and shows its tab number `tab` (`InspectorModel.tab`), also
    /// where a lesson locks the tab's pill. It gives the tab its room, as a person with a
    /// tall window does: the window grows to at least 2800 pixels in height and the bar above
    /// the inspector is dragged to the top. What a shorter inspector scrolls out of view is
    /// not among the page's elements.
    pub fn show_inspector_tab(&self, tab: i32) {
        let size = self.ui().window().size();
        if size.height < TALL_WINDOW {
            self.resize(size.width, TALL_WINDOW);
        }
        let inspector = self.ui().global::<InspectorModel>();
        inspector.set_collapsed(false);
        inspector.set_tab(tab);
        self.settle();
        if self.has_id(SPLIT) {
            let (x, y) = self.point_of_id(SPLIT, 0);
            self.drag((x, y), (x, 0.0));
        }
    }
}
