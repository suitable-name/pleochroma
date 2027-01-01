//! The Material Editor's scroll area, for the filmed step that shows its Color Variants.

use crate::{director::Film, targets};

impl Film<'_> {
    pub(super) fn material_scroll_target(&self) -> Result<(targets::Spot, targets::Spot), String> {
        let view = self.view();
        let dialog = view
            .root
            .query_descendants()
            .match_inherits("MaterialEditorDialog")
            .find_first()
            .ok_or("Material Editor dialog is missing while scrolling")?;
        let scroll = dialog
            .query_descendants()
            .match_inherits("ScrollView")
            .find_first()
            .ok_or("Material Editor scroll view is missing while scrolling")?;
        let viewport = targets::Spot::of(&scroll);
        let scrollbar = scroll
            .query_descendants()
            .match_inherits("ScrollBar")
            .find_all()
            .into_iter()
            .map(|element| targets::Spot::of(&element))
            .filter(|bar| bar.h > bar.w && bar.h >= 2.0)
            .filter_map(|bar| bar.clipped_to(&viewport, view.size))
            .max_by(|left, right| left.x.total_cmp(&right.x));
        let target = scrollbar.unwrap_or_else(|| targets::Spot {
            x: viewport.x + viewport.w - 7.0,
            y: viewport.y,
            w: 2.0,
            h: viewport.h,
            handle: None,
        });
        if !target.usable(view.size) || viewport.w < 16.0 {
            return Err("Material Editor has no safe ScrollBar or right-gutter target".into());
        }
        Ok((viewport, target))
    }
}
