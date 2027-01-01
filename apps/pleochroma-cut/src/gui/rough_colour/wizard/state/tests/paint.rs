//! The edits of the masks, the windows and the surface model.

use super::*;
use crate::gui::rough_colour::wizard::brush::BrushMode;
use pleochroma_cut_core::rough_plan::photometry::flag;

const CLICK: [f64; 2] = [2.0, 1.5];

#[test]
fn an_edit_that_changes_nothing_keeps_the_fit() {
    let mut state = fitted_state();
    assert_eq!(state.paint_mask(0, CLICK, 3.0, BrushMode::Restore), 0);
    assert_eq!(state.paint_mask(99, CLICK, 3.0, BrushMode::Exclude), 0);
    assert_eq!(state.clear_brush(0), 0);
    assert_eq!(state.clear_brush(99), 0);
    assert_eq!(state.paint_triangles([5], false), 0);
    assert_eq!(state.clear_windows(), 0);
    assert!(!state.choose_surface(0));
    assert!(state.fit.is_some());

    let new_fit = |state: &mut State| state.fit = fitted_state().fit;
    let mut state = fitted_state();
    assert_eq!(state.paint_mask(0, CLICK, 3.0, BrushMode::Exclude), 12);
    assert!(state.fit.is_none(), "paint_mask");
    new_fit(&mut state);
    assert_eq!(state.clear_brush(0), 12);
    assert!(state.fit.is_none(), "clear_brush");

    let mut state = fitted_state();
    assert_eq!(state.paint_triangles([5], true), 1);
    assert!(state.fit.is_none(), "paint_triangles");
    new_fit(&mut state);
    assert_eq!(state.clear_windows(), 1);
    assert!(state.fit.is_none(), "clear_windows");

    let mut state = fitted_state();
    assert!(state.choose_surface(2));
    assert!(state.fit.is_none(), "choose_surface");
    assert_eq!(state.surface, SurfaceChoice::FrostedAuto);
}

#[test]
fn the_active_surface_keeps_its_roughness() {
    let mut state = fitted_state();
    state.surface = SurfaceChoice::Frosted(0.35);
    assert!(!state.choose_surface(1));
    assert_eq!(state.surface, SurfaceChoice::Frosted(0.35));
    assert!(state.choose_surface(0));
    assert!(state.choose_surface(1));
    assert_eq!(state.surface, SurfaceChoice::Frosted(0.2));
}

/// View 0 of 20 by 20 pixels, pixel `i` seeing triangle `i`; pixel 0 sees none.
fn mapped_state() -> State {
    let mut view = PreparedView::from_cache(0, "A", image(20, 20));
    view.triangles = (0..400).collect();
    view.triangles[0] = u32::MAX;
    let mut state = State::new();
    state.prepared[0] = Some(Arc::new(view));
    state
}

#[test]
fn both_brushes_cover_the_same_pixels() {
    let click = [3.0, 3.0];
    for radius in [0.5, 3.0, 1000.0] {
        let mut windows = mapped_state();
        let changed = windows.paint_windows(0, click, radius, true);
        let mut mask = mapped_state();
        mask.paint_mask(0, click, radius, BrushMode::Exclude);
        let view = mask.prepared[0].as_ref().expect("view 0");
        let marked: Vec<u32> = (0..400_u32)
            .filter(|&i| {
                view.masks
                    .user()
                    .has(i as usize % 20, i as usize / 20, flag::USER)
                    && i != 0
            })
            .collect();
        let painted: Vec<u32> = windows.windows.iter().copied().collect();
        assert_eq!(painted, marked, "radius {radius}");
        assert_eq!(changed, marked.len(), "radius {radius}");
        if radius < 1.0 {
            assert_eq!(changed, 4);
        }
    }

    let mut state = mapped_state();
    let painted = state.paint_windows(0, click, 3.0, true);
    assert_eq!(state.paint_windows(9, click, 3.0, true), 0);
    assert_eq!(state.paint_windows(0, click, 3.0, false), painted);
    assert!(state.windows.is_empty());
}
